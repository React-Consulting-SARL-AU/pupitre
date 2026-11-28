#![cfg(feature = "dev")]

use std::sync::Arc;

use contract::License;
use license::{Options, Resolver};
use sys::fake::FakeSys;

#[test]
fn the_development_build_needs_neither_token_nor_platform() {
    let state = Resolver::new(Options { sys: Some(Arc::new(FakeSys::new())), ..Options::default() }).state();

    assert_eq!(state, license::State { license: License::Dev, enrolled: true });
    assert_eq!(license::current(), License::Dev);

    for cmd in ["install", "project.up", "keys.sync", "secrets.set"] {
        assert!(state.allows(cmd), "{cmd} refused in a development build");
    }
}
