//! Read-only peer views. Only map bytes that the OS protects against
//! concurrent mutation and truncation. Keep the guard file open throughout.
use halo_core::Pool;
use std::{fs::File, io, path::Path};

#[derive(Default)]
pub(in crate::inspect) struct Share(Option<File>);

impl Share {
    pub(in crate::inspect) fn publish(
        &mut self,
        root: &Path,
        p: &Pool,
        at: u32,
    ) -> io::Result<String> {
        let (file, path) = publish(root, p, at)?;
        self.0 = Some(file);
        Ok(format!(
            "shared through #{at}   halo --core --open \"{}\"",
            super::clean(&path)
        ))
    }
}

#[cfg(target_os = "linux")]
const SEALS: libc::c_int = libc::F_SEAL_WRITE | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW;

#[cfg(target_os = "linux")]
fn publish(_: &Path, p: &Pool, at: u32) -> io::Result<(File, String)> {
    use std::os::{fd::FromRawFd, unix::fs::PermissionsExt};
    // SAFETY: constant nul-terminated name, documented flags. A successful
    // syscall gives this thread sole ownership of a fresh file descriptor.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_memfd_create,
            c"halo-core".as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: checked result of memfd_create above, consumed exactly once.
    let file = unsafe { File::from_raw_fd(fd as _) };
    file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    p.freeze_at(at, io::BufWriter::with_capacity(64 << 10, &file))?;
    // SAFETY: live descriptor and valid F_ADD_SEALS bitmask.
    if unsafe { libc::fcntl(fd as _, libc::F_ADD_SEALS, SEALS | libc::F_SEAL_SEAL) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((file, format!("/proc/{}/fd/{fd}", std::process::id())))
}

#[cfg(windows)]
pub(super) const READ_DELETE: u32 = 1 | 4; // FILE_SHARE_READ | FILE_SHARE_DELETE

#[cfg(windows)]
fn publish(root: &Path, p: &Pool, at: u32) -> io::Result<(File, String)> {
    use std::os::windows::fs::OpenOptionsExt;
    let nonce = getrandom::u64().map_err(|_| io::Error::other("unavailable system randomness"))?;
    let path = std::env::temp_dir().join(format!("halo-{nonce:016x}.core.halo"));
    let (path, _) = super::write_file(root, &path, p, at)?;
    // A peer can keep its view after the owner closes. The last handle
    // releases the temporary file. Do not admit a writable mapping.
    match File::options()
        .read(true)
        .share_mode(READ_DELETE)
        .custom_flags(0x0400_0000) // FILE_FLAG_DELETE_ON_CLOSE
        .open(&path)
    {
        Ok(file) => Ok((file, path.to_string_lossy().into_owned())),
        Err(e) => {
            let _ = std::fs::remove_file(path);
            Err(e)
        }
    }
}

pub(super) fn map(file: &File) -> io::Result<Option<memmap2::Mmap>> {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: F_GET_SEALS takes no third argument. A missing seal,
        // unsupported filesystem or failed query forces a private read.
        let seals = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GET_SEALS) };
        if seals < 0 || seals & SEALS != SEALS {
            return Ok(None);
        }
    }
    // SAFETY: Linux verified irrevocable write, shrink and grow seals.
    // Windows opened the file without FILE_SHARE_WRITE, excluding both
    // existing and future writers. archive::open owns this handle until
    // after the view is gone. No untrusted bytes are cast to typed data.
    unsafe { memmap2::Mmap::map(file).map(Some) }
}
