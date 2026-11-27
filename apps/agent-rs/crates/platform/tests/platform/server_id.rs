use platform::StoreError;
use sys::fake::FakeSys;

const FIRST_SERVER: &str = "cm0k2x9q80000a1b2c3d4e5f6";
const SECOND_SERVER: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

#[test]
fn a_server_id_outside_the_contract_is_never_written() {
    let fake = FakeSys::new();

    for id in ["srv_42", "../../etc/passwd", "CM0K2X9Q80000A1B2C3D4E5F6", &format!("{FIRST_SERVER}\nx")] {
        assert!(matches!(platform::save_server_id(&fake, "", id), Err(StoreError::ServerIdInvalid)), "{id:?}");
    }

    assert!(!fake.lock().files.contains_key(platform::DEFAULT_SERVER_ID_PATH), "an invalid id reached the disk");
}

#[test]
fn the_stored_server_id_is_never_replaced_by_the_state() {
    let fake = FakeSys::new();
    platform::save_server_id(&fake, "", FIRST_SERVER).unwrap();

    assert!(matches!(platform::save_server_id(&fake, "", SECOND_SERVER), Err(StoreError::ServerIdChanged)));
    assert_eq!(platform::load_server_id(&fake, ""), FIRST_SERVER);
}

#[test]
fn a_stored_id_outside_the_contract_gives_way_to_a_valid_one() {
    let fake = FakeSys::new();
    fake.lock().files.insert(platform::DEFAULT_SERVER_ID_PATH.into(), b"staging-server\n".to_vec());

    assert!(platform::save_server_id(&fake, "", FIRST_SERVER).unwrap());
    assert_eq!(platform::load_server_id(&fake, ""), FIRST_SERVER);
}

#[test]
fn forgetting_the_server_id_lets_the_next_one_in() {
    let fake = FakeSys::new();
    platform::save_server_id(&fake, "", FIRST_SERVER).unwrap();

    platform::forget_server_id(&fake, "").unwrap();
    assert_eq!(platform::load_server_id(&fake, ""), "");

    platform::forget_server_id(&fake, "").unwrap();

    assert!(platform::save_server_id(&fake, "", SECOND_SERVER).unwrap());
}

#[test]
fn the_server_id_is_written_once_and_only_when_it_changes() {
    let fake = FakeSys::new();

    assert_eq!(platform::load_server_id(&fake, ""), "", "no id before the platform names one");

    assert!(platform::save_server_id(&fake, "", FIRST_SERVER).unwrap());
    assert_eq!(platform::load_server_id(&fake, ""), FIRST_SERVER);
    assert_eq!(fake.lock().files[platform::DEFAULT_SERVER_ID_PATH], format!("{FIRST_SERVER}\n").into_bytes());
    assert_eq!(fake.lock().modes.get(platform::DEFAULT_SERVER_ID_PATH), Some(&0o644));

    assert!(!platform::save_server_id(&fake, "", FIRST_SERVER).unwrap(), "the same id is not written twice");

    assert!(!platform::save_server_id(&fake, "", " ").unwrap());
    assert_eq!(platform::load_server_id(&fake, ""), FIRST_SERVER, "an answer without an id keeps the one known");
}
