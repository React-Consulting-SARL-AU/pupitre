mod support;

use contract::{FieldProblem, License, Manifest};
use modtest::{FakeSys, Passing};
use modules::{Context, Module, Preflighter, Request, Result, Status, port_taken, problems};
use serde_json::json;
use support::*;

struct ListeningDemo(Passing);

impl Module for ListeningDemo {
    fn manifest(&self) -> Manifest {
        self.0.manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        self.0.check(ctx)
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        self.0.install(ctx)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        self.0.configure(ctx)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        self.0.upgrade(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        self.0.uninstall(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        self.0.status(ctx)
    }

    fn preflighter(&self) -> Option<&dyn Preflighter> {
        Some(self)
    }
}

impl Preflighter for ListeningDemo {
    fn preflight(&self, ctx: &Context) -> Vec<FieldProblem> {
        problems([port_taken(ctx, "port")])
    }
}

/// /proc/net/tcp with one socket in TCP_LISTEN on 3306 (0x0CEA).
const LISTENING_ON_3306: &str = "  sl  local_address rem_address   st\n   0: 00000000:0CEA 00000000:0000 0A\n";

fn listening_engine(fake: &FakeSys) -> Harness {
    fake.lock().files.insert("/proc/net/tcp".into(), LISTENING_ON_3306.as_bytes().to_vec());

    let demo =
        Passing { requires: ids(&["core.system"]), unit: "demo".into(), env_key: "DEMO_PASSWORD".into(), ..Passing::new("tool.demo") };

    new_engine(fake, registry![Passing::new("core.system"), ListeningDemo(demo)], Some(License::Dev))
}

fn on_port(port: i64) -> Request {
    Request { config: config(json!({"tool.demo": {"port": port}})), ..request(&["tool.demo"]) }
}

#[test]
fn check_keeps_the_port_the_installed_module_holds() {
    let fake = FakeSys::new();
    let engine = listening_engine(&fake);

    engine.install(Request { secrets: secrets("tool.demo", "password", SECRET), persist: true, ..on_port(3306) }, None).unwrap();

    let answer = engine.check(Request { secrets: secrets("tool.demo", "password", "another"), ..on_port(3306) }, None).unwrap();
    assert!(answer.problems.is_empty(), "the module's own port was refused: {:?}", answer.problems);

    let answer = engine.check(on_port(3306), None).unwrap();
    assert!(answer.problems.is_empty(), "an unchanged request was refused: {:?}", answer.problems);
}

#[test]
fn check_still_refuses_a_port_another_program_holds() {
    let fake = FakeSys::new();
    let engine = listening_engine(&fake);

    let answer = engine.check(on_port(3306), None).unwrap();
    assert!(answer.problems.len() == 1 && answer.problems[0].field == "port", "problems = {:?}", answer.problems);

    engine.install(Request { secrets: secrets("tool.demo", "password", SECRET), persist: true, ..on_port(8080) }, None).unwrap();

    let answer = engine.check(on_port(3306), None).unwrap();
    assert!(
        answer.problems.len() == 1 && answer.problems[0].field == "port",
        "moving onto a stranger's port must be refused, got {:?}",
        answer.problems
    );
}
