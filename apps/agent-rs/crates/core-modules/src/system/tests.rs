use std::collections::BTreeMap;

use contract::{PROBLEM_PATTERN, ServiceState, StepStatus};
use modtest::{FakeSys, Options, UnitState, new_context};
use modules::{Context, Module as _};
use serde_json::json;

use super::manifest::manifest;
use super::module::{
    APT_PERIODIC_PATH, AUTHORIZED_KEYS_PATH, BASHRC_PATH, CONFIG_DIR, FSTAB_LINE, GITCONFIG_PATH, LOCAL_BIN_DIR, LOCAL_DIR,
    LOCAL_SHARE_DIR, LOG_ROTATION_PATH, PASSWD_PATH, SSH_DIR, SUDOERS_PATH, SYSCTL_PATH, TIMEZONE_PATH, TMUX_PATH, ZSHRC_PATH,
};
use super::templates::{APT_PERIODIC, SYSCTL, TMUX_CONF, ZSHRC_BASE, agent_log_rotation};
use super::user::{install_agent_unit, prepare_home};
use super::{HOME, ID, Module, PACKAGES, PROJECTS_DIR, UNIT, UNIT_FILE, UNIT_PATH};

const ROOT_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILykUfO8a7qKBQHbW/KSfnaTtl1nAJxVpOzifJBri1Hl jordan@laptop";
const PASSWD: &str = "root:x:0:0:root:/root:/bin/bash\ndev:x:1000:1000::/home/dev:/usr/bin/zsh\n";

fn restricted_key() -> String {
    format!(r#"no-port-forwarding,command="echo Please login as ubuntu" {ROOT_KEY}"#)
}

fn bare_machine() -> FakeSys {
    let fake = FakeSys::new();
    let mut state = fake.lock();
    state.files.insert("/proc/meminfo".into(), b"MemTotal:        4015000 kB\nMemFree:          200000 kB\n".to_vec());
    state.files.insert("/proc/swaps".into(), b"Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority\n".to_vec());
    state.files.insert("/etc/os-release".into(), b"NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\n".to_vec());
    state.files.insert("/root/.ssh/authorized_keys".into(), format!("{ROOT_KEY}\n").into_bytes());
    state.units.insert("apt-daily.timer".into(), UnitState::Active);
    state.units.insert("apt-daily-upgrade.timer".into(), UnitState::Active);
    drop(state);

    fake
}

fn context(fake: &FakeSys) -> Context {
    let values = modtest::values(json!({"timezone": "Europe/Paris", "git_name": "Jordan Monier", "git_email": "jordan@example.org"}));

    new_context(fake, Options { manifest: manifest(), values, ..Options::default() })
}

fn run(ctx: &Context) {
    Module.install(ctx).unwrap();
    Module.configure(ctx).unwrap();
}

fn statuses(ctx: &Context) -> BTreeMap<String, StepStatus> {
    ctx.events().into_iter().map(|event| (event.step, event.status)).collect()
}

fn text(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

fn present(fake: &FakeSys, path: &str) -> bool {
    fake.lock().files.contains_key(path)
}

fn commands(fake: &FakeSys) -> String {
    fake.lock().commands().join("\n")
}

fn installed(fake: &FakeSys, pkg: &str) -> bool {
    fake.lock().packages.get(pkg).is_some_and(|version| !version.is_empty())
}

fn owner(fake: &FakeSys, path: &str) -> String {
    fake.lock().owners.get(path).cloned().unwrap_or_default()
}

fn unit(fake: &FakeSys, name: &str) -> UnitState {
    fake.lock().units.get(name).copied().unwrap_or_default()
}

fn restarts(fake: &FakeSys, name: &str) -> usize {
    fake.lock().restarts.get(name).copied().unwrap_or_default()
}

fn mark_zsh_login(fake: &FakeSys) {
    fake.lock().files.insert(PASSWD_PATH.into(), PASSWD.as_bytes().to_vec());
}

#[test]
fn install_on_a_bare_machine() {
    let fake = bare_machine();
    let ctx = context(&fake);

    run(&ctx);

    for pkg in PACKAGES.iter().chain(&["earlyoom"]) {
        assert!(installed(&fake, pkg), "{pkg} not installed");
    }

    let commands = commands(&fake);
    for want in [
        "fallocate -l 2G /swapfile",
        "mkswap /swapfile",
        "swapon /swapfile",
        "timedatectl set-timezone Europe/Paris",
        "useradd --create-home --user-group --shell /usr/bin/zsh dev",
        "sysctl -q -p /etc/sysctl.d/99-pupitre.conf",
    ] {
        assert!(commands.contains(want), "command {want:?} not run:\n{commands}");
    }

    assert!(
        unit(&fake, "earlyoom") == UnitState::Active && unit(&fake, "systemd-oomd") != UnitState::Active,
        "memory guard units = {:?}",
        fake.lock().units
    );
    assert!(text(&fake, "/etc/fstab").contains(FSTAB_LINE) && fake.lock().users.contains_key("dev"), "swap not in fstab or dev missing");

    let rotation = agent_log_rotation();
    let root_keys = format!("{ROOT_KEY}\n");
    let files = [
        (SUDOERS_PATH, sudo::OPEN),
        (SYSCTL_PATH, SYSCTL),
        (APT_PERIODIC_PATH, APT_PERIODIC),
        (LOG_ROTATION_PATH, rotation.as_str()),
        (TIMEZONE_PATH, "Europe/Paris\n"),
        (TMUX_PATH, TMUX_CONF),
        (AUTHORIZED_KEYS_PATH, root_keys.as_str()),
    ];
    for (path, want) in files {
        assert_eq!(text(&fake, path), want, "{path}");
    }

    let state = fake.lock();
    assert!(
        state.modes.get(SUDOERS_PATH) == Some(&0o440) && state.modes.get(AUTHORIZED_KEYS_PATH) == Some(&0o600),
        "modes: sudoers {:?}, authorized_keys {:?}",
        state.modes.get(SUDOERS_PATH),
        state.modes.get(AUTHORIZED_KEYS_PATH)
    );
    drop(state);

    for path in [SSH_DIR, CONFIG_DIR, PROJECTS_DIR, AUTHORIZED_KEYS_PATH, ZSHRC_PATH, TMUX_PATH, GITCONFIG_PATH] {
        assert_eq!(owner(&fake, path), "dev:dev", "{path}");
    }

    let zshrc = text(&fake, ZSHRC_PATH);
    for want in [
        ZSHRC_BASE,
        "# >>> pupitre core.system >>>",
        "export PROJECTS_DIR='/home/dev/projects' PUPITRE_PROJECTS_DIR='/home/dev/projects' PUPITRE=1",
        r#"eval "$(/usr/local/bin/pupitred env 2>/dev/null)""#,
        "add-zsh-hook chpwd _pupitre_env",
        r"\e]133;A\a",
        r"\e]133;B\a",
        r"\e]133;C\a",
        r"\e]133;D;%s\a",
        r"\e]7;file://",
        r#"mise" activate zsh"#,
        "# <<< pupitre core.system <<<",
    ] {
        assert!(zshrc.contains(want), ".zshrc lacks {want:?}:\n{zshrc}");
    }

    let gitconfig = text(&fake, GITCONFIG_PATH);
    assert!(gitconfig.contains("\tname = \"Jordan Monier\"\n\temail = \"jordan@example.org\"\n"), ".gitconfig = {gitconfig:?}");

    for (step, status) in statuses(&ctx) {
        assert_ne!(status, StepStatus::Fail, "step {step} failed");
    }

    let status = Module.status(&ctx).unwrap();
    assert!(
        status.installed && status.configured && status.version == "Ubuntu 24.04.1 LTS" && status.state == ServiceState::Running,
        "status = {status:?}"
    );

    contract::validate_value("ServiceStatusResult", &status.service(&manifest())).unwrap();
}

#[test]
fn replay_on_an_installed_machine_changes_nothing() {
    let fake = bare_machine();
    run(&context(&fake));
    mark_zsh_login(&fake);

    let mutations = fake.lock().mutations.len();
    let ctx = context(&fake);
    run(&ctx);

    for (step, status) in statuses(&ctx) {
        assert_eq!(status, StepStatus::Skip, "replay: {step}");
    }

    let state = fake.lock();
    assert_eq!(state.mutations.len(), mutations, "replay wrote to the machine: {:?}", &state.mutations[mutations..]);
}

#[test]
fn upgrade_leaves_the_sudo_password_rule_in_place() {
    let fake = bare_machine();
    run(&context(&fake));
    mark_zsh_login(&fake);
    fake.lock().files.insert(SUDOERS_PATH.into(), sudo::RESTRICTED.as_bytes().to_vec());

    let status = Module.check(&context(&fake)).unwrap();
    assert!(status.configured, "a machine under the password rule must read as configured: {status:?}");

    let ctx = context(&fake);
    Module.upgrade(&ctx).unwrap();

    assert!(
        text(&fake, SUDOERS_PATH) == sudo::RESTRICTED && statuses(&ctx)["grant-sudo"] == StepStatus::Skip,
        "sudoers = {:?}, steps {:?}",
        text(&fake, SUDOERS_PATH),
        statuses(&ctx)
    );
}

#[test]
fn upgrade_brings_a_package_added_since_the_install() {
    let fake = bare_machine();
    run(&context(&fake));
    mark_zsh_login(&fake);
    fake.lock().packages.remove("rsync");

    let status = Module.check(&context(&fake)).unwrap();
    assert!(status.installed, "a machine missing a package added since must still read as installed: {status:?}");

    let ctx = context(&fake);
    Module.upgrade(&ctx).unwrap();

    assert!(
        installed(&fake, "rsync") && statuses(&ctx)["install-packages"] == StepStatus::Ok,
        "upgrade must install rsync: steps {:?}",
        statuses(&ctx)
    );

    let again = context(&fake);
    Module.upgrade(&again).unwrap();

    assert_eq!(statuses(&again)["install-packages"], StepStatus::Skip, "a second upgrade must find nothing missing");
}

#[test]
fn swap_and_memory_guard_follow_the_machine() {
    let fake = bare_machine();
    fake.lock().files.insert("/proc/meminfo".into(), b"MemTotal:       16318000 kB\n".to_vec());
    fake.lock().packages.insert("systemd-oomd".into(), "255".into());

    Module.install(&context(&fake)).unwrap();

    assert!(commands(&fake).contains("fallocate -l 4G /swapfile"), "16 GB machine must get a 4G swap:\n{}", commands(&fake));
    assert!(
        unit(&fake, "systemd-oomd") == UnitState::Active && !installed(&fake, "earlyoom"),
        "systemd-oomd must be preferred when present: units {:?}",
        fake.lock().units
    );

    let with_swap = bare_machine();
    with_swap
        .lock()
        .files
        .insert("/proc/swaps".into(), b"Filename\tType\tSize\tUsed\tPriority\n/dev/vda2\tpartition\t2097148\t0\t-2\n".to_vec());
    let ctx = context(&with_swap);

    Module.install(&ctx).unwrap();

    assert!(
        statuses(&ctx)["create-swap"] == StepStatus::Skip && !commands(&with_swap).contains("fallocate"),
        "an existing swap must be kept"
    );
}

#[test]
fn swap_failure_is_a_warning_not_a_failure() {
    let fake = bare_machine();
    fake.lock().fail_program("fallocate", "fallocate: fallocate failed: Operation not supported");
    let ctx = context(&fake);

    Module.install(&ctx).unwrap();

    assert!(
        statuses(&ctx)["create-swap"] == StepStatus::Ok && !text(&fake, "/etc/fstab").contains("swapfile"),
        "create-swap = {:?}, fstab = {:?}",
        statuses(&ctx)["create-swap"],
        text(&fake, "/etc/fstab")
    );

    let output = ctx.output().join("\n");
    assert!(output.contains("! the swap file was not created"), "no warning in output:\n{output}");
}

#[test]
fn failed_package_reports_replay() {
    let fake = bare_machine();
    fake.lock().fail_package("git", "E: Unable to locate package git");
    let ctx = context(&fake);

    let refused = Module.install(&ctx).unwrap_err();
    assert!(
        refused.to_string().contains("core.system · install-packages : packages not found or refused: git"),
        "unexpected error: {refused}"
    );

    let last = ctx.events().pop().unwrap();
    assert!(last.status == StepStatus::Fail && last.replay == format!("sudo pupitred install --only={ID}"), "unexpected event: {last:?}");
    assert!(installed(&fake, "zsh"), "the other packages must still be installed one by one");
}

#[test]
fn seeding_skips_restricted_keys_and_keeps_dev_keys() {
    let fake = bare_machine();
    fake.lock().files.insert("/root/.ssh/authorized_keys".into(), format!("{}\n", restricted_key()).into_bytes());
    let ctx = context(&fake);

    run(&ctx);

    assert!(
        !present(&fake, AUTHORIZED_KEYS_PATH) && statuses(&ctx)["seed-authorized-keys"] == StepStatus::Skip,
        "a command-restricted key must not open dev: {:?}",
        text(&fake, AUTHORIZED_KEYS_PATH)
    );

    let fake = bare_machine();
    fake.lock().files.insert(
        AUTHORIZED_KEYS_PATH.into(),
        b"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILykUfO8a7qKBQHbW/KSfnaTtl1nAJxVpOzifJBri1Hl other@laptop\n# platform block\n".to_vec(),
    );
    run(&context(&fake));

    let got = text(&fake, AUTHORIZED_KEYS_PATH);
    assert!(
        got.matches("ssh-ed25519").count() == 1 && got.contains("# platform block"),
        "dev keys must be kept and not duplicated: {got:?}"
    );
}

/// Root writes dev's authorized_keys, so a link dev plants there must not pull another file in.
#[test]
fn seeding_refuses_an_authorized_keys_link_out_of_the_home() {
    let fake = bare_machine();
    fake.lock().files.insert("/etc/shadow".into(), b"root:$6$secret:20000:0:99999:7:::\n".to_vec());
    fake.lock().links.insert(AUTHORIZED_KEYS_PATH.into(), "/etc/shadow".into());
    let ctx = context(&fake);

    Module.install(&ctx).unwrap();
    assert!(Module.configure(&ctx).is_err(), "a link out of the home was read as dev's keys");

    assert_eq!(statuses(&ctx)["seed-authorized-keys"], StepStatus::Fail);
    assert!(!text(&fake, AUTHORIZED_KEYS_PATH).contains("secret"), "the linked file reached dev's authorized_keys");
}

#[test]
fn existing_user_gets_zsh_and_sudo() {
    let fake = bare_machine();
    fake.lock().users.insert("dev".into(), "/home/dev".into());
    fake.lock().files.insert(PASSWD_PATH.into(), b"dev:x:1000:1000::/home/dev:/bin/bash\n".to_vec());

    run(&context(&fake));

    let commands = commands(&fake);
    assert!(
        !commands.contains("useradd") && commands.contains("chsh -s /usr/bin/zsh dev"),
        "existing user must only change shell:\n{commands}"
    );
}

#[test]
fn a_half_made_swap_file_is_removed_and_the_next_run_tries_again() {
    let fake = bare_machine();
    fake.lock().fail_program("mkswap", "mkswap: /swapfile: insecure permissions 0644");
    let ctx = context(&fake);

    Module.install(&ctx).unwrap();

    assert!(
        !present(&fake, "/swapfile") && statuses(&ctx)["create-swap"] == StepStatus::Ok,
        "swapfile present {}, create-swap = {:?}",
        present(&fake, "/swapfile"),
        statuses(&ctx)["create-swap"]
    );

    fake.lock().failures.remove("mkswap");
    let ctx = context(&fake);

    Module.install(&ctx).unwrap();

    let commands = commands(&fake);
    assert!(
        statuses(&ctx)["create-swap"] == StepStatus::Ok
            && commands.matches("fallocate -l 2G /swapfile").count() == 2
            && text(&fake, "/etc/fstab").contains("/swapfile"),
        "create-swap = {:?}, fstab = {:?}:\n{commands}",
        statuses(&ctx)["create-swap"],
        text(&fake, "/etc/fstab")
    );
}

#[test]
fn uninstall_removes_only_what_the_module_wrote() {
    let fake = bare_machine();
    run(&context(&fake));

    Module.uninstall(&context(&fake)).unwrap();

    for path in [SUDOERS_PATH, SYSCTL_PATH, APT_PERIODIC_PATH, LOG_ROTATION_PATH] {
        assert!(!present(&fake, path), "{path} still present");
    }

    assert!(!text(&fake, ZSHRC_PATH).contains("pupitre") && !text(&fake, GITCONFIG_PATH).contains("[user]"), "blocks still present");
    assert!(
        fake.lock().users.contains_key("dev") && installed(&fake, "git") && text(&fake, AUTHORIZED_KEYS_PATH) == format!("{ROOT_KEY}\n"),
        "uninstall must keep the user, the packages and the keys"
    );
}

#[test]
fn shell_markers_are_laid_down_for_zsh_and_bash() {
    let fake = bare_machine();
    run(&context(&fake));

    let markers = [
        r"\e]133;A",
        r"\e]133;B",
        r"\e]133;C",
        r"\e]133;D",
        r"\e]7;file://",
        "PUPITRE=1",
        r#"eval "$(/usr/local/bin/pupitred env 2>/dev/null)""#,
    ];

    let shells: [(&str, &[&str]); 2] = [
        (ZSHRC_PATH, &[r#"mise" activate zsh"#, "add-zsh-hook precmd _pupitre_precmd"]),
        (BASHRC_PATH, &[r#"mise" activate bash"#, "PROMPT_COMMAND=", "trap '_pupitre_preexec' DEBUG"]),
    ];

    for (path, extra) in shells {
        let content = text(&fake, path);

        for want in markers.iter().chain(extra) {
            assert!(content.contains(want), "{path} lacks {want:?}:\n{content}");
        }
    }

    assert_eq!(owner(&fake, BASHRC_PATH), "dev:dev");
}

#[test]
fn two_passes_leave_a_single_shell_fragment() {
    let fake = bare_machine();
    run(&context(&fake));

    let before = [(ZSHRC_PATH, text(&fake, ZSHRC_PATH)), (BASHRC_PATH, text(&fake, BASHRC_PATH))];

    let ctx = context(&fake);
    Module.configure(&ctx).unwrap();

    for (path, first) in before {
        let content = text(&fake, path);

        assert_eq!(content.matches(&format!("# >>> pupitre {ID} >>>")).count(), 1, "{path} after two passes:\n{content}");
        assert_eq!(content, first, "{path} changed on the second pass");
    }

    for step in ["write-zshrc", "write-bashrc"] {
        assert_eq!(statuses(&ctx)[step], StepStatus::Skip, "{step} on the second pass");
    }
}

#[test]
fn dev_command_is_linked_to_the_binary_and_removed_on_uninstall() {
    let fake = bare_machine();
    run(&context(&fake));

    assert_eq!(fake.lock().links.get(devcli::LINK).map(String::as_str), Some(devcli::BINARY));

    Module.uninstall(&context(&fake)).unwrap();

    assert!(!fake.lock().links.contains_key(devcli::LINK), "the link survives the uninstall");
    assert!(!text(&fake, BASHRC_PATH).contains("pupitre"), "the bash fragment survives the uninstall");
}

#[test]
fn configure_installs_and_enables_the_agent_service() {
    let fake = bare_machine();
    let ctx = context(&fake);

    run(&ctx);

    let unit_file = text(&fake, UNIT_PATH);
    assert!(unit_file.contains("pupitred daemon") && unit_file.contains("Restart=always"), "unit:\n{unit_file}");
    assert_eq!(unit(&fake, UNIT), UnitState::Active);
    assert_eq!(statuses(&ctx)["install-agent-unit"], StepStatus::Ok);

    let replayed = context(&fake);
    run(&replayed);

    assert_eq!(statuses(&replayed)["install-agent-unit"], StepStatus::Skip);
}

#[test]
fn uninstall_takes_the_agent_service_away() {
    let fake = bare_machine();
    run(&context(&fake));

    Module.uninstall(&context(&fake)).unwrap();

    assert!(!present(&fake, UNIT_PATH), "the unit stayed in place");
}

#[test]
fn prepare_home_gives_local_back_to_dev() {
    let fake = bare_machine();
    let mut state = fake.lock();
    state.users.insert("dev".into(), HOME.into());
    state.dirs.extend([HOME.to_string(), SSH_DIR.into(), CONFIG_DIR.into(), LOCAL_DIR.into(), LOCAL_BIN_DIR.into()]);
    state.owners.insert(HOME.into(), "dev:dev".into());
    state.owners.insert(LOCAL_BIN_DIR.into(), "dev:dev".into());
    state.files.insert(format!("{LOCAL_BIN_DIR}/mise"), b"elf".to_vec());
    state.owners.insert(format!("{LOCAL_BIN_DIR}/mise"), "dev:dev".into());
    drop(state);
    let ctx = context(&fake);

    prepare_home(&ctx).unwrap();

    for dir in [LOCAL_DIR, LOCAL_BIN_DIR, LOCAL_SHARE_DIR] {
        assert!(fake.lock().dirs.contains(dir) && owner(&fake, dir) == "dev:dev", "{dir}: owner {:?}", owner(&fake, dir));
    }

    let last = ctx.events().pop().unwrap();
    assert!(last.step == "prepare-home" && last.status == StepStatus::Ok, "event = {last:?}");

    prepare_home(&ctx).unwrap();

    assert_eq!(ctx.events().pop().unwrap().status, StepStatus::Skip, "second pass must skip");
}

#[test]
fn prepare_home_gives_a_preexisting_home_back_to_dev() {
    let fake = bare_machine();
    fake.lock().dirs.insert(HOME.into());
    fake.lock().files.insert(format!("{HOME}/.profile"), b"# leftover\n".to_vec());

    run(&context(&fake));

    assert!(
        owner(&fake, HOME) == "dev:dev" && owner(&fake, &format!("{HOME}/.profile")) == "dev:dev",
        "home owner {:?}, leftover owner {:?}",
        owner(&fake, HOME),
        owner(&fake, &format!("{HOME}/.profile"))
    );

    let again = context(&fake);
    run(&again);

    assert_eq!(statuses(&again)["prepare-home"], StepStatus::Skip);
}

#[test]
fn install_agent_unit_restarts_the_daemon_on_a_changed_unit() {
    let fake = bare_machine();
    run(&context(&fake));
    fake.lock().files.insert(UNIT_PATH.into(), b"[Service]\nExecStart=/usr/local/bin/pupitred daemon\n".to_vec());

    install_agent_unit(&context(&fake)).unwrap();

    assert!(text(&fake, UNIT_PATH) == UNIT_FILE && restarts(&fake, UNIT) == 1, "restarts {}", restarts(&fake, UNIT));

    let again = context(&fake);
    install_agent_unit(&again).unwrap();

    assert!(statuses(&again)["install-agent-unit"] == StepStatus::Skip && restarts(&fake, UNIT) == 1, "replay = {:?}", statuses(&again));
}

#[test]
fn timezone_failure_is_a_warning_not_a_failure() {
    let fake = bare_machine();
    fake.lock().fail_program("timedatectl", "Failed to set time zone: Invalid time zone 'Europe/Paris'");
    let ctx = context(&fake);

    run(&ctx);

    assert!(
        statuses(&ctx)["set-timezone"] == StepStatus::Ok && fake.lock().users.contains_key("dev"),
        "set-timezone = {:?}",
        statuses(&ctx)["set-timezone"]
    );

    let output = ctx.output().join("\n");
    assert!(output.contains("! the time zone was not set"), "no warning in output:\n{output}");
}

#[test]
fn upgrade_takes_every_package_in_one_apt_call() {
    let fake = bare_machine();
    run(&context(&fake));
    fake.lock().files.insert(PASSWD_PATH.into(), b"dev:x:1000:1000::/home/dev:/usr/bin/zsh\n".to_vec());
    fake.lock().upgrades.insert("git".into(), "2.50".into());
    fake.lock().upgrades.insert("tmux".into(), "3.5".into());
    let before = fake.lock().calls.len();

    let ctx = context(&fake);
    Module.upgrade(&ctx).unwrap();

    let installs =
        fake.lock().calls[before..].iter().filter(|call| call.argv[0] == "apt-get" && call.argv.join(" ").contains(" install ")).count();
    let state = fake.lock();
    assert!(
        installs == 1
            && state.packages.get("git").map(String::as_str) == Some("2.50")
            && state.packages.get("tmux").map(String::as_str) == Some("3.5")
            && statuses(&ctx)["upgrade-packages"] == StepStatus::Ok,
        "{installs} apt-get install call(s), packages {:?}, steps {:?}",
        state.packages,
        statuses(&ctx)
    );
    drop(state);

    let again = context(&fake);
    Module.upgrade(&again).unwrap();

    assert_eq!(statuses(&again)["upgrade-packages"], StepStatus::Skip);
}

#[test]
fn a_git_name_with_a_control_character_is_refused_before_it_reaches_gitconfig() {
    let none = |_: &str, _: &str| -> Vec<String> { Vec::new() };

    for name in ["Jordan\n[core]\n\tsshCommand = evil", "Jordan\rMonier", "Jordan\x00", "Jordan\x7f"] {
        let values = modtest::values(json!({"git_name": name, "git_email": "jordan@example.org"}));
        let problems = contract::validate_module(&manifest(), &values, &none);

        assert!(
            problems.len() == 1 && problems[0].field == "git_name" && problems[0].code == PROBLEM_PATTERN,
            "git_name {name:?}: problems = {problems:?}"
        );
    }

    let values = modtest::values(json!({"git_name": "Jordan Monier-Éloi", "git_email": "jordan@example.org"}));
    let problems = contract::validate_module(&manifest(), &values, &none);
    assert!(problems.is_empty(), "an ordinary name must pass: {problems:?}");
}
