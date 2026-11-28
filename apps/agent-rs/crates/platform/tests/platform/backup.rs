use std::sync::{Arc, Mutex};

use contract::{BACKUP_TRIGGER_SCHEDULE, BackupDeclaration};
use gocompat::context::Context;
use platform::Client;
use sys::fake::FakeSys;

use crate::support::{Reply, serve};

#[test]
fn a_backup_is_declared_then_forgotten_with_the_server_token() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let declared = Arc::new(Mutex::new(BackupDeclaration::default()));
    let (keep_seen, keep_declared) = (seen.clone(), declared.clone());

    let server = serve(move |request| {
        keep_seen.lock().unwrap().push(format!(
            "{} {} {}",
            request.method,
            request.path,
            request.header("Authorization").unwrap_or_default()
        ));

        match request.method.as_str() {
            "POST" => {
                *keep_declared.lock().unwrap() = gocompat::json::unmarshal(&request.body).unwrap();
                Reply::status(201)
            }
            _ if request.path == "/agent/backups/20260101T000000Z-000000" => Reply::status(404),
            _ => Reply::status(204),
        }
    });

    let client = Client { base_url: server.url.clone(), token: "jeton".into(), ..Client::default() };
    let ctx = Context::background();

    let declaration =
        BackupDeclaration { id: "20260924T030000Z-abcdef".into(), trigger: BACKUP_TRIGGER_SCHEDULE.into(), ..BackupDeclaration::default() };
    client.declare_backup(&ctx, &declaration).unwrap();
    client.forget_backup(&ctx, "20260924T030000Z-abcdef").unwrap();
    client.forget_backup(&ctx, "20260101T000000Z-000000").expect("a backup the platform never knew is already forgotten");

    let seen = seen.lock().unwrap();
    assert_eq!(declared.lock().unwrap().id, "20260924T030000Z-abcdef");
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0], "POST /agent/backups Bearer jeton");
    assert_eq!(seen[1], "DELETE /agent/backups/20260924T030000Z-abcdef Bearer jeton");
}

#[test]
fn the_stored_client_speaks_to_the_enrolments_platform_with_its_token() {
    let fake = FakeSys::new();

    assert!(platform::stored(&fake, Client::default(), "", "").is_err(), "a server without a token has nothing to speak with");

    fake.lock().files.insert(platform::DEFAULT_TOKEN_PATH.into(), b"jeton\n".to_vec());
    fake.lock().files.insert(platform::DEFAULT_BASE_URL_PATH.into(), b"https://dev.pupitre.studio/api/v1\n".to_vec());

    let client =
        platform::stored(&fake, Client { base_url: "https://elsewhere".into(), version: "1.0.0".into(), ..Client::default() }, "", "")
            .unwrap();

    assert_eq!(client.token, "jeton");
    assert_eq!(client.base_url, "https://dev.pupitre.studio/api/v1");
    assert_eq!(client.version, "1.0.0");
}
