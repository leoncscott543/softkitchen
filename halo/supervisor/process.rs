//! Keep a watched task and its descendants together. A new group per launch
//! also keeps a build from terminating the product it is meant to replace.

use std::io;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

static STOP: AtomicBool = AtomicBool::new(false);

pub(crate) use platform::listen;

pub(super) fn watch_stdin() {
    // A newline may come from a terminal or a pipe. EOF is normal in headless builds.
    thread::spawn(|| {
        let mut line = String::new();
        if let Ok(1..) = io::stdin().read_line(&mut line) {
            STOP.store(true, Ordering::Relaxed);
        }
    });
}

pub(crate) fn stopping() -> bool {
    STOP.load(Ordering::Relaxed)
}

pub(crate) struct Running {
    child: Child,
    group: platform::Group,
}

impl Running {
    pub fn start(cmd: &mut Command) -> io::Result<Self> {
        cmd.stdin(Stdio::null());
        let (child, group) = platform::spawn(cmd)?;
        Ok(Self { child, group })
    }

    pub fn poll(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }

    pub fn wait_or_stop(&mut self) -> io::Result<Option<ExitStatus>> {
        while !stopping() {
            if let Some(status) = self.poll()? {
                return Ok(Some(status));
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(None)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.group.stop();
        let _ = self.child.wait();
    }
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::os::unix::process::CommandExt;

    extern "C" fn interrupt(_: libc::c_int) {
        STOP.store(true, Ordering::Relaxed);
    }

    pub fn listen() -> io::Result<()> {
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            // SAFETY: the handler has static lifetime and only stores an atomic flag.
            let old = unsafe { libc::signal(signal, interrupt as *const () as libc::sighandler_t) };
            if old == libc::SIG_ERR {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }

    pub struct Group(libc::pid_t);

    pub fn spawn(cmd: &mut Command) -> io::Result<(Child, Group)> {
        let child = cmd.process_group(0).spawn()?;
        let group = Group(child.id() as libc::pid_t);
        Ok((child, group))
    }

    impl Group {
        pub fn stop(&self) {
            // SAFETY: a negative PID addresses only the private process group
            // created above. Never target the supervisor's own group.
            if self.0 > 1 {
                unsafe { libc::kill(-self.0, libc::SIGKILL) };
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr;
    use windows_sys::Win32::System::Console::{
        CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler,
    };
    use windows_sys::Win32::System::JobObjects::*;

    unsafe extern "system" fn interrupt(event: u32) -> i32 {
        if matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT) {
            STOP.store(true, Ordering::Relaxed);
            return 1;
        }
        0
    }

    pub fn listen() -> io::Result<()> {
        // SAFETY: interrupt is a static callback with the system ABI.
        if unsafe { SetConsoleCtrlHandler(Some(interrupt), 1) } == 0 {
            let error = io::Error::last_os_error();
            // A detached process may have no console. Its job handles will
            // still be closed by Windows on process exit.
            if error.raw_os_error() != Some(6) {
                return Err(error);
            }
        }
        Ok(())
    }

    pub struct Group(OwnedHandle);

    pub fn spawn(cmd: &mut Command) -> io::Result<(Child, Group)> {
        // SAFETY: no inherited handles, no named job. Transfer the only
        // valid handle to OwnedHandle immediately after the null check.
        let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let group = Group(unsafe { OwnedHandle::from_raw_handle(handle) });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the structure, class, length and live job handle correspond.
        if unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                ptr::from_ref(&limits).cast(),
                size_of_val(&limits) as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut child = cmd.spawn()?;
        // SAFETY: both owned handles remain live for the duration of the call.
        if unsafe { AssignProcessToJobObject(handle, child.as_raw_handle()) } == 0 {
            let error = io::Error::last_os_error();
            if child.try_wait()?.is_none() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        }
        Ok((child, group))
    }

    impl Group {
        pub fn stop(&self) {
            // SAFETY: the owned job handle remains valid until this group drops.
            unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
        }
    }
}
