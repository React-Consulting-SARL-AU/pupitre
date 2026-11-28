use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;

use crate::handler::{Answer, Gate};
use crate::http::{Request, Response, read_request};
use crate::proxy::{Forwarded, Hangup, forward, settled};
use crate::{ACCESS_PATH, Access, ROUTES_PATH, Routes};

const READ_HEADER_TIMEOUT: Duration = Duration::from_secs(20);

const SWEEP_EVERY: Duration = Duration::from_secs(1);

/// A connection thread holds a few 32 KB copy buffers on the heap, never deep stacks.
const CONNECTION_STACK: usize = 256 << 10;

/// What Go's server reads of a body left unread before it gives up on keeping the connection.
const DISCARDED_BODY: u64 = 256 << 10;

/// A thread per connection, unlike Go's goroutines: the ceiling keeps a flood from taking every thread of the machine.
const MAX_CONNECTIONS: usize = 2048;

/// Go's somaxconn on current kernels; the kernel lowers it to its own maximum.
const LISTEN_BACKLOG: i32 = 4096;

/// Go's server sleeps this long after a failed accept, doubling up to a second, rather than spin on a full descriptor table.
const ACCEPT_BACKOFF_FIRST: Duration = Duration::from_millis(5);
const ACCEPT_BACKOFF_MAX: Duration = Duration::from_secs(1);

pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// Reads its two files at start and again on SIGHUP; a file that fails to read keeps what was loaded before.
pub fn serve(dir: &str, listen: &str, log: Log) -> modules::Result<()> {
    let gate = Arc::new(Gate::new());
    reload(&gate, dir)?;

    let signals = block_signals();
    raise_open_files();

    let listener = TcpListener::bind(listen)?;
    widen_backlog(&listener);

    let stopping = Arc::new(AtomicBool::new(false));
    let open = Arc::new(Open::default());

    let watcher = {
        let (gate, dir, stopping, wake) = (gate.clone(), dir.to_string(), stopping.clone(), loopback(&listener)?);

        thread::spawn(move || watch(signals, &gate, &dir, &stopping, &wake, log.as_ref()))
    };

    let sweeper = gate.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(SWEEP_EVERY);
            sweeper.transport().sweep();
        }
    });

    let mut backoff = Duration::ZERO;

    loop {
        open.wait_for_room(&stopping);
        if stopping.load(Ordering::SeqCst) {
            break;
        }

        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(_) => {
                backoff = (backoff * 2).clamp(ACCEPT_BACKOFF_FIRST, ACCEPT_BACKOFF_MAX);
                thread::sleep(backoff);

                continue;
            }
        };
        backoff = Duration::ZERO;

        if stopping.load(Ordering::SeqCst) {
            break;
        }

        let (gate, slot) = (gate.clone(), open.take());
        let _ = thread::Builder::new().stack_size(CONNECTION_STACK).spawn(move || {
            let _slot = slot;
            connection(&gate, stream);
        });
    }

    let _ = watcher.join();

    Ok(())
}

/// The connections being served; past the ceiling the gate stops accepting and new ones wait in the backlog.
#[derive(Default)]
struct Open {
    count: Mutex<usize>,
    freed: Condvar,
}

struct Slot(Arc<Open>);

impl Open {
    fn take(self: &Arc<Open>) -> Slot {
        *lock(&self.count) += 1;

        Slot(self.clone())
    }

    fn wait_for_room(&self, stopping: &AtomicBool) {
        let mut count = lock(&self.count);

        while *count >= MAX_CONNECTIONS && !stopping.load(Ordering::SeqCst) {
            count = self.freed.wait_timeout(count, SWEEP_EVERY).map_or_else(|poisoned| poisoned.into_inner().0, |(count, _)| count);
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        *lock(&self.0.count) -= 1;
        self.0.freed.notify_one();
    }
}

fn lock(count: &Mutex<usize>) -> MutexGuard<'_, usize> {
    count.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Go's os package lifts the soft limit on open files to the hard one at start; std leaves systemd's 1024.
#[allow(unsafe_code)]
fn raise_open_files() {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };

    // SAFETY: getrlimit fills the struct it is given and setrlimit only reads it.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) == 0 && limit.rlim_cur < limit.rlim_max {
            limit.rlim_cur = limit.rlim_max;
            libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
        }
    }
}

/// std listens with a backlog of 128; Go asks for the system's maximum, which listening again sets.
#[allow(unsafe_code)]
fn widen_backlog(listener: &TcpListener) {
    // SAFETY: the descriptor belongs to a bound listener that outlives the call.
    unsafe {
        libc::listen(listener.as_raw_fd(), LISTEN_BACKLOG);
    }
}

fn reload(gate: &Gate, dir: &str) -> modules::Result<()> {
    let access: Access = read_json(&in_dir(dir, ACCESS_PATH))?;

    if access.secret.is_empty() {
        return Err(format!("{ACCESS_PATH}: no secret").into());
    }

    let routes = match read_json::<Routes>(&in_dir(dir, ROUTES_PATH)) {
        Ok(routes) => routes,
        Err(error) if error.downcast_ref::<sys::Error>().is_some_and(sys::Error::is_not_exist) => Routes::default(),
        Err(error) => return Err(error),
    };

    gate.load(access, routes.routes);

    Ok(())
}

fn in_dir(dir: &str, path: &str) -> String {
    let base = Path::new(path).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();

    Path::new(dir).join(base).to_string_lossy().into_owned()
}

fn read_json<T: DeserializeOwned>(path: &str) -> modules::Result<T> {
    let raw = std::fs::read(path).map_err(|error| sys::Error::io("open", path, error))?;

    gocompat::json::unmarshal(&raw).map_err(|error| format!("{path}: {error}").into())
}

/// The signals are taken off every thread before any starts, so only the watcher receives them.
#[allow(unsafe_code)]
fn block_signals() -> libc::sigset_t {
    // SAFETY: the set is initialised by sigemptyset before any other use, and pthread_sigmask only reads it.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);

        for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM] {
            libc::sigaddset(&mut set, signal);
        }

        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());

        set
    }
}

#[allow(unsafe_code)]
fn watch(signals: libc::sigset_t, gate: &Gate, dir: &str, stopping: &AtomicBool, wake: &str, log: &(dyn Fn(&str) + Send + Sync)) {
    loop {
        let mut received = 0;

        // SAFETY: the set was filled by block_signals and outlives the call.
        if unsafe { libc::sigwait(&signals, &mut received) } != 0 {
            continue;
        }

        if received == libc::SIGHUP {
            if let Err(error) = reload(gate, dir) {
                log(&format!("reload refused: {error}"));
            }

            continue;
        }

        stopping.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(wake);

        return;
    }
}

/// Where to knock so a blocked accept sees the shutdown.
fn loopback(listener: &TcpListener) -> io::Result<String> {
    let mut address = listener.local_addr()?;

    if address.ip().is_unspecified() {
        address.set_ip(match address.ip() {
            IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::LOCALHOST),
        });
    }

    Ok(address.to_string())
}

/// Closed for good at the end: a hang-up watcher may still hold a copy of the socket, which must not keep it open.
fn connection(gate: &Gate, stream: TcpStream) {
    let Ok(end) = stream.try_clone() else {
        return;
    };

    serve_connection(gate, stream);

    let _ = end.shutdown(Shutdown::Both);
}

fn serve_connection(gate: &Gate, stream: TcpStream) {
    let remote = stream.peer_addr().map(|address| address.to_string()).unwrap_or_default();
    let Ok(reading) = stream.try_clone() else {
        return;
    };

    let deadline = Deadline::default();
    let mut reader = BufReader::new(Paced { stream: reading, deadline: deadline.clone() });
    let mut writer = stream;
    let mut after_post = false;

    loop {
        let Ok(proceed) = writer.try_clone() else {
            return;
        };

        deadline.set(Some(Instant::now() + READ_HEADER_TIMEOUT));
        if after_post {
            skip_blank_lines(&mut reader);
        }

        let mut r = match read_request(Box::new(&mut reader), Box::new(proceed), &remote) {
            Ok(Some(r)) => r,
            Ok(None) => return,
            Err(refused) => {
                if let Some(answer) = refused.answer() {
                    let _ = writer.write_all(answer.as_bytes());
                }

                return;
            }
        };

        deadline.set(Some(Instant::now() + READ_HEADER_TIMEOUT));
        after_post = r.method == "POST";
        let hangup = Hangup::new(writer.try_clone().ok()).lifting(deadline.clone());

        match exchange(gate, &mut r, &mut writer, &hangup) {
            Ok(Forwarded::Answered { reusable }) if reusable && drained(&deadline, &mut r) => {}
            Ok(Forwarded::Upgraded { origin, pending }) => {
                drop(r);
                splice(reader.into_inner().stream, writer, origin, &pending);
                return;
            }
            _ => return,
        }
    }
}

/// A body left unread is read away to keep the connection, never waited on for long.
fn drained(deadline: &Deadline, r: &mut Request<'_>) -> bool {
    deadline.set(Some(Instant::now() + READ_HEADER_TIMEOUT));

    r.body.drain(DISCARDED_BODY)
}

/// RFC 7230 section 3 tolerance Go keeps for old clients: a few stray line ends after a POST body.
fn skip_blank_lines(reader: &mut BufReader<Paced>) {
    let Ok(buffered) = reader.fill_buf() else {
        return;
    };

    let blank = buffered.iter().take(4).take_while(|&&byte| byte == b'\r' || byte == b'\n').count();
    reader.consume(blank);
}

/// The socket a connection reads requests from: Go's ReadHeaderTimeout bounds the whole head, not each read of it.
struct Paced {
    stream: TcpStream,
    deadline: Deadline,
}

/// Stricter than Go, which times no body: what the gate reads for its own answers, a login form or a refused body, has the head's budget; a forwarded body lifts it.
#[derive(Clone, Default)]
pub(crate) struct Deadline(Arc<Mutex<Option<Instant>>>);

impl Deadline {
    pub(crate) fn set(&self, at: Option<Instant>) {
        *self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = at;
    }

    fn get(&self) -> Option<Instant> {
        *self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Read for Paced {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(deadline) = self.deadline.get() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }

            self.stream.set_read_timeout(Some(left))?;
        }

        self.stream.read(buf)
    }
}

/// One request answered, by the gate itself or by the origin behind the name.
pub(crate) fn exchange(gate: &Gate, r: &mut Request<'_>, out: &mut dyn Write, hangup: &Hangup) -> io::Result<Forwarded> {
    let answer = if r.expectation_failed() {
        Answer::Local(expectation_failed())
    } else if r.method == "OPTIONS" && r.path == "*" {
        Answer::Local(server_options())
    } else {
        gate.handle(r)
    };

    match answer {
        Answer::Local(response) => {
            let close = response.write(out, settled(r.exchange(), &r.body))?;

            Ok(Forwarded::Answered { reusable: !close })
        }
        Answer::Forward { upstream, headers } => {
            hangup.forwarding();

            forward(r, &upstream, headers, out, gate.transport(), hangup)
        }
    }
}

/// Go's server answers OPTIONS * itself, before any handler sees it.
fn server_options() -> Response {
    let mut response = Response::new(200);
    response.headers.set("Content-Length", "0");

    response
}

fn expectation_failed() -> Response {
    let mut response = Response::new(417);
    response.headers.set("Connection", "close");

    response
}

/// switchProtocolCopier: a clean end closes one half, a failure ends both, and what the client sent before the switch is dropped as Go drops it.
fn splice(client_in: TcpStream, mut client_out: TcpStream, mut origin_in: TcpStream, pending: &[u8]) {
    let (Ok(mut origin_out), Ok(client_end), Ok(origin_end)) = (origin_in.try_clone(), client_out.try_clone(), origin_in.try_clone())
    else {
        return;
    };

    let upward = thread::Builder::new().stack_size(CONNECTION_STACK).spawn(move || {
        let mut client_in = client_in;
        let copied = io::copy(&mut client_in, &mut origin_out);

        half_close(copied, &origin_out, [&client_in, &origin_out]);
    });

    let Ok(upward) = upward else {
        let _ = client_out.shutdown(Shutdown::Both);
        let _ = origin_in.shutdown(Shutdown::Both);

        return;
    };

    let copied = client_out.write_all(pending).and_then(|()| io::copy(&mut origin_in, &mut client_out));
    half_close(copied, &client_out, [&client_end, &origin_end]);

    let _ = upward.join();

    let _ = client_out.shutdown(Shutdown::Both);
    let _ = origin_in.shutdown(Shutdown::Both);
}

fn half_close(copied: io::Result<u64>, destination: &TcpStream, both: [&TcpStream; 2]) {
    if copied.is_ok() {
        let _ = destination.shutdown(Shutdown::Write);
        return;
    }

    for stream in both {
        let _ = stream.shutdown(Shutdown::Both);
    }
}

#[cfg(test)]
mod tests;
