use std::sync::Arc;

use contract::{ErrorCode, ProcessState};
use sys::Sys;
use sys::fake::{EPOCH, FakeSys, FakeView, SysContext};
use time::Duration;

use super::*;

const LOG_PATH: &str = "/home/dev/.pupitre/logs/web/web.log";

mod disk;

fn options() -> Options {
    Options { now: Some(Arc::new(|| EPOCH)), ..Options::default() }
}

fn web() -> Job {
    Job { window: "web/web".into(), dir: "/home/dev/projects/web".into(), cmd: "bun run dev --port 3000".into(), env: Vec::new() }
}

fn serving() -> (FakeSys, SysContext) {
    let fake = FakeSys::new();
    fake.lock().serves("web/web", 3000);
    let ctx = SysContext::new(&fake);

    (fake, ctx)
}

fn journal(fake: &FakeSys) -> String {
    String::from_utf8_lossy(fake.lock().files.get(LOG_PATH).map(Vec::as_slice).unwrap_or_default()).into_owned()
}

fn commands(fake: &FakeSys) -> String {
    fake.lock().commands().join("\n")
}

fn calls_of(fake: &FakeSys, verb: &str) -> Vec<Vec<String>> {
    fake.lock()
        .calls
        .iter()
        .filter(|call| call.argv.len() > 1 && call.argv[0] == "tmux" && call.argv[1] == verb)
        .map(|call| call.argv.clone())
        .collect()
}

fn state_of(ctx: &SysContext, window: &str, pkgmgr: &str, port: i64) -> ProcessState {
    state(ctx, &options(), window, pkgmgr, port, &collect(ctx, &options()))
}

#[test]
fn start_opens_a_window_and_its_log() {
    let (fake, ctx) = serving();

    start(&ctx, &options(), &web()).unwrap();

    assert!(fake.lock().windows.contains_key("web/web"), "no window opened: {:?}", fake.lock().mutations);
    assert!(fake.lock().sessions.contains("pupitre"), "the session must be pupitre");
    assert!(journal(&fake).contains("=== pupitre up "), "the start marker must open the log:\n{}", journal(&fake));

    let commands = commands(&fake);
    assert!(
        commands.contains(&format!("pipe-pane -o -t =pupitre:=web/web export SHELL=/bin/sh L='{LOG_PATH}'; exec split -b 4194304 ")),
        "the output must be piped into the process's log, under a folder of its project's name:\n{commands}"
    );
    assert!(commands.contains("bun run dev --port 3000"), "the project's command must be sent to its window:\n{commands}");
}

#[test]
fn every_tmux_command_runs_as_the_projects_user() {
    let (fake, ctx) = serving();

    start(&ctx, &options(), &web()).unwrap();
    stop(&ctx, &options(), "web/web").unwrap();
    collect(&ctx, &options());
    running(&ctx, &options(), "web/web");

    let calls: Vec<sys::Command> = fake.lock().calls.drain(..).filter(|call| call.argv[0] == "tmux").collect();

    for call in &calls {
        assert_eq!(call.user, "dev", "tmux ran as {:?}: {:?}", call.user, call.argv);

        let env = call.env.join("\n");
        for want in ["HOME=/home/dev", "USER=dev", "SHELL=/usr/bin/zsh"] {
            assert!(env.contains(want), "tmux {:?} lacks {want}: the server keeps the environment it was started with", call.argv);
        }
    }

    assert!(calls.len() >= 6, "only {} tmux call(s) recorded", calls.len());
    assert_eq!(fake.owner("/home/dev/.pupitre/logs/web").unwrap(), "dev");
    assert_eq!(fake.owner(LOG_PATH).unwrap(), "dev", "the markers are appended as the project's user");
}

#[test]
fn stop_closes_the_window_and_traces_it() {
    let (fake, ctx) = serving();

    start(&ctx, &options(), &web()).unwrap();
    stop(&ctx, &options(), "web/web").unwrap();

    assert!(!fake.lock().windows.contains_key("web/web"), "the window must be gone");
    assert!(journal(&fake).contains("=== pupitre down "), "a shutdown must leave a trace in the log:\n{}", journal(&fake));
}

#[test]
fn collect_reads_the_machine_once() {
    let (fake, ctx) = serving();

    start(&ctx, &options(), &web()).unwrap();

    let before = fake.lock().calls.len();
    let collected = collect(&ctx, &options());

    let after = fake.lock().commands()[before..].to_vec();
    assert_eq!(after.len(), 2, "want one tmux and one ps: {after:?}");
    assert!(collected.running("web/web") && collected.port_up(3000), "unexpected collection: {collected:?}");
    assert!(collected.pid("web/web") != 0 && collected.seconds("web/web") != 0, "the pane pid and its age must be read: {collected:?}");
}

#[test]
fn state_follows_the_window_and_the_port() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    assert_eq!(state_of(&ctx, "web/web", "bun", 3000), ProcessState::Stopped, "no window, no port");

    fake.lock().listen.insert(3000);
    assert_eq!(state_of(&ctx, "web/web", "bun", 3000), ProcessState::External, "a port answering outside our session is external");

    fake.lock().listen.remove(&3000);
    fake.lock().serves("web/web", 3000);
    start(&ctx, &options(), &web()).unwrap();
    assert_eq!(state_of(&ctx, "web/web", "bun", 3000), ProcessState::Online, "window and port");

    fake.lock().listen.remove(&3000);
    assert_eq!(state_of(&ctx, "web/web", "bun", 3000), ProcessState::Starting, "a window with no port yet is starting");

    fake.lock().files.get_mut(LOG_PATH).unwrap().extend_from_slice(b"Error: listen EADDRINUSE 127.0.0.1:3000\n");
    assert_eq!(state_of(&ctx, "web/web", "bun", 3000), ProcessState::Failed, "a terminal error in the log is a failure");
}

#[test]
fn a_service_row_is_never_starting() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    assert_eq!(state_of(&ctx, "shots/shots", "service", 8099), ProcessState::Down, "a silent service is down, not stopped");

    fake.lock().listen.insert(8099);
    assert_eq!(state_of(&ctx, "shots/shots", "service", 8099), ProcessState::Service);
}

#[test]
fn an_error_before_the_last_start_is_forgotten() {
    let fake = FakeSys::new();
    fake.lock().files.insert(LOG_PATH.into(), b"Cannot find module 'vite'\n".to_vec());
    let ctx = SysContext::new(&fake);

    assert!(failed(&ctx, &options(), "web/web"), "a fatal line must be seen");

    start(&ctx, &options(), &web()).unwrap();

    assert!(!failed(&ctx, &options(), "web/web"), "only what follows the last start marker counts:\n{}", journal(&fake));
}

#[test]
fn logs_return_the_tail_and_refuse_an_unknown_project() {
    let fake = FakeSys::new();
    fake.lock().files.insert(LOG_PATH.into(), b"one\ntwo\nthree\n".to_vec());
    let ctx = SysContext::new(&fake);

    assert_eq!(logs(&ctx, &options(), "web/web", 2).unwrap(), ["two", "three"]);

    i18n::isolated(|| {
        let refusal = logs(&ctx, &options(), "ghost/ghost", 0).unwrap_err();

        assert_eq!(refusal.code, ErrorCode::ProjectNotFound, "a project that never started has no log");
        assert!(!refusal.fix.is_empty());
    });
}

#[test]
fn a_tail_cut_mid_line_starts_on_the_next_whole_line() {
    let mut raw = vec![b'x'; TAIL_BYTES - 10];
    raw.extend_from_slice(b"\nkept\nlast\n\n");

    assert_eq!(tail(&raw, 10), ["kept", "last"]);
    assert_eq!(tail(b"\n\n", 10), Vec::<String>::new());
    assert_eq!(tail(b"a\xffb\n", 10), ["a\u{fffd}b"]);
}

#[test]
fn start_runs_the_command_as_the_window_and_keeps_its_corpse() {
    let (fake, ctx) = serving();

    start(&ctx, &options(), &web()).unwrap();

    let opening = calls_of(&fake, "new-window").pop().unwrap_or_else(|| panic!("no window opened: {}", commands(&fake)));
    let line = opening.join(" ");

    for want in [
        "-e PUPITRE_CMD=bun run dev --port 3000",
        r#"exec /usr/bin/zsh -lc "$PUPITRE_CMD""#,
        "; set-option -w -t =pupitre:=web/web remain-on-exit on",
        &format!("; pipe-pane -o -t =pupitre:=web/web export SHELL=/bin/sh L='{LOG_PATH}';"),
    ] {
        assert!(
            line.contains(want),
            "the window must run the command, keep its pane and pipe its output in one call — missing {want:?}:\n{line}"
        );
    }

    assert!(line.find("remain-on-exit") < line.find("pipe-pane"), "the corpse must be kept before anything of the output is read:\n{line}");
    assert!(calls_of(&fake, "send-keys").is_empty(), "nothing is typed into a shell any more");
}

#[test]
fn a_window_whose_command_exited_is_not_starting() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    start(&ctx, &options(), &web()).unwrap();
    assert_eq!(state_of(&ctx, "web/web", "bun", 3000), ProcessState::Starting, "alive with no port yet");

    fake.lock().dies("web/web", 1);
    assert_eq!(state_of(&ctx, "web/web", "bun", 3000), ProcessState::Failed, "a command that exited with 1 has failed");

    let collected = collect(&ctx, &options());
    assert!(
        !collected.running("web/web") && collected.pid("web/web") == 0 && collected.seconds("web/web") == 0,
        "a dead pane runs nothing: {collected:?}"
    );

    fake.lock().dies("web/web", 0);
    assert_eq!(state_of(&ctx, "web/web", "bun", 3000), ProcessState::Stopped, "a command that exited with 0 has stopped");

    fake.lock().dies("web/web", -1);
    assert_eq!(state_of(&ctx, "web/web", "bun", 3000), ProcessState::Failed, "a command a signal ended has failed");
}

#[test]
fn start_replaces_a_dead_window() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    start(&ctx, &options(), &web()).unwrap();
    fake.lock().dies("web/web", 1);

    assert!(!running(&ctx, &options(), "web/web"), "a dead window is not running");

    start(&ctx, &options(), &web()).unwrap();

    assert!(!fake.lock().dead.contains_key("web/web"), "the corpse must have been cleared: {:?}", fake.lock().mutations);
    assert!(running(&ctx, &options(), "web/web"), "the window must be open again");
    assert_eq!(commands(&fake).matches("tmux kill-window").count(), 1, "the dead window must be killed once, and only it");
}

#[test]
fn stop_clears_a_dead_window_without_a_signal() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    start(&ctx, &options(), &web()).unwrap();
    fake.lock().dies("web/web", 1);

    stop(&ctx, &options(), "web/web").unwrap();

    assert!(!fake.lock().windows.contains_key("web/web"), "the window must be gone");
    assert!(calls_of(&fake, "send-keys").is_empty(), "nothing to interrupt in a dead pane");
    assert!(journal(&fake).contains("=== pupitre down "), "a shutdown must leave a trace in the log:\n{}", journal(&fake));
}

#[test]
fn start_truncates_the_log_of_the_previous_run() {
    let fake = FakeSys::new();
    fake.lock().files.insert(LOG_PATH.into(), "a line of the previous run\n".repeat(1000).into_bytes());
    fake.lock().owners.insert(LOG_PATH.into(), "dev:dev".into());
    let ctx = SysContext::new(&fake);

    start(&ctx, &options(), &web()).unwrap();

    let log = journal(&fake);
    assert!(!log.contains("previous run") && log.trim().starts_with("=== pupitre up "), "the log must hold this run alone:\n{log}");
    assert_eq!(fake.lock().owners[LOG_PATH], "dev:dev", "the log belongs to the user whose pane appends to it");
}

#[test]
fn collect_reads_the_first_pane_of_each_window() {
    let (fake, ctx) = serving();

    start(&ctx, &options(), &web()).unwrap();
    fake.lock().splits("web/web");

    let collected = collect(&ctx, &options());
    let own = fake.lock().windows["web/web"];

    assert!(collected.running("web/web") && collected.pid("web/web") == own, "the window's own pane, not the split: {collected:?}");
    assert!(!commands(&fake).contains(" -f "), "no pane index filter may be asked of tmux");
}

#[test]
fn stop_closes_every_window_of_the_name() {
    let (fake, ctx) = serving();

    start(&ctx, &options(), &web()).unwrap();
    fake.lock().duplicates("web/web");

    assert!(running(&ctx, &options(), "web/web"), "a duplicated window still runs its first pane");

    stop(&ctx, &options(), "web/web").unwrap();

    let state = fake.lock();
    assert!(
        !state.windows.contains_key("web/web") && state.twins.get("web/web").is_none_or(Vec::is_empty),
        "every window of the name must be closed: {:?} {:?}",
        state.windows,
        state.twins
    );
    drop(state);

    assert!(!commands(&fake).contains("kill-window -t =pupitre:=web/web"), "a duplicated name is never a target");
}

#[test]
fn every_target_is_exact() {
    let (fake, ctx) = serving();

    start(&ctx, &options(), &web()).unwrap();
    stop(&ctx, &options(), "web/web").unwrap();

    for command in fake.lock().commands() {
        if !command.starts_with("(dev) tmux") {
            continue;
        }

        assert!(
            !command.contains(" -t pupitre") && !(command.contains(":web/web") && !command.contains(":=web/web")),
            "a target must carry tmux's exact-match marker: {command}"
        );
    }

    assert!(!fake.lock().windows.contains_key("web/web"), "the exact target must still reach the window");
}

#[test]
fn listening_is_read_from_the_kernel_table() {
    let (fake, ctx) = serving();

    start(&ctx, &options(), &web()).unwrap();

    let collected = collect(&ctx, &options());
    assert!(collected.port_up(3000) && !collected.port_up(3001), "unexpected listening set: {:?}", collected.listening);
    assert!(!fake.lock().commands().iter().any(|command| command.starts_with("ss ")), "ss must not be run");
}

#[test]
fn a_fingerprint_ignores_the_order_and_tells_a_changed_environment() {
    let (fake, ctx) = serving();
    let env = vec!["PUPITRE_PORT=3000".to_string(), "PUPITRE=1".to_string()];

    start(&ctx, &options(), &Job { env: env.clone(), ..web() }).unwrap();

    let collected = collect(&ctx, &options());
    assert_eq!(fingerprint(&env), fingerprint(&[env[1].clone(), env[0].clone()]));
    assert_eq!(fingerprint(&env).len(), 16);
    assert!(!collected.env_changed("web/web", &env));
    assert!(collected.env_changed("web/web", &["PUPITRE=1".to_string()]));
    assert_eq!(collected.panes(), BTreeMap::from([(fake.lock().windows["web/web"], "web/web".to_string())]));
    assert!(!collected.without(3000).port_up(3000));
    assert_eq!(live_windows(&ctx, &options()).len(), 1);
}

#[test]
fn attach_links_the_process_window_alone_into_a_session_of_its_own() {
    let (fake, ctx) = serving();

    start(&ctx, &options(), &web()).unwrap();

    let session = attach(&ctx, &options(), "web/web").unwrap();

    assert!(session.starts_with("pupitre-view-"), "a view session must say what it is: {session:?}");
    assert_eq!(fake.lock().views[&session].window, "web/web");
    assert!(
        commands(&fake).contains(&format!("kill-window -t ={session}:=placeholder")),
        "the session's own window must go, or the viewer would see two"
    );

    let other = attach(&ctx, &options(), "web/web").unwrap();
    assert_ne!(other, session, "two viewers must never share a session: each one sizes its own");
}

#[test]
fn attach_refuses_a_process_without_a_window() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    i18n::isolated(|| match attach(&ctx, &options(), "web/web") {
        Err(Error::Refused(refusal)) => assert!(refusal.code == ErrorCode::ProjectNotFound && !refusal.fix.is_empty(), "{refusal:?}"),
        other => panic!("a stopped process must be refused with its remedy, got {other:?}"),
    });
}

#[test]
fn attach_sweeps_the_views_nobody_came_for() {
    let (fake, ctx) = serving();

    start(&ctx, &options(), &web()).unwrap();

    {
        let mut state = fake.lock();

        for (name, created, attached) in [
            ("pupitre-view-abandoned", EPOCH - Duration::minutes(2), 0),
            ("pupitre-view-watched", EPOCH - Duration::minutes(2), 1),
            ("pupitre-view-arriving", EPOCH - Duration::seconds(10), 0),
        ] {
            state.sessions.insert(name.into());
            state.views.insert(name.into(), FakeView { window: "web/web".into(), attached, created: Some(created) });
        }

        state.sessions.insert("shell-intranet-t1".into());
    }

    attach(&ctx, &options(), "web/web").unwrap();

    let sessions = fake.lock().sessions.clone();
    assert!(!sessions.contains("pupitre-view-abandoned"), "a view nobody attached to within a minute must go");

    for kept in ["pupitre-view-watched", "pupitre-view-arriving", "shell-intranet-t1", "pupitre"] {
        assert!(sessions.contains(kept), "{kept} must stay: it is watched, about to be, or not a view");
    }
}

#[test]
fn the_processes_session_is_born_wide() {
    let (fake, ctx) = serving();

    start(&ctx, &options(), &web()).unwrap();

    assert!(
        commands(&fake).contains("new-session -d -s pupitre -n scratch -c /home/dev/projects/web -x 200 -y 50"),
        "a full-screen program drawn before anyone looks must not be drawn at 80×24"
    );
}

#[test]
fn activity_reads_every_pane_by_pid() {
    let (fake, ctx) = serving();

    start(&ctx, &options(), &web()).unwrap();

    let pid = fake.lock().windows["web/web"];
    assert_eq!(activity(&ctx, &options()), BTreeMap::from([(pid, EPOCH)]));
    assert!(alive(&ctx, &options()) && open(&ctx, &options(), "web/web"));
}
