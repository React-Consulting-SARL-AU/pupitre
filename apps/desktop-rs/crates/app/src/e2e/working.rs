//! Steps 5 to 8 and 12: what a hardened server is used for, then taken apart, through the screens' stores.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{AppContext, Entity, TestAppContext};
use terminal::run::TabKind;
use terminal::screen::Size;
use terminal::tab::{Status, TerminalTab};
use terminal::view::TerminalEvent;

use super::{Pump, Trial, read};
use crate::runtime::Runtime;
use crate::stores::snapshot::Snapshot;
use crate::views::backups;
use crate::views::backups::store::{BackupsPage, Revert, Run as BackupRun};
use crate::views::files::paths::under;
use crate::views::forwards::store::{Forwards, Opening};
use crate::views::project::{Gesture, ProjectPage};
use crate::views::project_add::ProjectAdd;
use crate::views::project_add::store::{Run, SourceKind};
use crate::views::servers::ServersArea;
use crate::views::services::ServicesStore;
use crate::views::terminals::{ConsoleTarget, Consoles, Terminals};
use crate::views::updates::store::AgentUpdate;
use crate::views::{files, transfers};
use data::backup::{BackupConnectionInput, BackupStorage};

const MINUTE: Duration = Duration::from_secs(60);
pub const PROJECT: &str = "hello";
const REPO: &str = "git://127.0.0.1/hello.git";

fn debug<T: std::fmt::Debug>(value: &T) -> String {
    format!("{value:?}")
}

fn short(text: &str) -> &str {
    &text[..text.len().min(1500)]
}

/// Outside the app: what a person checks on the server with their own shell.
pub fn on_server(trial: &Trial, script: &str) -> String {
    let out = std::process::Command::new("docker")
        .args(["exec", &trial.container, "sh", "-c", script])
        .output();

    match out {
        Ok(out) => format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
        .trim()
        .to_owned(),
        Err(error) => error.to_string(),
    }
}

/// A repository served by `git daemon` on the server's loopback, set up by hand as its owner would.
fn serve_repository(trial: &Trial) {
    let bare = trial.root.join("repo").join("hello.git");
    let copied = std::process::Command::new("docker")
        .args([
            "cp",
            &bare.display().to_string(),
            &format!("{}:/srv/hello.git", trial.container),
        ])
        .status();

    trial.note(format!("5. repository copied: {copied:?}"));
    trial.note(format!(
        "5. git daemon: {}",
        on_server(
            trial,
            "mkdir -p /srv/git && mv /srv/hello.git /srv/git/ && chown -R root:root /srv/git && chmod -R a+rX /srv/git && \
             systemd-run --unit trial-git git daemon --reuseaddr --base-path=/srv/git --export-all \
             --listen=127.0.0.1 /srv/git && sleep 1 && git ls-remote git://127.0.0.1/hello.git"
        )
    ));
}

fn project_state(id: &str, cx: &mut TestAppContext) -> Option<String> {
    cx.update(|cx| {
        Snapshot::get(cx)
            .read(cx)
            .project(Some(id), PROJECT)
            .map(|project| debug(&project.state))
    })
}

fn reread(cx: &mut TestAppContext) {
    cx.update(|cx| Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx)));
}

/// Waits for the snapshot to say `state`, rereading it as the beat would.
fn until_state(id: &str, state: &str, pump: &mut Pump, cx: &mut TestAppContext) -> Duration {
    let mut last = Instant::now();

    reread(cx);

    pump.until(cx, state, 3 * MINUTE, |cx| {
        if last.elapsed() > Duration::from_secs(2) {
            last = Instant::now();
            reread(cx);
        }

        project_state(id, cx).filter(|held| held == state).map(drop)
    })
    .1
}

/// Step 5: Add a project from a Git address, started at once, then the gestures of its page.
pub fn project(trial: &Trial, id: &str, pump: &mut Pump, cx: &mut TestAppContext) {
    reread(cx);
    pump.for_a_while(cx, Duration::from_secs(3));

    if project_state(id, cx).is_none() {
        add_project(trial, pump, cx);
    } else {
        trial.note("5. the project is there from an earlier run: its add is not repeated");
    }

    use_project(trial, id, pump, cx);
}

fn add_project(trial: &Trial, pump: &mut Pump, cx: &mut TestAppContext) {
    serve_repository(trial);

    let form = cx
        .update(ProjectAdd::get)
        .unwrap_or_else(|| panic!("no active server"));

    pump.until(cx, "the known projects", MINUTE, |cx| {
        form.read_with(cx, |form, _| form.known.ready().map(drop))
    });
    form.update(cx, |form, cx| {
        form.set_kind(SourceKind::Git, cx);
        form.set_source(REPO.to_owned(), cx);
        form.detect(cx);
    });

    let (detected, took) = pump.until(cx, "the detection", MINUTE, |cx| {
        form.read_with(cx, |form, _| match &form.detection {
            crate::views::project_add::store::Detection::Read { result, .. } => Some(debug(result)),
            crate::views::project_add::store::Detection::Failed { error } => {
                Some(format!("FAILED {error:?}"))
            }
            _ => None,
        })
    });

    trial.note(format!("5. detection in {took:?}: {}", short(&detected)));

    let draft = form.read_with(cx, |form, _| debug(&form.draft));

    trial.note(format!("5. draft: {}", short(&draft)));
    form.update(cx, |form, cx| {
        if form.draft.name.is_empty() {
            form.set_name(PROJECT.to_owned(), cx);
        }

        form.set_start_now(true, cx);
    });

    let ready = form.read_with(cx, |form, _| form.ready());

    trial.note(format!("5. ready to add: {ready}"));
    assert!(ready, "the form is not ready: {draft}");

    form.update(cx, |form, cx| form.launch(cx));

    let (run, took) = pump.until(cx, "the project run", 10 * MINUTE, |cx| {
        form.read_with(cx, |form, _| match &form.run {
            Run::Done { name, state, url } => Some(format!("done {name} {state:?} {url:?}")),
            Run::Failed { phase, error } => Some(format!("failed at {phase:?}: {error:?}")),
            Run::Idle | Run::Running => None,
        })
    });
    pump.for_a_while(cx, Duration::from_secs(6));

    let (phases, logs) = form.read_with(cx, |form, _| (debug(&form.phases), form.logs.clone()));

    trial.note(format!("5. add ran in {took:?}: {run}"));
    trial.note(format!("5. phases: {}", short(&phases)));
    trial.note(format!(
        "5. journal followed by the form: {} lines, last {:?}",
        logs.len(),
        logs.last()
    ));
}

fn use_project(trial: &Trial, id: &str, pump: &mut Pump, cx: &mut TestAppContext) {
    let online = until_state(id, "Online", pump, cx);
    let project = cx.update(|cx| debug(&Snapshot::get(cx).read(cx).project(Some(id), PROJECT)));

    trial.note(format!(
        "5. online in the snapshot after {online:?}: {}",
        short(&project)
    ));
    trial.note(format!(
        "5. on the server: {}",
        on_server(
            trial,
            "ps -eo pid,ppid,rss,args | grep -E 'node|HELLO' | grep -v grep; sudo -u dev tmux ls"
        )
    ));

    let client = cx.update(|cx| Runtime::client(cx));
    let server = id.to_owned();
    let page = cx.new(|cx| ProjectPage::new(client, server, PROJECT.to_owned(), cx));

    gesture(trial, &page, Gesture::Restart, pump, cx);
    until_state(id, "Online", pump, cx);
    trial.note(format!(
        "5. after restart: {}",
        on_server(
            trial,
            "ps -eo pid,ppid,rss,args | grep -E 'node' | grep -v grep"
        )
    ));

    gesture(trial, &page, Gesture::Stop, pump, cx);
    until_state(id, "Stopped", pump, cx);
    trial.note(format!(
        "5. after stop (detached child must be gone): [{}]",
        on_server(
            trial,
            "ps -eo pid,ppid,rss,args | grep -E 'node' | grep -v grep"
        )
    ));

    gesture(trial, &page, Gesture::Start, pump, cx);
    until_state(id, "Online", pump, cx);
}

fn gesture(
    trial: &Trial,
    page: &Entity<ProjectPage>,
    gesture: Gesture,
    pump: &mut Pump,
    cx: &mut TestAppContext,
) {
    page.update(cx, |page, cx| page.act(gesture, None, cx));

    let (problem, took) = pump.until(cx, "the gesture", 3 * MINUTE, |cx| {
        page.read_with(cx, |page, _| {
            page.busy.is_none().then(|| debug(&page.problem))
        })
    });

    trial.note(format!(
        "5. {gesture:?} answered in {took:?}, problem {problem}"
    ));
}

fn screen_text(tab: &Entity<TerminalTab>, cx: &mut TestAppContext) -> String {
    tab.read_with(cx, |tab, cx| tab.view().read(cx).screen().text())
}

fn typed(tab: &Entity<TerminalTab>, text: &str, cx: &mut TestAppContext) {
    let view = tab.read_with(cx, |tab, _| tab.view().clone());
    let bytes = text.as_bytes().to_vec();

    view.update(cx, |_, cx| cx.emit(TerminalEvent::Input(bytes)));
}

fn until_on_screen(
    tab: &Entity<TerminalTab>,
    mark: &str,
    pump: &mut Pump,
    cx: &mut TestAppContext,
) -> Duration {
    pump.until(cx, mark, 3 * MINUTE, |cx| {
        screen_text(tab, cx).contains(mark).then_some(())
    })
    .1
}

/// Step 6: a shell tab over tmux control mode, then the process console.
pub fn terminals(trial: &Trial, id: &str, pump: &mut Pump, cx: &mut TestAppContext) {
    let terminals = cx.update(Terminals::get);
    let opened = Instant::now();
    let tab_id = terminals.update(cx, |terminals, cx| {
        terminals.open(None, TabKind::Shell, None, cx)
    });
    let (tab, _) = pump.until(cx, "the tab", MINUTE, |cx| {
        terminals.read_with(cx, |terminals, _| terminals.tab(&tab_id).cloned())
    });
    let (status, _) = pump.until(cx, "the tab open", MINUTE, |cx| {
        tab.read_with(cx, |tab, _| match tab.status() {
            Status::Opening => None,
            other => Some(debug(other)),
        })
    });

    trial.note(format!(
        "6. shell tab {status} after {:?}",
        opened.elapsed()
    ));

    typed(&tab, "echo mark-$((6*7))\r", cx);
    trial.note(format!(
        "6. input echoed in {:?}",
        until_on_screen(&tab, "mark-42", pump, cx)
    ));
    trial.note(format!(
        "6. tmux while the tab is open ({:?}): {}",
        tab.read_with(cx, |tab, _| tab.session_name().map(str::to_owned)),
        on_server(trial, "sudo -u dev tmux ls")
    ));

    let view = tab.read_with(cx, |tab, _| tab.view().clone());

    view.update(cx, |_, cx| {
        cx.emit(TerminalEvent::Resize(Size {
            cols: 120,
            rows: 40,
        }))
    });
    pump.for_a_while(cx, Duration::from_millis(500));
    typed(&tab, "echo size-$(stty size | tr ' ' x)\r", cx);
    until_on_screen(&tab, "size-", pump, cx);
    pump.for_a_while(cx, Duration::from_millis(500));

    let size_line = screen_text(&tab, cx)
        .lines()
        .rfind(|line| line.contains("size-") && !line.contains("stty"))
        .unwrap_or_default()
        .to_owned();

    trial.note(format!(
        "6. after resize to 40x120 the shell says: {size_line}"
    ));

    on_server(
        trial,
        "head -c 8000000 /dev/urandom | base64 > /home/dev/big.txt; chown dev /home/dev/big.txt",
    );

    let size = on_server(trial, "stat -c %s /home/dev/big.txt");
    let start = Instant::now();

    typed(&tab, "cat ~/big.txt; echo cat-done-$((1+1))\r", cx);

    let took = until_on_screen(&tab, "cat-done-2", pump, cx);
    let bytes: f64 = size.parse().unwrap_or_default();

    trial.note(format!(
        "6. cat of {size} bytes in {took:?} ({:.1} MB/s), total {:?}",
        bytes / took.as_secs_f64() / 1e6,
        start.elapsed()
    ));

    let session = tab.read_with(cx, |tab, _| tab.session_name().map(str::to_owned));
    let status = tab.read_with(cx, |tab, _| debug(tab.status()));

    trial.note(format!(
        "6. after the cat the tab is {status}, tmux ({session:?}): {}",
        on_server(trial, "sudo -u dev tmux ls")
    ));
    typed(&tab, "echo still-$((2*21))\r", cx);
    pump.for_a_while(cx, Duration::from_secs(3));
    trial.note(format!(
        "6. typing after the cat reaches the shell: {}",
        screen_text(&tab, cx).contains("still-42")
    ));
    terminals.update(cx, |terminals, cx| terminals.close(&tab_id, false, cx));
    pump.for_a_while(cx, Duration::from_secs(4));
    trial.note(format!(
        "6. tmux after close: {}",
        on_server(trial, "sudo -u dev tmux ls 2>&1")
    ));

    let process = cx.update(|cx| {
        Snapshot::get(cx)
            .read(cx)
            .project(Some(id), PROJECT)
            .and_then(|project| project.processes.first().map(|process| process.id.clone()))
    });
    let Some(process) = process else {
        trial.note("6. console: no process in the snapshot");
        return;
    };
    let consoles = cx.update(Consoles::get);
    let target = ConsoleTarget {
        server: id.to_owned(),
        project: PROJECT.to_owned(),
        process,
    };
    let console = consoles.update(cx, |consoles, cx| consoles.open(target, cx));
    let (state, took) = pump.until(cx, "the console", MINUTE, |cx| {
        consoles.read_with(cx, |consoles, _| {
            consoles
                .state(&console)
                .filter(|state| !debug(state).starts_with("Opening"))
                .map(debug)
        })
    });

    trial.note(format!("6. console {state} after {took:?}"));

    if let Some(tab) = consoles.read_with(cx, |consoles, _| consoles.tab(&console).cloned()) {
        let seen = until_on_screen(&tab, "tick", pump, cx);

        trial.note(format!(
            "6. console shows the process ticking after {seen:?}"
        ));
    }

    consoles.update(cx, |consoles, cx| consoles.close(&console, cx));
}

/// Step 7: the files screen's gestures, then a transfer each way.
pub fn files(trial: &Trial, id: &str, pump: &mut Pump, cx: &mut TestAppContext) {
    let store = cx.update(files::store);

    store.update(cx, |files, cx| files.open(id.to_owned(), None, cx));

    let (folder, took) = pump.until(cx, "the listing", MINUTE, |cx| {
        store.read_with(cx, |files, _| files.listing.path().map(str::to_owned))
    });

    pump.for_a_while(cx, Duration::from_secs(1));
    trial.note(format!("7. listing of {folder:?} in {took:?}"));

    let made = store.update(cx, |files, cx| files.make_file("notes.txt", cx));
    let (problem, _) = super::story::awaited_task(cx, pump, "the new file", made);

    trial.note(format!("7. file made: problem {problem:?}"));

    let path = under(&folder, "notes.txt");

    store.update(cx, |files, cx| files.show(path.clone(), cx));
    pump.for_a_while(cx, Duration::from_secs(2));
    let written = format!("written by the app at {:?}\n", Instant::now());
    let expected = written.trim().to_owned();

    store.update(cx, |files, cx| {
        files.edit(written, cx);
        files.save(cx);
    });

    let (on_disk, took) = pump.until(cx, "the save", MINUTE, |_| {
        let held = on_server(trial, "cat /home/dev/notes.txt");

        (held == expected).then_some(held)
    });

    trial.note(format!(
        "7. saved in {took:?}: {on_disk}; {}",
        on_server(trial, "ls -l /home/dev/notes.txt")
    ));

    let renamed = store.update(cx, |files, cx| {
        files.rename(path.clone(), "renamed.txt", cx)
    });
    let (problem, _) = super::story::awaited_task(cx, pump, "the rename", renamed);

    trial.note(format!(
        "7. renamed: problem {problem:?}; {}",
        on_server(trial, "ls /home/dev | tr '\\n' ' '")
    ));

    let moved = under(&folder, "renamed.txt");

    store.update(cx, |files, cx| files.remove(moved, false, cx));
    pump.for_a_while(cx, Duration::from_secs(2));
    trial.note(format!(
        "7. after delete: {}",
        on_server(trial, "ls /home/dev | tr '\\n' ' '")
    ));

    let queue = cx.update(transfers::queue);
    let local = trial.root.join("tmp").join("upload.bin");
    let back = trial.root.join("tmp").join("download.bin");

    std::fs::write(&local, vec![7u8; 5_000_000]).unwrap_or_else(|error| panic!("{error}"));

    let start = Instant::now();
    let queued = queue.update(cx, |queue, cx| {
        queue.upload(id, "", std::slice::from_ref(&local), cx)
    });

    trial.note(format!(
        "7. upload queued {queued}, problem {:?}",
        queue.read_with(cx, |queue, _| queue.problem.is_some())
    ));

    pump.until(cx, "the upload", 3 * MINUTE, |_| {
        on_server(trial, "stat -c %s /home/dev/upload.bin 2>/dev/null")
            .eq("5000000")
            .then_some(())
    });
    trial.note(format!(
        "7. upload ({queued} queued) landed in {:?}",
        start.elapsed()
    ));
    pump.for_a_while(cx, Duration::from_secs(2));

    let start = Instant::now();
    let fetched = queue.update(cx, |queue, cx| {
        queue.download(id, "upload.bin", back.clone(), cx)
    });
    let _ = std::fs::remove_file(&back);

    let (done, queued_in) = super::story::awaited_task(cx, pump, "the download", fetched);

    pump.until(cx, "the downloaded file", 3 * MINUTE, |_| {
        std::fs::metadata(&back)
            .is_ok_and(|meta| meta.len() == 5_000_000)
            .then_some(())
    });
    trial.note(format!("7. download queued ({done}) in {queued_in:?}"));
    trial.note(format!(
        "7. download {done} in {:?}, {} bytes, same: {}",
        start.elapsed(),
        std::fs::metadata(&back)
            .map(|meta| meta.len())
            .unwrap_or_default(),
        std::fs::read(&back).ok() == std::fs::read(&local).ok()
    ));
    trial.note(format!(
        "7. transfers.json: {}",
        short(&read(&trial.folder.join("transfers.json")))
    ));
}

/// Step 8: a forward to the project's port, kept, then closed.
pub fn forwards(trial: &Trial, id: &str, pump: &mut Pump, cx: &mut TestAppContext) {
    let port = cx.update(|cx| {
        Snapshot::get(cx)
            .read(cx)
            .project(Some(id), PROJECT)
            .and_then(|project| project.processes.first().map(|process| process.last_port()))
            .filter(|port| *port > 0)
    });
    let Some(port) = port else {
        trial.note("8. no port in the snapshot to forward");
        return;
    };
    let store = cx.update(Forwards::get);
    let opening = Opening {
        local_port: None,
        prefer_remote: true,
        keep: false,
    };
    let opened = store.update(cx, |forwards, cx| {
        forwards.open(id, i64::from(port), Some("hello/dev"), opening, cx)
    });

    trial.note(format!("8. opened: {opened:?}"));

    let Ok(forward) = opened else {
        return;
    };
    let address = format!("http://127.0.0.1:{}/", forward.local_port);
    let (answer, took) = pump.until(cx, "the forwarded page", MINUTE, |_| {
        let out = std::process::Command::new("curl")
            .args(["-s", "-m", "2", &address])
            .output()
            .ok()?;

        let body = String::from_utf8_lossy(&out.stdout).to_string();

        body.contains("hello").then_some(body)
    });

    trial.note(format!(
        "8. {address} answers in {took:?}: {}",
        answer.trim()
    ));

    store.update(cx, |forwards, cx| forwards.keep(&forward.id, true, cx));
    trial.note(format!(
        "8. kept: {}",
        short(&read(&trial.folder.join("forwards.json")))
    ));
    store.update(cx, |forwards, cx| forwards.close(&forward.id, cx));
    pump.for_a_while(cx, Duration::from_secs(2));

    let after = std::process::Command::new("curl")
        .args([
            "-s",
            "-m",
            "2",
            "-o",
            "/dev/null",
            "-w",
            "%{http_code}",
            &address,
        ])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).to_string());

    trial.note(format!(
        "8. closed: list {:?}, {address} now {after:?}, forwards.json {}",
        store.read_with(cx, |forwards, _| forwards.list().len()),
        short(&read(&trial.folder.join("forwards.json")))
    ));
}

const PASSPHRASE: &str = "a trial passphrase that is long";

fn backup_state(page: &Entity<BackupsPage>, cx: &mut TestAppContext) -> (String, String) {
    page.read_with(cx, |page, _| {
        let run = match &page.run {
            BackupRun::Idle => "idle".to_owned(),
            BackupRun::Running => "running".to_owned(),
            BackupRun::Done(result) => format!("done {result:?}"),
            BackupRun::Failed(error) => format!("failed {error:?}"),
        };
        let revert = match &page.revert {
            Revert::Idle => "idle".to_owned(),
            Revert::Running { phase, .. } => format!("running {phase:?}"),
            Revert::Choosing { extra, .. } => format!("choosing {extra:?}"),
            Revert::Refused { problem, .. } => format!("refused {problem:?}"),
            Revert::Failed { phase, problem, .. } => format!("failed at {phase:?}: {problem:?}"),
            Revert::Done { result, .. } => format!("done {result:?}"),
        };

        (run, revert)
    })
}

/// Step 9: the bucket kept on this computer, the setup's Turn on with a first run, the console's list, a revert.
pub fn backups(trial: &Trial, id: &str, pump: &mut Pump, cx: &mut TestAppContext) {
    on_server(
        trial,
        "sed -i '/trial-marker/d' /home/dev/.gitconfig && echo '# trial-marker before' >> /home/dev/.gitconfig",
    );

    let client = cx.update(|cx| Runtime::client(cx));
    let console = cx.update(backups::console);
    let server = id.to_owned();
    let page = cx.new(|cx| BackupsPage::new(client, console, server, cx));
    let (module, took) = pump.until(cx, "core.backup's manifest", MINUTE, |cx| {
        page.read_with(cx, |page, cx| page.manifest(cx))
    });

    trial.note(format!("9. manifest of {} read in {took:?}", module.id));

    let connection = page.read_with(cx, |page, _| page.connection.clone());
    let input = BackupConnectionInput {
        storage: BackupStorage {
            endpoint: "https://127.0.0.1:9443".to_owned(),
            region: "auto".to_owned(),
            bucket: "trial-backups".to_owned(),
            prefix: "pupitre".to_owned(),
            path_style: true,
            access_key_id: "AKIAPUPITRETEST".to_owned(),
        },
        secret_access_key: Some("secret-of-the-test-bucket".to_owned()),
        passphrase: Some(PASSPHRASE.to_owned()),
    };

    connection.update(cx, |connection, cx| {
        connection.save(input, module, cx, |_| {})
    });

    let (held, took) = pump.until(cx, "the bucket kept", MINUTE, |cx| {
        connection.read_with(cx, |connection, _| {
            if let Some(problem) = &connection.problem {
                return Some(format!("refused {problem:?}"));
            }

            connection.view().map(|view| format!("kept {view:?}"))
        })
    });

    trial.note(format!("9. connection after {took:?}: {}", short(&held)));

    if held.starts_with("refused") {
        return;
    }

    page.update(cx, |page, cx| page.activate(true, cx));

    let (run, took) = pump.until(cx, "the first backup", 10 * MINUTE, |cx| {
        let (run, _) = backup_state(&page, cx);

        (run.starts_with("done") || run.starts_with("failed")).then_some(run)
    });
    let steps = page.read_with(cx, |page, _| debug(&page.steps));

    trial.note(format!("9. first backup after {took:?}: {}", short(&run)));
    trial.note(format!("9. steps: {}", short(&steps)));
    trial.note(format!("9. bucket: {}", fake_bucket()));

    page.update(cx, |page, cx| page.read_list(cx));

    let (listed, _) = pump.until(cx, "the console's list", MINUTE, |cx| {
        page.read_with(cx, |page, _| {
            page.list
                .as_ref()
                .map(|list| list.ready().to_vec())
                .filter(|list| !list.is_empty())
        })
    });

    trial.note(format!("9. console lists {} backup(s)", listed.len()));
    on_server(
        trial,
        "sed -i 's/trial-marker before/trial-marker after/' /home/dev/.gitconfig",
    );

    page.update(cx, |page, cx| {
        page.ask_revert(listed.first().cloned(), cx);
        page.revert_to(PASSPHRASE.to_owned(), false, cx);
    });

    let (revert, took) = pump.until(cx, "the revert", 15 * MINUTE, |cx| {
        let (_, revert) = backup_state(&page, cx);

        (!revert.starts_with("running") && revert != "idle").then_some(revert)
    });

    trial.note(format!("9. revert after {took:?}: {}", short(&revert)));

    if revert.starts_with("choosing") {
        page.update(cx, |page, cx| page.settle_extra(Vec::new(), cx));

        let (revert, took) = pump.until(cx, "the revert's data", 15 * MINUTE, |cx| {
            let (_, revert) = backup_state(&page, cx);

            (!revert.starts_with("running") && !revert.starts_with("choosing")).then_some(revert)
        });

        trial.note(format!("9. revert data after {took:?}: {}", short(&revert)));
    }

    trial.note(format!(
        "9. marker after the revert: {}",
        on_server(trial, "grep trial-marker /home/dev/.gitconfig")
    ));
}

fn fake_bucket() -> String {
    std::process::Command::new("curl")
        .args(["-s", "-k", "https://127.0.0.1:9443/__keys"])
        .output()
        .map(|out| {
            String::from_utf8_lossy(&out.stdout)
                .chars()
                .take(800)
                .collect()
        })
        .unwrap_or_default()
}

fn publish(trial: &Trial, version: &str) {
    let _ = std::fs::write(trial.root.join("platform").join("target"), version);
}

/// One offer taken as the banner takes it: the state read on the beat, then the upgrade, its migration and modules.
fn upgrade_to(trial: &Trial, version: &str, pump: &mut Pump, cx: &mut TestAppContext) -> String {
    publish(trial, version);

    let update = cx.update(AgentUpdate::get);
    let (offered, took) = pump.until(cx, "the offer", 3 * MINUTE, |cx| {
        update.read_with(cx, |update, _| {
            let held = debug(&update.state);

            held.contains(version).then_some(held)
        })
    });

    trial.note(format!(
        "10. offer of {version} read after {took:?}: {}",
        short(&offered)
    ));
    update.update(cx, |update, cx| update.upgrade_agent(cx));

    let (upgrade, took) = pump.until(cx, "the upgrade", 10 * MINUTE, |cx| {
        update.read_with(cx, |update, _| {
            let held = debug(&update.upgrade);

            (!held.starts_with("Running")).then_some(held)
        })
    });
    let (migration, journal) = update.read_with(cx, |update, _| {
        (debug(&update.migration), update.journal.clone())
    });

    trial.note(format!(
        "10. upgrade to {version} after {took:?}: {}",
        short(&upgrade)
    ));
    trial.note(format!(
        "10. migration {}; journal {:?}",
        short(&migration),
        journal
    ));

    pump.until(cx, "the modules", 10 * MINUTE, |cx| {
        update.read_with(cx, |update, _| (!update.modules.running()).then_some(()))
    });
    trial.note(format!(
        "10. modules {}; on the server: {}",
        short(&update.read_with(cx, |update, _| debug(&update.modules))),
        on_server(
            trial,
            "pupitred version; systemctl is-active pupitred; cat /etc/pupitre/migrations.json; ls /var/lib/pupitre"
        )
    ));

    upgrade
}

/// Step 10: a newer signed agent, then one that fails its hello and must roll back.
/// The app keeps the platform's latest release ten minutes, so each offer is read by a run of its own.
pub fn agent_update(trial: &Trial, version: &str, pump: &mut Pump, cx: &mut TestAppContext) {
    upgrade_to(trial, version, pump, cx);
    publish(trial, "");
}

/// Step 12: a module, the project, then the server itself.
pub fn removal(trial: &Trial, id: &str, module: &str, pump: &mut Pump, cx: &mut TestAppContext) {
    let services = cx.update(ServicesStore::get);

    services.update(cx, |store, cx| store.show(module, cx));
    pump.until(cx, "the service page", MINUTE, |cx| {
        services.read_with(cx, |store, _| store.open_module().map(drop))
    });
    services.update(cx, |store, cx| store.remove(cx));

    let quoted = format!("\"{module}\"");
    let mut last = Instant::now();
    let (_, took) = pump.until(cx, "the uninstall", 10 * MINUTE, |cx| {
        if last.elapsed() > Duration::from_secs(2) {
            last = Instant::now();
            reread(cx);
        }

        let listed = cx.update(|cx| {
            Snapshot::get(cx)
                .read(cx)
                .of(Some(id))
                .map(|snapshot| debug(&snapshot.services).contains(&quoted))
        });

        (listed == Some(false)).then_some(())
    });
    let problem = services.read_with(cx, |store, _| debug(&store.problem()));

    trial.note(format!(
        "12. uninstall {module}: gone from the snapshot after {took:?}, problem {problem}; {}",
        on_server(
            trial,
            "ls /home/dev/.local/bin /usr/local/bin 2>&1 | tr '\\n' ' '"
        )
    ));

    let client = cx.update(|cx| Runtime::client(cx));
    let page = cx.new(|cx| ProjectPage::new(client, id.to_owned(), PROJECT.to_owned(), cx));

    page.update(cx, |page, cx| page.remove(cx));
    pump.until(cx, "the project removal", 3 * MINUTE, |cx| {
        page.read_with(cx, |page, _| page.busy.is_none().then_some(()))
    });
    pump.for_a_while(cx, Duration::from_secs(3));
    trial.note(format!(
        "12. project removed: problem {:?}; server: {}",
        page.read_with(cx, |page, _| debug(&page.problem)),
        on_server(
            trial,
            "ls /home/dev/projects; sudo -u dev tmux ls 2>&1; ps -eo args | grep -c '[n]ode'"
        )
    ));

    let area = cx.update(ServersArea::get);
    let keys = trial.folder.join("keys");

    trial.note(format!("12. keys before: {:?}", list(&keys)));
    area.update(cx, |area, cx| area.remove(id, cx));
    pump.for_a_while(cx, Duration::from_secs(3));
    trial.note(format!("12. keys after: {:?}", list(&keys)));
    trial.note(format!(
        "12. servers.json after: {}",
        short(&read(&trial.folder.join("servers.json")))
    ));
    trial.note(format!(
        "12. ssh/config after:\n{}",
        read(&trial.folder.join("ssh").join("config"))
    ));
    trial.note(format!(
        "12. known_hosts after: [{}]",
        read(&trial.folder.join("ssh").join("known_hosts"))
    ));
}

fn list(folder: &PathBuf) -> Vec<String> {
    std::fs::read_dir(folder)
        .map(|entries| {
            entries
                .filter_map(|entry| {
                    entry
                        .ok()
                        .map(|entry| entry.file_name().to_string_lossy().to_string())
                })
                .collect()
        })
        .unwrap_or_default()
}
