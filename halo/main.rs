//! First Halo kernel experiment. Build the sibling C project on every launch, then
//! supervise one native process. See KERNEL.md for the layout and guarantees.

use std::{env, fs, io, path::Path, process};

fn main() -> io::Result<()> {
    let halo = env::current_exe()?;
    let build = halo.parent().expect("Halo has an executable directory");
    let source = build.join("../hello-world/main.c");
    let product = build.join(format!("hello{}", env::consts::EXE_SUFFIX));
    let candidate = build.join(format!(
        "hello-{}{}",
        process::id(),
        env::consts::EXE_SUFFIX
    ));

    let installed = Path::new(r"C:\Program Files\LLVM\bin\clang.exe");
    let clang = if installed.is_file() {
        installed
    } else {
        Path::new("clang")
    };
    let compiled = process::Command::new(clang)
        .args(["-std=c17", "-O0"])
        .arg(&source)
        .arg("-o")
        .arg(&candidate)
        .status()
        .map_err(|err| io::Error::new(err.kind(), format!("could not launch Clang: {err}")))?;

    // A failed compile leaves the previous image in place without running it.
    if !compiled.success() {
        process::exit(compiled.code().unwrap_or(1));
    }
    // This prototype publishes on link success, before the product has run.
    fs::rename(candidate, &product)?;

    let status = process::Command::new(&product)
        .args(env::args_os().skip(1))
        .status()
        .map_err(|err| io::Error::new(err.kind(), format!("{}: {err}", product.display())))?;

    process::exit(status.code().unwrap_or(1));
}
