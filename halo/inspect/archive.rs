//! Opt-in local history and read-only process handoff. This module can
//! reach a reader, never a capture lock. No file is created during normal use.
use super::view::clean;
use halo_core::{Frozen, FrozenStats, Pool, Query};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
};

#[cfg(any(windows, target_os = "linux"))]
mod share;
#[cfg(any(windows, target_os = "linux"))]
pub(super) use share::Share;
#[cfg(not(any(windows, target_os = "linux")))]
#[derive(Default)]
pub(super) struct Share {
    _unused: (),
}
#[cfg(not(any(windows, target_os = "linux")))]
impl Share {
    pub(super) fn publish(&mut self, _: &Path, _: &Pool, _: u32) -> io::Result<String> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "use save PATH.core.halo on this platform",
        ))
    }
}

pub(super) fn save(root: &Path, path: &Path, p: &Pool, at: u32) -> io::Result<String> {
    let (path, stats) = write_file(root, path, p, at)?;
    Ok(format!(
        "saved #{}   {} B columns   {} B payload   {} B total   {}",
        stats.rows,
        stats.column_bytes,
        stats.payload_bytes,
        stats.encoded_bytes,
        clean(&path.to_string_lossy())
    ))
}

fn destination(root: &Path, path: &Path) -> io::Result<PathBuf> {
    let name = path
        .file_name()
        .filter(|s| {
            let name = s.to_string_lossy();
            name.to_ascii_lowercase().ends_with(".core.halo")
                && (!cfg!(windows) || !name.contains(':'))
        })
        .ok_or_else(|| io::Error::other("choose a new file ending in .core.halo"))?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    if parent.starts_with(root) {
        return Err(io::Error::other(
            "save Core history outside the observed folder",
        ));
    }
    Ok(parent.join(name))
}

fn write_file(root: &Path, path: &Path, p: &Pool, at: u32) -> io::Result<(PathBuf, FrozenStats)> {
    let path = destination(root, path)?;
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(0);
    }
    let file = opts.open(&path)?;
    let write = p
        .freeze_at(at, BufWriter::with_capacity(64 << 10, &file))
        .and_then(|stats| {
            file.sync_all()?;
            Ok(stats)
        });
    drop(file);
    match write {
        Ok(stats) => Ok((path, stats)),
        Err(e) => {
            // A partial image has no valid checksum. Remove only our new file.
            let _ = fs::remove_file(path);
            Err(e)
        }
    }
}

pub(super) fn open(
    path: &Path,
    read: impl FnOnce(Frozen<'_>, &str) -> io::Result<()>,
) -> io::Result<()> {
    let mut opts = File::options();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(share::READ_DELETE);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NONBLOCK);
    }
    let file = opts.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() < 108 {
        return Err(io::Error::other("expected a complete Halo Core image"));
    }
    #[cfg(any(windows, target_os = "linux"))]
    if let Some(map) = share::map(&file)? {
        return read(Frozen::open(&map)?, "mapped");
    }
    // Ordinary Unix file descriptors do not prevent another process from
    // truncating a mapping. Read one bounded backing allocation instead.
    use std::io::Read;
    let len =
        usize::try_from(meta.len()).map_err(|_| io::Error::other("image exceeds address space"))?;
    let mut data = Vec::new();
    data.try_reserve_exact(len).map_err(io::Error::other)?;
    data.resize(len, 0);
    (&file).read_exact(&mut data)?;
    read(Frozen::open(&data)?, "buffered")
}

pub(super) fn stream(p: Frozen<'_>, q: &Query, mode: &str) -> io::Result<()> {
    let mut out = BufWriter::new(io::stdout().lock());
    writeln!(out, "HALO  /  CORE    session {:016x}    {mode}", p.epoch())?;
    let mut n = 0usize;
    let mut bytes = 0u64;
    for id in p.select(q).rev() {
        let row = p
            .get(id)
            .ok_or_else(|| io::Error::other("invalid Core row"))?;
        if let Some(span) = row.range {
            bytes += u64::from(span.len);
        }
        writeln!(out, "{}", super::view::frozen(&p, row))?;
        n += 1;
    }
    writeln!(
        out,
        "HALO  /  {n} {}   {bytes} B in ranges   {} {}   {} B encoded columns   {} B shared payload",
        super::view::noun(n, "match", "matches"),
        p.len(),
        super::view::noun(p.len() as usize, "record", "records"),
        p.stats().column_bytes,
        p.stats().payload_bytes
    )?;
    out.flush()
}
