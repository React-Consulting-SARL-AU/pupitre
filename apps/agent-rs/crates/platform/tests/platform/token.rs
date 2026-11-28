use platform::StoreError;
use sys::fake::FakeSys;

const TOKEN: &str = "/etc/pupitre/server.token";

#[test]
fn load_token_refuses_an_empty_file() {
    let fake = FakeSys::new();
    fake.lock().files.insert(TOKEN.into(), b"  \n".to_vec());

    assert!(matches!(platform::load_token(&fake, TOKEN), Err(StoreError::NoToken)));
}

#[test]
fn load_token_trims_the_file() {
    let fake = FakeSys::new();
    fake.lock().files.insert(TOKEN.into(), b"jeton-de-serveur\n".to_vec());

    assert_eq!(platform::load_token(&fake, TOKEN).unwrap(), "jeton-de-serveur");
}

#[test]
fn save_token_writes_for_root_alone() {
    let fake = FakeSys::new();

    platform::save_token(&fake, TOKEN, "jeton\n").unwrap();

    assert_eq!(fake.lock().modes.get(TOKEN), Some(&0o600));
    assert_eq!(fake.lock().files.get(TOKEN).map(Vec::as_slice), Some(&b"jeton\n"[..]));
    assert_eq!(platform::load_token(&fake, TOKEN).unwrap(), "jeton");
    assert!(platform::enrolled(&fake, TOKEN), "enrolled says no after save_token");
}

#[test]
fn save_token_refuses_an_empty_token() {
    let fake = FakeSys::new();

    let refused = platform::save_token(&fake, TOKEN, " \n").unwrap_err();

    assert_eq!(refused.to_string(), "empty server token");
    assert!(fake.lock().files.is_empty(), "an empty token was written");
}

#[test]
fn the_platform_address_is_kept_readable_beside_the_token() {
    let fake = FakeSys::new();

    platform::save_base_url(&fake, "", "  ").unwrap();
    assert!(fake.lock().files.is_empty(), "an empty address was written");

    platform::save_base_url(&fake, "", " https://dev.pupitre.studio/api/v1 ").unwrap();

    assert_eq!(fake.lock().modes.get(platform::DEFAULT_BASE_URL_PATH), Some(&0o644));
    assert_eq!(platform::load_base_url(&fake, ""), "https://dev.pupitre.studio/api/v1");
}
