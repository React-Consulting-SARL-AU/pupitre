use contract::ErrorCode;
use selfupdate::{Staged, fingerprint};

use crate::support::*;

fn staged(version: &str, signature: &str, binary: &[u8]) -> Staged {
    Staged { version: version.into(), signature: signature.into(), binary: binary.to_vec(), ..Staged::default() }
}

#[test]
fn place_installs_a_pushed_binary_signed_by_the_embedded_key() {
    let bench = Bench::new();

    let result = bench.place(&staged(NEXT_AGENT, &bench.signature, NEW_BINARY)).unwrap();

    assert_eq!((result.previous_version.as_str(), result.version.as_str(), result.restarting), (CURRENT_AGENT, NEXT_AGENT, true));
    assert_eq!((bench.binary(), bench.restarts()), (NEW_BINARY.to_vec(), 1));
    assert!(bench.requested().is_empty(), "a pushed binary asks nothing of the platform");
}

type Build = fn(&Bench, &ed25519_compact::KeyPair) -> Staged;

#[test]
fn place_refuses_what_the_signature_does_not_cover() {
    let stranger = pair(9);

    let cases: [(&str, Build); 4] = [
        ("other bytes", |bench, _| staged(NEXT_AGENT, &bench.signature, b"\x7fELF autre chose")),
        ("other version", |bench, _| staged("1.2.0", &bench.signature, NEW_BINARY)),
        ("other architecture", |bench, _| {
            staged(NEXT_AGENT, &sign(&bench.platform().private, NEXT_AGENT, "arm64", &fingerprint(NEW_BINARY)), NEW_BINARY)
        }),
        ("other key", |_, stranger| staged(NEXT_AGENT, &sign(stranger, NEXT_AGENT, ARCH, &fingerprint(NEW_BINARY)), NEW_BINARY)),
    ];

    for (name, build) in cases {
        let bench = Bench::new();
        let before = bench.snapshot();

        assert_eq!(code_of(bench.place(&build(&bench, &stranger))), ErrorCode::BadSignature, "{name}");
        bench.assert_untouched(&before);
    }
}

#[test]
fn place_refuses_an_unsigned_binary_when_the_agent_holds_the_key() {
    let bench = Bench::new();
    let before = bench.snapshot();

    assert_eq!(code_of(bench.place(&staged(NEXT_AGENT, "", NEW_BINARY))), ErrorCode::BadSignature);
    bench.assert_untouched(&before);
}

#[test]
fn place_holds_the_floor_of_the_running_version() {
    let bench = Bench::new();
    let signed = sign(&bench.platform().private, OLDER_AGENT, ARCH, &fingerprint(NEW_BINARY));
    let before = bench.snapshot();

    assert_eq!(code_of(bench.place(&staged(OLDER_AGENT, &signed, NEW_BINARY))), ErrorCode::DowngradeRefused);
    bench.assert_untouched(&before);
}

#[test]
fn place_without_a_release_key_takes_the_binary_as_is_when_privileged() {
    let mut bench = Bench::new();
    bench.options.public_key = Vec::new();

    bench.place(&Staged { privileged: true, ..staged(NEXT_AGENT, "", NEW_BINARY) }).unwrap();

    assert_eq!(bench.binary(), NEW_BINARY);
}

#[test]
fn place_without_a_release_key_refuses_the_line_sudo_opens_without_a_password() {
    let mut bench = Bench::new();
    bench.options.public_key = Vec::new();
    let before = bench.snapshot();

    assert_eq!(code_of(bench.place(&staged(NEXT_AGENT, "", NEW_BINARY))), ErrorCode::PrivilegeRequired);
    bench.assert_untouched(&before);
}
