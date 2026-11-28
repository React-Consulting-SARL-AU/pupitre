use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gocompat::context::Context;
use sys::{Command, Real, Sentinel, Sys};

use super::support::TempDir;

fn command(argv: &[&str]) -> Command {
    Command::new(argv)
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);

        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn real_run_captures_output_and_exit_code() {
    let error = Real.run(command(&["sh", "-c", "echo out; echo err >&2; exit 3"])).unwrap_err();

    let exit = error.exit().expect("an exit error for exit code 3");
    assert!(exit.code == 3 && exit.program == "sh", "unexpected error {error}");

    let out = error.output().unwrap();
    assert!(out.stdout.trim() == "out" && out.stderr.trim() == "err" && out.code == 3, "unexpected output {out:?}");
    assert_eq!(error.to_string(), "sh: exit 3: err");
}

#[test]
fn real_run_passes_env_dir_and_stdin() {
    let dir = TempDir::new();

    let out = Real
        .run(Command {
            env: vec!["PUPITRE_PROBE=yes".into()],
            dir: dir.path().into(),
            stdin: b"from-stdin".to_vec(),
            ..command(&["sh", "-c", "printf '%s|%s|' \"$PUPITRE_PROBE\" \"$(pwd)\"; cat"])
        })
        .unwrap();

    assert_eq!(out.stdout, format!("yes|{}|from-stdin", dir.path()));
}

#[test]
fn real_run_finds_the_program_on_the_commands_own_path() {
    let bin = TempDir::new();
    let script = bin.join("pupitre-probe");
    std::fs::write(&script, "#!/bin/sh\necho found\n").unwrap();
    std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();

    // A test forking at the same instant still holds the fresh script open for writing: Linux answers ETXTBSY until its exec.
    let run = || Real.run(Command { env: vec![format!("PATH={}:/usr/bin:/bin", bin.path())], ..command(&["pupitre-probe"]) });
    let busy = |outcome: &Result<_, sys::Error>| matches!(outcome, Err(sys::Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::ExecutableFileBusy);
    let mut outcome = run();

    for _ in 0..100 {
        if !busy(&outcome) {
            break;
        }

        std::thread::sleep(Duration::from_millis(20));
        outcome = run();
    }

    let out = outcome.unwrap();
    assert_eq!(out.stdout.trim(), "found");

    let unknown = Real.run(command(&["pupitre-probe"])).unwrap_err();
    assert_eq!(unknown.to_string(), "exec: \"pupitre-probe\": executable file not found in $PATH");

    let elsewhere = TempDir::new();
    let missing = Real.run(Command { env: vec![format!("PATH={}", elsewhere.path())], ..command(&["pupitre-probe"]) }).unwrap_err();
    assert_eq!(missing.to_string(), format!("fork/exec {}/pupitre-probe: no such file or directory", elsewhere.path()));
}

#[test]
fn real_run_streams_stdin_from_a_file() {
    let dir = TempDir::new();
    let path = dir.join("dump.sql");
    std::fs::write(&path, "-- des lignes de dump\n").unwrap();

    let out = Real.run(Command { stdin_path: path.clone(), ..command(&["cat"]) }).unwrap();
    assert_eq!(out.stdout.trim(), "-- des lignes de dump");

    let absent = Real.run(Command { stdin_path: format!("{path}.absent"), ..command(&["cat"]) }).unwrap_err();
    assert!(absent.is_not_exist(), "a missing file must fail before the command runs: {absent}");
}

#[test]
fn real_run_streams_both_ends_without_holding_them() {
    let out = Shared::default();

    let captured = Real
        .run(Command {
            input: Some(Box::new(&b"pg_dump streams\n"[..])),
            output: Some(Box::new(out.clone())),
            ..command(&["tr", "a-z", "A-Z"])
        })
        .unwrap();

    assert_eq!(String::from_utf8(out.0.lock().unwrap().clone()).unwrap(), "PG_DUMP STREAMS\n");
    assert_eq!(captured.stdout, "");
}

#[test]
fn idle_runs_behind_everything_else() {
    assert_eq!(sys::idle(&["pg_dump", "shop"]).join(" "), "nice -n 10 ionice -c3 pg_dump shop");
}

#[test]
fn describe_shows_the_redirected_file() {
    let cmd = Command { stdin_path: "/home/dev/dumps/shop.sql".into(), ..command(&["mysql", "shop"]).by("dev") };

    assert_eq!(sys::describe(&cmd), "(dev) mysql shop < /home/dev/dumps/shop.sql");
}

#[test]
fn real_run_gives_up_on_a_command_that_never_answers() {
    let error = Real.run(Command { timeout: Some(Duration::from_millis(200)), ..command(&["sleep", "5"]) }).unwrap_err();

    assert_eq!(error.to_string(), "sleep: no answer after 200ms");
    assert!(error.output().is_some(), "what the command printed stays readable");
}

#[test]
fn real_run_takes_the_grandchildren_with_the_timed_out_command() {
    let started = Instant::now();

    let error = Real.run(Command { timeout: Some(Duration::from_millis(200)), ..command(&["sh", "-c", "sleep 30 & wait"]) }).unwrap_err();

    assert!(error.to_string().contains("no answer after"), "got {error}");
    assert!(started.elapsed() < Duration::from_secs(5), "Run waited {:?} for the grandchild", started.elapsed());
}

#[test]
fn real_run_survives_an_empty_path() {
    let out = Real.run(Command { env: vec!["PATH=".into()], ..command(&["sh", "-c", "true"]) });

    assert!(out.is_ok(), "an empty PATH must leave the lookup to the process's own, got {out:?}");
}

#[test]
fn real_run_stops_waiting_on_pipes_a_leftover_child_holds() {
    let started = Instant::now();

    let error = Real.run(command(&["sh", "-c", "echo before; sleep 5 & exit 0"])).unwrap_err();

    assert!(error.is(Sentinel::WaitDelay), "got {error}");
    assert_eq!(error.output().unwrap().stdout, "before\n");
    assert!(started.elapsed() < Duration::from_secs(4), "Run waited {:?}", started.elapsed());
}

#[test]
fn real_run_refuses_an_empty_command_and_a_cancelled_context() {
    assert_eq!(Real.run(Command::default()).unwrap_err().to_string(), "empty command");

    let (context, cancel) = Context::background().with_cancel();
    cancel.cancel();

    assert_eq!(Real.run(Command { context: Some(context), ..command(&["true"]) }).unwrap_err().to_string(), "context canceled");
}

#[test]
fn real_run_turns_invalid_output_bytes_into_replacements_one_by_one() {
    let out = Real.run(command(&["printf", "a\\342\\202A"])).unwrap();

    assert_eq!(out.stdout, "a\u{FFFD}\u{FFFD}A");
}

#[test]
fn real_stream_hands_lines_over_and_ends_on_its_own_time() {
    let mut lines = Vec::new();

    let streamed = Real.stream(
        Command { timeout: Some(Duration::from_millis(300)), ..command(&["sh", "-c", "echo one; echo two; sleep 5"]) },
        &mut |line| lines.push(line.to_string()),
    );

    assert!(streamed.is_ok(), "a stream that ran out of time is not an error: {streamed:?}");
    assert_eq!(lines, ["one", "two"]);
}

#[test]
fn real_stream_reports_the_exit_of_a_command_that_failed() {
    let mut lines = Vec::new();

    let error =
        Real.stream(command(&["sh", "-c", "echo one; echo why >&2; exit 3"]), &mut |line| lines.push(line.to_string())).unwrap_err();

    let exit = error.exit().expect("an exit error");
    assert!(exit.code == 3 && exit.stderr.contains("why"), "unexpected error {error}");
    assert_eq!(lines, ["one"]);
}

#[test]
fn real_stream_ends_with_its_context() {
    let (context, cancel) = Context::background().with_cancel();
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        cancel.cancel();
    });

    let started = Instant::now();
    let mut lines = Vec::new();

    let streamed = Real.stream(Command { context: Some(context), ..command(&["sh", "-c", "echo one; sleep 30"]) }, &mut |line| {
        lines.push(line.to_string())
    });
    canceller.join().unwrap();

    assert!(streamed.is_ok(), "a stream ended by its context is not an error: {streamed:?}");
    assert!(lines == ["one"] && started.elapsed() < Duration::from_secs(5), "lines = {lines:?} after {:?}", started.elapsed());
}

#[test]
fn real_stream_kills_the_child_on_a_line_too_long() {
    let started = Instant::now();
    let mut lines = Vec::new();

    let error = Real
        .stream(command(&["sh", "-c", "echo short; head -c 2000000 /dev/zero | tr '\\0' x; echo; sleep 30"]), &mut |line| {
            lines.push(line.to_string())
        })
        .unwrap_err();

    assert!(error.is(Sentinel::TooLong), "got {error}, want the scanner's refusal");
    assert_eq!(error.to_string(), "sh: bufio.Scanner: token too long");
    assert!(lines == ["short"] && started.elapsed() < Duration::from_secs(5), "lines = {} after {:?}", lines.len(), started.elapsed());
}

#[test]
fn real_stream_takes_a_line_just_under_the_limit_and_the_last_one_unterminated() {
    let mut lines = Vec::new();

    Real.stream(command(&["sh", "-c", "head -c 1048575 /dev/zero | tr '\\0' x; printf '\\nlast\\r\\n tail'"]), &mut |line| {
        lines.push(line.to_string())
    })
    .unwrap();

    assert_eq!(lines.iter().map(String::len).collect::<Vec<_>>(), [1_048_575, 4, 5]);
    assert_eq!(lines[1..], ["last", " tail"]);
}

#[test]
fn real_signal_reaches_the_process_and_says_when_it_is_gone() {
    let mut process = std::process::Command::new("sleep").arg("30").spawn().unwrap();
    let pid = process.id() as i32;

    assert!(Real.signal(pid, "", 0).is_ok(), "a running process must answer signal 0");
    Real.signal(pid, "", libc::SIGTERM).unwrap();

    process.wait().unwrap();

    let gone = Real.signal(pid, "", 0).unwrap_err();
    assert_eq!(gone.to_string(), "no such process");
}
