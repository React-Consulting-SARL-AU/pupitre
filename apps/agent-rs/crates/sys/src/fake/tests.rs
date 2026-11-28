use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use time::Duration;
use time::macros::datetime;

use super::*;
use crate::{DEFAULT_MODE, KEEP_MODE, net};

fn tmux(fake: &FakeSys, argv: &[&str]) -> Result<Output> {
    let line: Vec<&str> = std::iter::once("tmux").chain(argv.iter().copied()).collect();

    fake.run(Command::new(&line))
}

#[test]
fn write_file_honours_the_mode_asked_for_and_keeps_it_on_request() {
    let fake = FakeSys::new();
    let mut state = fake.lock();

    state.write_file("/etc/demo.conf", b"a\n", 0o644).unwrap();
    state.write_file("/etc/demo.conf", b"b\n", 0o600).unwrap();
    assert_eq!(state.modes["/etc/demo.conf"], 0o600, "a file left too open must be tightened by the write that asks for it");

    state.write_file("/etc/demo.conf", b"c\n", KEEP_MODE).unwrap();
    assert_eq!(state.modes["/etc/demo.conf"], 0o600, "KEEP_MODE must leave the mode as it was");

    state.write_file("/etc/new.conf", b"d\n", KEEP_MODE).unwrap();
    assert_eq!(state.modes["/etc/new.conf"], DEFAULT_MODE, "a new file written at KEEP_MODE gets the default");
}

#[test]
fn write_file_in_writes_through_a_link_that_stays_under_the_root() {
    let fake = FakeSys::new();
    {
        let mut state = fake.lock();
        state.files.insert("/home/dev/projects/shop/.env".into(), b"A=1\n".to_vec());
        state.modes.insert("/home/dev/projects/shop/.env".into(), 0o600);
        state.owners.insert("/home/dev/projects/shop/.env".into(), "dev:dev".into());
        state.links.insert("/home/dev/projects/shop/env.link".into(), ".env".into());
        state.links.insert("/home/dev/projects/shop/escape".into(), "../../../../etc/shadow".into());
    }

    fake.write_file_in("/home/dev/projects", "shop/env.link", "root", b"A=2\n").unwrap();

    let state = fake.lock();
    assert_eq!(state.files["/home/dev/projects/shop/.env"], b"A=2\n", "the target must carry the content");
    assert_eq!(state.modes["/home/dev/projects/shop/.env"], 0o600, "at its own mode");
    assert_eq!(state.owners["/home/dev/projects/shop/.env"], "dev:dev", "and its own owner");
    assert!(!state.files.contains_key("/home/dev/projects/shop/env.link"), "the link must stay a link");
    assert_eq!(state.links["/home/dev/projects/shop/env.link"], ".env");
    drop(state);

    let refusal = fake.write_file_in("/home/dev/projects", "shop/escape", "root", b"x").unwrap_err();
    assert_eq!(refusal.to_string(), "openat /home/dev/projects/shop/escape: path escapes from parent");
    assert!(!fake.lock().files.contains_key("/etc/shadow"), "nothing may be written outside the root");
}

#[test]
fn ranged_reads_follow_the_real_system() {
    let fake = FakeSys::new();
    fake.lock().files.insert("/var/log/app.log".into(), b"0123456789".to_vec());

    let ranged = fake.ranged().expect("the fake reads ranges");

    assert_eq!(ranged.read_tail("/var/log/app.log", 3).unwrap(), b"789");
    assert_eq!(ranged.read_tail("/var/log/app.log", 30).unwrap(), b"0123456789", "a short file is read whole");
    assert_eq!(ranged.read_from("/var/log/app.log", 7).unwrap(), b"789");
    assert_eq!(ranged.read_from("/var/log/app.log", 40).unwrap(), b"0123456789", "a truncated file is read from its start");
}

#[test]
fn listen_is_rendered_into_the_kernel_table() {
    let fake = FakeSys::new();
    fake.lock().listen.extend([5432, 3000]);

    let ports = net::listening(&SysContext::new(&fake));

    assert!(ports.has(5432) && ports.has(3000) && !ports.has(22), "ports = {ports:?}");
}

#[test]
fn list_panes_all_answers_pid_and_activity() {
    let fake = FakeSys::new();
    let now = datetime!(2026-09-17 12:00 UTC);
    {
        let mut state = fake.lock();
        state.sessions.insert("pupitre".into());
        state.now = now;
    }

    tmux(&fake, &["new-window", "-t", "=pupitre", "-n", "shop/web"]).unwrap();
    fake.lock().activity.insert("shop/web".into(), now - Duration::hours(3));

    let out = tmux(&fake, &["list-panes", "-a", "-F", "#{pane_pid} #{window_activity}"]).unwrap();

    assert_eq!(out.stdout, format!("4000 {}\n", (now - Duration::hours(3)).unix_timestamp()));
}

#[test]
fn exact_targets_are_accepted() {
    let fake = FakeSys::new();
    fake.lock().sessions.insert("pupitre".into());

    for argv in [
        vec!["has-session", "-t", "=pupitre"],
        vec!["new-window", "-t", "=pupitre", "-n", "shop/web"],
        vec!["list-panes", "-s", "-t", "=pupitre"],
        vec!["kill-window", "-t", "=pupitre:=shop/web"],
    ] {
        tmux(&fake, &argv).unwrap_or_else(|err| panic!("{argv:?}: {err}"));
    }

    assert!(!fake.lock().windows.contains_key("shop/web"), "the exact window target must close the window");
}

#[test]
fn every_command_is_recorded_and_failures_read_as_the_program_wrote_them() {
    let fake = FakeSys::new();
    {
        let mut state = fake.lock();
        state.fail_package("nope", "E: Unable to locate package nope");
        state.answer("show added", "short");
        state.answer("ufw show added", "long");
        state.refuse("gh auth status", "not signed in\n");
    }

    let refused = fake.run(Command::new(&["apt-get", "install", "nope"])).unwrap_err();
    assert_eq!(refused.exit().map(|exit| exit.code), Some(100));
    assert_eq!(refused.to_string(), "apt-get: exit 100: E: Unable to locate package nope");

    assert_eq!(fake.run(Command::new(&["ufw", "show", "added"])).unwrap().stdout, "long", "the longest fragment wins");

    let signed_out = fake.run(Command::new(&["gh", "auth", "status"])).unwrap_err();
    assert_eq!(signed_out.output().map(|out| out.stdout.as_str()), Some("not signed in\n"));

    assert_eq!(fake.lock().commands(), ["apt-get install nope", "ufw show added", "gh auth status"]);
}

#[test]
fn the_observer_may_run_commands_of_its_own() {
    let fake = FakeSys::new();
    let seen = Arc::new(AtomicUsize::new(0));

    let inner = fake.clone();
    let counter = seen.clone();
    fake.lock().observe = Some(Arc::new(move |cmd: &Command| {
        counter.fetch_add(1, Ordering::SeqCst);

        if cmd.argv == ["systemctl", "restart", "demo"] {
            inner.lock().units.insert("demo".into(), UnitState::Failed);
            inner.run(Command::new(&["true"])).unwrap();
        }
    }));

    fake.lock().units.insert("demo".into(), UnitState::Active);
    fake.run(Command::new(&["systemctl", "restart", "demo"])).unwrap();

    assert_eq!(seen.load(Ordering::SeqCst), 2);
    assert_eq!(fake.lock().commands(), ["systemctl restart demo", "true"]);
}

#[test]
fn mise_exec_runs_the_program_after_the_separator_as_a_command_of_its_own() {
    let fake = FakeSys::new();
    fake.lock().replies.insert("node".into(), "v22.12.0\n".into());

    let out = fake.run(Command::new(&["mise", "x", "--", "node", "-v"]).by("dev")).unwrap();

    assert_eq!(out.stdout, "v22.12.0\n");
    assert_eq!(fake.lock().commands(), ["(dev) mise x -- node -v", "(dev) node -v"]);
    assert!(fake.run(Command::new(&["mise", "x", "--"])).is_err());
}

#[test]
fn streamed_input_and_output_are_kept_apart_from_the_reply() {
    let fake = FakeSys::new();
    let sink = Arc::new(std::sync::Mutex::new(Vec::new()));
    let shared = Shared(sink.clone());

    let cmd = Command { input: Some(Box::new(&b"SELECT 1;"[..])), ..Command::new(&["psql", "app"]) };
    fake.run(cmd).unwrap();

    let dump = Command { output: Some(Box::new(shared)), ..Command::new(&["pg_dump", "app"]) };
    let out = fake.run(dump).unwrap();

    assert_eq!(fake.lock().fed_to("psql"), Some(b"SELECT 1;".to_vec()));
    assert_eq!(out.stdout, "", "what went to the output is not printed again");
    assert_eq!(*sink.lock().unwrap(), b"dump");
}

struct Shared(Arc<std::sync::Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);

        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_created_file_lands_when_its_writer_is_dropped() {
    let fake = FakeSys::new();
    fake.lock().dirs.insert("/home/dev/notes".into());

    let mut writer = fake.create_in("/home/dev", "notes/today.md", "dev").unwrap();
    writer.write_all(b"# Today\n").unwrap();
    assert!(!fake.lock().files.contains_key("/home/dev/notes/today.md"));

    drop(writer);

    let state = fake.lock();
    assert_eq!(state.files["/home/dev/notes/today.md"], b"# Today\n");
    assert_eq!(state.modes["/home/dev/notes/today.md"], 0o600);
    assert_eq!(state.owners["/home/dev/notes/today.md"], "dev:dev");
}

#[test]
fn a_created_file_lands_when_its_handle_is_closed() {
    let fake = FakeSys::new();
    fake.lock().dirs.insert("/var/lib/redis".into());

    let mut out = fake.create_in_file("/var/lib/redis", "dump.rdb.restoring", "redis").unwrap();
    out.write_all(b"REDIS0011").unwrap();
    out.sync_all().unwrap();
    assert!(!fake.lock().files.contains_key("/var/lib/redis/dump.rdb.restoring"));

    out.close().unwrap();

    let state = fake.lock();
    assert_eq!(state.files["/var/lib/redis/dump.rdb.restoring"], b"REDIS0011");
    assert_eq!(state.owners["/var/lib/redis/dump.rdb.restoring"], "redis:redis");
    drop(state);

    assert_eq!(
        fake.create_in_file("/var/lib/redis", "../etc/cron", "").err().expect("a name leaving the root is refused").to_string(),
        fake.create_in("/var/lib/redis", "../etc/cron", "").err().expect("a name leaving the root is refused").to_string()
    );
}

#[test]
fn a_pipe_is_listed_as_special_and_never_read() {
    let fake = FakeSys::new();
    {
        let mut state = fake.lock();
        state.files.insert("/home/dev/notes/fifo".into(), Vec::new());
        state.modes.insert("/home/dev/notes/fifo".into(), MODE_NAMED_PIPE | 0o644);
    }

    assert_eq!(fake.read_file_in("/home/dev", "notes/fifo").unwrap_err().to_string(), "read notes/fifo: not a regular file");

    let node = fake.stat_in("/home/dev", "notes/fifo").unwrap();
    assert_eq!((node.kind, node.mode), (crate::NODE_SPECIAL, 0o644));
}

#[test]
fn errors_carry_the_go_wording() {
    let fake = FakeSys::new();
    fake.lock().spawn(Proc { pid: 42, args: "/usr/bin/node server.js".into(), ..Proc::default() });

    assert_eq!(fake.read_file("/etc/none").unwrap_err().to_string(), "open /etc/none: file does not exist");
    assert!(fake.read_file("/etc/none").unwrap_err().is_not_exist());
    assert_eq!(fake.signal(7, "", libc::SIGTERM).unwrap_err().to_string(), "no such process");
    assert_eq!(fake.signal(42, "root", libc::SIGTERM).unwrap_err().to_string(), "operation not permitted");

    fake.signal(42, "dev", libc::SIGTERM).unwrap();

    let state = fake.lock();
    assert_eq!(state.signals, ["TERM 42"]);
    assert!(!state.alive(42));
}

#[test]
fn sshd_prints_the_effective_settings_under_their_real_names() {
    let fake = FakeSys::new();
    fake.lock().files.insert("/etc/ssh/sshd_config".into(), b"Port 2222\nPasswordAuthentication no\nPasswordAuthentication yes\n".to_vec());

    let out = fake.run(Command::new(&["sshd", "-T"])).unwrap();

    assert_eq!(out.stdout, "passwordauthentication no\npermitrootlogin without-password\nport 2222\n");
}

#[test]
fn a_download_is_honest_about_its_digest() {
    let fake = FakeSys::new();

    fake.run(Command::new(&["curl", "-fsSL", "-o", "/tmp/mise", "https://mise.jdx.dev/mise"])).unwrap();
    let published = fake.run(Command::new(&["curl", "-fsSL", "https://example.org/tool.tar.gz.sha256"])).unwrap();
    let computed = fake.run(Command::new(&["sha256sum", "/tmp/mise"])).unwrap();

    assert_eq!(published.stdout, format!("{}  tool.tar.gz\n", digest(DOWNLOADED)));
    assert_eq!(computed.stdout, format!("{}  /tmp/mise\n", digest(DOWNLOADED)));
    assert_eq!(fake.lock().fetched["/tmp/mise"], "https://mise.jdx.dev/mise");
    assert_eq!(digest(""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
}

#[test]
fn mise_keeps_defaults_and_versions_apart() {
    let fake = FakeSys::new();
    fake.lock().upgrades.insert("mise:node@22".into(), "22.12.0".into());

    fake.run(Command::new(&["mise", "use", "-g", "node@22", "npm:@openai/codex@latest"])).unwrap();
    fake.run(Command::new(&["mise", "install", "node@20"])).unwrap();

    let listed = fake.run(Command::new(&["mise", "ls"])).unwrap().stdout;
    assert_eq!(
        listed,
        "node  20  ~/.config/mise/config.toml\nnode  22  ~/.config/mise/config.toml\nnode  22.12.0  ~/.config/mise/config.toml\nnpm:@openai/codex  latest  ~/.config/mise/config.toml\n"
    );

    let state = fake.lock();
    assert_eq!(state.files[MISE_GLOBAL_CONFIG], b"[tools]\n\"node\" = \"22\"\n\"npm:@openai/codex\" = \"latest\"\n");
}

#[test]
fn claude_and_codex_keep_their_mcp_servers_in_their_own_file() {
    let fake = FakeSys::new();
    fake.lock().users.insert("dev".into(), "/home/dev".into());

    fake.run(Command::new(&["claude", "mcp", "add", "--scope", "user", "pupitre", "--", "pupitred", "mcp"]).by("dev")).unwrap();
    fake.run(Command::new(&["codex", "mcp", "add", "pupitre", "--", "pupitred", "mcp"]).by("dev")).unwrap();

    {
        let state = fake.lock();
        assert_eq!(
            state.files["/home/dev/.claude.json"],
            br#"{"mcpServers":{"pupitre":{"args":["mcp"],"command":"pupitred","env":{},"type":"stdio"}}}"#
        );
        assert_eq!(state.files["/home/dev/.codex/config.toml"], b"[mcp_servers.pupitre]\ncommand = \"pupitred\"\nargs = [\"mcp\"]\n");
    }

    fake.run(Command::new(&["claude", "mcp", "remove", "pupitre"]).by("dev")).unwrap();
    let missing = fake.run(Command::new(&["claude", "mcp", "remove", "pupitre"]).by("dev")).unwrap_err();

    assert_eq!(missing.to_string(), "claude: exit 1: No MCP server found with name: pupitre");
}

#[test]
fn the_firewall_prints_as_ufw_does() {
    let fake = FakeSys::new();

    for argv in [
        vec!["ufw", "default", "deny", "incoming"],
        vec!["ufw", "default", "allow", "outgoing"],
        vec!["ufw", "allow", "22/tcp", "comment", "ssh"],
        vec!["ufw", "allow", "in", "on", "tailscale0"],
        vec!["ufw", "--force", "enable"],
    ] {
        fake.run(Command::new(&argv)).unwrap();
    }

    let added = fake.run(Command::new(&["ufw", "show", "added"])).unwrap().stdout;
    assert_eq!(
        added,
        "Added user rules (see 'ufw status' for running firewall):\nufw allow 22/tcp comment 'ssh'\nufw allow in on tailscale0\n"
    );

    let status = fake.run(Command::new(&["ufw", "status"])).unwrap().stdout;
    assert!(status.contains("Default: deny (incoming), allow (outgoing), disabled (routed)\n"), "{status}");
    assert!(status.contains("22/tcp                     ALLOW IN    Anywhere\n"), "{status}");
    assert!(status.contains("Anywhere on tailscale0 (v6) ALLOW IN    Anywhere (v6)\n"), "{status}");
}

#[test]
fn ss_and_ps_show_what_the_windows_serve() {
    let fake = FakeSys::new();
    {
        let mut state = fake.lock();
        state.sessions.insert("pupitre".into());
        state.serves("shop/web", 3000);
        state.spawn(Proc { pid: 77, ppid: 1, rss: 2048, cpu: 0.25, etimes: 9, args: "node server.js".into(), ..Proc::default() });
    }

    tmux(&fake, &["new-window", "-t", "=pupitre", "-n", "shop/web"]).unwrap();

    let ss = fake.run(Command::new(&["ss", "-ltnp"])).unwrap().stdout;
    assert_eq!(ss, "LISTEN 0      511          127.0.0.1:3000          0.0.0.0:*    users:((\"node\",pid=4000,fd=23))\n");

    let ps = fake.run(Command::new(&["ps", "-eo", "pid=,user=,pcpu=,comm="])).unwrap().stdout;
    assert_eq!(ps, "77 dev 0.2 node\n4000 dev 0.0 zsh\n");
}
