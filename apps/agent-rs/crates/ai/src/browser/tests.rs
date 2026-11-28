use contract::StepStatus;
use modtest::{DOWNLOADED, FakeSys, Options, UnitState, digest, new_context};
use modules::{Context, Module as _};

use super::headless::{HEADLESS_ARCHIVE, HEADLESS_BINARY, HEADLESS_URL, HEADLESS_VERSION, HEADLESS_VERSION_PATH};
use super::manifest::manifest;
use super::module::{
    CHROME_PACKAGE, CHROMIUM_PACKAGE, KEYRING_PATH, OS_RELEASE_PATH, RETIRED_EXPOSURE, RETIRED_UNIT, RETIRED_UNIT_PATH, SOURCE_LINE,
    SOURCE_PATH, add_google_repository, installed_package,
};
use super::{ID, Module, RETIRED_LINK};
use crate::agents::HEADLESS_DIR;
use crate::testing::{commands, every_step_skipped, laid, no_step_failed, present, status_of, step_error, text, untouched_by};

const CAPTURE: &str = "/home/dev/shots/web/2026-09-04/login.png";

/// amd64 unless a test says otherwise: the test binary's own architecture must not choose the path under test.
fn amd64() -> Module {
    Module { arch: "amd64", ..Module::default() }
}

fn arm64(fake: &FakeSys) -> Module {
    fake.lock().archives.insert(
        format!("/var/lib/pupitre/downloads/{HEADLESS_ARCHIVE}"),
        vec!["chrome-headless-shell-linux-arm64/chrome-headless-shell".into(), "chrome-headless-shell-linux-arm64/libvulkan.so.1".into()],
    );

    Module { arch: "arm64", digest: digest(DOWNLOADED) }
}

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { manifest: manifest(), ..Options::default() })
}

fn install(module: &Module, fake: &FakeSys) -> Context {
    let ctx = context(fake);

    module.install(&ctx).unwrap();
    module.configure(&ctx).unwrap();
    no_step_failed(&ctx);

    ctx
}

/// What an agent before 2.1.0 left: the gallery's service, its public address and the shot command.
fn with_gallery(fake: &FakeSys) {
    let mut state = fake.lock();

    state.files.insert(RETIRED_UNIT_PATH.into(), format!("[Service]\nExecStart={} gallery\n", sudo::BINARY).into_bytes());
    state.units.insert(RETIRED_UNIT.into(), UnitState::Active);
    state.files.insert(RETIRED_EXPOSURE.into(), b"PUPITRE_SHOTS_HOSTNAME=shots.flyleaf.dev\nPUPITRE_SHOTS_TOKEN=abc\n".to_vec());
    state.links.insert(RETIRED_LINK.into(), sudo::BINARY.into());
    state.files.insert(CAPTURE.into(), b"image".to_vec());
}

fn warned_of_no_browser(ctx: &Context) -> bool {
    ctx.output().iter().any(|line| line.contains("headless browser"))
}

#[test]
fn first_install_lays_down_the_browser_and_its_libraries() {
    let fake = FakeSys::new();

    install(&amd64(), &fake);

    assert!(installed_package(&context(&fake)).is_some(), "a headless browser must be installed: {:?}", fake.lock().packages);

    for pkg in ["libnss3", "libgbm1", "fonts-liberation"] {
        assert!(fake.lock().packages.contains_key(pkg), "the Playwright library {pkg} is missing");
    }

    let status = amd64().status(&context(&fake)).unwrap();
    assert!(
        status.installed && status.configured && status.unit.is_empty() && status.port == 0,
        "the browser runs no service of its own: {status:?}"
    );
}

#[test]
fn replay_mutates_nothing() {
    let fake = FakeSys::new();
    install(&amd64(), &fake);

    let ctx = untouched_by(&fake, || install(&amd64(), &fake));

    every_step_skipped(&ctx);
}

#[test]
fn an_upgrade_retires_the_gallery_but_keeps_the_captures() {
    let fake = FakeSys::new();
    install(&amd64(), &fake);
    with_gallery(&fake);

    assert!(
        !amd64().check(&context(&fake)).unwrap().configured,
        "a machine still holding the gallery is not configured as this agent wants it"
    );

    amd64().upgrade(&context(&fake)).unwrap();

    assert!(
        !present(&fake, RETIRED_UNIT_PATH) && fake.lock().units.get(RETIRED_UNIT) != Some(&UnitState::Active),
        "the gallery service must stop and go"
    );
    assert!(!present(&fake, RETIRED_EXPOSURE), "the gallery's public address and token must go");
    assert!(!fake.lock().links.contains_key(RETIRED_LINK), "the shot command must go");
    assert!(laid(&fake, CAPTURE), "the earlier captures belong to the client");

    assert!(amd64().check(&context(&fake)).unwrap().configured, "once retired, the module is configured");

    untouched_by(&fake, || amd64().configure(&context(&fake)).unwrap());
}

#[test]
fn a_shot_command_that_is_not_the_agent_is_left_alone() {
    let fake = FakeSys::new();
    install(&amd64(), &fake);
    fake.lock().links.insert(RETIRED_LINK.into(), "/opt/shot/bin/shot".into());

    amd64().upgrade(&context(&fake)).unwrap();

    assert_eq!(
        fake.lock().links.get(RETIRED_LINK).map(String::as_str),
        Some("/opt/shot/bin/shot"),
        "someone else's shot is not ours to remove"
    );
}

#[test]
fn a_missing_browser_only_warns() {
    let fake = FakeSys::new();
    fake.lock().fail_package(CHROME_PACKAGE, "E: Unable to locate package google-chrome-stable");
    fake.lock().fail_package(CHROMIUM_PACKAGE, "E: Unable to locate package chromium");

    let ctx = context(&fake);
    amd64().install(&ctx).unwrap();

    assert!(warned_of_no_browser(&ctx), "the missing browser must be a warning:\n{}", ctx.output().join("\n"));
    assert_eq!(
        status_of(&ctx, "install-browser"),
        Some(StepStatus::Skip),
        "a browser that cannot be installed changes nothing, the step is a skip that warns"
    );
}

#[test]
fn uninstall_removes_the_browser_and_what_the_gallery_left() {
    let fake = FakeSys::new();
    install(&amd64(), &fake);
    with_gallery(&fake);

    amd64().uninstall(&context(&fake)).unwrap();

    assert!(installed_package(&context(&fake)).is_none(), "the browser must go");
    assert!(!present(&fake, RETIRED_UNIT_PATH), "the gallery service must go");
    assert!(laid(&fake, CAPTURE), "the captures belong to the client");
}

#[test]
fn a_failed_retirement_carries_its_replay_command() {
    let fake = FakeSys::new();
    with_gallery(&fake);
    fake.lock().fail_program("rm", "rm: cannot remove");

    let refused = amd64().configure(&context(&fake)).unwrap_err();
    let step = step_error(&refused);

    assert!(
        step.step == "retire-shot-command" && step.replay == format!("sudo pupitred install --only={ID}"),
        "unexpected error: {step:?}"
    );
}

/// The Google repository is amd64-only and the test binary may not be, so the step is exercised on its own.
#[test]
fn google_repository_is_written_once() {
    let fake = FakeSys::new();
    let ctx = context(&fake);

    add_google_repository(&ctx).unwrap();

    assert!(
        text(&fake, SOURCE_PATH) == SOURCE_LINE && laid(&fake, KEYRING_PATH),
        "the keyring and the source must be written: {:?}",
        text(&fake, SOURCE_PATH)
    );
    assert!(!laid(&fake, &format!("{KEYRING_PATH}.asc")), "the downloaded key must not stay behind");

    let updates = fake.lock().updates;
    fake.lock().mutations.clear();

    add_google_repository(&ctx).unwrap();

    let state = fake.lock();
    assert!(
        state.updates == updates + 1 && state.mutations == ["apt-get update"],
        "a replay reads the lists again and writes nothing else:\n  {}",
        state.mutations.join("\n  ")
    );
}

#[test]
fn playwright_libraries_follow_the_ubuntu_release() {
    for (release, want, other) in [
        ("22.04", ["libatk1.0-0", "libatk-bridge2.0-0", "libcups2", "libasound2"], "libasound2t64"),
        ("24.04", ["libatk1.0-0t64", "libatk-bridge2.0-0t64", "libcups2t64", "libasound2t64"], "libasound2"),
    ] {
        let fake = FakeSys::new();
        fake.lock().files.insert(OS_RELEASE_PATH.into(), format!("ID=ubuntu\nVERSION_ID=\"{release}\"\n").into_bytes());

        install(&amd64(), &fake);

        let packages = fake.lock().packages.clone();

        for pkg in want {
            assert!(packages.get(pkg).is_some_and(|version| !version.is_empty()), "{release}: {pkg} not installed, packages {packages:?}");
        }

        assert!(packages.get(other).is_none_or(String::is_empty), "{release}: {other} is the other release's name");
    }
}

#[test]
fn ubuntus_snap_stub_is_no_browser() {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.fail_package(CHROME_PACKAGE, "E: Unable to locate package google-chrome-stable");
        state.provides.insert(CHROMIUM_PACKAGE.into(), "chromium-browser".into());
        state.files.insert("/usr/bin/chromium-browser".into(), b"#!/bin/sh\necho install the snap\n".to_vec());
    }

    let first = context(&fake);
    amd64().install(&first).unwrap();

    let again = context(&fake);
    amd64().install(&again).unwrap();

    for ctx in [first, again] {
        let events: Vec<_> = ctx.events().into_iter().filter(|event| event.step == "install-browser").collect();
        let status = events.last().map(|event| event.status);
        let warned = events.iter().any(|event| event.message.contains("headless browser"));

        assert!(status == Some(StepStatus::Skip) && warned, "the stub is no browser: step {status:?}, warned {warned}");
    }

    assert!(installed_package(&context(&fake)).is_none(), "the stub must not count as an installed browser");
}

#[test]
fn on_arm_the_headless_shell_of_chrome_for_testing_is_unpacked() {
    let fake = FakeSys::new();
    let module = arm64(&fake);

    install(&module, &fake);

    assert!(
        laid(&fake, HEADLESS_BINARY) && text(&fake, HEADLESS_VERSION_PATH).trim() == HEADLESS_VERSION,
        "the headless shell must sit at its pinned version: {}",
        commands(&fake)
    );

    assert!(
        installed_package(&context(&fake)).is_none() && !present(&fake, SOURCE_PATH),
        "arm64 asks nothing of apt for the browser: Google's repository has no arm64 build and chromium is a snap"
    );

    assert!(commands(&fake).contains(HEADLESS_URL), "the archive comes from Chrome for Testing:\n{}", commands(&fake));

    let status = module.check(&context(&fake)).unwrap();
    assert!(status.installed && status.version == HEADLESS_VERSION, "status = {status:?}");

    untouched_by(&fake, || install(&module, &fake));
}

#[test]
fn on_arm_a_gallery_left_without_a_browser_is_upgraded_into_one() {
    let fake = FakeSys::new();
    let module = arm64(&fake);
    with_gallery(&fake);

    let status = module.check(&context(&fake)).unwrap();
    assert!(status.installed && !status.configured, "the gallery's leftovers make the module installed and owed an upgrade: {status:?}");

    module.upgrade(&context(&fake)).unwrap();

    assert!(
        laid(&fake, HEADLESS_BINARY) && !present(&fake, RETIRED_UNIT_PATH),
        "the upgrade lays down the browser and retires the gallery: {}",
        commands(&fake)
    );

    let status = module.check(&context(&fake)).unwrap();
    assert!(status.configured && status.version == HEADLESS_VERSION, "status = {status:?}");
}

#[test]
fn on_arm_an_archive_that_is_not_the_one_pinned_is_refused() {
    let fake = FakeSys::new();
    let module = Module { digest: "0".repeat(64), ..arm64(&fake) };

    let ctx = context(&fake);
    module.install(&ctx).unwrap();

    assert!(!laid(&fake, HEADLESS_BINARY), "nothing is unpacked from an archive whose digest differs");
    assert!(warned_of_no_browser(&ctx), "the missing browser must be a warning:\n{}", ctx.output().join("\n"));
}

#[test]
fn on_arm_an_upgrade_replaces_an_older_headless_shell() {
    let fake = FakeSys::new();
    let module = arm64(&fake);
    let stale = format!("{HEADLESS_DIR}/chrome-headless-shell-linux-arm64/stale.pak");

    {
        let mut state = fake.lock();
        state.files.insert(HEADLESS_BINARY.into(), b"old".to_vec());
        state.files.insert(HEADLESS_VERSION_PATH.into(), b"150.0.7800.1\n".to_vec());
        state.files.insert(stale.clone(), b"old".to_vec());
    }

    module.upgrade(&context(&fake)).unwrap();

    assert!(
        text(&fake, HEADLESS_VERSION_PATH).trim() == HEADLESS_VERSION && !present(&fake, &stale),
        "the folder is replaced whole by the pinned version: {}",
        commands(&fake)
    );

    module.uninstall(&context(&fake)).unwrap();

    assert!(!laid(&fake, HEADLESS_BINARY), "the uninstall removes the headless shell");
}
