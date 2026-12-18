//! One cursor into Core, seen from a folder, a source line or a query. Input
//! always acts on the last painted prefix, even when capture has moved on.
use super::{Feed, detail, source, tree::Tree, view, worktree::ENTRY};
use halo_core::{Id, Kind, Pool, Query};
use ratatui::layout::Rect;
use std::{io, ops::Range, sync::atomic::Ordering};

mod history;
mod input;
mod inspector;
mod menu;
mod motion;
mod pane;
mod playback;
mod prompt;
mod rows;
mod terminal;
#[cfg(test)]
mod tests;
mod usage;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    #[default]
    Tree,
    Source,
    Flow,
    Stream,
    Bytes,
    Links,
    Fields,
}

#[derive(Default, Clone, Copy)]
struct Card {
    id: Option<Id>,
    byte: usize,
    bit: usize,
    edge: usize,
    field: Option<usize>,
    payload_byte: usize,
}

#[derive(Default, Clone)]
struct Page {
    focus: Pane,
    tops: [usize; 7],
    filter: String,
    query: Query,
    stream: bool,
    position: usize,
    line: usize,
    column: usize,
    choice: usize,
    history: bool,
    stepping: bool,
    // Save the actual source and mapping with the page. The render cache
    // may belong to a different file or line when the user returns.
    file: Option<Id>,
    mapping: Option<Id>,
    // An explicit jump can visit a file no longer in the live tree.
    exact: Option<Id>,
    // Enter can arrive before the watcher has read the selected file.
    awaiting: Option<(Id, usize)>,
    inspecting: bool,
    card: Card,
}

struct Document {
    id: Id,
    binary: bool,
    lines: source::Lines,
}

impl Document {
    const CHUNK: usize = 8;

    fn range(&mut self, index: usize) -> Option<Range<usize>> {
        if self.binary {
            let start = index.checked_mul(Self::CHUNK)?;
            let len = self.lines.bytes().len();
            return (start < len).then(|| start..(start + Self::CHUNK).min(len));
        }
        self.lines.range(index)
    }

    fn len(&mut self) -> usize {
        if self.binary {
            self.lines.bytes().len().div_ceil(Self::CHUNK)
        } else {
            self.lines.len()
        }
    }

    fn index_at(&mut self, offset: usize) -> usize {
        if self.binary {
            offset / Self::CHUNK
        } else {
            self.lines.index_at(offset)
        }
    }
}

#[derive(Default)]
struct Screen {
    tree: Tree,
    project: String,
    document: Option<Document>,
    history: history::History,
    matches: Vec<source::Witness>,
    mapped: Option<(Id, usize, u32)>,
    page: Page,
    explorer: Option<Page>,
    trail: Vec<Page>,
    held: Option<u32>,
    painted: u32,
    pin: Option<Id>,
    touched: bool,
    goto: Option<String>,
    help: Option<usize>,
    menu: Option<menu::Menu>,
    edit: Option<prompt::Prompt>,
    error: Option<String>,
    hits: Vec<(Rect, input::Action)>,
    hover: Option<input::Action>,
    last_click: Option<(input::Action, u32, std::time::Instant)>,
    maximized: bool,
    drag: Option<input::Divider>,
    sizes: pane::Sizes,
    panels: Vec<(Pane, Rect)>,
    motion: motion::Motion,
    next_step: Option<std::time::Instant>,
    order: playback::RunOrder,
    usage: usage::Usage,
}

impl Screen {
    fn new(filter: &str, query: Query) -> Self {
        let mut s = Self {
            project: "project".into(),
            ..Self::default()
        };
        if !filter.is_empty() {
            s.page = Page {
                stream: true,
                focus: Pane::Stream,
                filter: filter.into(),
                query,
                ..Page::default()
            };
        }
        s
    }

    fn cut(&self, p: &Pool) -> u32 {
        self.held
            .unwrap_or(p.len())
            .min(self.page.query.at.unwrap_or(u32::MAX))
            .min(p.len())
    }

    fn stream_id(&self, p: &Pool, position: usize) -> Option<Id> {
        if self.page.query == Query::default() {
            return p.id(self.painted.checked_sub(u32::try_from(position).ok()?)?);
        }
        p.select_at(&self.page.query, self.painted).nth(position)
    }

    fn path(&self) -> &str {
        self.tree.row(self.tree.selected()).map_or(".", |r| r.path)
    }

    fn tree_id(&self) -> Option<Id> {
        self.tree.row(self.tree.selected()).and_then(|r| r.id)
    }

    fn pending_entry(&self, p: &Pool) -> Option<Id> {
        self.tree_id().filter(|&id| p.get(id).unwrap().ty == ENTRY)
    }

    fn history_visible(&self) -> bool {
        !self.page.stream && (self.page.history || self.document.is_none())
    }

    fn count(&self) -> usize {
        if self.history_visible() {
            self.history.len()
        } else {
            self.matches.len()
        }
    }

    fn witness(&self, p: &Pool) -> Option<(Id, Option<Id>)> {
        let i = self.page.choice;
        if self.history_visible() {
            let row = self.history.row(i)?;
            return Some((p.id(row.target)?, p.id(row.claim)));
        }
        self.matches.get(i).map(|w| (w.target, w.claim))
    }

    fn pin_at_cut(&self) -> Option<Id> {
        self.pin.filter(|i| i.number() <= self.painted)
    }

    fn select_initial(&mut self, p: &Pool) {
        // Prefer an entry point in a small example. A folder without one
        // opens on the first visible file and never moves a user's selection.
        if self.touched || self.page.stream {
            return;
        }
        for path in ["main.c", "main.rs", "src/main.rs", "main.py"] {
            if p.head_at(path, self.painted)
                .is_some_and(|id| p.get(id).unwrap().kind == Kind::File)
            {
                if self.path() != path {
                    self.tree.reveal(path);
                }
                return;
            }
        }
        if self.tree.selected() == 0 {
            if let Some(i) =
                (1..self.tree.len()).find(|&i| self.tree.row(i).is_some_and(|r| !r.directory))
            {
                self.tree.select(i);
            }
        }
    }

    fn source(&mut self, p: &Pool) {
        let file = self
            .page
            .exact
            .or_else(|| self.tree_id())
            .filter(|&id| p.get(id).unwrap().kind == Kind::File);
        if self.page.file != file {
            let same_path = self
                .page
                .file
                .zip(file)
                .is_some_and(|(old, id)| p.get(old).unwrap().name == p.get(id).unwrap().name);
            if !same_path && self.page.exact.is_none() {
                self.page.line = 0;
                self.page.column = 0;
            }
            self.page.file = file;
        }
        if self.document.as_ref().map(|d| d.id) != file {
            self.document = file.map(|id| Document {
                id,
                binary: matches!(p.get(id).unwrap().ty, "bytes" | "object" | "mz" | "elf"),
                lines: source::Lines::new(p.bytes(id).unwrap()),
            });
            self.mapped = None;
            self.matches.clear();
        }
        let Some(doc) = &mut self.document else {
            return;
        };
        if doc.range(self.page.line).is_none() {
            self.page.line = doc.len().saturating_sub(1);
        }
        if !self.touched
            && !doc.binary
            && self.matches.is_empty()
            && self.mapped.is_none_or(|(_, _, cut)| cut != self.painted)
        {
            // Start on an actual call or execution when one has a source
            // correspondence, not on an arbitrary assembly mnemonic.
            let q = Query {
                kind: Some(Kind::Operation),
                at: Some(self.painted),
                ..Query::default()
            };
            if let Some((_, line)) = p
                .select(&q)
                .take(64)
                .filter_map(|id| source::origin(p, id, self.painted))
                .find(|(f, _)| *f == doc.id)
            {
                let r = p.get(line).unwrap().range.unwrap();
                self.page.line = doc.index_at(r.offset as usize);
            }
        }
        let key = (doc.id, self.page.line, self.painted);
        if self.mapped == Some(key) {
            return;
        }
        self.matches = doc
            .range(self.page.line)
            .filter(|_| !doc.binary)
            .map_or_else(Vec::new, |span| {
                source::witnesses(p, doc.id, self.page.line, span, self.painted)
            });
        if !self.page.history {
            // Operation order is chronological within one line. A live
            // line follows its most recent dispatch. Moving in the flow
            // holds the exact occurrence even as the file or run changes.
            let last = self
                .matches
                .last()
                .is_some_and(|w| p.get(w.target).unwrap().ty == "execution");
            self.page.choice = if self.held.is_none() && last {
                self.matches.len() - 1
            } else {
                self.page
                    .mapping
                    .filter(|_| self.touched)
                    .and_then(|key| {
                        self.matches
                            .iter()
                            .position(|w| w.claim.unwrap_or(w.target) == key)
                    })
                    .unwrap_or(0)
            };
        }
        self.mapped = Some(key);
    }

    /// The UI sees only its local index and the immutable published bytes.
    fn sync(&mut self, p: &Pool) {
        let cut = self.cut(p);
        if cut != self.painted {
            if let Some(edit) = &mut self.edit {
                edit.refresh(p, cut);
            }
            self.painted = cut;
        }
        self.tree.sync(p, self.painted);
        self.select_initial(p);
        if let Some((entry, line)) = self.page.awaiting {
            let name = p.get(entry).unwrap().name;
            if name != self.path() {
                self.page.awaiting = None;
                if p.head_at(name, self.painted)
                    .is_some_and(|id| p.get(id).unwrap().kind == Kind::Removed)
                {
                    self.error = Some("file disappeared before it could be read".into());
                }
            } else if let Some(head) = p.head_at(name, self.painted) {
                self.page.awaiting = None;
                if p.get(head).unwrap().kind == Kind::File {
                    self.source(p);
                    self.page.focus = Pane::Source;
                    self.page.line = line;
                    if line > 0
                        && self
                            .document
                            .as_mut()
                            .is_none_or(|d| d.range(line).is_none())
                    {
                        self.error = Some("line outside this file".into());
                    }
                } else {
                    self.error = Some("file unavailable · inspect its latest record".into());
                }
            }
        }
        let id = if self.page.stream {
            self.stream_id(p, self.page.position)
        } else {
            self.source(p);
            if self.page.focus == Pane::Source && self.document.is_none() {
                self.page.focus = Pane::Tree;
            }
            if self.history_visible() {
                let path = self
                    .page
                    .exact
                    .map(|id| p.get(id).unwrap().name)
                    .or_else(|| self.tree.row(self.tree.selected()).map(|r| r.path))
                    .unwrap_or(".");
                self.history.sync(p, path, self.painted);
                self.page.choice = self.page.choice.min(self.history.len().saturating_sub(1));
            } else {
                self.page.mapping = self
                    .matches
                    .get(self.page.choice)
                    .map(|w| w.claim.unwrap_or(w.target));
            }
            self.witness(p)
                .map(|(id, _)| id)
                .or_else(|| self.document.as_ref().map(|d| d.id))
                .or_else(|| self.tree_id())
        };
        if self.page.inspecting {
            return;
        }
        let start = self
            .document
            .as_mut()
            .filter(|d| !self.page.stream && Some(d.id) == id)
            .and_then(|d| d.range(self.page.line))
            .map_or(0, |r| r.start);
        if self.page.card.id != id {
            let fields = self.page.focus == Pane::Fields
                || (self.page.focus == Pane::Bytes && self.page.card.field.is_some());
            self.page.card = Card {
                id,
                field: fields.then_some(0),
                payload_byte: start,
                byte: if fields { 0 } else { start },
                ..Card::default()
            };
        } else if self.page.focus == Pane::Source && self.page.card.field.is_none() {
            self.page.card.byte = start;
        }
    }
}

#[derive(PartialEq, Eq)]
struct Status {
    rows: u32,
    state: String,
    lost: usize,
    excluded: usize,
    retries: usize,
}

impl Status {
    fn read(feed: &Feed, index: &mut halo_core::Reader) -> (Self, bool) {
        // The watcher publishes the opening scan *before* changing its status.
        // Observe that status first so --goto cannot race the last file.
        let state = feed.status.lock().unwrap().clone();
        let pending = index.advance(16) == 16;
        let status = Self {
            rows: index.pool().len(),
            state,
            lost: feed.lost.load(Ordering::Relaxed),
            excluded: feed.excluded.load(Ordering::Relaxed),
            retries: feed.retries.load(Ordering::Relaxed),
        };
        (status, pending)
    }
}

pub(super) fn run(
    feed: &Feed,
    index: &mut halo_core::Reader,
    filter: &str,
    query: Query,
    goto: Option<String>,
    root: &std::path::Path,
) -> io::Result<()> {
    let mut screen = Screen::new(filter, query);
    screen.goto = goto;
    if let Some(name) = root.file_name() {
        screen.project = view::clean(&name.to_string_lossy());
    }
    terminal::run(feed, index, screen)
}
