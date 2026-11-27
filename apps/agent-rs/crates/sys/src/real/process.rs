use std::ffi::CString;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::process::{ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gocompat::context::Context as Channel;

use super::account;
use super::path::{is_abs, join};
use super::root::{c_name, is_errno};
use crate::error::Sentinel;
use crate::trusted::open_regular;
use crate::{Command, DEFAULT_TIMEOUT, Error, ExitError, Output, Result};

/// The whole process group is killed, so no orphan holds the pipes open past this grace.
const KILL_GRACE: Duration = Duration::from_secs(2);
/// How often a running command looks at its context, which has no descriptor to wait on.
const TICK: Duration = Duration::from_millis(50);
const MAX_LINE: usize = 1024 * 1024;
const CHUNK: usize = 64 * 1024;

pub(crate) fn run(cmd: Command) -> Result<Output> {
    let output = cmd.output;
    let mut child = Prepared::of(Command { output: None, ..cmd })?.start()?;

    let mut sink = match output {
        Some(writer) => Sink::Forward(writer),
        None => Sink::Capture(Vec::new()),
    };

    let mut pumped = child.pump(&mut sink, false);
    let out = Output {
        stdout: match sink {
            Sink::Capture(bytes) => gocompat::utf8::lossy_string(bytes),
            _ => String::new(),
        },
        stderr: gocompat::utf8::lossy_string(std::mem::take(&mut child.errors)),
        code: 0,
    };

    if child.expired() {
        let message = format!("{}: no answer after {}", child.program, duration(child.timeout));

        return Err(Error::Partial { error: Box::new(Error::message(message)), output: out });
    }

    if !pumped.status.success() {
        let code = pumped.status.code().unwrap_or(-1);
        let output = Output { code, ..out };
        let exit = ExitError { program: child.program.clone(), code, stderr: output.stderr.clone() };

        return Err(Error::Exit { exit, output });
    }

    match child.failure(&mut pumped) {
        Some(error) => Err(Error::Partial { error: Box::new(error), output: out }),
        None => Ok(out),
    }
}

pub(crate) fn stream(cmd: Command, emit: &mut dyn FnMut(&str)) -> Result<()> {
    let mut child = Prepared::of(Command { output: None, ..cmd })?.start()?;
    let mut sink = Sink::Lines { pending: Vec::new(), emit };

    let mut pumped = child.pump(&mut sink, true);

    if let Some(scan) = pumped.scan.take() {
        return Err(Error::Wrap { context: child.program.clone(), source: Box::new(scan) });
    }

    if child.expired() || child.cancelled() {
        return Ok(());
    }

    if !pumped.status.success() {
        let code = pumped.status.code().unwrap_or(-1);
        let stderr = gocompat::utf8::lossy_string(std::mem::take(&mut child.errors));
        let exit = ExitError { program: child.program.clone(), code, stderr: stderr.clone() };

        return Err(Error::Exit { exit, output: Output { stdout: String::new(), stderr, code } });
    }

    child.failure(&mut pumped).map_or(Ok(()), Err)
}

enum Feed {
    Bytes(Vec<u8>),
    Reader(Box<dyn Read + Send>),
}

struct Prepared {
    program: String,
    process: std::process::Command,
    path: String,
    looked_up: Option<Error>,
    feed: Option<Feed>,
    timeout: Duration,
    deadline: Instant,
    context: Channel,
}

impl Prepared {
    fn of(cmd: Command) -> Result<Prepared> {
        if cmd.argv.is_empty() {
            return Err(Error::message("empty command"));
        }

        let timeout = cmd.timeout.filter(|timeout| !timeout.is_zero()).unwrap_or(DEFAULT_TIMEOUT);
        let deadline = Instant::now() + timeout;
        let context = cmd.context.clone().unwrap_or_default();

        let name = program(&cmd);
        let (path, looked_up) = match name.contains('/') {
            true => (name.clone(), None),
            false => match look_path(&name) {
                Ok(path) => (path, None),
                Err(error) => (name.clone(), Some(error)),
            },
        };

        let mut process = std::process::Command::new(&path);
        process.arg0(&name).args(&cmd.argv[1..]).process_group(0).stdin(Stdio::null());

        for entry in &cmd.env {
            if let Some((key, value)) = entry.split_once('=') {
                process.env(key, value);
            }
        }

        let mut feed = None;
        if !cmd.stdin.is_empty() {
            feed = Some(Feed::Bytes(cmd.stdin));
        }

        if let Some(input) = cmd.input {
            feed = Some(Feed::Reader(input));
        }

        if !cmd.stdin_path.is_empty() {
            let (file, _) = open_regular(&cmd.stdin_path)?;

            process.stdin(Stdio::from(file));
            feed = None;
        }

        if feed.is_some() {
            process.stdin(Stdio::piped());
        }

        let credential = match cmd.user.as_str() {
            "" | "root" => None,
            user => Some(credential_of(user)?),
        };

        let dir = match cmd.dir.as_str() {
            "" => None,
            dir => Some(c_name(dir).map_err(|error| Error::io("fork/exec", &path, error))?),
        };

        if credential.is_some() || dir.is_some() {
            unsafe { process.pre_exec(move || become_(credential.as_ref(), dir.as_ref())) };
        }

        Ok(Prepared { program: cmd.argv[0].clone(), process, path, looked_up, feed, timeout, deadline, context })
    }

    fn start(mut self) -> Result<Child> {
        if let Some(error) = self.looked_up {
            return Err(error);
        }

        if self.context.is_done() {
            return Err(Error::message("context canceled"));
        }

        if Instant::now() >= self.deadline {
            return Err(Error::message("context deadline exceeded"));
        }

        let mut spawned = self
            .process
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| Error::io("fork/exec", &self.path, error))?;

        let pid = spawned.id() as i32;
        let stdout = spawned.stdout.take().map(OwnedFd::from).map(nonblocking);
        let stderr = spawned.stderr.take().map(OwnedFd::from).map(nonblocking);

        let fed = match (spawned.stdin.take(), self.feed) {
            (Some(pipe), Some(feed)) => Some(feeder(pipe, feed)),
            _ => None,
        };

        let (sender, exited) = mpsc::channel();
        std::thread::spawn(move || {
            if let Ok(status) = spawned.wait() {
                let _ = sender.send(status);
            }
        });

        Ok(Child {
            program: self.program,
            pid,
            exited,
            stdout,
            stderr,
            fed,
            fed_error: None,
            errors: Vec::new(),
            timeout: self.timeout,
            deadline: self.deadline,
            context: self.context,
            ended: None,
            kill_grace: None,
        })
    }
}

/// Go's syscall.Credential, then the working directory entered as that account, both after setpgid.
fn become_(credential: Option<&(u32, u32, Vec<libc::gid_t>)>, dir: Option<&CString>) -> io::Result<()> {
    if let Some((uid, gid, groups)) = credential
        && (unsafe { libc::setgroups(groups.len() as _, groups.as_ptr()) } < 0
            || unsafe { libc::setgid(*gid as libc::gid_t) } < 0
            || unsafe { libc::setuid(*uid as libc::uid_t) } < 0)
    {
        return Err(io::Error::last_os_error());
    }

    if let Some(dir) = dir
        && unsafe { libc::chdir(dir.as_ptr()) } < 0
    {
        return Err(io::Error::last_os_error());
    }

    Ok(())
}

fn credential_of(name: &str) -> Result<(u32, u32, Vec<libc::gid_t>)> {
    let found = account::lookup(name)?;
    let uid = account::parse_u32(&found.uid)?;
    let gid = account::parse_u32(&found.gid)?;

    let groups =
        account::group_ids(&found)?.iter().map(|id| account::parse_u32(id).map(|id| id as libc::gid_t)).collect::<Result<Vec<_>>>()?;

    Ok((uid, gid, groups))
}

/// Resolved on the command's own PATH, which Go only hands to the child, so tools in ~dev/.local/bin are found.
fn program(cmd: &Command) -> String {
    let name = &cmd.argv[0];
    if name.contains('/') {
        return name.clone();
    }

    let Some(path) = cmd.env.iter().rev().find_map(|entry| entry.strip_prefix("PATH=")) else {
        return name.clone();
    };

    let dirs = split_list(path);
    if dirs.is_empty() {
        return name.clone();
    }

    for dir in dirs.iter().filter(|dir| !dir.is_empty()) {
        let candidate = join(&[dir, name]);
        if std::fs::metadata(&candidate).is_ok_and(|info| !info.is_dir() && info.permissions().mode() & 0o111 != 0) {
            return candidate;
        }
    }

    join(&[dirs[0], name])
}

/// filepath.SplitList.
fn split_list(path: &str) -> Vec<&str> {
    if path.is_empty() {
        return Vec::new();
    }

    path.split(':').collect()
}

/// exec.LookPath on the agent's own PATH, as exec.Command runs it for a bare name.
fn look_path(file: &str) -> Result<String> {
    let path = std::env::var_os("PATH").map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
    let refused = |reason: &str| Error::message(format!("exec: {}: {reason}", gocompat::fmt::quote(file)));

    for dir in split_list(&path) {
        let dir = if dir.is_empty() { "." } else { dir };
        let candidate = join(&[dir, file]);

        if executable(&candidate) {
            if !is_abs(&candidate) {
                return Err(refused("cannot run executable found relative to current directory"));
            }

            return Ok(candidate);
        }
    }

    Err(refused("executable file not found in $PATH"))
}

fn executable(path: &str) -> bool {
    let Ok(info) = std::fs::metadata(path) else {
        return false;
    };

    if info.is_dir() {
        return false;
    }

    let Ok(name) = c_name(path) else {
        return false;
    };

    if unsafe { libc::faccessat(libc::AT_FDCWD, name.as_ptr(), libc::X_OK, libc::AT_EACCESS) } == 0 {
        return true;
    }

    let error = io::Error::last_os_error();

    (is_errno(&error, libc::ENOSYS) || is_errno(&error, libc::EPERM)) && info.permissions().mode() & 0o111 != 0
}

fn nonblocking(fd: OwnedFd) -> OwnedFd {
    unsafe {
        let flags = libc::fcntl(fd.as_raw_fd(), libc::F_GETFL);
        libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK);
    }

    fd
}

/// A broken pipe is the child's choice not to read everything, never an error.
fn feeder(mut pipe: std::process::ChildStdin, feed: Feed) -> mpsc::Receiver<io::Result<()>> {
    let (sender, fed) = mpsc::channel();

    std::thread::spawn(move || {
        let copied = match feed {
            Feed::Bytes(bytes) => pipe.write_all(&bytes),
            Feed::Reader(mut reader) => io::copy(&mut reader, &mut pipe).map(|_| ()),
        };

        let result = match copied {
            Err(error) if is_errno(&error, libc::EPIPE) => Ok(()),
            other => other,
        };

        drop(pipe);
        let _ = sender.send(result);
    });

    fed
}

enum Sink<'a> {
    Capture(Vec<u8>),
    Forward(Box<dyn Write + Send>),
    Lines { pending: Vec<u8>, emit: &'a mut dyn FnMut(&str) },
}

enum Taken {
    More,
    Failed(Error),
}

impl Sink<'_> {
    /// bufio.Scanner never holds more than its 1 MiB buffer of one line.
    fn room(&self) -> usize {
        match self {
            Sink::Lines { pending, .. } => (MAX_LINE - pending.len()).min(CHUNK),
            _ => CHUNK,
        }
    }

    fn take(&mut self, chunk: &[u8]) -> Taken {
        match self {
            Sink::Capture(bytes) => bytes.extend_from_slice(chunk),
            Sink::Forward(writer) => {
                if let Err(error) = writer.write_all(chunk) {
                    return Taken::Failed(error.into());
                }
            }
            Sink::Lines { pending, emit } => {
                pending.extend_from_slice(chunk);

                while let Some(at) = pending.iter().position(|&byte| byte == b'\n') {
                    let line: Vec<u8> = pending.drain(..=at).collect();
                    emit(&gocompat::utf8::lossy(without_cr(&line[..at])));
                }

                if pending.len() >= MAX_LINE {
                    return Taken::Failed(Sentinel::TooLong.into());
                }
            }
        }

        Taken::More
    }

    fn finish(&mut self) {
        if let Sink::Lines { pending, emit } = self
            && !pending.is_empty()
        {
            emit(&gocompat::utf8::lossy(without_cr(pending)));
            pending.clear();
        }
    }
}

fn without_cr(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r").unwrap_or(line)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ending {
    Expired,
    Cancelled,
}

struct Pumped {
    status: ExitStatus,
    /// The scanner's own failure, which Stream reports before anything else.
    scan: Option<Error>,
    /// The pipes outlived the exit by the whole grace: exec.ErrWaitDelay.
    waited_out: bool,
    copy: Option<Error>,
}

struct Child {
    program: String,
    pid: i32,
    exited: mpsc::Receiver<ExitStatus>,
    stdout: Option<OwnedFd>,
    stderr: Option<OwnedFd>,
    fed: Option<mpsc::Receiver<io::Result<()>>>,
    fed_error: Option<io::Error>,
    errors: Vec<u8>,
    timeout: Duration,
    deadline: Instant,
    context: Channel,
    ended: Option<Ending>,
    kill_grace: Option<Instant>,
}

impl Child {
    fn expired(&self) -> bool {
        match self.ended {
            Some(ending) => ending == Ending::Expired,
            None => Instant::now() >= self.deadline,
        }
    }

    fn cancelled(&self) -> bool {
        match self.ended {
            Some(ending) => ending == Ending::Cancelled,
            None => self.context.is_done(),
        }
    }

    /// What Wait reports once the exit itself was a success.
    fn failure(&mut self, pumped: &mut Pumped) -> Option<Error> {
        if self.ended == Some(Ending::Cancelled) {
            return Some(Error::message("context canceled"));
        }

        if pumped.waited_out {
            return Some(Sentinel::WaitDelay.into());
        }

        pumped.copy.take().or_else(|| self.fed_error.take().map(Error::from))
    }

    fn kill_group(&self) {
        unsafe { libc::kill(-self.pid, libc::SIGKILL) };
    }

    /// Go's watchCtx: the context ending kills the group, and the pipes get a grace before they are dropped.
    fn watch(&mut self, now: Instant) {
        if self.ended.is_some() {
            return;
        }

        let ending = if now >= self.deadline {
            Ending::Expired
        } else if self.context.is_done() {
            Ending::Cancelled
        } else {
            return;
        };

        self.ended = Some(ending);
        self.kill_group();
        self.kill_grace = Some(now + KILL_GRACE);
    }

    fn collect_feed(&mut self) {
        let Some(fed) = &self.fed else {
            return;
        };

        match fed.try_recv() {
            Ok(result) => {
                self.fed_error = result.err();
                self.fed = None;
            }
            Err(mpsc::TryRecvError::Disconnected) => self.fed = None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }

    fn pump(&mut self, sink: &mut Sink<'_>, stream: bool) -> Pumped {
        let mut status: Option<ExitStatus> = None;
        let mut exit_grace: Option<Instant> = None;
        let mut pumped = Pumped { status: ExitStatus::default(), scan: None, waited_out: false, copy: None };

        loop {
            if status.is_none() {
                status = self.exited.try_recv().ok();
            }

            self.collect_feed();

            let now = Instant::now();
            let waiting = !stream || self.stdout.is_none();

            if !(status.is_some() && waiting) {
                self.watch(now);
            }

            if waiting && status.is_some() && self.ended.is_none() && exit_grace.is_none() {
                exit_grace = Some(now + KILL_GRACE);
            }

            if self.stdout.is_none() && self.stderr.is_none() && self.fed.is_none() {
                break;
            }

            if self.kill_grace.is_some_and(|grace| now >= grace) {
                if status.is_none() {
                    unsafe { libc::kill(self.pid, libc::SIGKILL) };
                }

                if stream && self.stdout.is_some() {
                    pumped.scan = Some(Error::io("read", "|0", Sentinel::Closed.into()));
                }

                self.abandon();
                break;
            }

            if self.ended.is_none() && exit_grace.is_some_and(|grace| now >= grace) {
                pumped.waited_out = true;
                self.abandon();
                break;
            }

            let wake = [Some(now + TICK), self.kill_grace, exit_grace].into_iter().flatten().min().unwrap_or(now + TICK);
            self.poll(sink, wake.saturating_duration_since(now), &mut pumped);
        }

        pumped.status = match status {
            Some(status) => status,
            None => self.reap(),
        };

        pumped
    }

    fn abandon(&mut self) {
        self.stdout = None;
        self.stderr = None;
        self.fed = None;
    }

    fn reap(&mut self) -> ExitStatus {
        loop {
            if let Ok(status) = self.exited.recv_timeout(TICK) {
                return status;
            }

            let now = Instant::now();
            self.watch(now);

            if self.kill_grace.is_some_and(|grace| now >= grace) {
                unsafe { libc::kill(self.pid, libc::SIGKILL) };

                return self.exited.recv().unwrap_or_default();
            }
        }
    }

    fn poll(&mut self, sink: &mut Sink<'_>, wait: Duration, pumped: &mut Pumped) {
        let mut fds: Vec<libc::pollfd> = [&self.stdout, &self.stderr]
            .into_iter()
            .flatten()
            .map(|fd| libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 })
            .collect();

        let millis = wait.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, millis) } <= 0 {
            return;
        }

        for ready in fds.iter().filter(|fd| fd.revents != 0) {
            if self.stdout.as_ref().is_some_and(|fd| fd.as_raw_fd() == ready.fd) {
                self.drain_stdout(sink, pumped);
            } else {
                self.drain_stderr();
            }
        }
    }

    fn drain_stdout(&mut self, sink: &mut Sink<'_>, pumped: &mut Pumped) {
        let mut buffer = vec![0u8; CHUNK];

        loop {
            let Some(fd) = &self.stdout else {
                return;
            };

            let room = sink.room();
            if room == 0 {
                self.stop_scanning(pumped, Sentinel::TooLong.into());
                return;
            }

            match read(fd, &mut buffer[..room]) {
                Pipe::Data(count) => {
                    if let Taken::Failed(error) = sink.take(&buffer[..count]) {
                        match sink {
                            Sink::Lines { .. } => self.stop_scanning(pumped, error),
                            _ => {
                                pumped.copy = Some(error);
                                self.stdout = None;
                            }
                        }

                        return;
                    }
                }
                Pipe::End => {
                    sink.finish();
                    self.stdout = None;
                    return;
                }
                Pipe::Later => return,
            }
        }
    }

    fn stop_scanning(&mut self, pumped: &mut Pumped, error: Error) {
        pumped.scan = Some(error);
        self.kill_group();
        self.stdout = None;
    }

    fn drain_stderr(&mut self) {
        let mut buffer = vec![0u8; CHUNK];

        while let Some(fd) = &self.stderr {
            match read(fd, &mut buffer) {
                Pipe::Data(count) => self.errors.extend_from_slice(&buffer[..count]),
                Pipe::End => self.stderr = None,
                Pipe::Later => return,
            }
        }
    }
}

enum Pipe {
    Data(usize),
    End,
    Later,
}

fn read(fd: &OwnedFd, buffer: &mut [u8]) -> Pipe {
    loop {
        let count = unsafe { libc::read(fd.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len()) };
        if count > 0 {
            return Pipe::Data(count as usize);
        }

        if count == 0 {
            return Pipe::End;
        }

        let error = io::Error::last_os_error();
        if is_errno(&error, libc::EINTR) {
            continue;
        }

        if is_errno(&error, libc::EAGAIN) || is_errno(&error, libc::EWOULDBLOCK) {
            return Pipe::Later;
        }

        return Pipe::End;
    }
}

/// time.Duration.String.
fn duration(value: Duration) -> String {
    let nanos = value.as_nanos();
    if nanos == 0 {
        return "0s".to_string();
    }

    if nanos < 1_000_000_000 {
        let (unit, scale, digits) = match nanos {
            0..1_000 => ("ns", 1, 0),
            1_000..1_000_000 => ("µs", 1_000, 3),
            _ => ("ms", 1_000_000, 6),
        };

        return format!("{}{}{unit}", nanos / scale, fraction(nanos % scale, digits));
    }

    let seconds = nanos / 1_000_000_000;
    let rest = fraction(nanos % 1_000_000_000, 9);
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);

    match (hours, minutes) {
        (0, 0) => format!("{seconds}{rest}s"),
        (0, _) => format!("{minutes}m{seconds}{rest}s"),
        _ => format!("{hours}h{minutes}m{seconds}{rest}s"),
    }
}

fn fraction(value: u128, digits: usize) -> String {
    if value == 0 || digits == 0 {
        return String::new();
    }

    let padded = format!("{value:0digits$}");

    format!(".{}", padded.trim_end_matches('0'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_print_as_go_prints_them() {
        for (value, text) in [
            (Duration::from_millis(200), "200ms"),
            (Duration::from_millis(1500), "1.5s"),
            (Duration::from_secs(30 * 60), "30m0s"),
            (Duration::from_secs(2 * 3600), "2h0m0s"),
            (Duration::from_micros(1500), "1.5ms"),
            (Duration::from_nanos(1500), "1.5µs"),
            (Duration::from_nanos(15), "15ns"),
            (Duration::ZERO, "0s"),
        ] {
            assert_eq!(duration(value), text);
        }
    }
}
