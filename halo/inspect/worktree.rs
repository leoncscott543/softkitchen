//! Observe regular files while they change, including generated worktree inputs.
//! Filesystem notifications are hints. Reconcile after loss and on a timer.
use super::Feed;
use crate::document;
use halo_core::{Error, Evidence, Id, Pool, Relation};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs::{self, File, Metadata},
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::Ordering,
        mpsc::{SyncSender, TrySendError},
    },
    time::{Duration, Instant, SystemTime},
};

const FILE_LIMIT: u64 = 64 << 20;
const SETTLE: Duration = Duration::from_millis(25);
// Leave room for producers during a burst. Only the smaller working set
// needs sorting and coalescing before we return to the queue.
const HINT_CAPACITY: usize = 16_384;
const HINT_BATCH: usize = 1_024;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    len: u64,
    time: Option<SystemTime>,
    dir: bool,
    link: bool,
    #[cfg(unix)]
    inode: u64,
    #[cfg(unix)]
    changed: (i64, i64),
}

impl From<&Metadata> for Stamp {
    fn from(m: &Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        #[cfg(windows)]
        use std::os::windows::fs::MetadataExt;
        Self {
            len: m.len(),
            time: m.modified().ok(),
            dir: m.is_dir(),
            #[cfg(windows)]
            link: m.file_attributes() & 0x400 != 0,
            #[cfg(not(windows))]
            link: m.is_symlink(),
            #[cfg(unix)]
            inode: m.ino(),
            #[cfg(unix)]
            changed: (m.ctime(), m.ctime_nsec()),
        }
    }
}

fn path_name(path: &Path) -> Option<String> {
    if path
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return None;
    }
    let name = path.to_str()?.replace(std::path::MAIN_SEPARATOR, "/");
    if document::private(&name)
        || name
            .split('/')
            .any(|s| matches!(s, ".svn" | ".hg" | ".jj") || s.starts_with(".halo-stage-"))
    {
        return None;
    }
    Some(name)
}

fn file_type(path: &Path, b: &[u8]) -> &'static str {
    match path.extension().and_then(|s| s.to_str()) {
        Some("c") => "c",
        Some("h") => "header",
        Some("rs") => "rust",
        Some("ll") => "llvm",
        Some("o" | "obj") => "object",
        Some("md") => "markdown",
        Some("toml") => "toml",
        _ if b.starts_with(b"\x7fELF") => "elf",
        _ if b.starts_with(b"MZ") => "mz",
        _ if !b.contains(&0) && std::str::from_utf8(b).is_ok() => "utf8",
        _ => "bytes",
    }
}

fn read_file(path: &Path, before: Stamp) -> io::Result<Vec<u8>> {
    let mut opts = File::options();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = opts.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || Stamp::from(&meta) != before {
        return Err(io::Error::other("changed before read"));
    }
    let mut bytes = Vec::with_capacity(before.len as usize);
    (&file).take(FILE_LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != before.len
        || Stamp::from(&file.metadata()?) != before
        || Stamp::from(&path.symlink_metadata()?) != before
    {
        return Err(io::Error::other("changed during read"));
    }
    Ok(bytes)
}

struct Tree<'a> {
    root: &'a Path,
    feed: &'a Feed,
    seen: BTreeMap<PathBuf, Stamp>,
    changed: bool,
    incomplete: bool,
    arrivals: Option<super::capture::Arrivals>,
}

impl Tree<'_> {
    // Issue membership only for the new occurrence. Repeated OS notifications are cheap.
    fn publish(
        &mut self,
        path: &Path,
        f: impl FnOnce(&mut Pool, &str) -> halo_core::Result<Id>,
    ) -> Result<Option<Id>, String> {
        let Some(name) = path_name(path) else {
            return Ok(None);
        };
        let mut p = self.feed.pool.write().unwrap();
        let old = p.head(&name);
        let id = match f(&mut p, &name) {
            Err(Error::PayloadLimit) => p.missing(&name, "payload-limit"),
            result => result,
        }
        .map_err(|e| e.to_string())?;
        if Some(id) != old {
            let parent = path
                .parent()
                .and_then(path_name)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| ".".into());
            if let Some(dir) = p.head(&parent) {
                p.connect(
                    id,
                    Relation::Part,
                    dir,
                    "entry",
                    Some(dir),
                    Evidence::Observed,
                )
                .map_err(|e| e.to_string())?;
            }
            self.changed = true;
            drop(p);
            self.feed.reader.unpark();
            return Ok(Some(id));
        }
        Ok(None)
    }

    fn sample(&mut self, path: &Path, meta: &Metadata, force: bool) -> Result<(), String> {
        let mut stamp = Stamp::from(meta);
        if !force && self.seen.get(path) == Some(&stamp) {
            return Ok(());
        }
        let mut retry = false;
        let data = if stamp.link {
            Err("link")
        } else if stamp.dir {
            Ok(None)
        } else if !meta.is_file() {
            Err("special")
        } else if stamp.len > FILE_LIMIT {
            Err("file-limit")
        } else {
            let full = self.root.join(path);
            // Create and write can arrive in separate notifications. Give
            // a moving file one fresh attempt. Never publish a torn read.
            read_file(&full, stamp)
                .or_else(|first| {
                    let new = full.symlink_metadata()?;
                    let fresh = Stamp::from(&new);
                    if !new.is_file() || fresh.link || fresh.len > FILE_LIMIT || fresh == stamp {
                        return Err(first);
                    }
                    self.feed.retries.fetch_add(1, Ordering::Relaxed);
                    stamp = fresh;
                    read_file(&full, stamp)
                })
                .map(Some)
                .map_err(|_| {
                    retry = true;
                    "read-incomplete"
                })
        };
        match &data {
            Ok(Some(b)) => {
                let ty = file_type(path, b);
                let bytes = halo_core::Prepared::new(b).map_err(|e| e.to_string())?;
                let updated = self.publish(path, |p, name| p.put_prepared(name, ty, bytes))?;
                if let (Some(id), Some(arrivals)) = (updated, &mut self.arrivals) {
                    arrivals
                        .observe(self.feed, id, b)
                        .map_err(|e| e.to_string())?;
                }
            }
            Ok(None) => {
                self.publish(path, Pool::directory)?;
            }
            Err(reason) => {
                self.publish(path, |p, name| p.missing(name, reason))?;
            }
        }
        let mut stored = stamp;
        if retry {
            stored.len = u64::MAX;
        }
        self.seen.insert(path.to_owned(), stored);
        Ok(())
    }

    /// Never translate a failed enumeration into deletion of an entire subtree.
    fn scan(&mut self, force: bool) -> Result<(), String> {
        // Prioritize the files someone is editing. Generated trees still
        // participate, including dependencies under a build directory.
        let mut pending = VecDeque::from([PathBuf::new()]);
        let mut generated = VecDeque::new();
        let mut visited = BTreeSet::new();
        let mut excluded = 0;
        let mut complete = true;
        while let Some(dir) = pending.pop_front().or_else(|| generated.pop_front()) {
            if self.feed.stopping() {
                return Ok(());
            }
            let full = self.root.join(&dir);
            // A queued directory could have been replaced by a link since
            // enumeration. Recheck before opening it, including the root.
            if !full
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir() && !Stamp::from(&m).link)
                || !full.canonicalize().is_ok_and(|actual| actual == full)
            {
                complete = false;
                continue;
            }
            let Ok(entries) = fs::read_dir(&full) else {
                complete = false;
                continue;
            };
            let mut paths = Vec::new();
            for entry in entries {
                match entry {
                    Ok(e) => paths.push(dir.join(e.file_name())),
                    Err(_) => complete = false,
                }
            }
            paths.sort_unstable();
            for path in paths {
                if self.feed.stopping() {
                    return Ok(());
                }
                if path_name(&path).is_none() {
                    excluded += 1;
                    continue;
                }
                let Ok(meta) = self.root.join(&path).symlink_metadata() else {
                    complete = false;
                    continue;
                };
                if meta.is_dir() && !Stamp::from(&meta).link {
                    if matches!(
                        path.file_name().and_then(|n| n.to_str()),
                        Some("target" | "build" | "node_modules" | ".venv" | ".cache" | "dist")
                    ) {
                        generated.push_back(path.clone());
                    } else {
                        pending.push_back(path.clone());
                    }
                }
                self.sample(&path, &meta, force)?;
                visited.insert(path);
            }
        }
        self.feed.excluded.store(excluded, Ordering::Relaxed);
        if !complete {
            if !self.incomplete {
                self.feed.gap("worktree", "scan-incomplete")?;
            }
        } else {
            let removed: Vec<_> = self
                .seen
                .keys()
                .filter(|p| !visited.contains(*p))
                .cloned()
                .collect();
            for path in removed.into_iter().rev() {
                self.publish(&path, Pool::remove)?;
                self.seen.remove(&path);
            }
        }
        self.incomplete = !complete;
        Ok(())
    }

    fn refresh(&mut self, missed: usize) -> Result<(), String> {
        if missed != 0 {
            self.feed.lost.fetch_add(missed, Ordering::Relaxed);
            self.feed.gap("worktree", "notification-loss")?;
        }
        // A lost hint can be the only evidence of a same-size replacement
        // on a filesystem with a coarse timestamp. Read through matching stamps.
        self.scan(missed != 0)
    }

    fn reconcile(&mut self, events: BTreeSet<PathBuf>) -> Result<(), String> {
        if !self
            .root
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && !Stamp::from(&m).link)
        {
            return self.scan(false);
        }
        let mut rescan = false;
        for full in events {
            if self.feed.stopping() {
                return Ok(());
            }
            let Ok(path) = full.strip_prefix(self.root) else {
                rescan = true;
                continue;
            };
            if path.as_os_str().is_empty() {
                rescan = true;
                continue;
            }
            if path_name(path).is_none() {
                continue;
            }
            let mut safe = true;
            for parent in path
                .ancestors()
                .skip(1)
                .take_while(|p| !p.as_os_str().is_empty())
            {
                if !self.seen.get(parent).is_some_and(|s| s.dir && !s.link)
                    || !self
                        .root
                        .join(parent)
                        .symlink_metadata()
                        .is_ok_and(|m| m.is_dir() && !Stamp::from(&m).link)
                {
                    safe = false;
                    break;
                }
            }
            if !safe || self.seen.get(path).is_some_and(|s| s.dir) {
                rescan = true;
                continue;
            }
            match full.symlink_metadata() {
                Ok(m) if !m.is_dir() => self.sample(path, &m, true)?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    if self.seen.remove(path).is_some() {
                        self.publish(path, Pool::remove)?;
                    }
                }
                _ => rescan = true,
            }
        }
        if rescan {
            self.scan(false)?;
        }
        Ok(())
    }
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn subscribe(
    root: &Path,
    tx: SyncSender<PathBuf>,
    lost: std::sync::Arc<std::sync::atomic::AtomicUsize>,
) -> Option<notify::RecommendedWatcher> {
    use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
    let mut watcher = RecommendedWatcher::new(
        move |result: notify::Result<Event>| match result {
            Ok(e) if !e.need_rescan() => {
                if matches!(e.kind, EventKind::Access(_)) {
                    return;
                }
                for path in e.paths {
                    if matches!(tx.try_send(path), Err(TrySendError::Full(_))) {
                        lost.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            _ => {
                lost.fetch_add(1, Ordering::Relaxed);
            }
        },
        Config::default().with_follow_symlinks(false),
    )
    .ok()?;
    watcher.watch(root, RecursiveMode::Recursive).ok()?;
    Some(watcher)
}

pub(super) fn watch(
    root: &Path,
    once: bool,
    feed: &Feed,
    compiler: Option<SyncSender<()>>,
) -> Result<(), String> {
    let mut tree = Tree {
        root,
        feed,
        seen: BTreeMap::new(),
        changed: false,
        incomplete: false,
        arrivals: None,
    };
    let native = cfg!(any(windows, target_os = "linux", target_os = "macos"));
    let capacity = if native && !once { HINT_CAPACITY } else { 0 };
    let (tx, rx) = std::sync::mpsc::sync_channel::<PathBuf>(capacity);
    let lost = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    let watcher = if once {
        None
    } else {
        subscribe(root, tx.clone(), lost.clone())
    };
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    let watcher: Option<()> = None;
    let tick = if watcher.is_some() {
        Duration::from_secs(3)
    } else {
        Duration::from_millis(250)
    };
    feed.pool
        .write()
        .unwrap()
        .directory(".")
        .map_err(|e| e.to_string())?;
    tree.scan(false)?;
    // Baseline binaries are ordinary worktree bytes. Decode new native
    // emissions as they arrive, independently of how someone builds them.
    tree.arrivals = Some(super::capture::Arrivals::default());
    feed.status(if once {
        "indexed"
    } else if watcher.is_some() {
        "watching"
    } else {
        "polling"
    });
    let mut last = Instant::now();
    let mut due = Some(last);
    loop {
        if feed.stopping() {
            break;
        }
        if due.is_some_and(|t| Instant::now() >= t) {
            if let Some(sender) = &compiler {
                if let Err(TrySendError::Disconnected(_)) = sender.try_send(()) {
                    return Err("build adapter stopped".into());
                }
            }
            tree.changed = false;
            due = None;
        }
        if once {
            break;
        }
        if let Ok(path) = rx.recv_timeout(SETTLE) {
            let mut events = BTreeSet::from([path]);
            events.extend(rx.try_iter().take(HINT_BATCH - 1));
            tree.reconcile(events)?;
        }
        let missed = lost.swap(0, Ordering::Relaxed);
        if missed != 0 || last.elapsed() >= tick {
            tree.refresh(missed)?;
            last = Instant::now();
        }
        if tree.changed {
            due = Some(Instant::now() + SETTLE);
            tree.changed = false;
        }
    }
    drop(tx);
    Ok(())
}

#[test]
fn notification_loss_forces_a_read_even_when_the_stamp_matches() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("halo/fixtures/dinner")
        .canonicalize()
        .unwrap();
    let path = PathBuf::from("main.c");
    let file = root.join(&path);
    let now = fs::read(&file).unwrap();
    let feed = Feed::new().unwrap();
    let mut tree = Tree {
        root: &root,
        feed: &feed,
        seen: BTreeMap::from([(path, Stamp::from(&file.symlink_metadata().unwrap()))]),
        changed: false,
        incomplete: false,
        arrivals: None,
    };
    // Model an earlier file with exactly the same metadata. Leave the fixture alone.
    let old = feed
        .pool
        .write()
        .unwrap()
        .put("main.c", "c", &vec![b' '; now.len()])
        .unwrap();
    tree.refresh(0).unwrap();
    assert_eq!(feed.pool.read().unwrap().head("main.c"), Some(old));
    tree.refresh(3).unwrap();
    let p = feed.pool.read().unwrap();
    let head = p.head("main.c").unwrap();
    assert_ne!(head, old);
    assert_eq!(p.bytes(head).unwrap().to_vec(), now);
    assert_eq!(p.bytes(old).unwrap().to_vec(), vec![b' '; now.len()]);
    assert_eq!(feed.lost.load(Ordering::Relaxed), 3);
    assert_eq!(p.stats().path_gaps, 0);
    assert_eq!(
        p.count(&halo_core::Query::parse("kind=gap type=notification-loss").unwrap()),
        1
    );
}
