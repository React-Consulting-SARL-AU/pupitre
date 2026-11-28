use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

pub const OUTPUT_LIMIT: usize = 256 * 1024;

const WAIT_POLL: Duration = Duration::from_millis(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshRun {
    Exited {
        code: Option<i32>,
        stdout: String,
        stderr: String,
    },
    Timeout {
        stdout: String,
        stderr: String,
    },
    Failed {
        message: String,
    },
}

/// One run of `ssh`: stdin is written once and closed, the input is never logged.
pub struct SshCommand<'a> {
    pub program: &'a Path,
    pub args: Vec<String>,
    pub stdin: Vec<u8>,
    pub env: Vec<(String, String)>,
    pub timeout: Duration,
    /// The log names the run by this.
    pub scope: &'a str,
}

/// The last line of what `ssh` complained about, which is the one that names it.
pub fn last_line(stderr: &str) -> String {
    stderr
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned()
}

type Held = Arc<Mutex<Vec<u8>>>;

/// A flood never fills the app, and the lines that say how ssh ended come last anyway.
fn read_tail(mut source: impl Read + Send + 'static) -> (Held, thread::JoinHandle<()>) {
    let held: Held = Arc::default();
    let kept = held.clone();
    let reader = thread::spawn(move || {
        let mut chunk = [0u8; 8192];

        while let Ok(read) = source.read(&mut chunk) {
            if read == 0 {
                break;
            }

            let mut held = kept.lock().unwrap_or_else(PoisonError::into_inner);
            held.extend_from_slice(&chunk[..read]);

            if held.len() > OUTPUT_LIMIT {
                let excess = held.len() - OUTPUT_LIMIT;
                held.drain(..excess);
            }
        }
    });

    (held, reader)
}

fn text_of(held: &Held) -> String {
    String::from_utf8_lossy(&held.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
}

pub fn run_ssh(command: SshCommand<'_>) -> SshRun {
    log::debug!("{} ssh {:?}", command.scope, command.args);

    let spawned = Command::new(command.program)
        .args(&command.args)
        .envs(command.env.iter().map(|(key, value)| (key, value)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            return SshRun::Failed {
                message: error.to_string(),
            };
        }
    };

    let mut stdin = child.stdin.take();
    let input = command.stdin;
    let writer = thread::spawn(move || {
        if let Some(stdin) = stdin.as_mut() {
            let _ = stdin.write_all(&input);
        }
    });
    let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();

        return SshRun::Failed {
            message: "ssh started without its pipes".to_owned(),
        };
    };
    let (stdout, out_reader) = read_tail(out);
    let (stderr, err_reader) = read_tail(err);

    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            // What a killed ssh's leftover children still hold is not waited for.
            Ok(None) if started.elapsed() >= command.timeout => {
                let _ = child.kill();
                let _ = child.wait();

                return SshRun::Timeout {
                    stdout: text_of(&stdout),
                    stderr: text_of(&stderr),
                };
            }
            Ok(None) => thread::sleep(WAIT_POLL),
            Err(error) => {
                return SshRun::Failed {
                    message: error.to_string(),
                };
            }
        }
    };

    let _ = writer.join();
    let _ = out_reader.join();
    let _ = err_reader.join();
    let run = SshRun::Exited {
        code: status.code(),
        stdout: text_of(&stdout),
        stderr: text_of(&stderr),
    };

    if let SshRun::Exited { code, stderr, .. } = &run {
        log::debug!("{} ssh done {code:?} {}", command.scope, last_line(stderr));
    }

    run
}

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A stand-in for `ssh` that ignores its arguments and runs `body` with the input on stdin.
    pub(crate) fn fake_ssh(folder: &Path, name: &str, body: &str) -> PathBuf {
        let path = folder.join(name);

        std::fs::write(&path, format!("#!/bin/sh\n{body}\n"))
            .unwrap_or_else(|error| panic!("{error}"));
        Command::new("chmod")
            .args(["+x", &path.display().to_string()])
            .status()
            .unwrap_or_else(|error| panic!("{error}"));

        path
    }

    fn run(program: &Path, stdin: &[u8], timeout: Duration) -> SshRun {
        run_ssh(SshCommand {
            program,
            args: vec!["host".to_owned()],
            stdin: stdin.to_vec(),
            env: vec![("PUPITRE_TEST".to_owned(), "set".to_owned())],
            timeout,
            scope: "test",
        })
    }

    #[test]
    fn the_input_rides_stdin_and_both_outputs_come_back() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let ssh = fake_ssh(
            folder.path(),
            "ssh",
            "cat; echo \"$PUPITRE_TEST\" >&2; exit 3",
        );

        assert_eq!(
            run(&ssh, b"hello\n", Duration::from_secs(5)),
            SshRun::Exited {
                code: Some(3),
                stdout: "hello\n".to_owned(),
                stderr: "set\n".to_owned()
            }
        );
    }

    #[test]
    fn a_slow_run_is_cut_and_a_missing_program_fails() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let slow = fake_ssh(folder.path(), "ssh", "echo started; sleep 5");

        assert!(matches!(
            run(&slow, b"", Duration::from_millis(200)),
            SshRun::Timeout { .. }
        ));
        assert!(matches!(
            run(&folder.path().join("absent"), b"", Duration::from_secs(1)),
            SshRun::Failed { .. }
        ));
    }

    #[test]
    fn a_flood_keeps_only_its_tail() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let flood = fake_ssh(
            folder.path(),
            "ssh",
            "head -c 600000 /dev/zero | tr '\\0' a; echo end",
        );

        let SshRun::Exited { stdout, .. } = run(&flood, b"", Duration::from_secs(10)) else {
            panic!("the flood did not exit");
        };

        assert_eq!(stdout.len(), OUTPUT_LIMIT);
        assert!(stdout.ends_with("end\n"));
        assert_eq!(last_line("one\n\n  two  \n\n"), "two");
    }
}
