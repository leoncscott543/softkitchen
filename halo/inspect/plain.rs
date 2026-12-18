use super::{Feed, view};
use halo_core::{Pool, Query, Reader};
use std::{
    io::{self, BufRead, Write},
    sync::{atomic::Ordering, mpsc},
    thread,
    time::Duration,
};

const CHUNK: usize = 512;
const COMMANDS: &str = "find FILTER | count FILTER | watch FILTER | show ID [OFFSET] | diff ID ID | pause | live | stats | q";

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
        "stats" => {
            let stats = p.stats();
            lines.push(view::summary(feed, p));
            lines.push(format!(
                "{} bodies   {} B submitted   {} B reused   {} B columns   {} B postings   {} B address index",
                stats.bodies,stats.logical_bytes,stats.logical_bytes-stats.unique_bytes,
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
        "show" => {
            // Resolve the full name first. A filename can end in a number.
            let (id, offset) = view::resolve(p, term, cut)
                .map(|id| (id, 0))
                .or_else(|| {
                    let (s, n) = term.rsplit_once(' ')?;
                    Some((view::resolve(p, s, cut)?, n.parse().ok()?))
                })
                .ok_or("no such record at this position")?;
            lines.extend(view::describe(p, id, offset, 140));
            for (_, text) in view::neighbors(p, id, cut, 0, 32) {
                lines.push(text);
            }
        }
        "find" | "count" | "watch" => {
            let mut q = Query::parse(term)?;
            if verb == "watch" {
                *filter = q;
                *cursor = 0;
                *paused = false;
                lines.push("watching from start".into());
            } else {
                q.at = Some(q.at.unwrap_or(cut).min(cut));
                let n = p.count(&q);
                if verb == "find" {
                    lines.extend(p.select(&q).take(32).map(|id| view::stream(p, id)));
                }
                lines.push(format!("{n} matches through #{}", q.at.unwrap()));
            }
        }
        _ => {
            lines.push(COMMANDS.into());
            lines.extend(view::HELP.iter().map(|s| s.to_string()));
        }
    }
    Ok(lines.join("\n"))
}

// Advance over non-matches too. Never hold the reader lock while writing to a slow terminal.
fn next(p: &Pool, q: &Query, cursor: &mut u32) -> String {
    let end = p.len().min(cursor.saturating_add(CHUNK as u32));
    let q = Query {
        after: (*cursor).max(q.after),
        ..q.clone()
    };
    let mut text = String::new();
    for id in p.select_through(&q, end).rev() {
        text.push_str(&view::stream(p, id));
        text.push('\n');
    }
    *cursor = end;
    text
}

pub(super) fn run(feed: &Feed, index: &mut Reader, once: bool, mut q: Query) -> io::Result<()> {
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
            let result = answer(feed, p, &cmd, &mut q, &mut cursor, &mut paused)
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
    let summary = view::summary(feed, index.pool());
    writeln!(out, "HALO  /  {summary}")?;
    out.flush()
}
