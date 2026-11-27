use modtest::Proc;

use super::processes::session_fixture;

#[test]
fn a_diag_carries_no_secret_a_command_line_held() {
    let (fake, reader) = session_fixture();
    fake.lock().spawn(Proc {
        pid: 5900,
        ppid: 1,
        rss: 100 * 1024,
        etimes: 5,
        cpu: 1.0,
        args: "/home/dev/.local/bin/claude --api-key sk-ant-one --token=tok-two OPENAI_API_KEY=sk-three DATABASE_URL=postgres://app:pw-four@localhost/shop --header Authorization: Bearer tok-five --resume".into(),
        ..Proc::default()
    });

    let report = reader.diag().report;

    for secret in ["sk-ant-one", "tok-two", "sk-three", "pw-four", "tok-five"] {
        assert!(!report.contains(secret), "{secret} reached the diag:\n{report}");
    }

    for kept in [
        "/home/dev/.local/bin/claude",
        "--api-key [secret]",
        "--token=[secret]",
        "OPENAI_API_KEY=[secret]",
        "postgres://app:[secret]@localhost/shop",
        "--resume",
    ] {
        assert!(report.contains(kept), "the diag keeps what the command line says, {kept:?} missing:\n{report}");
    }
}
