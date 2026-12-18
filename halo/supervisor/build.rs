//! A candidate owns its staging directory until it hands it to a running product.
use super::{
    Project,
    adapters::{self, Plan},
    process::{self, Running},
    watch::Watcher,
};
use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::{Command, ExitCode, ExitStatus};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub(crate) struct Stage {
    revision: u64,
    path: PathBuf,
}

impl Stage {
    pub(crate) fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn new(revision: u64) -> Result<Self, String> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = env::temp_dir().join(format!(
            ".halo-stage-{}-{revision}-{stamp}",
            std::process::id()
        ));
        let dir = &mut fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dir.mode(0o700);
        }
        dir.create(&path)
            .map_err(|e| format!("Cannot stage a build in {} ({e})", path.display()))?;
        Ok(Self { revision, path })
    }

    pub(super) fn plan(self, project: &Project) -> Result<Candidate, String> {
        let plan = adapters::plan(project, &self.path)?;
        Ok(Candidate { stage: self, plan })
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.path) {
            eprintln!("halo | Could not clean {} ({error})", self.path.display());
        }
    }
}

pub(super) struct Candidate {
    stage: Stage,
    plan: Plan,
}

impl Candidate {
    pub fn run_once(mut self) -> Result<ExitCode, String> {
        let plan = &mut self.plan;
        for cmd in &mut plan.builds {
            let status = cmd.status().map_err(|e| failure(cmd, e))?;
            if !status.success() {
                return Ok(exit_code(status));
            }
        }
        plan.run
            .status()
            .map(exit_code)
            .map_err(|e| failure(&plan.run, e))
    }

    pub fn launch(mut self, files: &Watcher, active: &mut Option<Product>) -> Result<(), String> {
        let revision = self.stage.revision;
        let start = Instant::now();
        eprintln!(
            "halo | r{revision}   preparing {}   {} files",
            self.plan.label,
            files.file_count()
        );
        for cmd in &mut self.plan.builds {
            let mut build = Running::start(cmd).map_err(|e| failure(cmd, e))?;
            let Some(status) = build.wait_or_stop().map_err(|e| e.to_string())? else {
                return Ok(());
            };
            if !status.success() {
                return Err(format!("build failed ({status})"));
            }
        }

        // Check without advancing the watcher. A newer save still needs its own turn.
        if !self.plan.builds.is_empty() && !files.is_current().map_err(|e| e.to_string())? {
            return Err("files changed during build, skipping stale result".into());
        }
        if process::stopping() {
            return Ok(());
        }
        drop(active.take());
        let task = Running::start(&mut self.plan.run).map_err(|e| failure(&self.plan.run, e))?;
        *active = Some(Product {
            task,
            stage: self.stage,
        });
        eprintln!(
            "halo | r{revision}   running   prepared in {} ms",
            start.elapsed().as_millis()
        );
        Ok(())
    }
}

pub(super) struct Product {
    // Rust drops fields in declaration order. Release the executable before its directory.
    task: Running,
    stage: Stage,
}

impl Product {
    pub fn revision(&self) -> u64 {
        self.stage.revision
    }

    pub fn poll(&mut self) -> Result<Option<ExitStatus>, String> {
        self.task.poll().map_err(|e| e.to_string())
    }
}

fn failure(cmd: &Command, e: io::Error) -> String {
    format!(
        "Could not start {:?} ({e}). Check your toolchain and PATH.",
        cmd.get_program()
    )
}

fn exit_code(status: ExitStatus) -> ExitCode {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return ExitCode::from((128 + signal) as u8);
    }
    // A Windows exit code can be wider than the portable result. Never
    // truncate a failing command (e.g. exit 256) into a successful CI run.
    ExitCode::from(
        status
            .code()
            .and_then(|n| u8::try_from(n).ok())
            .unwrap_or(1),
    )
}
