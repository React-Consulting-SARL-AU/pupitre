use std::io::{ErrorKind, Read};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

pub const REACH_TIMEOUT: Duration = Duration::from_secs(6);

/// No banner line comes near this: a talkative service on the port is settled as not SSH.
const BANNER_LIMIT: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReachFailure {
    BadPort,
    Refused,
    Unreachable,
    Timeout,
    NotSsh,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressReach {
    Reached { ms: u64, software: String },
    Failed(ReachFailure),
}

fn banner_software(line: &str) -> Option<String> {
    let rest = line.strip_prefix("SSH-")?;
    let (version, software) = rest.split_once('-')?;
    let (major, minor) = version.split_once('.')?;
    let digits = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());

    if !(digits(major) && digits(minor)) {
        return None;
    }

    software.split_whitespace().next().map(str::to_owned)
}

fn failure_of(kind: ErrorKind) -> ReachFailure {
    match kind {
        ErrorKind::ConnectionRefused => ReachFailure::Refused,
        ErrorKind::TimedOut | ErrorKind::WouldBlock => ReachFailure::Timeout,
        _ => ReachFailure::Unreachable,
    }
}

/// An SSH server sends its banner first: reading it and hanging up needs no key and writes nothing.
pub fn reach_ssh(host: &str, port: u32, timeout: Duration) -> AddressReach {
    let Ok(port) = u16::try_from(port)
        .map_err(drop)
        .and_then(|port| if port == 0 { Err(()) } else { Ok(port) })
    else {
        return AddressReach::Failed(ReachFailure::BadPort);
    };

    let started = Instant::now();
    let Some(address) = (host, port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut addresses| addresses.next())
    else {
        return AddressReach::Failed(ReachFailure::Unreachable);
    };

    let mut stream = match TcpStream::connect_timeout(&address, timeout) {
        Ok(stream) => stream,
        Err(error) => return AddressReach::Failed(failure_of(error.kind())),
    };

    let mut read = Vec::new();
    let mut chunk = [0u8; 256];

    loop {
        let left = timeout.saturating_sub(started.elapsed());

        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            return AddressReach::Failed(ReachFailure::Timeout);
        }

        match stream.read(&mut chunk) {
            Ok(0) => return AddressReach::Failed(ReachFailure::NotSsh),
            Ok(count) => read.extend_from_slice(&chunk[..count]),
            Err(error) => return AddressReach::Failed(failure_of(error.kind())),
        }

        let text = String::from_utf8_lossy(&read);
        let first = text.split('\n').next().unwrap_or_default();

        if let Some(software) = banner_software(first.trim_end_matches('\r')) {
            return AddressReach::Reached {
                ms: started.elapsed().as_millis() as u64,
                software,
            };
        }

        // An SSH server never says anything else first: a complete line that is no banner settles it.
        if text.contains('\n') || read.len() > BANNER_LIMIT {
            return AddressReach::Failed(ReachFailure::NotSsh);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    fn speaking(said: &'static [u8]) -> u32 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|error| panic!("{error}"));
        let port = listener.local_addr().map_or(0, |address| address.port());

        thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let _ = stream.write_all(said);
                thread::sleep(Duration::from_millis(200));
            }
        });

        u32::from(port)
    }

    #[test]
    fn a_banner_names_the_software() {
        let port = speaking(b"SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13\r\n");

        assert!(matches!(
            reach_ssh("127.0.0.1", port, REACH_TIMEOUT),
            AddressReach::Reached { software, .. } if software == "OpenSSH_9.6p1"
        ));
    }

    #[test]
    fn another_service_or_a_silent_one_is_named() {
        let http = speaking(b"HTTP/1.1 400 Bad Request\r\n");
        let silent = speaking(b"");

        assert_eq!(
            reach_ssh("127.0.0.1", http, REACH_TIMEOUT),
            AddressReach::Failed(ReachFailure::NotSsh)
        );
        assert_eq!(
            reach_ssh("127.0.0.1", silent, Duration::from_millis(100)),
            AddressReach::Failed(ReachFailure::Timeout)
        );
    }

    // A freed port can be taken again by a test running beside this one, so refusal is read off the error kind.
    #[test]
    fn a_bad_port_or_a_closed_one_is_refused() {
        assert_eq!(
            reach_ssh("127.0.0.1", 0, REACH_TIMEOUT),
            AddressReach::Failed(ReachFailure::BadPort)
        );
        assert_eq!(
            reach_ssh("127.0.0.1", 70_000, REACH_TIMEOUT),
            AddressReach::Failed(ReachFailure::BadPort)
        );
        assert_eq!(
            failure_of(ErrorKind::ConnectionRefused),
            ReachFailure::Refused
        );
        assert_eq!(failure_of(ErrorKind::TimedOut), ReachFailure::Timeout);
        assert_eq!(
            failure_of(ErrorKind::HostUnreachable),
            ReachFailure::Unreachable
        );
    }
}
