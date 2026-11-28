// The stand-in for ssh is a shell script.
#![cfg(unix)]

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use data::ssh_config::{Origin, SshPaths, SshServer, app_ssh_paths};
use pupitre_agent_client::key_install::{
    KeyInstall, KeyInstallError, KeyInstallOptions, KeyInstallPhase, Rebuff, authorize_script,
    install_key, offered_args, opens_args, password_args, rebuff_of, write_askpass,
};
use pupitre_agent_client::knock::{
    KnockFailure, KnockOptions, ServerAccess, ServerKnock, ServerReach, knock, knock_args,
};
use pupitre_agent_client::reach::{AddressReach, ReachFailure};
use tempfile::TempDir;

const KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGYlfOv3gSWCcN7f0d5Exampl3KeyBodyForTestsXX laptop";

/// Answers the n-th run with `code-n` and `err-n`, keeping its arguments, input and askpass variables.
struct FakeSsh {
    folder: TempDir,
    program: PathBuf,
}

impl FakeSsh {
    fn new(answers: &[(i32, &str)]) -> Self {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let dir = folder.path().display().to_string();
        let program = folder.path().join("fake-ssh");

        for (index, (code, stderr)) in answers.iter().enumerate() {
            std::fs::write(
                folder.path().join(format!("code-{index}")),
                code.to_string(),
            )
            .unwrap_or_else(|error| panic!("{error}"));
            std::fs::write(folder.path().join(format!("err-{index}")), stderr)
                .unwrap_or_else(|error| panic!("{error}"));
        }

        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\nd='{dir}'\nn=$(cat \"$d/count\" 2>/dev/null || echo 0)\necho $((n+1)) > \"$d/count\"\nprintf '%s\\n' \"$@\" > \"$d/args-$n\"\ncat > \"$d/stdin-$n\"\nenv | grep -E '^(PUPITRE_ASKPASS|SSH_ASKPASS)=' > \"$d/env-$n\"\ncat \"$d/err-$n\" >&2 2>/dev/null\nexit $(cat \"$d/code-$n\" 2>/dev/null || echo 0)\n"
            ),
        )
        .unwrap_or_else(|error| panic!("{error}"));
        Command::new("chmod")
            .args(["+x", &program.display().to_string()])
            .status()
            .unwrap_or_else(|error| panic!("{error}"));

        Self { folder, program }
    }

    fn kept(&self, name: &str) -> String {
        std::fs::read_to_string(self.folder.path().join(name)).unwrap_or_default()
    }

    fn runs(&self) -> usize {
        self.kept("count").trim().parse().unwrap_or(0)
    }
}

fn paths(root: &Path) -> SshPaths {
    app_ssh_paths(root, root)
}

fn server() -> SshServer {
    SshServer {
        id: "srv-1".to_owned(),
        host: "203.0.113.4".to_owned(),
        port: 22,
        user: "root".to_owned(),
        origin: Origin::App,
        slug: None,
        key_path: Some(PathBuf::from("/data/keys/srv-1")),
        host_fingerprint: None,
    }
}

fn install(
    fake: &FakeSsh,
    server: &SshServer,
    password: Option<&str>,
    fresh: bool,
) -> (Result<KeyInstall, KeyInstallError>, Vec<KeyInstallPhase>) {
    let phases = RefCell::new(Vec::new());
    let paths = paths(fake.folder.path());
    let mut note = |phase| phases.borrow_mut().push(phase);

    let result = install_key(KeyInstallOptions {
        ssh: &fake.program,
        server,
        paths: &paths,
        public_key: KEY,
        password,
        fresh_key: fresh,
        identities: &[],
        on_phase: &mut note,
        timeout: Duration::from_secs(5),
    });

    (result, phases.into_inner())
}

#[test]
fn the_script_adds_the_key_once_on_a_locked_down_file() {
    let script = authorize_script(KEY).unwrap_or_default();

    assert!(script.contains(&format!("grep -qxF '{KEY}'")));
    assert!(
        script.find("chmod 600").unwrap_or(usize::MAX) < script.find("printf '%s\\n'").unwrap_or(0)
    );
    assert!(script.contains(r#"[ -n "$(tail -c 1 "$HOME/.ssh/authorized_keys")" ]"#));

    for refused in [
        "ssh-ed25519 AAAA' ; rm -rf ~",
        "not a key",
        "ssh-ed25519 short",
    ] {
        assert_eq!(authorize_script(refused), None, "{refused}");
    }
}

#[test]
fn ssh_s_complaints_are_read_for_what_they_mean() {
    assert_eq!(
        rebuff_of("Permission denied (publickey,password)."),
        Rebuff::Password
    );
    assert_eq!(
        rebuff_of("Permission denied (publickey)."),
        Rebuff::NoPassword
    );
    assert_eq!(
        rebuff_of("@@@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @@@"),
        Rebuff::HostKey
    );
    assert_eq!(
        rebuff_of("ssh: connect to host x port 22: Connection refused"),
        Rebuff::Unreachable
    );
    assert_eq!(rebuff_of("something else"), Rebuff::Other);
}

#[test]
fn a_machine_that_already_opens_gets_nothing_written() {
    let fake = FakeSsh::new(&[(0, "")]);

    let (result, phases) = install(&fake, &server(), None, false);

    assert_eq!(result, Ok(KeyInstall::Opened { installed: false }));
    assert_eq!(phases, [KeyInstallPhase::Reaching]);
    assert_eq!(fake.runs(), 1);
}

#[test]
fn the_key_is_placed_with_what_the_computer_holds_then_verified() {
    let fake = FakeSsh::new(&[(255, "Permission denied (publickey)."), (0, ""), (0, "")]);

    let (result, phases) = install(&fake, &server(), None, false);

    assert_eq!(result, Ok(KeyInstall::Opened { installed: true }));
    assert_eq!(
        phases,
        [
            KeyInstallPhase::Reaching,
            KeyInstallPhase::Authorizing,
            KeyInstallPhase::Verifying
        ]
    );
    assert!(fake.kept("stdin-1").contains(KEY));
    assert!(fake.kept("args-1").contains("IdentitiesOnly=no"));
}

#[test]
fn a_fresh_key_skips_the_first_knock() {
    let fake = FakeSsh::new(&[(0, ""), (0, "")]);

    let (result, phases) = install(&fake, &server(), None, true);

    assert_eq!(result, Ok(KeyInstall::Opened { installed: true }));
    assert_eq!(
        phases,
        [KeyInstallPhase::Authorizing, KeyInstallPhase::Verifying]
    );
}

#[test]
fn a_password_is_asked_then_asked_again_and_never_put_on_the_command_line() {
    let offered = FakeSsh::new(&[(255, "x"), (255, "Permission denied (publickey,password).")]);
    let refused = FakeSsh::new(&[(255, "x"), (255, "Permission denied, please try again.")]);
    let accepted = FakeSsh::new(&[(255, "x"), (0, ""), (0, "")]);

    assert_eq!(
        install(&offered, &server(), None, false).0,
        Ok(KeyInstall::Password { retry: false })
    );
    assert_eq!(
        install(&refused, &server(), Some("hunter2"), false).0,
        Ok(KeyInstall::Password { retry: true })
    );
    assert_eq!(
        install(&accepted, &server(), Some("hunter2"), false).0,
        Ok(KeyInstall::Opened { installed: true })
    );
    assert!(!accepted.kept("args-1").contains("hunter2"));
    assert!(accepted.kept("args-1").contains("PubkeyAuthentication=no"));
    assert!(accepted.kept("env-1").contains("PUPITRE_ASKPASS=hunter2"));
    assert!(accepted.kept("env-1").contains("SSH_ASKPASS="));
    assert!(!accepted.kept("env-2").contains("hunter2"));
}

#[test]
fn keys_only_a_key_that_does_not_open_and_a_system_host_hand_control_back() {
    let keys_only = FakeSsh::new(&[(255, "x"), (255, "Permission denied (publickey).")]);
    let not_taken = FakeSsh::new(&[(255, "x"), (0, ""), (255, "Permission denied (publickey).")]);
    let system = SshServer {
        origin: Origin::System,
        ..server()
    };

    assert_eq!(
        install(&keys_only, &server(), None, false).0,
        Ok(KeyInstall::Manual {
            rebuff: Rebuff::NoPassword,
            detail: "Permission denied (publickey).".to_owned()
        })
    );
    assert!(matches!(
        install(&not_taken, &server(), None, false).0,
        Ok(KeyInstall::Manual {
            rebuff: Rebuff::Other,
            ..
        })
    ));
    assert_eq!(
        install(&keys_only, &system, None, false).0,
        Err(KeyInstallError::SystemHost)
    );
}

#[test]
fn every_run_stands_alone_and_offers_only_what_it_means_to() {
    let root = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let paths = paths(root.path());
    let identities = [PathBuf::from("/home/ada/.ssh/id_ed25519")];

    for args in [
        opens_args(&server(), &paths),
        offered_args(&server(), &paths, &identities),
        password_args(&server(), &paths),
    ] {
        assert_eq!(
            &args[..4],
            ["-o", "ControlPath=none", "-o", "ControlMaster=no"]
        );
    }

    assert!(opens_args(&server(), &paths).contains(&"BatchMode=yes".to_owned()));
    assert!(
        offered_args(&server(), &paths, &identities)
            .contains(&"/home/ada/.ssh/id_ed25519".to_owned())
    );
    assert!(password_args(&server(), &paths).contains(&"NumberOfPasswordPrompts=1".to_owned()));

    let helper =
        write_askpass(&root.path().join("helper")).unwrap_or_else(|error| panic!("{error}"));
    let text = std::fs::read_to_string(&helper).unwrap_or_default();

    assert!(text.contains("$PUPITRE_ASKPASS"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mode = std::fs::metadata(&helper).map(|meta| meta.permissions().mode() & 0o777);
        assert_eq!(mode.ok(), Some(0o700));
    }
}

fn knock_with(
    fake: &FakeSsh,
    target: &ServerKnock,
    reach: AddressReach,
    stale: bool,
) -> ServerReach {
    let paths = paths(fake.folder.path());
    let forget = move || stale;
    let designated = |path: &Path| path.ends_with("picked");

    knock(
        target,
        &paths,
        &move |_, _| reach.clone(),
        &KnockOptions {
            ssh: &fake.program,
            identities: &[],
            timeout: Duration::from_secs(5),
            forget_stale_pin: &forget,
            designated: &designated,
        },
    )
}

fn target(key_file: Option<&str>) -> ServerKnock {
    ServerKnock {
        host: "203.0.113.4".to_owned(),
        port: 22,
        user: "root".to_owned(),
        key_file: key_file.map(PathBuf::from),
    }
}

fn answered() -> AddressReach {
    AddressReach::Reached {
        ms: 12,
        software: "OpenSSH_9.6p1".to_owned(),
    }
}

#[test]
fn a_knock_pins_in_the_app_s_known_hosts_and_offers_only_a_designated_key() {
    let root = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let paths = paths(root.path());
    let args = knock_args(&target(Some("/keys/picked")), &paths, &[]);
    let fake = FakeSsh::new(&[(0, "")]);

    assert!(args.contains(&"StrictHostKeyChecking=accept-new".to_owned()));
    assert!(args.contains(&format!(
        "UserKnownHostsFile={}",
        paths.known_hosts_path.display()
    )));
    assert!(args.contains(&"/keys/picked".to_owned()));

    knock_with(&fake, &target(Some("/etc/shadow")), answered(), false);

    assert!(!fake.kept("args-0").contains("/etc/shadow"));
}

#[test]
fn a_knock_tells_what_opens_the_account() {
    let opens = FakeSsh::new(&[(0, "")]);
    let password = FakeSsh::new(&[(255, "Permission denied (publickey,password).")]);
    let keys = FakeSsh::new(&[(255, "Permission denied (publickey).")]);

    assert_eq!(
        knock_with(&opens, &target(None), answered(), false),
        ServerReach::Reached {
            ms: 12,
            software: "OpenSSH_9.6p1".to_owned(),
            access: ServerAccess::Opens
        }
    );
    assert!(matches!(
        knock_with(&password, &target(None), answered(), false),
        ServerReach::Reached {
            access: ServerAccess::Password,
            ..
        }
    ));
    assert!(matches!(
        knock_with(&keys, &target(None), answered(), false),
        ServerReach::Reached {
            access: ServerAccess::Manual {
                rebuff: Rebuff::NoPassword,
                ..
            },
            ..
        }
    ));
}

#[test]
fn a_stale_pin_is_dropped_once_and_a_held_one_is_kept() {
    let changed = "@@@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @@@";
    let leftover = FakeSsh::new(&[(255, changed), (0, "")]);
    let held = FakeSsh::new(&[(255, changed)]);

    assert!(matches!(
        knock_with(&leftover, &target(None), answered(), true),
        ServerReach::Reached {
            access: ServerAccess::Opens,
            ..
        }
    ));
    assert_eq!(leftover.runs(), 2);
    assert!(matches!(
        knock_with(&held, &target(None), answered(), false),
        ServerReach::Reached {
            access: ServerAccess::Manual {
                rebuff: Rebuff::HostKey,
                ..
            },
            ..
        }
    ));
    assert_eq!(held.runs(), 1);
}

#[test]
fn a_bad_address_account_or_silence_is_refused_before_any_ssh() {
    let fake = FakeSsh::new(&[]);
    let bad_host = ServerKnock {
        host: "-oProxyCommand=sh".to_owned(),
        ..target(None)
    };
    let bad_user = ServerKnock {
        user: "x\nProxyCommand".to_owned(),
        ..target(None)
    };

    assert_eq!(
        knock_with(&fake, &bad_host, answered(), false),
        ServerReach::Failed(KnockFailure::BadHost)
    );
    assert_eq!(
        knock_with(&fake, &bad_user, answered(), false),
        ServerReach::Failed(KnockFailure::BadUser)
    );
    assert_eq!(
        knock_with(
            &fake,
            &target(None),
            AddressReach::Failed(ReachFailure::Refused),
            false
        ),
        ServerReach::Failed(KnockFailure::Reach(ReachFailure::Refused))
    );
    assert_eq!(fake.runs(), 0);
}
