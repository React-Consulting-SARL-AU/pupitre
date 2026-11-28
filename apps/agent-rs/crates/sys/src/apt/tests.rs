use super::*;
use crate::fake::{FakeSys, SysContext};

const LOCK_OPTIONS: [&str; 4] = ["-o", "DPkg::Lock::Timeout=600", "-o", "Dpkg::Use-Pty=0"];

/// A pinned URL: PINS is fixed, where the Go test pinned a URL of its own for the test's length.
const KEY_URL: &str = "https://download.docker.com/linux/ubuntu/gpg";
const UNPINNED_URL: &str = "https://pkg.example.org/repo.asc";
const KEYRING: &str = "/usr/share/keyrings/example.gpg";
const FINGERPRINT: &str = "9DC858229FC7DD38854AE2D88D81803C0EBFCD88";
const FORGED: &str = "1111111111111111111111111111111111111111";

fn apt_get(args: &[&str]) -> Vec<String> {
    std::iter::once("apt-get").chain(LOCK_OPTIONS).chain(args.iter().copied()).map(str::to_string).collect()
}

#[test]
fn install_waits_for_the_lock_and_updates_once() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    install(&ctx, &["redis-server"]).unwrap();
    install(&ctx, &["curl", "jq"]).unwrap();

    let state = fake.lock();
    assert_eq!(state.updates, 1, "apt-get update ran {} times", state.updates);
    assert_eq!(state.calls[0].argv, apt_get(&["update", "-qq"]));
    assert_eq!(state.calls[1].argv, apt_get(&["install", "-y", "-qq", "redis-server"]));

    for call in &state.calls[..2] {
        assert_eq!(call.env, ["DEBIAN_FRONTEND=noninteractive"]);
    }

    for pkg in ["redis-server", "curl", "jq"] {
        assert!(state.packages.get(pkg).is_some_and(|version| !version.is_empty()), "packages = {:?}", state.packages);
    }
}

#[test]
fn installed_and_version() {
    let fake = FakeSys::new();
    fake.lock().packages.insert("redis-server".into(), "7.0.15".into());
    let ctx = SysContext::new(&fake);

    assert!(installed(&ctx, "redis-server") && !installed(&ctx, "mysql-server"), "installed answers wrong");
    assert_eq!(missing(&ctx, &["redis-server", "mysql-server"]), ["mysql-server"]);
    assert_eq!(version(&ctx, "redis-server").unwrap(), "7.0.15");
    assert!(version(&ctx, "mysql-server").is_err(), "the version of an absent package must fail");

    assert!(fake.lock().mutations.is_empty(), "read-only helpers mutated the machine: {:?}", fake.lock().mutations);
}

#[test]
fn upgrade_reports_whether_the_version_changed() {
    let fake = FakeSys::new();
    {
        let mut state = fake.lock();
        state.packages.insert("redis-server".into(), "7.0.15".into());
        state.upgrades.insert("redis-server".into(), "7.2.4".into());
    }
    let ctx = SysContext::new(&fake);

    assert!(upgrade(&ctx, "redis-server").unwrap());
    assert!(!upgrade(&ctx, "redis-server").unwrap(), "second upgrade");
    assert_eq!(fake.lock().packages["redis-server"], "7.2.4");
}

#[test]
fn a_repository_apt_cannot_read_is_taken_back_out() {
    const SOURCE: &str = "/etc/apt/sources.list.d/mongodb-org-7.0.list";
    const MONGO_KEYRING: &str = "/etc/apt/keyrings/mongodb-7.0.asc";
    const REFUSAL: &str =
        "E: The repository 'https://repo.mongodb.org/apt/ubuntu noble/mongodb-org/7.0 Release' does not have a Release file.";

    i18n::isolated(|| {
        let fake = FakeSys::new();
        {
            let mut state = fake.lock();
            state.files.insert(SOURCE.into(), b"deb https://repo.mongodb.org/apt/ubuntu noble/mongodb-org/7.0 multiverse\n".to_vec());
            state.files.insert(MONGO_KEYRING.into(), b"key".to_vec());
            state.fail_line("update -qq", REFUSAL);
        }
        let ctx = SysContext::new(&fake);

        let refused = refresh_added(&ctx, SOURCE, &[MONGO_KEYRING]).unwrap_err().to_string();
        assert!(
            refused.contains("does not have a Release file") && refused.contains(SOURCE),
            "refresh = {refused}, want apt's refusal and the list named"
        );

        for path in [SOURCE, MONGO_KEYRING] {
            assert!(!fake.lock().files.contains_key(path), "{path} must not stay where apt reads it");
        }

        fake.lock().line_failures.remove("update -qq");
        install(&ctx, &["caddy"]).expect("apt must stay usable after the refusal");
    });
}

#[test]
fn a_repository_apt_reads_stays() {
    const SOURCE: &str = "/etc/apt/sources.list.d/caddy-stable.list";

    let fake = FakeSys::new();
    fake.lock().files.insert(SOURCE.into(), b"deb https://dl.cloudsmith.io/public/caddy/stable/deb/debian any-version main\n".to_vec());
    let ctx = SysContext::new(&fake);

    refresh_added::<&str>(&ctx, SOURCE, &[]).unwrap();

    let state = fake.lock();
    assert!(state.files.contains_key(SOURCE) && state.updates == 1, "updates = {}", state.updates);
}

#[test]
fn remove_and_failures() {
    let fake = FakeSys::new();
    {
        let mut state = fake.lock();
        state.packages.insert("redis-server".into(), "7.0.15".into());
        state.fail_package("nope", "E: Unable to locate package nope");
    }
    let ctx = SysContext::new(&fake);

    remove(&ctx, &["redis-server"]).unwrap();
    assert!(!fake.lock().packages.contains_key("redis-server"), "package still present");

    let refused = install(&ctx, &["nope"]).unwrap_err();
    assert_eq!(refused.exit().map(|exit| exit.code), Some(100));
    assert!(refused.to_string().contains("Unable to locate package nope"), "{refused}");

    let output = ctx.output().join("\n");
    assert!(
        output.contains("$ apt-get") && output.contains("Unable to locate package nope"),
        "the journal must carry the command and its output:\n{output}"
    );
}

#[test]
fn dearmor_key_leaves_only_the_keyring_behind() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    dearmor_key(&ctx, KEY_URL, KEYRING).unwrap();

    let state = fake.lock();
    assert!(
        state.files.get(KEYRING).is_some_and(|keyring| !keyring.is_empty()),
        "the keyring must be written, files: {:?}",
        state.files.keys()
    );

    for path in state.files.keys() {
        assert!(!path.starts_with("/tmp/") && !path.ends_with(".asc"), "the armoured copy must not stay behind: {path}");
    }

    let commands = state.commands().join("\n");
    for want in [
        format!("-o {KEYRING}.asc {KEY_URL}"),
        format!("gpg --batch --with-colons --show-keys {KEYRING}.asc"),
        format!("gpg --batch --yes --dearmor -o {KEYRING} {KEYRING}.asc"),
    ] {
        assert!(commands.contains(&want), "command {want:?} not run:\n{commands}");
    }
}

#[test]
fn download_key_pins_the_transport_and_bounds_the_wait() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    download_key(&ctx, KEY_URL, "/etc/apt/keyrings/example.asc").unwrap();

    let first = fake.lock().commands()[0].clone();
    for want in [
        "curl -fsSL --proto =https --tlsv1.2 ",
        "--connect-timeout ",
        "--max-time ",
        &format!("-o /etc/apt/keyrings/example.asc {KEY_URL}"),
    ] {
        assert!(first.contains(want), "curl argv = {first:?}, want {want:?} in it");
    }
}

#[test]
fn a_key_with_no_pin_is_refused_before_it_is_fetched() {
    i18n::isolated(|| {
        let fake = FakeSys::new();
        let ctx = SysContext::new(&fake);

        let refused = download_key(&ctx, UNPINNED_URL, "/etc/apt/keyrings/example.asc").unwrap_err().to_string();
        assert!(refused.contains(UNPINNED_URL), "download = {refused}, want the unpinned URL named");
        assert!(fake.lock().commands().is_empty(), "nothing may be fetched for an unpinned key");
    });
}

#[test]
fn a_key_that_is_not_the_pinned_one_is_refused_and_removed() {
    for served in [vec![FORGED], vec![FINGERPRINT, FORGED]] {
        i18n::isolated(|| {
            let fake = FakeSys::new();
            fake.lock().signers.insert(KEY_URL.into(), served.iter().map(|fingerprint| fingerprint.to_string()).collect());
            let ctx = SysContext::new(&fake);

            let refused = download_key(&ctx, KEY_URL, "/etc/apt/keyrings/example.asc").unwrap_err().to_string();
            assert!(refused.contains(FORGED), "{served:?}: download = {refused}, want the stranger named");
            assert!(
                !fake.lock().files.contains_key("/etc/apt/keyrings/example.asc"),
                "{served:?}: a refused key must not stay where apt reads it"
            );
        });
    }
}

#[test]
fn primary_fingerprints_leaves_the_subkeys_out() {
    let listing = "pub:-:4096:1:8D81803C0EBFCD88:1487788586:::-:::scESA::::::23::0:\n\
                   fpr:::::::::9dc858229fc7dd38854ae2d88d81803c0ebfcd88:\n\
                   uid:-::::1487792064::0::Docker Release (CE deb) <docker@docker.com>::::::::::0:\n\
                   sub:-:4096:1:7EA0A9C3F273FCD8:1487788586::::::s::::::23:\n\
                   fpr:::::::::D3306A018370199E527AE7997EA0A9C3F273FCD8:\n";

    assert_eq!(primary_fingerprints(listing), [FINGERPRINT]);
}

#[test]
fn every_pin_is_a_full_fingerprint() {
    for (url, fingerprints) in PINS {
        assert!(url.starts_with("https://") && !fingerprints.is_empty(), "{url}: {fingerprints:?}");

        for pinned in *fingerprints {
            assert!(
                pinned.len() == 40 && pinned.chars().all(|digit| digit.is_ascii_digit() || ('A'..='F').contains(&digit)),
                "{url}: {pinned:?} is not a 40-digit upper-case fingerprint"
            );
        }
    }
}

/// Cloudflare's file now holds only its 2025 key while InRelease is signed by both, so either key must pass.
#[test]
fn cloudflares_rotated_key_is_accepted() {
    const URL: &str = "https://pkg.cloudflare.com/cloudflare-main.gpg";

    for served in ["CC94B39C77AE7342A68B89628A682D308D4E5E73", "FBA8C0EE63617C5EED695C43254B391D8CACCBF8"] {
        let fake = FakeSys::new();
        fake.lock().signers.insert(URL.into(), vec![served.to_string()]);
        let ctx = SysContext::new(&fake);

        dearmor_key(&ctx, URL, "/usr/share/keyrings/cloudflare-main.gpg").unwrap_or_else(|err| panic!("{served}: dearmor = {err}"));
    }
}

#[test]
fn dearmor_key_stops_at_the_first_refusal() {
    let fake = FakeSys::new();
    fake.lock().fail_line("--dearmor", "gpg: no valid OpenPGP data found.");
    let ctx = SysContext::new(&fake);

    assert!(dearmor_key(&ctx, KEY_URL, KEYRING).is_err(), "a key gpg refuses must fail the step");
    assert!(!fake.lock().files.contains_key(KEYRING), "no keyring must be written from a refused key");
}
