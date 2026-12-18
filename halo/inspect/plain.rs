use super::{Feed, archive, detail, source, tree, view};
use halo_core::{Pool, Query, Reader};
use std::path::Path;
use std::{
    io::{self, BufRead, Write},
    sync::{atomic::Ordering, mpsc},
    thread,
    time::Duration,
};

const CHUNK: usize = 512;
const COMMANDS: &str = "find FILTER | count FILTER | measure FILTER | watch FILTER | tree [SKIP] | line PATH:N [SKIP] | show ID [OFFSET] | links ID [SKIP] | fields ID [FIELD [OFFSET]] | diff ID ID | pause | live | stats [bits] | save FILE.core.halo | share | q";

fn answer(
    feed: &Feed,
    p: &Pool,
    raw: &str,
    filter: &mut Query,
    cursor: &mut u32,
    paused: &mut bool,
) -> Result<String, String> {
    let (verb, term) = raw.trim().split_once(' ').unwrap_or((raw.trim(), ""));
    let cut = if *paused { *cursor } else { p.len() };
    let mut lines = Vec::new();
    match verb {
        "pause" => {
            *paused = true;
            lines.push(format!("held at #{}", cursor));
        }
        "live" => {
            *paused = false;
            lines.push("live".into());
        }
        "stats" if term.trim() == "bits" => {
            let totals = detail::totals(
                p,
                feed.excluded.load(Ordering::Relaxed),
                feed.lost.load(Ordering::Relaxed),
                feed.retries.load(Ordering::Relaxed),
            );
            lines.push(format!(
                "Live totals through #{}   u64 LE   bytes 0..7",
                p.len()
            ));
            for (name, value) in totals {
                let bits = value.to_le_bytes().map(|n| format!("{n:08b}"));
                lines.push(format!("{name:<16} {value:>20}   {}", bits.join(" ")));
            }
        }
        "stats" => {
            let stats = p.stats();
            lines.push(view::summary(feed, p));
            lines.push(format!(
                "{} {}   {} B submitted   {} B reused   {} B columns   {} B postings   {} B address index",
                stats.bodies,view::noun(stats.bodies,"body","bodies"),stats.logical_bytes,stats.logical_bytes-stats.unique_bytes,
                stats.column_bytes,p.posting_bytes(),p.address_bytes()
            ));
        }
        "diff" => {
            let (a, b) = term
                .split_once(' ')
                .ok_or("diff needs two instruction IDs")?;
            let lookup = |s: &str| view::resolve(p, s, cut).ok_or("unknown instruction");
            lines.push(view::compare(p, lookup(a)?, lookup(b)?).ok_or("choose two instructions")?);
        }
        "tree" | "line" | "links" | "fields" => {
            return inspect(p, cut, verb, term.trim());
        }
        "show" => {
            // Resolve the full name first. A filename can end in a number.
            let (id, offset, bit) = view::point(p, term, cut)
                .or_else(|| {
                    let (s, n) = term.rsplit_once(' ')?;
                    Some((view::resolve(p, s, cut)?, n.parse().ok()?, None))
                })
                .ok_or("no such record at this position")?;
            lines.extend(view::describe(p, id, offset, 140));
            if let Some(bit) = bit {
                let b = p.bytes(id).unwrap().byte(offset).unwrap();
                lines.push(format!("byte {offset}   bit {bit} = {}", (b >> bit) & 1));
            }
            for (_, text) in view::neighbors(p, id, cut, 0, 32) {
                lines.push(text);
            }
        }
        "find" | "count" | "measure" | "watch" => {
            let mut q = Query::parse(term)?;
            if verb == "watch" {
                *filter = q;
                *cursor = 0;
                *paused = false;
                lines.push("watching from start".into());
            } else {
                q.at = Some(q.at.unwrap_or(cut).min(cut));
                if verb == "measure" {
                    let a = p.aggregate(&q);
                    let span = a
                        .last_nanos
                        .zip(a.first_nanos)
                        .map_or(0, |(hi, lo)| hi - lo);
                    return Ok(format!(
                        "{} {}   {} B in ranges   {span} ns between first and last   through #{}",
                        a.rows,
                        view::noun(a.rows, "row", "rows"),
                        a.bytes,
                        q.at.unwrap()
                    ));
                }
                let n = p.count(&q);
                if verb == "find" {
                    lines.extend(p.select(&q).take(32).map(|id| view::stream(p, id)));
                }
                lines.push(format!(
                    "{n} {} through #{}",
                    view::noun(n, "match", "matches"),
                    q.at.unwrap()
                ));
            }
        }
        _ => {
            lines.push(COMMANDS.into());
            lines.extend(view::HELP.iter().map(|s| s.to_string()));
        }
    }
    Ok(lines.join("\n"))
}

// Advance over non-matches too. Output can block only this reader.
fn next(p: &Pool, q: &Query, cursor: &mut u32) -> String {
    let end = p.len().min(cursor.saturating_add(CHUNK as u32));
    let mut text = String::new();
    for id in p.arrivals(q, *cursor, end) {
        text.push_str(&view::stream(p, id));
        text.push('\n');
    }
    *cursor = end;
    text
}

pub(super) fn run(
    feed: &Feed,
    index: &mut Reader,
    once: bool,
    mut q: Query,
    root: &Path,
    save: Option<&Path>,
) -> io::Result<()> {
    let mut peer = archive::Share::default();
    let mut out = io::BufWriter::new(io::stdout().lock());
    let (send, receive) = mpsc::sync_channel::<String>(32);
    if !once {
        let reader = feed.reader.clone();
        thread::spawn(move || {
            for line in io::stdin().lock().lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
                reader.unpark();
            }
        });
    }
    let mut cursor = 0;
    let mut paused = false;
    writeln!(
        out,
        "HALO  /  CORE    session {:016x}",
        index.pool().epoch()
    )?;
    if !once {
        writeln!(out, "{COMMANDS}")?;
    }
    out.flush()?;
    loop {
        if feed.stopping() {
            break;
        }
        let finished = feed.done.load(Ordering::Acquire);
        let limit = if finished { usize::MAX } else { 128 };
        let busy = index.advance(limit) == limit;
        let p = index.pool();
        let mut commands = 0;
        for cmd in receive.try_iter().take(8) {
            commands += 1;
            if matches!(cmd.trim(), "q" | "quit") {
                return Ok(());
            }
            let cut = if paused { cursor } else { p.len() };
            let result = if let Some(path) = cmd.trim().strip_prefix("save ") {
                archive::save(root, Path::new(path.trim()), p, cut).map_err(|e| e.to_string())
            } else if cmd.trim() == "share" {
                peer.publish(root, p, cut).map_err(|e| e.to_string())
            } else {
                answer(feed, p, &cmd, &mut q, &mut cursor, &mut paused)
            }
            .unwrap_or_else(|e| format!("query error  {}", view::clean(&e)));
            writeln!(out, "{result}")?;
            out.flush()?;
        }
        if once && q.head && !finished {
            thread::park_timeout(Duration::from_millis(50));
            continue;
        }
        let (rows, caught_up) = {
            let rows = if !paused && cursor < p.len() {
                next(p, &q, &mut cursor)
            } else {
                String::new()
            };
            (rows, cursor >= p.len())
        };
        if !rows.is_empty() {
            out.write_all(rows.as_bytes())?;
            out.flush()?;
        }
        if finished && (caught_up || paused) {
            break;
        }
        if !busy && (paused || caught_up) && commands < 8 {
            // A producer or command supplies a wake token. The timeout also
            // services process stop signals and intermediate decoder output.
            thread::park_timeout(Duration::from_millis(50));
        }
    }
    if let Some(path) = save.filter(|_| !feed.stopping()) {
        writeln!(
            out,
            "HALO  /  {}",
            archive::save(root, path, index.pool(), index.pool().len())?
        )?;
    }
    let summary = view::summary(feed, index.pool());
    writeln!(out, "HALO  /  {summary}")?;
    out.flush()
}

// Pages are explicit so a busy image with thousands of connections stays
// searchable through a pipe. Every printed number can go back into show.
fn inspect(p: &Pool, cut: u32, verb: &str, term: &str) -> Result<String, String> {
    const PAGE: usize = 32;
    let mut out = Vec::new();
    let page = |s: &str| {
        s.parse::<usize>()
            .map_err(|_| "expected a nonnegative index")
    };
    let resolve = |s: &str| view::resolve(p, s, cut).ok_or("unknown record at this position");
    let (arg, skip) = term
        .rsplit_once(' ')
        .filter(|(_, n)| n.parse::<usize>().is_ok() && verb != "fields")
        .map_or((term, 0), |(s, n)| (s, n.parse().unwrap()));
    let more = match verb {
        "tree" => {
            let skip = if term.is_empty() { 0 } else { page(term)? };
            let mut paths = tree::Tree::default();
            paths.sync(p, cut);
            paths.zoom(isize::MAX);
            for n in skip..paths.len().min(skip.saturating_add(PAGE)) {
                let row = paths.row(n).unwrap();
                let id = row
                    .id
                    .map(|i| format!("#{}", i.number()))
                    .unwrap_or_default();
                let name = row.path.rsplit('/').next().unwrap();
                let flag = if row.directory {
                    "/"
                } else if row
                    .id
                    .is_some_and(|i| p.get(i).unwrap().kind == halo_core::Kind::Gap)
                {
                    " !"
                } else {
                    ""
                };
                out.push(format!(
                    "{id:<10} {}{}{flag}",
                    row.guides(32),
                    view::clean(name)
                ));
            }
            out.push(format!("{} paths through #{cut}", paths.len()));
            if paths.len() > skip.saturating_add(PAGE) {
                out.push(format!("next  tree {}", skip + PAGE));
            }
            false
        }
        "line" => {
            let (name, number) = arg
                .rsplit_once(':')
                .ok_or("use line PATH:N or line #ID:N")?;
            let file = resolve(name)?;
            let index = page(number)?
                .checked_sub(1)
                .ok_or("line numbers start at 1")?;
            let f = p
                .get(file)
                .filter(|f| f.kind == halo_core::Kind::File)
                .ok_or("choose a source file")?;
            let mut lines = source::Lines::new(p.bytes(file).unwrap());
            let range = lines.range(index).ok_or("line outside this file")?;
            let bytes = lines
                .bytes()
                .slice(range.start..range.end.min(range.start + 512))
                .unwrap();
            let data = bytes.as_slice();
            let text = String::from_utf8_lossy(&data);
            out.push(format!(
                "#{} {}:{} [{}..{})  {}",
                file.number(),
                view::clean(f.name),
                number,
                range.start,
                range.end,
                view::clean(text.trim_end_matches(['\r', '\n']))
            ));
            let matches = source::witnesses(p, file, index, range, cut);
            if matches.is_empty() {
                out.push("No recorded mapping for this occurrence".into());
            }
            for w in matches.iter().skip(skip).take(PAGE) {
                let r = p.get(w.target).unwrap();
                let via = w
                    .claim
                    .map(|id| {
                        format!(
                            "{} [#{}]",
                            view::clean(p.get(id).unwrap().name),
                            id.number()
                        )
                    })
                    .unwrap_or_else(|| "range only".into());
                out.push(format!(
                    "line #{}  {via}  {}",
                    w.line.number(),
                    view::stream(p, r.id)
                ));
            }
            matches.len() > skip.saturating_add(PAGE)
        }
        "links" => {
            let id = resolve(arg)?;
            let links = view::neighbors(p, id, cut, skip, PAGE + 1);
            let more = links.len() > PAGE;
            out.extend(links.into_iter().take(PAGE).map(|(_, s)| s));
            more
        }
        _ => {
            let mut args = arg.split_whitespace();
            let id = resolve(args.next().ok_or("use fields #ID [FIELD [OFFSET]]")?)?;
            let selected = args.next().map(page).transpose()?;
            let offset = args.next().map(page).transpose()?.unwrap_or(0);
            let fields = detail::fields(p, id);
            if args.next().is_some() || selected.is_some_and(|n| n >= fields.len()) {
                return Err("use a zero-based field index from fields #ID".into());
            }
            for (index, field) in fields.iter().enumerate() {
                if selected.is_some_and(|n| n != index) {
                    continue;
                }
                out.push(format!(
                    "[{index}] {}  {}  {} B {}",
                    field.key,
                    field.value,
                    field.bytes.len(),
                    field.encoding
                ));
                if selected.is_some() {
                    let x = field.bytes.get(offset).ok_or("byte outside this field")?;
                    out.push(format!("+{offset}  0x{x:02X}  {x:08b}  {x}"));
                    if let Some(filter) = field.filter() {
                        out.push(format!("find {filter}"));
                    }
                }
            }
            false
        }
    };
    if more {
        out.push(format!("next  {verb} {} {}", view::clean(arg), skip + PAGE));
    } else if out.is_empty() {
        out.push("No more connections".into());
    }
    Ok(out.join("\n"))
}
