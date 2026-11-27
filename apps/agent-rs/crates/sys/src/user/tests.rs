use super::*;
use crate::fake::{FakeSys, SysContext};

#[test]
fn run_as_dev_uses_argv_and_a_full_environment() {
    let fake = FakeSys::new();
    fake.lock().replies.insert("node".into(), "v22.12.0\n".into());
    let ctx = SysContext::new(&fake);

    assert_eq!(run(&ctx, "dev", &["node", "-v"]).unwrap().trim(), "v22.12.0");

    let state = fake.lock();
    let call = &state.calls[0];
    assert_eq!((call.user.as_str(), call.dir.as_str()), ("dev", "/home/dev"));
    assert_eq!(call.argv, ["node", "-v"]);

    let env = call.env.join("\n");
    for want in [
        "HOME=/home/dev",
        "USER=dev",
        "MISE_YES=1",
        "MISE_NPM_PACKAGE_MANAGER=npm",
        "COREPACK_ENABLE_DOWNLOAD_PROMPT=0",
        "PATH=/home/dev/.local/bin:/home/dev/.local/share/mise/shims:/home/dev/.bun/bin:",
        "SHELL=/usr/bin/zsh",
    ] {
        assert!(env.contains(want), "env lacks {want}:\n{env}");
    }
    drop(state);

    assert_eq!(ctx.output(), ["$ (dev) node -v", "  v22.12.0"]);
}

#[test]
fn root_runs_from_its_own_home_without_a_shell_override() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    run_with(&ctx, "", Input { stdin: b"secret".to_vec(), env: vec!["EXTRA=1".into()], ..Input::default() }, &["cat"]).unwrap();

    let state = fake.lock();
    let call = &state.calls[0];
    assert_eq!((call.user.as_str(), call.dir.as_str(), call.stdin.as_slice()), ("root", "/root", &b"secret"[..]));
    assert!(call.env.contains(&"EXTRA=1".to_string()) && !call.env.iter().any(|line| line.starts_with("SHELL=")), "{:?}", call.env);
}

#[test]
fn stream_in_journals_every_line_it_hands_over() {
    let fake = FakeSys::new();
    fake.lock().replies.insert("git".into(), "Already up to date.\n".into());
    let ctx = SysContext::new(&fake);

    let mut lines = Vec::new();
    stream_in(&Channel::background(), &ctx, "dev", "/home/dev/projects/shop", &mut |line| lines.push(line.to_string()), &["git", "pull"])
        .unwrap();

    assert_eq!(lines, ["Already up to date."]);
    assert_eq!(ctx.output(), ["$ (dev) git pull", "  Already up to date."]);
    assert!(fake.lock().calls[0].context.is_some());
}

#[test]
fn exists_create_and_home() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    assert!(!exists(&ctx, "dev") && exists(&ctx, "root"), "exists answers wrong");

    create(&ctx, "dev", "/bin/zsh").unwrap();
    assert_eq!(fake.lock().calls.last().unwrap().argv, ["useradd", "--create-home", "--user-group", "--shell", "/bin/zsh", "dev"]);

    assert!(exists(&ctx, "dev"));
    assert_eq!((home("dev").as_str(), home("root").as_str(), home("").as_str()), ("/home/dev", "/root", "/root"));

    assert!(create(&ctx, "dev", "").is_err(), "creating an existing user must fail");
}

#[test]
fn groups_lists_what_id_prints() {
    let fake = FakeSys::new();
    {
        let mut state = fake.lock();
        state.users.insert("dev".into(), "/home/dev".into());
        state.groups.insert("dev".into(), vec!["docker".into()]);
    }
    let ctx = SysContext::new(&fake);

    assert_eq!(groups(&ctx, "dev").unwrap(), ["dev", "docker"]);
    assert!(groups(&ctx, "ghost").is_err());
}
