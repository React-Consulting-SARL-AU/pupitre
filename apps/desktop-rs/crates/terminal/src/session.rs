use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use agent_client::{Launcher, Purpose, Refusal, Spawned, SshLauncher, SshTarget};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};

use crate::attach::{Attach, AttachEvent, AttachRequest};
use crate::timing::{self, Step};

const KILL_AFTER: Duration = Duration::from_millis(1500);
const READ_CHUNK: usize = 64 * 1024;

/// Starts the remote command on a server; tests and `--demo` answer it with a fake tmux.
pub trait TmuxLauncher: Send + Sync {
    fn launch(&self, server: &str, remote: &str) -> Result<Spawned, Refusal>;
}

type Target = dyn Fn(&str) -> Option<Vec<String>> + Send + Sync;

/// `ssh -T` with no terminal of its own: tmux's control mode is plain lines both ways.
pub struct SshTmuxLauncher {
    program: PathBuf,
    target: Arc<Target>,
}

impl SshTmuxLauncher {
    /// `target` gives the ssh arguments that reach a server, its host included; an unknown server is refused.
    pub fn new(
        program: impl Into<PathBuf>,
        target: impl Fn(&str) -> Option<Vec<String>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            program: program.into(),
            target: Arc::new(target),
        }
    }
}

impl TmuxLauncher for SshTmuxLauncher {
    fn launch(&self, server: &str, remote: &str) -> Result<Spawned, Refusal> {
        let mut args = vec!["-T".to_owned()];

        args.extend((self.target)(server).ok_or(Refusal::UnknownServer)?);

        let target = SshTarget {
            args,
            remote: remote.to_owned(),
        };
        let launcher = SshLauncher::new(self.program.clone(), move |_, _| Some(target.clone()));

        launcher.launch(server, Purpose::Work)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    /// `replay` marks the screen redrawn at the attach, which the program did not just write.
    Data {
        bytes: Vec<u8>,
        replay: bool,
    },
    Copied {
        text: String,
    },
    /// `clean` when tmux said `%exit`: its program ended; otherwise the link to the server broke.
    Exit {
        clean: bool,
    },
}

type Stdin = Arc<Mutex<Option<Box<dyn Write + Send>>>>;

/// One terminal tab's tmux client: the program's bytes come out of the receiver, keys go in through `write`.
pub struct TerminalSession {
    attach: Arc<Mutex<Attach>>,
    stdin: Stdin,
    kill: Arc<Mutex<Box<dyn FnMut() + Send>>>,
}

fn locked<T: ?Sized>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn flush(attach: &Mutex<Attach>, stdin: &Stdin) {
    let outbox = locked(attach).take_outbox();

    if outbox.is_empty() {
        return;
    }

    let mut stdin = locked(stdin);
    let failed = stdin
        .as_mut()
        .is_some_and(|pipe| pipe.write_all(&outbox).and_then(|()| pipe.flush()).is_err());

    if failed {
        *stdin = None;
    }
}

fn pump(mut from: Box<dyn Read + Send>, mut each: impl FnMut(&[u8])) {
    let mut buffer = vec![0; READ_CHUNK];

    loop {
        match from.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => each(&buffer[..read]),
        }
    }
}

/// Passes the program's bytes on; true when tmux said it is leaving.
fn sent(events: &UnboundedSender<SessionEvent>, event: AttachEvent) -> bool {
    match event {
        AttachEvent::Data { bytes, replay } => {
            events
                .unbounded_send(SessionEvent::Data { bytes, replay })
                .ok();

            false
        }
        AttachEvent::Copied { text } => {
            events.unbounded_send(SessionEvent::Copied { text }).ok();

            false
        }
        AttachEvent::Exit => true,
    }
}

impl TerminalSession {
    pub fn open(
        launcher: &dyn TmuxLauncher,
        server: &str,
        request: &AttachRequest,
    ) -> Result<(Self, UnboundedReceiver<SessionEvent>), Refusal> {
        let attach = Attach::new(request);
        let Spawned {
            stdin,
            stdout,
            stderr,
            kill,
            reap,
        } = launcher.launch(server, attach.command_line())?;
        let attach = Arc::new(Mutex::new(attach));
        let stdin: Stdin = Arc::new(Mutex::new(Some(stdin)));
        let (events, receiver) = unbounded();

        flush(&attach, &stdin);

        {
            let attach = attach.clone();
            let stdin = stdin.clone();
            let events = events.clone();
            let label = format!("{server}:{}", request.tmux);

            thread::spawn(move || {
                let mut clean = false;

                pump(stdout, |chunk| {
                    timing::mark(Step::Read, &label, chunk.len());

                    let received = locked(&attach).receive_at(chunk, Instant::now());

                    for event in received {
                        clean |= sent(&events, event);
                    }

                    flush(&attach, &stdin);
                });

                locked(&attach).end();
                *locked(&stdin) = None;
                reap();
                events.unbounded_send(SessionEvent::Exit { clean }).ok();
            });
        }

        {
            let attach = attach.clone();

            thread::spawn(move || {
                pump(stderr, |chunk| {
                    let event = locked(&attach).stderr(chunk);

                    sent(&events, event);
                });
            });
        }

        Ok((
            Self {
                attach,
                stdin,
                kill: Arc::new(Mutex::new(kill)),
            },
            receiver,
        ))
    }

    pub fn write(&self, data: &[u8]) {
        locked(&self.attach).write(data);
        flush(&self.attach, &self.stdin);
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        if cols < 2 || rows < 2 {
            return;
        }

        locked(&self.attach).resize(cols, rows);
        flush(&self.attach, &self.stdin);
    }

    /// tmux's own scrollback too, or the next attach would bring the cleared lines back.
    pub fn clear_history(&self) {
        locked(&self.attach).clear_history();
        flush(&self.attach, &self.stdin);
    }

    /// Lets go of the pipe: tmux detaches this client and keeps the session; the process goes if it lingers.
    pub fn close(&self) {
        locked(&self.attach).end();
        *locked(&self.stdin) = None;

        let kill = self.kill.clone();

        thread::spawn(move || {
            thread::sleep(KILL_AFTER);
            (locked(&kill))();
        });
    }
}

#[cfg(test)]
mod tests {
    use futures::StreamExt;
    use futures::executor::block_on;

    use super::*;
    use crate::fake::FakeLauncher;
    use crate::screen::{Screen, Size};

    fn request() -> AttachRequest {
        AttachRequest {
            tmux: "new-session -A -s shell-atelier-t1".into(),
            cols: 60,
            rows: 6,
            history: 1000,
            transient: false,
        }
    }

    fn until(
        receiver: &mut UnboundedReceiver<SessionEvent>,
        screen: &mut Screen,
        done: impl Fn(&Screen) -> bool,
    ) -> Vec<SessionEvent> {
        let mut seen = Vec::new();

        while !done(screen) {
            let Some(event) = block_on(receiver.next()) else {
                break;
            };

            if let SessionEvent::Data { bytes, .. } = &event {
                screen.feed(bytes);
            }

            seen.push(event);
        }

        seen
    }

    #[test]
    fn attaches_through_the_launcher_and_runs_what_is_typed() {
        let launcher = FakeLauncher::default();
        let (session, mut receiver) =
            TerminalSession::open(&launcher, "demo", &request()).expect("a session");
        let mut screen = Screen::new(Size { cols: 60, rows: 6 });
        let first = until(&mut receiver, &mut screen, |screen| {
            screen.row_text(0).starts_with("dev@demo")
        });

        assert!(matches!(
            first.first(),
            Some(SessionEvent::Data { replay: true, .. })
        ));
        assert_eq!(
            launcher.launched(),
            ["demo: tmux -u -C new-session -x 60 -y 6 -A -s shell-atelier-t1"]
        );

        session.write(b"pwd\r");
        until(&mut receiver, &mut screen, |screen| {
            screen.row_text(1) == "/home/dev/projects/atelier"
        });

        session.close();

        let rest = until(&mut receiver, &mut screen, |_| false);

        assert_eq!(rest.last(), Some(&SessionEvent::Exit { clean: true }));
    }

    #[test]
    fn refuses_a_server_the_launcher_cannot_reach() {
        let launcher = FakeLauncher::default();

        assert!(matches!(
            TerminalSession::open(&launcher, "nowhere", &request()),
            Err(Refusal::UnknownServer)
        ));
    }

    #[test]
    fn builds_ssh_without_a_terminal_around_the_tmux_line() {
        let launcher = SshTmuxLauncher::new("/nonexistent/ssh", |server| {
            (server == "box")
                .then(|| vec!["-F".to_owned(), "/tmp/config".to_owned(), "box".to_owned()])
        });

        assert!(matches!(
            launcher.launch("other", "tmux -u -C"),
            Err(Refusal::UnknownServer)
        ));
        assert!(matches!(
            launcher.launch("box", "tmux -u -C"),
            Err(Refusal::Dropped { .. })
        ));
    }
}
