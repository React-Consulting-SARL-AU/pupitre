use std::cell::RefCell;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use data::transfers::{Direction, Status, Tool, TransferStore};
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{AppContext, Entity, TestAppContext};

use crate::i18n::Locale;
use crate::testing;
use crate::views::files::fake::{Agent, SERVER};
use crate::views::transfers::model::Failure;
use crate::views::transfers::process::{Output, Running, Spawner};
use crate::views::transfers::queue::{Deps, LINGER, Landed, PROGRESS_EVERY, Transfers};
use crate::views::transfers::tools::{MAX_ATTEMPTS, Reach, backoff};

const CONFIG: &str = "/Users/jean/Library/Application Support/Pupitre/ssh/config";
/// The app's `ssh` (`--ssh`), so a literal `ssh` anywhere in a command line shows.
const SSH: &str = "/opt/pupitre/bin/ssh";

struct Move {
    command: String,
    args: Vec<String>,
    output: UnboundedSender<Output>,
}

struct Fake {
    local_rsync: &'static str,
    remote_rsync: bool,
    moves: RefCell<Vec<Move>>,
    probes: RefCell<Vec<(String, Vec<String>)>>,
}

impl Spawner for Fake {
    fn spawn(&self, command: &str, args: &[String]) -> io::Result<Running> {
        let (sender, output) = unbounded();
        let probe = args
            .iter()
            .any(|arg| arg == "--version" || arg == "command -v rsync");

        if probe {
            self.probes
                .borrow_mut()
                .push((command.to_owned(), args.to_vec()));

            let answer = if command == SSH {
                Output::Exit(Some(if self.remote_rsync { 0 } else { 1 }))
            } else if command == "rsync" {
                let _ = sender.unbounded_send(Output::Out(self.local_rsync.to_owned()));
                Output::Exit(Some(0))
            } else {
                Output::Exit(Some(127))
            };

            let _ = sender.unbounded_send(answer);
        } else {
            self.moves.borrow_mut().push(Move {
                command: command.to_owned(),
                args: args.to_vec(),
                output: sender.clone(),
            });
        }

        Ok(Running {
            output,
            kill: Box::new(move || {
                let _ = sender.unbounded_send(Output::Exit(None));
            }),
        })
    }
}

struct Harness {
    fake: Rc<Fake>,
    agent: Rc<Agent>,
    queue: Entity<Transfers>,
    folder: tempfile::TempDir,
    landed: Rc<RefCell<Vec<String>>>,
}

impl Harness {
    fn moves(&self) -> std::cell::Ref<'_, Vec<Move>> {
        self.fake.moves.borrow()
    }

    fn say(&self, at: usize, output: Output, cx: &mut TestAppContext) {
        let _ = self.moves()[at].output.unbounded_send(output);
        testing::settle(&cx.executor());
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.folder.path().join(name);

        std::fs::write(&path, bytes).unwrap_or_else(|error| panic!("{error}"));
        path
    }

    fn store(&self) -> PathBuf {
        self.folder.path().join("transfers.json")
    }

    fn upload(&self, dir: &str, paths: &[PathBuf], cx: &mut TestAppContext) -> usize {
        let count = self
            .queue
            .update(cx, |queue, cx| queue.upload(SERVER, dir, paths, cx));

        testing::settle(&cx.executor());
        count
    }

    fn status(&self, at: usize, cx: &TestAppContext) -> Status {
        self.queue
            .read_with(cx, |queue, _| queue.transfers[at].status)
    }
}

fn harness_with(local_rsync: &'static str, remote_rsync: bool, cx: &mut TestAppContext) -> Harness {
    cx.update(|cx| testing::app(Locale::En, cx));

    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let fake = Rc::new(Fake {
        local_rsync,
        remote_rsync,
        moves: RefCell::default(),
        probes: RefCell::default(),
    });
    let agent = Agent::new();
    let store = TransferStore::open(&folder.path().join("transfers.json"));
    let deps = Deps {
        spawner: fake.clone(),
        remote: agent.shared(),
        resolve: Rc::new(|id, _| {
            (id == SERVER).then(|| Reach {
                program: SSH.to_owned(),
                args: vec!["-F".to_owned(), CONFIG.to_owned(), format!("pupitre-{id}")],
            })
        }),
        rsync_candidates: vec!["rsync".to_owned()],
        store: Some(store),
    };
    let queue = cx.new(|cx| Transfers::new(deps, cx));
    let landed: Rc<RefCell<Vec<String>>> = Rc::default();
    let seen = landed.clone();

    cx.update(|cx| {
        cx.subscribe(&queue, move |_, event: &Landed, _| {
            seen.borrow_mut().push(event.remote_path.clone());
        })
        .detach();
    });

    Harness {
        fake,
        agent,
        queue,
        folder,
        landed,
    }
}

fn harness(cx: &mut TestAppContext) -> Harness {
    harness_with("rsync  version 3.4.1  protocol version 32", true, cx)
}

#[gpui::test]
fn an_upload_runs_rsync_on_the_app_configuration(cx: &mut TestAppContext) {
    let h = harness(cx);
    let dump = h.file("shop.sql", b"CREATE TABLE shop;");

    assert_eq!(h.upload("dumps", std::slice::from_ref(&dump), cx), 1);

    let moves = h.moves();

    assert_eq!(moves.len(), 1);
    assert_eq!(moves[0].command, "rsync");
    assert_eq!(moves[0].args[1], format!("{SSH} -F \"{CONFIG}\""));
    assert_eq!(
        moves[0].args[moves[0].args.len() - 2..],
        [
            dump.display().to_string(),
            "pupitre-srv-1:/home/dev/dumps/shop.sql".to_owned()
        ]
    );
    drop(moves);

    h.queue.read_with(cx, |queue, _| {
        let transfer = &queue.transfers[0];

        assert_eq!(transfer.status, Status::Running);
        assert_eq!(transfer.direction, Direction::Upload);
        assert_eq!(transfer.total, Some(18));
        assert_eq!(transfer.attempt, 1);
    });
}

#[gpui::test]
fn a_remote_path_that_is_absolute_or_climbs_is_refused(cx: &mut TestAppContext) {
    let h = harness(cx);
    let dump = h.file("shop.sql", b"x");

    for dir in ["/etc", "dumps/../.."] {
        assert_eq!(h.upload(dir, std::slice::from_ref(&dump), cx), 0);
        assert!(h.queue.read_with(cx, |queue, _| matches!(
            queue.problem,
            Some(Failure::RemotePath)
        )));
    }

    assert!(h.moves().is_empty());
}

#[gpui::test]
fn a_local_path_that_is_relative_or_gone_is_refused(cx: &mut TestAppContext) {
    let h = harness(cx);

    assert_eq!(h.upload("dumps", &[PathBuf::from("shop.sql")], cx), 0);
    assert!(h.queue.read_with(cx, |queue, _| matches!(
        queue.problem,
        Some(Failure::LocalPath)
    )));

    assert_eq!(
        h.upload("dumps", &[h.folder.path().join("gone.sql")], cx),
        0
    );
    assert!(h.queue.read_with(cx, |queue, _| matches!(
        &queue.problem,
        Some(Failure::LocalMissing { name }) if name == "gone.sql"
    )));
}

#[gpui::test]
fn a_server_the_configuration_does_not_know_is_refused(cx: &mut TestAppContext) {
    let h = harness(cx);
    let dump = h.file("shop.sql", b"x");
    let count = h
        .queue
        .update(cx, |queue, cx| queue.upload("srv-9", "", &[dump], cx));

    assert_eq!(count, 0);
    assert!(h.queue.read_with(cx, |queue, _| matches!(
        queue.problem,
        Some(Failure::ServerUnknown)
    )));
}

#[gpui::test]
fn progress_is_tracked_then_done_lands_the_upload(cx: &mut TestAppContext) {
    let h = harness(cx);
    let dump = h.file("shop.sql", &[0; 200]);

    h.upload("dumps", &[dump], cx);
    h.say(
        0,
        Output::Out("        100  50%   12.34MB/s    0:00:07  ".to_owned()),
        cx,
    );

    h.queue.read_with(cx, |queue, _| {
        let transfer = &queue.transfers[0];

        assert_eq!(transfer.done, 100);
        assert_eq!(transfer.rate, Some(12_340_000));
        assert_eq!(transfer.remaining, Some(7));
        assert_eq!(transfer.percent(), Some(50));
    });

    h.say(0, Output::Exit(Some(0)), cx);

    h.queue.read_with(cx, |queue, _| {
        let transfer = &queue.transfers[0];

        assert_eq!(transfer.status, Status::Done);
        assert_eq!(transfer.done, 200);
    });
    assert_eq!(*h.landed.borrow(), ["dumps/shop.sql"]);

    cx.executor().advance_clock(LINGER);
    testing::settle(&cx.executor());

    assert!(h.queue.read_with(cx, |queue, _| queue.transfers.is_empty()));
}

#[gpui::test]
fn progress_is_redrawn_four_times_a_second_at_most(cx: &mut TestAppContext) {
    let h = harness(cx);
    let dump = h.file("shop.sql", &[0; 200]);
    let redrawn = Rc::new(RefCell::new(0));
    let counted = redrawn.clone();
    let _watch = cx.update(|cx| cx.observe(&h.queue, move |_, _| *counted.borrow_mut() += 1));

    h.upload("dumps", &[dump], cx);
    *redrawn.borrow_mut() = 0;

    for done in [20, 40, 60, 80] {
        h.say(
            0,
            Output::Out(format!(
                "        {done}  {}%   1.00MB/s    0:00:01  ",
                done / 2
            )),
            cx,
        );
    }

    assert_eq!(*redrawn.borrow(), 0);
    assert_eq!(
        h.queue.read_with(cx, |queue, _| queue.transfers[0].done),
        80
    );

    cx.executor().advance_clock(PROGRESS_EVERY);
    testing::settle(&cx.executor());

    assert_eq!(*redrawn.borrow(), 1);
}

#[gpui::test]
fn only_two_run_at_a_time_the_others_wait(cx: &mut TestAppContext) {
    let h = harness(cx);
    let files: Vec<PathBuf> = ["a", "b", "c"]
        .iter()
        .map(|name| h.file(name, b"x"))
        .collect();

    h.upload("", &files, cx);

    assert_eq!(h.moves().len(), 2);
    assert_eq!(h.status(2, cx), Status::Queued);

    h.say(0, Output::Exit(Some(0)), cx);

    assert_eq!(h.moves().len(), 3);
    assert_eq!(h.status(2, cx), Status::Running);
}

#[gpui::test]
fn a_dropped_connection_is_retried_with_a_growing_wait_then_given_up(cx: &mut TestAppContext) {
    let h = harness(cx);
    let dump = h.file("shop.sql", b"x");

    h.upload("", &[dump], cx);

    for attempt in 1..MAX_ATTEMPTS {
        h.say(attempt as usize - 1, Output::Exit(Some(255)), cx);

        h.queue.read_with(cx, |queue, _| {
            let transfer = &queue.transfers[0];

            assert_eq!(transfer.status, Status::Queued);
            assert!(matches!(transfer.error, Some(Failure::Retrying { attempt: said }) if said == attempt));
        });

        cx.executor()
            .advance_clock(backoff(attempt) - Duration::from_millis(1));
        testing::settle(&cx.executor());
        assert_eq!(h.moves().len(), attempt as usize);

        cx.executor().advance_clock(Duration::from_millis(1));
        testing::settle(&cx.executor());
        assert_eq!(h.moves().len(), attempt as usize + 1);
    }

    h.say(MAX_ATTEMPTS as usize - 1, Output::Exit(Some(255)), cx);

    h.queue.read_with(cx, |queue, _| {
        let transfer = &queue.transfers[0];

        assert_eq!(transfer.status, Status::Failed);
        assert!(matches!(transfer.error, Some(Failure::Network)));
    });
}

#[gpui::test]
fn any_other_code_fails_without_retrying(cx: &mut TestAppContext) {
    let h = harness(cx);
    let dump = h.file("shop.sql", b"x");

    h.upload("", &[dump], cx);
    h.say(
        0,
        Output::Err("rsync: some files vanished\n".to_owned()),
        cx,
    );
    h.say(0, Output::Exit(Some(23)), cx);

    h.queue.read_with(cx, |queue, _| {
        let transfer = &queue.transfers[0];

        assert_eq!(transfer.status, Status::Failed);
        assert!(matches!(&transfer.error, Some(Failure::Partial { name }) if name == "shop.sql"));
    });
    assert_eq!(h.moves().len(), 1);
}

fn stored(h: &Harness) -> serde_json::Value {
    let text = std::fs::read_to_string(h.store()).unwrap_or_else(|error| panic!("{error}"));

    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}"))
}

#[gpui::test]
fn cancelling_kills_the_process_and_forgets_the_transfer(cx: &mut TestAppContext) {
    let h = harness(cx);
    let dump = h.file("shop.sql", b"x");

    h.upload("", &[dump], cx);
    assert_eq!(stored(&h)["transfers"].as_array().map(Vec::len), Some(1));

    let id = h
        .queue
        .read_with(cx, |queue, _| queue.transfers[0].id.clone());

    h.queue.update(cx, |queue, cx| queue.cancel(&id, cx));
    testing::settle(&cx.executor());

    assert_eq!(h.status(0, cx), Status::Cancelled);
    assert_eq!(stored(&h)["transfers"].as_array().map(Vec::len), Some(0));
}

#[gpui::test]
fn a_pause_kills_and_a_resume_starts_again(cx: &mut TestAppContext) {
    let h = harness(cx);
    let dump = h.file("shop.sql", b"x");

    h.upload("", &[dump], cx);

    let id = h
        .queue
        .read_with(cx, |queue, _| queue.transfers[0].id.clone());

    h.queue.update(cx, |queue, cx| queue.pause(&id, cx));
    testing::settle(&cx.executor());
    assert_eq!(h.status(0, cx), Status::Paused);

    h.queue.update(cx, |queue, cx| queue.resume(&id, cx));
    testing::settle(&cx.executor());

    assert_eq!(h.status(0, cx), Status::Running);
    assert_eq!(h.moves().len(), 2);
    assert_eq!(
        h.queue.read_with(cx, |queue, _| queue.transfers[0].attempt),
        2
    );
}

#[gpui::test]
fn without_rsync_on_the_server_scp_goes_and_the_digest_is_checked(cx: &mut TestAppContext) {
    let h = harness_with("rsync  version 3.4.1  protocol version 32", false, cx);
    let dump = h.file("shop.sql", b"CREATE TABLE shop;");

    h.agent.on_server.replace("0".repeat(64));
    h.upload("dumps", &[dump], cx);

    assert_eq!(h.moves()[0].command, "scp");
    assert_eq!(h.moves()[0].args[..4], ["-S", SSH, "-F", CONFIG]);
    assert_eq!(
        h.queue.read_with(cx, |queue, _| queue.transfers[0].tool),
        Tool::Scp
    );

    h.say(0, Output::Exit(Some(0)), cx);

    h.queue.read_with(cx, |queue, _| {
        let transfer = &queue.transfers[0];

        assert_eq!(transfer.status, Status::Failed);
        assert!(matches!(&transfer.error, Some(Failure::Mismatch { name }) if name == "shop.sql"));
    });
}

#[gpui::test]
fn openrsync_here_falls_back_to_scp(cx: &mut TestAppContext) {
    let h = harness_with("openrsync: protocol version 29", true, cx);
    let dump = h.file("shop.sql", b"x");

    h.upload("", &[dump], cx);

    assert_eq!(h.moves()[0].command, "scp");
}

#[gpui::test]
fn the_server_is_asked_for_rsync_once_per_session(cx: &mut TestAppContext) {
    let h = harness(cx);
    let files: Vec<PathBuf> = ["a", "b"].iter().map(|name| h.file(name, b"x")).collect();

    h.upload("", &files[..1], cx);
    h.say(0, Output::Exit(Some(0)), cx);
    h.upload("", &files[1..], cx);

    let asked = h
        .fake
        .probes
        .borrow()
        .iter()
        .filter(|(command, _)| command == SSH)
        .count();

    assert_eq!(asked, 1);
}

#[gpui::test]
fn a_download_goes_under_its_remote_name_into_the_folder_picked(cx: &mut TestAppContext) {
    let h = harness(cx);
    let into = h.folder.path().to_path_buf();

    let started = h.queue.update(cx, |queue, cx| {
        queue.download(SERVER, "projects/atlas/.env", into.clone(), cx)
    });

    testing::settle(&cx.executor());
    drop(started);

    h.queue.read_with(cx, |queue, _| {
        let transfer = &queue.transfers[0];

        assert_eq!(transfer.direction, Direction::Download);
        assert_eq!(transfer.local_path, into.join(".env"));
        assert_eq!(transfer.total, Some(10));
    });
    assert_eq!(
        h.moves()[0].args[h.moves()[0].args.len() - 2..],
        [
            "pupitre-srv-1:/home/dev/projects/atlas/.env".to_owned(),
            into.join(".env").display().to_string()
        ]
    );
}

#[gpui::test]
fn what_is_left_is_kept_and_read_back_paused(cx: &mut TestAppContext) {
    let h = harness(cx);
    let dump = h.file("shop.sql", b"x");

    h.upload("dumps", std::slice::from_ref(&dump), cx);
    h.say(
        0,
        Output::Out("          1 100%   1.00kB/s    0:00:01  ".to_owned()),
        cx,
    );

    let deps = Deps {
        spawner: h.fake.clone(),
        remote: h.agent.shared(),
        resolve: Rc::new(|_, _| None),
        rsync_candidates: Vec::new(),
        store: Some(TransferStore::open(&h.store())),
    };
    let again = cx.new(|cx| Transfers::new(deps, cx));

    again.read_with(cx, |queue, _| {
        let transfer = &queue.transfers[0];

        assert_eq!(transfer.status, Status::Paused);
        assert_eq!(transfer.remote_path, "dumps/shop.sql");
        assert_eq!(transfer.local_path, dump);
    });
}

#[gpui::test]
fn only_a_settled_transfer_is_dismissed(cx: &mut TestAppContext) {
    let h = harness(cx);
    let dump = h.file("shop.sql", b"x");

    h.upload("", &[dump], cx);

    let id = h
        .queue
        .read_with(cx, |queue, _| queue.transfers[0].id.clone());

    h.queue.update(cx, |queue, cx| queue.dismiss(&id, cx));
    assert_eq!(h.queue.read_with(cx, |queue, _| queue.transfers.len()), 1);

    h.say(0, Output::Exit(Some(1)), cx);
    h.queue.update(cx, |queue, cx| queue.dismiss(&id, cx));
    assert!(h.queue.read_with(cx, |queue, _| queue.transfers.is_empty()));
}
