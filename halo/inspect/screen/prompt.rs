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
    // Arrowing into a preview fixes the rows under the cursor until the
    // next edit. The main reader can continue to advance in the meantime.
    pub bound: Option<u32>,
    pub hint: String,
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
        self.bound = None;
        self.hint.clear();
        if !self.path {
            if self.text.is_empty() {
                self.hint =
                    "Filter  kind=file head   source=main.c:4   type=execution    Jump  #17@1.3"
                        .into();
            } else if self.text.starts_with('#') {
                if let Some((id, _, _)) = view::point(p, &self.text, cut) {
                    self.suggestions.push(id);
                    self.hint = "Enter  inspect this location".into();
                } else {
                    self.hint = "Jump  #ID   #ID@byte.bit   #image+hex".into();
                }
            } else {
                match Query::parse(&self.text) {
                    Ok(q) => {
                        self.suggestions.extend(p.select_at(&q, cut).take(4));
                        self.hint = if self.suggestions.is_empty() {
                            "No matches here   Enter  watch this filter"
                        } else {
                            "Recent matches    Enter  filter    ↑ ↓  choose a record"
                        }
                        .into();
                    }
                    Err(e) => self.hint = view::clean(&e),
                }
            }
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
        let mut queued = Query {
            kind: Some(Kind::Data),
            ty: Some(ENTRY.into()),
            name: Some(name.to_owned()),
            at: Some(cut),
            ..Query::default()
        };
        let pending = |id: &Id| p.head_at(p.get(*id).unwrap().name, cut).is_none();
        let exact = p
            .head_at(name, cut)
            .filter(|&id| p.get(id).unwrap().kind == Kind::File)
            .or_else(|| p.select(&queued).find(pending));
        queued.name = None;
        queued.contains = query.contains.clone();
        self.suggestions.extend(
            exact
                .into_iter()
                .chain(
                    p.select(&query)
                        .chain(p.select(&queued).filter(pending))
                        .filter(|&id| Some(id) != exact),
                )
                .take(8),
        );
    }

    pub(super) fn refresh(&mut self, p: &Pool, cut: u32) {
        if self.bound.is_some() {
            return;
        }
        if !self.path {
            self.search(p, cut);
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
                    self.submit(p, prompt.text.clone()).map(|()| {
                        if let Some(at) = prompt.bound {
                            self.held = Some(at);
                            self.page.position = prompt.selected.saturating_sub(1);
                        }
                    })
                };
                match result {
                    Ok(()) => return,
                    Err(e) => self.error = Some(e),
                }
            }
            Up | Down | Tab | BackTab => {
                if prompt.text.starts_with('#') && !prompt.path {
                    self.edit = Some(prompt);
                    return;
                }
                let backward = matches!(key.code, Up | BackTab);
                let n = prompt.suggestions.len() + usize::from(!prompt.path);
                prompt.selected = input::moved(prompt.selected, if backward { -1 } else { 1 }, n);
                if !prompt.path {
                    if prompt.selected > 0 {
                        prompt.bound.get_or_insert(self.painted);
                        prompt.hint = "Enter  go to this record    Esc  cancel".into();
                    } else {
                        prompt.search(p, self.painted);
                    }
                }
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
        let record = p.get(file).unwrap();
        if record.ty == ENTRY {
            if self.held.is_some() || self.page.query.at.is_some() {
                return Err("held before file read · End returns live".into());
            }
            if !self.tree.reveal(record.name) {
                return Err("file unavailable at this position".into());
            }
            self.page = Page {
                awaiting: Some((file, index.unwrap_or(0))),
                ..Page::default()
            };
            self.explorer = None;
            self.trail.clear();
            return Ok(());
        }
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
