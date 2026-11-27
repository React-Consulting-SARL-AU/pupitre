use std::io;

use crate::{Error, Result};

pub(crate) fn kill(pid: i32, signal: i32) -> Result<()> {
    if unsafe { libc::kill(pid, signal) } < 0 {
        return Err(Error::io("", "", io::Error::last_os_error()));
    }

    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) use linux::signal_as;

/// Only Linux pins a process by descriptor; elsewhere the agent never runs as root, so the kernel spares other accounts.
#[cfg(not(target_os = "linux"))]
pub(crate) fn signal_as(pid: i32, _uid: i32, signal: i32) -> Result<()> {
    kill(pid, signal)
}

#[cfg(target_os = "linux")]
mod linux {
    use std::fs::File;
    use std::io::{self, BufRead, BufReader};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    use crate::{Error, Result};

    /// The same numbers on amd64 and arm64: every system call added since 5.0 shares one table.
    const SYS_PIDFD_SEND_SIGNAL: libc::c_long = 424;
    const SYS_PIDFD_OPEN: libc::c_long = 434;

    fn errno(code: i32) -> Error {
        Error::io("", "", io::Error::from_raw_os_error(code))
    }

    /// The pidfd pins the process before its owner is read, so the signal reaches the very process that was checked or none.
    pub(crate) fn signal_as(pid: i32, uid: i32, signal: i32) -> Result<()> {
        let opened = unsafe { libc::syscall(SYS_PIDFD_OPEN, pid, 0) };
        if opened < 0 {
            return Err(Error::io("", "", io::Error::last_os_error()));
        }

        let pidfd = unsafe { OwnedFd::from_raw_fd(opened as i32) };

        if real_uid(pid)? != uid {
            return Err(errno(libc::EPERM));
        }

        let sent = unsafe { libc::syscall(SYS_PIDFD_SEND_SIGNAL, pidfd.as_raw_fd(), signal, std::ptr::null::<libc::siginfo_t>(), 0) };
        if sent < 0 {
            return Err(Error::io("", "", io::Error::last_os_error()));
        }

        Ok(())
    }

    fn real_uid(pid: i32) -> Result<i32> {
        let Ok(status) = File::open(format!("/proc/{pid}/status")) else {
            return Err(errno(libc::ESRCH));
        };

        for line in BufReader::new(status).split(b'\n') {
            let Ok(line) = line else {
                break;
            };

            let Some(ids) = line.strip_prefix(b"Uid:") else {
                continue;
            };

            let ids = String::from_utf8_lossy(ids);
            let Some(first) = ids.split_whitespace().next() else {
                break;
            };

            return first.parse().map_err(|_| Error::message(gocompat::sprintf!("strconv.Atoi: parsing %q: invalid syntax", first)));
        }

        Err(errno(libc::ESRCH))
    }
}
