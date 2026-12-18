//! Construct strings only for visible rows. Keep each pane's scroll position
//! independent so a moving stream cannot scroll a held source file.
use super::{input::Action, pane::*, *};
use crossterm::event::KeyCode::Char;
use halo_core::Relation;
use ratatui::{
    buffer::Buffer,
    style::{Color, Style},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub(super) fn caption(p: &Pool, id: Id) -> String {
    let r = p.get(id).unwrap();
    if let Some((_, pc)) = p.location(id) {
        view::assembly(p, r, pc)
    } else {
        view::subject(p, r)
    }
}

pub(super) fn transfer(p: &Pool, id: Id, cut: u32) -> Option<(Id, &'static str)> {
    p.incoming(id)
        .chain(p.outgoing(id))
        .filter(|e| e.number() <= cut)
        .find_map(|e| {
            let l = p.get(e)?.link?;
            match l.relation {
                Relation::Input if l.to == id && p.get(l.from)?.kind == Kind::Data => {
                    Some((l.from, "←"))
                }
                Relation::Output if l.from == id && p.get(l.to)?.kind == Kind::Data => {
                    Some((l.to, "→"))
                }
                _ => None,
            }
        })
}

pub(super) fn tag(p: &Pool, id: Id) -> &'static str {
    let r = p.get(id).unwrap();
    match (r.kind, r.ty) {
        (Kind::Instruction, _) => "ASM",
        (Kind::Operation, "execution") => "VM",
        (Kind::Operation, "call") => "CALL",
        (Kind::Operation, "run") => "RUN",
        (Kind::Action, _) => "TOOL",
        (Kind::Data, _) => "DATA",
        (kind, _) => kind.as_str(),
    }
}

pub(super) fn snippet(bytes: &halo_core::Bytes, start: usize, end: usize, max: usize) -> String {
    let end = end.min(bytes.len()).min(start.saturating_add(max));
    if start >= end {
        return String::new();
    }
    let raw = bytes.slice(start..end).unwrap();
    let data = raw.as_slice();
    let text = String::from_utf8_lossy(&data);
    view::clean(&text.trim_end_matches(['\n', '\r']).replace('\t', "    "))
}

impl Screen {
    pub(super) fn window(
        &mut self,
        buf: &mut Buffer,
        a: Rect,
        pane: Pane,
        pos: usize,
        len: Option<usize>,
    ) -> Range<usize> {
        let n = a.height.saturating_sub(1) as usize;
        if n == 0 {
            return 0..0;
        }
        let start = &mut self.page.tops[pane as usize];
        if pos < *start || pos >= start.saturating_add(n) {
            *start = pos.saturating_sub(if pos < *start { 0 } else { n - 1 });
        }
        if let Some(total) = len {
            *start = (*start).min(total.saturating_sub(n));
            if total > n {
                let thumb = (n * n / total).max(1);
                let top = *start * (n - thumb) / (total - n);
                for i in 0..n {
                    let track = part(row(a, i as u16 + 1), a.width - 1, 1);
                    let active = (top..top + thumb).contains(&i);
                    put(
                        buf,
                        track,
                        if active { "┃" } else { "│" },
                        if active { QUIET } else { RULE },
                    );
                    self.hits.push((
                        track,
                        Action::Scroll(pane, i * (total - 1) / n.saturating_sub(1).max(1)),
                    ));
                }
            }
        }
        *start..(*start + n).min(len.unwrap_or(usize::MAX))
    }

    pub(super) fn item(
        &mut self,
        buf: &mut Buffer,
        r: Rect,
        pane: Pane,
        index: usize,
        selected: bool,
    ) -> (Rect, Color) {
        let r = part(r, 0, r.width - 1);
        self.bind(r, Action::Select(pane, index));
        let active = selected && self.page.focus == pane;
        if selected {
            buf.set_style(r, Style::default().bg(if active { SELECT } else { TRACE }));
            put(buf, r, if active { "›" } else { "·" }, FOCUS);
        }
        (rest(r, 2), if selected { FOCUS } else { TEXT })
    }

    pub(super) fn tree_rows(&mut self, buf: &mut Buffer, p: &Pool, a: Rect) {
        let n = self.tree.len();
        let metadata = if a.width >= 90 {
            58
        } else if a.width >= 66 {
            40
        } else {
            0
        };
        self.title(buf, a, Pane::Tree, "FILES", "");
        self.bind(part(row(a, 0), 2, 5), Action::Find);
        if a.width >= 20 {
            self.button(buf, part(row(a, 0), 8, 4), "find", QUIET, Action::Find);
        }
        for (x, label, k) in [(7, " − ", '-'), (4, " + ", '+')] {
            if a.width >= 15 {
                self.button(
                    buf,
                    part(
                        row(a, 0),
                        if metadata > 0 { 21 - x } else { a.width - x },
                        3,
                    ),
                    label,
                    QUIET,
                    Action::Key(Char(k)),
                );
            }
        }
        if metadata > 0 {
            let r = rest(row(a, 0), a.width - metadata);
            put(buf, r, "TYPE", QUIET);
            put(buf, rest(r, 12), "CONTENTS", QUIET);
            if metadata > 40 {
                put(buf, rest(r, 28), "OBSERVED", QUIET);
            }
            put(buf, rest(r, metadata - 12), "RECORD", QUIET);
        }
        let pos = self.tree.selected();
        let visible = self.window(buf, a, Pane::Tree, pos, Some(n));
        for (i, index) in visible.enumerate() {
            let (r, ink) = self.item(buf, row(a, 1 + i as u16), Pane::Tree, index, index == pos);
            let entry = self.tree.row(index).unwrap();
            let folder = entry.directory;
            let record = entry.id.and_then(|id| p.get(id));
            let children = entry.children;
            let r = part(r, 0, r.width.saturating_sub(metadata));
            let levels = (r.width as usize / 4).min(12);
            let guides = entry.guides(levels);
            let guide = if entry.depth > levels {
                format!("…{guides}")
            } else {
                guides
            };
            let indent = put(buf, r, guide, RULE);
            let r = rest(r, indent);
            let missing = entry
                .id
                .is_some_and(|id| p.get(id).unwrap().kind == Kind::Gap);
            let pending = record.is_some_and(|r| r.ty == ENTRY);
            let glyph = if missing {
                "! "
            } else if entry.directory {
                if entry.open { "▾ " } else { "▸ " }
            } else {
                ""
            };
            let label = if entry.path == "." {
                self.project.clone()
            } else {
                view::clean(entry.path.rsplit('/').next().unwrap())
            };
            let used = put(buf, r, glyph, if missing { WARN } else { QUIET });
            let area = rest(r, used);
            // Let a confirmed read erase the mark without moving the name.
            let text = tail(&label, area.width.saturating_sub(2 * u16::from(pending)));
            let printed = put(buf, area, text, if missing { WARN } else { ink });
            if pending {
                put(buf, rest(area, printed), " …", QUIET);
            }
            if folder {
                self.bind(part(r, 0, 2), Action::ToggleTree(index));
            }
            if metadata == 0 {
                continue;
            }
            let r = rest(row(a, 1 + i as u16), a.width - metadata);
            if folder {
                let label = format!(
                    "{children} {}",
                    if children == 1 { "entry" } else { "entries" }
                );
                self.button(buf, part(r, 12, 15), &label, ink, Action::ToggleTree(index));
            }
            if let Some(record) = record {
                let id = record.id;
                self.button(
                    buf,
                    part(r, 0, 11),
                    &view::clean(record.ty),
                    if missing { WARN } else { QUIET },
                    Action::Field(id, "type"),
                );
                if let Some(span) = record.range.filter(|_| !folder) {
                    self.button(
                        buf,
                        part(r, 12, 15),
                        &format!("{} B", span.len),
                        ink,
                        Action::Field(id, "length"),
                    );
                }
                if metadata > 40 {
                    let text = format!("+{} ms", record.nanos / 1_000_000);
                    self.button(
                        buf,
                        part(r, 28, 17),
                        &text,
                        QUIET,
                        Action::Field(id, "time ns"),
                    );
                }
                self.button(
                    buf,
                    part(r, metadata - 12, 11),
                    &format!("#{}", id.number()),
                    FOCUS,
                    Action::Open(id),
                );
            }
        }
        if n == 0 {
            put(buf, rest(row(a, 1), 2), "Reading…", QUIET);
        }
    }

    pub(super) fn source_rows(&mut self, buf: &mut Buffer, p: &Pool, a: Rect) {
        let Some(doc) = self.document.as_ref() else {
            return;
        };
        let id = doc.id;
        let binary = doc.binary;
        let label = if binary { "FILE BYTES" } else { "SOURCE" };
        let name = view::clean(p.get(id).unwrap().name.rsplit('/').next().unwrap());
        self.title(
            buf,
            a,
            Pane::Source,
            &format!("{label}  {name}"),
            &format!("#{}", id.number()),
        );
        let pos = self.page.line;
        let doc = self.document.as_mut().unwrap();
        let total = if doc.lines.bytes().len() <= 65536
            || binary
            || doc.range(pos + a.height as usize).is_none()
        {
            Some(doc.len())
        } else {
            None
        };
        if total == Some(0) {
            put(buf, rest(row(a, 1), 2), "Empty file", QUIET);
            return;
        }
        let visible = self.window(buf, a, Pane::Source, pos, total);
        let digits = if binary {
            6
        } else {
            visible.end.max(1).ilog10().max(1) as usize + 1
        };
        let mut extra = 0;
        for (i, index) in visible.enumerate() {
            if i as u16 + extra + 1 >= a.height {
                break;
            }
            let (r, ink) = self.item(
                buf,
                row(a, i as u16 + extra + 1),
                Pane::Source,
                index,
                index == pos,
            );
            let doc = self.document.as_mut().unwrap();
            let Some(span) = doc.range(index) else { break };
            let bytes = doc.lines.bytes();
            let (n, text) = if binary {
                let text = bytes
                    .slice(span.clone())
                    .unwrap()
                    .chunks()
                    .flatten()
                    .map(|b| format!("{b:02X}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                (format!("{:06X}", span.start), text)
            } else {
                let mut start = span.start.saturating_add(self.page.column);
                while start < span.end && bytes.byte(start).is_some_and(|b| b & 0xc0 == 0x80) {
                    start += 1
                }
                (
                    format!("{:>digits$}", index + 1),
                    snippet(bytes, start, span.end, 4 * r.width as usize),
                )
            };
            let x = put(buf, r, n, if index == pos { FOCUS } else { QUIET });
            put(
                buf,
                rest(r, x),
                if self.page.column > 0 {
                    " ‹"
                } else if index == pos {
                    " ┊"
                } else {
                    "  "
                },
                RULE,
            );
            let body = rest(r, x + 2);
            let fold = index == pos
                && !binary
                && text.width() > body.width as usize
                && i as u16 + 2 < a.height;
            if fold {
                let mut used = 0;
                let mut end = text
                    .char_indices()
                    .find_map(|(i, c)| {
                        used += c.width().unwrap_or(0);
                        (used > body.width as usize).then_some(i)
                    })
                    .unwrap_or(text.len());
                if let Some(at) = text[..end].rfind(' ').filter(|&n| n >= end / 2) {
                    end = at;
                }
                put(buf, body, &text[..end], ink);
                let carry = rest(row(a, i as u16 + 2), 2);
                put(buf, carry, "  └ ", QUIET);
                put(
                    buf,
                    rest(carry, x + 2),
                    tail(text[end..].trim_start(), body.width),
                    ink,
                );
                self.bind(carry, Action::Select(Pane::Source, index));
                extra = 1;
            } else {
                put(buf, body, text, ink);
            }
        }
    }

    fn raw_rows(&mut self, buf: &mut Buffer, a: Rect) {
        let doc = self.document.as_mut().unwrap();
        let Some(span) = doc.range(self.page.line) else {
            self.title(buf, a, Pane::Flow, "FILE BYTES", "0 B");
            return;
        };
        let label = if doc.binary {
            "FILE BYTES".into()
        } else {
            format!("LINE {}   /   BYTES", self.page.line + 1)
        };
        self.title(buf, a, Pane::Flow, &label, &format!("{} B", span.len()));
        let w = if a.width >= 46 {
            8
        } else if a.width >= 35 {
            6
        } else {
            4
        };
        let pos = self.page.card.byte;
        let count = a.height.saturating_sub(3) as usize;
        let base = pos.saturating_sub(span.start).min(span.len() - 1) / w;
        let top = base.saturating_sub(count.saturating_sub(1));
        let bytes = self.document.as_ref().unwrap().lines.bytes().clone();
        for (i, start) in (span.start + top * w..span.end)
            .step_by(w)
            .take(count)
            .enumerate()
        {
            let line = rest(row(a, 1 + i as u16), 2);
            put(buf, line, format!("+{start:06}"), QUIET);
            for n in 0..w.min(span.end - start) {
                let index = start + n;
                let x = bytes.byte(index).unwrap();
                let style = if index == pos {
                    bold(FOCUS).bg(SELECT)
                } else {
                    Style::default().fg(TEXT)
                };
                let hex = part(line, (8 + 3 * n) as u16, 2);
                let glyph = part(line, (9 + 3 * w + n) as u16, 1);
                put(buf, hex, format!("{x:02X}"), style);
                put(
                    buf,
                    glyph,
                    if x.is_ascii_graphic() {
                        x as char
                    } else {
                        '·'
                    }
                    .to_string(),
                    style,
                );
                for r in [hex, glyph] {
                    self.bind(r, Action::Select(Pane::Bytes, index));
                }
            }
        }
        let note = if self.document.as_ref().unwrap().binary {
            "File offsets"
        } else {
            "No recorded mapping"
        };
        put(buf, rest(row(a, a.height - 1), 2), note, QUIET);
    }

    pub(super) fn flow_rows(&mut self, buf: &mut Buffer, p: &Pool, a: Rect) {
        let history = self.history_visible();
        let n = self.count();
        if !history && n == 0 && self.document.is_some() {
            self.raw_rows(buf, a);
            return;
        }
        let pos = self.page.choice;
        let tabs = history && a.width >= 47;
        let title = if tabs {
            "HISTORY".into()
        } else if history {
            format!("HISTORY  /  {}", self.history.layer.name())
        } else {
            format!("LINE {}   /   FLOW", self.page.line + 1)
        };
        self.title(buf, a, Pane::Flow, &title, &format!("{n}"));
        if tabs {
            use history::Layer::*;
            let mut x = 11;
            for layer in [All, Code, Runs, Data] {
                let label = format!(" {} ", layer.name());
                let style = if self.history.layer == layer {
                    bold(FOCUS).bg(SELECT)
                } else {
                    Style::default().fg(QUIET)
                };
                x += self.button(buf, rest(row(a, 0), x), &label, style, Action::Layer(layer)) + 1;
            }
        } else if history {
            self.bind(row(a, 0), Action::Key(Char('v')));
        } else if a.width as usize > title.width() + n.to_string().len() + 16 {
            self.button(
                buf,
                part(row(a, 0), a.width - 13, 8),
                "history",
                QUIET,
                Action::Key(Char('o')),
            );
        }
        if n == 0 {
            use history::Layer;
            let message = match self.history.layer {
                Layer::All if self.held.is_some() => "No events at this point",
                Layer::All if self.pending_entry(p).is_some() => "Reading selected file…",
                Layer::All => "Save a file here to begin",
                Layer::Code => "No code mapped here",
                Layer::Runs => "No reported executions",
                Layer::Data => "No recorded values",
            };
            put(buf, rest(row(a, 2.min(a.height - 1)), 2), message, QUIET);
            self.button(
                buf,
                rest(row(a, 4), 2),
                "v  Change layer",
                FOCUS,
                Action::Key(Char('v')),
            );
            self.button(
                buf,
                rest(row(a, 5), 2),
                "s  All Core records",
                FOCUS,
                Action::Key(Char('s')),
            );
            return;
        }
        let visible = self.window(buf, a, Pane::Flow, pos, Some(n));
        for (i, index) in visible.enumerate() {
            let (id, claim, file) = if history {
                let step = self.history.row(index).unwrap();
                (
                    p.id(step.target).unwrap(),
                    p.id(step.claim),
                    p.id(step.file),
                )
            } else {
                let w = self.matches[index];
                (w.target, w.claim, None)
            };
            let (r, ink) = self.item(buf, row(a, i as u16 + 1), Pane::Flow, index, index == pos);
            let last = index + 1 == n;
            let fork = if last { "└─" } else { "├─" };
            put(buf, r, fork, if index == pos { FOCUS } else { RULE });
            let r = rest(r, 3);
            let kind = tag(p, id);
            let tone = if kind == "VM" || kind == "RUN" {
                LIVE
            } else if kind == "gap" {
                WARN
            } else {
                QUIET
            };
            let used = put(buf, r, kind, tone);
            let r = rest(r, used.max(4) + 1);
            let badge = format!(" #{}", id.number());
            let size = badge.len() as u16;
            let mut text = caption(p, id);
            if kind == "VM" {
                if let Some((datum, arrow)) = transfer(p, id, self.painted) {
                    let name = view::clean(p.get(datum).unwrap().name);
                    let op = text.splitn(3, ' ').take(2).collect::<Vec<_>>().join(" ");
                    let value = if op.width() + name.width() + 3 <= r.width as usize {
                        name.as_str()
                    } else {
                        name.rsplit_once(" = ").map_or(name.as_str(), |(_, v)| v)
                    };
                    let op = if op.width() + 3 + value.width() > r.width as usize {
                        op.split_once(' ')
                            .map_or(op.as_str(), |(_, mnemonic)| mnemonic)
                    } else {
                        op.as_str()
                    };
                    let start = op.width() as u16 + 1;
                    let slot = r.width.saturating_sub(start + 2);
                    let shown = if value.width() > slot as usize {
                        "…"
                    } else {
                        value
                    };
                    text = format!("{op} {arrow} {shown}");
                    self.bind(
                        part(r, start, 2 + shown.width() as u16),
                        Action::Open(datum),
                    );
                }
            }
            if let Some(file) = file.filter(|f| *f != id && self.document.is_none()) {
                let name = p.get(file).unwrap().name.rsplit('/').next().unwrap();
                text = format!("{text}   {}", view::clean(name));
            }
            if r.width > size + 11
                && (kind != "VM" || r.width as usize >= text.width() + size as usize)
            {
                self.button(
                    buf,
                    rest(r, r.width - size),
                    &badge,
                    QUIET,
                    Action::Open(id),
                );
                put(buf, part(r, 0, r.width - size), text, ink);
            } else {
                put(buf, r, text, ink);
            }
            if let Some(edge) = claim {
                self.bind(part(row(a, i as u16 + 1), 2, 2), Action::Open(edge));
            }
        }
    }

    pub(super) fn stream_rows(&mut self, buf: &mut Buffer, p: &Pool, a: Rect) {
        let pos = self.page.position;
        let count = (self.page.query == Query::default()).then_some(self.painted as usize);
        self.title(
            buf,
            a,
            Pane::Stream,
            "STREAM",
            &format!("at #{}", self.painted),
        );
        let start = self.window(buf, a, Pane::Stream, pos, count).start;
        let slots = a.height.saturating_sub(1) as usize;
        let rows: smallvec::SmallVec<[Id; 32]> = if count.is_some() {
            (start..start + slots)
                .map_while(|i| self.stream_id(p, i))
                .collect()
        } else {
            p.select_at(&self.page.query, self.painted)
                .skip(start)
                .take(slots + 1)
                .collect()
        };
        if rows.is_empty() {
            put(buf, rest(row(a, 1), 2), "No matches. Esc clears.", QUIET);
        }
        for (i, &id) in rows.iter().take(slots).enumerate() {
            let (r, ink) = self.item(
                buf,
                row(a, i as u16 + 1),
                Pane::Stream,
                start + i,
                start + i == pos,
            );
            let subject = p.get(id).unwrap();
            let w = if r.width >= 46 { 12 } else { 7 };
            let badge = format!("#{:05}", id.number());
            let used = put(buf, r, badge, QUIET);
            let r = rest(r, used + 1);
            let tone = match subject.ty {
                "execution" => "live",
                "failure" => "fail",
                _ => "",
            };
            let color = if tone == "live" {
                LIVE
            } else if tone == "fail" {
                FAIL
            } else if subject.kind == Kind::Gap {
                WARN
            } else {
                QUIET
            };
            put(
                buf,
                part(r, 0, w - 1),
                if w < 12 {
                    tag(p, id)
                } else {
                    subject.kind.as_str()
                },
                color,
            );
            put(buf, rest(r, w), view::subject(p, subject), ink);
        }
        if count.is_none() {
            if start > 0 {
                put(buf, rest(row(a, 1), a.width - 1), "↑", QUIET);
            }
            if rows.len() > slots {
                put(buf, rest(row(a, a.height - 1), a.width - 1), "↓", QUIET);
            }
        }
    }
}
