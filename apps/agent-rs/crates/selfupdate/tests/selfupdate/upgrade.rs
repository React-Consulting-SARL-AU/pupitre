use std::sync::Arc;

use contract::ErrorCode;
use selfupdate::{Error, Request};

use crate::support::*;

#[test]
fn upgrade_installs_a_signed_binary_and_restarts_the_unit() {
    let bench = Bench::new();

    let result = bench.upgrade(NEXT_AGENT).unwrap();

    assert_eq!((result.previous_version.as_str(), result.version.as_str(), result.restarting), (CURRENT_AGENT, NEXT_AGENT, true));
    assert_eq!(bench.binary(), NEW_BINARY);
    assert_eq!(bench.restarts(), 1);
    assert_eq!(bench.fake.lock().modes.get(BINARY), Some(&0o755));
}

#[test]
fn an_upgrade_to_the_next_protocol_generation_is_kept() {
    let bench = Bench::new();
    let next = contract::protocol_version() + 1;
    bench.fake.lock().replies.insert(format!("{BINARY} version --json"), format!("{{\"version\":\"{NEXT_AGENT}\",\"protocol\":{next}}}\n"));

    let fake = bench.fake.clone();
    bench.fake.lock().observe = Some(Arc::new(move |cmd| {
        if cmd.argv.join(" ") != format!("{BINARY} serve") {
            return;
        }

        let spoken = String::from_utf8_lossy(&cmd.stdin).contains(&format!("\"protocol\":{next}"));
        let answer = if spoken { hello(true, NEXT_AGENT, "") } else { hello(false, "", "protocol_mismatch") };
        fake.lock().replies.insert(format!("{BINARY} serve"), answer);
    }));

    let result = bench.upgrade(NEXT_AGENT).expect("a binary of the next generation answers hello in its own protocol");

    assert_eq!(result.version, NEXT_AGENT);
    assert_eq!(bench.binary(), NEW_BINARY);
}

#[test]
fn the_new_binary_is_greeted_as_its_own_version_so_a_raised_app_floor_keeps_it() {
    let bench = Bench::new();

    let fake = bench.fake.clone();
    bench.fake.lock().observe = Some(Arc::new(move |cmd| {
        if cmd.argv.join(" ") != format!("{BINARY} serve") {
            return;
        }

        let greeted = String::from_utf8_lossy(&cmd.stdin).contains(&format!("\"app_version\":\"{NEXT_AGENT}\""));
        let answer = if greeted { hello(true, NEXT_AGENT, "") } else { hello(false, "", "protocol_mismatch") };
        fake.lock().replies.insert(format!("{BINARY} serve"), answer);
    }));

    bench.upgrade(NEXT_AGENT).expect("a successor whose app floor is above the current version must not be rolled back");

    assert_eq!(bench.binary(), NEW_BINARY);
}

#[test]
fn upgrade_refuses_a_binary_whose_signature_does_not_match() {
    let bench = Bench::new();
    bench.platform().private = pair(2);
    let before = bench.snapshot();

    assert_eq!(code_of(bench.upgrade(NEXT_AGENT)), ErrorCode::BadSignature);
    bench.assert_untouched(&before);
}

#[test]
fn upgrade_refuses_a_binary_that_does_not_match_its_fingerprint() {
    let bench = Bench::new();
    bench.platform().served = b"\x7fELF un autre binaire".to_vec();
    let before = bench.snapshot();

    assert_eq!(code_of(bench.upgrade(NEXT_AGENT)), ErrorCode::BadSignature);
    bench.assert_untouched(&before);
}

#[test]
fn upgrade_refuses_a_signature_issued_for_another_version() {
    let bench = Bench::new();
    bench.platform().signed_version = NEXT_AGENT.into();
    let before = bench.snapshot();

    assert_eq!(code_of(bench.upgrade("2.0.0")), ErrorCode::BadSignature);
    bench.assert_untouched(&before);
}

#[test]
fn upgrade_refuses_a_signature_issued_for_another_architecture() {
    let mut bench = Bench::new();
    bench.options.arch = "arm64".into();
    let before = bench.snapshot();

    assert_eq!(code_of(bench.upgrade(NEXT_AGENT)), ErrorCode::BadSignature);
    bench.assert_untouched(&before);
}

#[test]
fn upgrade_refuses_without_an_embedded_public_key() {
    let mut bench = Bench::new();
    bench.options.public_key = Vec::new();
    let before = bench.snapshot();

    assert_eq!(code_of(bench.upgrade(NEXT_AGENT)), ErrorCode::BadSignature);
    bench.assert_untouched(&before);
}

#[test]
fn upgrade_restores_the_previous_binary_when_the_new_one_stays_silent() {
    let bench = Bench::new();
    bench.fake.lock().replies.insert(format!("{BINARY} serve"), String::new());

    let refused = bench.upgrade(NEXT_AGENT);
    let message = match &refused {
        Err(Error::Refused(refusal)) => refusal.message.clone(),
        other => panic!("{other:?}"),
    };

    assert_eq!(code_of(refused), ErrorCode::Internal);
    assert_eq!(bench.binary(), OLD_BINARY);
    assert_eq!(bench.restarts(), 2);
    assert!(message.contains(CURRENT_AGENT), "the error names the restored version: {message}");
}

#[test]
fn upgrade_restores_the_previous_binary_when_the_new_one_refuses_hello() {
    let bench = Bench::new();
    bench.fake.lock().replies.insert(format!("{BINARY} serve"), hello(false, "", "protocol_mismatch"));

    assert_eq!(code_of(bench.upgrade(NEXT_AGENT)), ErrorCode::Internal);
    assert_eq!(bench.binary(), OLD_BINARY);
}

#[test]
fn upgrade_restores_the_previous_binary_when_the_new_one_crashes() {
    let bench = Bench::new();
    bench.fake.lock().fail_program(BINARY, "panic: runtime error");

    assert_eq!(code_of(bench.upgrade(NEXT_AGENT)), ErrorCode::Internal);
    assert_eq!(bench.binary(), OLD_BINARY);
}

#[test]
fn upgrade_leaves_the_binary_alone_when_it_is_already_the_version_asked() {
    let bench = Bench::new();
    bench.fake.lock().files.insert(BINARY.into(), NEW_BINARY.to_vec());

    let result = bench.upgrade(NEXT_AGENT).unwrap();

    assert!(!result.restarting);
    assert_eq!(bench.restarts(), 0);
}

#[test]
fn upgrade_skips_the_restart_when_the_unit_is_absent() {
    let bench = Bench::new();
    bench.fake.lock().units.remove(UNIT);

    let result = bench.upgrade(NEXT_AGENT).unwrap();

    assert!(!result.restarting);
    assert_eq!(bench.binary(), NEW_BINARY);
}

#[test]
fn upgrade_refuses_a_version_the_platform_does_not_publish() {
    let bench = Bench::new();
    bench.platform().status = 404;
    bench.platform().metadata_status = 404;
    let before = bench.snapshot();

    assert_eq!(code_of(bench.upgrade("9.9.9")), ErrorCode::BadRequest);
    bench.assert_untouched(&before);
}

#[test]
fn upgrade_refuses_without_a_server_token() {
    let bench = Bench::new();
    bench.fake.lock().files.remove(TOKEN);
    let before = bench.snapshot();

    assert_eq!(code_of(bench.upgrade(NEXT_AGENT)), ErrorCode::BadRequest);
    assert!(bench.requested().is_empty(), "the platform was called without a token");
    bench.assert_untouched(&before);
}

#[test]
fn upgrade_without_a_version_takes_the_target_of_the_platform() {
    let bench = Bench::new();

    let result = bench.upgrade("").unwrap();

    assert_eq!(result.version, NEXT_AGENT);

    let requested = bench.requested();
    assert_eq!(requested.len(), 3, "{requested:?}");
    assert_eq!((requested[0].as_str(), requested[2].clone()), ("/agent/state", format!("/agent/release/{NEXT_AGENT}")));
}

#[test]
fn upgrade_takes_the_fingerprint_from_the_platform_without_a_signature_parameter() {
    let bench = Bench::new();

    let result = bench.upgrade(NEXT_AGENT).unwrap();

    assert_eq!(result.version, NEXT_AGENT);
    assert_eq!(bench.binary(), NEW_BINARY);
    assert!(bench.requested().contains(&format!("/agent/release/{NEXT_AGENT}/metadata")), "the platform metadata was read");
}

#[test]
fn upgrade_refuses_a_binary_whose_fingerprint_is_not_the_announced_one() {
    let bench = Bench::new();
    bench.platform().announced = "a".repeat(64);
    let before = bench.snapshot();

    assert_eq!(code_of(bench.upgrade(NEXT_AGENT)), ErrorCode::BadSignature);
    bench.assert_untouched(&before);
}

#[test]
fn upgrade_refuses_a_version_older_than_the_running_one() {
    let bench = Bench::new();
    let before = bench.snapshot();

    assert_eq!(code_of(bench.upgrade(OLDER_AGENT)), ErrorCode::DowngradeRefused);
    assert!(!bench.requested().contains(&format!("/agent/release/{OLDER_AGENT}")), "the binary was downloaded despite the refusal");
    bench.assert_untouched(&before);
}

#[test]
fn a_dev_build_is_no_floor() {
    let mut bench = Bench::new();
    bench.options.version = "dev".into();

    bench.upgrade(OLDER_AGENT).unwrap();

    assert_eq!(bench.binary(), NEW_BINARY);
}

#[test]
fn a_dev_build_still_holds_the_floor_the_platform_remembers() {
    let mut bench = Bench::new();
    bench.options.version = "dev".into();
    bench.platform().minimum = CURRENT_AGENT.into();

    assert_eq!(code_of(bench.upgrade(OLDER_AGENT)), ErrorCode::DowngradeRefused);
}

#[test]
fn upgrade_refuses_a_version_below_the_floor_the_platform_remembers() {
    let bench = Bench::new();
    bench.platform().minimum = "1.2.0".into();
    let before = bench.snapshot();

    match bench.upgrade(NEXT_AGENT) {
        Err(Error::Refused(refusal)) => {
            assert_eq!(refusal.code, ErrorCode::DowngradeRefused);
            assert!(refusal.fix.contains("allow_downgrade"), "the refusal says how to override it: {refusal:?}");
        }
        other => panic!("{other:?}"),
    }

    bench.assert_untouched(&before);
}

#[test]
fn upgrade_installs_an_older_version_when_the_owner_allows_it() {
    let bench = Bench::new();

    bench.upgrade_with(&Request { version: OLDER_AGENT.into(), allow_downgrade: true, ..Request::default() }).unwrap();

    assert_eq!(bench.binary(), NEW_BINARY);
}

#[test]
fn upgrade_refuses_a_downgrade_even_when_the_platform_is_silent() {
    let bench = Bench::new();
    bench.platform().state_status = 500;
    let before = bench.snapshot();

    assert_eq!(code_of(bench.upgrade(OLDER_AGENT)), ErrorCode::DowngradeRefused);
    bench.assert_untouched(&before);
}

#[test]
fn upgrade_falls_back_on_the_signature_of_the_parameters_when_the_metadata_is_unreachable() {
    let bench = Bench::new();
    bench.platform().metadata_status = 500;

    let result =
        bench.upgrade_with(&Request { version: NEXT_AGENT.into(), signature: bench.signature.clone(), ..Request::default() }).unwrap();

    assert_eq!(result.version, NEXT_AGENT);
    assert_eq!(bench.binary(), NEW_BINARY);
}

#[test]
fn upgrade_refuses_when_neither_the_platform_nor_the_caller_has_a_signature() {
    let bench = Bench::new();
    bench.platform().metadata_status = 500;
    let before = bench.snapshot();

    assert_eq!(code_of(bench.upgrade(NEXT_AGENT)), ErrorCode::Internal);
    bench.assert_untouched(&before);
}
