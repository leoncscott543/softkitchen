//! Observe regular files while they change, including generated worktree inputs.
//! Filesystem notifications are hints. Reconcile after loss and on a timer.
use super::Feed;
mod opening;

pub(super) const ENTRY: &str = "dir-entry";
use crate::document;
use halo_core::{CapturePool as Pool, Error, Evidence, Id, Relation};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs::{self, File, Metadata},
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::Ordering,
        mpsc::{Receiver, SyncSender, TrySendError},
    },
    time::{Duration, Instant, SystemTime},
};

const FILE_LIMIT: u64 = 64 << 20;
const SETTLE: Duration = Duration::from_millis(25);
// Leave room for producers during a burst. Only the smaller working set
// needs sorting and coalescing before we return to the queue.
const HINT_CAPACITY: usize = 16_384;
const HINT_BATCH: usize = 1_024;
// A directory walk can take seconds. Let queued edits through between reads.
const YIELD_TO_EDITS: Duration = Duration::from_millis(8);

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

fn read_file(path: &Path, before: Stamp) -> io::Result<Arc<Vec<u8>>> {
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
    let mut bytes = vec![0; before.len as usize];
    (&file).read_exact(&mut bytes)?;
    if (&file).read(&mut [0])? != 0
        || Stamp::from(&file.metadata()?) != before
        || Stamp::from(&path.symlink_metadata()?) != before
    {
        return Err(io::Error::other("changed during read"));
    }
    Ok(Arc::new(bytes))
}

// Retain one path per entry between reconciliation passes. A deferred
// baseline member must not claim the edit reserve during a blanket rescan.
struct Seen {
    stamp: Stamp,
    pass: u64,
    deferred: bool,
}

#[derive(Clone, Copy)]
enum Visit {
    Baseline,
    Scan,
    Recovery,
    Notification,
}

struct Tree<'a> {
    root: &'a Path,
    feed: &'a Feed,
    seen: BTreeMap<PathBuf, Seen>,
    pass: u64,
    baseline_limit: u64,
    changed: bool,
    incomplete: bool,
    arrivals: Option<super::capture::Arrivals>,
    hints: Option<&'a Receiver<PathBuf>>,
    first: Option<&'a Path>,
    events: Option<super::events::Events>,
    rescan: bool,
}

impl<'a> Tree<'a> {
    fn new(root: &'a Path, feed: &'a Feed, keep_room: bool) -> Self {
        let budget = feed.pool.read().unwrap().limits().payload_bytes;
        // A full worktree should leave room to observe the next save.
        let reserve = if keep_room {
            (budget / 8).min(FILE_LIMIT)
        } else {
            0
        };
        Self {
            root,
            feed,
            seen: BTreeMap::new(),
            pass: 0,
            baseline_limit: budget - reserve,
            changed: false,
            incomplete: false,
            arrivals: None,
            hints: None,
            first: None,
            events: None,
            rescan: false,
        }
    }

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
            p.publish_ready();
            drop(p);
            self.feed.reader.unpark();
            return Ok(Some(id));
        }
        Ok(None)
    }

    fn fits_baseline(&self, len: u64) -> bool {
        let used = self.feed.pool.read().unwrap().stats().unique_bytes;
        len <= self.baseline_limit.saturating_sub(used)
    }

    fn sample(&mut self, path: &Path, meta: &Metadata, visit: Visit) -> Result<(), String> {
        let mut stamp = Stamp::from(meta);
        let baseline = matches!(visit, Visit::Baseline);
        if let Some(prior) = self.seen.get_mut(path) {
            // A direct notification may have supplied newer metadata than
            // the directory entry we just reached in this pass.
            if prior.pass == self.pass && !matches!(visit, Visit::Notification) {
                return Ok(());
            }
            prior.pass = self.pass;
            let read = match visit {
                Visit::Baseline | Visit::Scan => false,
                Visit::Recovery => !prior.deferred,
                Visit::Notification => true,
            };
            if !read && prior.stamp == stamp {
                return Ok(());
            }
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
        } else if baseline && !self.fits_baseline(stamp.len) {
            // Admission uses the upper bound before I/O. An unseen duplicate
            // can also be deferred. Its next notification gets a fresh chance.
            Err("baseline-limit")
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
                    if baseline && !self.fits_baseline(fresh.len) {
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
                let bytes = halo_core::Prepared::shared(b).map_err(|e| e.to_string())?;
                let updated = self.publish(path, |p, name| p.put_prepared(name, ty, bytes))?;
                if let (Some(queue), Some(id)) = (&self.arrivals, updated.filter(|_| !baseline)) {
                    queue.offer(self.feed, id, b)?;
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
        self.seen.insert(
            path.to_owned(),
            Seen {
                stamp: stored,
                pass: self.pass,
                deferred: matches!(data, Err("baseline-limit")),
            },
        );
        Ok(())
    }

    fn poll_events(&mut self) -> Result<(), String> {
        if let Some(events) = &mut self.events {
            events.poll(self.feed, false)?;
        }
        Ok(())
    }

    fn service(&mut self, next: &mut Instant, tracing: bool) -> Result<(), String> {
        if (self.hints.is_some() || self.events.is_some()) && Instant::now() >= *next {
            if let Some(rx) = self.hints {
                if let Ok(first) = rx.try_recv() {
                    self.accept(first, rx)?;
                }
            }
            if tracing {
                self.poll_events()?;
            }
            *next = Instant::now() + YIELD_TO_EDITS;
        }
        Ok(())
    }

    /// Never translate a failed enumeration into deletion of an entire subtree.
    fn scan(&mut self, force: bool) -> Result<(), String> {
        // Prioritize the files someone is editing. Generated trees still
        // participate, including dependencies under a build directory.
        let mut pending = VecDeque::from([PathBuf::new()]);
        let mut generated = VecDeque::new();
        self.pass += 1;
        self.rescan = false;
        let visit = if force {
            Visit::Recovery
        } else if self.pass == 1 {
            Visit::Baseline
        } else {
            Visit::Scan
        };
        let mut next_edit = Instant::now();
        let mut opening = opening::Opening::default();
        // A recorder can only refer to a file directly in the project root.
        // Wait for that observation (or the end of the root directory) before
        // binding the first log byte, then let it advance during the walk.
        let mut tracing = self.pass != 1;
        let source = if tracing {
            None
        } else {
            self.events
                .as_mut()
                .and_then(super::events::Events::source_hint)
        };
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
                    Ok(e) => paths.push((dir.join(e.file_name()), e)),
                    Err(_) => complete = false,
                }
            }
            paths.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            // Prioritize only a real directory entry. Never open a supplied
            // string, follow a link or bypass the normal admission checks.
            let first = self
                .first
                .or(source.as_deref())
                .filter(|p| self.pass == 1 && p.starts_with(&dir));
            if let Some(i) =
                first.and_then(|p| paths.iter().position(|(name, _)| p.starts_with(name)))
            {
                paths[..=i].rotate_right(1);
            }
            for (path, entry) in paths {
                self.service(&mut next_edit, tracing)?;
                if self.feed.stopping() {
                    return Ok(());
                }
                let Some(name) = path_name(&path) else {
                    excluded += 1;
                    continue;
                };
                // On Windows the directory entry already carries this metadata.
                // A file read still verifies the opened handle and the final path.
                let Ok(meta) = entry.metadata() else {
                    complete = false;
                    continue;
                };
                if meta.is_dir() && !Stamp::from(&meta).link {
                    if first.is_some_and(|p| p.starts_with(&path)) {
                        pending.push_front(path.clone());
                    } else if matches!(
                        path.file_name().and_then(|n| n.to_str()),
                        Some("target" | "build" | "node_modules" | ".venv" | ".cache" | "dist")
                    ) {
                        generated.push_back(path.clone());
                    } else {
                        pending.push_back(path.clone());
                    }
                }
                // A partial recorder header could still name any root file.
                let waiting = !tracing && self.events.is_some() && source.is_none();
                if self.pass == 1
                    && self.feed.priority.is_some()
                    && !waiting
                    && first != Some(path.as_path())
                    && source.as_ref() != Some(&path)
                    && opening.discover(self, &path, &name, &meta)?
                {
                    continue;
                }
                self.sample(&path, &meta, visit)?;
                if !tracing && source.as_ref() == Some(&path) {
                    self.poll_events()?;
                    tracing = true;
                }
                if first == Some(path.as_path()) {
                    self.feed.flush();
                }
            }
            if !tracing {
                self.poll_events()?;
                tracing = true;
            }
        }
        opening.read(self, &mut next_edit)?;
        self.feed.excluded.store(excluded, Ordering::Relaxed);
        if !complete {
            if !self.incomplete {
                self.feed.gap("worktree", "scan-incomplete")?;
            }
        } else {
            let removed: Vec<_> = self
                .seen
                .iter()
                .filter(|(_, s)| s.pass != self.pass)
                .map(|(p, _)| p.clone())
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

    fn accept(&mut self, first: PathBuf, rx: &Receiver<PathBuf>) -> Result<(), String> {
        let mut events = BTreeSet::from([first]);
        events.extend(rx.try_iter().take(HINT_BATCH - 1));
        self.reconcile(events)
    }

    // A directory event can require another pass. Remember it instead of
    // entering a second scan recursively while the first is still running.
    fn reconcile(&mut self, events: BTreeSet<PathBuf>) -> Result<(), String> {
        if !self
            .root
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && !Stamp::from(&m).link)
        {
            self.rescan = true;
            return Ok(());
        }
        for full in events {
            if self.feed.stopping() {
                return Ok(());
            }
            let Ok(path) = full.strip_prefix(self.root) else {
                self.rescan = true;
                continue;
            };
            if path.as_os_str().is_empty() {
                self.rescan = true;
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
                if !self
                    .seen
                    .get(parent)
                    .is_some_and(|s| s.stamp.dir && !s.stamp.link)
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
            if !safe || self.seen.get(path).is_some_and(|s| s.stamp.dir) {
                self.rescan = true;
                continue;
            }
            match full.symlink_metadata() {
                Ok(m) if !m.is_dir() => self.sample(path, &m, Visit::Notification)?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    if self.seen.remove(path).is_some() {
                        self.publish(path, Pool::remove)?;
                    }
                }
                _ => self.rescan = true,
            }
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
    events: Option<super::events::Events>,
    first: Option<&Path>,
) -> Result<(), String> {
    if once {
        return observe(root, feed, compiler, None, events, first);
    }
    std::thread::scope(|scope| {
        let (arrivals, decoder) = super::capture::Arrivals::start(feed, scope);
        let result = observe(root, feed, compiler, Some(arrivals), events, first);
        decoder.join().map_err(|_| "object decoder panicked")??;
        result
    })
}

fn observe(
    root: &Path,
    feed: &Feed,
    compiler: Option<SyncSender<()>>,
    arrivals: Option<super::capture::Arrivals>,
    mut events: Option<super::events::Events>,
    first: Option<&Path>,
) -> Result<(), String> {
    let once = arrivals.is_none();
    let native = cfg!(any(windows, target_os = "linux", target_os = "macos"));
    let capacity = if native && !once { HINT_CAPACITY } else { 0 };
    let (tx, rx) = std::sync::mpsc::sync_channel::<PathBuf>(capacity);
    let mut tree = Tree::new(root, feed, !once || compiler.is_some());
    tree.arrivals = arrivals;
    tree.first = first;
    if !once {
        tree.events = events.take();
    }
    let lost = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    let watcher = if once {
        None
    } else {
        subscribe(root, tx.clone(), lost.clone())
    };
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    let watcher: Option<()> = None;
    let tick = if watcher.is_some() {
        tree.hints = Some(&rx);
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
    if let Some(mut log) = events {
        log.poll(feed, true)?;
    }
    feed.flush();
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
        tree.poll_events()?;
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
            tree.accept(path, &rx)?;
        }
        let missed = lost.swap(0, Ordering::Relaxed);
        if tree.rescan || missed != 0 || last.elapsed() >= tick {
            tree.refresh(missed)?;
            last = Instant::now();
        }
        if tree.changed {
            feed.flush();
            due = Some(Instant::now() + SETTLE);
            tree.changed = false;
        }
    }
    drop(tx);
    Ok(())
}

#[test]
fn the_recorder_binds_after_its_file_and_before_the_rest_of_the_scan() {
    let dir = std::env::temp_dir().join(format!("halo opening {:016x}", getrandom::u64().unwrap()));
    fs::create_dir(&dir).unwrap();
    let root = dir.canonicalize().unwrap();
    fs::write(root.join("a.py"), b"same name order").unwrap();
    fs::write(root.join("z.py"), b"abc").unwrap();
    let log = root.with_extension("trace");
    fs::write(&log, concat!(
        "CPY1\t3.11.9\tz.py\tba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n",
        "1\t1\t2\tLOAD_FAST\t7c00\tf\tin\tx\t1\nend\t1\tok\n",
    )).unwrap();
    let (feed, mut index) = Feed::pair(halo_core::Limits::default()).unwrap();
    let mut tree = Tree::new(&root, &feed, true);
    tree.events = Some(super::events::Events::open(&log).unwrap());
    tree.scan(false).unwrap();
    feed.flush();
    index.advance(usize::MAX);
    let p = index.pool();
    let q = halo_core::Query::parse("type=execution source=z.py:1").unwrap();
    let op = p.select(&q).next().unwrap().number();
    assert!(p.head("z.py").unwrap().number() < op);
    assert!(op < p.head("a.py").unwrap().number());
    assert_eq!(p.count(&halo_core::Query::parse("kind=gap").unwrap()), 0);
    drop(tree);
    fs::remove_file(log).unwrap();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_preferred_path_only_reorders_eligible_directory_entries() {
    let dir =
        std::env::temp_dir().join(format!("halo priority {:016x}", getrandom::u64().unwrap()));
    fs::create_dir(&dir).unwrap();
    let root = dir.canonicalize().unwrap();
    for folder in ["a", "z", ".codex-attachments"] {
        fs::create_dir(root.join(folder)).unwrap();
        fs::write(root.join(folder).join("z.py"), b"pass").unwrap();
    }
    fs::write(root.join("z/a.py"), b"pass").unwrap();
    for first in ["z/z.py", ".codex-attachments/z.py", "../outside"] {
        let feed = Feed::new().unwrap();
        let mut tree = Tree::new(&root, &feed, true);
        tree.first = Some(Path::new(first));
        tree.scan(false).unwrap();
        let p = feed.pool.read().unwrap();
        assert_eq!(p.stats().files, 3);
        assert!(p.head(".codex-attachments/z.py").is_none());
        let order = |path: &str| p.head(path).unwrap().number();
        assert_eq!(order("z/z.py") < order("a/z.py"), first == "z/z.py");
        assert_eq!(order("z/z.py") < order("z/a.py"), first == "z/z.py");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_queued_save_takes_precedence_over_a_baseline_entry() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("halo/fixtures/dinner")
        .canonicalize()
        .unwrap();
    let feed = Feed::new().unwrap();
    let (tx, rx) = std::sync::mpsc::sync_channel(2);
    // The directory hint requires a future pass. The pending file gets
    // the reserved space even when its baseline entry would not fit.
    tx.send(root.clone()).unwrap();
    tx.send(root.join("main.c")).unwrap();
    let mut tree = Tree::new(&root, &feed, true);
    tree.baseline_limit = 0;
    tree.hints = Some(&rx);
    tree.scan(false).unwrap();
    assert!(tree.rescan);
    let first = feed.pool.read().unwrap().head("main.c").unwrap();
    tree.scan(false).unwrap();
    assert!(!tree.rescan);
    let p = feed.pool.read().unwrap();
    assert_eq!(p.head("main.c"), Some(first));
    assert_eq!(
        p.bytes(first).unwrap().to_vec(),
        fs::read(root.join("main.c")).unwrap()
    );
}

#[test]
fn a_full_baseline_still_accepts_a_live_change() {
    let dir =
        std::env::temp_dir().join(format!("halo baseline {:016x}", getrandom::u64().unwrap()));
    fs::create_dir(&dir).unwrap();
    let root = dir.canonicalize().unwrap();
    let second = root.join("b");
    fs::write(root.join("a"), b"1234567").unwrap();
    fs::write(&second, b"8").unwrap();
    let (feed, _) = Feed::pair(halo_core::Limits {
        records: 32,
        payload_bytes: 8,
    })
    .unwrap();
    let mut tree = Tree::new(&root, &feed, true);
    tree.scan(false).unwrap();
    tree.refresh(1).unwrap();
    let gap = {
        let p = feed.pool.read().unwrap();
        let id = p.head("b").unwrap();
        assert_eq!(p.get(id).unwrap().ty, "baseline-limit");
        assert_eq!(p.stats().path_gaps, 1);
        assert_eq!(p.stats().unique_bytes, 7);
        id
    };
    // An explicit notification can promote a deferred member.
    tree.reconcile(BTreeSet::from([second.clone()])).unwrap();
    {
        let p = feed.pool.read().unwrap();
        assert_eq!(p.stats().path_gaps, 0);
        assert_eq!(p.stats().files, 2);
        assert_eq!(p.bytes(p.head("b").unwrap()).unwrap().to_vec(), b"8");
        assert_eq!(p.get(gap).unwrap().ty, "baseline-limit");
    }
    fs::remove_file(second).unwrap();
    tree.scan(false).unwrap();
    assert_eq!(feed.pool.read().unwrap().stats().files, 1);
    fs::remove_file(root.join("a")).unwrap();
    fs::remove_dir(dir).unwrap();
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
    let (feed, mut reader) = Feed::pair(halo_core::Limits::default()).unwrap();
    let mut tree = Tree::new(&root, &feed, true);
    tree.seen.insert(
        path,
        Seen {
            stamp: Stamp::from(&file.symlink_metadata().unwrap()),
            pass: 0,
            deferred: false,
        },
    );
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
    feed.flush();
    reader.advance(usize::MAX);
    let p = reader.pool();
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
