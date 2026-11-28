use ed25519_compact::PublicKey;
use regex::Regex;
use release::{Publication, arch_of, fingerprint, generate_key_pair, manifest_of, parse_private_key, public_key_of, sign, signed_message};

/// The pattern POST /admin/releases enforces on the signature it stores.
fn stored_signature() -> Regex {
    Regex::new(r"^[A-Za-z0-9+/]{86}==$").unwrap()
}

fn key_pair() -> (PublicKey, Vec<u8>) {
    let (public, private) = generate_key_pair().unwrap();

    (selfupdate::parse_public_key(&public).unwrap(), parse_private_key(&private).unwrap())
}

fn decode(encoded: &str) -> Vec<u8> {
    selfupdate::decode_signature(encoded).unwrap()
}

fn agent_accepts(key: &PublicKey, publication: &Publication) -> bool {
    selfupdate::verify(key, &publication.version, &publication.arch, &publication.sha256, &decode(&publication.signature))
}

#[test]
fn the_signed_message_is_the_one_the_contract_ratified() {
    let print = "ab".repeat(32);
    let signed = signed_message("1.4.2", "amd64", &print);

    assert_eq!(String::from_utf8(signed.clone()).unwrap(), format!("pupitred\n1.4.2\namd64\n{print}\n"));
    assert_eq!(signed, selfupdate::signed_message("1.4.2", "amd64", &print), "the chain signs what the agent verifies");
}

#[test]
fn the_fingerprint_is_the_one_the_agent_computes() {
    assert_eq!(fingerprint(b"un binaire"), selfupdate::fingerprint(b"un binaire"));
}

#[test]
fn a_signed_binary_is_accepted_by_the_agent_and_one_altered_byte_is_not() {
    let (public, private) = key_pair();
    let binary = b"pupitred, tout un binaire de release".to_vec();

    let publication = sign(&private, "1.4.2", "amd64", "stable", &binary).unwrap();
    assert!(agent_accepts(&public, &publication), "the agent refused a binary signed by the release chain");

    let mut altered = binary.clone();
    altered[7] ^= 1;

    let forged = Publication { sha256: fingerprint(&altered), ..publication };
    assert!(!agent_accepts(&public, &forged), "the agent accepted a binary altered by one byte");
}

#[test]
fn the_signature_does_not_travel_to_another_version_or_architecture() {
    let (public, private) = key_pair();
    let publication = sign(&private, "1.4.2", "amd64", "", b"pupitred").unwrap();

    assert!(!agent_accepts(&public, &Publication { version: "1.4.3".into(), ..publication.clone() }), "another version");
    assert!(!agent_accepts(&public, &Publication { arch: "arm64".into(), ..publication }), "another architecture");
}

#[test]
fn another_key_is_refused() {
    let (_, private) = key_pair();
    let (other, _) = key_pair();

    let publication = sign(&private, "1.4.2", "arm64", "", b"pupitred").unwrap();

    assert!(!agent_accepts(&other, &publication), "a foreign key validated the signature");
}

#[test]
fn the_publication_is_what_the_platform_accepts() {
    let (_, private) = key_pair();
    let publication = sign(&private, "1.4.2", "arm64", "", b"pupitred").unwrap();

    assert!(stored_signature().is_match(&publication.signature), "{}", publication.signature);
    assert_eq!(publication.signature.len(), release::SIGNATURE_CHARS);
    assert!(publication.sha256.len() == 64 && publication.sha256 == publication.sha256.to_lowercase(), "{}", publication.sha256);
    assert_eq!(publication.r2_key, "agent/1.4.2/pupitred-linux-arm64");
    assert_eq!(publication.channel, "beta", "the default channel");

    let body = gocompat::json::marshal_string(&Publication { signature: "s".into(), ..publication });
    assert!(body.starts_with(r#"{"version":"1.4.2","arch":"arm64","sha256":""#), "{body}");
    assert!(body.ends_with(r#"","signature":"s","r2_key":"agent/1.4.2/pupitred-linux-arm64","channel":"beta"}"#), "{body}");
}

#[test]
fn sign_refuses_what_the_platform_would_refuse_too() {
    let (_, private) = key_pair();

    let cases: [(&str, &str, &str, &str, &[u8]); 5] = [
        ("non-semver version", "v1.4", "amd64", "", b"x"),
        ("empty version", "", "amd64", "", b"x"),
        ("architecture refused by the platform", "1.4.2", "riscv64", "", b"x"),
        ("unknown channel", "1.4.2", "amd64", "nightly", b"x"),
        ("empty binary", "1.4.2", "amd64", "", b""),
    ];

    for (name, version, arch, channel, binary) in cases {
        assert!(sign(&private, version, arch, channel, binary).is_err(), "{name}: signature accepted");
    }
}

#[test]
fn sign_refuses_a_key_that_is_not_ed25519() {
    assert!(sign(b"trop courte", "1.4.2", "amd64", "", b"x").is_err());
}

#[test]
fn arch_of_reads_the_architecture_from_the_built_file() {
    assert_eq!(arch_of("dist/release/pupitred-linux-arm64").as_deref(), Ok("arm64"));

    for path in ["dist/release/pupitred", "dist/release/pupitred-linux-riscv64", "pupitred-darwin-arm64"] {
        assert!(arch_of(path).is_err(), "{path} accepted");
    }
}

#[test]
fn parse_private_key_refuses_anything_else() {
    for encoded in ["", "not base64!", "dHJvcCBjb3VydGU="] {
        assert!(parse_private_key(encoded).is_err(), "key accepted: {encoded:?}");
    }
}

#[test]
fn the_generated_pair_feeds_the_build_variable_the_agent_reads() {
    let (public, private) = generate_key_pair().unwrap();
    let parsed = parse_private_key(&private).unwrap();

    assert_eq!(public_key_of(&parsed), public, "the public key comes from the private key");

    let embedded = selfupdate::parse_public_key(&public).expect("the agent takes the public key");
    let publication = sign(&parsed, "1.4.2", "amd64", "", b"pupitred").unwrap();

    assert!(agent_accepts(&embedded, &publication), "the signature was not recognized by the embedded key");
}

#[test]
fn manifest_of_describes_what_the_app_carries() {
    let publications = [
        Publication { version: "1.4.0".into(), arch: "amd64".into(), signature: "sig-amd64".into(), ..Publication::default() },
        Publication { version: "1.4.0".into(), arch: "arm64".into(), signature: "sig-arm64".into(), ..Publication::default() },
    ];

    let manifest = manifest_of(&publications).unwrap();

    assert_eq!(manifest.version, "1.4.0");
    assert_eq!(manifest.signatures["arm64"], "sig-arm64");
    assert_eq!(
        gocompat::json::marshal_string(&manifest),
        r#"{"version":"1.4.0","notes":[],"signatures":{"amd64":"sig-amd64","arm64":"sig-arm64"}}"#
    );
}

#[test]
fn manifest_of_refuses_two_versions_at_once() {
    let mixed = [
        Publication { version: "1.4.0".into(), arch: "amd64".into(), ..Publication::default() },
        Publication { version: "1.5.0".into(), arch: "arm64".into(), ..Publication::default() },
    ];

    assert!(manifest_of(&mixed).is_err(), "two versions in the same publication accepted");
    assert!(manifest_of(&[]).is_err(), "empty publication accepted");
}
