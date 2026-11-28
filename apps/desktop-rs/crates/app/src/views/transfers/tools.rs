//! The command lines of a transfer and what their output says, as `transfers-run.ts` wrote them.

use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use data::ssh_config::argument;
use data::transfers::{Direction, TransferKind};
use regex::Regex;

pub const SLOTS: usize = 2;
pub const MAX_ATTEMPTS: u64 = 5;
const FIRST_DELAY: Duration = Duration::from_secs(1);
const MAX_DELAY: Duration = Duration::from_secs(30);

/// rsync: socket I/O, protocol stream, timeout; ssh itself: 255.
const NETWORK_EXITS: [i32; 4] = [10, 12, 30, 255];

/// `--info=progress2`: the time is left while running, elapsed on the closing `xfr#` line; lines end on `\r`.
static PROGRESS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\d[\d,.]*)\s+(\d{1,3})%\s+(\d+(?:\.\d+)?)([kKMGT]?)B/s\s+(\d+):(\d{2}):(\d{2})")
        .unwrap_or_else(|error| panic!("{error}"))
});
static RSYNC_VERSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^rsync\s+version\s+(\d+)\.(\d+)").unwrap_or_else(|error| panic!("{error}"))
});
const MIN_RSYNC: (u64, u64) = (3, 1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub percent: u64,
    pub rate: u64,
    pub remaining: u64,
}

pub fn backoff(attempt: u64) -> Duration {
    let doubled = FIRST_DELAY.saturating_mul(1 << attempt.saturating_sub(1).min(16) as u32);

    doubled.min(MAX_DELAY)
}

pub fn is_network_exit(code: Option<i32>) -> bool {
    code.is_some_and(|code| NETWORK_EXITS.contains(&code))
}

pub fn parse_progress(text: &str) -> Option<Progress> {
    text.split(['\r', '\n']).rev().find_map(|segment| {
        let found = PROGRESS.captures(segment)?;
        let number = |at: usize| found.get(at).map_or("", |hit| hit.as_str());
        let unit = match number(4) {
            "k" | "K" => 1_000.,
            "M" => 1_000_000.,
            "G" => 1_000_000_000.,
            "T" => 1_000_000_000_000.,
            _ => 1.,
        };
        let seconds = |at: usize| number(at).parse::<u64>().unwrap_or(0);
        let time = seconds(5) * 3600 + seconds(6) * 60 + seconds(7);
        let closing = segment.contains("xfr#");

        Some(Progress {
            done: number(1)
                .chars()
                .filter(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .unwrap_or(0),
            percent: number(2).parse().unwrap_or(0),
            rate: (number(3).parse::<f64>().unwrap_or(0.) * unit).round() as u64,
            remaining: if closing { 0 } else { time },
        })
    })
}

/// rsync 3.1 or later: macOS's openrsync lacks `--info=progress2` and `--append-verify`.
pub fn capable_rsync(version: &str) -> bool {
    RSYNC_VERSION.captures(version).is_some_and(|found| {
        let part = |at: usize| {
            found
                .get(at)
                .and_then(|hit| hit.as_str().parse::<u64>().ok())
                .unwrap_or(0)
        };

        (part(1), part(2)) >= MIN_RSYNC
    })
}

pub struct Ends<'a> {
    pub direction: Direction,
    pub kind: TransferKind,
    pub local_path: &'a Path,
}

/// How a server is reached: the `ssh` the app runs (`Runtime::ssh`) and the arguments naming the server, the host last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reach {
    pub program: String,
    pub args: Vec<String>,
}

impl Reach {
    fn options(&self) -> &[String] {
        &self.args[..self.args.len().saturating_sub(1)]
    }

    fn host(&self) -> &str {
        self.args.last().map_or("", String::as_str)
    }
}

fn shell_of(reach: &Reach) -> String {
    std::iter::once(argument(&reach.program))
        .chain(reach.options().iter().map(|one| argument(one)))
        .collect::<Vec<_>>()
        .join(" ")
}

fn dirname(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) => "/",
        Some(at) => &path[..at],
        None => ".",
    }
}

pub fn rsync_args(ends: &Ends, reach: &Reach, remote_absolute: &str) -> Vec<String> {
    let suffix = if ends.kind == TransferKind::Dir {
        "/"
    } else {
        ""
    };
    let local = ends.local_path.display().to_string();
    let remote = format!("{}:{remote_absolute}", reach.host());
    let (source, destination) = match ends.direction {
        Direction::Upload => (format!("{local}{suffix}"), remote),
        Direction::Download => (format!("{remote}{suffix}"), local),
    };

    let mut args: Vec<String> = [
        "-e".to_owned(),
        shell_of(reach),
        "--partial".to_owned(),
        "--append-verify".to_owned(),
        "--info=progress2".to_owned(),
        "--no-inc-recursive".to_owned(),
    ]
    .into();

    if ends.kind == TransferKind::Dir {
        args.push("-r".to_owned());
    }

    args.extend([source, destination]);
    args
}

/// A folder targets its parent: `scp -r` creates it there by name, existing or not; `-S` runs the app's `ssh`.
pub fn scp_args(ends: &Ends, reach: &Reach, remote_absolute: &str) -> Vec<String> {
    let folder = ends.kind == TransferKind::Dir;
    let host = reach.host();
    let local = ends.local_path.display().to_string();
    let remote_target = if folder {
        format!("{host}:{}", dirname(remote_absolute))
    } else {
        format!("{host}:{remote_absolute}")
    };
    let local_target = if folder {
        dirname(&local).to_owned()
    } else {
        local.clone()
    };
    let (source, destination) = match ends.direction {
        Direction::Upload => (local, remote_target),
        Direction::Download => (format!("{host}:{remote_absolute}"), local_target),
    };

    let mut args = vec!["-S".to_owned(), reach.program.clone()];

    args.extend(reach.options().iter().cloned());

    if folder {
        args.push("-r".to_owned());
    }

    args.extend([source, destination]);
    args
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const CONFIG: &str = "/Users/jean/Library/Application Support/Pupitre/ssh/config";
    const DUMP: &str = "/Users/jean/Downloads/shop.sql";
    const SSH: &str = "/opt/homebrew/bin/ssh";

    fn ssh() -> Reach {
        Reach {
            program: SSH.to_owned(),
            args: vec![
                "-F".to_owned(),
                CONFIG.to_owned(),
                "pupitre-srv-1".to_owned(),
            ],
        }
    }

    fn ends(
        direction: Direction,
        kind: TransferKind,
        local: &str,
    ) -> (Direction, TransferKind, PathBuf) {
        (direction, kind, PathBuf::from(local))
    }

    fn args(
        build: fn(&Ends, &Reach, &str) -> Vec<String>,
        (direction, kind, local): (Direction, TransferKind, PathBuf),
        ssh: &Reach,
        remote: &str,
    ) -> Vec<String> {
        build(
            &Ends {
                direction,
                kind,
                local_path: &local,
            },
            ssh,
            remote,
        )
    }

    #[test]
    fn rsync_cites_the_app_configuration_and_resumes_the_partial_file() {
        assert_eq!(
            args(
                rsync_args,
                ends(Direction::Upload, TransferKind::File, DUMP),
                &ssh(),
                "/home/dev/dumps/shop.sql"
            ),
            [
                "-e",
                &format!("{SSH} -F \"{CONFIG}\""),
                "--partial",
                "--append-verify",
                "--info=progress2",
                "--no-inc-recursive",
                DUMP,
                "pupitre-srv-1:/home/dev/dumps/shop.sql",
            ]
        );
    }

    #[test]
    fn rsync_descends_into_a_folder_and_copies_its_contents() {
        let args = args(
            rsync_args,
            ends(Direction::Download, TransferKind::Dir, "/Users/jean/site"),
            &ssh(),
            "/home/dev/projects/site",
        );

        assert_eq!(
            args[args.len() - 3..],
            [
                "-r",
                "pupitre-srv-1:/home/dev/projects/site/",
                "/Users/jean/site"
            ]
        );
    }

    #[test]
    fn a_system_host_goes_without_its_configuration() {
        let args = args(
            rsync_args,
            ends(Direction::Upload, TransferKind::File, DUMP),
            &Reach {
                program: "ssh".to_owned(),
                args: vec!["my-host".to_owned()],
            },
            "/home/dev/shop.sql",
        );

        assert_eq!(args[1], "ssh");
        assert_eq!(
            args.last().map(String::as_str),
            Some("my-host:/home/dev/shop.sql")
        );
    }

    #[test]
    fn scp_passes_the_same_configuration_without_resuming() {
        assert_eq!(
            args(
                scp_args,
                ends(Direction::Download, TransferKind::File, DUMP),
                &ssh(),
                "/home/dev/dumps/shop.sql"
            ),
            [
                "-S",
                SSH,
                "-F",
                CONFIG,
                "pupitre-srv-1:/home/dev/dumps/shop.sql",
                DUMP
            ]
        );
    }

    #[test]
    fn scp_drops_a_folder_into_its_parent() {
        assert_eq!(
            args(
                scp_args,
                ends(Direction::Upload, TransferKind::Dir, "/Users/jean/site"),
                &ssh(),
                "/home/dev/projects/site"
            ),
            [
                "-S",
                SSH,
                "-F",
                CONFIG,
                "-r",
                "/Users/jean/site",
                "pupitre-srv-1:/home/dev/projects"
            ]
        );
    }

    #[test]
    fn progress_reads_bytes_percentage_rate_and_time_left() {
        assert_eq!(
            parse_progress("     104,857,600  52%   12.34MB/s    0:00:07  "),
            Some(Progress {
                done: 104_857_600,
                percent: 52,
                rate: 12_340_000,
                remaining: 7
            })
        );
    }

    #[test]
    fn progress_takes_the_last_line_of_a_chunk() {
        let chunk = "\r      1,048,576   0%  512.00kB/s    0:06:30  \r     52,428,800  26%    8.00MB/s    0:00:18  ";

        assert_eq!(
            parse_progress(chunk),
            Some(Progress {
                done: 52_428_800,
                percent: 26,
                rate: 8_000_000,
                remaining: 18
            })
        );
    }

    #[test]
    fn the_closing_line_reads_as_complete() {
        assert_eq!(
            parse_progress("    200,000,000 100%   40.12MB/s    0:00:04 (xfr#1, to-chk=0/1)\n"),
            Some(Progress {
                done: 200_000_000,
                percent: 100,
                rate: 40_120_000,
                remaining: 0
            })
        );
        assert_eq!(parse_progress("sending incremental file list\n"), None);
    }

    #[test]
    fn rsync_three_one_or_later_but_not_openrsync() {
        assert!(capable_rsync("rsync  version 3.4.1  protocol version 32"));
        assert!(!capable_rsync("rsync  version 3.0.9  protocol version 30"));
        assert!(!capable_rsync("openrsync: protocol version 29"));
    }

    #[test]
    fn the_wait_doubles_and_caps_out() {
        let waits: Vec<u64> = (1..=7)
            .map(|attempt| backoff(attempt).as_millis() as u64)
            .collect();

        assert_eq!(waits, [1000, 2000, 4000, 8000, 16_000, 30_000, 30_000]);
        assert!(is_network_exit(Some(255)));
        assert!(!is_network_exit(Some(23)));
        assert!(!is_network_exit(None));
    }
}
