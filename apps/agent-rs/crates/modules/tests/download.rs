use modtest::{DOWNLOADED, FakeSys, Options, digest, new_context};
use modules::Context;
use modules::download::{self, DIR};

const ASSET_URL: &str = "https://releases.example.org/tool-1.0-linux-x64";

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { module: "tool.demo".into(), ..Options::default() })
}

fn commands(fake: &FakeSys) -> String {
    fake.lock().commands().join("\n")
}

#[test]
fn fetch_stages_as_root_under_a_private_folder_and_removes_after() {
    let fake = FakeSys::new();
    let ctx = context(&fake);

    let staged = download::fetch(&ctx, "tool", ASSET_URL).unwrap();

    assert!(
        staged.path == format!("{DIR}/tool") && fake.lock().modes[DIR] == 0o700,
        "staged at {}, folder mode {:o}",
        staged.path,
        fake.lock().modes[DIR]
    );

    let got = fake.lock().commands()[0].clone();
    assert!(
        got.starts_with("curl -fsSL --proto =https --tlsv1.2 ") && got.ends_with(&format!(" -o {} {ASSET_URL}", staged.path)),
        "curl argv = {got:?}: the download runs as root, not as dev"
    );
    assert!(
        got.contains("--connect-timeout ") && got.contains("--speed-time ") && got.contains("--max-time "),
        "curl argv = {got:?}: a vendor that stops answering must not hold the install lock"
    );

    let path = staged.path.clone();
    drop(staged);

    assert!(!fake.lock().files.contains_key(&path), "the staged file must be removed once done");
}

#[test]
fn verified_refuses_a_file_whose_digest_differs() {
    let fake = FakeSys::new();
    let ctx = context(&fake);

    download::verified(&ctx, "tool", ASSET_URL, &digest(DOWNLOADED)).expect("a matching digest must pass");

    let refused = download::verified(&ctx, "tool", ASSET_URL, &"0".repeat(64)).err().unwrap();
    assert!(refused.to_string().contains(&digest(DOWNLOADED)), "a wrong digest must be refused and named: {refused}");

    assert!(!fake.lock().files.contains_key(&format!("{DIR}/tool")), "a refused file must not stay behind");
}

#[test]
fn published_finds_the_digest_by_name() {
    let document = "aaaa  ./tool-1.0-linux-arm64\nBBBB  ./tool-1.0-linux-x64\n";

    assert_eq!(download::published(document, "tool-1.0-linux-x64"), Some("bbbb".into()));
    assert_eq!(download::published("CCCC *archive.tar.gz\n", ""), Some("cccc".into()));
    assert_eq!(download::published(document, "tool-2.0-linux-x64"), None, "an absent name must not match");
}

#[test]
fn install_and_extract_hand_the_result_to_the_owner() {
    let fake = FakeSys::new();
    {
        let mut state = fake.lock();
        state.users.insert("dev".into(), "/home/dev".into());
        state.archives.insert(format!("{DIR}/archive.tar.gz"), vec!["bin/server".into(), "product.json".into()]);
    }
    let ctx = context(&fake);

    let staged = download::fetch(&ctx, "tool", ASSET_URL).unwrap();
    download::install(&ctx, &staged.path, "/home/dev/.local/bin/tool", 0o755, "dev").unwrap();

    {
        let state = fake.lock();
        assert!(
            state.modes["/home/dev/.local/bin/tool"] == 0o755 && state.owners["/home/dev/.local/bin/tool"] == "dev:dev",
            "mode {:o}, owner {:?}",
            state.modes["/home/dev/.local/bin/tool"],
            state.owners.get("/home/dev/.local/bin/tool")
        );
    }

    let archive = download::fetch(&ctx, "archive.tar.gz", ASSET_URL).unwrap();
    download::extract(&ctx, &archive.path, "/home/dev/server", 1, "dev").unwrap();

    {
        let state = fake.lock();
        assert!(
            state.owners.get("/home/dev/server/bin/server").is_some_and(|owner| owner == "dev:dev")
                && state.owners.get("/home/dev/server").is_some_and(|owner| owner == "dev:dev"),
            "owners = {:?}",
            state.owners
        );
    }

    let expected = format!("(dev) tar -x -z -f - -C /home/dev/server --strip-components=1 < {}", archive.path);
    assert!(commands(&fake).contains(&expected), "tar runs as dev, the archive on its standard input:\n{}", commands(&fake));
}

#[test]
fn extract_for_root_stays_roots_and_reads_the_staged_file() {
    let fake = FakeSys::new();
    fake.lock().archives.insert(format!("{DIR}/archive.tar.gz"), vec!["tool".into()]);
    let ctx = context(&fake);

    let archive = download::fetch(&ctx, "archive.tar.gz", ASSET_URL).unwrap();
    download::extract(&ctx, &archive.path, &format!("{DIR}/tool-1.0"), 0, "").unwrap();

    let commands = commands(&fake);
    assert!(
        commands.contains(&format!("\ntar -x -z -f {} -C {DIR}/tool-1.0", archive.path)) && !commands.contains("(dev)"),
        "tar must run as root on root's folder:\n{commands}"
    );
}

#[test]
fn latest_version_reads_the_redirect_without_following_it() {
    let fake = FakeSys::new();
    fake.lock().answer("releases/latest", "https://github.com/acme/tool/releases/tag/v1.4.2");
    let ctx = context(&fake);

    assert_eq!(download::latest_version(&ctx, "https://github.com/acme/tool/releases/latest").unwrap(), "1.4.2");

    let got = fake.lock().commands()[0].clone();
    assert!(
        got.starts_with("curl -fsS --proto =https") && got.contains("--max-time ") && got.contains("%{redirect_url}"),
        "curl argv = {got:?}"
    );
}

#[test]
fn latest_version_refuses_a_redirect_that_names_no_version() {
    let fake = FakeSys::new();
    fake.lock().answer("releases/latest", "https://github.com/acme/tool/releases");
    let ctx = context(&fake);

    let refused = download::latest_version(&ctx, "https://github.com/acme/tool/releases/latest").unwrap_err();
    assert!(refused.to_string().contains("acme/tool"), "latest = {refused}, want the unreadable redirect named");
}

#[test]
fn the_installed_version_is_recorded_for_root_alone_and_forgotten() {
    let fake = FakeSys::new();
    let ctx = context(&fake);

    assert_eq!(download::recorded(&ctx, "tool.demo"), "", "nothing is recorded yet");

    download::record(&ctx, "tool.demo", "1.4.2").unwrap();

    assert!(
        download::recorded(&ctx, "tool.demo") == "1.4.2" && fake.lock().modes["/var/lib/pupitre/versions/tool.demo"] == 0o600,
        "recorded = {:?}",
        download::recorded(&ctx, "tool.demo")
    );

    assert!(download::forget(&ctx, "tool.demo").unwrap() && download::recorded(&ctx, "tool.demo").is_empty());
}

#[test]
fn text_keeps_the_body_out_of_the_journal() {
    let fake = FakeSys::new();
    fake.lock().answer("releases.example.org/index.json", r#"{"tag_name":"v1.0","body":"secret-looking release notes"}"#);
    let ctx = context(&fake);

    let body = download::text(&ctx, "https://releases.example.org/index.json").unwrap();
    assert!(body.contains("release notes"), "body = {body:?}");

    let journal = ctx.output().join("\n");
    assert!(
        !journal.contains("release notes") && journal.contains("releases.example.org/index.json") && journal.contains("byte(s) out"),
        "the journal must name the request and the size, not the body:\n{journal}"
    );
}
