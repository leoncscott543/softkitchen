//! Optional build-only adapter. Compile a staged prefix and publish each transition.
//! The product is never launched. The normal supervisor and .halo are untouched.
mod ir;
mod native;
pub(super) use native::Arrivals;

use super::Feed;
use crate::supervisor::{Stage, process::Running};
use halo_core::{Bytes, Evidence, Id, Kind, Prepared, Relation};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, mpsc::Receiver},
    thread,
    time::Duration,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
type Files = BTreeMap<Arc<str>, (Id, Bytes)>;

pub(super) fn consume(feed: &Feed, jobs: Receiver<()>) -> std::result::Result<bool, String> {
    let mut ok = true;
    while jobs.recv().is_ok() {
        if feed.stopping() {
            break;
        }
        feed.status("building");
        let build = Capture::start(feed).map_err(|e| e.to_string())?;
        let result = build.compile();
        if feed.stopping() {
            break;
        }
        ok = result.is_ok();
        let (name, state) = match result {
            Ok(()) => ("build complete".to_owned(), "success"),
            Err(e) => (e.to_string(), "failure"),
        };
        build
            .output(build.id, Kind::Diagnostic, &name, state, None)
            .map_err(|e| e.to_string())?;
        feed.status(state);
    }
    Ok(ok)
}

struct Capture<'a> {
    feed: &'a Feed,
    id: Id,
    files: Files,
    stage: Stage,
    lines: RefCell<BTreeMap<String, Lines>>,
}

#[derive(Default)]
struct Lines {
    ends: Vec<usize>,
    ids: BTreeMap<usize, Id>,
}

fn clang() -> OsString {
    let installed = Path::new(r"C:\Program Files\LLVM\bin\clang.exe");
    if let Some(name) = env::var_os("CLANG").filter(|s| !s.is_empty()) {
        name
    } else if cfg!(windows) && installed.is_file() {
        installed.into()
    } else {
        "clang".into()
    }
}

impl<'a> Capture<'a> {
    fn start(feed: &'a Feed) -> Result<Self> {
        let (id, at, count) = {
            let mut p = feed.pool.write().unwrap();
            let at = p.len();
            let id = p.add(
                Kind::Build,
                &format!("worktree at #{at}"),
                "build",
                None,
                Evidence::Observed,
            )?;
            (id, at, p.path_count())
        };
        let mut files = Files::new();
        for ordinal in 0..count {
            if feed.stopping() {
                break;
            }
            let member = feed.pool.read().unwrap().file_at(ordinal, at);
            if let Some((path, value)) = member {
                files.insert(path, value);
            }
        }
        let stage = Stage::new(id.number().into())?;
        Ok(Self {
            feed,
            id,
            files,
            stage,
            lines: RefCell::default(),
        })
    }

    fn line(&self, path: &str, number: usize) -> Result<Option<Id>> {
        let Some((file, bytes)) = self.files.get(path) else {
            return Ok(None);
        };
        if number == 0 {
            return Ok(None);
        }
        let mut all = self.lines.borrow_mut();
        let lines = all.entry(path.into()).or_insert_with(|| {
            let mut ends = vec![0];
            for (i, b) in bytes.chunks().flatten().enumerate() {
                if *b == b'\n' {
                    ends.push(i + 1);
                }
            }
            if ends.last() != Some(&bytes.len()) {
                ends.push(bytes.len());
            }
            Lines {
                ends,
                ..Lines::default()
            }
        });
        let Some(&end) = lines.ends.get(number) else {
            return Ok(None);
        };
        if let Some(id) = lines.ids.get(&number) {
            return Ok(Some(*id));
        }
        let id = self.feed.pool.write().unwrap().span(
            *file,
            lines.ends[number - 1]..end,
            Kind::Line,
            &format!("{path}:{number}"),
            "source",
        )?;
        lines.ids.insert(number, id);
        Ok(Some(id))
    }

    fn output(
        &self,
        action: Id,
        kind: Kind,
        name: &str,
        ty: &str,
        bytes: Option<&[u8]>,
    ) -> Result<Id> {
        self.output_prepared(
            action,
            kind,
            name,
            ty,
            bytes.map(Prepared::new).transpose()?,
        )
    }

    fn output_prepared(
        &self,
        action: Id,
        kind: Kind,
        name: &str,
        ty: &str,
        material: Option<Prepared<'_>>,
    ) -> Result<Id> {
        let mut p = self.feed.pool.write().unwrap();
        let id = p.add_prepared(kind, name, ty, material, Evidence::Observed)?;
        p.connect(
            action,
            Relation::Output,
            id,
            ty,
            Some(self.id),
            Evidence::Observed,
        )?;
        p.publish();
        drop(p);
        self.feed.reader.unpark();
        Ok(id)
    }

    fn action(&self, program: &OsString, args: &[&str], inputs: &[Id]) -> Result<Id> {
        let command = format!("{program:?} {args:?}");
        let action = {
            let mut p = self.feed.pool.write().unwrap();
            let name = format!(
                "{} {}",
                Path::new(program)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy(),
                args.first().unwrap_or(&"")
            );
            let id = p.add(
                Kind::Action,
                &name,
                "compiler",
                Some(command.as_bytes()),
                Evidence::Observed,
            )?;
            p.connect(
                id,
                Relation::Part,
                self.id,
                "step",
                Some(self.id),
                Evidence::Observed,
            )?;
            id
        };
        for batch in inputs.chunks(64) {
            let mut p = self.feed.pool.write().unwrap();
            for &src in batch {
                p.connect(
                    src,
                    Relation::Input,
                    action,
                    "argument",
                    Some(self.id),
                    Evidence::Declared,
                )?;
            }
            p.publish_ready();
        }
        let log = self.stage.path().join("compiler.log");
        let output = File::create(&log)?;
        let mut cmd = Command::new(program);
        cmd.current_dir(self.stage.path().join("src"))
            .args(args)
            .stdout(output.try_clone()?)
            .stderr(output);
        let mut child =
            Running::start(&mut cmd).map_err(|e| format!("cannot start {program:?} ({e})"))?;
        let status = loop {
            if self.feed.stopping() {
                return Err("cancelled".into());
            }
            if let Some(status) = child.poll()? {
                break status;
            }
            thread::sleep(Duration::from_millis(5));
        };
        drop(child);
        let mut log_bytes = Vec::new();
        File::open(log)?
            .take((1 << 20) + 1)
            .read_to_end(&mut log_bytes)?;
        if !log_bytes.is_empty() {
            let truncated = log_bytes.len() > 1 << 20;
            log_bytes.truncate(1 << 20);
            let text = String::from_utf8_lossy(&log_bytes);
            let line: String = text
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(240)
                .collect();
            self.output(
                action,
                Kind::Diagnostic,
                &line,
                if truncated { "log-truncated" } else { "log" },
                Some(&log_bytes),
            )?;
        }
        self.output(action, Kind::Diagnostic, &status.to_string(), "exit", None)?;
        if !status.success() {
            return Err(format!("compiler failed at #{} ({status})", action.number()).into());
        }
        Ok(action)
    }

    fn artifact(&self, action: Id, kind: Kind, name: &str) -> Result<Id> {
        let path = self.stage.path().join(name);
        if path.metadata()?.len() > 128 << 20 {
            return Err(format!("{name} exceeds the artifact limit").into());
        }
        let bytes = Arc::new(fs::read(&path)?);
        let ty = match kind {
            Kind::Ir => "llvm",
            Kind::Object => "object",
            Kind::Image if bytes.starts_with(b"MZ") => "pe",
            Kind::Image if bytes.starts_with(b"\x7fELF") => "elf",
            _ => "image",
        };
        let id = self.output_prepared(action, kind, name, ty, Some(Prepared::shared(&bytes)?))?;
        match kind {
            Kind::Ir => ir::index(self, id, &bytes)?,
            Kind::Object | Kind::Image => native::index(self, id, kind, &bytes)?,
            _ => {}
        }
        Ok(id)
    }

    fn dependencies(&self, action: Id, entry: &str, name: &str) -> Result<()> {
        let raw = fs::read(self.stage.path().join(name))?;
        let list = self.output(action, Kind::Data, name, "depfile", Some(&raw))?;
        let names = dependencies(&String::from_utf8_lossy(&raw));
        for path in names {
            let mut p = self.feed.pool.write().unwrap();
            if path == entry {
                continue;
            }
            if let Some(&(file, _)) = self.files.get(path.as_str()) {
                p.connect(
                    file,
                    Relation::Input,
                    action,
                    "dependency",
                    Some(list),
                    Evidence::Declared,
                )?;
            } else {
                let gap = p.add(Kind::Gap, &path, "external-input", None, Evidence::Unknown)?;
                p.connect(
                    gap,
                    Relation::Input,
                    action,
                    "dependency",
                    Some(list),
                    Evidence::Declared,
                )?;
            }
        }
        Ok(())
    }

    fn compile(&self) -> Result<()> {
        let root = self.stage.path().join("src");
        fs::create_dir(&root)?;
        let rust = ["main.rs", "src/main.rs"]
            .into_iter()
            .find(|s| self.files.contains_key(*s));
        let c = self.files.contains_key("main.c");
        if c == rust.is_some() {
            return Err("expected a C main.c or a standalone Rust main.rs".into());
        }
        // No fallback to live files. Only staged, regular, non-private worktree members.
        for (name, (_, bytes)) in &self.files {
            if self.feed.stopping() {
                return Err("cancelled".into());
            }
            let path = root.join(name.as_ref());
            fs::create_dir_all(path.parent().unwrap())?;
            let mut out = File::create_new(path)?;
            for chunk in bytes.chunks() {
                out.write_all(chunk)?;
            }
        }
        let image = format!("product{}", env::consts::EXE_SUFFIX);
        let out = format!("../{image}");
        let link = if let Some(entry) = rust {
            let rustc = OsString::from("rustc");
            self.action(&rustc, &["-vV"], &[])?;
            let emit =
                format!("--emit=llvm-ir=../unit.ll,obj=../unit.o,dep-info=../unit.d,link={out}");
            // Project-relative coordinates let both LLVM and DWARF name the same
            // staged input. External crates and the toolchain remain outside.
            let remap = format!(
                "--remap-path-prefix={}=.",
                root.to_str().ok_or("non-UTF-8 stage")?
            );
            let action = self.action(
                &rustc,
                &[
                    "--edition=2024",
                    "-Cdebuginfo=2",
                    "-Ccodegen-units=1",
                    &remap,
                    &emit,
                    entry,
                ],
                &[self.files[entry].0],
            )?;
            self.dependencies(action, entry, "unit.d")?;
            self.artifact(action, Kind::Ir, "unit.ll")?;
            self.artifact(action, Kind::Object, "unit.o")?;
            action
        } else {
            let cc = clang();
            self.action(&cc, &["--version"], &[])?;
            let mut objects = Vec::new();
            let mut paths = Vec::new();
            for (i, (name, (src, _))) in self
                .files
                .iter()
                .filter(|(n, _)| !n.contains('/') && n.ends_with(".c"))
                .enumerate()
            {
                let base = format!("unit{i}");
                let ir = format!("../{base}.ll");
                let dep = format!("../{base}.d");
                let obj = format!("../{base}.o");
                let src_path = format!("./{name}");
                let front = self.action(
                    &cc,
                    &[
                        "-std=c17",
                        "-O0",
                        "-gdwarf-4",
                        "-fdebug-compilation-dir=.",
                        "-MMD",
                        "-MF",
                        &dep,
                        "-MT",
                        "unit",
                        "-S",
                        "-emit-llvm",
                        &src_path,
                        "-o",
                        &ir,
                    ],
                    &[*src],
                )?;
                self.dependencies(front, name, &format!("{base}.d"))?;
                let ir_id = self.artifact(front, Kind::Ir, &format!("{base}.ll"))?;
                let emit = self.action(&cc, &["-c", &ir, "-o", &obj], &[ir_id])?;
                objects.push(self.artifact(emit, Kind::Object, &format!("{base}.o"))?);
                paths.push(obj);
            }
            let mut args: Vec<_> = paths.iter().map(String::as_str).collect();
            if cfg!(windows) {
                args.extend(["-fuse-ld=lld", "-Wl,/debug:dwarf"]);
            }
            args.extend(["-o", &out]);
            self.action(&cc, &args, &objects)?
        };
        self.artifact(link, Kind::Image, &image)?;
        Ok(())
    }
}

// Make-style dependencies describe paths. Resolve them only against the staged prefix.
// The raw tool output remains available if this small grammar cannot identify a path.
fn dependencies(raw: &str) -> Vec<String> {
    let joined = raw.replace("\\\r\n", " ").replace("\\\n", " ");
    let first = joined.lines().next().unwrap_or_default();
    let Some((_, names)) = first.split_once(':') else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    let mut name = String::new();
    let mut chars = names.chars().chain([' ']).peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if matches!(chars.peek(), Some(' ' | '#' | '\\')) => {
                name.push(chars.next().unwrap())
            }
            '$' if chars.peek() == Some(&'$') => {
                chars.next();
                name.push('$');
            }
            c if c.is_whitespace() => {
                if !name.is_empty() {
                    let path = PathBuf::from(&name);
                    let normalized = path
                        .components()
                        .filter(|p| !matches!(p, std::path::Component::CurDir))
                        .collect::<PathBuf>()
                        .to_string_lossy()
                        .replace(std::path::MAIN_SEPARATOR, "/");
                    paths.push(normalized);
                    name.clear();
                }
            }
            _ => name.push(c),
        }
    }
    paths
}
