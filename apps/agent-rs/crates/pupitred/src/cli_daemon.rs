use std::io::{BufRead, BufReader, Write};

use gocompat::context::{Cancel, Context as Channel};
use i18n::t;

use crate::{Cli, Input, Stream};

/// Stops on SIGINT or SIGTERM, as signal.NotifyContext does; the signals are blocked before the daemon starts any thread.
pub(crate) fn run_daemon(cli: &Cli) -> i32 {
    let (ctx, cancel) = Channel::background().with_cancel();
    let signals = block_stop_signals();

    std::thread::spawn(move || stop_on(signals, &cancel));

    cli.new_daemon(&cli.new_engine()).run(&ctx);

    0
}

fn block_stop_signals() -> libc::sigset_t {
    // SAFETY: the set is initialised by sigemptyset before any other use, and pthread_sigmask only reads it.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());

        set
    }
}

fn stop_on(signals: libc::sigset_t, cancel: &Cancel) {
    let mut received = 0;

    // SAFETY: the set was filled by block_stop_signals and outlives the call.
    while unsafe { libc::sigwait(&signals, &mut received) } != 0 {}

    cancel.cancel();
}

/// The enrolment token comes on stdin: an argument would show up in ps for anyone on the machine.
pub(crate) fn run_enroll(agent: &daemon::Daemon, stdin: Input, stderr: &mut Stream) -> i32 {
    let mut line = Vec::new();
    let _ = BufReader::new(stdin).read_until(b'\n', &mut line);

    if line.is_empty() {
        let _ = writeln!(stderr, "{}", t!("cli.enroll.token.expected"));
        return 2;
    }

    let token = gocompat::utf8::lossy_string(line);
    let background = Channel::background();

    if let Err(error) = agent.enroll(&background, &token, "") {
        let _ = writeln!(stderr, "{error}");
        return 1;
    }

    let _ = writeln!(stderr, "{}", t!("cli.enroll.done"));

    if let Err(error) = agent.sync(&background) {
        let _ = writeln!(stderr, "{}", t!("cli.enroll.sync.failed", error.to_string()));
    }

    0
}
