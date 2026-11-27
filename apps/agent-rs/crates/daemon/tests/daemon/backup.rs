use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use contract::BackupBeat;
use daemon::{Backups, Daemon, Options};
use gocompat::context::Context as Channel;

use crate::support::Bench;
use crate::sync::running;

#[derive(Default)]
struct Scheduled {
    turns: AtomicUsize,
    beat: Option<BackupBeat>,
}

impl Backups for Scheduled {
    fn turn(&self) {
        self.turns.fetch_add(1, Ordering::SeqCst);
    }

    fn beat(&self) -> Option<BackupBeat> {
        self.beat.clone()
    }
}

#[test]
fn the_server_id_the_platform_names_is_kept() {
    let b = Bench::new(true);
    b.platform.lock().server_id = "cq1w2e3r4t5y6u7i8o9p0a1s2".to_string();

    b.agent().sync(&Channel::background()).unwrap();

    assert_eq!(platform::load_server_id(&b.fake, ""), "cq1w2e3r4t5y6u7i8o9p0a1s2");
}

#[test]
fn the_heartbeat_says_where_the_backups_stand() {
    let b = Bench::new(true);
    let beat = BackupBeat { interval_hours: 24, last_ok_at: "2026-09-24T03:00:00Z".to_string(), ..BackupBeat::default() };
    let options = Options { backups: Some(Arc::new(Scheduled { beat: Some(beat), ..Scheduled::default() })), ..b.options() };

    Daemon::new(options).beat(&Channel::background()).unwrap();

    let sent = b.platform.heartbeats()[0].backup.clone().expect("a backup beat");
    assert!(sent.interval_hours == 24 && !sent.last_ok_at.is_empty(), "{sent:?}");

    b.agent().beat(&Channel::background()).unwrap();
    assert!(b.platform.heartbeats()[1].backup.is_none(), "a server without backups says nothing of them");
}

#[test]
fn every_turn_of_the_loop_gives_the_backups_their_turn() {
    let b = Bench::new(true);
    let scheduled = Arc::new(Scheduled::default());

    let agent = Daemon::new(Options {
        now: Some(b.clock()),
        platform: platform::Client { base_url: b.platform.url.clone(), ..platform::Client::default() },
        license: Some(b.resolver()),
        agent_version: "1.2.3".to_string(),
        state_interval: Duration::from_millis(1),
        heartbeat_interval: Duration::from_secs(3600),
        backups: Some(scheduled.clone()),
        ..Options::new(Arc::new(b.fake.clone()))
    });

    let stop = running(agent);

    let deadline = Instant::now() + Duration::from_secs(5);
    while scheduled.turns.load(Ordering::SeqCst) < 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }

    stop();

    assert!(scheduled.turns.load(Ordering::SeqCst) >= 3, "{} turn(s)", scheduled.turns.load(Ordering::SeqCst));
}
