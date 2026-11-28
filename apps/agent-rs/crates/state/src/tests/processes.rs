use std::sync::Arc;

use modtest::{EPOCH, FakeSys, Proc};
use modules::Registry;
use time::Duration;

use super::*;

pub(super) const AGENT_PID: i64 = 900;

fn proc(pid: i64, ppid: i64, user: &str, rss: i64, args: &str) -> Proc {
    Proc { pid, ppid, user: user.into(), rss, args: args.into(), ..Proc::default() }
}

pub(super) fn spawn(fake: &FakeSys, pid: i64, ppid: i64, rss: i64, args: &str) {
    fake.lock().spawn(proc(pid, ppid, "", rss, args));
}

pub(super) fn agent_fixture() -> (FakeSys, Reader) {
    let fake = FakeSys::new();
    machine(&fake);

    {
        let mut state = fake.lock();
        state.files.insert(registry::DEFAULT_CONF.into(), CONF.as_bytes().to_vec());
        state.dirs.insert("/home/dev/projects/web".into());
        state.serves("web/web", 3000);
        state.spawn(proc(1, 0, "root", 8 * 1024, "/sbin/init"));
        state.spawn(proc(AGENT_PID, 1, "root", 16 * 1024, "/usr/local/bin/pupitred serve"));
    }

    let reader = Reader::new(Options {
        sys: Some(Arc::new(fake.clone())),
        now: Some(modtest::clock(Duration::milliseconds(1))),
        registry: Some(Arc::new(Registry::new())),
        agent_version: "0.0.0-test".into(),
        self_pid: Some(Arc::new(|| AGENT_PID)),
        sleep: Some(quick()),
        ..Options::default()
    });

    (fake, reader)
}

fn session(pid: i64, rss: i64, etimes: i64, cpu: f64, args: &str) -> Proc {
    Proc { pid, ppid: 1, rss, etimes, cpu, args: args.into(), ..Proc::default() }
}

pub(super) fn session_fixture() -> (FakeSys, Reader) {
    let (fake, reader) = agent_fixture();

    {
        let mut state = fake.lock();
        state.spawn(session(5100, 512 * 1024, 90, 3.5, "/home/dev/.local/bin/claude --resume"));
        state.spawn(session(5200, 256 * 1024, 30, 1.5, "/home/dev/.local/bin/codex exec"));
        state.spawn(session(
            5300,
            3072 * 1024,
            8 * 3600,
            0.5,
            "/home/dev/.cache/JetBrains/RemoteDev/dist/idea/bin/remote-dev-server.sh run",
        ));
        state.spawn(session(5400, 4 * 1024, 12, 0.0, "/usr/bin/vim notes.md"));
        state.spawn(session(
            5500,
            400 * 1024,
            20,
            2.0,
            "/home/dev/.local/bin/cursor-agent --use-system-ca /home/dev/.local/share/cursor-agent/versions/2026.09.10-fd3934a/index.js",
        ));
        state.spawn(session(5600, 300 * 1024, 15, 1.0, "opencode"));
        state.spawn(session(
            5700,
            350 * 1024,
            40,
            1.0,
            "node /home/dev/.local/share/mise/installs/npm-google-gemini-cli/0.59.0/lib/node_modules/@google/gemini-cli/bundle/gemini.js",
        ));
        state.spawn(session(5800, 200 * 1024, 10, 1.0, "copilot"));
    }

    (fake, reader)
}

pub(super) fn signals(fake: &FakeSys) -> String {
    fake.lock().signals.join(" ")
}

#[test]
fn sessions_tell_the_kinds_apart_and_ignore_everything_else() {
    let (_, reader) = session_fixture();

    let sessions = reader.sessions_list();
    assert_eq!(sessions.len(), 7, "the six agents and the IDE backend: {sessions:?}");

    let kind = |pid: i64| sessions.iter().find(|session| session.pid == pid).map(|session| session.kind.clone()).unwrap_or_default();

    for (pid, want) in
        [(5100, "claude"), (5200, "codex"), (5300, "ide"), (5500, "cursor"), (5600, "opencode"), (5700, "gemini"), (5800, "copilot")]
    {
        assert_eq!(kind(pid), want, "pid {pid}");
    }

    assert!(sessions[0].ram_mb == 512 && sessions[0].seconds == 90, "unexpected reading {:?}", sessions[0]);
}

#[test]
fn sessions_clean_stops_only_the_old_ones() {
    let (fake, reader) = session_fixture();

    assert_eq!(reader.clean_sessions(), 1, "the eight-hour IDE backend alone");
    assert_eq!(signals(&fake), "TERM 5300");

    let state = fake.lock();
    assert!(state.alive(5100) && state.alive(5200), "a session younger than the threshold must be left alone");
}

#[test]
fn sessions_and_projects_share_the_process_tree() {
    let (fake, reader) = agent_fixture();
    reader.up("web", "").unwrap();

    {
        let mut state = fake.lock();
        let pane = state.windows["web/web"];
        state.spawn(Proc { etimes: 42, ..proc(pane, 1, "", 12 * 1024, "/bin/zsh") });
        state.spawn(proc(6100, pane, "", 100 * 1024, "/home/dev/.bun/bin/bun run dev --port 3000"));
        state.spawn(proc(6200, 6100, "", 400 * 1024, "/home/dev/.local/share/mise/installs/node/22/bin/node vite"));
        state.spawn(Proc { etimes: 20, ..proc(6300, 6200, "", 88 * 1024, "/home/dev/.local/bin/claude") });
    }

    let web = process_of(&project_of(&reader.snapshot().projects.unwrap_or_default(), "web"), "web");
    assert_eq!(web.ram_mb, 12 + 100 + 400 + 88, "the whole tree under the pane");

    let sessions = reader.sessions_list();
    assert!(sessions.len() == 1 && sessions[0].project == "web", "a session started inside a pane belongs to its project: {sessions:?}");
}

#[test]
fn processes_list_names_the_project_and_orders_by_cpu() {
    let (fake, reader) = session_fixture();
    reader.up("web", "").unwrap();

    {
        let mut state = fake.lock();
        let pane = state.windows["web/web"];
        state.spawn(Proc { cpu: 91.5, ..proc(6100, pane, "", 100 * 1024, "/home/dev/.bun/bin/bun run dev --port 3000") });
    }

    let processes = reader.processes_list();
    assert!(!processes.is_empty() && processes[0].pid == 6100, "the busiest process comes first: {processes:?}");

    let first = &processes[0];
    assert!(first.project == "web" && first.command == "bun" && first.ram_mb == 100, "unexpected row {first:?}");
}

#[test]
fn kill_refuses_what_is_not_the_projects_user() {
    let (fake, reader) = agent_fixture();
    fake.lock().spawn(proc(7000, 1, "root", 4 * 1024, "/usr/sbin/cron -f"));

    let error = i18n::isolated(|| reader.kill(7000, false)).expect_err("a process of another user must never be stopped from Pupitre");
    assert!(error.to_string().contains("root"), "the message must name the owner: {error}");

    let state = fake.lock();
    assert!(state.signals.is_empty() && state.alive(7000), "nothing must have been signalled: {:?}", state.signals);
}

#[test]
fn kill_refuses_the_carriers_and_its_own_ancestry() {
    let (fake, reader) = agent_fixture();
    spawn(&fake, 7100, 1, 2 * 1024, "/usr/bin/tmux new-session");
    spawn(&fake, 7200, 1, 2 * 1024, "/usr/bin/mosh-server new");
    spawn(&fake, AGENT_PID, 7200, 16 * 1024, "/usr/local/bin/pupitred serve");

    for pid in [7100, 7200, AGENT_PID, 1, 0] {
        assert!(reader.kill(pid, false).is_err(), "pid {pid} must be refused");
    }

    assert_eq!(signals(&fake), "", "nothing must have been signalled");
}

#[test]
fn kill_terms_then_kills_when_forced() {
    let (fake, reader) = agent_fixture();
    spawn(&fake, 7300, 1, 900 * 1024, "/home/dev/.gradle/daemon/gradle");
    spawn(&fake, 7400, 1, 900 * 1024, "/home/dev/.gradle/daemon/gradle");
    fake.lock().stubborn.insert(7400);

    reader.kill(7300, false).unwrap();
    reader.kill(7400, true).unwrap();

    assert_eq!(signals(&fake), "TERM 7300 TERM 7400 KILL 7400");
}

#[test]
fn kill_spares_a_pid_recycled_during_the_grace() {
    let fake = FakeSys::new();
    machine(&fake);

    {
        let mut state = fake.lock();
        state.spawn(proc(AGENT_PID, 1, "root", 16 * 1024, "/usr/local/bin/pupitred serve"));
        state.spawn(proc(7400, 1, "", 900 * 1024, "/home/dev/.gradle/daemon/gradle"));
        state.stubborn.insert(7400);
    }

    let recycler = fake.clone();
    let reader = Reader::new(Options {
        sys: Some(Arc::new(fake.clone())),
        now: Some(modtest::clock(Duration::milliseconds(1))),
        registry: Some(Arc::new(Registry::new())),
        agent_version: "0.0.0-test".into(),
        self_pid: Some(Arc::new(|| AGENT_PID)),
        sleep: Some(Arc::new(move |_| recycler.lock().spawn(proc(7400, 1, "root", 8 * 1024, "/usr/sbin/sshd -D")))),
        ..Options::default()
    });

    let _ = reader.kill(7400, true);

    assert!(signals(&fake) == "TERM 7400" && fake.lock().alive(7400), "root's process under the recycled pid must not be killed");
}

#[test]
fn sessions_clean_measures_idleness_not_age() {
    let (fake, reader) = session_fixture();

    {
        let mut state = fake.lock();
        state.spawn(Proc { etimes: 4 * 3600, ..proc(4100, 1, "", 4 * 1024, "/bin/zsh") });
        state.spawn(Proc { etimes: 3 * 3600, ..proc(5900, 4100, "", 500 * 1024, "/home/dev/.local/bin/claude") });
        state.spawn(Proc { etimes: 4 * 3600, ..proc(4200, 1, "", 4 * 1024, "/bin/zsh") });
        state.spawn(Proc { etimes: 3 * 3600, ..proc(5950, 4200, "", 500 * 1024, "/home/dev/.local/bin/claude") });

        let now = EPOCH.unix_timestamp();
        state
            .replies
            .insert("tmux list-panes -a -F #{pane_pid} #{window_activity}".into(), format!("4100 {}\n4200 {}\n", now - 60, now - 3 * 3600));
    }

    assert_eq!(reader.clean_sessions(), 2, "the silent agent and the IDE backend nobody measures: {}", signals(&fake));

    let signals = signals(&fake);
    assert!(
        signals.contains("TERM 5950") && !signals.contains("TERM 5900"),
        "the agent typed into a minute ago must live, the silent one not: {signals}"
    );
}
