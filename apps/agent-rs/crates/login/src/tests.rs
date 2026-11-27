use contract::LoginState;
use modtest::{FakeSys, Options, new_context};

use super::{TIMEOUT, ask, signed_in, signed_out, unknown};

#[test]
fn the_check_runs_as_dev_from_home_within_the_timeout() {
    let fake = FakeSys::new();
    fake.lock().answer("gh auth status", "Logged in to github.com account octocat");
    let ctx = new_context(&fake, Options::default());

    let out = ask(&ctx, &["GH_HOST=github.com".to_string()], &["gh", "auth", "status"]).unwrap();
    assert!(out.stdout.contains("octocat"), "stdout = {:?}", out.stdout);

    let state = fake.lock();
    let call = state.calls.last().unwrap();
    assert_eq!(call.user, "dev");
    assert_eq!(call.dir, "/home/dev");
    assert_eq!(call.timeout, Some(TIMEOUT));
    assert!(
        call.env.iter().any(|pair| pair == "HOME=/home/dev") && call.env.last().map(String::as_str) == Some("GH_HOST=github.com"),
        "env = {:?}",
        call.env
    );
}

#[test]
fn each_answer_carries_its_state() {
    let login = signed_in("octocat").unwrap();
    assert!(login.state == LoginState::SignedIn && login.account == "octocat" && login.fix.is_empty());

    let login = signed_out("gh auth login").unwrap();
    assert!(login.state == LoginState::SignedOut && login.fix == "gh auth login" && login.account.is_empty());

    assert_eq!(unknown("retry").unwrap().state, LoginState::Unknown);
}
