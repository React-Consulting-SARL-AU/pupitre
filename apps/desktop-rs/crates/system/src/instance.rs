use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{ListenerOptions, Name};

use crate::deep_link::deep_link_argument;

const LONGEST_MESSAGE: u64 = 64 * 1024;

/// What a second launch hands the first: the window comes forward, then the link opens if there is one.
#[derive(Debug, PartialEq, Eq)]
pub struct Arrival {
    pub link: Option<String>,
}

pub fn arrival_of(argv: &[String]) -> Arrival {
    Arrival {
        link: deep_link_argument(argv).map(str::to_owned),
    }
}

pub enum InstanceLock {
    Primary(Primary),
    Forwarded,
}

pub struct Primary {
    listener: LocalSocketListener,
}

/// A Unix-domain socket at `place` on macOS and Linux; on Windows a named pipe named after `place`.
#[cfg(unix)]
fn name_of(place: &Path) -> io::Result<Name<'static>> {
    use interprocess::local_socket::GenericFilePath;

    place
        .to_path_buf()
        .into_os_string()
        .to_fs_name::<GenericFilePath>()
}

#[cfg(windows)]
fn name_of(place: &Path) -> io::Result<Name<'static>> {
    use interprocess::local_socket::GenericNamespaced;

    pipe_name(place).to_ns_name::<GenericNamespaced>()
}

/// Pipe names take any character but a backslash: the data folder's path keeps two data folders apart.
#[cfg_attr(not(windows), allow(dead_code))]
fn pipe_name(place: &Path) -> String {
    let flat: String = place
        .to_string_lossy()
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':') {
                '-'
            } else {
                c
            }
        })
        .collect();

    format!("pupitre-{flat}")
}

fn forward(name: &Name<'_>, argv: &[String]) -> io::Result<()> {
    let mut stream = LocalSocketStream::connect(name.borrow())?;
    let message = serde_json::to_vec(argv).map_err(io::Error::other)?;

    stream.write_all(&message)
}

#[cfg(unix)]
fn clear_stale(place: &Path) -> io::Result<()> {
    match std::fs::remove_file(place) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(windows)]
fn clear_stale(_: &Path) -> io::Result<()> {
    Ok(())
}

impl InstanceLock {
    /// `place` is in the app's own data folder, so two users or two data folders never meet.
    pub fn claim(place: impl Into<PathBuf>, argv: &[String]) -> io::Result<Self> {
        let place = place.into();
        let name = name_of(&place)?;

        if forward(&name, argv).is_ok() {
            return Ok(Self::Forwarded);
        }

        clear_stale(&place)?;

        match ListenerOptions::new().name(name.borrow()).create_sync() {
            Ok(listener) => Ok(Self::Primary(Primary { listener })),
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
                forward(&name, argv)?;
                Ok(Self::Forwarded)
            }
            Err(error) => Err(error),
        }
    }
}

impl Primary {
    pub fn next(&self) -> io::Result<Arrival> {
        let stream = self.listener.accept()?;
        let mut raw = Vec::new();

        stream.take(LONGEST_MESSAGE).read_to_end(&mut raw)?;

        let argv: Vec<String> = serde_json::from_slice(&raw).unwrap_or_default();

        Ok(arrival_of(&argv))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(link: &str) -> Vec<String> {
        vec!["pupitre".to_owned(), link.to_owned()]
    }

    #[test]
    fn the_second_launch_forwards_its_link_to_the_first() {
        let folder = tempfile::tempdir().expect("tempdir");
        let socket = folder.path().join("instance.sock");

        let Ok(InstanceLock::Primary(primary)) = InstanceLock::claim(&socket, &argv("--x")) else {
            panic!("the first launch should be primary");
        };

        let second = InstanceLock::claim(&socket, &argv("pupitre://server/srv_1"));

        assert!(matches!(second, Ok(InstanceLock::Forwarded)));
        assert_eq!(
            primary.next().ok(),
            Some(Arrival {
                link: Some("pupitre://server/srv_1".into())
            })
        );
    }

    #[test]
    fn a_stale_socket_from_a_crash_is_taken_over() {
        let folder = tempfile::tempdir().expect("tempdir");
        let socket = folder.path().join("instance.sock");

        std::fs::write(&socket, b"").expect("stale");

        assert!(matches!(
            InstanceLock::claim(&socket, &[]),
            Ok(InstanceLock::Primary(_))
        ));
    }

    #[test]
    fn the_socket_goes_away_with_the_primary() {
        let folder = tempfile::tempdir().expect("tempdir");
        let socket = folder.path().join("instance.sock");

        let lock = InstanceLock::claim(&socket, &[]).expect("claim");
        drop(lock);

        assert!(!socket.exists());
    }

    #[test]
    fn a_launch_without_a_link_only_comes_forward() {
        assert_eq!(arrival_of(&argv("--hidden")), Arrival { link: None });
    }

    #[test]
    fn pipe_names_carry_no_backslash() {
        assert_eq!(
            pipe_name(Path::new("C:\\Users\\me\\AppData\\Roaming\\Pupitre")),
            "pupitre-C--Users-me-AppData-Roaming-Pupitre"
        );
    }
}
