use std::sync::Arc;

use contract::License;

use super::*;
use crate::{Engine, Error, Registry};

fn code(error: Error) -> ErrorCode {
    error.downcast::<protocol::Error>().map(|refusal| refusal.code).unwrap_or(ErrorCode::Internal)
}

fn engine(lock_path: &str) -> Engine {
    let mut engine = Engine::new(Arc::new(Registry::new()), Arc::new(sys::Real));
    engine.lock_path = lock_path.to_string();
    engine.license = Some(Arc::new(|| License::Dev));

    engine
}

#[test]
fn the_lock_file_refuses_a_second_holder_until_the_first_lets_go() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("install.lock");
    let path = path.to_str().unwrap();

    let first = lock_file(path).unwrap();

    assert_eq!(code(lock_file(path).err().unwrap()), ErrorCode::Busy, "a second holder must be told busy");

    drop(first);

    drop(lock_file(path).expect("after release"));
}

#[test]
fn an_engine_without_a_lock_path_only_knows_itself() {
    drop(lock_file("").unwrap());
}

#[test]
fn acquire_holds_the_file_across_engines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("install.lock");
    let (first, second) = (engine(path.to_str().unwrap()), engine(path.to_str().unwrap()));

    let running = first.acquire().unwrap();

    assert_eq!(code(second.acquire().err().unwrap()), ErrorCode::Busy, "the second engine must be told busy");

    drop(running);

    second.acquire().expect("after the first let go");
}
