use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;

use release::{PRIVATE_KEY_VARIABLE, Publication, generate_key_pair, parse_private_key, public_key_of};

fn execute(env: &BTreeMap<String, String>, args: &[&str]) -> (i32, String, String) {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let lookup = |name: &str| env.get(name).cloned().unwrap_or_default();

    let code = release::run(&args, &mut stdout, &mut stderr, &lookup);

    (code, String::from_utf8(stdout).unwrap(), String::from_utf8(stderr).unwrap())
}

fn signing_environment() -> (BTreeMap<String, String>, String) {
    let (public, private) = generate_key_pair().unwrap();

    (BTreeMap::from([(PRIVATE_KEY_VARIABLE.to_string(), private)]), public)
}

fn binary_at(dir: &tempfile::TempDir, name: &str, content: &[u8]) -> String {
    let path = dir.path().join(name);
    fs::write(&path, content).unwrap();

    path.display().to_string()
}

#[test]
fn keygen_writes_the_pair_to_standard_output_only() {
    let (code, stdout, _) = execute(&BTreeMap::new(), &["keygen"]);
    assert_eq!(code, 0);

    let words: Vec<&str> = stdout.split_whitespace().collect();
    assert!(words.len() == 4 && words[0] == "public" && words[2] == "private", "{stdout}");

    let private = parse_private_key(words[3]).unwrap();
    assert_eq!(public_key_of(&private), words[1], "the pair does not hold together");
}

#[test]
fn public_key_derives_the_variable_the_release_build_injects() {
    let (env, public) = signing_environment();

    let (code, stdout, stderr) = execute(&env, &["public-key"]);

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout.trim(), public);
}

#[test]
fn signing_stops_without_the_secret() {
    let dir = tempfile::tempdir().unwrap();
    let binary = binary_at(&dir, "pupitred-linux-amd64", b"pupitred");

    let (code, _, stderr) = execute(&BTreeMap::new(), &["sign", "--version=1.4.2", &binary]);

    assert_ne!(code, 0, "signed without a key");
    assert!(stderr.contains(PRIVATE_KEY_VARIABLE), "{stderr}");
}

#[test]
fn sign_writes_publications_the_agent_accepts() {
    let (env, public) = signing_environment();
    let dir = tempfile::tempdir().unwrap();
    let amd64 = binary_at(&dir, "pupitred-linux-amd64", b"binaire amd64");
    let arm64 = binary_at(&dir, "pupitred-linux-arm64", b"binaire arm64");
    let out = dir.path().join("publications.json").display().to_string();
    let manifest = dir.path().join("release.json").display().to_string();

    let (code, _, stderr) =
        execute(&env, &["sign", "--version=1.4.2", "--channel", "beta", &format!("--out={out}"), "-release", &manifest, &amd64, &arm64]);
    assert_eq!(code, 0, "{stderr}");

    let publications: Vec<Publication> = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
    assert_eq!(publications.iter().map(|publication| publication.arch.as_str()).collect::<Vec<_>>(), ["amd64", "arm64"]);
    assert_eq!(fs::metadata(&out).unwrap().permissions().mode() & 0o133, 0, "written as os.WriteFile(0o644) writes it");

    let key = selfupdate::parse_public_key(&public).unwrap();
    for publication in &publications {
        let signature = selfupdate::decode_signature(&publication.signature).unwrap();

        assert!(
            selfupdate::verify(&key, &publication.version, &publication.arch, &publication.sha256, &signature),
            "{}: refused by the agent",
            publication.arch
        );
    }

    let written: release::Manifest = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    assert_eq!((written.version.as_str(), written.signatures.len()), ("1.4.2", 2));
}

#[test]
fn sign_refuses_a_binary_whose_name_does_not_say_its_architecture() {
    let (env, _) = signing_environment();
    let dir = tempfile::tempdir().unwrap();
    let binary = binary_at(&dir, "pupitred", b"pupitred");

    let (code, _, _) = execute(&env, &["sign", "--version=1.4.2", &binary]);

    assert_ne!(code, 0, "binary accepted");
}

#[test]
fn an_unknown_subcommand_explains_itself() {
    let (code, _, stderr) = execute(&BTreeMap::new(), &["upload"]);

    assert_eq!(code, 2);
    assert!(stderr.contains("usage:"), "{stderr}");
}

#[test]
fn an_unknown_flag_is_refused_as_go_refuses_it() {
    let (code, _, stderr) = execute(&BTreeMap::new(), &["sign", "--force", "x"]);

    assert_eq!(code, 2);
    assert!(stderr.starts_with("flag provided but not defined: -force\nUsage of sign:\n"), "{stderr}");
}
