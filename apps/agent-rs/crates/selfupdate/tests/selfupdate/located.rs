use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::support::*;

const PLATFORM_URL: &str = "/etc/pupitre/platform.url";

/// A platform that only counts who knocks: standing in for the default origin, it must never be reached.
fn counting() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let knocks = Arc::new(AtomicUsize::new(0));
    let counted = knocks.clone();

    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            counted.fetch_add(1, Ordering::SeqCst);
            drop(stream);
        }
    });

    (url, knocks)
}

fn enrolled_on(bench: &mut Bench, elsewhere: String) {
    let own = std::mem::replace(&mut bench.options.platform.base_url, elsewhere);

    bench.fake.lock().files.insert(PLATFORM_URL.into(), format!("{own}\n").into_bytes());
}

#[test]
fn an_upgrade_asks_the_platform_the_enrolment_wrote() {
    let mut bench = Bench::new();
    let (default_origin, knocks) = counting();

    enrolled_on(&mut bench, default_origin);

    let result = bench.upgrade(NEXT_AGENT).unwrap();

    assert_eq!(result.version, NEXT_AGENT);
    assert!(bench.requested().iter().any(|path| path == "/agent/state"));
    assert_eq!(knocks.load(Ordering::SeqCst), 0);
}

#[test]
fn without_a_stored_platform_the_upgrade_keeps_its_own_address() {
    let bench = Bench::new();

    assert!(!bench.fake.lock().files.contains_key(PLATFORM_URL));
    assert_eq!(bench.upgrade(NEXT_AGENT).unwrap().version, NEXT_AGENT);
    assert!(bench.requested().iter().any(|path| path == "/agent/state"));
}

#[test]
fn an_empty_stored_platform_leaves_the_address_to_the_default() {
    let bench = Bench::new();

    bench.fake.lock().files.insert(PLATFORM_URL.into(), b"\n".to_vec());

    assert_eq!(bench.upgrade(NEXT_AGENT).unwrap().version, NEXT_AGENT);
    assert!(!bench.requested().is_empty());
}

#[test]
fn a_custom_platform_file_is_the_one_read() {
    let mut bench = Bench::new();
    let (default_origin, knocks) = counting();
    let own = std::mem::replace(&mut bench.options.platform.base_url, default_origin);

    bench.options.base_url_path = "/srv/pupitre/platform.url".into();
    bench.fake.lock().files.insert("/srv/pupitre/platform.url".into(), format!("{own}\n").into_bytes());

    assert_eq!(bench.upgrade(NEXT_AGENT).unwrap().version, NEXT_AGENT);
    assert_eq!(knocks.load(Ordering::SeqCst), 0);
}
