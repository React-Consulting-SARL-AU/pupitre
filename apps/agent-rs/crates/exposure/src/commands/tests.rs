use std::fs::OpenOptions;
use std::sync::{Arc, Mutex};

use contract::{ErrorCode, License};
use modtest::{FakeSys, Options, UnitState, new_context};
use modules::{Engine, Registry};
use registry::DEFAULT_LOCAL;
use sys::env;

use super::{Provider, Reporter, acting, providers, resync_among, settle, status};
use crate::routes::{MODE_PATH, Report, STATE_RUNNING};
use crate::{caddy, cloudflare, cloudflared, gateway};

struct Bench {
    fake: FakeSys,
    engine: Engine,
    _dir: tempfile::TempDir,
}

fn bench(fake: FakeSys) -> Bench {
    let mut registry = Registry::new();
    registry.register(cloudflare::Module);
    registry.register(caddy::Module);

    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();

    let mut engine = Engine::new(Arc::new(registry), Arc::new(fake.clone()));
    engine.now = Some(modtest::clock(time::Duration::milliseconds(10)));
    engine.license = Some(Arc::new(|| License::Dev));
    engine.report_path = path("report.json");
    engine.log_path = path("pupitre.log");
    engine.install_path = "/etc/pupitre/install.json".into();
    engine.lock_path = path("install.lock");

    Bench { fake, engine, _dir: dir }
}

fn tunnel_machine() -> FakeSys {
    let fake = FakeSys::new();
    {
        let mut state = fake.lock();
        state.packages.insert("cloudflared".into(), "2026.9.1".into());
        state.files.insert(MODE_PATH.into(), b"cloudflare\n".to_vec());
        state.files.insert(cloudflared::UNIT_PATH.into(), b"[Unit]\n".to_vec());
        state.units.insert(cloudflared::UNIT.into(), UnitState::Active);
    }

    fake
}

fn sync_of(provider: &Provider) -> &Reporter {
    &provider.sync
}

fn detached() -> protocol::Context {
    protocol::Context::detached(None)
}

#[test]
fn status_answers_while_the_install_lock_is_held() {
    let bench = bench(tunnel_machine());

    let held = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(&bench.engine.lock_path).unwrap();
    held.try_lock().unwrap();

    let report = status(&bench.engine, &providers()).unwrap();
    assert!(
        report.installed && report.provider.as_deref() == Some(cloudflare::PROVIDER) && report.state == STATE_RUNNING,
        "report = {report:?}: a held lock must not read as absent"
    );

    let refused = acting(&bench.engine, &providers(), &detached(), sync_of).expect_err("a sync under a held lock must wait its turn");
    assert_eq!(refused.downcast_ref::<protocol::Error>().map(|refusal| refusal.code), Some(ErrorCode::Busy), "got {refused}, want busy");
}

#[test]
fn a_status_that_cannot_be_read_is_an_error_not_an_absence() {
    let bench = bench(FakeSys::new());

    let unreadable: Reporter = Arc::new(|_| Err("module.config: permission denied".into()));
    let failing = [Provider { id: cloudflare::ID, status: unreadable.clone(), sync: unreadable.clone(), restart: unreadable }];

    let error = status(&bench.engine, &failing).expect_err("status must carry the read error");
    assert_eq!(error.to_string(), "module.config: permission denied");

    let error = acting(&bench.engine, &failing, &detached(), sync_of).expect_err("sync must carry the read error");
    assert_eq!(error.to_string(), "module.config: permission denied");
}

#[test]
fn settle_puts_the_gate_in_front_of_a_tunnel_from_before_it() {
    let fake = tunnel_machine();
    {
        let mut state = fake.lock();
        state.files.insert(cloudflared::UNIT_PATH.into(), cloudflared::UNIT_FILE.as_bytes().to_vec());
        state.files.insert(env::PATH.into(), format!("{}=example.org\n", env::DOMAIN_KEY).into_bytes());
        state.files.insert(
            cloudflared::CREDENTIALS_PATH.into(),
            cloudflared::Credentials {
                account_tag: "0123456789abcdef0123456789abcdef".into(),
                tunnel_id: "01234567-89ab-cdef-0123-456789abcdef".into(),
                tunnel_secret: "c2VjcmV0".into(),
            }
            .encode(),
        );
        state.files.insert(
            cloudflared::CONFIG_PATH.into(),
            b"ingress:\n  - hostname: shop.example.org\n    service: http://127.0.0.1:3100\n  - service: http_status:404\n".to_vec(),
        );
        state.files.insert(
            DEFAULT_LOCAL.into(),
            br#"{"projects":[{"name":"shop","dir":"shop","protected":true,"processes":[{"id":"shop","pkgmgr":"bun","host":"127.0.0.1","port":3100,"routes":[{"label":"web","port":3100,"hostname":"shop.example.org"}],"cmd":"bun run dev"}]}]}"#.to_vec(),
        );
    }

    let bench = bench(fake);
    settle(&bench.engine).unwrap();

    let state = bench.fake.lock();
    assert!(state.files.contains_key(gateway::UNIT_PATH), "an updated agent must install the gate without waiting for a gesture");

    let ingress = String::from_utf8_lossy(&state.files[cloudflared::CONFIG_PATH]).into_owned();
    assert!(
        ingress.contains(&format!("service: http://{}", gate::ADDRESS)) && !ingress.contains("127.0.0.1:3100"),
        "the ingress must send every name to the gate:\n{ingress}"
    );

    let gated = String::from_utf8_lossy(&state.files[gate::ROUTES_PATH]).into_owned();
    assert!(gated.contains(r#""protected": true"#), "routes = {gated}");
    drop(state);

    bench.fake.lock().mutations.clear();
    settle(&bench.engine).unwrap();

    let mutations = bench.fake.lock().mutations.clone();
    assert!(mutations.is_empty(), "a gate in place must cost a session nothing: {mutations:?}");
}

#[test]
fn settle_leaves_a_machine_without_exposure_alone() {
    let bench = bench(FakeSys::new());

    settle(&bench.engine).unwrap();

    let mutations = bench.fake.lock().mutations.clone();
    assert!(mutations.is_empty(), "nothing to settle, yet: {mutations:?}");
}

#[test]
fn a_resync_reaches_the_exposure_that_is_there() {
    let synced = Arc::new(Mutex::new(String::new()));
    let absent: Reporter = Arc::new(|_| Ok(Report::default()));
    let present: Reporter = Arc::new(|_| Ok(Report { installed: true, ..Report::default() }));
    let recording: Reporter = {
        let synced = synced.clone();
        Arc::new(move |ctx| {
            *synced.lock().unwrap() = ctx.module().to_string();
            Ok(Report::default())
        })
    };

    let mut candidates = vec![
        Provider { id: caddy::ID, status: absent.clone(), sync: absent.clone(), restart: absent.clone() },
        Provider { id: cloudflare::ID, status: present, sync: recording, restart: absent },
    ];

    let fake = FakeSys::new();
    let contexts = |id: &str| Some(new_context(&fake, Options { module: id.into(), ..Options::default() }));

    let found = resync_among(&candidates, &contexts).unwrap();
    let reached = synced.lock().unwrap().clone();
    assert!(found && reached == cloudflare::ID, "found {found}, synced {reached:?}");

    candidates.truncate(1);
    assert!(!resync_among(&candidates, &contexts).unwrap(), "nothing to sync");
}
