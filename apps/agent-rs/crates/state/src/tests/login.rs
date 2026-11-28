use std::sync::Arc;

use contract::{Login, LoginState, Manifest};
use modtest::{FakeSys, Passing};
use modules::{Account, Context, Module, Registry, Status};

use super::*;

const GITHUB: &str = "tool.github";

/// tool.github is not ported yet: a module that signs in through its CLI, as github's Login does.
struct Github(Passing);

impl Module for Github {
    fn manifest(&self) -> Manifest {
        self.0.manifest()
    }

    fn check(&self, ctx: &Context) -> modules::Result<Status> {
        self.0.check(ctx)
    }

    fn install(&self, ctx: &Context) -> modules::Result<()> {
        self.0.install(ctx)
    }

    fn configure(&self, ctx: &Context) -> modules::Result<()> {
        self.0.configure(ctx)
    }

    fn upgrade(&self, ctx: &Context) -> modules::Result<()> {
        self.0.upgrade(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> modules::Result<()> {
        self.0.uninstall(ctx)
    }

    fn status(&self, ctx: &Context) -> modules::Result<Status> {
        self.0.status(ctx)
    }

    fn account(&self) -> Option<&dyn Account> {
        Some(self)
    }
}

impl Account for Github {
    fn login(&self, ctx: &Context) -> Option<Login> {
        let out = ctx.sys().run(sys::Command::new(&["gh", "auth", "status", "--json", "hosts"])).ok()?;
        let hosts = gocompat::json::decode(out.stdout.as_bytes()).ok()?;
        let account = hosts["hosts"]["github.com"][0]["login"].as_str()?.to_string();

        Some(Login { state: LoginState::SignedIn, account, fix: String::new() })
    }
}

#[test]
fn service_status_asks_the_cli_who_is_signed_in_and_the_snapshot_does_not() {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.packages.insert("gh".into(), "2.80.0".into());
        state.packages.insert("core-system".into(), "1.0".into());
        state.files.insert("/etc/pupitre/env".into(), b"GITHUB_TOKEN=s3cret\n".to_vec());
        state.answer(
            "gh auth status",
            r#"{"hosts":{"github.com":[{"state":"success","active":true,"host":"github.com","login":"flyleaf"}]}}"#,
        );
    }

    let mut registry = Registry::new();
    registry.register(Github(Passing { package: "gh".into(), env_key: "GITHUB_TOKEN".into(), ..Passing::new(GITHUB) }));
    registry.register(Passing::new("core.system"));

    let reader = Reader::new(Options { sys: Some(Arc::new(fake.clone())), registry: Some(Arc::new(registry)), ..Options::default() });

    let snapshot = reader.snapshot();

    for service in snapshot.services.unwrap_or_default() {
        assert!(service.login.is_none(), "{} carries a login in the snapshot", service.id);
    }

    let asked = fake.lock().commands().join("\n");
    assert!(!asked.contains("gh auth status"), "the snapshot asked gh:\n{asked}");

    let status = reader.service_status(GITHUB).unwrap();
    assert_eq!(status.login, Some(Login { state: LoginState::SignedIn, account: "flyleaf".into(), fix: String::new() }));
    contract::validate_value("ServiceStatusResult", &status).unwrap();

    let plain = reader.service_status("core.system").unwrap();
    assert!(plain.login.is_none(), "a module without an account says nothing of one: {:?}", plain.login);
}
