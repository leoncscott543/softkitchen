//! A wide viewport puts the selected bytes beside the stream. Keep the same keys
//! and the same selection when a narrower terminal needs the space back.
use super::{Screen, cells, fit, padded, view};
use crossterm::{
    queue,
    style::{Color, Print, SetForegroundColor},
};
use halo_core::{Id, Kind, Pool, Relation};
use std::io::{self, Write};

pub(super) fn split(width: usize, height: usize) -> Option<usize> {
    (width >= 95 && height >= 19).then_some(width / 2)
}

impl Screen {
    pub(super) fn wide(
        &self,
        p: &Pool,
        cut: u32,
        w: usize,
        right: usize,
        rows: usize,
    ) -> Vec<String> {
        let mut list = Vec::new();
        let slots = rows - 2;
        let mut selected = None;
        let mut byte = 0;
        let more;
        let top;
        if let Some(card) = self.trail.last() {
            selected = Some(card.id);
            byte = card.byte;
            top = card.edge.saturating_sub(slots - 1);
            list.push(format!("  CONNECTIONS   /   #{}", card.id.number()));
            list.push(String::new());
            let links = view::neighbors(p, card.id, cut, top, slots + 1);
            more = links.len() > slots;
            if links.is_empty() {
                list.push("  No recorded connections".into());
            }
            for (i, (_, edge)) in links.into_iter().take(slots).enumerate() {
                list.push(format!(
                    "{} {edge}",
                    if top + i == card.edge { '>' } else { ' ' }
                ));
            }
        } else {
            list.push("  STREAM     KIND          SUBJECT".into());
            list.push(String::new());
            top = self.position.saturating_sub(slots - 1);

            let ids: Vec<_> = p
                .select_at(&self.query, self.cut(p))
                .skip(top)
                .take(slots + 1)
                .collect();
            more = ids.len() > slots;
            if ids.is_empty() {
                list.push("  No matches. Esc clears the filter.".into());
            }
            for (i, id) in ids.into_iter().take(slots).enumerate() {
                let r = p.get(id).unwrap();
                let mark = if top + i == self.position {
                    selected = Some(id);
                    '>'
                } else {
                    ' '
                };
                let subject = if let Some((space, addr)) = p.location(id) {
                    format!(
                        "#{}+{:04x}  {}",
                        space.number(),
                        addr,
                        view::assembly(p, r, addr)
                    )
                } else {
                    view::subject(p, r)
                };
                list.push(format!(
                    "{mark} #{:08}  {:<12}  {subject}",
                    id.number(),
                    r.kind.as_str()
                ));
            }
        }
        let mut details = selected
            .map(|id| detail(p, id, byte, right, rows, cut, self.pin))
            .unwrap_or_default();
        list.resize(rows, String::new());
        details.resize(rows, String::new());
        list.into_iter()
            .zip(details)
            .enumerate()
            .map(|(i, (l, r))| {
                let marker = if i == 2 && top > 0 {
                    '^'
                } else if i + 1 == rows && more {
                    'v'
                } else {
                    ' '
                };
                format!("{}{marker} |  {}", padded(l, w - 1), fit(r, right),)
            })
            .collect()
    }
}

// Keep the end of an expression visible. Prefer a break between words and
// never cut a UTF-8 character to fit the right pane.
fn excerpt(lines: &mut Vec<String>, text: &str, width: usize) {
    let end = lines.len() + 3;
    for line in text.lines() {
        let clean = view::clean(line.trim_end());
        let mut tail = clean.as_str();
        while cells(tail) > width && lines.len() + 1 < end {
            let split = super::prefix(tail, width);
            let at = tail[..split].rfind(' ').filter(|i| *i > 0).unwrap_or(split);
            if at == 0 {
                break;
            }
            lines.push(tail[..at].into());
            tail = tail[at..].trim_start();
        }
        lines.push(fit(tail.into(), width));
        if lines.len() == end {
            break;
        }
    }
}

fn detail(
    p: &Pool,
    id: Id,
    byte: usize,
    width: usize,
    height: usize,
    cut: u32,
    pin: Option<Id>,
) -> Vec<String> {
    let r = p.get(id).unwrap();
    let mut lines = vec![
        format!("INSPECT    #{:08}    {}", id.number(), r.evidence.as_str()),
        String::new(),
        format!("{}   /   {}", r.kind.as_str(), view::clean(r.ty)),
        view::subject(p, r),
    ];
    if let Some(link) = r.link {
        for (label, target) in [("FROM", link.from), ("TO", link.to)] {
            let other = p.get(target).unwrap();
            lines.push(String::new());
            lines.push(format!(
                "{label}   #{}   {}",
                target.number(),
                other.kind.as_str()
            ));
            lines.push(view::subject(p, other));
        }
    }
    if let Some(bytes) = p.bytes(id) {
        lines.push(String::new());
        let source = if r.kind == Kind::Instruction {
            p.outgoing(id)
                .filter(|i| i.number() <= cut)
                .find_map(|edge| {
                    let link = p.get(edge)?.link?;
                    (link.relation == Relation::Corresponds && p.get(link.to)?.kind == Kind::Line)
                        .then_some(link.to)
                })
        } else if matches!(
            r.kind,
            Kind::Line | Kind::File | Kind::Operation | Kind::Diagnostic | Kind::Field | Kind::Type
        ) {
            Some(id)
        } else {
            None
        };
        if let Some(src) = source {
            let b = p.bytes(src).unwrap();
            if src != id {
                lines.push(format!(
                    "SOURCE   {}",
                    view::clean(p.get(src).unwrap().name)
                ));
            }
            let start = if src == id { byte } else { 0 }.min(b.len());
            let preview = b
                .slice(start..b.len().min(start.saturating_add(width * 3)))
                .unwrap();
            let preview = preview.as_slice();
            let text = String::from_utf8_lossy(&preview);
            if !text.contains('\0') {
                excerpt(&mut lines, &text, width);
            }
            lines.push(String::new());
        }
        let max = height.saturating_sub(lines.len() + 5).clamp(1, 8);
        let first = byte.saturating_sub(max - 1);
        lines.push("OFFSET      HEX    7 6 5 4 3 2 1 0     DEC".into());
        for i in first..(first + max).min(bytes.len()) {
            let x = bytes.byte(i).unwrap();
            let bits = (0..8)
                .rev()
                .map(|j| if (x >> j) & 1 != 0 { "1" } else { "0" })
                .collect::<Vec<_>>()
                .join(" ");
            lines.push(format!(
                "{} +{i:06}   {x:02X}     {bits}     {x:>3}",
                if byte == i { '>' } else { ' ' }
            ));
        }
        lines.push(String::new());
        lines.push(format!(
            "BODY {}    [{}..{})    {} B",
            r.range.unwrap().body,
            bytes.range().start,
            bytes.range().end,
            bytes.len()
        ));
    }
    if let Some(old) = pin.filter(|_| r.kind == Kind::Instruction) {
        if let Some(delta) = view::compare(p, old, id) {
            lines.push(String::new());
            lines.push(format!(
                "PIN #{}    {}",
                old.number(),
                view::subject(p, p.get(old).unwrap())
            ));
            lines.push(delta);
        }
    } else if height >= lines.len() + 3 {
        lines.push(String::new());
        lines.push("LINKS".into());
        lines.extend(
            view::neighbors(p, id, cut, 0, height - lines.len())
                .into_iter()
                .map(|(_, s)| s),
        );
    }
    lines
}

const MINT: Color = Color::Rgb {
    r: 92,
    g: 229,
    b: 185,
};
const ICE: Color = Color::Rgb {
    r: 122,
    g: 192,
    b: 255,
};
const AMBER: Color = Color::Rgb {
    r: 255,
    g: 193,
    b: 107,
};
const QUIET: Color = Color::Rgb {
    r: 135,
    g: 155,
    b: 178,
};
const LINE: Color = Color::Rgb {
    r: 77,
    g: 95,
    b: 115,
};
const RED: Color = Color::Rgb {
    r: 255,
    g: 128,
    b: 126,
};

fn ink(out: &mut impl Write, s: &str, color: Color) -> io::Result<()> {
    queue!(out, SetForegroundColor(color), Print(s))
}

pub(super) fn paint(
    out: &mut impl Write,
    row: usize,
    text: &str,
    width: usize,
    height: usize,
) -> io::Result<()> {
    if !text.is_empty() && text.bytes().all(|c| c == b'-') {
        return ink(out, &"─".repeat(text.len()), LINE);
    }
    if row == 0 && width < 95 {
        return ink(
            out,
            text,
            if text.contains("failure") {
                RED
            } else if text.contains("HOLD") {
                AMBER
            } else {
                ICE
            },
        );
    }
    if row == 0 && text.len() > 32 {
        ink(out, &text[..18], ICE)?;
        let state = if text.contains("failure") {
            RED
        } else if text.contains("HOLD") {
            AMBER
        } else {
            MINT
        };
        ink(out, &text[18..44.min(text.len())], state)?;
        return ink(out, &text[44.min(text.len())..], Color::Reset);
    }
    if let Some(left) = split(width, height) {
        let cut = if text.is_ascii() {
            (text.get(left..left + 4) == Some(" |  ")).then_some(left)
        } else {
            text.match_indices(" |  ")
                .find_map(|(i, _)| (cells(&text[..i]) == left).then_some(i))
        };
        if let Some(left) = cut {
            let l = &text[..left];
            let r = &text[left + 4..];
            let active = l.starts_with('>');
            let label = row == 3;
            if label || active || l.contains("failed") || l.contains("error:") {
                ink(
                    out,
                    l,
                    if label {
                        ICE
                    } else if active {
                        MINT
                    } else {
                        RED
                    },
                )?;
            } else if l.is_char_boundary(12) {
                ink(out, &l[..12], QUIET)?;
                ink(out, &l[12..], Color::Reset)?;
            } else {
                ink(out, l, Color::Reset)?;
            }
            ink(out, " │  ", LINE)?;
            if r.is_ascii() && (r.starts_with("> +") || r.starts_with("  +")) {
                let selected = r.starts_with('>');
                for (i, c) in r.bytes().enumerate() {
                    let tone = if (19..34).contains(&i) {
                        if c == b'1' { AMBER } else { QUIET }
                    } else if selected {
                        MINT
                    } else {
                        Color::Reset
                    };
                    if i == 0 || (19..=34).contains(&i) {
                        queue!(out, SetForegroundColor(tone))?;
                    }
                    queue!(out, Print(c as char))?;
                }
                return Ok(());
            }
            return ink(
                out,
                r,
                if r.starts_with("BYTE ") || r.starts_with("PIN ") {
                    AMBER
                } else if label || r.starts_with("SOURCE") || r == "LINKS" {
                    ICE
                } else if r.starts_with("OFFSET") || r.starts_with("BODY") {
                    QUIET
                } else if row == 6 {
                    MINT
                } else {
                    Color::Reset
                },
            );
        }
    }
    ink(
        out,
        text,
        if text.starts_with('>') {
            MINT
        } else if text.starts_with(" !") {
            RED
        } else if row == 1 || row + 1 == height {
            ICE
        } else {
            Color::Reset
        },
    )
}

#[cfg(test)]
#[test]
fn source_wrap_keeps_expression_tail() {
    let mut lines = Vec::new();
    let line = "int voice_4095(Voice v) { return v.note + v.level * 4096; }";
    excerpt(&mut lines, line, 52);
    assert_eq!(lines.join(" "), line);
    assert!(lines.iter().all(|s| cells(s) <= 52));
    lines.clear();
    excerpt(&mut lines, "甲乙丙丁戊己庚辛壬癸", 6);
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(|s| cells(s) <= 6));
    assert!(lines[2].ends_with('~'));
}
