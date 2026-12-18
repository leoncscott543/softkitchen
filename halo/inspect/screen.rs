//! Keyboard viewport. A held frame fixes a publication boundary, never a pool lock.
use super::{Feed, view};
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    execute, queue,
    style::{Print, ResetColor},
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
mod pane;
#[cfg(test)]
mod tests;
use halo_core::{Id, Kind, Pool, Query};
use std::{
    io::{self, Write},
    sync::atomic::Ordering,
    time::Duration,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const FRAME: Duration = Duration::from_millis(33);

#[derive(Default)]
struct Screen {
    filter: String,
    query: Query,
    edit: Option<String>,
    error: Option<String>,
    held: Option<u32>,
    pin: Option<Id>,
    position: usize,
    trail: Vec<Card>,
    help: bool,
}

struct Card {
    id: Id,
    byte: usize,
    edge: usize,
}

fn cells(s: &str) -> usize {
    if s.is_ascii() { s.len() } else { s.width() }
}

fn prefix(text: &str, mut left: usize) -> usize {
    if text.is_ascii() {
        return left.min(text.len());
    }
    for (i, c) in text.char_indices() {
        let Some(rem) = left.checked_sub(c.width().unwrap_or(0)) else {
            return i;
        };
        left = rem;
    }
    text.len()
}

fn fit(mut s: String, width: usize) -> String {
    if cells(&s) > width {
        s.truncate(prefix(&s, width.saturating_sub(1)));
        if width > 0 {
            s.push('~');
        }
    }
    s
}

fn padded(text: String, width: usize) -> String {
    let mut s = fit(text, width);
    let padding = width.saturating_sub(cells(&s));
    s.extend(std::iter::repeat_n(' ', padding));
    s
}

impl Screen {
    fn cut(&self, p: &Pool) -> u32 {
        self.held
            .unwrap_or(p.len())
            .min(self.query.at.unwrap_or(u32::MAX))
    }

    fn open(&mut self, id: Id) {
        self.trail.push(Card {
            id,
            byte: 0,
            edge: 0,
        });
    }

    fn submit(&mut self, p: &Pool, text: String) -> Result<(), String> {
        if text.starts_with('#') {
            let id = view::resolve(p, &text, self.cut(p))
                .ok_or("unknown record or address at this position")?;
            self.held.get_or_insert(p.len());
            self.open(id);
        } else {
            self.query = Query::parse(&text)?;
            self.filter = text;
            self.position = 0;
            self.trail.clear();
        }
        Ok(())
    }

    fn input(&mut self, p: &Pool, key: KeyEvent, height: usize) -> bool {
        use KeyCode::*;
        if key.kind == KeyEventKind::Release {
            return true;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == Char('c') {
            return false;
        }
        self.error = None;
        if let Some(text) = &mut self.edit {
            match key.code {
                Esc => self.edit = None,
                Enter => {
                    let filter = text.clone();
                    if let Err(e) = self.submit(p, filter) {
                        self.error = Some(e);
                    } else {
                        self.edit = None;
                    }
                }
                Backspace => {
                    text.pop();
                }
                Char('u') if ctrl => text.clear(),
                Char(c) if !c.is_control() && text.len() < 512 => text.push(c),
                _ => {}
            }
            return true;
        }
        if self.help {
            self.help = false;
            return true;
        }
        let step = height.saturating_sub(6).max(1);
        let cut = self.cut(p);
        match key.code {
            Char('q') => return false,
            Char('p') => {
                if self.pin.take().is_none() {
                    let id = self
                        .trail
                        .last()
                        .map(|card| card.id)
                        .or_else(|| p.select_at(&self.query, self.cut(p)).nth(self.position));
                    self.pin =
                        id.filter(|&n| p.get(n).is_some_and(|r| r.kind == Kind::Instruction));
                    if self.pin.is_none() {
                        self.error = Some("choose an instruction to pin".into());
                    }
                }
            }
            Char('?') => self.help = true,
            Char('/') => self.edit = Some(String::new()),
            Char(' ') if self.held.is_none() => self.held = Some(p.len()),
            Char(' ') | End => {
                self.held = None;
                self.trail.clear();
                self.position = 0;
            }
            Esc | Backspace => {
                if self.trail.pop().is_none() {
                    self.position = 0;
                    self.query = Query::default();
                    self.filter.clear();
                }
            }
            _ if !self.trail.is_empty() => {
                let card = self.trail.last_mut().unwrap();
                match key.code {
                    Left => card.byte = card.byte.saturating_sub(1),
                    Right => {
                        if let Some(r) = p.get(card.id).unwrap().range {
                            card.byte = (card.byte + 1).min((r.len as usize).saturating_sub(1));
                        }
                    }
                    Up | PageUp => {
                        card.edge = card
                            .edge
                            .saturating_sub(if key.code == Up { 1 } else { step })
                    }
                    Down | PageDown => {
                        let n = if key.code == Down { 1 } else { step };
                        card.edge += view::neighbors(p, card.id, cut, card.edge + 1, n).len();
                    }
                    Enter => {
                        if let Some((next, _)) =
                            view::neighbors(p, card.id, cut, card.edge, 1).first()
                        {
                            self.open(*next);
                        }
                    }
                    _ => {}
                }
            }
            Up | Down | PageUp | PageDown | Home | Enter => {
                self.held.get_or_insert(p.len());
                match key.code {
                    Home => self.position = 0,
                    Up | PageUp => {
                        self.position =
                            self.position
                                .saturating_sub(if key.code == Up { 1 } else { step })
                    }
                    Down | PageDown => {
                        let n = if key.code == Down { 1 } else { step };
                        self.position += p
                            .select_at(&self.query, self.cut(p))
                            .skip(self.position + 1)
                            .take(n)
                            .count();
                    }
                    Enter => {
                        let selected = p.select_at(&self.query, self.cut(p)).nth(self.position);
                        if let Some(id) = selected {
                            self.open(id);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        true
    }

    fn frame(&self, feed: &Feed, p: &Pool, width: usize, height: usize) -> Vec<String> {
        let width = width.saturating_sub(1);
        if height < 7 || width < 26 {
            return vec![fit("HALO  enlarge terminal".into(), width)];
        }
        let cut = self.cut(p);
        let state = feed.status.lock().unwrap().clone();
        let holding = self.held.is_some() || cut < p.len();
        let mode = if holding {
            format!("HOLD  +{:06}   {state:<9}", p.len() - cut)
        } else {
            format!("LIVE            {state:<9}")
        };
        let s = p.stats();
        let gaps = p.count(&Query {
            kind: Some(Kind::Gap),
            ..Query::default()
        });
        let gap_info = if gaps == 0 {
            "gaps 0".to_owned()
        } else {
            format!("gaps {gaps}    unresolved paths {}", s.path_gaps)
        };
        let split = pane::split(width, height);
        let kib = s.unique_bytes.div_ceil(1024);
        let header = match width {
            95.. => format!(
                "  HALO  /  CORE     {mode}    {:08} rows   {:06} files  {kib:>7} KiB",
                s.records, s.files
            ),
            79.. => format!(
                " HALO / CORE  {mode} {:08} rows  {:06} files {kib:>6} KiB",
                s.records, s.files
            ),
            55.. => format!(" HALO  {mode}  {:08} rows", s.records),
            _ => format!(
                "HALO {} {state:<8} {:08}",
                if holding { "HOLD" } else { "LIVE" },
                s.records
            ),
        };
        let mut lines = vec![
            header,
            format!(
                "  / {}     {gap_info}    excluded {}    lost hints {}",
                if self.filter.is_empty() {
                    "all".into()
                } else {
                    view::clean(&self.filter)
                },
                feed.excluded.load(Ordering::Relaxed),
                feed.lost.load(Ordering::Relaxed)
            ),
        ];
        let retries = feed.retries.load(Ordering::Relaxed);
        if retries != 0 {
            lines[1].push_str(&format!("    retries {retries}"));
        }
        if let Some(id) = self.pin {
            lines[1].push_str(&format!("    pin #{}", id.number()));
        }
        let mut footer =
            "  [Space] hold/live   [Enter] inspect   [p] pin   [/] filter   [?] help   [q] quit";
        if self.help {
            lines.push("  Keys".into());
            lines.extend(
                [
                    "  Up/down or PgUp/PgDn   Move and hold the stream",
                    "  Enter   Inspect a row or follow a connection",
                    "  Left/right   Step through bytes    Esc   Back",
                    "  p   Pin or clear an instruction for comparison",
                    "  /   Filter or jump to #ID or #IMAGE+HEX",
                    "  Space   Hold/resume    End   Live    q   Quit",
                    "",
                ]
                .into_iter()
                .map(str::to_owned),
            );
            lines.extend(view::HELP.iter().map(|s| format!("  {s}")));
        } else if let Some(left) = split {
            lines.push("-".repeat(width));
            lines.extend(self.wide(p, cut, left, width - left - 4, height - 5));
            if !self.trail.is_empty() {
                footer = "  [Enter] follow   [Esc] back   [left/right] byte   [Space] live   [/] filter   [q] quit";
            }
        } else if let Some(card) = self.trail.last() {
            for line in view::describe(p, card.id, card.byte, width - 2) {
                lines.push(format!("  {line}"));
            }
            if let Some(delta) = self.pin.and_then(|old| view::compare(p, old, card.id)) {
                lines.push(format!("  {delta}"));
            }
            let available = height.saturating_sub(lines.len() + 3).max(1);
            let start = card.edge.saturating_sub(available - 1);
            lines.push(format!("  CONNECTIONS  #{:08}", card.id.number()));
            let adjacent = view::neighbors(p, card.id, cut, start, available);
            if adjacent.is_empty() {
                lines.push("  No recorded connections".into());
            }
            for (i, (_, edge)) in adjacent.iter().enumerate() {
                lines.push(format!(
                    "{} {edge}",
                    if start + i == card.edge { '>' } else { ' ' }
                ));
            }
            footer = " [Enter] follow   [Esc] back   [left/right] byte   [Space] live";
        } else {
            let slots = height - 5;
            let start = self.position.saturating_sub(slots - 1);
            let ids: Vec<_> = p
                .select_at(&self.query, self.cut(p))
                .skip(start)
                .take(slots + 1)
                .collect();
            let more = ids.len() > slots;
            let heading = if width >= 80 {
                "  ID         KIND         TYPE           SUBJECT"
            } else if width >= 48 {
                "  ID         KIND         SUBJECT"
            } else {
                "  ID         SUBJECT"
            };
            lines.push(heading.to_owned());
            if ids.is_empty() {
                lines.push(if self.filter.is_empty() {
                    "  Waiting for the first record".into()
                } else {
                    "  No matches. Esc clears the filter.".into()
                });
            }
            for (i, &id) in ids.iter().take(slots).enumerate() {
                let r = p.get(id).unwrap();
                let mark = if start + i == self.position { '>' } else { ' ' };
                let mut line = format!("{mark} #{:08}  ", id.number());
                if width >= 48 {
                    line.push_str(&format!("{:<11}  ", r.kind.as_str()));
                }
                if width >= 80 {
                    line.push_str(&padded(view::clean(r.ty), 13));
                    line.push_str("  ");
                }
                line.push_str(&view::subject(p, r));
                let flag = if i == 0 && start > 0 {
                    '^'
                } else if i + 1 == slots && more {
                    'v'
                } else {
                    ' '
                };
                lines.push(format!("{}{flag}", padded(line, width - 1)));
            }
        }
        lines.truncate(height - 2);
        lines.resize(height - 2, String::new());
        lines.push("-".repeat(width));
        let prompt = if let Some(error) = &self.error {
            format!(" ! {}   Esc cancels", view::clean(error))
        } else if let Some(edit) = &self.edit {
            let edit = view::clean(edit);
            let mut left = width - 5;
            let mut start = edit.len();
            for (i, c) in edit.char_indices().rev() {
                let Some(rest) = left.checked_sub(c.width().unwrap_or(0)) else {
                    break;
                };
                left = rest;
                start = i;
            }
            format!(" / {}_", &edit[start..])
        } else if self.help {
            " [any key] back".into()
        } else if width < 65 {
            if self.trail.is_empty() {
                " / filter  ? keys  q quit".into()
            } else {
                " Enter follow  Esc back".into()
            }
        } else if width < footer.len() {
            if self.trail.is_empty() {
                " Space hold/live  Enter open  p pin  / filter  ? keys  q quit".into()
            } else {
                " Enter follow  Esc back  left/right byte  Space live  q quit".into()
            }
        } else {
            footer.into()
        };
        lines.push(prompt);
        lines.into_iter().map(|s| fit(s, width)).collect()
    }
}

struct Terminal;
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), ResetColor, Show, LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

pub(super) fn run(
    feed: &Feed,
    index: &mut halo_core::Reader,
    filter: &str,
    query: Query,
) -> io::Result<()> {
    terminal::enable_raw_mode()?;
    let _guard = Terminal;
    let mut out = io::BufWriter::new(io::stdout());
    execute!(out, EnterAlternateScreen, Hide, Clear(ClearType::All))?;
    let color = std::env::var_os("NO_COLOR").is_none();
    let mut screen = Screen {
        filter: filter.into(),
        query,
        ..Screen::default()
    };
    let mut size = terminal::size()?;
    let mut prev = Vec::new();
    let mut last = None;
    while !feed.done.load(Ordering::Acquire) && !feed.stopping() {
        let w = size.0 as usize;
        let h = size.1 as usize;
        let next = {
            index.advance(512);
            let p = index.pool();
            let state = (
                p.len(),
                feed.status.lock().unwrap().clone(),
                feed.lost.load(Ordering::Relaxed),
                feed.excluded.load(Ordering::Relaxed),
                feed.retries.load(Ordering::Relaxed),
            );
            if last.as_ref() == Some(&state) {
                None
            } else {
                last = Some(state);
                Some(screen.frame(feed, p, w, h))
            }
        };
        if let Some(lines) = next {
            for (i, line) in lines.iter().enumerate() {
                if prev.get(i) == Some(line) {
                    continue;
                }
                queue!(out, MoveTo(0, i as u16), Clear(ClearType::CurrentLine))?;
                if color {
                    pane::paint(&mut out, i, line, w.saturating_sub(1), h)?;
                } else {
                    queue!(out, Print(line))?;
                }
            }
            out.flush()?;
            prev = lines;
        }
        if event::poll(FRAME)? {
            match event::read()? {
                Event::Key(key) => {
                    if !screen.input(index.pool(), key, h) {
                        break;
                    }
                    last = None;
                }
                Event::Resize(w, h) => {
                    size = (w, h);
                    queue!(out, Clear(ClearType::All))?;
                    prev.clear();
                    last = None;
                }
                _ => {}
            }
        }
    }
    Ok(())
}
