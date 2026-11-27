use keys::{Key, Target};
use sys::fake::{FakeSys, SysContext};

const LAPTOP: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILykUfO8a7qKBQHbW/KSfnaTtl1nAJxVpOzifJBri1Hl jordan@laptop";
const DESKTOP: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGb1YbGvDgQBGNPCsjkPu1FdQBcyRZY0ubmZmvUKpH+E jordan@desktop";
const OWN: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFYbYqYFCzS+wnaB9G7NkFuFRPlBRbxJqcVJ0m8OvXKp secours";
const PATH: &str = "/home/dev/.ssh/authorized_keys";

fn parse(lines: &[&str]) -> Vec<Key> {
    let (parsed, refused) = keys::parse_all(lines);
    assert!(refused.is_empty(), "refused keys: {refused:?}");

    parsed
}

fn machine(content: &str) -> (FakeSys, SysContext) {
    let fake = FakeSys::new();
    if !content.is_empty() {
        fake.lock().files.insert(PATH.to_string(), content.as_bytes().to_vec());
    }

    let ctx = SysContext::new(&fake);

    (fake, ctx)
}

fn target() -> Target {
    Target { path: PATH.to_string(), owner: "dev".to_string() }
}

fn content(fake: &FakeSys) -> String {
    String::from_utf8_lossy(fake.lock().files.get(PATH).map(Vec::as_slice).unwrap_or_default()).into_owned()
}

#[test]
fn fingerprint_is_the_openssh_one() {
    let key = &parse(&[LAPTOP])[0];

    assert!(key.fingerprint().starts_with("SHA256:") && key.fingerprint().len() == "SHA256:".len() + 43, "{}", key.fingerprint());
    assert_ne!(key.fingerprint(), parse(&[DESKTOP])[0].fingerprint(), "two different keys share the same fingerprint");
}

#[test]
fn sync_writes_the_block_and_leaves_the_rest_alone() {
    let (fake, ctx) = machine(&format!("{OWN}\n"));

    assert!(keys::sync(&ctx, &target(), &parse(&[LAPTOP, DESKTOP])).unwrap());

    let written = content(&fake);
    assert!(written.starts_with(&format!("{OWN}\n")), "the client line moved:\n{written}");
    assert!(written.contains(LAPTOP) && written.contains(DESKTOP), "missing key:\n{written}");

    let state = fake.lock();
    assert_eq!(state.modes.get(PATH), Some(&keys::FILE_MODE));
    assert_eq!(state.owners.get(PATH).map(String::as_str), Some("dev:dev"));
}

#[test]
fn sync_rewrites_nothing_when_the_keys_are_unchanged() {
    let (fake, ctx) = machine(&format!("{OWN}\n"));

    keys::sync(&ctx, &target(), &parse(&[LAPTOP, DESKTOP])).unwrap();
    let before = fake.lock().mutations.len();

    let changed = keys::sync(&ctx, &target(), &parse(&[DESKTOP, LAPTOP, DESKTOP])).unwrap();
    assert!(!changed && fake.lock().mutations.len() == before);
}

#[test]
fn sync_withdraws_a_key_without_touching_the_clients_own() {
    let (fake, ctx) = machine(&format!("{OWN}\n"));

    keys::sync(&ctx, &target(), &parse(&[LAPTOP, DESKTOP])).unwrap();
    keys::sync(&ctx, &target(), &parse(&[LAPTOP])).unwrap();

    let written = content(&fake);
    assert!(!written.contains(DESKTOP), "the removed key still opens:\n{written}");
    assert!(written.contains(LAPTOP) && written.contains(OWN), "one key too many disappeared:\n{written}");
}

#[test]
fn sync_empties_the_block_when_the_platform_sends_nothing() {
    let (fake, ctx) = machine(&format!("{OWN}\n"));

    keys::sync(&ctx, &target(), &parse(&[LAPTOP])).unwrap();
    keys::sync(&ctx, &target(), &[]).unwrap();

    assert!(keys::listed(&ctx, PATH).is_empty());
    assert!(content(&fake).contains(OWN), "the client key was carried away:\n{}", content(&fake));
}

#[test]
fn listed_reads_the_block_and_nothing_around_it() {
    let (_, ctx) = machine(&format!("{OWN}\n"));

    keys::sync(&ctx, &target(), &parse(&[LAPTOP, DESKTOP])).unwrap();

    let listed = keys::listed(&ctx, PATH);
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|key| key.line() != OWN), "the client key is counted in the block");
}

#[test]
fn listed_answers_nothing_without_a_block() {
    let (_, ctx) = machine(&format!("{OWN}\n"));

    assert!(keys::listed(&ctx, PATH).is_empty());
}

#[test]
fn sync_refuses_a_link_planted_in_place_of_the_file() {
    let (fake, ctx) = machine("");
    let before = {
        let mut state = fake.lock();
        state.files.insert("/etc/shadow".into(), b"root:$6$hash\n".to_vec());
        state.files.insert(PATH.into(), b"root:$6$hash\n".to_vec());
        state.links.insert(PATH.into(), "/etc/shadow".into());
        state.mutations.len()
    };

    assert!(keys::sync(&ctx, &target(), &parse(&[LAPTOP])).is_err());
    assert_eq!(fake.lock().mutations.len(), before);
    assert!(keys::listed(&ctx, PATH).is_empty(), "the link was read");
}

#[test]
fn sync_creates_the_file_when_there_is_none() {
    let (fake, ctx) = machine("");
    fake.lock().dirs.insert("/home/dev/.ssh".into());

    assert!(keys::sync(&ctx, &target(), &parse(&[LAPTOP])).unwrap());

    assert!(content(&fake).contains(LAPTOP));
    assert_eq!(fake.lock().owners.get(PATH).map(String::as_str), Some("dev:dev"));
}

#[test]
fn sync_waits_for_the_account_before_writing_anything() {
    let (fake, ctx) = machine("");

    assert!(!keys::sync(&ctx, &target(), &parse(&[LAPTOP])).unwrap());
    assert!(!fake.lock().files.contains_key(PATH), "the block was written before the account exists");
}

#[test]
fn parse_all_sets_aside_what_it_cannot_read() {
    let (parsed, refused) = keys::parse_all(&[LAPTOP, "", "ssh-ed25519 broken", "  "]);

    assert_eq!(parsed.len(), 1);
    assert_eq!(refused, ["ssh-ed25519 broken"]);
}

#[test]
fn the_block_is_sorted_deduplicated_and_marked() {
    let (fake, ctx) = machine("");
    fake.lock().dirs.insert("/home/dev/.ssh".into());

    keys::sync(&ctx, &target(), &parse(&[LAPTOP, DESKTOP, LAPTOP])).unwrap();

    assert_eq!(content(&fake), format!("# >>> pupitre keys >>>\n{DESKTOP}\n{LAPTOP}\n# <<< pupitre keys <<<\n"));
}
