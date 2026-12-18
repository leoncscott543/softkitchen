//! The portable terminal entry point. The original one-file host lives in main.rs.
mod document;
mod inspect;
mod store;
mod supervisor;

use std::env;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use supervisor::Project;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const HELP: &str = "Build and run a trusted local project. Watch for edits by default.

  halo                                  Open a project folder or .halo file
  halo [--once] PROJECT [-- ARGS...]    Detect the entry point
  halo --core [--once] [--build] DIR    Inspect live data without running the product
       [--query FILTER] [--plain]       Select records or stream plain text
       [--events FILE]                  Follow a private CPython opcode log
       [--goto PATH[:LINE]]             Open a relative path in the explorer
       [--save FILE.core.halo]          Keep one --once session outside the project
  halo --core --open FILE [--query FILTER]
                                        Inspect a frozen Core image without a build
  halo --history FILE.halo              Show saved revisions
  halo --restore FILE.halo NEW_DIR [N]  Recover a copy at revision N or latest
  halo --readme [PATH]                  Read the guide or export it to a new file
  halo --license                        Print license terms
  halo [--once] DIRECTORY --exec PROGRAM [ARGS...]
                                        Use your own foreground command
  halo --help                           Show this message
  halo --version                        Print the version

  halo hello-world
  halo --core --build hello-world
  halo --once . -- --verbose
  halo . --exec cargo test --quiet

Supports C, C++, Rust, Cargo, Go, Python, Node.js and Java entry points.
Uses the project's installed tools. No dependency installation by Halo.
In watch mode, Ctrl+C stops the supervisor and its active task.
Use --once for interactive programs, automation and the child's exit code.";

#[derive(Default)]
struct Options {
    root: Option<PathBuf>,
    once: bool,
    core: bool,
    inspect: inspect::Options,
    program: Option<OsString>,
    args: Vec<OsString>,
}

impl Options {
    fn parse(mut raw: impl Iterator<Item = OsString>) -> Result<Option<Self>, String> {
        let mut opts = Self::default();
        while let Some(arg) = raw.next() {
            if arg == "--help" || arg == "-h" {
                println!("Halo {VERSION}\n\n{HELP}");
                return Ok(None);
            } else if arg == "--version" || arg == "-V" {
                println!("halo {VERSION}");
                return Ok(None);
            } else if arg == "--once" {
                opts.once = true;
            } else if arg == "--core" {
                opts.core = true;
            } else if arg == "--build" {
                opts.inspect.build = true;
            } else if arg == "--plain" {
                opts.inspect.plain = true;
            } else if arg == "--goto" {
                opts.inspect.goto = Some(
                    raw.next()
                        .filter(|s| !s.is_empty())
                        .ok_or("--goto needs PATH[:LINE]")?
                        .into_string()
                        .map_err(|_| "Expected a UTF-8 path")?,
                );
            } else if arg == "--events" {
                opts.inspect.events = Some(
                    raw.next()
                        .filter(|path| !path.is_empty())
                        .ok_or("--events needs a trace file")?
                        .into(),
                );
            } else if arg == "--open" {
                opts.inspect.open = true;
            } else if arg == "--save" {
                opts.inspect.save = Some(
                    raw.next()
                        .filter(|v| !v.is_empty())
                        .ok_or("--save needs a new .core.halo path")?
                        .into(),
                );
            } else if arg == "--query" {
                opts.inspect.filter = raw
                    .next()
                    .ok_or("--query needs a filter")?
                    .into_string()
                    .map_err(|_| "Expected a UTF-8 filter")?;
            } else if arg == "--exec" || arg == "--" {
                if arg == "--exec" {
                    opts.program = Some(
                        raw.next()
                            .filter(|p| !p.is_empty())
                            .ok_or("--exec needs a program")?,
                    );
                }
                opts.args = raw.collect();
                break;
            } else if opts.root.is_some()
                || arg.to_string_lossy().starts_with('-')
                || arg.is_empty()
            {
                return Err(format!("Unexpected argument {arg:?}. Try halo --help."));
            } else {
                opts.root = Some(arg.into());
            }
        }
        if opts.core && (opts.program.is_some() || !opts.args.is_empty()) {
            return Err("--core inspects data and does not run commands.".into());
        }
        if !opts.core && opts.inspect != inspect::Options::default() {
            return Err(
                "Use --core with --query, --build, --events, --goto, --save, --open or --plain."
                    .into(),
            );
        }
        if opts.inspect.open
            && (opts.root.is_none()
                || opts.inspect.build
                || opts.inspect.events.is_some()
                || opts.inspect.goto.is_some()
                || opts.inspect.save.is_some())
        {
            return Err("Use --core --open FILE with an optional --query filter.".into());
        }
        if opts.inspect.save.is_some() && !opts.once {
            return Err(
                "Use --once with --save or type save PATH.core.halo in a plain session.".into(),
            );
        }
        Ok(Some(opts))
    }

    fn selection(&self) -> Result<PathBuf, String> {
        let dir = if let Some(path) = &self.root {
            path.clone()
        } else if self.once || self.program.is_some() {
            PathBuf::from(".")
        } else {
            let current = env::current_dir().map_err(|e| e.to_string())?;
            eprintln!("Halo {VERSION}    Build and watch a trusted project");
            eprint!("Project folder or .halo file [{}]  ", current.display());
            io::stderr().flush().map_err(|e| e.to_string())?;
            let mut line = String::new();
            if io::stdin()
                .read_line(&mut line)
                .map_err(|e| e.to_string())?
                == 0
            {
                return Err("No directory selected. Try halo --help.".into());
            }
            let path = line.trim().trim_matches('"');
            if path.is_empty() {
                current
            } else {
                PathBuf::from(path)
            }
        };
        Ok(dir)
    }
}

fn document_command(args: &[OsString]) -> Result<bool, String> {
    let Some(flag) = args.first().and_then(|s| s.to_str()) else {
        return Ok(false);
    };
    match (flag, &args[1..]) {
        ("--license", []) => print!(
            "{}\n{}",
            include_str!("../LICENSE-MIT"),
            include_str!("../LICENSE-APACHE")
        ),
        ("--readme", output) if output.len() <= 1 => {
            let manual = include_str!("RELEASE.md");
            if let Some(path) = output.first() {
                std::fs::File::create_new(path)
                    .and_then(|mut f| f.write_all(manual.as_bytes()))
                    .map_err(|e| format!("Cannot export guide to a new file ({e})"))?;
            } else {
                print!("{manual}");
            }
        }
        ("--history", [file]) => {
            let store = store::Store::open(Path::new(file))?;
            println!("Project {}", store.id());
            for (number, time, state) in store.history()? {
                println!("{number}  {state}  {time}");
            }
        }
        ("--restore", [file, destination, rest @ ..]) if rest.len() <= 1 => {
            let revision = rest
                .first()
                .map(|s| {
                    s.to_string_lossy()
                        .parse::<u64>()
                        .ok()
                        .filter(|&n| n > 0)
                        .ok_or("Expected a positive revision number")
                })
                .transpose()?;
            document::restore(
                &store::Store::open(Path::new(file))?,
                Path::new(destination),
                revision,
            )?;
        }
        ("--restore" | "--history" | "--readme", _) => {
            return Err(format!("Check {flag} arguments with halo --help."));
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn run() -> Result<ExitCode, String> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    if document_command(&args)? {
        return Ok(ExitCode::SUCCESS);
    }
    let Some(opts) = Options::parse(args.into_iter())? else {
        return Ok(ExitCode::SUCCESS);
    };
    if opts.core {
        return inspect::run(
            opts.root.unwrap_or_else(|| ".".into()),
            opts.once,
            opts.inspect,
        );
    }
    let record = !opts.once && opts.program.is_none();
    let (root, document) = document::Document::select(&opts.selection()?, record)?;
    env::set_current_dir(&root).map_err(|e| format!("Cannot open {} ({e})", root.display()))?;
    let project = Project {
        root: env::current_dir().map_err(|e| e.to_string())?,
        program: opts.program,
        args: opts.args,
    };
    if opts.once {
        project.run_once()
    } else {
        project.watch(if record { document } else { None })?;
        Ok(ExitCode::SUCCESS)
    }
}

fn main() -> ExitCode {
    run().unwrap_or_else(|msg| {
        eprintln!("halo | {msg}");
        ExitCode::from(2)
    })
}
