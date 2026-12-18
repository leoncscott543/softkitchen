//! A searchable list of actions and indexed Core selections. Counts and
//! shortcuts refer to the same cut and the same actions as the main screen.
use super::{input::Action, pane::*, *};
use crossterm::event::{
    KeyCode::{self, *},
    KeyEvent, KeyModifiers,
};
use ratatui::{buffer::Buffer, style::Style};

const COMMANDS: &[(&str, &str, Action)] = &[
    ("Find file or path:line", "Ctrl P", Action::Find),
    ("Query Core or open #ID", "/", Action::Key(Char('/'))),
    ("Explore files", "1", Action::Key(Char('1'))),
    ("Source or history", "2", Action::Key(Char('2'))),
    ("Line flow", "3", Action::Key(Char('3'))),
    ("Bytes and bits", "4", Action::Key(Char('4'))),
    ("Links", "5", Action::Key(Char('5'))),
    ("Inspect the selected record", "i", Action::Key(Char('i'))),
    ("Core fields", "f", Action::Key(Char('f'))),
    (
        "Find records matching this field",
        "x",
        Action::Key(Char('x')),
    ),
    ("Session totals and memory", "u", Action::Key(Char('u'))),
    ("Input or output value", "d", Action::Key(Char('d'))),
    ("First opcode in this run", "F7", Action::Key(F(7))),
    ("Last opcode in this run", "F8", Action::Key(F(8))),
    ("Previous reported opcode", ",  F9", Action::Key(Char(','))),
    ("Next reported opcode", ".  F10", Action::Key(Char('.'))),
    (
        "Replay from this opcode or pause",
        "r",
        Action::Key(Char('r')),
    ),
    ("Exact source occurrence", "g", Action::Key(Char('g'))),
    ("Open the claim", "c", Action::Key(Char('c'))),
    ("Pin or clear instruction", "p", Action::Key(Char('p'))),
    ("Hold or resume", "Space", Action::Key(Char(' '))),
    ("Return live", "End", Action::Key(End)),
    ("File history", "o", Action::Key(Char('o'))),
    ("Cycle history layer", "v", Action::Key(Char('v'))),
    (
        "History of this scope",
        "",
        Action::Layer(history::Layer::All),
    ),
    (
        "Code in this scope",
        "",
        Action::Layer(history::Layer::Code),
    ),
    (
        "Executions in this scope",
        "",
        Action::Layer(history::Layer::Runs),
    ),
    (
        "Data in this scope",
        "",
        Action::Layer(history::Layer::Data),
    ),
    ("Expand all folders", "*", Action::Key(Char('*'))),
    ("Collapse folders", "_", Action::Key(Char('_'))),
    ("Maximize or restore pane", "z", Action::Key(Char('z'))),
    ("Reset pane sizes", "0", Action::Key(Char('0'))),
    ("Toggle motion", "m", Action::Key(Char('m'))),
    ("Keyboard and pointer guide", "?", Action::Key(Char('?'))),
    ("All records", "", Action::Query("")),
    ("Files", "", Action::Query("kind=file")),
    ("Directories", "", Action::Query("kind=directory")),
    (
        "Names observed before a read",
        "",
        Action::Query("type=dir-entry"),
    ),
    ("Removed paths", "", Action::Query("kind=removed")),
    ("Missing evidence", "", Action::Query("kind=gap")),
    ("Builds", "", Action::Query("kind=build")),
    ("Compiler actions", "", Action::Query("kind=action")),
    ("Diagnostics", "", Action::Query("kind=diagnostic")),
    ("Intermediate representation", "", Action::Query("kind=ir")),
    ("Objects", "", Action::Query("kind=object")),
    ("Images", "", Action::Query("kind=image")),
    ("Sections", "", Action::Query("kind=section")),
    ("Symbols", "", Action::Query("kind=symbol")),
    ("Types", "", Action::Query("kind=type")),
    ("Fields", "", Action::Query("kind=field")),
    ("Source lines", "", Action::Query("kind=line")),
    ("Operations", "", Action::Query("kind=operation")),
    (
        "Decoded instructions",
        "",
        Action::Query("kind=instruction"),
    ),
    (
        "Observed VM executions",
        "",
        Action::Query("type=execution"),
    ),
    ("Run declarations", "", Action::Query("type=run")),
    ("Links and claims", "", Action::Query("kind=link")),
    ("Input claims", "", Action::Query("rel=input")),
    ("Output claims", "", Action::Query("rel=output")),
    ("Data", "", Action::Query("kind=data")),
    ("Series", "", Action::Query("kind=series")),
    ("Samples", "", Action::Query("kind=sample")),
];

#[derive(Default)]
pub(super) struct Menu {
    filter: String,
    selected: usize,
}

impl Menu {
    fn matches(&self) -> impl Iterator<Item = usize> + '_ {
        let search = self.filter.to_lowercase();
        let queries_first = !search.is_empty();
        [queries_first, !queries_first]
            .into_iter()
            .flat_map(move |queries| {
                let filter = search.clone();
                COMMANDS
                    .iter()
                    .enumerate()
                    .filter_map(move |(i, (name, _, a))| {
                        if queries != matches!(a, Action::Query(_)) {
                            return None;
                        }
                        let matches = name.to_lowercase().contains(&filter)
                            || matches!(a,Action::Query(q) if q.contains(&filter));
                        matches.then_some(i)
                    })
            })
    }
}

impl Screen {
    pub(super) fn choose(&mut self, p: &Pool, i: usize) -> bool {
        self.menu = None;
        match COMMANDS[i].2 {
            Action::Query(q) => {
                self.preset(p, q);
                self.motion.go(Pane::Tree, Pane::Stream, Enter);
                true
            }
            Action::Layer(layer) => {
                self.layer(layer);
                true
            }
            Action::Key(code) => self.input(p, KeyEvent::new(code, KeyModifiers::NONE)),
            Action::Find => self.input(p, KeyEvent::new(Char('p'), KeyModifiers::CONTROL)),
            _ => unreachable!(),
        }
    }

    pub(super) fn menu_input(&mut self, p: &Pool, key: KeyEvent) -> bool {
        let menu = self.menu.as_mut().unwrap();
        let n = menu.matches().count();
        match key.code {
            Esc => self.menu = None,
            Enter => {
                let selected = menu.matches().nth(menu.selected);
                if let Some(i) = selected {
                    return self.choose(p, i);
                }
            }
            Up | BackTab | PageUp => {
                menu.selected = menu
                    .selected
                    .saturating_sub(if key.code == PageUp { 8 } else { 1 })
            }
            Down | Tab | PageDown => {
                menu.selected = (menu.selected + if key.code == PageDown { 8 } else { 1 })
                    .min(n.saturating_sub(1))
            }
            Home => menu.selected = 0,
            End => menu.selected = n.saturating_sub(1),
            code => {
                match code {
                    Backspace => {
                        menu.filter.pop();
                    }
                    Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        menu.filter.clear()
                    }
                    Char(c) if !c.is_control() && menu.filter.len() < 128 => menu.filter.push(c),
                    _ => {}
                }
                menu.selected = 0;
            }
        }
        self.motion
            .go(self.page.focus, self.page.focus, KeyCode::Null);
        true
    }

    pub(super) fn actions(&mut self, buf: &mut Buffer, p: &Pool, body: Rect) {
        let menu = self.menu.as_ref().unwrap();
        let w = body.width.min(76);
        let a = part(body, (body.width - w) / 2, w);
        let n = menu.matches().count();
        let heading = if menu.filter.is_empty() {
            "›  Actions    Type to filter".to_string()
        } else {
            format!("›  {}▏", view::clean(&menu.filter))
        };
        let slots = a.height.saturating_sub(2).max(1) as usize;
        let top = menu
            .selected
            .saturating_sub(slots / 2)
            .min(n.saturating_sub(slots));
        let title = row(a, 0);
        let bound = if w > 44 { w - 12 } else { w };
        put(
            buf,
            part(title, 1, bound - 1),
            tail(&heading, bound - 1),
            bold(FOCUS),
        );
        put(
            buf,
            rest(title, bound),
            format!("{:>3} / {:<3}", (menu.selected + 1).min(n), n),
            QUIET,
        );
        if n == 0 {
            put(buf, rest(row(a, 1), 3), "No matching actions", QUIET);
        }
        let y = if a.height == 2 { 1 } else { 2 };
        for (i, index) in menu.matches().skip(top).take(slots).enumerate() {
            let (label, hotkey, action) = COMMANDS[index];
            let r = row(a, y + i as u16);
            let active = menu.selected == top + i;
            let style = if active {
                bold(FOCUS).bg(SELECT)
            } else {
                Style::default().fg(TEXT)
            };
            if active {
                buf.set_style(r, style);
                put(buf, r, "›", FOCUS);
            }
            let key = match action {
                Action::Query(q) => {
                    let query = Query {
                        at: Some(self.painted),
                        ..Query::parse(q).expect("known query")
                    };
                    if w > 50 {
                        put(buf, part(r, w - 32, 20), q, QUIET);
                    }
                    format!("{}", p.count(&query))
                }
                _ => hotkey.to_string(),
            };
            let max = if w > 50 && matches!(action, Action::Query(_)) {
                w - 35
            } else {
                w - 12
            };
            put(buf, part(r, 3, max), label, style);
            put(
                buf,
                rest(r, w.saturating_sub(key.len() as u16 + 2)),
                key,
                if active { FOCUS } else { QUIET },
            );
            self.hits.push((r, Action::Choose(index)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_command_selection_parses() {
        for &(_, _, command) in COMMANDS {
            if let Action::Query(filter) = command {
                Query::parse(filter).unwrap();
            }
        }
    }
}
