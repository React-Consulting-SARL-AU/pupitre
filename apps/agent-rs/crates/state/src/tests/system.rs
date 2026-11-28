use contract::DoctorCheck;

use super::processes::{agent_fixture, session_fixture, signals};

fn check_of(checks: &[DoctorCheck], name: &str) -> DoctorCheck {
    checks.iter().find(|check| check.name == name).cloned().unwrap_or_else(|| panic!("no check named {name:?} in {checks:?}"))
}

#[test]
fn doctor_says_what_is_missing_and_how_to_fix_it() {
    i18n::isolated(|| {
        let (fake, reader) = agent_fixture();
        fake.lock().fail_program("pnpm", "pnpm: command not found");
        fake.lock().replies.insert("bun".into(), "1.2.0\n".into());

        let checks = reader.doctor();

        let missing = check_of(&checks, "pnpm");
        assert!(!missing.ok && !missing.fix.is_empty(), "a missing tool comes with its fix: {missing:?}");

        let bun = check_of(&checks, "bun");
        assert!(bun.ok && bun.message == "1.2.0" && bun.fix.is_empty(), "unexpected {bun:?}");

        assert!(!check_of(&checks, "tmux session \"pupitre\"").ok, "no project has started: the session does not exist yet");
        assert!(check_of(&checks, "web").ok, "the folder is there");
    });
}

#[test]
fn doctor_reports_a_project_whose_folder_is_gone() {
    i18n::isolated(|| {
        let (fake, reader) = agent_fixture();
        fake.lock().dirs.remove("/home/dev/projects/web");

        let web = check_of(&reader.doctor(), "web");
        assert!(!web.ok && web.fix.contains("project.sync web"), "unexpected {web:?}");
    });
}

#[test]
fn diag_carries_the_machine_the_projects_and_the_sessions() {
    let (fake, reader) = session_fixture();
    reader.up("web", "").unwrap();

    let diag = reader.diag();

    assert!(diag.generated_at.ends_with('Z'), "unexpected timestamp {:?}", diag.generated_at);

    for expected in ["pupitre-staging", "0.0.0-test", "web", "claude", "doctor"] {
        assert!(diag.report.contains(expected), "the report must mention {expected:?}:\n{}", diag.report);
    }

    assert!(!diag.report.contains(modtest::SECRET), "a diag never carries a secret");
    assert_eq!(signals(&fake), "", "a diag reads and stops nothing");
}

#[test]
fn reboot_asks_systemd_and_says_so_when_it_is_refused() {
    let (fake, reader) = agent_fixture();

    reader.reboot().unwrap();
    assert!(fake.lock().commands().join("\n").contains("systemctl reboot"), "unexpected commands {:?}", fake.lock().commands());

    fake.lock().fail_program("systemctl", "Failed to reboot: Access denied");
    assert!(reader.reboot().is_err(), "a refused reboot must be reported");
}
