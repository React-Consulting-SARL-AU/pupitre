use std::io;
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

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
    watch: Arc<Mutex<Watch>>,
}

impl Hangup {
    /// No client socket, as in the tests, watches nothing.
    pub(crate) fn new(client: Option<TcpStream>) -> Hangup {
        Hangup { client, watch: Arc::default() }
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
        thread::spawn(move || {
            let hung_up = match client.peek(&mut [0u8; 1]) {
                Ok(read) => read == 0,
                Err(error) => !matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted),
            };

            let mut watch = lock(&shared);
            if !hung_up || watch.over {
                return;
            }

            watch.gone = true;
            if let Some(origin) = &watch.origin {
                let _ = origin.shutdown(Shutdown::Both);
            }
        });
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
