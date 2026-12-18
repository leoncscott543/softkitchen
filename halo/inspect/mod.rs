//! Writers share a publication order. Terminal work owns its own cursor and
//! posting lists. Its only connection to capture is immutable page leases.
mod archive;
mod capture;
mod mcp;
mod plain;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod screen;
mod view;
mod worktree;

use crate::supervisor::process;
use halo_core::{CapturePool, Evidence, Kind, Limits, Pool, Query, Reader};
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
    pub mcp: bool,
    pub plain: bool,
    pub filter: String,
    pub open: bool,
    pub save: Option<PathBuf>,
}

struct Feed {
    pool: RwLock<CapturePool>,
    reader: thread::Thread,
    status: Mutex<String>,
    excluded: AtomicUsize,
    lost: AtomicUsize,
    retries: AtomicUsize,
    indexed: AtomicBool,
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
    #[cfg(test)]
    fn new() -> Result<Self, String> {
        Ok(Self::pair(Limits::default())?.0)
    }

    fn pair(limits: Limits) -> Result<(Self, Reader), String> {
        let (source, reader) = Pool::stream(limits).map_err(|e| e.to_string())?;
        Ok((
            Self {
                pool: RwLock::new(source),
                reader: thread::current(),
                status: Mutex::new("scanning".into()),
                excluded: AtomicUsize::new(0),
                lost: AtomicUsize::new(0),
                retries: AtomicUsize::new(0),
                indexed: AtomicBool::new(false),
                done: AtomicBool::new(false),
                stop: AtomicBool::new(false),
            },
            reader,
        ))
    }

    // If an adapter fails or unwinds, wake a watcher even when no further
    // edits will arrive. A successful adapter never closes another producer.
    fn produce<T>(&self, job: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let cancel = Signal(&self.stop, &self.reader);
        let result = job()?;
        self.flush();
        std::mem::forget(cancel);
        Ok(result)
    }

    fn flush(&self) {
        self.pool.write().unwrap().publish();
        self.reader.unpark();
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
    if opts.open {
        let filter = Query::parse(&opts.filter)?;
        archive::open(&root, |image, mode| {
            if opts.mcp {
                mcp::run(mcp::Input::Saved(image.view()))
            } else {
                archive::stream(image, &filter, mode)
            }
        })
        .map_err(|e| e.to_string())?;
        return Ok(ExitCode::SUCCESS);
    }
    if !root.is_dir() {
        return Err("Choose a project directory for --core.".into());
    }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let filter = Query::parse(&opts.filter)?;
    let (feed, mut index) = Feed::pair(Limits::default())?;
    let interactive = cfg!(any(windows, target_os = "linux", target_os = "macos"))
        && !once
        && !opts.plain
        && io::stdout().is_terminal()
        && io::stdin().is_terminal();
    process::listen().map_err(|e| e.to_string())?;
    thread::scope(|s| {
        let stop = Signal(&feed.stop, &feed.reader);
        let worker = s.spawn(|| {
            let _done = Signal(&feed.done, &feed.reader);
            if !opts.build {
                let result = worktree::watch(&root, once, &feed, None);
                feed.flush();
                result?;
                return Ok::<_, String>(true);
            }
            let (request, jobs) = mpsc::sync_channel(1);
            let compiler = s.spawn(|| feed.produce(|| capture::consume(&feed, jobs)));
            let result = worktree::watch(&root, once, &feed, Some(request));
            let built = compiler
                .join()
                .map_err(|_| "compiler adapter panicked".to_owned());
            feed.flush();
            result?;
            built?
        });
        let display = if opts.mcp {
            mcp::run(mcp::Input::Live(&feed, &mut index))
        } else if interactive {
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            {
                screen::run(&feed, &mut index, &opts.filter, filter)
            }
            #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
            {
                unreachable!()
            }
        } else {
            plain::run(&feed, &mut index, once, filter, &root, opts.save.as_deref())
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
