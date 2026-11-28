use modtest::FakeSys;
use registry::EnvironmentDocument;

use super::routes::{DOMAIN, set_domain};
use super::*;

const ENVIRONMENT_PATH: &str = "/home/dev/.pupitre/environment.json";

pub(super) fn window_environment(fake: &FakeSys, window: &str) -> Vec<String> {
    let mut pairs = Vec::new();

    for call in &fake.lock().calls {
        if call.argv.len() < 2 || call.argv[1] != "new-window" || !call.argv.iter().any(|arg| arg == window) {
            continue;
        }

        pairs = call.argv.windows(2).filter(|pair| pair[0] == "-e").map(|pair| pair[1].clone()).collect();
    }

    pairs
}

fn web_changed(reader: &Reader) -> bool {
    process_of(&project_of(&reader.snapshot().projects.unwrap(), "web"), "web").env_changed
}

fn document(fake: &FakeSys) -> EnvironmentDocument {
    gocompat::json::unmarshal(&fake.lock().files[ENVIRONMENT_PATH]).unwrap_or_else(|error| panic!("{ENVIRONMENT_PATH}: {error}"))
}

#[test]
fn a_process_starts_with_its_environment_and_says_when_the_registry_moves_on() {
    let (fake, reader) = fixture();

    reader.up("web", "").unwrap();

    let given = window_environment(&fake, "web/web");
    for want in ["PUPITRE=1", "PUPITRE_PROJECT=web", "PUPITRE_PROCESS=web", "PUPITRE_PORT=3000", "PUPITRE_URL=http://127.0.0.1:3000"] {
        assert!(given.iter().any(|pair| pair == want), "the window lacks {want}: {given:?}");
    }

    assert!(!web_changed(&reader), "a process started on today's registry has nothing to catch up on");

    set_domain(&fake, DOMAIN);

    assert!(web_changed(&reader), "a domain the process never received must ask for a restart");

    reader.restart("web", "").unwrap();

    assert!(window_environment(&fake, "web/web").contains(&format!("PUPITRE_DOMAIN={DOMAIN}")), "a restart hands the new domain over");
    assert!(!web_changed(&reader), "a restart hands the new environment over");
}

#[test]
fn a_window_opened_before_the_fingerprint_never_asks_for_a_restart() {
    let (fake, reader) = fixture();

    reader.up("web", "").unwrap();

    fake.lock().window_env.remove("web/web");
    set_domain(&fake, DOMAIN);

    assert!(!web_changed(&reader), "without a fingerprint, nothing says what the process received");
}

#[test]
fn the_shells_file_follows_the_registry() {
    let (fake, reader) = fixture();
    reader.snapshot();

    let read = document(&fake);
    assert!(
        read.at("/home/dev/projects/web/src").contains(&"PUPITRE_PORT=3000".to_string()),
        "the project's folder gets its process's variables: {read:?}"
    );
    assert_eq!(fake.lock().owners.get(ENVIRONMENT_PATH).map(String::as_str), Some("dev:dev"), "dev reads it");

    set_domain(&fake, DOMAIN);
    reader.snapshot();

    let read = document(&fake);
    assert!(
        read.machine.unwrap_or_default().contains(&format!("PUPITRE_DOMAIN={DOMAIN}")),
        "a domain set outside the registry reaches the file at the next read"
    );

    let (project, processes) = declared("blog", 3400, "bun run dev");
    reader.add(project, &processes).unwrap();

    let read = document(&fake);
    assert!(
        read.at("/home/dev/projects/blog").contains(&"PUPITRE_PORT=3400".to_string()),
        "a declared project reaches the file with the write: {read:?}"
    );
}
