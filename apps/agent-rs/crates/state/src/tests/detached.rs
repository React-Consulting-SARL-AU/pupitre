use std::sync::Arc;

use modtest::{FakeSys, Proc};

use super::*;

const TWO_PROJECTS: &str =
    "intranet|intranet|-|gradle|127.0.0.1|8080|-|./gradlew bootRun\nshop|shop|-|gradle|127.0.0.1|8090|-|./gradlew bootRun\n";

fn row(pid: i64, ppid: i64, user: &str, rss_mb: i64, etimes: i64, args: &str) -> Proc {
    Proc { pid, ppid, user: user.into(), rss: rss_mb * 1024, etimes, args: args.into(), ..Proc::default() }
}

fn marked(fake: &FakeSys, pid: i64, project: &str, process: &str) {
    let environ = format!("HOME=/home/dev\0PUPITRE=1\0PUPITRE_PROJECT={project}\0PUPITRE_PROCESS={process}\0PUPITRE_PORT=8080\0");

    fake.lock().files.insert(format!("/proc/{pid}/environ"), environ.into_bytes());
}

fn fixture() -> (FakeSys, Reader) {
    let fake = FakeSys::new();
    machine(&fake);

    {
        let mut state = fake.lock();
        state.files.insert(registry::DEFAULT_CONF.into(), TWO_PROJECTS.as_bytes().to_vec());
        state.dirs.insert("/home/dev/projects/intranet".into());
        state.dirs.insert("/home/dev/projects/shop".into());
        state.spawn(row(1, 0, "root", 8, 9000, "/sbin/init"));
        state.spawn(row(300, 1, "dev", 6, 9000, "tmux new-session -d -s pupitre"));
    }

    let reader = new_reader(&fake, Registry::new(), quick());

    (fake, reader)
}

/// The window's own tree: its shell, and the Gradle wrapper client the command started.
fn started(fake: &FakeSys, reader: &Reader, project: &str, first: i64) -> i64 {
    reader.up(project, "").unwrap();

    let mut state = fake.lock();
    let pane = state.windows[&format!("{project}/{project}")];
    state.spawn(row(pane, 300, "dev", 12, 600, "/bin/zsh"));
    state.spawn(row(first, pane, "dev", 100, 590, "java -cp gradle-wrapper.jar org.gradle.wrapper.GradleWrapperMain bootRun"));

    pane
}

fn detached(fake: &FakeSys, daemon: i64, app: i64, project: &str) {
    {
        let mut state = fake.lock();
        state.spawn(row(daemon, 1, "dev", 2048, 580, "java -Xmx2g org.gradle.launcher.daemon.bootstrap.GradleDaemon 9.1"));
        state.spawn(row(app, daemon, "dev", 3072, 570, "java -jar build/libs/app.jar"));
    }

    marked(fake, daemon, project, project);
    marked(fake, app, project, project);
}

fn ram(reader: &Reader, project: &str) -> i64 {
    process_of(&project_of(&reader.snapshot().projects.unwrap_or_default(), project), project).ram_mb
}

#[test]
fn a_detached_gradle_daemon_and_its_jvm_count_for_the_window_that_started_them() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    detached(&fake, 7100, 7200, "intranet");

    assert_eq!(ram(&reader, "intranet"), 12 + 100 + 2048 + 3072);
}

#[test]
fn two_projects_each_keep_their_own_detached_daemon() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    started(&fake, &reader, "shop", 6500);
    detached(&fake, 7100, 7200, "intranet");

    {
        let mut state = fake.lock();
        state.spawn(row(7500, 1, "dev", 1024, 400, "java org.gradle.launcher.daemon.bootstrap.GradleDaemon 9.1"));
        state.spawn(row(7600, 7500, "dev", 512, 390, "java -jar build/libs/shop.jar"));
    }
    marked(&fake, 7500, "shop", "shop");
    marked(&fake, 7600, "shop", "shop");

    assert_eq!(ram(&reader, "intranet"), 12 + 100 + 2048 + 3072);
    assert_eq!(ram(&reader, "shop"), 12 + 100 + 1024 + 512);
}

#[test]
fn a_child_carrying_its_own_marker_belongs_to_the_window_it_names() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    started(&fake, &reader, "shop", 6500);
    detached(&fake, 7100, 7200, "intranet");
    marked(&fake, 7200, "shop", "shop");

    assert_eq!(ram(&reader, "intranet"), 12 + 100 + 2048, "a daemon reused by another build keeps its own start");
    assert_eq!(ram(&reader, "shop"), 12 + 100 + 3072);
}

#[test]
fn an_orphan_without_a_marker_stays_unattributed() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    fake.lock().spawn(row(7100, 1, "dev", 2048, 580, "java org.gradle.launcher.daemon.bootstrap.GradleDaemon 9.1"));

    assert_eq!(ram(&reader, "intranet"), 12 + 100);
}

#[test]
fn a_marker_naming_a_window_that_is_not_open_attributes_nothing() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    detached(&fake, 7100, 7200, "gone");
    detached(&fake, 7300, 7400, "shop");

    assert_eq!(ram(&reader, "intranet"), 12 + 100);

    let table = reader.processes();
    let panes = reader.panes();
    assert_eq!(table.window(7200, &panes), "", "a removed project");
    assert_eq!(table.window(7400, &panes), "", "a declared project whose window is closed");
}

#[test]
fn another_accounts_process_is_never_read() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    fake.lock().spawn(row(7100, 1, "root", 2048, 580, "java -jar /opt/other.jar"));
    marked(&fake, 7100, "intranet", "intranet");

    assert_eq!(ram(&reader, "intranet"), 12 + 100);
}

#[test]
fn a_read_marker_is_kept_while_the_pid_keeps_its_start() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    detached(&fake, 7100, 7200, "intranet");

    assert_eq!(ram(&reader, "intranet"), 12 + 100 + 2048 + 3072);

    {
        let mut state = fake.lock();
        state.files.remove("/proc/7100/environ");
        state.files.remove("/proc/7200/environ");
    }

    assert_eq!(ram(&reader, "intranet"), 12 + 100 + 2048 + 3072, "the cache answers without a second read");
}

#[test]
fn a_reused_pid_is_read_again() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    started(&fake, &reader, "shop", 6500);
    detached(&fake, 7100, 7200, "intranet");

    assert_eq!(ram(&reader, "intranet"), 12 + 100 + 2048 + 3072);

    {
        let mut state = fake.lock();
        state.procs.remove(&7200);
        state.spawn(row(7100, 1, "dev", 256, 3, "java org.gradle.launcher.daemon.bootstrap.GradleDaemon 9.1"));
    }
    marked(&fake, 7100, "shop", "shop");

    assert_eq!(ram(&reader, "intranet"), 12 + 100, "the old daemon is gone");
    assert_eq!(ram(&reader, "shop"), 12 + 100 + 256, "the new process under the old pid is read for itself");
}

#[test]
fn a_detached_listener_holds_the_port_for_its_window() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    detached(&fake, 7100, 7200, "intranet");

    {
        let mut state = fake.lock();
        state.listen.insert(8085);
        state.replies.insert(
            "ss".into(),
            "LISTEN 0      511          127.0.0.1:8085          0.0.0.0:*    users:((\"java\",pid=7200,fd=41))\n".into(),
        );
    }

    let held = reader.holders(&reader.processes(), &reader.panes());

    assert_eq!(held.get(&8085).map(String::as_str), Some("intranet/intranet"));
}

fn signalled(fake: &FakeSys) -> Vec<String> {
    fake.lock().signals.clone()
}

#[test]
fn a_stop_terminates_the_detached_daemon_and_its_child() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    detached(&fake, 7100, 7200, "intranet");

    reader.down("intranet", "").unwrap();

    assert_eq!(signalled(&fake), ["TERM 7100", "TERM 7200"]);
    assert!(!fake.lock().alive(7100) && !fake.lock().alive(7200));
}

#[test]
fn a_daemon_still_under_its_client_is_terminated_once_the_stop_orphans_it() {
    let (fake, reader) = fixture();
    let pane = started(&fake, &reader, "intranet", 6100);

    {
        let mut state = fake.lock();
        state.spawn(row(7100, 6100, "dev", 2048, 580, "java -Xmx2g org.gradle.launcher.daemon.bootstrap.GradleDaemon 9.1"));
        state.spawn(row(7200, 7100, "dev", 3072, 570, "java -jar build/libs/app.jar"));
    }

    marked(&fake, 7100, "intranet", "intranet");
    marked(&fake, 7200, "intranet", "intranet");

    let orphaning = fake.clone();
    fake.lock().observe = Some(Arc::new(move |cmd: &sys::Command| {
        if cmd.argv.iter().any(|word| word == "kill-window") {
            let mut state = orphaning.lock();
            state.procs.remove(&pane);
            state.procs.remove(&6100);

            if let Some(daemon) = state.procs.get_mut(&7100) {
                daemon.ppid = 1;
            }
        }
    }));

    reader.down("intranet", "").unwrap();

    assert_eq!(signalled(&fake), ["TERM 7100", "TERM 7200"]);
}

#[test]
fn a_survivor_of_the_term_gets_the_kill() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    detached(&fake, 7100, 7200, "intranet");
    fake.lock().stubborn.insert(7100);

    reader.down("intranet", "").unwrap();

    assert_eq!(signalled(&fake), ["TERM 7100", "TERM 7200", "KILL 7100"]);
}

#[test]
fn a_pid_reused_between_the_capture_and_the_signal_is_spared() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    detached(&fake, 7100, 7200, "intranet");

    let swapped = fake.clone();
    fake.lock().observe = Some(Arc::new(move |cmd: &sys::Command| {
        if cmd.argv.iter().any(|word| word == "kill-window") {
            let mut state = swapped.lock();
            state.procs.remove(&7200);
            state.spawn(row(7100, 1, "dev", 64, 0, "/usr/bin/python3 -m http.server"));
        }
    }));

    reader.down("intranet", "").unwrap();

    assert!(signalled(&fake).is_empty(), "the new process under the old pid is not the one captured: {:?}", signalled(&fake));
    assert!(fake.lock().alive(7100));
}

#[test]
fn another_projects_detached_daemon_is_left_alone() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    started(&fake, &reader, "shop", 6500);
    detached(&fake, 7100, 7200, "intranet");
    detached(&fake, 7500, 7600, "shop");
    fake.lock().spawn(row(7900, 1, "dev", 32, 100, "/usr/bin/ssh-agent"));

    reader.down("intranet", "").unwrap();

    assert_eq!(signalled(&fake), ["TERM 7100", "TERM 7200"]);
    assert!(fake.lock().alive(7500) && fake.lock().alive(7600) && fake.lock().alive(7900));
}

#[test]
fn a_daemon_started_from_a_terminal_is_neither_counted_nor_stopped() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    fake.lock().spawn(row(7100, 1, "dev", 2048, 580, "java org.gradle.launcher.daemon.bootstrap.GradleDaemon 9.1"));

    let environ = "PUPITRE_PROJECT=intranet\0PUPITRE_PROCESS=intranet\0_PUPITRE_ENV_KEYS=PUPITRE PUPITRE_PROCESS PUPITRE_PROJECT\0";
    fake.lock().files.insert("/proc/7100/environ".into(), environ.as_bytes().to_vec());

    assert_eq!(ram(&reader, "intranet"), 12 + 100);

    reader.down("intranet", "").unwrap();

    assert!(signalled(&fake).is_empty() && fake.lock().alive(7100));
}

#[test]
fn a_restart_leaves_no_detached_listener_behind() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    detached(&fake, 7100, 7200, "intranet");

    {
        let mut state = fake.lock();
        state.listen.insert(8085);
        state.replies.insert(
            "ss".into(),
            "LISTEN 0      511          127.0.0.1:8085          0.0.0.0:*    users:((\"java\",pid=7200,fd=41))\n".into(),
        );
    }

    reader.restart("intranet", "").unwrap();

    assert_eq!(signalled(&fake), ["TERM 7100", "TERM 7200"]);
    assert!(reader.holders(&reader.processes(), &reader.panes()).is_empty(), "nothing holds the port the new start binds");
    assert!(fake.lock().windows.contains_key("intranet/intranet"), "the restart opened the window again");
}

#[test]
fn a_server_deaf_to_the_closed_window_and_to_the_term_is_killed_before_the_stop_answers() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);

    {
        let mut state = fake.lock();
        state.spawn(row(6200, 6100, "dev", 100, 580, "node server.js"));
        state.stubborn.insert(6200);
    }

    reader.down("intranet", "").unwrap();

    assert_eq!(signalled(&fake), ["TERM 6200", "KILL 6200"]);
    assert!(!fake.lock().alive(6200));
}

#[test]
fn a_shell_that_restarts_its_server_in_a_loop_goes_with_it() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    fake.lock().spawn(row(7100, 1, "dev", 4, 580, "sh ./serve-forever.sh"));
    fake.lock().spawn(row(7200, 7100, "dev", 64, 570, "node server.js"));
    marked(&fake, 7100, "intranet", "intranet");
    marked(&fake, 7200, "intranet", "intranet");

    reader.down("intranet", "").unwrap();

    assert!(!fake.lock().alive(7100) && !fake.lock().alive(7200));
}

#[test]
fn a_child_already_dead_and_waiting_for_its_parent_is_not_waited_for() {
    let (fake, reader) = fixture();
    started(&fake, &reader, "intranet", 6100);
    fake.lock().spawn(row(7100, 1, "dev", 0, 580, "[node] <defunct>"));
    marked(&fake, 7100, "intranet", "intranet");

    reader.down("intranet", "").unwrap();

    assert!(signalled(&fake).is_empty(), "{:?}", signalled(&fake));
}

fn declared_shop(fake: &FakeSys, reader: &Reader) {
    let (project, processes) = declared("api", 5173, "bun run dev --port 5173");
    fake.lock().serves("api/api", 5173);
    reader.add(project, &processes).unwrap();
    reader.up("api", "").unwrap();
}

#[test]
fn a_removed_project_leaves_its_port_free_and_says_nothing() {
    let (fake, reader) = fixture();
    declared_shop(&fake, &reader);

    let removed = reader.remove("api").unwrap();

    assert!(removed.warnings.is_empty(), "{removed:?}");

    let (project, processes) = declared("api", 5173, "bun run dev --port 5173");
    let again = reader.add(project, &processes).unwrap();
    assert_eq!(process_of(&again.project, "api").port, 5173);
}

#[test]
fn a_port_that_still_answers_once_the_project_is_removed_is_said_with_the_program_behind_it() {
    let (fake, reader) = fixture();
    let (project, processes) = declared("api", 5173, "bun run dev --port 5173");
    reader.add(project, &processes).unwrap();

    {
        let mut state = fake.lock();
        state.spawn(row(7900, 1, "dev", 64, 100, "/usr/bin/python3 -m http.server 5173"));
        state.listen.insert(5173);
        state.replies.insert(
            "ss".into(),
            "LISTEN 0      5          127.0.0.1:5173          0.0.0.0:*    users:((\"python3\",pid=7900,fd=3))\n".into(),
        );
    }

    let removed = i18n::isolated(|| reader.remove("api")).unwrap();

    assert_eq!(removed.warnings, ["port 5173 is still taken by python3 (pid 7900), which stopping the project did not end"]);
    assert!(fake.lock().alive(7900), "a program Pupitre did not start is named, never stopped");
}
