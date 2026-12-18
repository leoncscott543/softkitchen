//! A read-only project view. The producer owns discovery, readers hold short leases
//! on one pool. Neither the terminal nor compiler I/O runs with the pool locked.
mod capture;
mod detail;
mod events;
mod plain;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod screen;
mod source;
mod tree;
mod view;
mod worktree;

use crate::supervisor::process;
use halo_core::{Evidence, Kind, Pool, Query};
use std::{
    io::{self, IsTerminal},
    path::PathBuf,
    process::ExitCode,
    sync::{
        Mutex, RwLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
};

#[derive(Default, PartialEq, Eq)]
pub struct Options {
    pub build: bool,
    pub events: Option<PathBuf>,
    pub goto: Option<String>,
    pub plain: bool,
    pub filter: String,
}

struct Feed {
    pool: RwLock<Pool>,
    reader: thread::Thread,
    status: Mutex<String>,
    excluded: AtomicUsize,
    lost: AtomicUsize,
    retries: AtomicUsize,
    done: AtomicBool,
    stop: AtomicBool,
}

// A disconnected reader must stop the watcher and compiler. A failed worker
// must also wake the reader, even if a thread unwinds before returning.
struct Signal<'a>(&'a AtomicBool, &'a thread::Thread);
impl Drop for Signal<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
        self.1.unpark();
    }
}

impl Feed {
    fn new() -> Result<Self, String> {
        Ok(Self {
            pool: RwLock::new(Pool::new().map_err(|e| e.to_string())?),
            reader: thread::current(),
            status: Mutex::new("scanning".into()),
            excluded: AtomicUsize::new(0),
            lost: AtomicUsize::new(0),
            retries: AtomicUsize::new(0),
            done: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        })
    }

    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || process::stopping()
    }

    fn status(&self, value: impl Into<String>) {
        *self.status.lock().unwrap() = value.into();
        self.reader.unpark();
    }

    fn gap(&self, name: &str, reason: &str) -> Result<(), String> {
        self.pool
            .write()
            .unwrap()
            .add(Kind::Gap, name, reason, None, Evidence::Unknown)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

pub fn run(root: PathBuf, once: bool, opts: Options) -> Result<ExitCode, String> {
    if !root.is_dir() {
        return Err("Choose a project directory for --core.".into());
    }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let filter = Query::parse(&opts.filter)?;
    let events = opts
        .events
        .as_deref()
        .map(|path| {
            let full = path
                .canonicalize()
                .map_err(|e| format!("Cannot open event log ({e})"))?;
            if full.starts_with(&root) {
                return Err(
                    "Keep the private event log outside the inspected directory.".to_owned(),
                );
            }
            events::Events::open(path)
        })
        .transpose()?;
    let feed = Feed::new()?;
    let interactive = cfg!(any(windows, target_os = "linux", target_os = "macos"))
        && !once
        && !opts.plain
        && io::stdout().is_terminal()
        && io::stdin().is_terminal();
    if opts.goto.is_some() && (!interactive || !opts.filter.is_empty()) {
        return Err(
            "Use --goto in the interactive explorer. The plain stream accepts line PATH:N.".into(),
        );
    }
    process::listen().map_err(|e| e.to_string())?;
    thread::scope(|s| {
        let stop = Signal(&feed.stop, &feed.reader);
        let worker = s.spawn(|| {
            let _done = Signal(&feed.done, &feed.reader);
            if !opts.build {
                worktree::watch(&root, once, &feed, None, events)?;
                return Ok::<_, String>(true);
            }
            let (request, jobs) = mpsc::sync_channel(1);
            let compiler = s.spawn(|| {
                let _done = Signal(&feed.done, &feed.reader);
                capture::consume(&feed, jobs)
            });
            let result = worktree::watch(&root, once, &feed, Some(request), events);
            let built = compiler
                .join()
                .map_err(|_| "compiler adapter panicked".to_owned());
            result?;
            built?
        });
        let display = if interactive {
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            {
                screen::run(&feed, &opts.filter, filter, opts.goto)
            }
            #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
            {
                unreachable!()
            }
        } else {
            plain::run(&feed, once, filter)
        };
        drop(stop);
        let ok = worker.join().map_err(|_| "data producer panicked")??;
        display.map_err(|e| e.to_string())?;
        Ok(if ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        })
    })
}
