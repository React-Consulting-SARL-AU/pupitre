use std::io;
use std::net::{Shutdown, TcpStream};
use std::os::fd::AsRawFd;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

use crate::serve::Deadline;

const WATCHER_STACK: usize = 64 << 10;

const POLL_EVERY_MS: i32 = 250;

#[derive(Default)]
struct Watch {
    origin: Option<TcpStream>,
    started: bool,
    gone: bool,
    over: bool,
}

/// Go's background read: once the request is read, a client that hangs up cancels the round trip to the origin.
pub(crate) struct Hangup {
    client: Option<TcpStream>,
    deadline: Option<Deadline>,
    watch: Arc<Mutex<Watch>>,
}

impl Hangup {
    /// No client socket, as in the tests, watches nothing.
    pub(crate) fn new(client: Option<TcpStream>) -> Hangup {
        Hangup { client, deadline: None, watch: Arc::default() }
    }

    /// The client's read budget, which a forwarded request lifts.
    pub(crate) fn lifting(mut self, deadline: Deadline) -> Hangup {
        self.deadline = Some(deadline);

        self
    }

    fn lock(&self) -> MutexGuard<'_, Watch> {
        lock(&self.watch)
    }

    /// Peeks, so a request the client pipelines behind this one stays for the connection to read.
    pub(crate) fn start(&self) {
        let mut watch = self.lock();
        let Some(client) = self.client.as_ref().filter(|_| !watch.started).and_then(|client| client.try_clone().ok()) else {
            return;
        };
        watch.started = true;

        let shared = self.watch.clone();
        let _ = thread::Builder::new().stack_size(WATCHER_STACK).spawn(move || {
            if !hung_up(&client, &shared) {
                return;
            }

            let mut watch = lock(&shared);
            if watch.over {
                return;
            }

            watch.gone = true;
            if let Some(origin) = &watch.origin {
                let _ = origin.shutdown(Shutdown::Both);
            }
        });
    }

    /// A forwarded body may pause as long as the site allows, as Go's server lets it; only the gate's own answers time a body out.
    pub(crate) fn forwarding(&self) {
        if let Some(deadline) = &self.deadline {
            deadline.set(None);
        }

        if let Some(client) = &self.client {
            let _ = client.set_read_timeout(None);
        }
    }

    /// False once the client is gone: nothing should be sent on its behalf.
    pub(crate) fn attach(&self, origin: &TcpStream) -> bool {
        let mut watch = self.lock();
        if watch.gone {
            return false;
        }

        watch.origin = origin.try_clone().ok();

        true
    }

    pub(crate) fn detach(&self) {
        self.lock().origin = None;
    }

    pub(crate) fn gone(&self) -> bool {
        self.lock().gone
    }

    /// Unblocks a body still being read from a client whose answer is already out.
    pub(crate) fn stop_reading(&self) {
        if let Some(client) = &self.client {
            let _ = client.shutdown(Shutdown::Read);
        }
    }
}

impl Drop for Hangup {
    fn drop(&mut self) {
        let mut watch = self.lock();
        watch.over = true;
        watch.origin = None;
    }
}

fn lock(watch: &Mutex<Watch>) -> MutexGuard<'_, Watch> {
    watch.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Polls rather than blocks, so the watcher ends with its exchange instead of idling beside a kept connection.
#[allow(unsafe_code)]
fn hung_up(client: &TcpStream, watch: &Mutex<Watch>) -> bool {
    let mut descriptor = libc::pollfd { fd: client.as_raw_fd(), events: libc::POLLIN, revents: 0 };

    loop {
        if lock(watch).over {
            return false;
        }

        // SAFETY: one pollfd for a socket that `client` keeps open for the whole call.
        let ready = unsafe { libc::poll(&mut descriptor, 1, POLL_EVERY_MS) };
        if ready > 0 {
            break;
        }

        if ready < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return false;
        }
    }

    match client.peek(&mut [0u8; 1]) {
        Ok(read) => read == 0,
        Err(error) => !matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted),
    }
}
