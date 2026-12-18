//! The same portable executable that ships. All projects here are disposable.
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

const BIN: &str = env!("CARGO_BIN_EXE_halo");
struct Project(PathBuf);
impl Project {
    fn new() -> Self {
        let dir =
            std::env::temp_dir().join(format!("halo worksheet {:016x}", getrandom::u64().unwrap()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn put(&self, name: &str, bytes: impl AsRef<[u8]>) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    // In tests that count saves, publish one complete file per edit. A direct
    // write can expose a real empty revision between truncation and the write.
    fn save(&self, name: &str, bytes: impl AsRef<[u8]>) {
        let stage = Self::new();
        stage.put("ready", bytes);
        fs::rename(stage.0.join("ready"), self.0.join(name)).unwrap();
    }
    fn once(&self, args: &[&str]) -> String {
        let out = Command::new(BIN)
            .args(["--core", "--once"])
            .args(args)
            .arg(&self.0)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Live {
    child: Child,
    lines: Receiver<String>,
}
impl Live {
    fn new(root: &Path, args: &[&str]) -> Self {
        let mut child = Command::new(BIN)
            .args(["--core", "--plain"])
            .args(args)
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = child.stdout.take().unwrap();
        let (tx, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, lines }
    }
    fn until(&self, needle: &str) -> String {
        let limit = Instant::now() + Duration::from_secs(30);
        let mut latest = String::new();
        loop {
            let line = self
                .lines
                .recv_timeout(limit.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|e| panic!("waiting for {needle:?}, last line {latest:?} ({e})"));
            assert!(!line.contains('\x1b'));
            if line.contains(needle) {
                return line;
            }
            latest = line;
        }
    }
    fn ask(&mut self, cmd: &str, needle: &str) -> String {
        writeln!(self.child.stdin.as_mut().unwrap(), "{cmd}").unwrap();
        if cmd.starts_with("count ") && needle.starts_with(|c: char| c.is_ascii_digit()) {
            let line = self.until(" through #");
            assert!(line.starts_with(needle), "{cmd}: {line}");
            return line;
        }
        let line = self.until(needle);
        // A find response ends with its own count. Consume it before the
        // next question so it cannot be mistaken for that question's answer.
        if cmd.starts_with("find ") && !line.contains(" through #") {
            self.until(" through #");
        }
        line
    }
    fn quit(&mut self) {
        writeln!(self.child.stdin.as_mut().unwrap(), "q").unwrap();
        let start = Instant::now();
        while self.child.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(10), "shutdown hung");
            thread::sleep(Duration::from_millis(10));
        }
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn any_folder_empty_mixed_private_and_generated() {
    let p = Project::new();
    assert!(p.once(&[]).contains("0 files"));
    assert_eq!(fs::read_dir(&p.0).unwrap().count(), 0);
    p.put("drawings/two words.Δ", [0xff, 0, 1]);
    p.put("build/copy.bin", [0xff, 0, 1]);
    p.put("main.py", "raise Exception('this must stay data')");
    p.put("main.c", "#error should never compile");
    p.put("README.md", "");
    for file in [".git/config", ".env.local", "private.key", "backup.halo"] {
        p.put(file, "private");
    }
    let all = p.once(&["--query", "kind=file head"]);
    assert!(
        all.contains("5 files") && all.contains("4 excluded"),
        "{all}"
    );
    assert!(!all.contains("private") && !all.contains(".env") && !all.contains("backup.halo"));
    assert!(all.contains("build/copy.bin") && all.contains("two words.Δ"));
    let bytes = p.once(&["--query", "type=bytes"]);
    let bodies: Vec<_> = bytes
        .lines()
        .filter_map(|l| l.split_once("body=").map(|s| s.1))
        .collect();
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[0], bodies[1]);
    assert!(
        !p.0.join(p.0.file_name().unwrap())
            .with_extension("halo")
            .exists()
    );
}

#[test]
fn live_from_empty_hold_edit_query_resume_and_remove() {
    let p = Project::new();
    let mut session = Live::new(&p.0, &[]);
    session.until("directory    directory");
    p.save("note.txt", b"one\x1b[2J");
    let first = session.until("note.txt");
    let number = first.split_whitespace().next().unwrap();
    session.ask("pause", "held at #");
    p.save("note.txt", "two versions");
    session.ask(&format!("show {number}"), "one\\u{1b}[2J");
    session.ask("count kind=file", "1 match through");
    session.ask("live", "live");
    session.until("12 B  body=");
    session.ask("count kind=file", "2 matches through");
    session.ask("count kind=file head", "1 match through");
    session.ask(
        &format!("count kind=file head at={number}"),
        "1 match through",
    );
    fs::remove_file(p.0.join("note.txt")).unwrap();
    session.until("removed");
    session.ask("count kind=file head", "0 matches through");
    session.ask(&format!("show {number}"), "one\\u{1b}[2J");
    session.quit();
    assert!(session.child.wait().unwrap().success());
    assert_eq!(fs::read_dir(&p.0).unwrap().count(), 0);
}

#[test]
fn invalid_filter_command_and_missing_tool_are_explicit() {
    let p = Project::new();
    for args in [["--query", "kind=wrong"], ["--exec", "never"]] {
        let out = Command::new(BIN)
            .args(["--core", "--once"])
            .arg(&p.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2));
    }
    p.put("main.c", "int main(void){return 0;}");
    let out = Command::new(BIN)
        .args(["--core", "--once", "--build"])
        .arg(&p.0)
        .env("CLANG", p.0.join("missing compiler"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("failure") && text.contains("cannot start") && text.contains("main.c"));
    assert!(!text.contains(" image "));
}

#[test]
#[ignore = "real C toolchain and system linker"]
fn clang_live_header_failure_recovery_and_no_launch() {
    let p = Project::new();
    let marker = p.0.join("executed").to_string_lossy().replace('\\', "/");
    p.put(
        "main.c",
        format!(
            r#"#include <stdio.h>
#include "build/answer file.h"
const char *text = "call @fiction()";
int main(void) {{
    FILE *f = fopen("{marker}", "w");
    if (f) fclose(f);
    return answer();
}}
"#
        ),
    );
    p.put("extra.c", "int helper(void){return 2;}");
    let header = "build/answer file.h";
    p.put(header, "typedef struct { int value; } Count;\nstatic int answer(void){Count a={17}; return a.value;}");
    let mut session = Live::new(&p.0, &["--build", "--query", "kind=diagnostic"]);
    session.until("build complete");
    session.ask("count kind=image", "1 match through");
    session.ask("count kind=object", "2 matches through");
    session.ask("count kind=operation name=fiction", "0 matches through");
    session.ask("count kind=operation name=answer", "1 match through");
    session.ask(
        r#"count kind=field name=value source="build/answer file.h:1""#,
        "1 match through",
    );
    session.ask(
        "count kind=operation source=main.c:7 name=answer",
        "1 match through",
    );
    session.ask(
        "measure kind=operation source=main.c:7 name=answer",
        "1 row   ",
    );
    let member = session.ask("find kind=field name=value", "member");
    let field = member.split_whitespace().next().unwrap();
    let link = session.ask(&format!("show {field}"), "llvm-debug");
    assert!(link.ends_with("build/answer file.h:1"), "{link}");
    let source = link.split_whitespace().next().unwrap();
    session.ask(
        &format!("count from={field} to={source} rel=corresponds"),
        "1 match through",
    );
    session.ask("find rel=input name=dependency", "dependency");
    session.ask("pause", "held at #");
    p.save(header, "#error missing_answer\n");
    session.ask("live", "live");
    session.until("compiler failed");
    session.ask("count kind=image", "1 match through");
    p.save(header, "static int answer(void){return 10;}");
    session.until("build complete");
    session.ask("count kind=image", "2 matches through");
    session.ask("count kind=diagnostic type=failure", "1 match through");
    session.ask("count kind=build", "3 matches through");
    session.ask(
        &format!("show {source}"),
        "typedef struct { int value; } Count;",
    );
    session.ask(&format!("show {field}"), "build/answer file.h:1");
    session.quit();
    assert!(session.child.wait().unwrap().success());
    assert!(!p.0.join("executed").exists());
}

#[test]
#[ignore = "real standalone rustc and system linker"]
fn standalone_rust_maps_only_declared_project_files() {
    let p = Project::new();
    p.put(
        "src/main.rs",
        "mod values;\nfn main() {\n    let n=values::answer();\n    println!(\"{n}\");\n}\n",
    );
    p.put(
        "src/values.rs",
        "pub fn answer()->u32{ std::hint::black_box(42) }",
    );
    let log = p.once(&["--build"]);
    assert!(log.contains("src/main.rs:3") && log.contains("dependency"));
    assert!(log.contains("llvm-debug") && log.contains("build complete"));
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    assert!(
        log.contains("corresponds") && log.contains("dwarf") && !log.contains("no-project-dwarf")
    );
}

#[test]
#[ignore = "real external Clang with x86 code generation"]
fn passive_watch_recognizes_another_builders_object_once() {
    let p = Project::new();
    let other = Project::new();
    p.put("notes.txt", "no entry point");
    let mut session = Live::new(&p.0, &[]);
    session.until("notes.txt");
    other.put("new.c", "int answer(void){return 10;}");
    let installed = Path::new(r"C:\Program Files\LLVM\bin\clang.exe");
    let clang = std::env::var_os("CLANG").unwrap_or_else(|| {
        if cfg!(windows) && installed.exists() {
            installed.into()
        } else {
            "clang".into()
        }
    });
    let status = Command::new(clang)
        .current_dir(&other.0)
        .args([
            "-target",
            "x86_64-unknown-linux-gnu",
            "-c",
            "new.c",
            "-o",
            "fresh.o",
        ])
        .status()
        .unwrap();
    assert!(status.success());
    // No extension, manifest or source path in common with the compiler.
    let bytes = fs::read(other.0.join("fresh.o")).unwrap();
    p.put("first", &bytes);
    session.until("mov eax,0Ah");
    session.ask("count kind=build", "0 matches through");
    session.ask("count kind=line", "0 matches through");
    p.put("second.bin", bytes);
    session.until("same-bytes");
    session.ask("count kind=object", "1 match through");
    session.ask("count op=mov type=x86_64", " through #");
    session.quit();
    assert!(session.child.wait().unwrap().success());
}

#[test]
#[ignore = "large local filesystem exercise. Writes 10,000 disposable files"]
fn worktree_burst() {
    const FILES: usize = 10_000;
    let p = Project::new();
    let mut session = Live::new(&p.0, &[]);
    session.until("directory    directory");
    let start = Instant::now();
    for i in 0..FILES {
        fs::write(p.0.join(format!("item {i:05}")), [(i % 16) as u8; 64]).unwrap();
    }
    let written = start.elapsed();
    let mut seen = std::collections::HashSet::new();
    let mut next = 2;
    while seen.len() < FILES {
        let line = session
            .lines
            .recv_timeout(Duration::from_secs(30))
            .unwrap_or_else(|e| panic!("{} of {FILES} files received ({e})", seen.len()));
        if line.starts_with('#') {
            assert!(
                line.starts_with(&format!("#{next:08} ")),
                "missing record {next}, next line {line}"
            );
            next += 1;
        }
        if let Some((_, tail)) = line.split_once("  item ") {
            if let Some((number, _)) = tail.split_once("  64 B  body=") {
                let i = number.parse::<usize>().unwrap();
                assert!(i < FILES);
                seen.insert(i);
            }
        }
    }
    let elapsed = start.elapsed();
    let summary = session.ask("stats", "lost hints");
    assert!(summary.contains(&format!("   {FILES} files   ")));
    assert!(summary.contains("   1024 B shared   "), "{summary}");
    assert!(summary.contains("   0 unresolved paths   "), "{summary}");
    session.ask("count kind=file head", "10000 matches through");
    session.ask("count kind=gap head", "0 matches through");
    session.ask("show item 09999", "0x0f");
    println!("10k file burst. Write {written:?}, write + observe + drain {elapsed:?}. {summary}");
    session.quit();
    assert!(session.child.wait().unwrap().success());
}

#[test]
fn oversized_file_is_visible_as_a_gap() {
    let p = Project::new();
    let file = fs::File::create(p.0.join("large.bin")).unwrap();
    file.set_len((64 << 20) + 1).unwrap();
    drop(file);
    let out = p.once(&[]);
    assert!(out.contains("file-limit") && out.contains("large.bin"));
    assert!(out.contains("0 B shared") && out.contains("1 gap"));
    assert!(out.contains("1 unresolved path"));
}

#[test]
fn recovering_a_path_keeps_the_gap_in_history() {
    let p = Project::new();
    fs::File::create(p.0.join("draft.bin"))
        .unwrap()
        .set_len((64 << 20) + 1)
        .unwrap();
    let mut live = Live::new(&p.0, &[]);
    let row = live.until("file-limit");
    let gap = row.split_whitespace().next().unwrap();
    live.ask("stats", "1 gap   1 unresolved path");
    p.put("draft.bin", "readable");
    live.until("draft.bin  8 B");
    live.ask("count kind=gap head", "0 matches through");
    live.ask("stats", "1 gap   0 unresolved paths");
    live.ask(&format!("show {gap}"), "file-limit");
    live.quit();
    assert!(live.child.wait().unwrap().success());
}

#[cfg(unix)]
#[test]
fn links_and_special_files_are_never_followed() {
    use std::os::unix::{fs::symlink, net::UnixListener};
    let p = Project::new();
    let outside = Project::new();
    outside.put("outside.txt", "unrelated");
    symlink(&outside.0, p.0.join("other")).unwrap();
    symlink(&p.0, p.0.join("cycle")).unwrap();
    let _socket = UnixListener::bind(p.0.join("special")).unwrap();
    let out = p.once(&[]);
    assert!(out.contains("3 gaps") && out.contains("0 files"), "{out}");
    assert!(!out.contains("outside.txt"));
}

#[test]
#[ignore = "recreate the large demo with a real Clang toolchain and linker"]
fn voices_build() {
    use std::fmt::Write as _;
    let p = Project::new();
    p.put(
        "voice.h",
        "typedef struct { int note; int level; } Voice;\n",
    );
    p.put("main.c","#include \"voice.h\"\n\nint voice_4095(Voice v);\nint main(void){ return voice_4095((Voice){ 1, 2 }); }\n");
    for unit in 0..16 {
        let mut part = String::from("#include \"voice.h\"\n\n");
        for i in unit * 256..(unit + 1) * 256 {
            writeln!(
                &mut part,
                "int voice_{i:04}(Voice v) {{ return v.note + v.level * {}; }}",
                i + 1
            )
            .unwrap();
        }
        p.put(&format!("voices_{unit:02}.c"), part);
    }
    let start = Instant::now();
    let mut session = Live::new(&p.0, &["--build", "--query", "kind=diagnostic"]);
    session.until("build complete");
    let elapsed = start.elapsed();
    let stats = session.ask("stats", "lost hints");
    let memory = session.until("address index");
    println!("4,096 C functions. Start through build complete {elapsed:?}. {stats}. {memory}");
    session.ask("count kind=ir", "17 matches through");
    session.ask("count kind=object", "17 matches through");
    session.ask("count kind=image", "1 match through");
    session.ask("find kind=field name=level", "member");
    if cfg!(target_arch = "x86_64") {
        let line = session.ask("count kind=instruction", " through #");
        let n: usize = line.split_whitespace().next().unwrap().parse().unwrap();
        assert!(n >= 4096, "{line}");
        println!("{n} decoded instructions");
        #[cfg(target_os = "linux")]
        session.ask("find name=voices_15.c:258", "source");
    }
    session.quit();
    assert!(session.child.wait().unwrap().success());
}

#[test]
fn navigate_an_appending_trace_from_a_line_to_a_bit_and_back() {
    let p = Project::new();
    p.put("main.py", b"def f(x):\r\n    return x");
    let private = Project::new();
    private.put("trace", b"");
    let trace = private.0.join("trace");
    let args = ["--events", trace.to_str().unwrap()];
    let mut session = Live::new(&p.0, &args);
    let first = session.until("main.py");
    let file = first.split_whitespace().next().unwrap();
    session.ask("tree", "paths through");
    session.ask("line main.py:2", "No recorded mapping");
    let mut log = fs::OpenOptions::new().append(true).open(&trace).unwrap();
    log.write_all(b"CPY1\t3.11.9\tmain.py\t870998ee0f9f2938fcede5fa6a6660ac3e7985e9070fbe36dccbd38338f20094\n1\t2\t2\tLOAD_FAST\t7c00\tf\tin\tx\t-7\n").unwrap();
    let op = session.until("LOAD_FAST");
    let id = op.split_whitespace().next().unwrap();
    session.until("x = -7");
    session.ask("pause", "held at #");
    log.write_all(b"2\t2\t4\tRETURN_VALUE\t5300\tf\tout\treturn\t-7\nend\t2\tok\n")
        .unwrap();
    let line = session.ask("line main.py:2", "cpython [#");
    assert!(line.contains(id) && line.contains("LOAD_FAST"), "{line}");
    session.ask(&format!("show {id}@0.2"), "byte 0   bit 2 = 1");
    session.ask(&format!("show {id}@2.0"), "no such record");
    session.ask(&format!("fields {id} 0 0"), "0x");
    session.until("find body=");
    let files = session.ask("stats bits", "files ");
    assert!(files.contains("00000001 00000000"), "{files}");
    session.ask(&format!("links {id}"), "input x [#");
    session.ask("count type=execution", "1 match through");
    session.ask("live", "live");
    session.until("trace complete");
    session.ask("count type=execution", "2 matches through");
    session.ask("count source=main.py:2 type=execution", "2 matches through");
    session.ask("count rel=precedes", "1 match through");
    let archive = private.0.join("observations.core.halo");
    let query = "source=main.py:2 type=execution";
    let captured = p.once(&[
        "--events",
        trace.to_str().unwrap(),
        "--save",
        archive.to_str().unwrap(),
        "--query",
        query,
    ]);
    let frozen = replay(&archive, query);
    assert!(
        captured.contains("LOAD_FAST")
            && frozen.contains("RETURN_VALUE")
            && frozen.contains("2 matches")
    );
    assert!(replay(&archive, "type=i64le").contains("x = -7"));
    p.save("main.py", "pass\npass");
    session.until("9 B  body=");
    session.ask("line main.py:2", "No recorded mapping");
    session.ask(&format!("line {file}:2"), "RETURN_VALUE");
    session.quit();
    assert!(session.child.wait().unwrap().success());
    assert!(p.once(&args).contains("digest differs"));
}

#[test]
fn reject_private_logs_inside_the_project_without_running_it() {
    let p = Project::new();
    p.put("main.py", "open('ran','w').close()");
    p.put("events", "invalid");
    let result = Command::new(BIN)
        .args(["--core", "--once", "--events"])
        .arg(p.0.join("events"))
        .arg(&p.0)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("outside"));
    assert!(result.stdout.is_empty());
    let outside = Project::new();
    outside.put("events", b"CPY");
    let gaps = p.once(&[
        "--events",
        outside.0.join("events").to_str().unwrap(),
        "--query",
        "kind=gap",
    ]);
    assert!(gaps.contains("truncated CPython trace"), "{gaps}");
    assert!(!p.0.join("ran").exists());
}

fn replay(path: &Path, filter: &str) -> String {
    let out = Command::new(BIN)
        .args(["--core", "--open"])
        .arg(path)
        .args(["--query", filter])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn frozen_history_is_private_queryable_and_never_clobbers() {
    let p = Project::new();
    let exports = Project::new();
    let image = exports.0.join("dinner today.core.halo");
    p.put("main.c", b"2+2");
    p.put("another.c", b"2+2");
    p.put(".env.local", b"ignored-key-for-proof");
    let capture = |out: &Path| {
        Command::new(BIN)
            .args(["--core", "--once", "--save"])
            .arg(out)
            .args(["--query", "kind=gap"])
            .arg(&p.0)
            .output()
            .unwrap()
    };
    let output = capture(&image);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let live = String::from_utf8(output.stdout).unwrap();
    let frozen = replay(&image, "kind=file head");
    assert!(frozen.starts_with(live.lines().next().unwrap()));
    assert!(frozen.contains("main.c") && frozen.contains("another.c"));
    assert!(frozen.contains("2 matches") && frozen.contains("3 B shared payload"));
    let bytes = fs::read(&image).unwrap();
    assert!(!bytes.windows(21).any(|s| s == b"ignored-key-for-proof"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(image.metadata().unwrap().permissions().mode() & 0o077, 0);
    }
    assert!(!capture(&image).status.success());
    assert_eq!(fs::read(&image).unwrap(), bytes);
    for bad in [exports.0.join("bad.halo"), p.0.join("recursive.core.halo")] {
        assert!(!capture(&bad).status.success());
        assert!(!bad.exists());
    }
    let bad = exports.0.join("broken.core.halo");
    fs::write(&bad, &bytes[..bytes.len() - 1]).unwrap();
    for extra in ["--build", "--plain"] {
        let result = Command::new(BIN)
            .args(["--core", "--open", extra])
            .arg(&bad)
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
    }
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn peer_sees_an_immutable_prefix_while_capture_moves_on() {
    let p = Project::new();
    let exports = Project::new();
    let stored = exports.0.join("earlier.core.halo");
    p.put("first.txt", "earlier");
    let mut live = Live::new(&p.0, &["--query", "kind=file"]);
    let row = live.until("first.txt");
    live.ask("pause", "held at");
    p.save("second.txt", "later payload");
    let limit = Instant::now() + Duration::from_secs(10);
    while !live.ask("stats", " records ").contains("2 files") {
        assert!(Instant::now() < limit, "writer did not advance while held");
        thread::sleep(Duration::from_millis(20));
    }
    live.ask(&format!("save {}", stored.display()), "saved #");
    let shared = live.ask("share", "shared through");
    let path = PathBuf::from(
        shared
            .split_once("--open \"")
            .unwrap()
            .1
            .trim_end_matches('"'),
    );
    let old = replay(&path, "kind=file");
    assert!(
        old.contains("mapped") && old.contains("first.txt") && !old.contains("second.txt"),
        "{old}"
    );
    assert!(old.contains(row.split_whitespace().next().unwrap()));
    assert!(!replay(&stored, "").contains("second.txt"));
    #[cfg(target_os = "linux")]
    {
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        assert!(file.set_len(0).is_err());
        assert!((&file).write_all(b"overwrite").is_err());
    }
    #[cfg(windows)]
    assert!(fs::OpenOptions::new().write(true).open(&path).is_err());
    live.ask("live", "live");
    live.until("second.txt");
    p.save("third.txt", "more");
    live.until("third.txt");
    assert_eq!(replay(&path, "kind=file"), old);
    live.quit();
    assert!(!path.exists(), "peer rendezvous still exists");
    assert!(stored.exists());
}

#[test]
#[ignore = "requires clang and a native linker"]
fn sealed_compiler_inspection_survives_reopen() {
    let p = Project::new();
    let exports = Project::new();
    let image = exports.0.join("dinner.core.halo");
    p.put("main.c", include_bytes!("../halo/fixtures/dinner/main.c"));
    let out = p.once(&[
        "--build",
        "--query",
        "source=main.c:4",
        "--save",
        image.to_str().unwrap(),
    ]);
    let opened = replay(&image, "source=main.c:4");
    assert!(opened.contains("printf"), "{opened}");
    let entries = |s: &str| {
        s.lines()
            .filter(|s| s.starts_with('#'))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(entries(&out), entries(&opened));
}
