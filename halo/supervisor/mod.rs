//! A project can run once or keep a product alive across edits.
mod adapters;
mod build;
pub(crate) mod process;
mod watch;

use crate::document::Document;
pub(crate) use build::Stage;
use build::{Candidate, Product};
use std::ffi::OsString;
use std::io::{self, IsTerminal};
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;
use watch::Watcher;

const POLL: Duration = Duration::from_millis(200);

pub(super) struct Project {
    pub root: PathBuf,
    pub program: Option<OsString>,
    pub args: Vec<OsString>,
}

impl Project {
    pub fn run_once(&self) -> Result<ExitCode, String> {
        Stage::new(1)?.plan(self)?.run_once()
    }

    pub fn watch(&self, mut document: Option<Document>) -> Result<(), String> {
        // An invalid initial project is a usage error. Once watching, a bad
        // edit just needs another save. A staging failure always ends the session.
        let mut revision = 1;
        let first = Stage::new(revision)?.plan(self)?;
        process::listen().map_err(|e| format!("Cannot install stop handler ({e})"))?;
        let mut files = Watcher::new(&self.root).map_err(|e| e.to_string())?;
        let stop = if io::stdin().is_terminal() {
            "Enter or Ctrl+C to stop"
        } else {
            "Ctrl+C to stop"
        };
        eprintln!("halo | {}   watching   {stop}", self.root.display());
        // On Windows the blocking reader can hold stdin's lock. Probe the terminal first.
        process::watch_stdin();

        let mut active = None;
        attempt(revision, Ok(first), &files, &mut active, &mut document);
        while !process::stopping() {
            thread::sleep(POLL);
            if let Some(product) = &mut active {
                if let Some(status) = product.poll()? {
                    let finished = product.revision();
                    active = None;
                    eprintln!("halo | r{finished}   {status}   watching");
                }
            }
            let Some(changed) = files.poll() else {
                continue;
            };
            revision += 1;
            report_changes(revision, &changed);
            let candidate = Stage::new(revision)?.plan(self);
            attempt(revision, candidate, &files, &mut active, &mut document);
        }
        drop(active);
        eprintln!("halo | stopped");
        Ok(())
    }
}

fn attempt(
    revision: u64,
    candidate: Result<Candidate, String>,
    files: &Watcher,
    active: &mut Option<Product>,
    document: &mut Option<Document>,
) {
    let snapshot = document.as_ref().map(|_| files.capture());
    let result = candidate.and_then(|c| c.launch(files, active));
    if let (Some(doc), Some(snapshot)) = (document, snapshot) {
        if !process::stopping() && (result.is_ok() || files.is_current().unwrap_or(false)) {
            if let Err(e) = snapshot.and_then(|data| doc.record(&data, result.is_ok())) {
                eprintln!("halo | r{revision}   could not save project ({e})");
            }
        }
    }
    if let Err(e) = result {
        eprintln!("halo | r{revision}   {e}   waiting for edits");
    }
}

fn report_changes(revision: u64, changed: &[PathBuf]) {
    for path in changed.iter().take(4) {
        eprintln!("halo | r{revision}   changed   {}", path.display());
    }
    if changed.len() > 4 {
        eprintln!("halo | r{revision}   and {} more", changed.len() - 4);
    }
}
