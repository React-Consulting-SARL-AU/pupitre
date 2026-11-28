use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use agent_client::{AgentClient, Call};
use contract::SnapshotResult;
use gpui::TestAppContext;

use super::{Pump, Trial, background, boot, read, working};
use crate::runtime::Runtime;
use crate::runtime::sudo::SudoPasswords;
use crate::stores::account::AccountArea;
use crate::views::catalog::store::Catalog;
use crate::views::install::store::{Install, InstallState};
use crate::views::onboarding::{Event, Hardening, Inspection, Onboarding};
use crate::views::servers::{Access, Addition, Knock, Reach, ServersArea};

const MINUTE: Duration = Duration::from_secs(60);

fn debug<T: std::fmt::Debug>(value: &T) -> String {
    format!("{value:?}")
}

fn signed_in(trial: &Trial, pump: &mut Pump, cx: &mut TestAppContext) {
    let account = cx.update(AccountArea::get);

    account.update(cx, |area, cx| area.sign_in(cx));

    let (state, took) = pump.until(cx, "the sign-in", MINUTE, |cx| {
        account.read_with(cx, |area, _| {
            area.state
                .as_ref()
                .filter(|state| state.view.device.is_some())
                .map(|state| debug(&state.usage))
        })
    });

    trial.note(format!("1. signed in in {took:?}, usage {state}"));
}

/// Step 1: the add form with a password, then the onboarding's server step chooses it.
fn add_server(trial: &Trial, pump: &mut Pump, cx: &mut TestAppContext) -> String {
    let area = cx.update(ServersArea::get);
    let target = Knock {
        host: trial.host.clone(),
        port: trial.port,
        user: "root".to_owned(),
        key_file: None,
    };
    let knocked = area.update(cx, |area, cx| area.knock(target, cx));
    let (reach, took) = awaited_task(cx, pump, "the knock", knocked);
    let said = match &reach {
        Reach::Reached {
            software,
            ms,
            access,
        } => {
            let asks = matches!(access, Access::Password);

            format!("{software} in {ms} ms, asks a password: {asks} ({access:?})")
        }
        Reach::Failed(phrase) => format!("failed {phrase:?}"),
    };

    trial.note(format!("1. knock in {took:?}: {said}"));

    let draft = crate::views::servers::Draft {
        name: "Trial".to_owned(),
        slug: String::new(),
        host: trial.host.clone(),
        port: trial.port,
        user: "root".to_owned(),
        key: crate::views::servers::KeyChoice::Generate,
    };

    area.update(cx, |area, cx| {
        area.add(draft, Some(trial.password.clone()), cx)
    });

    let (installed, took) = pump.until(cx, "the key install", MINUTE, |cx| {
        area.read_with(cx, |area, _| {
            let state = debug(&area.key_install);

            (state.starts_with("Done") || state.starts_with("Failed")).then_some(state)
        })
    });
    let id = area.read_with(cx, |area, _| match &area.addition {
        Addition::Added { server, .. } => server.id.clone(),
        other => panic!("not added: {}", matches!(other, Addition::Failed(_))),
    });

    trial.note(format!(
        "1. key install {installed} in {took:?}, server {id}"
    ));
    trial.note(format!(
        "1. servers.json: {}",
        read(&trial.folder.join("servers.json")).replace('\n', " ")
    ));
    trial.note(format!(
        "1. ssh/config:\n{}",
        read(&trial.folder.join("ssh").join("config"))
    ));
    assert!(installed.contains("Opened"), "{installed}");

    id
}

fn inspect_and_send(trial: &Trial, id: &str, pump: &mut Pump, cx: &mut TestAppContext) {
    let onboarding = cx.update(Onboarding::get);

    onboarding.update(cx, |onboarding, cx| onboarding.begin(id, cx));

    let (inspection, took) = pump.until(cx, "the shell probe", MINUTE, |cx| {
        onboarding.read_with(cx, |onboarding, _| match &onboarding.inspection {
            Inspection::Done { .. } | Inspection::Failed { .. } => {
                Some(debug(&onboarding.inspection))
            }
            Inspection::Idle | Inspection::Running { .. } => None,
        })
    });

    trial.note(format!(
        "1. inspection in {took:?}: {}",
        &inspection[..inspection.len().min(600)]
    ));
    assert!(inspection.starts_with("Done"), "{inspection}");

    onboarding.update(cx, |onboarding, cx| onboarding.send(Event::NeedsAgent, cx));

    let (delivery, took) = pump.until(cx, "the agent delivery", 5 * MINUTE, |cx| {
        onboarding.read_with(cx, |onboarding, _| {
            let state = debug(&onboarding.delivery);

            (state.starts_with("Sent") || state.starts_with("Failed")).then_some(state)
        })
    });

    trial.note(format!("2. delivery in {took:?}: {delivery}"));
    assert!(delivery.starts_with("Sent"), "{delivery}");
}

const CHOSEN: [&str; 4] = ["runtime.node", "db.postgres", "ai.claude", "core.hardening"];

fn step_of(cx: &mut TestAppContext) -> String {
    cx.update(|cx| debug(&Onboarding::get(cx).read(cx).machine.step))
}

/// Step 3: the catalogue the screen reads, the choice, the configuration with its generated secrets, the install.
fn choose_and_install(trial: &Trial, id: &str, pump: &mut Pump, cx: &mut TestAppContext) {
    let onboarding = cx.update(Onboarding::get);

    onboarding.update(cx, |onboarding, cx| onboarding.send(Event::AgentSent, cx));
    pump.until(cx, "the catalogue step", MINUTE, |cx| {
        step_of(cx).contains("Catalog").then_some(())
    });

    let catalog = cx.update(Catalog::get);
    let probe = onboarding.read_with(cx, |onboarding, _| onboarding.probes.get(id).cloned());
    let installed = probe
        .as_ref()
        .map(|probe| probe.installed_modules.clone())
        .unwrap_or_default();

    catalog.update(cx, |catalog, cx| catalog.load(id, installed, probe, cx));

    let (modules, took) = pump.until(cx, "the catalogue", MINUTE, |cx| {
        catalog.read_with(cx, |catalog, _| {
            catalog.view().map(|_| {
                catalog
                    .modules()
                    .iter()
                    .map(|module| module.id.clone())
                    .collect::<Vec<_>>()
            })
        })
    });

    trial.note(format!(
        "3. catalogue in {took:?}: {} modules",
        modules.len()
    ));

    catalog.update(cx, |catalog, cx| {
        for module in CHOSEN {
            if !catalog.selected.iter().any(|one| one == module) {
                catalog.toggle(module, cx);
            }
        }
    });

    let (selected, problems) = catalog.read_with(cx, |catalog, _| {
        (catalog.selected.clone(), catalog.problems())
    });

    trial.note(format!("3. selected {selected:?}, problems {problems:?}"));

    catalog.update(cx, |catalog, cx| {
        for problem in &problems {
            let typed = match problem.field.as_str() {
                "git_email" => "trial@example.test",
                _ => "Trial",
            };

            catalog.set_value(&problem.module, &problem.field, typed.into(), cx);
        }
    });

    let left = catalog.read_with(cx, |catalog, _| catalog.problems());

    trial.note(format!("3. after typing: problems {left:?}"));

    onboarding.update(cx, |onboarding, cx| onboarding.send(Event::Chosen, cx));

    let asked = selected.clone();
    let checked = std::rc::Rc::new(std::cell::RefCell::new(None));
    let answer = checked.clone();

    catalog.update(cx, |catalog, cx| {
        catalog.check(asked, cx, move |_, refused, _| {
            *answer.borrow_mut() = Some(refused);
        })
    });

    let (refused, took) = pump.until(cx, "install.check", MINUTE, |_| checked.borrow_mut().take());

    trial.note(format!("3. install.check in {took:?}: {refused:?}"));
    assert!(refused.is_empty(), "{refused:?}");

    onboarding.update(cx, |onboarding, cx| onboarding.configured(cx));
}

/// The privileged channel of a fresh server is root's: every ssh of the app to the rig dies, as a network cut would.
fn cut(trial: &Trial) {
    let mine = format!("-F {}.*ssh/config", trial.root.display());
    let killed = std::process::Command::new("pkill")
        .args(["-f", "--", &mine])
        .status();

    trial.note(format!("3. connection cut: {killed:?}"));
}

fn install_with_a_cut(trial: &Trial, id: &str, pump: &mut Pump, cx: &mut TestAppContext) {
    let install = cx.update(Install::get);
    let client = cx.update(|cx| Runtime::client(cx));
    let beat = beat_while_installing(trial, client, id.to_owned());

    let (first, took) = pump.until(cx, "the first module step", 5 * MINUTE, |cx| {
        install.read_with(cx, |install, _| {
            install
                .modules
                .iter()
                .find(|module| debug(&module.status).contains("Running"))
                .map(|module| module.id.clone())
        })
    });

    trial.note(format!("3. first step of {first} after {took:?}"));
    pump.for_a_while(cx, Duration::from_secs(20));
    cut(trial);

    let (state, took) = pump.until(cx, "the install's end", 30 * MINUTE, |cx| {
        install.read_with(cx, |install, _| match &install.state {
            InstallState::Done { result, .. } => Some(format!("done {result:?}")),
            InstallState::Failed { error, .. } => Some(format!("failed {error:?}")),
            InstallState::Idle | InstallState::Running => None,
        })
    });
    let modules = install.read_with(cx, |install, _| debug(&install.modules));

    trial.note(format!("3. install ended after {took:?}: {state}"));
    trial.note(format!(
        "3. modules: {}",
        &modules[..modules.len().min(3000)]
    ));
    trial.note(format!("4. beat while installing: {}", beat.stop()));
}

struct Beat {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: std::thread::JoinHandle<Vec<u128>>,
}

impl Beat {
    fn stop(self) -> String {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);

        let mut times = self.thread.join().unwrap_or_default();

        times.sort_unstable();

        let at = |share: usize| {
            times
                .get(times.len() * share / 100)
                .copied()
                .unwrap_or_default()
        };

        format!(
            "{} snapshots, p50 {} ms, p90 {} ms, max {} ms",
            times.len(),
            at(50),
            at(90),
            times.last().copied().unwrap_or_default()
        )
    }
}

/// The dashboard's beat, timed from its own thread while the install holds another channel.
fn beat_while_installing(trial: &Trial, client: Arc<AgentClient>, id: String) -> Beat {
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let running = stop.clone();
    let root = trial.root.clone();
    let thread = std::thread::spawn(move || {
        let mut times = Vec::new();

        while !running.load(std::sync::atomic::Ordering::SeqCst) {
            let start = Instant::now();
            let answer = futures::executor::block_on(client.call::<SnapshotResult>(
                &id,
                "snapshot",
                (),
                Call::new().polled(),
            ));
            let took = start.elapsed().as_millis();

            if let Err(error) = &answer {
                let _ = std::fs::write(
                    root.join("logs").join("beat-error.txt"),
                    format!("{error:?}"),
                );
            } else {
                times.push(took);
            }

            std::thread::sleep(Duration::from_millis(1000));
        }

        times
    });

    Beat { stop, thread }
}

/// Step 4: the hardening as the screen starts it, then the account the app speaks as.
fn harden(trial: &Trial, id: &str, pump: &mut Pump, cx: &mut TestAppContext) {
    let onboarding = cx.update(Onboarding::get);

    onboarding.update(cx, |onboarding, cx| onboarding.send(Event::Installed, cx));

    let (hardening, took) = pump.until(cx, "the hardening", 10 * MINUTE, |cx| {
        onboarding.read_with(cx, |onboarding, _| match &onboarding.hardening {
            Hardening::Done { .. } | Hardening::Failed { .. } => Some(debug(&onboarding.hardening)),
            _ => None,
        })
    });
    let steps = onboarding.read_with(cx, |onboarding, _| debug(&onboarding.harden_steps));
    let user = cx.update(|cx| {
        ServersArea::get(cx)
            .read(cx)
            .server(id)
            .map(|server| server.user.clone())
    });
    let sudo = cx.update(|cx| debug(&SudoPasswords::get(cx).state(id)));

    trial.note(format!("4. hardening after {took:?}: {hardening}"));
    trial.note(format!(
        "4. harden steps: {}",
        &steps[..steps.len().min(2000)]
    ));
    trial.note(format!("4. app speaks as {user:?}, sudo {sudo}"));
    trial.note(format!(
        "4. ssh/config after:\n{}",
        read(&trial.folder.join("ssh").join("config"))
    ));
    assert!(hardening.starts_with("Done"), "{hardening}");

    onboarding.update(cx, |onboarding, cx| onboarding.send(Event::Hardened, cx));
    trial.note(format!("4. onboarding at {}", step_of(cx)));
}

/// The five channels as the app opened them, read back from the client.
fn channels(trial: &Trial, id: &str, pump: &mut Pump, cx: &mut TestAppContext) {
    let client = cx.update(|cx| Runtime::client(cx));
    let server = id.to_owned();
    let (answer, took) = awaited(cx, pump, "the privileged channel", async move {
        client
            .request(&server, "report", None, Call::new().privileged())
            .await
            .map(|_| ())
    });

    trial.note(format!("4. privileged call as dev in {took:?}: {answer:?}"));
}

/// A future of the client run to its end on the test executor, with real time pumped around it.
fn awaited<T: Send + 'static>(
    cx: &mut TestAppContext,
    pump: &mut Pump,
    what: &str,
    work: impl std::future::Future<Output = T> + Send + 'static,
) -> (T, Duration) {
    let slot = Arc::new(Mutex::new(None));
    let held = slot.clone();

    cx.background_executor
        .spawn(async move {
            let answer = work.await;

            *held.lock().unwrap_or_else(PoisonError::into_inner) = Some(answer);
        })
        .detach();

    pump.until(cx, what, 10 * MINUTE, |_| {
        slot.lock().unwrap_or_else(PoisonError::into_inner).take()
    })
}

/// A store's own task, awaited on the interface thread as the screen awaits it.
pub fn awaited_task<T: 'static>(
    cx: &mut TestAppContext,
    pump: &mut Pump,
    what: &str,
    task: gpui::Task<T>,
) -> (T, Duration) {
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let held = slot.clone();

    cx.foreground_executor()
        .spawn(async move {
            *held.borrow_mut() = Some(task.await);
        })
        .detach();

    pump.until(cx, what, 10 * MINUTE, |_| slot.borrow_mut().take())
}

/// Where the first test leaves the server for the second one: its id and `dev`'s sudo password, both throwaway.
fn kept_file(trial: &Trial) -> std::path::PathBuf {
    trial.root.join("keys").join("hardened.txt")
}

/// The Settings › Servers reveal, once, kept for the next run as a person would note it.
fn keep_for_later(trial: &Trial, id: &str, cx: &mut TestAppContext) {
    let password = cx
        .update(|cx| SudoPasswords::get(cx).reveal(id))
        .unwrap_or_default();
    let file = kept_file(trial);

    let _ = std::fs::write(&file, format!("{id}\n{password}\n"));
    let _ = std::process::Command::new("chmod")
        .args(["600", &file.display().to_string()])
        .status();
}

#[gpui::test]
#[ignore = "drives a throwaway server: PUPITRE_E2E=1, see scripts/e2e.sh"]
fn a_bare_server_becomes_a_hardened_one(cx: &mut TestAppContext) {
    let Some(trial) = Trial::from_env() else {
        return;
    };
    let mut pump = Pump::new();

    cx.executor().allow_parking();
    cx.update(|cx| boot(&trial, cx));
    trial.note("0. booted");

    signed_in(&trial, &mut pump, cx);

    let id = add_server(&trial, &mut pump, cx);

    inspect_and_send(&trial, &id, &mut pump, cx);
    choose_and_install(&trial, &id, &mut pump, cx);
    install_with_a_cut(&trial, &id, &mut pump, cx);
    harden(&trial, &id, &mut pump, cx);
    channels(&trial, &id, &mut pump, cx);
    keep_for_later(&trial, &id, cx);
}

/// A relaunch on the same folder: the keychain of a test is memory, so the password is typed again, as on a new laptop.
fn relaunch(cx: &mut TestAppContext) -> Option<(Trial, String, Pump)> {
    let trial = Trial::from_env()?;
    let kept = read(&kept_file(&trial));
    let mut lines = kept.lines();
    let (Some(id), Some(password)) = (lines.next(), lines.next()) else {
        panic!("run a_bare_server_becomes_a_hardened_one first");
    };
    let id = id.to_owned();
    let mut pump = Pump::new();

    cx.executor().allow_parking();
    cx.update(|cx| boot(&trial, cx));
    signed_in(&trial, &mut pump, cx);

    let entered = cx.update(|cx| crate::runtime::sudo::enter(&id, password.to_owned(), cx));
    let (entered, took) = awaited_task(cx, &mut pump, "the sudo password", entered);

    trial.note(format!(
        "4. sudo password entered again in {took:?}: {entered:?}"
    ));
    assert!(entered.is_ok(), "{entered:?}");

    Some((trial, id, pump))
}

#[gpui::test]
#[ignore = "drives a throwaway server: PUPITRE_E2E=1, see scripts/e2e.sh"]
fn b_a_hardened_server_is_used(cx: &mut TestAppContext) {
    let Some((trial, id, mut pump)) = relaunch(cx) else {
        return;
    };

    working::project(&trial, &id, &mut pump, cx);
    working::terminals(&trial, &id, &mut pump, cx);
    working::files(&trial, &id, &mut pump, cx);
    working::forwards(&trial, &id, &mut pump, cx);
    working::backups(&trial, &id, &mut pump, cx);
    working::agent_update(&trial, "2.8.1", &mut pump, cx);
}

#[gpui::test]
#[ignore = "drives a throwaway server: PUPITRE_E2E=1, see scripts/e2e.sh"]
fn b9_backups_alone(cx: &mut TestAppContext) {
    let Some((trial, id, mut pump)) = relaunch(cx) else {
        return;
    };

    working::backups(&trial, &id, &mut pump, cx);
}

/// Leaves the switch on and the forward kept, for the relaunch after it.
#[gpui::test]
#[ignore = "drives a throwaway server: PUPITRE_E2E=1, see scripts/e2e.sh"]
fn bg1_the_app_runs_without_a_window(cx: &mut TestAppContext) {
    let Some((trial, id, mut pump)) = relaunch(cx) else {
        return;
    };

    background::background(&trial, &id, &mut pump, cx);
    background::quit(&trial, cx);
}

#[gpui::test]
#[ignore = "drives a throwaway server: PUPITRE_E2E=1, see scripts/e2e.sh"]
fn bg2_a_relaunch_brings_the_background_back(cx: &mut TestAppContext) {
    let Some((trial, _, mut pump)) = relaunch(cx) else {
        return;
    };

    background::after_a_relaunch(&trial, &mut pump, cx);
    background::let_go(&trial, &mut pump, cx);
}

#[gpui::test]
#[ignore = "drives a throwaway server: PUPITRE_E2E=1, see scripts/e2e.sh"]
fn c_the_server_is_taken_apart(cx: &mut TestAppContext) {
    let Some((trial, id, mut pump)) = relaunch(cx) else {
        return;
    };

    working::agent_update(&trial, "2.8.5", &mut pump, cx);
    working::removal(&trial, &id, "ai.claude", &mut pump, cx);
}
