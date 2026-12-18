//! Portable polling. A save settles after two matching scans.

use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs,
    hash::{DefaultHasher, Hasher},
    io::{self, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};

pub(super) struct Watcher<'a> {
    root: &'a Path,
    current: Snapshot,
    state: ScanState,
}

enum ScanState {
    Stable,
    Settling(Snapshot),
    Interrupted,
}

impl<'a> Watcher<'a> {
    pub fn new(root: &'a Path) -> io::Result<Self> {
        Ok(Self {
            root,
            current: snapshot(root)?,
            state: ScanState::Stable,
        })
    }

    pub fn file_count(&self) -> usize {
        self.current.len()
    }

    pub fn capture(&self) -> Result<crate::store::Files, String> {
        crate::document::capture(self.root, self.current.0.keys())
    }

    pub fn is_current(&self) -> io::Result<bool> {
        Ok(snapshot(self.root)? == self.current)
    }

    pub fn poll(&mut self) -> Option<Vec<PathBuf>> {
        let next = match snapshot(self.root) {
            Ok(next) => next,
            Err(error) => {
                if !matches!(self.state, ScanState::Interrupted) {
                    eprintln!("halo | scan interrupted ({error}), retrying");
                }
                self.state = ScanState::Interrupted;
                return None;
            }
        };
        if matches!(self.state, ScanState::Interrupted) {
            eprintln!("halo | scan restored");
        }
        if next == self.current {
            self.state = ScanState::Stable;
            return None;
        }
        if !matches!(&self.state, ScanState::Settling(scan) if scan == &next) {
            self.state = ScanState::Settling(next);
            return None;
        }
        self.state = ScanState::Stable;
        let changed = next.changes_since(&self.current);
        self.current = next;
        Some(changed)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Stamp {
    bytes: u64,
    modified: SystemTime,
    #[cfg(unix)]
    inode: u64,
    fingerprint: Option<u64>,
}

impl Stamp {
    fn changed_from(&self, old: &Self) -> bool {
        #[cfg(unix)]
        if self.inode != old.inode {
            return true;
        }
        // Adding a file can shift a different file out of the bounded sample.
        // Only compare digests if both scans actually read this path.
        self.bytes != old.bytes
            || self.modified != old.modified
            || self
                .fingerprint
                .zip(old.fingerprint)
                .is_some_and(|(a, b)| a != b)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Snapshot(BTreeMap<PathBuf, Stamp>);

impl Snapshot {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn changes_since(&self, old: &Self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for (path, stamp) in &self.0 {
            if old
                .0
                .get(path)
                .is_none_or(|previous| stamp.changed_from(previous))
            {
                paths.push(path.clone());
            }
        }
        paths.extend(old.0.keys().filter(|p| !self.0.contains_key(*p)).cloned());
        paths.sort_unstable();
        paths
    }
}

fn ignored(name: &OsStr, directory: bool) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    if name.eq_ignore_ascii_case(crate::document::ATTACHMENTS) {
        return true;
    }
    if directory {
        return matches!(
            name,
            ".git"
                | ".hg"
                | ".svn"
                | ".jj"
                | ".halo"
                | "target"
                | "build"
                | "out"
                | "dist"
                | "CMakeFiles"
                | "node_modules"
                | "__pycache__"
                | ".venv"
                | "venv"
                | ".gradle"
                | ".cache"
                | ".next"
                | ".pytest_cache"
                | ".mypy_cache"
                | ".ruff_cache"
                | ".vs"
                | ".idea"
        ) || name.starts_with("cmake-build-")
            || name.starts_with(".halo-stage-");
    }
    crate::document::is_document(Path::new(name))
        || matches!(name, ".git" | ".DS_Store" | "Thumbs.db")
        || name.starts_with(".#")
        || (name.starts_with('#') && name.ends_with('#'))
        || [".swp", ".swo", ".swx", ".tmp", "~"]
            .iter()
            .any(|s| name.ends_with(s))
}

fn at(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

fn snapshot(root: &Path) -> io::Result<Snapshot> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    #[cfg(windows)]
    use std::os::windows::fs::MetadataExt;

    let mut files = BTreeMap::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        let directory = root.join(&relative);
        for entry in fs::read_dir(&directory).map_err(|e| at(&directory, e))? {
            let entry = entry.map_err(|e| at(&directory, e))?;
            // DirEntry::metadata does not follow symlinks.
            let meta = entry.metadata().map_err(|e| at(&entry.path(), e))?;
            #[cfg(windows)]
            if meta.file_attributes() & 0x400 != 0 {
                // FILE_ATTRIBUTE_REPARSE_POINT, including directory junctions.
                continue;
            }
            let name = entry.file_name();
            if ignored(&name, meta.is_dir()) {
                continue;
            }
            if meta.is_dir() {
                pending.push(relative.join(name));
            } else if meta.is_file() {
                files.insert(
                    relative.join(name),
                    Stamp {
                        bytes: meta.len(),
                        modified: meta.modified().map_err(|e| at(&entry.path(), e))?,
                        #[cfg(unix)]
                        inode: meta.ino(),
                        fingerprint: None,
                    },
                );
            }
        }
    }

    // Catch same-size rewrites on coarse clocks without reading a whole tree
    // on each tick. Choose the sample in path order, independent of read_dir.
    const SMALL: u64 = 8192;
    const MAX_FILES: usize = 64;
    let mut buffer = Vec::new();
    for (path, stamp) in files
        .iter_mut()
        .filter(|(_, s)| (1..=SMALL).contains(&s.bytes))
        .take(MAX_FILES)
    {
        buffer.clear();
        let full = root.join(path);
        fs::File::open(&full)
            .and_then(|file| file.take(SMALL).read_to_end(&mut buffer))
            .map_err(|e| at(&full, e))?;
        let mut hash = DefaultHasher::new();
        hash.write(&buffer);
        stamp.fingerprint = Some(hash.finish());
    }
    Ok(Snapshot(files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Tree(PathBuf);

    impl Tree {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "halo watch {}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn attachment_edits_do_not_trigger_rebuilds() {
        let Tree(ref root) = Tree::new();
        let mut files = Watcher::new(root).unwrap();
        let dir = root.join("notes").join(".CoDeX-AtTaChMeNtS");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("sample.md"), "local").unwrap();
        assert!(files.is_current().unwrap());
        let guide = "notes/.codex-attachments-guide.md";
        fs::write(root.join(guide), "keep this").unwrap();
        assert_eq!(files.poll(), None);
        assert_eq!(files.poll(), Some(vec![PathBuf::from(guide)]));
        fs::write(dir.join("sample.md"), "new edit").unwrap();
        assert!(files.is_current().unwrap());
        assert_eq!(files.capture().unwrap().len(), 1);
    }

    #[test]
    fn checking_a_build_does_not_consume_an_edit() {
        let Tree(ref root) = Tree::new();
        let mut files = Watcher::new(root).unwrap();
        let path = root.join("main.c");
        fs::write(&path, "draft").unwrap();
        assert!(!files.is_current().unwrap());
        assert_eq!(files.poll(), None);
        fs::write(&path, "final version").unwrap();
        assert_eq!(files.poll(), None);
        assert_eq!(files.poll(), Some(vec![PathBuf::from("main.c")]));
        assert!(files.is_current().unwrap());
        assert_eq!(files.poll(), None);
    }

    #[test]
    fn interrupted_scan_requires_two_fresh_matches() {
        let Tree(ref root) = Tree::new();
        let project = root.join("project");
        let away = root.join("away");
        fs::create_dir(&project).unwrap();
        let mut files = Watcher::new(&project).unwrap();
        fs::write(project.join("main.c"), "new").unwrap();
        assert_eq!(files.poll(), None);
        fs::rename(&project, &away).unwrap();
        assert_eq!(files.poll(), None);
        fs::rename(&away, &project).unwrap();
        assert_eq!(files.poll(), None);
        assert_eq!(files.poll(), Some(vec![PathBuf::from("main.c")]));
    }

    #[test]
    fn changes_are_sorted_relative_and_include_same_stamp_writes() {
        let Tree(ref root) = Tree::new();
        let main = root.join("main.c");
        fs::write(&main, "abc").unwrap();
        let time = main.metadata().unwrap().modified().unwrap();
        fs::write(root.join("z"), "old").unwrap();
        let before = snapshot(root).unwrap();
        assert_eq!(before, snapshot(root).unwrap());
        fs::write(&main, "123").unwrap();
        fs::File::options()
            .write(true)
            .open(&main)
            .unwrap()
            .set_modified(time)
            .unwrap();
        fs::remove_file(root.join("z")).unwrap();
        fs::create_dir(root.join("a")).unwrap();
        fs::write(root.join("a/b"), "").unwrap();
        assert_eq!(
            snapshot(root).unwrap().changes_since(&before),
            ["a/b", "main.c", "z"].map(PathBuf::from)
        );
    }

    #[test]
    fn adding_a_file_does_not_report_a_changed_sample_neighbor() {
        let Tree(ref root) = Tree::new();
        for i in 0..65 {
            fs::write(root.join(format!("entry-{i}")), "a").unwrap();
        }
        let before = snapshot(root).unwrap();
        fs::write(root.join("a"), "b").unwrap();
        let after = snapshot(root).unwrap();
        assert_eq!(after.changes_since(&before), [PathBuf::from("a")]);
        assert_eq!(before.changes_since(&after), [PathBuf::from("a")]);
    }

    #[test]
    fn ignores_generated_files_and_detects_atomic_save() {
        let Tree(ref root) = Tree::new();
        fs::write(root.join("main.c"), "old").unwrap();
        let before = snapshot(root).unwrap();
        for dir in [
            ".git",
            ".halo",
            ".halo-stage-103-1-200",
            "build",
            "target",
            "__pycache__",
            "node_modules",
        ] {
            fs::create_dir(root.join(dir)).unwrap();
            fs::write(root.join(dir).join("output"), "a").unwrap();
        }
        fs::write(root.join("main.c.tmp"), "new").unwrap();
        assert_eq!(snapshot(root).unwrap(), before);
        fs::rename(root.join("main.c.tmp"), root.join("main.c")).unwrap();
        let after = snapshot(root).unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after.changes_since(&before), [PathBuf::from("main.c")]);
        assert!(snapshot(&root.join("missing")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn skips_links_and_sockets_and_preserves_filename_bytes() {
        use std::os::unix::{ffi::OsStrExt, fs::symlink, net::UnixListener};
        let Tree(ref root) = Tree::new();
        let before = snapshot(root).unwrap();
        symlink(root, root.join("loop")).unwrap();
        let _socket = UnixListener::bind(root.join("socket")).unwrap();
        // APFS rejects ill-formed UTF-8 before the watcher can see the entry.
        #[cfg(target_os = "macos")]
        let name = OsStr::from_bytes("src-π".as_bytes());
        #[cfg(not(target_os = "macos"))]
        let name = OsStr::from_bytes(b"src-\xff");
        fs::write(root.join(name), "text").unwrap();
        assert_eq!(
            snapshot(root).unwrap().changes_since(&before),
            [PathBuf::from(name)]
        );
    }
}
