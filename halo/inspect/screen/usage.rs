//! A stable copy of the last visible header. Inspecting a counter neither
//! changes the explorer's cut nor invents a record in the project.
use super::{
    Screen, detail,
    input::{Action, moved},
    pane::*,
};
use crossterm::event::KeyCode::{self, *};
use ratatui::{buffer::Buffer, layout::Rect, style::Style};

#[derive(Default)]
pub(super) struct Usage {
    pub open: bool,
    pub totals: detail::Totals,
    pub through: u32,
    pub selected: usize,
    pub byte: usize,
    pub bit: usize,
}

impl Usage {
    pub fn input(&mut self, key: KeyCode) -> bool {
        match key {
            Char('q') => return false,
            Esc | Char('u') | Backspace => self.open = false,
            Up | Down | Char('j' | 'k') | PageUp | PageDown | Home | End => {
                let step = match key {
                    Home => isize::MIN,
                    End => isize::MAX,
                    PageUp => -5,
                    PageDown => 5,
                    Up | Char('k') => -1,
                    _ => 1,
                };
                self.selected = moved(self.selected, step, self.totals.len());
            }
            Left => self.byte = self.byte.saturating_sub(1),
            Right => self.byte = (self.byte + 1).min(7),
            Char('[') => self.bit = (self.bit + 1) % 8,
            Char(']') => self.bit = (self.bit + 7) % 8,
            _ => {}
        }
        true
    }
}

impl Screen {
    pub(super) fn totals(&mut self, buf: &mut Buffer, body: Rect) {
        self.hits.clear();
        let width = body.width.min(99);
        let area = part(body, (body.width - width) / 2, width);
        let wide = width >= 76;
        let col = if wide { width - 35 } else { width };
        let n = self.usage.selected;
        let (key, value) = self.usage.totals[n];
        let first = self.usage.byte;
        let bit = self.usage.bit;
        let bytes = value.to_le_bytes();
        let heading = format!("  Totals at #{}", self.usage.through);
        put(buf, row(area, 0), heading, bold(WARN));
        let top = u16::from(area.height >= 5) + 1;
        let rows = area.height.saturating_sub(top + if wide { 0 } else { 3 }) as usize;
        let len = self.usage.totals.len();
        let start = n.saturating_sub(rows / 2).min(len.saturating_sub(rows));
        for (j, i) in (start..len).take(rows).enumerate() {
            let (name, count) = self.usage.totals[i];
            let r = part(row(area, top + j as u16), 0, col.saturating_sub(2));
            let style = if i == n {
                bold(FOCUS).bg(SELECT)
            } else {
                Style::default().fg(TEXT)
            };
            buf.set_style(r, style);
            let text = count.to_string();
            let offset = r.width.saturating_sub(text.len() as u16 + 1);
            let name = format!("{} {name}", if i == n { "›" } else { " " });
            put(buf, part(r, 0, offset.saturating_sub(1)), name, style);
            put(buf, rest(r, offset), text, style);
            self.bind(r, Action::Counter(i));
        }
        let (x, y, show) = if wide {
            put(
                buf,
                rest(row(area, 0), col),
                "u64 LE   Hex    7 6 5 4 3 2 1 0",
                QUIET,
            );
            (col, top, (area.height - top).min(8) as usize)
        } else {
            let description = format!(" {key}  {value}");
            put(
                buf,
                row(area, area.height.saturating_sub(3)),
                description,
                FOCUS,
            );
            (1, area.height.saturating_sub(2).max(1), 1)
        };
        let start = first.saturating_sub(show / 2).min(8 - show);
        for (j, i) in (start..8).take(show).enumerate() {
            let r = rest(row(area, y + j as u16), x);
            let ink = if i == first { FOCUS } else { TEXT };
            let label = if wide {
                format!("Byte {i}   {:02X}", bytes[i])
            } else {
                format!("+{i} {:02X}", bytes[i])
            };
            self.button(buf, r, &label, ink, Action::Bit(i, bit));
            let bits = if wide { 16 } else { 7 };
            for k in 0..8 {
                let style = if i == first && k == bit {
                    bold(BASE)
                        .bg(FOCUS)
                        .add_modifier(ratatui::style::Modifier::UNDERLINED)
                } else {
                    Style::default().fg(ink)
                };
                let b = (bytes[i] >> k) & 1;
                let cell = part(r, bits + 2 * (7 - k as u16), 1);
                self.button(buf, cell, &b.to_string(), style, Action::Bit(i, k));
            }
        }
        let line = if wide { top + 8 } else { area.height - 1 };
        let note = format!("bit {bit} = {}   ·   u64 LE", (bytes[first] >> bit) & 1);
        put(buf, rest(row(area, line), x), note, FOCUS);
        if wide && line + 3 < area.height {
            put(
                buf,
                rest(row(area, line + 2), x),
                "Snapshot of the live totals",
                QUIET,
            );
            put(
                buf,
                rest(row(area, line + 3), x),
                "Close and reopen to refresh",
                QUIET,
            );
        }
    }
}
