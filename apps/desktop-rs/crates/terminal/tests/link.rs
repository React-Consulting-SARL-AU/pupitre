//! Keystroke-to-echo and flood timings over a real `ssh -T` + `tmux -u -C` link, without a window.
//! `PUPITRE_TERM_BENCH_SSH="-i key -p 2299 root@127.0.0.1" cargo test -p pupitre-terminal --release --test link
//! -- --ignored --nocapture --test-threads 1` against a throwaway container, never a real server.

use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::executor::block_on;
use pupitre_terminal::attach::AttachRequest;
use pupitre_terminal::screen::{Screen, Size};
use pupitre_terminal::session::{SessionEvent, SshTmuxLauncher, TerminalSession};

const SESSION: &str = "bench";

fn target() -> Option<Vec<String>> {
    let args = std::env::var("PUPITRE_TERM_BENCH_SSH").ok()?;
    let mut target: Vec<String> = [
        "-o",
        "BatchMode=yes",
        "-o",
        "StrictHostKeyChecking=no",
        "-o",
        "UserKnownHostsFile=/dev/null",
        "-o",
        "LogLevel=ERROR",
    ]
    .iter()
    .map(|part| (*part).to_owned())
    .collect();

    target.extend(args.split_whitespace().map(str::to_owned));
    Some(target)
}

struct Link {
    session: TerminalSession,
    arrivals: mpsc::Receiver<(Instant, Vec<u8>)>,
    /// Screens drawn again from tmux's captures: the attach, then one per `%pause`.
    redraws: Arc<AtomicUsize>,
}

fn open() -> Option<Link> {
    let target = target()?;
    let launcher = SshTmuxLauncher::new("ssh", move |_| Some(target.clone()));
    let request = AttachRequest {
        tmux: format!("new-session -A -s {SESSION} -x 120 -y 40 bash --norc --noprofile"),
        cols: 120,
        rows: 40,
        history: 1000,
        transient: false,
    };
    let (session, mut events) =
        TerminalSession::open(&launcher, "bench", &request).expect("the link opens");
    let (sender, arrivals) = mpsc::channel();
    let redraws = Arc::new(AtomicUsize::new(0));
    let counted = redraws.clone();

    thread::spawn(move || {
        block_on(async {
            while let Some(event) = events.next().await {
                if let SessionEvent::Data { bytes, replay } = event {
                    if replay {
                        counted.fetch_add(1, Ordering::Relaxed);
                    }

                    sender.send((Instant::now(), bytes)).ok();
                }
            }
        });
    });

    let link = Link {
        session,
        arrivals,
        redraws,
    };

    link.settle(Duration::from_secs(3));
    Some(link)
}

impl Link {
    fn settle(&self, quiet: Duration) {
        while self.arrivals.recv_timeout(quiet).is_ok() {}
    }

    /// Waits for `needle` in what arrives, and says when it did.
    fn until(&self, needle: &[u8], within: Duration) -> Option<Instant> {
        let deadline = Instant::now() + within;
        let mut seen = Vec::new();

        loop {
            let left = deadline.checked_duration_since(Instant::now())?;
            let (at, bytes) = self.arrivals.recv_timeout(left).ok()?;

            seen.extend_from_slice(&bytes);

            if seen.windows(needle.len()).any(|window| window == needle) {
                return Some(at);
            }
        }
    }
}

fn percentiles(mut samples: Vec<Duration>) -> String {
    samples.sort();

    let at = |share: f64| {
        let index = ((samples.len() as f64 - 1.) * share).round() as usize;

        samples[index].as_secs_f64() * 1000.
    };

    format!(
        "n={} p50={:.1}ms p95={:.1}ms max={:.1}ms",
        samples.len(),
        at(0.5),
        at(0.95),
        at(1.)
    )
}

/// Each key alone, waiting for its echo before the next.
#[test]
#[ignore]
fn single_keys_echo() {
    let Some(link) = open() else {
        return;
    };
    let mut samples = Vec::new();

    for index in 0..40 {
        let key = [b'a' + (index % 26) as u8];
        let sent = Instant::now();

        link.session.write(&key);

        if let Some(at) = link.until(&key, Duration::from_secs(2)) {
            samples.push(at - sent);
        }

        thread::sleep(Duration::from_millis(40));
    }

    link.session.write(b"\x15");
    println!("single keys: {}", percentiles(samples));
}

/// A burst typed at `per_second`, each key's echo timed from its own press.
fn burst(link: &Link, per_second: u64, keys: usize) -> Vec<Duration> {
    let gap = Duration::from_millis(1000 / per_second);
    let mut pressed = Vec::new();
    let letters: Vec<u8> = (0..keys).map(|index| b'a' + (index % 26) as u8).collect();
    let mut typed = Vec::new();
    let mut samples = Vec::new();
    let started = Instant::now();

    for (index, letter) in letters.iter().enumerate() {
        let due = started + gap * index as u32;

        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            thread::sleep(wait);
        }

        pressed.push(Instant::now());
        link.session.write(&[*letter]);
    }

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut next = 0;

    while next < letters.len() {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let Ok((at, bytes)) = link.arrivals.recv_timeout(left) else {
            break;
        };

        for byte in bytes {
            if next < letters.len() && byte == letters[next] {
                typed.push(byte);
                samples.push(at - pressed[next]);
                next += 1;
            }
        }
    }

    link.session.write(b"\x15");
    link.settle(Duration::from_millis(300));
    samples
}

#[test]
#[ignore]
fn typing_bursts_and_key_repeat_echo() {
    let Some(link) = open() else {
        return;
    };

    println!("burst 12 keys/s: {}", percentiles(burst(&link, 12, 24)));
    println!("burst 15 keys/s: {}", percentiles(burst(&link, 15, 30)));
    println!("key repeat 33/s: {}", percentiles(burst(&link, 33, 40)));
}

/// `yes` and a long coloured log: time to drain, chunks, and whether Ctrl-C lands while it pours.
#[test]
#[ignore]
fn output_flood_drains_and_ctrl_c_lands() {
    let Some(link) = open() else {
        return;
    };
    let mut screen = Screen::new(Size {
        cols: 120,
        rows: 40,
    });

    link.session
        .write(b"seq 1 300000 | sed 's/^/\x1b[32mline\x1b[0m /'; echo FLOOD-$((6*7))\r");

    let started = Instant::now();
    let mut chunks = 0usize;
    let mut bytes = 0usize;
    let mut seen = Vec::new();

    while let Ok((_, chunk)) = link.arrivals.recv_timeout(Duration::from_secs(20)) {
        chunks += 1;
        bytes += chunk.len();
        screen.feed(&chunk);
        seen.extend_from_slice(&chunk);

        if seen.len() > 64 {
            seen.drain(..seen.len() - 64);
        }

        if seen.windows(8).any(|window| window == b"FLOOD-42") {
            break;
        }
    }

    println!(
        "seq 300000 coloured: {:.0}ms, {} chunks, {:.1} MB parsed",
        started.elapsed().as_secs_f64() * 1000.,
        chunks,
        bytes as f64 / 1e6
    );

    link.settle(Duration::from_millis(500));
    link.session.write(b"yes\r");
    thread::sleep(Duration::from_millis(1500));

    let interrupted = Instant::now();

    link.session.write(b"\x03");
    link.session.write(b"echo STOPPED-$((6*7))\r");

    let mut drained = 0usize;
    let mut seen = Vec::new();
    let mut stopped = None;

    while let Ok((at, chunk)) = link.arrivals.recv_timeout(Duration::from_secs(60)) {
        drained += chunk.len();
        seen.extend_from_slice(&chunk);

        if seen.windows(10).any(|window| window == b"STOPPED-42") {
            stopped = Some(at - interrupted);
            break;
        }

        if seen.len() > 64 {
            seen.drain(..seen.len() - 64);
        }
    }

    println!(
        "Ctrl-C during `yes`: prompt back after {stopped:?}, {:.1} MB still drained after the key",
        drained as f64 / 1e6
    );
}

/// What tmux itself shows of the pane, read over a separate ssh.
fn tmux_screen() -> Vec<String> {
    let mut args = target().expect("a target");

    args.push(format!("tmux capture-pane -p -t {SESSION}"));

    let output = Command::new("ssh").args(&args).output().expect("ssh runs");

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.trim_end().to_owned())
        .collect()
}

/// A long `yes` while every byte is played into a grid, as the view does: how long Ctrl-C's answer takes to show,
/// how many times tmux paused the pane, and whether the grid ends exactly as tmux's own screen.
#[test]
#[ignore]
fn a_flood_is_paused_resynced_and_ends_as_tmux_shows_it() {
    let Some(link) = open() else {
        return;
    };
    let mut screen = Screen::new(Size {
        cols: 120,
        rows: 40,
    });
    let before = link.redraws.load(Ordering::Relaxed);

    link.session.write(b"clear; yes pupitre-flood\r");

    let flood_until = Instant::now() + Duration::from_secs(4);
    let mut flooded = 0usize;

    while Instant::now() < flood_until {
        if let Ok((_, chunk)) = link.arrivals.recv_timeout(Duration::from_millis(50)) {
            flooded += chunk.len();
            screen.feed(&chunk);
        }
    }

    let interrupted = Instant::now();

    link.session.write(b"\x03");
    link.session.write(b"echo STOPPED-$((6*7)); seq 1 30\r");

    let mut seen = Vec::new();
    let mut stopped = None;
    let mut drained = 0usize;

    while let Ok((_, chunk)) = link.arrivals.recv_timeout(Duration::from_secs(30)) {
        drained += chunk.len();
        screen.feed(&chunk);
        seen.extend_from_slice(&chunk);

        if stopped.is_none() && seen.windows(10).any(|window| window == b"STOPPED-42") {
            stopped = Some(interrupted.elapsed());
        }

        if seen.len() > 256 {
            seen.drain(..seen.len() - 256);
        }

        if stopped.is_some() && seen.windows(3).any(|window| window == b"\n30") {
            break;
        }
    }

    while let Ok((_, chunk)) = link.arrivals.recv_timeout(Duration::from_millis(800)) {
        screen.feed(&chunk);
    }

    let ours: Vec<String> = screen
        .visible_lines()
        .into_iter()
        .map(|line| line.trim_end().to_owned())
        .collect();
    let theirs = tmux_screen();
    let pauses = link.redraws.load(Ordering::Relaxed) - before;

    println!(
        "yes for 4 s: {:.1} MB played; Ctrl-C's answer after {stopped:?}, {:.1} MB behind it; {pauses} pauses resynced",
        flooded as f64 / 1e6,
        drained as f64 / 1e6
    );
    let trimmed = |lines: &[String]| -> Vec<String> {
        lines
            .iter()
            .rev()
            .skip_while(|line| line.is_empty())
            .cloned()
            .collect()
    };
    let (ours_trimmed, theirs_trimmed) = (trimmed(&ours), trimmed(&theirs));

    println!(
        "grid matches tmux's screen: {}",
        ours_trimmed == theirs_trimmed
    );

    if ours_trimmed != theirs_trimmed {
        println!(
            "grid ours:   {:?}",
            &ours_trimmed[..ours_trimmed.len().min(8)]
        );
        println!(
            "grid theirs: {:?}",
            &theirs_trimmed[..theirs_trimmed.len().min(8)]
        );
    }

    assert!(ours.iter().any(|line| line == "30"), "{ours:?}");
    assert_eq!(
        ours.iter()
            .filter(|line| line.contains("STOPPED-42"))
            .count(),
        1,
        "the answer shows once: {ours:?}"
    );
}
