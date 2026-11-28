use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

const RETRY_FIRST: Duration = Duration::from_secs(2);
const RETRY_MAX: Duration = Duration::from_secs(60);
// A connection that held this long dropped for a reason of its own: the next try starts short again.
const STABLE: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq, Eq)]
pub enum ForwardRefusal {
    PortRange,
    PortTaken(u16),
    NoPort,
}

pub trait LocalPorts {
    fn free(&self, port: u16) -> bool;

    fn borrow(&self) -> Option<u16>;

    fn recall(&self, server_id: &str, remote_port: u16) -> Option<u16>;
}

#[derive(Default)]
pub struct ForwardOptions {
    /// Imposed: a sign-in that calls back `localhost:54545` only works on 54545.
    pub local_port: Option<u16>,
    /// The server's own number when it is free here: an app pointed at `localhost:8081` reaches the server unchanged.
    pub prefer_remote: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct LocalPort {
    pub port: u16,
    pub moved_from: Option<u16>,
}

pub fn remote_port(raw: i64) -> Result<u16, ForwardRefusal> {
    u16::try_from(raw)
        .ok()
        .filter(|port| *port > 0)
        .ok_or(ForwardRefusal::PortRange)
}

pub fn local_port_for(
    server_id: &str,
    remote: u16,
    options: &ForwardOptions,
    ports: &dyn LocalPorts,
) -> Result<LocalPort, ForwardRefusal> {
    if let Some(port) = options.local_port {
        return if ports.free(port) {
            Ok(LocalPort {
                port,
                moved_from: None,
            })
        } else {
            Err(ForwardRefusal::PortTaken(port))
        };
    }

    if options.prefer_remote && ports.free(remote) {
        return Ok(LocalPort {
            port: remote,
            moved_from: None,
        });
    }

    let recalled = ports.recall(server_id, remote);

    if let Some(port) = recalled.filter(|port| ports.free(*port)) {
        return Ok(LocalPort {
            port,
            moved_from: None,
        });
    }

    let port = ports.borrow().ok_or(ForwardRefusal::NoPort)?;

    Ok(LocalPort {
        port,
        moved_from: recalled,
    })
}

/// Through the connection master a forward would live in the master, and survive the kill.
pub fn ssh_forward_args(local: u16, remote: u16, server: &[String]) -> Vec<String> {
    let mut args: Vec<String> = [
        "-o",
        "BatchMode=yes",
        "-o",
        "ExitOnForwardFailure=yes",
        "-o",
        "ControlMaster=no",
        "-o",
        "ControlPath=none",
        "-N",
        "-L",
    ]
    .map(str::to_owned)
    .to_vec();

    args.push(format!("{local}:127.0.0.1:{remote}"));
    args.extend_from_slice(server);

    args
}

/// A kept forward's `ssh` exited after `lived`: how many failures in a row now, and how long to wait.
pub fn next_retry(failures: u32, lived: Duration) -> (u32, Duration) {
    let failures = if lived >= STABLE { 0 } else { failures + 1 };
    let doubled = RETRY_FIRST.saturating_mul(1 << failures.saturating_sub(1).min(16));

    (failures, doubled.min(RETRY_MAX))
}

const LOOPBACK: Ipv4Addr = Ipv4Addr::LOCALHOST;

/// `ssh -L` binds the loopback only, so a port is free when the loopback takes it.
pub fn port_bindable(port: u16) -> bool {
    TcpListener::bind((LOOPBACK, port)).is_ok()
}

/// A port the system hands out now, released at once for `ssh` to take.
pub fn borrowed_port() -> Option<u16> {
    TcpListener::bind((LOOPBACK, 0))
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .ok()
}

/// `ssh -L` listens only after it authenticated: a browser sent there too early gets its own error page.
pub fn port_listening(port: u16, timeout: Duration) -> bool {
    TcpStream::connect_timeout(&SocketAddr::from((LOOPBACK, port)), timeout).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ports {
        taken: Vec<u16>,
        recalled: Option<u16>,
        borrowed: Option<u16>,
    }

    impl LocalPorts for Ports {
        fn free(&self, port: u16) -> bool {
            !self.taken.contains(&port)
        }

        fn borrow(&self) -> Option<u16> {
            self.borrowed
        }

        fn recall(&self, _: &str, _: u16) -> Option<u16> {
            self.recalled
        }
    }

    fn ports(taken: &[u16], recalled: Option<u16>) -> Ports {
        Ports {
            taken: taken.to_vec(),
            recalled,
            borrowed: Some(50_000),
        }
    }

    fn choose(options: ForwardOptions, ports: &Ports) -> Result<LocalPort, ForwardRefusal> {
        local_port_for("srv_1", 8081, &options, ports)
    }

    #[test]
    fn an_imposed_port_is_used_or_refused() {
        let imposed = || ForwardOptions {
            local_port: Some(54545),
            ..ForwardOptions::default()
        };

        assert_eq!(
            choose(imposed(), &ports(&[], None)).map(|p| p.port),
            Ok(54545)
        );
        assert_eq!(
            choose(imposed(), &ports(&[54545], None)),
            Err(ForwardRefusal::PortTaken(54545))
        );
    }

    #[test]
    fn the_remote_number_is_preferred_when_free() {
        let prefer = || ForwardOptions {
            prefer_remote: true,
            ..ForwardOptions::default()
        };

        assert_eq!(
            choose(prefer(), &ports(&[], None)).map(|p| p.port),
            Ok(8081)
        );
        assert_eq!(
            choose(prefer(), &ports(&[8081], None)).map(|p| p.port),
            Ok(50_000)
        );
    }

    #[test]
    fn last_times_port_is_reused_or_the_move_is_said() {
        assert_eq!(
            choose(ForwardOptions::default(), &ports(&[], Some(40_000))),
            Ok(LocalPort {
                port: 40_000,
                moved_from: None
            })
        );
        assert_eq!(
            choose(ForwardOptions::default(), &ports(&[40_000], Some(40_000))),
            Ok(LocalPort {
                port: 50_000,
                moved_from: Some(40_000)
            })
        );
    }

    #[test]
    fn no_free_port_is_refused() {
        let none = Ports {
            borrowed: None,
            ..ports(&[], None)
        };

        assert_eq!(
            choose(ForwardOptions::default(), &none),
            Err(ForwardRefusal::NoPort)
        );
    }

    #[test]
    fn remote_ports_are_bounded() {
        assert_eq!(remote_port(8081), Ok(8081));
        assert_eq!(remote_port(0), Err(ForwardRefusal::PortRange));
        assert_eq!(remote_port(65_536), Err(ForwardRefusal::PortRange));
        assert_eq!(remote_port(-1), Err(ForwardRefusal::PortRange));
    }

    #[test]
    fn ssh_never_shares_the_master_and_fails_on_a_taken_port() {
        let args = ssh_forward_args(50_000, 8081, &["-F".into(), "/cfg".into(), "srv".into()]);

        assert_eq!(
            args.join(" "),
            "-o BatchMode=yes -o ExitOnForwardFailure=yes -o ControlMaster=no -o ControlPath=none -N -L 50000:127.0.0.1:8081 -F /cfg srv"
        );
    }

    #[test]
    fn retries_double_up_to_a_minute_and_reset_after_a_stable_spell() {
        let quick = Duration::from_secs(1);

        assert_eq!(next_retry(0, quick), (1, Duration::from_secs(2)));
        assert_eq!(next_retry(1, quick), (2, Duration::from_secs(4)));
        assert_eq!(next_retry(4, quick), (5, Duration::from_secs(32)));
        assert_eq!(next_retry(5, quick), (6, Duration::from_secs(60)));
        assert_eq!(next_retry(40, quick), (41, Duration::from_secs(60)));
        assert_eq!(
            next_retry(9, Duration::from_secs(30)),
            (0, Duration::from_secs(2))
        );
    }

    // A released port can be taken at once by a parallel test, so only held ports and port 0 are asserted.
    fn held_port() -> (TcpListener, u16) {
        let held = TcpListener::bind((LOOPBACK, 0)).expect("bind");
        let port = held.local_addr().expect("address").port();

        (held, port)
    }

    #[test]
    fn a_taken_port_is_not_bindable() {
        let (_held, port) = held_port();

        assert!(!port_bindable(port));
        assert!(borrowed_port().is_some_and(|borrowed| borrowed > 0 && borrowed != port));
    }

    #[test]
    fn a_listener_answers_and_port_zero_never_does() {
        let (_held, port) = held_port();

        assert!(port_listening(port, Duration::from_secs(5)));
        assert!(!port_listening(0, Duration::from_secs(5)));
    }
}
