//! The keyboard, pointer and action hints all use the same transitions.
use super::*;
use crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Position;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Divider {
    Tree,
    Inspect,
    Source,
    Scroll(Pane),
    Timeline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Select(Pane, usize),
    Focus(Pane),
    Key(KeyCode),
    ToggleTree(usize),
    Scroll(Pane, usize),
    Bit(usize, usize),
    Query(&'static str),
    Find,
    Choose(usize),
    Counter(usize),
    Seek(Id),
    Layer(history::Layer),
    Open(Id),
    Field(Id, &'static str),
    Follow(usize),
    Back(usize),
    Resize(Divider),
}

pub(super) fn moved(i: usize, delta: isize, len: usize) -> usize {
    i.saturating_add_signed(delta).min(len.saturating_sub(1))
}

impl Screen {
    fn hold(&mut self) {
        self.held.get_or_insert(self.painted);
    }

    pub(super) fn push(&mut self) {
        self.hold();
        self.trail.push(self.page.clone());
    }

    fn open(&mut self, id: Id, byte: usize) {
        if id.number() > self.painted {
            return;
        }
        self.push();
        self.page.inspecting = true;
        self.page.card = Card {
            id: Some(id),
            byte,
            ..Card::default()
        };
        self.page.focus = Pane::Links;
    }

    fn resume(&mut self) {
        if let Some(first) = self.trail.first() {
            self.page = first.clone();
        }
        self.trail.clear();
        self.held = None;
        if self.page.query.at.take().is_some() {
            // Keep a quoted name containing " at=" intact.
            let mut quoted = false;
            self.page.filter = self
                .page
                .filter
                .split(|c: char| {
                    if c == '"' {
                        quoted = !quoted;
                    }
                    !quoted && c.is_whitespace()
                })
                .filter(|s| !s.is_empty() && !s.replace('"', "").starts_with("at="))
                .collect::<Vec<_>>()
                .join(" ");
        }
        self.page.exact = None;
        self.page.stepping = false;
        self.page.inspecting = false;
        self.page.position = 0;
        if self.history_visible() {
            self.page.choice = 0;
        }
        self.mapped = None;
        if self.page.stream {
            self.focus(Pane::Stream);
        }
    }

    fn back(&mut self) {
        if let Some(old) = self.trail.pop() {
            self.page = old;
        } else if self.page.stream {
            self.page = self.explorer.take().unwrap_or_default();
        } else if self.page.history {
            self.page.history = false;
            self.page.choice = 0;
            self.page.focus = if self.document.is_some() {
                Pane::Source
            } else {
                Pane::Tree
            };
        } else if self.page.focus == Pane::Tree {
            self.tree.left();
        } else {
            self.focus(match self.page.focus {
                Pane::Flow | Pane::Source if self.document.is_none() => Pane::Tree,
                Pane::Flow => Pane::Source,
                Pane::Source => Pane::Tree,
                _ if self.count() != 0 => Pane::Flow,
                _ if self.document.is_some() => Pane::Source,
                _ => Pane::Tree,
            });
        }
    }

    fn focus(&mut self, pane: Pane) {
        let pane = match pane {
            Pane::Source if self.document.is_none() => Pane::Tree,
            Pane::Flow if self.page.stream => Pane::Stream,
            pane => pane,
        };
        if matches!(pane, Pane::Tree | Pane::Source | Pane::Flow | Pane::Stream) {
            if self.page.inspecting {
                while let Some(previous) = self.trail.pop() {
                    self.page = previous;
                    if !self.page.inspecting {
                        break;
                    }
                }
            }
            if pane == Pane::Tree && self.page.stream {
                self.page = self.explorer.take().unwrap_or_default();
            }
            if pane == Pane::Tree && self.page.exact.is_some() {
                self.page.exact = None;
                self.trail.clear();
            }
        }
        let card = &mut self.page.card;
        if pane == Pane::Fields && card.field.is_none() {
            card.field = Some(0);
            card.payload_byte = card.byte;
            card.byte = 0;
        } else if !matches!(pane, Pane::Fields | Pane::Bytes) && card.field.take().is_some() {
            card.byte = card.payload_byte;
        }
        self.page.focus = pane;
    }

    fn cycle(&mut self, reverse: bool) {
        use Pane::*;
        let order: &[Pane] = if self.page.inspecting {
            &[Links, Fields, Bytes]
        } else if self.page.stream {
            &[Stream, Bytes, Links, Fields]
        } else if self.history_visible() {
            &[Tree, Flow, Bytes, Links, Fields]
        } else if self.matches.is_empty() {
            &[Tree, Source, Bytes, Links, Fields]
        } else {
            &[Tree, Source, Flow, Bytes, Links, Fields]
        };
        let n = order
            .iter()
            .position(|p| *p == self.page.focus)
            .unwrap_or(0);
        self.focus(order[(n + if reverse { order.len() - 1 } else { 1 }) % order.len()]);
    }

    pub(super) fn submit(&mut self, p: &Pool, text: String) -> Result<(), String> {
        if text.starts_with('#') {
            let (id, byte, bit) =
                view::point(p, &text, self.painted).ok_or("unknown record, address or bit here")?;
            self.open(id, byte);
            if let Some(bit) = bit {
                self.page.card.bit = bit;
                self.focus(Pane::Bytes);
            }
        } else {
            let query = Query::parse(&text)?;
            if !self.page.stream {
                self.explorer = Some(self.trail.first().unwrap_or(&self.page).clone());
            }
            self.page = Page {
                focus: Pane::Stream,
                filter: text,
                query,
                stream: true,
                ..Page::default()
            };
            self.trail.clear();
        }
        Ok(())
    }

    pub(super) fn preset(&mut self, p: &Pool, filter: &str) {
        if self.page.query.at.is_some() {
            self.hold();
        }
        self.submit(p, filter.to_owned()).expect("known query");
    }

    pub(super) fn layer(&mut self, layer: history::Layer) {
        if self.page.stream {
            self.focus(Pane::Tree);
        }
        self.focus(Pane::Flow);
        self.page.history = true;
        self.page.choice = 0;
        self.history.select(layer);
    }

    fn go_source(&mut self, p: &Pool) {
        let Some(id) = self.page.card.id else { return };
        let origin = source::origin(p, id, self.painted);
        let (file, offset) = if let Some((file, line)) = origin {
            (file, p.get(line).unwrap().range.unwrap().offset as usize)
        } else if p.get(id).unwrap().kind == Kind::File {
            (
                id,
                if self.page.card.field.is_some() {
                    self.page.card.payload_byte
                } else {
                    self.page.card.byte
                },
            )
        } else {
            self.error = Some("no recorded source for this row".into());
            return;
        };
        self.push();
        self.visit_source(p, id, file, offset, false);
    }

    pub(super) fn visit_source(
        &mut self,
        p: &Pool,
        id: Id,
        file: Id,
        offset: usize,
        stepping: bool,
    ) {
        let same = self.document.as_ref().is_some_and(|d| d.id == file);
        let keep = same && stepping && self.page.stepping;
        self.page = Page {
            exact: Some(file),
            stepping,
            focus: if stepping { Pane::Flow } else { Pane::Source },
            line: if same { self.page.line } else { 0 },
            tops: if keep {
                self.page.tops
            } else {
                Default::default()
            },
            ..Page::default()
        };
        self.source(p);
        self.page.line = self.document.as_mut().unwrap().index_at(offset);
        self.source(p);
        let is_data = p.get(id).unwrap().kind == Kind::Data;
        self.page.choice = self
            .matches
            .iter()
            .position(|w| {
                w.target == id
                    || w.claim == Some(id)
                    || (is_data
                        && rows::transfer(p, w.target, self.painted)
                            .is_some_and(|(data, _)| data == id))
            })
            .unwrap_or(0);
    }

    fn active_link(&self, p: &Pool) -> Option<detail::Hop> {
        let card = &self.page.card;
        detail::links(p, card.id?, self.painted, card.edge, 1).pop()
    }

    fn enter(&mut self, p: &Pool) {
        use Pane::*;
        let card = self.page.card;
        match self.page.focus {
            Tree if self
                .tree
                .row(self.tree.selected())
                .is_some_and(|r| r.directory) =>
            {
                self.tree.toggle()
            }
            Tree if self.document.is_some() => self.focus(Source),
            Tree if self.pending_entry(p).is_some() => {
                if self.held.is_some() {
                    self.error = Some("held before file read · End returns live".into());
                } else {
                    self.page.awaiting = self.pending_entry(p).map(|id| (id, 0));
                }
            }
            Source => self.focus(if self.matches.is_empty() { Bytes } else { Flow }),
            Links => {
                if let Some(link) = self.active_link(p) {
                    self.follow(p, link);
                }
            }
            Fields => {
                if let Some(id) = card.id.and_then(|id| {
                    detail::fields(p, id)
                        .get(card.field?)
                        .and_then(|f| f.target)
                }) {
                    self.open(id, 0);
                } else {
                    self.focus(Bytes);
                }
            }
            Bytes => self.focus(Links),
            _ => {
                if let Some(id) = card.id {
                    self.open(id, card.byte);
                }
            }
        }
    }

    fn follow(&mut self, p: &Pool, link: detail::Hop) {
        let card = self.page.card;
        let offset = link.offset(p, card.id.unwrap(), card.byte);
        self.open(link.target, offset.unwrap_or(0));
        if offset.is_some() {
            self.page.card.bit = card.bit;
        }
    }

    fn byte_count(&self, p: &Pool) -> usize {
        let card = self.page.card;
        let Some(id) = card.id else { return 0 };
        if let Some(n) = card.field {
            return detail::fields(p, id)
                .get(n)
                .map_or(0, |field| field.bytes.len());
        }
        p.get(id).unwrap().range.map_or(0, |r| r.len as usize)
    }

    fn move_in(&mut self, p: &Pool, pane: Pane, delta: isize) {
        self.focus(pane);
        match self.page.focus {
            Pane::Tree => {
                self.tree
                    .select(moved(self.tree.selected(), delta, self.tree.len()));
                self.page.choice = 0;
            }
            Pane::Source => {
                let Some(doc) = &mut self.document else {
                    return;
                };
                let n = self.page.line.saturating_add_signed(delta);
                self.page.line = if doc.range(n).is_some() {
                    n
                } else {
                    doc.len().saturating_sub(1)
                };
                self.page.choice = 0;
                self.page.column = 0;
            }
            Pane::Flow => {
                self.hold();
                self.page.choice = moved(self.page.choice, delta, self.count());
            }
            Pane::Stream => {
                self.hold();
                let pos = self.page.position;
                self.page.position = if self.page.query == Query::default() {
                    moved(pos, delta, self.painted as usize)
                } else if delta < 0 {
                    pos.saturating_add_signed(delta)
                } else {
                    pos + p
                        .select_at(&self.page.query, self.painted)
                        .skip(pos + 1)
                        .take(delta as usize)
                        .count()
                };
            }
            Pane::Links => {
                self.hold();
                let c = &mut self.page.card;
                if let Some(id) = c.id {
                    c.edge = if delta < 0 {
                        c.edge.saturating_add_signed(delta)
                    } else {
                        c.edge
                            + detail::links(p, id, self.painted, c.edge + 1, delta as usize).len()
                    };
                }
            }
            Pane::Fields => {
                self.hold();
                let c = &mut self.page.card;
                if let Some(id) = c.id {
                    c.field = Some(moved(
                        c.field.unwrap_or(0),
                        delta,
                        detail::fields(p, id).len(),
                    ));
                    c.byte = 0;
                }
            }
            Pane::Bytes => self.step_byte(p, delta),
        }
    }

    fn step_byte(&mut self, p: &Pool, delta: isize) {
        self.hold();
        self.page.card.byte = moved(self.page.card.byte, delta, self.byte_count(p));
    }

    fn select(&mut self, p: &Pool, pane: Pane, row: usize) {
        let pos = match pane {
            Pane::Tree => self.tree.selected(),
            Pane::Source => self.page.line,
            Pane::Flow => self.page.choice,
            Pane::Stream => self.page.position,
            Pane::Bytes => self.page.card.byte,
            Pane::Links => self.page.card.edge,
            Pane::Fields => self.page.card.field.unwrap_or(0),
        };
        self.move_in(p, pane, row as isize - pos as isize);
    }

    pub(super) fn input(&mut self, p: &Pool, key: KeyEvent) -> bool {
        use KeyCode::*;
        if key.kind == KeyEventKind::Release {
            return true;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == Char('c') {
            return false;
        }
        if key.code != Char('r') {
            self.next_step = None;
        }
        self.touched = true;
        self.error = None;
        self.last_click = None;
        self.page.awaiting = None;
        if self.usage.open {
            return self.usage.input(key.code);
        }
        if self.menu.is_some() {
            return self.menu_input(p, key);
        }
        if self.edit.is_some() {
            self.prompt(p, key);
            return true;
        }
        if let Some(scroll) = &mut self.help {
            match key.code {
                Down | PageDown => {
                    *scroll = scroll.saturating_add(if key.code == Down { 1 } else { 5 });
                }
                Up | PageUp => *scroll = scroll.saturating_sub(if key.code == Up { 1 } else { 5 }),
                Home => *scroll = 0,
                End => *scroll = usize::MAX,
                _ => self.help = None,
            }
            return true;
        }
        let focus = self.page.focus;
        let height = self
            .panels
            .iter()
            .find(|(k, _)| *k == focus)
            .map_or(5, |(_, r)| r.height.saturating_sub(2).max(1)) as isize;
        match key.code {
            Char('q') => return false,
            Char('u') => self.usage.open = true,
            Char('x') => {
                let card = self.page.card;
                if let Some(filter) = card
                    .id
                    .and_then(|id| detail::fields(p, id).get(card.field?)?.filter())
                {
                    self.edit = Some(prompt::Prompt::start(filter, false, p, self.painted));
                } else {
                    self.error = Some("choose a searchable field with f".into());
                }
            }
            Char('z') | F(11) => self.maximized = !self.maximized,
            Char(':') | F(2) => self.menu = Some(menu::Menu::default()),
            Char('k') if ctrl => self.menu = Some(menu::Menu::default()),
            Char('?') | F(1) => self.help = Some(0),
            Char('m') => self.motion.toggle(),
            Char('0') => self.sizes = pane::Sizes::default(),
            Left | Right | Up | Down if key.modifiers.contains(KeyModifiers::ALT) => {
                let alt_width = matches!(key.code, Left | Right);
                let step = if matches!(key.code, Left | Up) { -2 } else { 2 };
                let pane = if !alt_width {
                    Pane::Source
                } else if ctrl {
                    Pane::Bytes
                } else {
                    Pane::Tree
                };
                if let Some((_, r)) = self.panels.iter().find(|(k, _)| *k == pane) {
                    match pane {
                        Pane::Tree => self.sizes.tree = Some(r.width.saturating_add_signed(step)),
                        Pane::Bytes => {
                            self.sizes.inspect = Some(r.width.saturating_add_signed(-step))
                        }
                        _ => self.sizes.source = Some(r.bottom().saturating_add_signed(step)),
                    }
                }
            }
            Char('p') if ctrl => {
                self.edit = Some(prompt::Prompt::start(String::new(), true, p, self.painted))
            }
            Char('g') if ctrl && !self.page.stream => {
                if let Some(doc) = &self.document {
                    self.edit = Some(prompt::Prompt::start(
                        format!("{}:", p.get(doc.id).unwrap().name),
                        true,
                        p,
                        self.painted,
                    ));
                }
            }
            Char('l') if ctrl => {
                self.edit = Some(prompt::Prompt::start(
                    self.page.filter.clone(),
                    false,
                    p,
                    self.painted,
                ))
            }
            Char('/') => {
                self.edit = Some(prompt::Prompt::start(String::new(), false, p, self.painted))
            }
            Char('r') => self.play(p),
            F(7) | F(8) => self.boundary(p, key.code == F(8)),
            Char(',') | F(9) => self.step(p, false),
            Char('.') | F(10) => self.step(p, true),
            Char(' ') if self.held.is_none() && self.page.query.at.is_none() => self.hold(),
            Char(' ') | End => self.resume(),
            Char('p') => {
                if self.pin.take().is_none() {
                    self.pin = self
                        .page
                        .card
                        .id
                        .filter(|&id| p.get(id).unwrap().kind == Kind::Instruction);
                    if self.pin.is_none() {
                        self.error = Some("choose a decoded instruction to pin".into())
                    }
                }
            }
            Char('s') => {
                if self.page.stream {
                    self.focus(Pane::Tree)
                } else {
                    self.submit(p, String::new()).unwrap();
                }
            }
            Char('t') | Char('1') => self.focus(Pane::Tree),
            Char('2') => self.focus(if self.page.stream {
                Pane::Stream
            } else if self.history_visible() {
                Pane::Flow
            } else {
                Pane::Source
            }),
            Char('3') => self.focus(
                if !self.history_visible() && !self.page.stream && self.count() == 0 {
                    Pane::Bytes
                } else {
                    Pane::Flow
                },
            ),
            Char('4') | Char('b') => self.focus(Pane::Bytes),
            Char('5') | Char('l') => self.focus(Pane::Links),
            Char('f') => self.focus(if self.page.card.field.is_some() {
                Pane::Links
            } else {
                Pane::Fields
            }),
            Char('c') => {
                let edge = if focus == Pane::Links {
                    self.active_link(p).and_then(|h| h.claim)
                } else if self.page.stream || self.page.inspecting {
                    None
                } else {
                    self.witness(p).and_then(|w| w.1)
                };
                if let Some(id) = edge {
                    self.open(id, 0)
                } else {
                    self.error = Some("no claim on this selection".into());
                }
            }
            Char('i') => {
                let id = match focus {
                    Pane::Tree => self.tree_id(),
                    Pane::Source => self.document.as_ref().map(|d| d.id),
                    _ => self.page.card.id,
                };
                if let Some(id) = id {
                    let offset = self
                        .document
                        .as_mut()
                        .filter(|d| d.id == id)
                        .and_then(|d| d.range(self.page.line))
                        .map_or(0, |r| r.start);
                    self.open(id, offset);
                }
            }
            Char('g') => self.go_source(p),
            Char('d') => {
                if let Some((data, _)) = self
                    .page
                    .card
                    .id
                    .and_then(|id| rows::transfer(p, id, self.painted))
                {
                    self.open(data, 0);
                } else {
                    self.error = Some("no input or output datum recorded here".into());
                }
            }
            Char('o') | Char('v') if !self.page.stream && !self.page.inspecting => {
                if key.code == Char('v') {
                    self.page.history = true;
                    self.history.select(self.history.layer.next());
                } else {
                    self.page.history = !self.page.history;
                }
                self.page.choice = 0;
                self.focus(if self.history_visible() {
                    Pane::Flow
                } else {
                    Pane::Source
                });
            }
            Char('+') | Char('=') | Char('-') | Char('*') | Char('_') => {
                self.focus(Pane::Tree);
                self.tree.zoom(match key.code {
                    Char('*') => isize::MAX,
                    Char('_') => isize::MIN,
                    Char('-') => -1,
                    _ => 1,
                });
            }
            Tab | BackTab => {
                self.cycle(key.code == BackTab || key.modifiers.contains(KeyModifiers::SHIFT))
            }
            Esc if self.maximized && self.trail.is_empty() => self.maximized = false,
            Esc | Backspace => self.back(),
            Enter => self.enter(p),
            Home => self.move_in(p, focus, isize::MIN),
            Up | Down | PageUp | PageDown | Char('j') | Char('k') => {
                let n = match key.code {
                    PageUp => -height,
                    PageDown => height,
                    Up | Char('k') => -1,
                    _ => 1,
                };
                self.move_in(p, focus, n);
            }
            Char('[') | Char(']') => {
                self.hold();
                self.page.card.bit =
                    (self.page.card.bit + if key.code == Char(']') { 7 } else { 1 }) % 8;
                self.focus(Pane::Bytes);
            }
            Left | Right => {
                let right = key.code == Right;
                let delta = if right { 1 } else { -1 };
                match focus {
                    Pane::Tree if right && self.document.is_some() => self.focus(Pane::Source),
                    Pane::Tree if right => self.tree.right(),
                    Pane::Tree => self.tree.left(),
                    Pane::Source => {
                        self.page.column = self.page.column.saturating_add_signed(delta * 8);
                    }
                    _ => self.step_byte(p, if ctrl { delta * 16 } else { delta }),
                }
            }
            _ => {}
        }
        self.motion.go(focus, self.page.focus, key.code);
        true
    }

    fn hit(&self, x: u16, y: u16) -> Option<Action> {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(Position::new(x, y)))
            .map(|(_, a)| *a)
    }

    pub(super) fn mouse(&mut self, p: &Pool, event: MouseEvent) -> bool {
        use MouseEventKind::*;
        let (x, y) = (event.column, event.row);
        let hit = self.hit(x, y);
        if matches!(event.kind, Moved) {
            self.hover = hit;
            return true;
        }
        if matches!(event.kind, Up(_)) {
            self.drag = None;
            return true;
        }
        let key = |s: &mut Screen, code| s.input(p, KeyEvent::new(code, KeyModifiers::NONE));
        if self.usage.open {
            return match event.kind {
                ScrollUp => key(self, KeyCode::Up),
                ScrollDown => key(self, KeyCode::Down),
                Down(MouseButton::Left) | Drag(MouseButton::Left) => {
                    match hit {
                        Some(Action::Counter(n)) => self.usage.selected = n,
                        Some(Action::Bit(byte, bit)) => {
                            self.usage.byte = byte;
                            self.usage.bit = bit;
                        }
                        Some(Action::Key(code)) => return key(self, code),
                        _ => {}
                    }
                    true
                }
                Down(_) => key(self, KeyCode::Esc),
                _ => true,
            };
        }
        if self.menu.is_some() {
            return match event.kind {
                ScrollUp => key(self, KeyCode::Up),
                ScrollDown => key(self, KeyCode::Down),
                Down(MouseButton::Left) => match hit {
                    Some(Action::Choose(i)) => self.choose(p, i),
                    _ => key(self, KeyCode::Esc),
                },
                Down(_) => key(self, KeyCode::Esc),
                _ => true,
            };
        }
        if self.edit.is_some() || self.help.is_some() {
            return match event.kind {
                ScrollUp => key(self, KeyCode::Up),
                ScrollDown => key(self, KeyCode::Down),
                Down(MouseButton::Left)
                    if self.edit.is_some() && hit.is_some_and(|h| matches!(h, Action::Open(_))) =>
                {
                    if let Some(Action::Open(id)) = hit {
                        if let Some(prompt) = &mut self.edit {
                            if prompt.path {
                                let suffix = super::super::location(&prompt.text)
                                    .1
                                    .map_or(String::new(), |n| format!(":{n}"));
                                prompt.text = format!("{}{suffix}", p.get(id).unwrap().name);
                                prompt.selected = prompt
                                    .suggestions
                                    .iter()
                                    .position(|&n| n == id)
                                    .unwrap_or(0);
                                prompt.caret = prompt.text.len();
                            } else if !prompt.text.starts_with('#') {
                                if let Some(i) = prompt.suggestions.iter().position(|&n| n == id) {
                                    prompt.selected = i + 1;
                                    prompt.bound.get_or_insert(self.painted);
                                }
                            }
                        }
                    }
                    key(self, KeyCode::Enter)
                }
                Down(_) => key(self, KeyCode::Esc),
                _ => true,
            };
        }
        let before = self.page.focus;
        self.page.awaiting = None;
        if hit != Some(Action::Key(KeyCode::Char('r'))) {
            self.next_step = None;
        }
        self.error = None;
        self.touched = true;
        if matches!(event.kind, Down(MouseButton::Left)) {
            if let Some(action @ (Action::Select(..) | Action::Focus(_))) = hit {
                // Never apply a second click to a different published row.
                if self.last_click.is_some_and(|(last, cut, at)| {
                    last == action
                        && cut == self.painted
                        && at.elapsed() < std::time::Duration::from_millis(400)
                }) {
                    return key(
                        self,
                        if matches!(action, Action::Focus(_)) {
                            KeyCode::Char('z')
                        } else {
                            KeyCode::Enter
                        },
                    );
                }
                self.last_click = Some((action, self.painted, std::time::Instant::now()));
            } else {
                self.last_click = None;
            }
        }
        match event.kind {
            Down(MouseButton::Right) => return key(self, KeyCode::Esc),
            Down(MouseButton::Left) => match hit {
                Some(Action::Key(k)) => return key(self, k),
                Some(Action::Select(pane, i)) => self.select(p, pane, i),
                Some(Action::Seek(id)) => {
                    self.seek(p, id);
                    self.drag = Some(Divider::Timeline);
                }
                Some(Action::Scroll(pane, i)) => {
                    self.select(p, pane, i);
                    self.drag = Some(Divider::Scroll(pane));
                }
                Some(Action::ToggleTree(i)) => {
                    self.focus(Pane::Tree);
                    self.tree.select(i);
                    self.tree.toggle();
                }
                Some(Action::Focus(pane)) => self.focus(pane),
                Some(Action::Bit(byte, bit)) => {
                    self.select(p, Pane::Bytes, byte);
                    self.page.card.bit = bit;
                }
                Some(Action::Query(filter)) => {
                    self.preset(p, filter);
                }
                Some(Action::Layer(layer)) => self.layer(layer),
                Some(Action::Find) => {
                    return self.input(p, KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
                }
                Some(Action::Open(id)) => self.open(id, 0),
                Some(Action::Field(id, name)) => {
                    if let Some(field) = detail::fields(p, id).iter().position(|f| f.key == name) {
                        self.open(id, 0);
                        self.focus(Pane::Fields);
                        self.page.card.field = Some(field);
                    }
                }
                Some(Action::Choose(_) | Action::Counter(_)) => {}
                Some(Action::Follow(i)) => {
                    if let Some(h) = self
                        .page
                        .card
                        .id
                        .and_then(|id| detail::links(p, id, self.painted, i, 1).pop())
                    {
                        self.follow(p, h);
                    }
                }
                Some(Action::Back(i)) => {
                    self.page = self.trail[i].clone();
                    self.trail.truncate(i);
                }
                Some(Action::Resize(d)) => self.drag = Some(d),
                None => {}
            },
            Drag(MouseButton::Left) => match self.drag {
                Some(Divider::Timeline) => {
                    if let Some((_, target)) = self
                        .hits
                        .iter()
                        .filter_map(|(r, a)| match *a {
                            Action::Seek(id) => Some((r.x.abs_diff(x), id)),
                            _ => None,
                        })
                        .min_by_key(|(dist, _)| *dist)
                    {
                        self.seek(p, target);
                    }
                }
                Some(Divider::Scroll(pane)) => {
                    let near = self
                        .hits
                        .iter()
                        .filter_map(|(r, action)| match *action {
                            Action::Scroll(k, i) if k == pane => Some((r.y.abs_diff(y), i)),
                            _ => None,
                        })
                        .min();
                    if let Some((_, i)) = near {
                        self.select(p, pane, i);
                    }
                }
                Some(Divider::Tree) => self.sizes.tree = Some(x),
                Some(Divider::Source) => self.sizes.source = Some(y),
                Some(Divider::Inspect) => {
                    self.sizes.inspect = Some(self.sizes.width.saturating_sub(x + 1))
                }
                None => {
                    if let Some(Action::Bit(byte, bit)) = hit {
                        self.select(p, Pane::Bytes, byte);
                        self.page.card.bit = bit;
                    }
                }
            },
            ScrollUp | ScrollDown => {
                let down = event.kind == ScrollDown;
                if matches!(hit, Some(Action::Seek(_))) {
                    return key(self, KeyCode::Char(if down { '.' } else { ',' }));
                }
                if event.modifiers.contains(KeyModifiers::CONTROL) {
                    return key(self, KeyCode::Char(if down { '-' } else { '+' }));
                }
                if let Some(&(pane, _)) = self
                    .panels
                    .iter()
                    .find(|(_, r)| r.contains(Position::new(x, y)))
                {
                    self.move_in(p, pane, if down { 3 } else { -3 });
                }
            }
            _ => {}
        }
        self.motion.go(before, self.page.focus, KeyCode::Null);
        true
    }
}
