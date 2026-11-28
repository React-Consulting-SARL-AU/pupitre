use std::fs::OpenOptions;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use contract::Manifest;
use modtest::FakeSys;
use modules::{Context, ContextOptions};
use registry::{DEFAULT_LOCAL, Process, Project, ROOT_DIR, Route as Declared};
use sys::env;

use super::{Route, move_domain, routes_for};

const DOMAIN: &str = "flyleaf.dev";

fn shop() -> Project {
    Project {
        name: "shop".into(),
        dir: "shop".into(),
        processes: vec![
            Process {
                id: "shop".into(),
                dir: ROOT_DIR.into(),
                pkgmgr: "bun".into(),
                host: "127.0.0.1".into(),
                port: 3100,
                cmd: "bunx turbo run dev".into(),
                routes: vec![
                    Declared { label: "web".into(), port: 3100, hostname: format!("shop.{DOMAIN}") },
                    Declared { label: "api".into(), port: 3101, hostname: format!("api-shop.{DOMAIN}") },
                    Declared { label: "docs".into(), port: 3102, ..Declared::default() },
                ],
                ..Process::default()
            },
            Process {
                id: "mail".into(),
                dir: "apps/mail".into(),
                pkgmgr: "bun".into(),
                host: "mail.localhost".into(),
                port: 3105,
                cmd: "bun run dev".into(),
                routes: vec![Declared { label: "mail".into(), port: 3105, hostname: format!("mail-shop.{DOMAIN}") }],
                ..Process::default()
            },
        ],
        ..Project::default()
    }
}

fn route(hostname: &str, service: &str) -> Route {
    Route { hostname: hostname.into(), service: service.into(), project: "shop".into(), protected: false }
}

#[test]
fn for_emits_one_route_per_published_port() {
    let plain = Project {
        name: "plain".into(),
        dir: "plain".into(),
        processes: vec![Process { id: "plain".into(), port: 4000, host: "127.0.0.1".into(), ..Process::default() }],
        ..Project::default()
    };

    let list = routes_for(DOMAIN, &[shop(), plain]);

    assert_eq!(
        list,
        vec![
            route(&format!("shop.{DOMAIN}"), "http://127.0.0.1:3100"),
            route(&format!("api-shop.{DOMAIN}"), "http://127.0.0.1:3101"),
            route(&format!("mail-shop.{DOMAIN}"), "http://mail.localhost:3105"),
        ]
    );
}

#[test]
fn for_keeps_to_the_domain_of_the_machine() {
    assert!(routes_for("", &[shop()]).is_empty(), "without a domain there is nothing to route");
    assert!(routes_for("other.example", &[shop()]).is_empty(), "a name under another domain is not routed");
}

#[test]
fn move_domain_takes_the_projects_lock() {
    let dir = tempfile::tempdir().unwrap();
    let lock_path = dir.path().join("projects.lock").to_string_lossy().into_owned();

    let fake = FakeSys::new();
    fake.lock().files.insert(env::PATH.into(), format!("{}=old.example\n", env::DOMAIN_KEY).into_bytes());
    fake.lock().files.insert(
        DEFAULT_LOCAL.into(),
        br#"{"projects":[{"name":"shop","dir":"shop","processes":[{"id":"shop","pkgmgr":"bun","host":"127.0.0.1","port":3100,"routes":[{"label":"web","port":3100,"hostname":"shop.old.example"}],"cmd":"bun run dev"}]}]}"#.to_vec(),
    );

    let context = |lock: &str| {
        Context::new(ContextOptions {
            projects_lock_path: lock.into(),
            ..ContextOptions::new(Arc::new(fake.clone()), Manifest { id: "exposure.caddy".into(), ..Manifest::default() })
        })
    };

    let held = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(&lock_path).unwrap();
    held.try_lock().unwrap();

    let releaser = thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        held.unlock().unwrap();
    });

    let moved = move_domain(&context(&lock_path), "new.example");
    releaser.join().unwrap();

    let moved = moved.unwrap_or_else(|error| panic!("the move must wait for the holder, then go: {error}"));
    assert_eq!(moved, ["shop.old.example"]);

    let local = String::from_utf8_lossy(&fake.lock().files[DEFAULT_LOCAL]).into_owned();
    assert!(local.contains("shop.new.example"), "registry = {local}");

    move_domain(&context(""), "other.example").unwrap_or_else(|error| panic!("no lock path is no lock, as the tests take it: {error}"));
}
