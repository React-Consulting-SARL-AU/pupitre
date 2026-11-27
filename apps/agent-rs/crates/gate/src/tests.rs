use super::{Access, Key, cookie_value, hash, key_id, new_secret, valid_cookie};

const SHOP_KEY: &str = "ppk_shopkey00001_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[test]
fn a_trailing_newline_is_not_part_of_a_key() {
    assert_eq!(key_id(&format!("{SHOP_KEY}\n")), None, "Go's $ ends the text, never a line");
}

#[test]
fn a_cookie_holds_for_its_key_and_hash_only() {
    let key = Key { id: "shopkey00001".into(), hash: hash(SHOP_KEY), ..Key::default() };
    let value = cookie_value("secret", &key);
    let (id, signature) = value.split_once('.').unwrap();

    assert_eq!(id, "shopkey00001");
    assert!(valid_cookie("secret", &key, signature));
    assert!(!valid_cookie("other", &key, signature), "another secret signs another cookie");

    let recreated = Key { hash: hash("ppk_shopkey00001_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"), ..key };
    assert!(!valid_cookie("secret", &recreated, signature), "a key re-created under the same id must not revive the cookie");
    assert!(!valid_cookie("secret", &recreated, "AAAA"));
}

#[test]
fn a_secret_is_64_hex_digits_drawn_anew() {
    let first = new_secret().unwrap();

    assert!(first.len() == 64 && first.bytes().all(|byte| byte.is_ascii_hexdigit()), "{first}");
    assert_ne!(first, new_secret().unwrap());
}

#[test]
fn access_reads_null_keys_and_scopes_as_go_writes_them() {
    let access: Access =
        serde_json::from_str(r#"{"secret":"s","keys":[{"id":"a","name":"n","hash":"h","projects":null,"created_at":"t"}]}"#).unwrap();

    assert!(access.keys[0].projects.is_none() && access.keys[0].opens("anything"));
    assert!(serde_json::from_str::<Access>(r#"{"secret":"s","keys":null}"#).unwrap().keys.is_empty());

    let scoped = Key { projects: Some(vec!["shop".into()]), ..Key::default() };
    assert!(scoped.opens("shop") && !scoped.opens("blog"));
}
