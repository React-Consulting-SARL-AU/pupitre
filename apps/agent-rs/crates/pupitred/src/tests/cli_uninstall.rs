use core_modules::system::{RESUME_UNIT, RESUME_UNIT_FILE, RESUME_UNIT_PATH, UNIT, UNIT_FILE, UNIT_PATH};
use sys::fake::UnitState;

use super::cli_keys::{CLIENT_KEY, LOST_KEY};
use super::{Ran, Setup};
use crate::cli_uninstall::LOG_ROTATION_PATH;

const AGENT_BINARY: &str = selfupdate::DEFAULT_BINARY_PATH;
const GALLERY_UNIT_PATH: &str = "/etc/systemd/system/pupitre-shots.service";
const MAILPIT_UNIT_PATH: &str = "/etc/systemd/system/pupitre-mailpit.service";
const MAILPIT_UNIT: &str = "[Service]\nExecStart=/usr/local/bin/mailpit --smtp 127.0.0.1:1025\n";
const ZSHRC: &str = "/home/dev/.zshrc";
const ZSHRC_BLOCK: &str = "# >>> pupitre core.system >>>\nexport PROJECTS_DIR='/home/dev/projects'\n# <<< pupitre core.system <<<\n";
const SERVICES_ENV: &str = "POSTGRES_PASSWORD=s3cret\n";

fn installed_machine(uid: u32) -> Setup {
    let setup = Setup::new();
    setup.set_euid(uid);

    {
        let mut state = setup.fake.lock();

        for (path, content) in [
            (UNIT_PATH, UNIT_FILE),
            (RESUME_UNIT_PATH, RESUME_UNIT_FILE),
            (GALLERY_UNIT_PATH, "[Service]\nUser=dev\nExecStart=/usr/local/bin/pupitred gallery --dir=/home/dev/shots --port=8099\n"),
            (MAILPIT_UNIT_PATH, MAILPIT_UNIT),
            (AGENT_BINARY, "pupitred binary"),
            (ai::browser::RETIRED_LINK, "pupitred binary"),
            ("/usr/local/bin/mailpit", "mailpit binary"),
            (sudo::PATH, sudo::RESTRICTED),
            (sys::env::PATH, SERVICES_ENV),
            ("/etc/pupitre/install.json", r#"{"modules":["core.system"]}"#),
            ("/etc/pupitre/demo/tool.demo.conf", "port=8080\n"),
            ("/var/lib/pupitre/report.json", "{}"),
            ("/var/log/pupitre.log", "journal\n"),
            ("/var/log/pupitre.log.1", "older\n"),
            ("/var/log/syslog", "system\n"),
            (LOG_ROTATION_PATH, "/var/log/pupitre.log {}\n"),
            (ZSHRC, ZSHRC_BLOCK),
        ] {
            state.files.insert(path.to_string(), content.as_bytes().to_vec());
        }

        state.files.insert(
            keys::DEFAULT_PATH.to_string(),
            format!("{CLIENT_KEY}\n# >>> pupitre keys >>>\n{LOST_KEY}\n# <<< pupitre keys <<<\n").into_bytes(),
        );

        for unit in [UNIT, RESUME_UNIT, "pupitre-shots", "pupitre-mailpit"] {
            state.units.insert(unit.to_string(), UnitState::Active);
        }

        state.links.insert(devcli::LINK.to_string(), AGENT_BINARY.to_string());
        state.modes.insert(sudo::PATH.to_string(), 0o440);
        state.modes.insert(sys::env::PATH.to_string(), 0o600);
    }

    setup
}

fn uninstall_with(setup: &Setup, terminal: bool, answer: &str, args: &[&str]) -> Ran {
    setup.set_terminal(terminal);

    setup.run_with(&[&["uninstall"], args].concat(), answer.as_bytes())
}

fn commands(setup: &Setup) -> Vec<String> {
    setup.fake.lock().commands()
}

#[test]
fn uninstall_removes_the_agent_and_keeps_the_clients_server() {
    let setup = installed_machine(0);
    let keys_before = setup.file(keys::DEFAULT_PATH);

    let ran = setup.run(&["uninstall", "--yes"]);
    assert_eq!(ran.code, 0, "stdout = {}, stderr = {}", ran.stdout, ran.stderr);

    for gone in [
        UNIT_PATH,
        RESUME_UNIT_PATH,
        GALLERY_UNIT_PATH,
        AGENT_BINARY,
        ai::browser::RETIRED_LINK,
        "/etc/pupitre/install.json",
        "/etc/pupitre/demo/tool.demo.conf",
        "/etc/pupitre/server.token",
        "/var/lib/pupitre/report.json",
        "/var/lib/pupitre/license.json",
        "/var/log/pupitre.log",
        "/var/log/pupitre.log.1",
        LOG_ROTATION_PATH,
    ] {
        assert!(setup.file(gone).is_none(), "{gone} is still there");
    }

    assert!(!setup.fake.lock().links.contains_key(devcli::LINK), "the dev link is still there");

    for (path, want) in [
        (sys::env::PATH, SERVICES_ENV),
        (MAILPIT_UNIT_PATH, MAILPIT_UNIT),
        ("/usr/local/bin/mailpit", "mailpit binary"),
        ("/var/log/syslog", "system\n"),
        (ZSHRC, ZSHRC_BLOCK),
        (keys::DEFAULT_PATH, keys_before.as_deref().unwrap()),
        (sudo::PATH, sudo::PASSWORD),
    ] {
        assert_eq!(setup.file(path).as_deref(), Some(want), "{path}");
    }

    {
        let state = setup.fake.lock();
        assert_eq!((state.modes.get(sys::env::PATH), state.modes.get(sudo::PATH)), (Some(&0o600), Some(&0o440)));
        assert_eq!(state.units.get("pupitre-mailpit"), Some(&UnitState::Active), "the client's mailpit was stopped");
    }

    assert!(ran.stdout.contains(sys::env::PATH) && ran.stdout.contains("delete it in the app"), "stdout = {}", ran.stdout);
}

#[test]
fn uninstall_stops_the_agent_but_leaves_the_resumed_projects_running() {
    let setup = installed_machine(0);

    let ran = setup.run(&["uninstall", "--yes"]);
    assert_eq!(ran.code, 0, "stderr = {}", ran.stderr);

    let ran_commands = commands(&setup);

    for want in [
        "systemctl disable --now pupitred",
        "systemctl disable --now pupitre-shots",
        "systemctl disable pupitre-resume",
        "systemctl daemon-reload",
    ] {
        assert!(ran_commands.iter().any(|command| command == want), "{want} not run:\n{}", ran_commands.join("\n"));
    }

    for refused in ["systemctl disable --now pupitre-resume", "systemctl stop pupitre-resume", "systemctl disable --now pupitre-mailpit"] {
        assert!(!ran_commands.iter().any(|command| command == refused), "{refused} was run");
    }
}

#[test]
fn uninstall_checks_the_sudo_rule_before_it_lands() {
    let setup = installed_machine(0);

    let ran = setup.run(&["uninstall", "--yes"]);
    assert_eq!(ran.code, 0, "stderr = {}", ran.stderr);

    let visudo = format!("visudo -c -f {}", sudo::CANDIDATE_PATH);
    assert!(commands(&setup).contains(&visudo), "visudo never checked the candidate:\n{}", commands(&setup).join("\n"));

    assert!(setup.file(sudo::CANDIDATE_PATH).is_none(), "the candidate stayed in sudoers.d");
}

#[test]
fn uninstall_leaves_a_rule_it_did_not_write() {
    for (name, rule) in
        [("passwordless sudo from before decision 0015", sudo::OPEN), ("a rule of the client's", "dev ALL=(ALL) NOPASSWD: /usr/bin/apt\n")]
    {
        let setup = installed_machine(0);
        setup.put(sudo::PATH, rule.as_bytes());

        let ran = setup.run(&["uninstall", "--yes"]);
        let visudo = format!("visudo -c -f {}", sudo::CANDIDATE_PATH);

        assert!(
            ran.code == 0 && setup.file(sudo::PATH).as_deref() == Some(rule) && !commands(&setup).contains(&visudo),
            "{name}: code = {}, sudoers = {:?}, stderr = {}",
            ran.code,
            setup.file(sudo::PATH),
            ran.stderr
        );

        assert!(ran.stdout.contains(&format!("the sudo rule of {} as it is", sudo::PATH)), "{name}: stdout = {}", ran.stdout);
    }
}

#[test]
fn uninstall_keeps_the_sudo_rule_visudo_refuses() {
    let setup = installed_machine(0);
    setup.fake.lock().fail_program("visudo", "parse error");

    let ran = setup.run(&["uninstall", "--yes"]);
    assert!(
        ran.code == 1 && ran.stderr.contains("1 step(s) failed") && ran.stdout.contains(&format!("by hand: sudo visudo -f {}", sudo::PATH)),
        "code = {}, stdout = {}, stderr = {}",
        ran.code,
        ran.stdout,
        ran.stderr
    );

    assert_eq!(setup.file(sudo::PATH).as_deref(), Some(sudo::RESTRICTED));
}

#[test]
fn uninstall_goes_on_past_a_failure_and_keeps_the_binary_to_run_again() {
    let setup = installed_machine(0);
    setup.fake.lock().fail_line("disable --now pupitred", "Failed to disable unit");

    let ran = setup.run(&["uninstall", "--yes"]);
    assert!(
        ran.code == 1 && ran.stdout.contains("by hand: sudo systemctl disable --now pupitred"),
        "code = {}, stdout = {}, stderr = {}",
        ran.code,
        ran.stdout,
        ran.stderr
    );

    assert!(setup.file(UNIT_PATH).is_some(), "the unit of a daemon still running was deleted");
    assert!(setup.file(AGENT_BINARY).is_some(), "the binary went while a step had failed");
    assert!(setup.file("/var/lib/pupitre/report.json").is_none(), "a failure stopped the steps after it");

    setup.fake.lock().line_failures.remove("disable --now pupitred");

    let ran = setup.run(&["uninstall", "--yes"]);
    assert!(
        ran.code == 0 && !ran.stdout.contains("/var/lib/pupitre"),
        "second run: code = {}, stdout = {}, stderr = {}",
        ran.code,
        ran.stdout,
        ran.stderr
    );

    assert!(setup.file(AGENT_BINARY).is_none(), "the second run left the binary");
}

#[test]
fn uninstall_run_again_has_nothing_left_to_remove() {
    let setup = installed_machine(0);

    let ran = setup.run(&["uninstall", "--yes"]);
    assert_eq!(ran.code, 0, "stderr = {}", ran.stderr);

    let calls = setup.fake.lock().calls.len();

    let ran = uninstall_with(&setup, false, "", &[]);
    assert!(ran.code == 0 && ran.stdout.contains("Nothing of the Pupitre agent is left"), "code = {}, stdout = {}", ran.code, ran.stdout);

    for cmd in &setup.fake.lock().calls[calls..] {
        assert_eq!(cmd.argv[0], "readlink", "a run with nothing to remove ran {:?}", cmd.argv);
    }

    assert!(
        setup.file(sys::env::PATH).as_deref() == Some(SERVICES_ENV) && setup.file(sudo::PATH).as_deref() == Some(sudo::PASSWORD),
        "the second run touched what the first one kept"
    );
}

#[test]
fn uninstall_refuses_without_root() {
    let setup = installed_machine(1000);

    let ran = setup.run(&["uninstall", "--yes"]);
    assert!(ran.code == 1 && ran.stderr.contains("sudo pupitred uninstall"), "code = {}, stderr = {}", ran.code, ran.stderr);

    let state = setup.fake.lock();
    assert!(
        state.files.contains_key(AGENT_BINARY) && state.mutations.is_empty(),
        "a refused run changed the machine: {:?}",
        state.mutations
    );
}

#[test]
fn uninstall_asks_before_removing_anything() {
    let setup = installed_machine(0);
    let ran = uninstall_with(&setup, false, "y\n", &[]);
    assert!(
        ran.code == 1 && ran.stderr.contains("--yes") && setup.fake.lock().mutations.is_empty(),
        "not a terminal and no --yes: code = {}, stderr = {}",
        ran.code,
        ran.stderr
    );

    let setup = installed_machine(0);
    let ran = uninstall_with(&setup, true, "\n", &[]);
    assert!(
        ran.code == 1 && ran.stdout.contains("Nothing was removed") && setup.fake.lock().mutations.is_empty(),
        "declined on a terminal: code = {}, stdout = {}",
        ran.code,
        ran.stdout
    );
    assert!(
        ran.stdout.contains("the pupitred service: stopped") && ran.stdout.contains("Kept:") && ran.stdout.contains("[y/N]"),
        "the plan was not shown: {}",
        ran.stdout
    );

    let setup = installed_machine(0);
    let ran = uninstall_with(&setup, true, "yes\n", &[]);
    assert_eq!(ran.code, 0, "confirmed on a terminal: stdout = {}, stderr = {}", ran.stdout, ran.stderr);
    assert!(setup.file(AGENT_BINARY).is_none(), "the binary is still there");
}

#[test]
fn uninstall_says_how_it_is_used() {
    let setup = installed_machine(0);

    for args in [&["uninstall", "--force"][..], &["uninstall", "--yes", "--yes"]] {
        let ran = setup.run(args);
        assert!(
            ran.code == 2 && ran.stderr.contains("usage: sudo pupitred uninstall"),
            "{args:?}: code = {}, stderr = {}",
            ran.code,
            ran.stderr
        );
    }
}

#[test]
fn the_unit_confines_the_daemon() {
    for directive in [
        "ProtectSystem=strict",
        "StateDirectory=pupitre",
        "ReadWritePaths=/var/log /home/dev/.ssh -/etc/pupitre",
        "ProtectKernelTunables=true",
        "RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX",
        "NoNewPrivileges=true",
        "PrivateTmp=true",
    ] {
        assert!(UNIT_FILE.contains(&format!("{directive}\n")), "the unit lacks {directive}");
    }
}
