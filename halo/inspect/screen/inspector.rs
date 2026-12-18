//! Bytes always come from the selected payload or a named field. The glyphs
//! of a formatted address are never substituted for the value at that address.
use super::{
    input::Action,
    pane::*,
    rows::{caption, snippet, tag},
    *,
};
use crossterm::event::KeyCode::Char;
use ratatui::{
    buffer::Buffer,
    style::{Modifier, Style},
};

impl Screen {
    pub(super) fn summary(&mut self, buf: &mut Buffer, p: &Pool, a: Rect) {
        let card = self.page.card;
        let Some(id) = card.id else { return };
        let payload = p.bytes(id);
        let b = match card.field {
            Some(n) => detail::fields(p, id)
                .get(n)
                .and_then(|f| f.bytes.get(card.byte))
                .copied(),
            None => payload.as_ref().and_then(|b| b.byte(card.byte)),
        };
        let bits = b.map_or_else(String::new, |x| format!(" {x:02X} {x:08b}  "));
        let used = put(buf, a, bits, FOCUS);
        put(
            buf,
            rest(a, used),
            format!("{}  {}", tag(p, id), caption(p, id)),
            TEXT,
        );
        self.bind(a, Action::Key(Char('b')));
    }

    pub(super) fn bytes_rows(&mut self, buf: &mut Buffer, p: &Pool, a: Rect) {
        let card = self.page.card;
        let Some(id) = card.id else {
            self.title(buf, a, Pane::Bytes, "INSPECT", "");
            put(buf, rest(row(a, 2), 2), "Select a record", QUIET);
            return;
        };
        let record = p.get(id).unwrap();
        let storage = card.field.map(|_| detail::fields(p, id));
        let field = storage.as_ref().and_then(|fs| fs.get(card.field.unwrap()));
        let payload = p.bytes(id);
        let count = field.map_or_else(
            || payload.as_ref().map_or(0, |b| b.len()),
            |f| f.bytes.len(),
        );
        let folder = record.kind == Kind::Directory;
        let string = field.map_or_else(
            || {
                if folder && record.name == "." {
                    self.project.clone()
                } else {
                    caption(p, id)
                }
            },
            |f| format!("{}   {}   {}", f.key, f.value, f.encoding),
        );
        let title = if field.is_some() {
            "FIELD"
        } else if folder {
            "FOLDER"
        } else {
            "BYTES"
        };
        self.title(
            buf,
            a,
            Pane::Bytes,
            &format!("{title}   #{}", id.number()),
            record.evidence.as_str(),
        );
        if a.height <= 2 {
            self.summary(buf, p, row(a, 1));
            return;
        }
        let mut y = 1;
        self.button(
            buf,
            rest(row(a, y), 2),
            &string,
            bold(TEXT),
            Action::Key(Char('f')),
        );
        y += 1;
        if a.height >= 7 {
            if let Some(f) = field {
                put(
                    buf,
                    rest(row(a, y), 2),
                    format!("Core field  ·  {}  ·  {count} B", f.encoding),
                    QUIET,
                );
            } else if let Some((space, pc)) = p.location(id) {
                let label = if p.get(space).unwrap().kind == Kind::Section {
                    "section"
                } else {
                    "image"
                };
                let text = format!("static  ·  {label} #{}+{pc:04x}", space.number());
                self.button(buf, rest(row(a, y), 2), &text, QUIET, Action::Open(space));
            } else if folder {
                let time = format!("observed +{} ms", record.nanos / 1_000_000);
                self.button(
                    buf,
                    rest(row(a, y), 2),
                    &time,
                    QUIET,
                    Action::Field(id, "time ns"),
                );
            } else if record.ty == "execution" {
                let line = rest(row(a, y), 2);
                let status = if self.next_step.is_some() {
                    "Replay  ·  2 steps/s"
                } else if line.width < 38 {
                    "pre-dispatch"
                } else {
                    "CPython  ·  pre-dispatch"
                };
                put(
                    buf,
                    line,
                    status,
                    if self.next_step.is_some() { WARN } else { LIVE },
                );
                if line.width >= 26 {
                    let mut x = line.width - 13;
                    let play = if self.next_step.is_some() {
                        "pause"
                    } else {
                        "play "
                    };
                    for (label, key) in [(" ‹ ", ','), (play, 'r'), (" › ", '.')] {
                        x += self.button(buf, rest(line, x), label, FOCUS, Action::Key(Char(key)));
                    }
                }
            } else if record.ty == "i64le" {
                put(buf, rest(row(a, y), 2), "Signed integer  ·  LE", QUIET);
            } else if let Some(r) = record.range {
                let label = format!("body {}  ·  [{}, {})", r.body, r.offset, r.offset + r.len);
                self.button(
                    buf,
                    rest(row(a, y), 2),
                    &label,
                    QUIET,
                    Action::Key(Char('f')),
                );
            } else {
                put(
                    buf,
                    rest(row(a, y), 2),
                    format!("{}  ·  {}", record.kind.as_str(), view::clean(record.ty)),
                    QUIET,
                );
            }
            y += 1;
        }
        if count == 0 {
            let message = if folder && field.is_none() {
                "Entries appear under Links"
            } else if field.is_some() || payload.is_some() {
                "Empty · 0 B"
            } else {
                "No payload recorded"
            };
            put(buf, rest(row(a, y), 2), message, QUIET);
            self.button(
                buf,
                rest(row(a, y + 1), 2),
                "f  Inspect Core fields",
                FOCUS,
                Action::Key(Char('f')),
            );
            return;
        }
        let delta = self
            .pin_at_cut()
            .filter(|_| field.is_none())
            .and_then(|old| view::compare(p, old, id));
        let reserved = if delta.is_some() && a.height >= 8 {
            1
        } else {
            0
        };
        if field.is_none()
            && (self.page.stream || self.page.inspecting || self.history_visible())
            && a.height >= 9
        {
            if let Some((_, line)) = source::origin(p, id, self.painted) {
                let name = view::clean(p.get(line).unwrap().name);
                self.button(buf, rest(row(a, y), 2), &name, FOCUS, Action::Open(line));
                y += 1;
                let b = p.bytes(line).unwrap();
                let text = snippet(&b, 0, b.len(), 4 * a.width as usize);
                self.button(
                    buf,
                    rest(row(a, y), 2),
                    text.trim(),
                    TEXT,
                    Action::Key(Char('g')),
                );
                y += 1;
            } else if matches!(
                record.kind,
                Kind::Line
                    | Kind::File
                    | Kind::Action
                    | Kind::Operation
                    | Kind::Diagnostic
                    | Kind::Field
                    | Kind::Type
                    | Kind::Ir
            ) {
                let b = payload.as_ref().unwrap();
                let text = snippet(b, card.byte, b.len(), 4 * a.width as usize);
                put(buf, rest(row(a, y), 2), text, TEXT);
                y += 1;
            }
        }
        let offset = card.byte.min(count - 1);
        let stride = if a.width >= 34 { 2 } else { 1 };
        let start = 14;
        let dec = start + stride * 8 + 1;
        if y + 1 + reserved < a.height {
            let label = row(a, y);
            put(
                buf,
                rest(label, 2),
                if offset >= 10_000_000 {
                    "Hex off"
                } else {
                    "Offset"
                },
                QUIET,
            );
            put(buf, rest(label, 10), "Hex", QUIET);
            for i in 0..8 {
                let pos = part(label, start + i * stride, 1);
                put(
                    buf,
                    pos,
                    (7 - i).to_string(),
                    if 7 - i == card.bit as u16 {
                        FOCUS
                    } else {
                        QUIET
                    },
                );
                self.bind(pos, Action::Bit(card.byte, (7 - i) as usize));
            }
            if dec + 3 <= a.width {
                put(buf, rest(label, dec), "Dec", QUIET);
            }
            y += 1;
        }
        let slots = a.height.saturating_sub(y + reserved);
        let rows = Rect::new(a.x, a.y + y, a.width, slots);
        let top = offset
            .saturating_sub(slots as usize / 2)
            .min(count.saturating_sub(slots as usize));
        for i in 0..slots.min((count - top).min(u16::MAX as usize) as u16) {
            let pos = top + i as usize;
            let r = row(rows, i);
            let byte = field.map_or_else(
                || payload.as_ref().unwrap().byte(pos).unwrap(),
                |f| f.bytes[pos],
            );
            let selected = pos == offset;
            self.item(buf, r, Pane::Bytes, pos, selected);
            let addr = if offset >= 10_000_000 {
                format!("{pos:08X}")
            } else {
                format!("+{pos:06}")
            };
            put(
                buf,
                part(r, 2, 8),
                addr,
                if selected { FOCUS } else { QUIET },
            );
            put(
                buf,
                rest(r, 10),
                format!("{byte:02X}"),
                if selected {
                    bold(FOCUS)
                } else {
                    Style::default().fg(TEXT)
                },
            );
            for col in 0..8 {
                let n = 7 - col as usize;
                let on = byte & (1 << n) != 0;
                let area = part(r, start + col * stride, stride);
                let ink = if selected && n == card.bit {
                    bold(BASE).bg(FOCUS).add_modifier(Modifier::UNDERLINED)
                } else if on {
                    bold(TEXT)
                } else {
                    Style::default().fg(QUIET)
                };
                put(buf, area, if on { "1" } else { "0" }, ink);
                self.bind(area, Action::Bit(pos, n));
            }
            if dec + 3 <= a.width {
                put(buf, rest(r, dec), format!("{byte:>3}"), QUIET);
            }
        }
        if let Some(delta) = delta.filter(|_| reserved > 0) {
            let delta = if a.width < 45 {
                delta
                    .replace("BYTE ", "+")
                    .replace("   ", " ")
                    .replace("  ", " ")
                    .replace(" -> ", "→")
            } else {
                delta
            };
            self.button(
                buf,
                rest(row(a, a.height - 1), 1),
                &delta,
                FOCUS,
                Action::Open(self.pin_at_cut().unwrap()),
            );
        } else if count - top < slots as usize {
            let line = row(a, y + (count - top) as u16);
            let x = field.map_or_else(
                || payload.as_ref().unwrap().byte(offset).unwrap(),
                |f| f.bytes[offset],
            );
            let value = (x >> card.bit) & 1;
            let label = format!(
                "bit {} = {value}    byte {} / {count}",
                card.bit,
                offset + 1
            );
            self.button(buf, rest(line, 2), &label, FOCUS, Action::Key(Char(']')));
            if record.ty == "execution"
                && field.is_none()
                && a.height as usize >= y as usize + count + 3
            {
                let track = Rect::new(a.x + 2, a.bottom() - 2, a.width.saturating_sub(4), 2);
                self.timeline(buf, p, track, id);
            }
        }
        self.panels.last_mut().unwrap().1 = rows;
    }

    pub(super) fn link_rows(&mut self, buf: &mut Buffer, p: &Pool, a: Rect, fields: bool) {
        let card = self.page.card;
        let pane = if fields { Pane::Fields } else { Pane::Links };
        let title = if fields { "FIELDS" } else { "LINKS" };
        self.title(
            buf,
            a,
            pane,
            title,
            if fields { "f  links" } else { "f  fields" },
        );
        self.bind(
            rest(row(a, 0), a.width.saturating_sub(10)),
            Action::Key(Char('f')),
        );
        let Some(id) = card.id else { return };
        if fields {
            let entries = detail::fields(p, id);
            let pos = card.field.unwrap();
            if a.width >= 29 && entries[pos].filter().is_some() {
                self.button(
                    buf,
                    part(row(a, 0), a.width - 20, 8),
                    "x find",
                    FOCUS,
                    Action::Key(Char('x')),
                );
            }
            let visible = self.window(buf, a, pane, pos, Some(entries.len()));
            for (i, n) in visible.enumerate() {
                let f = &entries[n];
                let (r, ink) = self.item(buf, row(a, i as u16 + 1), pane, n, n == pos);
                put(buf, r, f.key, QUIET);
                let r = rest(r, 11);
                if let Some(id) = f.target {
                    self.button(buf, r, &format!("{} →", f.value), ink, Action::Open(id));
                } else {
                    put(buf, r, &f.value, ink);
                }
            }
            return;
        }
        let slots = a.height.saturating_sub(1) as usize;
        let top = self.window(buf, a, pane, card.edge, None).start;
        let links = detail::links(p, id, self.painted, top, slots + 1);
        if links.is_empty() {
            put(buf, rest(row(a, 1), 2), "No recorded connections", QUIET);
        }
        for (i, hop) in links.iter().take(slots).enumerate() {
            let target = hop.target;
            let (r, ink) = self.item(
                buf,
                row(a, i as u16 + 1),
                pane,
                top + i,
                top + i == card.edge,
            );
            let label = match hop.via {
                ">" => "→",
                "<" => "←",
                _ => "↗",
            };
            self.button(buf, part(r, 0, 2), label, FOCUS, Action::Follow(top + i));
            let mut used = 2;
            let role = hop.claim.map(|e| p.get(e).unwrap());
            let key = role.map_or(hop.via, |r| match (r.name, hop.via) {
                ("trace-order", ">") => "next",
                ("trace-order", "<") => "previous",
                ("source-sha256", _) => "source",
                _ if p.get(target).unwrap().kind == Kind::Data => r.ty,
                _ => r.name,
            });
            let text = tail(&view::clean(key), if a.width >= 39 { 13 } else { 8 });
            used += put(buf, part(r, used, 13), text, QUIET).max(7) + 1;
            if let Some(edge) = hop.claim {
                self.bind(part(r, 2, used - 2), Action::Open(edge));
            }
            let details = format!("#{} {}", target.number(), caption(p, target));
            put(buf, rest(r, used), details, ink);
        }
        if top > 0 {
            put(buf, rest(row(a, 1), a.width - 1), "↑", QUIET);
        }
        if links.len() > slots {
            put(buf, rest(row(a, a.height - 1), a.width - 1), "↓", QUIET);
        }
    }
}
