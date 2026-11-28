use contract::StepStatus;
use gocompat::json::Value;
use modtest::{FakeSys, Options, new_context};
use modules::download::DIR;
use modules::{Context, Module as _, StepError};
use serde_json::json;

use super::manifest::manifest;
use super::module::MARKER_NAME;
use super::{CACHE_DIR, ID, Module};

const RELEASES: &str = r#"{"IIU":[{"date":"2026-09-02","type":"release","version":"2026.2.2","build":"262.12345.67","downloads":{"linux":{"link":"https://download.jetbrains.com/idea/idea-2026.2.2.tar.gz","checksumLink":"https://download.jetbrains.com/idea/idea-2026.2.2.tar.gz.sha256"},"linuxARM64":{"link":"https://download.jetbrains.com/idea/idea-2026.2.2-aarch64.tar.gz","checksumLink":"https://download.jetbrains.com/idea/idea-2026.2.2-aarch64.tar.gz.sha256"}}}]}"#;

const IDEA_LATEST: &str = "/home/dev/.cache/JetBrains/RemoteDev/dist/idea-latest";

fn idea() -> Value {
    json!({"ide": "idea", "version": "latest"})
}

fn goland() -> Value {
    json!({"ide": "goland", "version": "2026.2"})
}

fn context(fake: &FakeSys, values: Value) -> Context {
    new_context(fake, Options { manifest: manifest(), values: modtest::values(values), ..Options::default() })
}

fn machine(mem_total_kb: &str) -> FakeSys {
    let fake = FakeSys::new();
    let mut state = fake.lock();
    state.users.insert("dev".into(), "/home/dev".into());
    state.files.insert("/proc/meminfo".into(), format!("MemTotal:       {mem_total_kb} kB\nMemFree: 1024 kB\n").into_bytes());
    state.answer("data.services.jetbrains.com", RELEASES);
    state.archives.insert(
        format!("{DIR}/jetbrains-idea.tar.gz"),
        vec!["bin/remote-dev-server.sh".into(), "build.txt".into(), "product-info.json".into()],
    );
    drop(state);

    fake
}

fn offer_goland(fake: &FakeSys) {
    let mut state = fake.lock();
    state.answer("data.services.jetbrains.com", &RELEASES.replace("IIU", "GO"));
    state.archives.insert(format!("{DIR}/jetbrains-goland.tar.gz"), vec!["build.txt".into()]);
}

fn install(fake: &FakeSys, values: Value) -> Context {
    let ctx = context(fake, values);

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();

    for event in ctx.events() {
        assert_ne!(event.status, StepStatus::Fail, "step {} failed", event.step);
    }

    ctx
}

fn text(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

fn is_dir(fake: &FakeSys, path: &str) -> bool {
    fake.lock().dirs.contains(path)
}

#[test]
fn the_backend_lands_where_gateway_looks_for_it() {
    let fake = machine("8388608");

    install(&fake, idea());

    assert!(is_dir(&fake, IDEA_LATEST), "Gateway inspects {IDEA_LATEST}, the fake machine holds {:?}", fake.lock().dirs);

    let commands = fake.lock().commands().join("\n");
    assert!(
        commands.contains("https://download.jetbrains.com/idea/idea-2026.2.2"),
        "the resolved release must be the one downloaded:\n{commands}"
    );

    let marker = format!("{IDEA_LATEST}/{MARKER_NAME}");
    assert_eq!(text(&fake, &marker), format!("{IDEA_LATEST}\n"), "{MARKER_NAME} must mark the distribution as installed");
    assert_eq!(fake.lock().owners.get(&marker).map(String::as_str), Some("dev:dev"), "the backend belongs to dev");
}

#[test]
fn the_jvm_is_sized_from_the_machine_memory() {
    for (mem_total_kb, heap) in [("2097152", "-Xmx1536m"), ("4194304", "-Xmx2048m"), ("8388608", "-Xmx4096m"), ("33554432", "-Xmx8192m")] {
        let fake = machine(mem_total_kb);

        install(&fake, idea());

        let options = text(&fake, &format!("{IDEA_LATEST}/bin/idea64.vmoptions"));
        assert!(options.contains(heap), "{mem_total_kb} of RAM must give {heap}:\n{options}");
    }
}

#[test]
fn each_ide_has_its_own_code_and_options_file() {
    let fake = machine("8388608");
    offer_goland(&fake);

    install(&fake, goland());

    let commands = fake.lock().commands().join("\n");
    assert!(commands.contains("code=GO"), "GoLand is asked for by its own product code:\n{commands}");

    let options = text(&fake, "/home/dev/.cache/JetBrains/RemoteDev/dist/goland-2026.2/bin/goland64.vmoptions");
    assert!(!options.is_empty(), "GoLand reads bin/goland64.vmoptions");
}

#[test]
fn replay_mutates_nothing() {
    let fake = machine("8388608");
    install(&fake, idea());

    fake.lock().mutations.clear();
    let ctx = install(&fake, idea());

    let mutations = fake.lock().mutations.clone();
    assert!(mutations.is_empty(), "a replay must not touch the machine:\n  {}", mutations.join("\n  "));

    for event in ctx.events() {
        assert_eq!(event.status, StepStatus::Skip, "step {}", event.step);
    }
}

#[test]
fn status_reads_the_build_that_is_on_the_machine() {
    let fake = machine("8388608");
    install(&fake, idea());
    fake.lock().files.insert(format!("{IDEA_LATEST}/build.txt"), b"IU-262.12345.67\n".to_vec());

    let status = Module.status(&context(&fake, idea())).unwrap();
    assert!(status.installed && status.configured && status.version == "IU-262.12345.67", "unexpected status: {status:?}");
    assert_eq!(status.path, IDEA_LATEST, "the status must name the backend Gateway is pointed at");
}

#[test]
fn uninstall_gives_back_the_cache_only() {
    let fake = machine("8388608");
    install(&fake, idea());

    Module.uninstall(&context(&fake, idea())).unwrap();

    assert!(
        !is_dir(&fake, IDEA_LATEST) && text(&fake, &format!("{IDEA_LATEST}/{MARKER_NAME}")).is_empty(),
        "the backend must go with the module"
    );
    assert!(is_dir(&fake, "/home/dev/.cache/JetBrains/RemoteDev/dist"), "the dist folder belongs to Gateway, not to the module");
}

#[test]
fn an_unreachable_release_index_carries_its_replay_command() {
    let fake = machine("8388608");
    fake.lock().answers.clear();
    fake.lock().fail_program("curl", "curl: (6) Could not resolve host: data.services.jetbrains.com");

    let refused = Module.install(&context(&fake, idea())).unwrap_err();

    let step = refused.downcast_ref::<StepError>().unwrap_or_else(|| panic!("unexpected error: {refused:?}"));
    assert_eq!(step.replay, format!("sudo pupitred install --only={ID}"));
}

#[test]
fn a_failed_download_leaves_no_distribution() {
    let fake = machine("8388608");
    fake.lock().fail_program("tar", "tar: Unexpected EOF in archive");

    assert!(Module.install(&context(&fake, idea())).is_err(), "expected the install to fail");

    for path in fake.lock().dirs.iter() {
        assert!(!path.starts_with(&format!("{CACHE_DIR}/idea-")), "a folder stayed behind: {path}");
    }

    fake.lock().failures.remove("tar");
    let ctx = install(&fake, idea());

    assert!(
        fake.lock().files.contains_key(&format!("{CACHE_DIR}/idea-latest/build.txt")),
        "the replay must download for real: {:?}",
        ctx.events()
    );
}

#[test]
fn an_empty_distribution_is_not_a_backend() {
    let fake = machine("8388608");
    fake.lock().dirs.insert(format!("{CACHE_DIR}/idea-latest"));

    let status = Module.check(&context(&fake, idea())).unwrap();
    assert!(!status.installed, "status = {status:?}");

    install(&fake, idea());

    assert!(
        fake.lock().files.contains_key(&format!("{CACHE_DIR}/idea-latest/build.txt")),
        "the backend must be downloaded into the empty folder"
    );
}

#[test]
fn upgrade_downloads_before_removing_the_running_backend() {
    let fake = machine("8388608");
    install(&fake, idea());
    fake.lock().files.insert(format!("{CACHE_DIR}/idea-latest/build.txt"), b"IU-261.1.1\n".to_vec());

    fake.lock().mutations.clear();
    Module.upgrade(&context(&fake, idea())).unwrap();

    let mutations = fake.lock().mutations.clone();
    let removed_at = mutations.iter().position(|mutation| *mutation == format!("remove {CACHE_DIR}/idea-latest"));
    let downloaded_at = mutations.iter().position(|mutation| mutation.starts_with(&format!("write {CACHE_DIR}/idea-latest.partial/")));

    assert!(
        matches!((downloaded_at, removed_at), (Some(downloaded), Some(removed)) if downloaded <= removed),
        "download at {downloaded_at:?}, removal at {removed_at:?}:\n  {}",
        mutations.join("\n  ")
    );

    assert_eq!(
        text(&fake, &format!("{CACHE_DIR}/idea-latest/build.txt")),
        format!("extrait de {DIR}/jetbrains-idea.tar.gz"),
        "the new backend must stand where Gateway looks"
    );
}

#[test]
fn uninstall_removes_every_distribution_the_module_laid() {
    let fake = machine("8388608");
    install(&fake, idea());
    offer_goland(&fake);
    install(&fake, goland());

    let gateway = format!("{CACHE_DIR}/9c2d1a-IU-262.12345.67");
    fake.lock().dirs.insert(gateway.clone());
    fake.lock().files.insert(format!("{gateway}/build.txt"), b"IU-262.12345.67\n".to_vec());

    Module.uninstall(&context(&fake, goland())).unwrap();

    for dist in [format!("{CACHE_DIR}/idea-latest"), format!("{CACHE_DIR}/goland-2026.2")] {
        assert!(!is_dir(&fake, &dist), "{dist} stayed");
    }

    assert!(is_dir(&fake, &gateway), "a distribution Gateway downloaded itself is Gateway's");
}
