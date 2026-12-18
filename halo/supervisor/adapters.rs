//! Choose one conventional entry point. Nonstandard layouts use --exec.
//! Construct commands only. The supervisor decides when to replace the live process.

use super::Project;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::Path;
use std::process::Command;

pub(super) struct Plan {
    pub label: &'static str,
    pub builds: Vec<Command>,
    pub run: Command,
}

fn command(root: &Path, program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    cmd.current_dir(root);
    cmd
}

fn compiler(cpp: bool) -> OsString {
    if let Some(name) = env::var_os(if cpp { "CXX" } else { "CC" }).filter(|s| !s.is_empty()) {
        return name;
    }
    if cfg!(windows) {
        let name = if cpp { "clang++" } else { "clang" };
        let installed = Path::new(r"C:\Program Files\LLVM\bin").join(format!("{name}.exe"));
        if installed.is_file() {
            return installed.into_os_string();
        }
        return name.into();
    }
    (if cpp { "c++" } else { "cc" }).into()
}

fn compile_native(root: &Path, file: &str, product: &Path, cpp: bool) -> Command {
    let program = compiler(cpp);
    let mut cmd = command(root, &program);
    let msvc = Path::new(&program).file_stem().is_some_and(|name| {
        name.eq_ignore_ascii_case("cl") || name.eq_ignore_ascii_case("clang-cl")
    });
    if msvc {
        // Both object and executable must stay outside the watched source tree.
        let mut object_path = OsString::from("/Fo");
        object_path.push(product.with_extension("obj"));
        let mut output_path = OsString::from("/Fe");
        output_path.push(product);
        cmd.arg("/nologo").arg(object_path).arg(output_path);
        if cpp {
            cmd.args(["/std:c++17", "/EHsc"]);
        } else {
            cmd.arg("/std:c17");
        }
        cmd.arg(file).stdout(std::io::stderr());
    } else {
        cmd.args([if cpp { "-std=c++17" } else { "-std=c17" }, file, "-o"])
            .arg(product);
    }
    cmd
}

fn entry(has: impl Fn(&str) -> bool) -> Result<&'static str, String> {
    let mut found = Vec::new();
    for name in [
        "main.c",
        "main.cpp",
        "main.cc",
        "main.cxx",
        "Cargo.toml",
        "go.mod",
        "Main.java",
        "main.py",
        "__main__.py",
        "index.js",
        "index.mjs",
        "index.cjs",
        "main.js",
        "main.mjs",
        "main.cjs",
    ] {
        if has(name) {
            found.push(name);
        }
    }
    // A manifest owns the language's entry point, even in a flat project.
    for (manifest, file) in [("Cargo.toml", "main.rs"), ("go.mod", "main.go")] {
        if !found.contains(&manifest) && has(file) {
            found.push(file);
        }
    }
    match found.as_slice() {
        [] => {
            Err("No supported entry point here. Choose a project directory or use --exec.".into())
        }
        [name] => Ok(name),
        _ => Err(format!(
            "Multiple entry points ({}). Select one with --exec.",
            found.join(", ")
        )),
    }
}

fn single_translation_unit(root: &Path) -> Result<(), String> {
    let mut count = 0;
    for file in fs::read_dir(root).map_err(|e| e.to_string())? {
        let path = file.map_err(|e| e.to_string())?.path();
        if matches!(
            path.extension().and_then(OsStr::to_str),
            Some("c" | "C" | "cpp" | "cxx" | "cc")
        ) && path.is_file()
        {
            count += 1;
            if count > 1 {
                return Err(
                    "Multiple C or C++ source files. Use --exec with your build tool.".into(),
                );
            }
        }
    }
    Ok(())
}

pub(super) fn plan(project: &Project, stage: &Path) -> Result<Plan, String> {
    let mut plan = if let Some(program) = &project.program {
        Plan {
            label: "custom command",
            builds: Vec::new(),
            run: command(&project.root, program),
        }
    } else {
        detect(&project.root, stage)?
    };
    plan.run.args(&project.args);
    Ok(plan)
}

fn detect(root: &Path, stage: &Path) -> Result<Plan, String> {
    let file = entry(|name| root.join(name).is_file())?;
    let product = stage.join(format!("product{}", env::consts::EXE_SUFFIX));
    let (label, build, run) = match file {
        "main.c" | "main.cpp" | "main.cc" | "main.cxx" => {
            single_translation_unit(root)?;
            let cpp = file != "main.c";
            let build = compile_native(root, file, &product, cpp);
            (if cpp { "C++" } else { "C" }, build, command(root, product))
        }
        "Cargo.toml" => {
            let mut build = command(root, "cargo");
            build.args(["build", "--quiet"]);
            let mut run = command(root, "cargo");
            run.args(["run", "--quiet", "--"]);
            ("Cargo", build, run)
        }
        "main.rs" => {
            let mut build = command(root, "rustc");
            build.args(["--edition=2024", file, "-o"]).arg(&product);
            ("Rust", build, command(root, product))
        }
        "go.mod" | "main.go" => {
            let mut build = command(root, "go");
            build
                .args(["build", "-o"])
                .arg(&product)
                .arg(if file == "go.mod" { "." } else { file });
            ("Go", build, command(root, product))
        }
        "Main.java" => {
            let mut build = command(root, "javac");
            build.arg("-d").arg(stage).arg(file);
            let mut run = command(root, "java");
            run.arg("-cp").arg(stage).arg("Main");
            ("Java", build, run)
        }
        "main.py" | "__main__.py" => {
            let python = if cfg!(windows) { "python" } else { "python3" };
            let mut check = command(root, python);
            // Read source bytes for Python's own encoding detection. Write no .pyc files.
            check.args([
                "-I",
                "-S",
                "-B",
                "-c",
                "import sys; p=sys.argv[1]; compile(open(p,'rb').read(),p,'exec')",
                file,
            ]);
            let mut run = command(root, python);
            run.args(["-B", file]);
            ("Python", check, run)
        }
        "index.js" | "index.mjs" | "index.cjs" | "main.js" | "main.mjs" | "main.cjs" => {
            let mut check = command(root, "node");
            check.args(["--check", file]);
            let mut run = command(root, "node");
            run.arg(file);
            ("Node.js", check, run)
        }
        _ => {
            return Err(format!(
                "No adapter for {file}. Choose a command with --exec."
            ));
        }
    };
    Ok(Plan {
        label,
        builds: vec![build],
        run,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detect(names: &[&str]) -> Result<&'static str, String> {
        entry(|name| names.contains(&name))
    }

    #[test]
    fn manifest_takes_precedence_only_for_its_own_language() {
        assert_eq!(detect(&["main.rs", "Cargo.toml"]).unwrap(), "Cargo.toml");
        assert_eq!(detect(&["go.mod", "main.go"]).unwrap(), "go.mod");
        assert_eq!(detect(&["main.c", "CMakeLists.txt"]).unwrap(), "main.c");
        assert!(
            detect(&["main.rs", "go.mod"])
                .unwrap_err()
                .contains("--exec")
        );
    }

    #[test]
    fn ambiguity_and_unknown_layouts_require_explicit_commands() {
        for files in [
            &["main.py", "main.c"],
            &["index.js", "main.js"],
            &["lib.rs", "package.json"],
        ] {
            assert!(detect(files).unwrap_err().contains("--exec"));
        }
    }
}
