//! Both text entry points edit at UTF-8 boundaries. A paste can insert
//! printable text, but can never submit a command.
use super::super::location;
use super::*;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Default)]
pub(super) struct Prompt {
    pub text: String,
    pub path: bool,
    pub caret: usize,
    pub selected: usize,
    pub suggestions: Vec<Id>,
}

impl Prompt {
    pub fn start(text: String, path: bool, p: &Pool, cut: u32) -> Self {
        let mut edit = Self {
            caret: text.len(),
            text,
            path,
            ..Self::default()
        };
        edit.search(p, cut);
        edit
    }

    pub fn display(&self, width: u16) -> String {
        use unicode_width::UnicodeWidthStr;
        let prefix = if self.path { " File  " } else { " / " };
        let left = format!("{prefix}{}", view::clean(&self.text[..self.caret]));
        let right = view::clean(&self.text[self.caret..]);
        let reserve = right.width().min(width as usize / 3) as u16;
        format!(
            "{}▏{right}",
            pane::tail(&left, width.saturating_sub(reserve + 1))
        )
    }

    fn insert(&mut self, c: char) {
        let c = if self.path && c == std::path::MAIN_SEPARATOR {
            '/'
        } else {
            c
        };
        if !c.is_control() && self.text.len() + c.len_utf8() <= 512 {
            self.text.insert(self.caret, c);
            self.caret += c.len_utf8();
        }
    }

    fn left(&mut self) {
        self.caret = self.text[..self.caret]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
    }

    fn search(&mut self, p: &Pool, cut: u32) {
        self.suggestions.clear();
        self.selected = 0;
        if !self.path {
            return;
        }
        let (name, _) = location(&self.text);
        let query = Query {
            kind: Some(Kind::File),
            head: true,
            contains: Some(name.to_owned()),
            at: Some(cut),
            ..Query::default()
        };
        let exact = p
            .head_at(name, cut)
            .filter(|&id| p.get(id).unwrap().kind == Kind::File);
        self.suggestions.extend(
            exact
                .into_iter()
                .chain(p.select(&query).filter(|&id| Some(id) != exact))
                .take(8),
        );
    }

    pub(super) fn refresh(&mut self, p: &Pool, cut: u32) {
        if !self.path {
            return;
        }
        let choice = self
            .suggestions
            .get(self.selected)
            .map(|&id| p.get(id).unwrap().name);
        self.search(p, cut);
        if let Some(n) = self
            .suggestions
            .iter()
            .position(|&id| Some(p.get(id).unwrap().name) == choice)
        {
            self.selected = n;
        }
    }
}

impl Screen {
    pub(super) fn land(&mut self, p: &Pool, complete: bool) {
        if !complete
            && !self.touched
            && self
                .goto
                .as_deref()
                .is_some_and(|s| p.head_at(location(s).0, self.painted).is_none())
        {
            return;
        }
        let Some(text) = self.goto.take() else { return };
        if self.touched {
            return;
        }
        self.touched = true;
        let prompt = Prompt {
            text,
            path: true,
            ..Prompt::default()
        };
        self.error = self.jump(p, &prompt).err();
        self.sync(p);
    }
    pub(super) fn paste(&mut self, p: &Pool, text: &str) {
        if let Some(edit) = &mut self.edit {
            self.error = None;
            for c in text.chars().take(512) {
                edit.insert(c);
            }
            edit.search(p, self.painted);
        }
    }
    pub(super) fn prompt(&mut self, p: &Pool, key: KeyEvent) {
        use KeyCode::*;
        let mut prompt = self.edit.take().unwrap();
        match key.code {
            Esc => return,
            Enter => {
                let result = if prompt.path {
                    self.jump(p, &prompt)
                } else {
                    self.submit(p, prompt.text.clone())
                };
                match result {
                    Ok(()) => return,
                    Err(e) => self.error = Some(e),
                }
            }
            Up | Down | Tab => {
                prompt.selected = input::moved(
                    prompt.selected,
                    if key.code == Up { -1 } else { 1 },
                    prompt.suggestions.len(),
                );
            }
            _ => {
                let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                match key.code {
                    Home => prompt.caret = 0,
                    End => prompt.caret = prompt.text.len(),
                    Left => prompt.left(),
                    Right => {
                        if let Some(c) = prompt.text[prompt.caret..].chars().next() {
                            prompt.caret += c.len_utf8();
                        }
                    }
                    Delete if prompt.caret < prompt.text.len() => {
                        prompt.text.remove(prompt.caret);
                    }
                    Backspace if prompt.caret > 0 => {
                        prompt.left();
                        prompt.text.remove(prompt.caret);
                    }
                    Char('u') if ctrl => {
                        prompt.text.clear();
                        prompt.caret = 0;
                    }
                    Char(c) if !ctrl => prompt.insert(c),
                    _ => {}
                }
                prompt.search(p, self.painted);
            }
        }
        self.edit = Some(prompt);
    }

    fn jump(&mut self, p: &Pool, prompt: &Prompt) -> Result<(), String> {
        let (path, line) = location(&prompt.text);
        let index = line
            .map(|n| {
                n.parse::<usize>()
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .ok_or("line numbers start at 1")
            })
            .transpose()?;
        let exact = p
            .head_at(path, self.painted)
            .filter(|&id| p.get(id).unwrap().kind == Kind::File);
        let file = exact
            .filter(|_| prompt.selected == 0)
            .or_else(|| prompt.suggestions.get(prompt.selected).copied())
            .ok_or("no matching file here")?;
        if let Some(n) = index {
            if source::Lines::new(p.bytes(file).unwrap())
                .range(n)
                .is_none()
            {
                return Err("line outside this file".into());
            }
        }
        let path = p.get(file).unwrap().name;
        if !self.tree.reveal(path) {
            return Err("file unavailable at this position".into());
        }
        self.page = Page {
            focus: Pane::Source,
            ..Page::default()
        };
        self.trail.clear();
        self.source(p);
        self.page.line = index.unwrap_or(0);
        self.explorer = None;
        Ok(())
    }
}
