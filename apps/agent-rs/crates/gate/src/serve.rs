use std::io::{self, BufReader, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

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

pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// Reads its two files at start and again on SIGHUP; a file that fails to read keeps what was loaded before.
pub fn serve(dir: &str, listen: &str, log: Log) -> modules::Result<()> {
    let gate = Arc::new(Gate::new());
    reload(&gate, dir)?;

    let signals = block_signals();
    let listener = TcpListener::bind(listen)?;
    let stopping = Arc::new(AtomicBool::new(false));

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

    for stream in listener.incoming() {
        if stopping.load(Ordering::SeqCst) {
            break;
        }

        let Ok(stream) = stream else {
            continue;
        };

        let gate = gate.clone();
        let _ = thread::Builder::new().stack_size(CONNECTION_STACK).spawn(move || connection(&gate, stream));
    }

    let _ = watcher.join();

    Ok(())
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

    let mut reader = BufReader::new(reading);
    let mut writer = stream;

    loop {
        let (Ok(()), Ok(proceed)) = (writer.set_read_timeout(Some(READ_HEADER_TIMEOUT)), writer.try_clone()) else {
            return;
        };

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

        if writer.set_read_timeout(None).is_err() {
            return;
        }

        let hangup = Hangup::new(writer.try_clone().ok());

        match exchange(gate, &mut r, &mut writer, &hangup) {
            Ok(Forwarded::Answered { reusable }) if reusable && r.body.drain(DISCARDED_BODY) => {}
            Ok(Forwarded::Upgraded { origin, pending }) => {
                drop(r);
                let buffered = reader.buffer().to_vec();

                splice(reader.into_inner(), &buffered, writer, origin, &pending);
                return;
            }
            _ => return,
        }
    }
}

/// One request answered, by the gate itself or by the origin behind the name.
pub(crate) fn exchange(gate: &Gate, r: &mut Request<'_>, out: &mut dyn Write, hangup: &Hangup) -> io::Result<Forwarded> {
    let answer = if r.method == "OPTIONS" && r.path == "*" { Answer::Local(server_options()) } else { gate.handle(r) };

    match answer {
        Answer::Local(response) => {
            let close = response.write(out, settled(r.exchange(), &r.body))?;

            Ok(Forwarded::Answered { reusable: !close })
        }
        Answer::Forward { upstream, headers } => forward(r, &upstream, headers, out, gate.transport(), hangup),
    }
}

/// Go's server answers OPTIONS * itself, before any handler sees it.
fn server_options() -> Response {
    let mut response = Response::new(200);
    response.headers.set("Content-Length", "0");

    response
}

/// switchProtocolCopier: a side that ends cleanly closes its half and the other goes on; a side that fails ends both.
fn splice(client_in: TcpStream, buffered: &[u8], mut client_out: TcpStream, mut origin_in: TcpStream, pending: &[u8]) {
    let (Ok(mut origin_out), Ok(client_end), Ok(origin_end)) = (origin_in.try_clone(), client_out.try_clone(), origin_in.try_clone())
    else {
        return;
    };

    let buffered = buffered.to_vec();
    let upward = thread::spawn(move || {
        let mut client_in = client_in;
        let copied = origin_out.write_all(&buffered).and_then(|()| io::copy(&mut client_in, &mut origin_out));

        half_close(copied, &origin_out, [&client_in, &origin_out]);
    });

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
