//! One textual projection for both a pipe and the interactive terminal. Treat
//! names, source, tools and diagnostics as data, including terminal escapes.
use super::Feed;
use halo_core::{Frozen, Id, Kind, Pool, Query, Record};
use std::{fmt::Write, sync::atomic::Ordering};

pub(super) const HELP: &[&str] = &[
    "Filter   kind=file head    type=c    name=main.c    \"two words\"",
    "         rel=input    from=7    to=8    scope=3    body=1",
    "         op=mov    source=main.c:4    after=8 at=24    series=5",
    "         evidence=derived    type=member",
    "Kinds    directory file removed gap build action diagnostic",
    "         ir object image section symbol type field line",
    "         operation instruction link data series sample",
];

pub(super) fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(1024));
    for c in text.chars().take(1024) {
        // Keep human languages readable. Escape control bytes, line and
        // paragraph separators, and characters that reorder displayed text.
        if c.is_control()
            || matches!(c,
            '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' |
            '\u{2066}'..='\u{2069}' | '\u{feff}')
        {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

pub(super) fn noun(n: usize, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 { one } else { many }
}

pub(super) fn summary(feed: &Feed, p: &Pool) -> String {
    let s = p.stats();
    let gaps = p.count(&Query {
        kind: Some(Kind::Gap),
        ..Query::default()
    });
    let lost = feed.lost.load(Ordering::Relaxed);
    let retries = feed.retries.load(Ordering::Relaxed);
    format!(
        "{} {}   {} {}   {} B shared   {gaps} {}   {} unresolved {}   {} excluded   {lost} lost {}   {retries} read {}",
        s.records,
        noun(s.records as usize, "record", "records"),
        s.files,
        noun(s.files, "file", "files"),
        s.unique_bytes,
        noun(gaps, "gap", "gaps"),
        s.path_gaps,
        noun(s.path_gaps, "path", "paths"),
        feed.excluded.load(Ordering::Relaxed),
        noun(lost, "hint", "hints"),
        noun(retries, "retry", "retries")
    )
}

// Mnemonics are interned. Only the visible rows need operand strings.
pub(super) fn assembly(p: &Pool, row: Record<'_>, address: u64) -> String {
    let body = p.bytes(row.id);
    let mut split = [0; 15];
    let code = encoding(
        body.as_ref().and_then(|b| b.contiguous()),
        body.iter().flat_map(|b| b.chunks().flatten()),
        &mut split,
    );
    decode(row, address, code)
}

fn encoding<'a>(
    direct: Option<&'a [u8]>,
    parts: impl Iterator<Item = &'a u8>,
    scratch: &'a mut [u8; 15],
) -> &'a [u8] {
    if let Some(data) = direct {
        return &data[..data.len().min(15)];
    }
    let mut len = 0;
    for (dst, byte) in scratch.iter_mut().zip(parts) {
        *dst = *byte;
        len += 1;
    }
    &scratch[..len]
}

fn decode(row: Record<'_>, address: u64, raw: &[u8]) -> String {
    use iced_x86::{Decoder, DecoderOptions, FastFormatter};
    thread_local! { static FORMAT: std::cell::RefCell<FastFormatter> = std::cell::RefCell::new(FastFormatter::new()); }
    if raw.is_empty() || row.range.is_some_and(|r| r.len > 15) {
        return clean(row.name);
    }
    let bits = if row.ty == "x86_64" { 64 } else { 32 };
    let insn = Decoder::with_ip(bits, raw, address, DecoderOptions::NONE).decode();
    let mut text = String::new();
    FORMAT.with_borrow_mut(|f| f.format(&insn, &mut text));
    text
}

pub(super) fn subject(p: &Pool, row: Record<'_>) -> String {
    title(row, p.location(row.id), |address| assembly(p, row, address))
}

fn title(
    row: Record<'_>,
    location: Option<(Id, u64)>,
    operands: impl FnOnce(u64) -> String,
) -> String {
    if let Some(link) = row.link {
        let mut text = format!(
            "#{} {} #{}  {}",
            link.from.number(),
            link.relation.as_str(),
            link.to.number(),
            clean(row.name)
        );
        if let Some(scope) = link.scope {
            let _ = write!(text, "  [#{}]", scope.number());
        }
        return text;
    }
    if let Some((_, value)) = row.sample {
        return format!("{}  {value:?}", clean(row.name));
    }
    if let Some((space, address)) = location {
        return format!("#{}+{address:08x}  {}", space.number(), operands(address));
    }
    clean(row.name)
}

pub(super) fn stream(p: &Pool, id: Id) -> String {
    let r = p.get(id).unwrap();
    if r.kind != Kind::Instruction {
        return render(r, None, &[]);
    }
    let body = p.bytes(id).unwrap();
    let mut split = [0; 15];
    render(
        r,
        p.location(id),
        encoding(body.contiguous(), body.chunks().flatten(), &mut split),
    )
}

pub(super) fn frozen(p: &Frozen<'_>, r: Record<'_>) -> String {
    if r.kind != Kind::Instruction {
        return render(r, None, &[]);
    }
    let Some(body) = p.bytes(r.id) else {
        return render(r, None, &[]);
    };
    let mut split = [0; 15];
    render(
        r,
        p.location(r.id),
        encoding(body.contiguous(), body.chunks().flatten(), &mut split),
    )
}

fn render(r: Record<'_>, location: Option<(Id, u64)>, code: &[u8]) -> String {
    let id = r.id;
    let mut line = format!(
        "#{:08}  {:>11} ns  {:<11}  {:<11}  {}",
        id.number(),
        r.nanos,
        r.kind.as_str(),
        clean(r.ty),
        title(r, location, |addr| decode(r, addr, code))
    );
    if let Some(span) = r.range {
        let _ = write!(line, "  {} B  body={}", span.len, span.body);
        if r.kind == Kind::Instruction {
            line.push_str("  ");
            for b in code {
                let _ = write!(line, " {b:08b}");
            }
        }
    }
    line
}

pub(super) fn describe(p: &Pool, id: Id, offset: usize, width: usize) -> Vec<String> {
    let r = p.get(id).unwrap();
    let mut lines = vec![
        format!(
            "#{}  {} / {}  {}",
            id.number(),
            r.kind.as_str(),
            clean(r.ty),
            r.evidence.as_str()
        ),
        subject(p, r),
    ];
    if let Some(b) = p.bytes(id) {
        let n = b.len();
        let pos = offset.min(n);
        lines.push(format!(
            "body {}  [{}..{})  {} B",
            r.range.unwrap().body,
            b.range().start,
            b.range().end,
            n
        ));
        if let Some(byte) = b.byte(pos) {
            let preview = b
                .slice(pos..n.min(pos.saturating_add(width.clamp(1, 256))))
                .unwrap();
            let preview = preview.as_slice();
            lines.push(format!("+{pos:<7}  0x{byte:02x}   {byte:08b}   {byte}"));
            let mut hex = String::new();
            for v in preview.iter().take(16) {
                let _ = write!(hex, "{v:02x} ");
            }
            lines.push(hex.trim_end().to_owned());
            if r.kind == Kind::Instruction {
                lines.push(
                    preview
                        .iter()
                        .map(|b| format!("{b:08b}"))
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            } else if let Ok(s) = std::str::from_utf8(&preview) {
                lines.push(clean(s));
            }
        }
    }
    lines
}

/// Compare the encodings the reader chose. No assumption of equivalent source or address.
pub(super) fn compare(p: &Pool, old: Id, new: Id) -> Option<String> {
    if p.get(old)?.kind != Kind::Instruction || p.get(new)?.kind != Kind::Instruction {
        return None;
    }
    let a = p.bytes(old)?;
    let b = p.bytes(new)?;
    if a.len() != b.len() {
        return Some(format!("Length changed from {} to {} B", a.len(), b.len()));
    }
    let mut changes = a
        .chunks()
        .flatten()
        .zip(b.chunks().flatten())
        .enumerate()
        .filter(|(_, (x, y))| x != y);
    let Some((n, (x, y))) = changes.next() else {
        return Some("Identical instruction bytes".into());
    };
    let more = changes.count();
    let mask = x ^ y;
    let suffix = if more != 0 {
        format!("+{more} bytes")
    } else if mask.count_ones() == 1 {
        format!("bit {}", mask.trailing_zeros())
    } else {
        format!("{} bits", mask.count_ones())
    };
    Some(format!(
        "BYTE {n}   {x:02X} -> {y:02X}    XOR {mask:08b}   {suffix}"
    ))
}

/// Resolve a record, an address inside a code range, or an exact path at this cut.
pub(super) fn resolve(p: &Pool, raw: &str, cut: u32) -> Option<Id> {
    let text = raw.trim().trim_start_matches('#');
    if let Some((space, addr)) = text.split_once('+') {
        if let (Ok(n), Ok(a)) = (
            space.parse(),
            u64::from_str_radix(addr.trim_start_matches("0x"), 16),
        ) {
            return p.code_at(p.id(n)?, a).filter(|id| id.number() <= cut);
        }
    }
    text.parse()
        .ok()
        .and_then(|n| p.id(n))
        .filter(|id| id.number() <= cut)
        .or_else(|| p.head_at(raw.trim(), cut))
}

/// An exact byte and optional bit, independent of any display width.
/// Bytes are zero-based decimal offsets. Image addresses are hexadecimal.
pub(super) fn point(p: &Pool, raw: &str, cut: u32) -> Option<(Id, usize, Option<usize>)> {
    let name = raw.trim();
    if !name.starts_with('#') {
        return Some((resolve(p, name, cut)?, 0, None));
    }
    if let Some((name, position)) = name.split_once('@') {
        let id = p.id(name.strip_prefix('#')?.parse().ok()?)?;
        if id.number() > cut {
            return None;
        }
        let (offset, bit) = if let Some((a, b)) = position.split_once('.') {
            (a, Some(b.parse::<usize>().ok().filter(|&n| n < 8)?))
        } else {
            (position, None)
        };
        let n = offset.parse().ok()?;
        p.bytes(id)?.byte(n)?;
        return Some((id, n, bit));
    }
    let id = resolve(p, name, cut)?;
    let offset = if let Some((_, address)) = name.split_once('+') {
        let pc = u64::from_str_radix(address.trim_start_matches("0x"), 16).ok()?;
        pc.checked_sub(p.location(id)?.1)? as usize
    } else {
        0
    };
    Some((id, offset, None))
}

/// Return one navigable neighbor per claim. A link itself exposes its endpoints.
pub(super) fn neighbors(p: &Pool, id: Id, at: u32, skip: usize, limit: usize) -> Vec<(Id, String)> {
    super::detail::links(p, id, at, skip, limit)
        .into_iter()
        .map(|hop| {
            let peer = p.get(hop.target).unwrap();
            let label = format!(
                "#{}  {}  {}",
                hop.target.number(),
                hop.label(p),
                subject(p, peer)
            );
            (hop.target, label)
        })
        .collect()
}
