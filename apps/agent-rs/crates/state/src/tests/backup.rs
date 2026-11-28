use super::*;

#[test]
fn what_a_tree_holds_is_read_without_fetching() {
    let (fake, reader) = fixture();
    {
        let mut state = fake.lock();
        state.answer("rev-parse --show-toplevel", "/home/dev/projects/web\n\n");
        state.answer("rev-parse --abbrev-ref HEAD", "feature/login\n");
        state.answer("status --porcelain", " M a.ts\n?? b.ts\n");
        state.answer("rev-list --count HEAD --not --remotes", "3\n");
    }

    let held = reader.held("web").expect("the tree is read");
    assert_eq!(
        held,
        contract::BackupGitState { repo: "https://github.com/me/web".into(), branch: "feature/login".into(), dirty: 2, ahead: 3 },
        "what the tree holds"
    );

    assert!(!fake.lock().commands().join("\n").contains("fetch"), "a backup reads the machine, never the network");
}

#[test]
fn the_projects_wanted_up_are_the_records_once() {
    let (fake, reader) = fixture();
    fake.lock().files.insert(registry::DEFAULT_RUNNING.into(), br#"{"windows":["web/web","web/worker","shots/shots","stray"]}"#.to_vec());

    assert_eq!(reader.wanted(), ["web", "shots"]);
}

#[test]
fn a_restored_registry_gets_its_local_names_and_its_pins() {
    let (fake, reader) = fixture();
    fake.lock().files.insert(
        registry::DEFAULT_LOCAL.into(),
        br#"{"projects":[{"name":"box","dir":"box","boot":false,"runtimes":{"node":"22"},"processes":[{"id":"app","dir":".","pkgmgr":"bun","host":"box.localhost","port":3100,"routes":[],"cmd":"bun run dev"}]}]}"#.to_vec(),
    );

    reader.sync_hosts().unwrap();

    let hosts = String::from_utf8_lossy(&fake.lock().files["/etc/hosts"]).to_string();
    assert!(hosts.contains("127.0.0.1 box.localhost"), "hosts = {hosts}");

    reader.pin_runtimes("box").expect("a folder not there yet gets its pins with its clone");
    assert!(reader.pin_runtimes("ghost").is_err(), "a project the registry does not hold has nothing to pin");
}
