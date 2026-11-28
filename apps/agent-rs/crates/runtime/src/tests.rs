use std::sync::Arc;

use contract::StepStatus;
use gocompat::json::Value;
use modtest::{FakeSys, Options, Passing, TranscriptOptions, new_context};
use modules::{Module, Registry};
use serde_json::json;

use crate::{java, node, python, shell};

const SYSTEM_BLOCK: &str = "# >>> pupitre core.system >>>\nexport PROJECTS_DIR='/home/dev/projects'\n# <<< pupitre core.system <<<\n";
const ZSHRC: &str = "/home/dev/.zshrc";

fn runtime_modules() -> Vec<(Box<dyn Module>, Value)> {
    vec![
        (Box::new(node::Module), json!({"node_versions": ["22"], "bun": true, "pnpm": true})),
        (Box::new(java::Module), json!({"java_versions": ["21"]})),
        (Box::new(python::Module), json!({"python_versions": ["3.12"]})),
    ]
}

#[test]
fn transcripts() {
    let mut registry = Registry::new();
    registry.register(Passing::new("core.system"));
    registry.register(node::Module);
    registry.register(java::Module);
    registry.register(python::Module);

    modtest::run_transcripts("internal/modules/runtime/testdata", &TranscriptOptions { registry: Arc::new(registry), register: None });
}

fn machine() -> FakeSys {
    let fake = FakeSys::new();
    let mut state = fake.lock();
    state.files.insert(ZSHRC.into(), SYSTEM_BLOCK.as_bytes().to_vec());
    state.files.insert("/proc/meminfo".into(), b"MemTotal:       4015000 kB\n".to_vec());
    drop(state);

    fake
}

fn install_all(fake: &FakeSys) {
    for (module, values) in runtime_modules() {
        let ctx = new_context(fake, Options { manifest: module.manifest(), values: modtest::values(values), ..Options::default() });

        module.install(&ctx).unwrap();
        module.configure(&ctx).unwrap();

        for event in ctx.events() {
            assert_ne!(event.status, StepStatus::Fail, "{} · {} failed", event.module, event.step);
        }
    }
}

fn text(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

#[test]
fn each_runtime_keeps_its_own_block() {
    let fake = machine();

    install_all(&fake);

    assert_eq!(text(&fake, ZSHRC), SYSTEM_BLOCK, "core.system's .zshrc block was touched");

    let env = text(&fake, shell::ENV_PATH);
    for id in [node::ID, java::ID, python::ID] {
        assert!(
            env.matches(&format!("# >>> pupitre {id} >>>")).count() == 1 && env.matches(&format!("# <<< pupitre {id} <<<")).count() == 1,
            "{id} must appear exactly once in .zshenv:\n{env}"
        );
    }

    for want in ["COREPACK_ENABLE_DOWNLOAD_PROMPT=0", "JAVA_HOME=", "UV_PYTHON_PREFERENCE=system"] {
        assert!(env.contains(want), ".zshenv lacks {want:?}:\n{env}");
    }
}

#[test]
fn reinstalling_one_runtime_leaves_the_others_alone() {
    let fake = machine();

    install_all(&fake);

    let before = text(&fake, shell::ENV_PATH);

    let values = modtest::values(json!({"node_versions": ["24"], "bun": false, "pnpm": false}));
    let ctx = new_context(&fake, Options { manifest: node::Module.manifest(), values, ..Options::default() });
    node::Module.install(&ctx).unwrap();
    node::Module.configure(&ctx).unwrap();

    let after = text(&fake, shell::ENV_PATH);
    assert_ne!(after, before, "the node block must follow the new values");
    assert!(!after.contains(".bun/bin"), "the node block kept the bun path:\n{after}");

    for kept in ["JAVA_HOME=", "UV_PYTHON_PREFERENCE=system"] {
        assert!(after.contains(kept), ".zshenv lost {kept:?}:\n{after}");
    }

    let state = fake.lock();
    for (tool, version) in [("java", "temurin-21"), ("python", "3.12"), ("node", "24")] {
        assert_eq!(state.tools.get(tool).map(String::as_str), Some(version), "tools = {:?}", state.tools);
    }
}
