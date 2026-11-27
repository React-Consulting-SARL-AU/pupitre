use std::io::{self, Read};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};

const REAP_EVERY: Duration = Duration::from_millis(50);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Out(String),
    Err(String),
    /// Always last, after both pipes have ended.
    Exit(Option<i32>),
}

pub struct Running {
    pub output: UnboundedReceiver<Output>,
    pub kill: Box<dyn FnMut()>,
}

/// Starts the local `rsync`, `scp` and `ssh` a transfer needs: the system's own, or a script in the tests.
pub trait Spawner {
    fn spawn(&self, command: &str, args: &[String]) -> io::Result<Running>;
}

pub struct System;

fn pipe(
    mut from: impl Read + Send + 'static,
    to: UnboundedSender<Output>,
    wrap: fn(String) -> Output,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut chunk = [0u8; 8192];

        while let Ok(read) = from.read(&mut chunk) {
            if read == 0
                || to
                    .unbounded_send(wrap(String::from_utf8_lossy(&chunk[..read]).into_owned()))
                    .is_err()
            {
                break;
            }
        }
    })
}

impl Spawner for System {
    fn spawn(&self, command: &str, args: &[String]) -> io::Result<Running> {
        let mut child = Command::new(command)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (sender, output) = unbounded();
        let readers = [
            child
                .stdout
                .take()
                .map(|out| pipe(out, sender.clone(), Output::Out)),
            child
                .stderr
                .take()
                .map(|err| pipe(err, sender.clone(), Output::Err)),
        ];
        let child: Arc<Mutex<Child>> = Arc::new(Mutex::new(child));
        let reaped = child.clone();

        thread::spawn(move || {
            let code = loop {
                match reaped
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .try_wait()
                {
                    Ok(Some(status)) => break status.code(),
                    Ok(None) => thread::sleep(REAP_EVERY),
                    Err(_) => break None,
                }
            };

            for reader in readers.into_iter().flatten() {
                let _ = reader.join();
            }

            let _ = sender.unbounded_send(Output::Exit(code));
        });

        Ok(Running {
            output,
            kill: Box::new(move || {
                let _ = child.lock().unwrap_or_else(PoisonError::into_inner).kill();
            }),
        })
    }
}

pub struct Ran {
    pub code: Option<i32>,
    pub stdout: String,
}

/// A short command to its end: what it printed and how it exited; nothing when it could not start.
pub async fn run(spawner: &dyn Spawner, command: &str, args: &[String]) -> Option<Ran> {
    let mut running = spawner.spawn(command, args).ok()?;
    let mut stdout = String::new();

    while let Some(output) = running.output.next().await {
        match output {
            Output::Out(text) => stdout.push_str(&text),
            Output::Err(_) => {}
            Output::Exit(code) => return Some(Ran { code, stdout }),
        }
    }

    None
}
