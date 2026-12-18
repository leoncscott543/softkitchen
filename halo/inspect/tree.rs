//! A path keeps its place while its head changes. Only structural changes and
//! folds rebuild the visible rows. The pool owns all file data and history.
use halo_core::{Id, Kind, Pool, Query};
use std::{
    collections::{BTreeSet, HashMap},
    rc::Rc,
};

type Name = Rc<str>;
const OPEN_LIMIT: usize = 1024;

#[derive(Default)]
struct Entry {
    id: Option<Id>,
    directory: bool,
    children: BTreeSet<Name>,
}

struct Step {
    path: Name,
    parent: usize,
    depth: usize,
    last: bool,
    directory: bool,
    open: bool,
}

#[derive(Default)]
pub(super) struct Tree {
    epoch: u64,
    cut: u32,
    paths: HashMap<Name, Entry>,
    visible: Vec<Step>,
    cursor: usize,
    limit: Option<usize>,
    branches: HashMap<Name, bool>,
}

pub(super) struct Row<'a> {
    pub path: &'a str,
    pub id: Option<Id>,
    pub directory: bool,
    pub open: bool,
    pub depth: usize,
    pub children: usize,
    trail: &'a [Step],
}

impl Row<'_> {
    /// Keep the nearest branches when the viewport cannot fit the whole path.
    pub(super) fn guides(&self, levels: usize) -> String {
        let mut step = self.trail.last().unwrap();
        let mut parts = vec!["  "; self.depth.min(levels)];
        for (i, part) in parts.iter_mut().rev().enumerate() {
            if i == 0 {
                *part = if step.last { "└─" } else { "├─" };
            } else if !step.last {
                *part = "│ ";
            }
            step = &self.trail[step.parent];
        }
        parts.concat()
    }
}

fn parent(path: &str) -> Option<&str> {
    (path != ".").then(|| path.rsplit_once('/').map_or(".", |(name, _)| name))
}

impl Tree {
    pub(super) fn sync(&mut self, p: &Pool, cut: u32) {
        let cut = cut.min(p.len());
        if self.epoch != p.epoch() {
            *self = Self {
                epoch: p.epoch(),
                ..Self::default()
            };
        }
        if cut == self.cut {
            return;
        }
        let mut changed = cut < self.cut;
        if changed {
            self.paths.clear();
            self.cut = 0;
        }
        // A name can be observed before a file has bytes. At a held prefix
        // it must stay in that state until the reader explicitly advances.
        {
            let pending = Query {
                kind: Some(Kind::Data),
                ty: Some(super::worktree::ENTRY.into()),
                after: self.cut,
                at: Some(cut),
                ..Query::default()
            };
            for id in p.select(&pending) {
                let path = p.get(id).unwrap().name;
                if p.head_at(path, cut).is_none() {
                    changed |= self.put(path, id, false);
                }
            }
        }
        // Ask only the four path indexes for changes. `head` also excludes
        // compiler and watcher gaps, even if they carry a real path's name.
        for kind in [Kind::Removed, Kind::Directory, Kind::File, Kind::Gap] {
            let query = Query {
                kind: Some(kind),
                head: true,
                after: self.cut,
                at: Some(cut),
                ..Query::default()
            };
            for id in p.select(&query) {
                let path = p.get(id).unwrap().name;
                changed |= if kind == Kind::Removed {
                    self.remove(path)
                } else {
                    self.put(path, id, kind == Kind::Directory)
                };
            }
        }
        self.cut = cut;
        if changed {
            // A large scan may still be arriving while someone browses.
            // Fold once, keeping the path under their cursor reachable.
            if self.limit.is_none() && self.paths.len() > OPEN_LIMIT {
                self.limit = Some(1);
                let mut i = self.cursor;
                while i > 0 {
                    i = self.visible[i].parent;
                    self.branches.insert(self.visible[i].path.clone(), true);
                }
            }
            self.rebuild(None);
        }
    }

    fn put(&mut self, path: &str, id: Id, directory: bool) -> bool {
        if let Some(entry) = self.paths.get_mut(path) {
            entry.id = Some(id);
            return std::mem::replace(&mut entry.directory, directory) != directory;
        }
        let mut name = Name::from(path);
        self.paths.insert(
            name.clone(),
            Entry {
                id: Some(id),
                directory,
                ..Entry::default()
            },
        );
        // A partial scan or a standalone Pool can publish a child first.
        // Give missing parents a place, never an invented observation.
        while let Some(path) = parent(&name) {
            if let Some(entry) = self.paths.get_mut(path) {
                entry.children.insert(name);
                break;
            }
            let next = Name::from(path);
            let mut entry = Entry::default();
            entry.children.insert(name);
            self.paths.insert(next.clone(), entry);
            name = next;
        }
        true
    }

    fn remove(&mut self, mut path: &str) -> bool {
        let Some(entry) = self.paths.get_mut(path) else {
            return false;
        };
        entry.id = None;
        entry.directory = false;
        while self
            .paths
            .get(path)
            .is_some_and(|e| e.id.is_none() && e.children.is_empty())
        {
            self.paths.remove(path);
            self.branches.remove(path);
            let Some(up) = parent(path) else { break };
            self.paths.get_mut(up).unwrap().children.remove(path);
            path = up;
        }
        true
    }

    fn rebuild(&mut self, target: Option<&str>) {
        let prior = self.visible.get(self.cursor).map(|r| r.path.clone());
        let wanted = target.or(prior.as_deref()).unwrap_or(".");
        self.visible.clear();
        self.cursor = 0;
        let Some((root, entry)) = self.paths.get_key_value(".") else {
            return;
        };
        let limit = self.limit.unwrap_or(usize::MAX);
        let mut pending = vec![(root, entry, 0, true)];
        let mut folders = Vec::new();
        while let Some((path, entry, parent, last)) = pending.pop() {
            let index = self.visible.len();
            let depth = self.visible.get(parent).map_or(0, |r| r.depth + 1);
            let directory = entry.directory || !entry.children.is_empty();
            let open = directory && self.branches.get(path).copied().unwrap_or(depth < limit);
            if wanted
                .strip_prefix(path.as_ref())
                .is_some_and(|s| s.is_empty() || s.starts_with('/'))
            {
                self.cursor = index;
            }
            self.visible.push(Step {
                path: path.clone(),
                parent,
                depth,
                last,
                directory,
                open,
            });
            if open {
                // Visit folders first, preserving the sorted order within
                // both groups. Resolve each child once on the way down.
                let start = pending.len();
                for child in entry.children.iter().rev() {
                    let node = &self.paths[child];
                    let group = if node.directory || !node.children.is_empty() {
                        &mut folders
                    } else {
                        &mut pending
                    };
                    group.push((child, node, index, false));
                }
                pending.append(&mut folders);
                if let Some((_, _, _, last)) = pending.get_mut(start) {
                    *last = true;
                }
            }
        }
    }

    pub(super) fn len(&self) -> usize {
        self.visible.len()
    }

    pub(super) fn row(&self, index: usize) -> Option<Row<'_>> {
        let step = self.visible.get(index)?;
        let entry = &self.paths[&step.path];
        Some(Row {
            path: &step.path,
            id: entry.id,
            children: entry.children.len(),
            directory: step.directory,
            open: step.open,
            depth: step.depth,
            trail: &self.visible[..=index],
        })
    }

    pub(super) fn selected(&self) -> usize {
        self.cursor
    }

    pub(super) fn parent_index(&self, index: usize) -> Option<usize> {
        self.visible
            .get(index)
            .filter(|row| row.depth > 0)
            .map(|row| row.parent)
    }

    pub(super) fn select(&mut self, index: usize) {
        self.cursor = index.min(self.len().saturating_sub(1));
    }

    pub(super) fn reveal(&mut self, path: &str) -> bool {
        if !self.paths.contains_key(path) {
            return false;
        }
        let mut branch = path;
        while let Some(up) = parent(branch) {
            let (key, _) = self.paths.get_key_value(up).unwrap();
            self.branches.insert(key.clone(), true);
            branch = up;
        }
        self.rebuild(Some(path));
        true
    }

    pub(super) fn left(&mut self) {
        if let Some(row) = self.visible.get(self.cursor) {
            if row.open {
                self.toggle();
            } else {
                self.cursor = row.parent;
            }
        }
    }

    pub(super) fn right(&mut self) {
        if let Some(row) = self.visible.get(self.cursor) {
            if !row.open {
                self.toggle();
            } else if self
                .visible
                .get(self.cursor + 1)
                .is_some_and(|r| r.parent == self.cursor)
            {
                self.cursor += 1;
            }
        }
    }

    pub(super) fn toggle(&mut self) {
        if let Some(step) = self.visible.get(self.cursor).filter(|r| r.directory) {
            self.branches.insert(step.path.clone(), !step.open);
            self.rebuild(None);
        }
    }

    pub(super) fn zoom(&mut self, delta: isize) {
        match delta {
            0 => return,
            isize::MAX | isize::MIN => {
                self.limit = Some(if delta > 0 { usize::MAX } else { 1 });
                self.branches.clear();
            }
            1 if !self.branches.is_empty() => {
                // Manually folded branches may be at different depths.
                // Open just the directories that were already on screen.
                self.limit = Some(1);
                self.branches.clear();
                for row in self.visible.iter().filter(|r| r.directory) {
                    self.branches.insert(row.path.clone(), true);
                }
            }
            n => {
                let deepest = self.visible.iter().map(|r| r.depth).max().unwrap_or(0);
                let level = deepest.saturating_add_signed(n).max(1);
                if n < 0 {
                    self.limit = Some(self.limit.unwrap_or(usize::MAX).min(level));
                    for row in self.visible.iter().filter(|r| r.open && r.depth >= level) {
                        self.branches.remove(&row.path);
                    }
                } else {
                    self.limit = Some(level);
                }
            }
        }
        self.rebuild(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use halo_core::Evidence;

    fn paths(tree: &Tree) -> Vec<&str> {
        (0..tree.len()).map(|i| tree.row(i).unwrap().path).collect()
    }

    fn current(tree: &Tree) -> Row<'_> {
        tree.row(tree.selected()).unwrap()
    }

    #[test]
    fn heads_follow_the_cut_without_mixing_paths_or_build_gaps() {
        let mut p = Pool::new().unwrap();
        let mut tree = Tree::default();
        tree.sync(&p, 0);
        assert!(tree.row(0).is_none());
        p.directory(".").unwrap();
        p.directory("src").unwrap();
        let first = p.put("src/a.c", "c", b"2").unwrap();
        p.put("src/a.c.bak", "c", b"2").unwrap();
        let cut = p.len();
        tree.sync(&p, cut);
        assert!(tree.reveal("src/a.c"));
        assert_eq!(current(&tree).id, Some(first));
        assert!(!current(&tree).directory);

        let gap = p.missing("src/a.c", "read-incomplete").unwrap();
        p.add(
            Kind::Gap,
            "src/a.c",
            "external-input",
            None,
            Evidence::Unknown,
        )
        .unwrap();
        p.add(
            Kind::Gap,
            "worktree",
            "notification-loss",
            None,
            Evidence::Unknown,
        )
        .unwrap();
        tree.sync(&p, p.len());
        assert_eq!(current(&tree).id, Some(gap));
        assert_eq!(paths(&tree), [".", "src", "src/a.c", "src/a.c.bak"]);
        p.put("src/a.c", "c", b"10").unwrap();
        let undo = p.put("src/a.c", "c", b"2").unwrap();
        p.put("README", "utf8", b"read").unwrap();
        tree.sync(&p, p.len());
        assert_eq!(current(&tree).id, Some(undo));
        assert_ne!(undo, first);
        tree.sync(&p, cut);
        assert_eq!(current(&tree).id, Some(first));
        assert!(!tree.reveal("README"));
        p.remove("src/a.c").unwrap();
        tree.sync(&p, p.len());
        assert_eq!(current(&tree).path, "src");
        assert!(!tree.reveal("src/a.c"));
        assert_eq!(paths(&tree), [".", "src", "src/a.c.bak", "README"]);
    }

    #[test]
    fn folders_and_zoom_keep_the_nearest_visible_parent() {
        let mut p = Pool::new().unwrap();
        p.directory(".").unwrap();
        p.put("src/図面/parts.c", "c", b"x").unwrap();
        p.put("src.txt", "utf8", b"x").unwrap();
        let mut tree = Tree::default();
        tree.sync(&p, p.len());
        assert_eq!(
            paths(&tree),
            [".", "src", "src/図面", "src/図面/parts.c", "src.txt"]
        );
        assert_eq!(tree.row(1).unwrap().id, None);
        assert!(tree.row(1).unwrap().directory);
        assert_eq!(tree.row(2).unwrap().guides(2), "│ └─");
        assert_eq!(tree.row(3).unwrap().guides(1), "└─");
        assert_eq!(tree.row(3).unwrap().guides(0), "");
        tree.select(3);
        tree.zoom(-1);
        assert_eq!(current(&tree).path, "src/図面");
        assert!(!current(&tree).open);
        tree.zoom(isize::MIN);
        assert_eq!(paths(&tree), [".", "src", "src.txt"]);
        assert_eq!(current(&tree).path, "src");
        tree.zoom(1);
        assert_eq!(paths(&tree), [".", "src", "src/図面", "src.txt"]);
        tree.right();
        tree.right();
        assert!(current(&tree).open);
        tree.right();
        assert_eq!(current(&tree).path, "src/図面/parts.c");
        tree.left();
        tree.left();
        assert!(!current(&tree).open);
        tree.select(0);
        tree.toggle();
        assert_eq!(tree.len(), 1);
        assert!(tree.reveal("src/図面/parts.c"));
        assert_eq!(current(&tree).depth, 3);
        let folder = p.directory("src").unwrap();
        p.remove("src/図面/parts.c").unwrap();
        tree.sync(&p, p.len());
        assert_eq!(current(&tree).id, Some(folder));
        assert_eq!(paths(&tree), [".", "src", "src.txt"]);
    }

    #[test]
    fn zooming_out_keeps_other_folders_closed() {
        let mut p = Pool::new().unwrap();
        p.put("a/b/c/d", "bytes", b"x").unwrap();
        p.put("e/f/g/h", "bytes", b"x").unwrap();
        let mut tree = Tree::default();
        tree.sync(&p, p.len());
        tree.select(1);
        tree.left();
        tree.zoom(-1);
        assert_eq!(paths(&tree), [".", "a", "e", "e/f", "e/f/g"]);
        tree.zoom(1);
        assert_eq!(
            paths(&tree),
            [".", "a", "a/b", "e", "e/f", "e/f/g", "e/f/g/h"]
        );
        tree.zoom(-1);
        assert_eq!(paths(&tree), [".", "a", "a/b", "e", "e/f", "e/f/g"]);
    }

    #[test]
    fn a_large_scan_keeps_selection_and_an_explicit_zoom() {
        let mut p = Pool::new().unwrap();
        let selected = p.put("src/live.c", "c", b"2").unwrap();
        let mut tree = Tree::default();
        tree.sync(&p, p.len());
        tree.select(2);
        for i in 0..OPEN_LIMIT {
            p.put(&format!("build/{i}"), "bytes", b"x").unwrap();
        }
        tree.sync(&p, p.len());
        assert_eq!(current(&tree).id, Some(selected));
        assert_eq!(paths(&tree), [".", "build", "src", "src/live.c"]);
        tree.zoom(isize::MAX);
        assert_eq!(tree.len(), OPEN_LIMIT + 4);
        let changed = p.put("src/live.c", "c", b"10").unwrap();
        tree.sync(&p, p.len());
        assert_eq!(current(&tree).id, Some(changed));
        assert_eq!(tree.len(), OPEN_LIMIT + 4);
    }
}
