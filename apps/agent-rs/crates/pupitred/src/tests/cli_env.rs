use registry::{EnvironmentDocument, EnvironmentPlace};

use super::Setup;
use crate::cli_env::shell_environment;

fn environment_document() -> Vec<u8> {
    let strings = |values: &[&str]| Some(values.iter().map(|value| value.to_string()).collect::<Vec<_>>());

    gocompat::json::marshal(&EnvironmentDocument {
        machine: strings(&["PUPITRE=1", "PUPITRE_PROJECTS_DIR=/home/dev/projects"]),
        places: Some(vec![EnvironmentPlace {
            path: "/home/dev/projects/blog".to_string(),
            env: strings(&[
                "PUPITRE=1",
                "PUPITRE_PROJECT=blog",
                "PUPITRE_PROJECTS_DIR=/home/dev/projects",
                "PUPITRE_URL=https://o'neil.dev",
            ]),
        }]),
    })
}

#[test]
fn env_exports_the_folder_it_stands_in_quoted_for_the_shell() {
    let got = shell_environment(&environment_document(), "/home/dev/projects/blog/src", "");

    let want = "export PUPITRE='1'\n\
                export PUPITRE_PROJECT='blog'\n\
                export PUPITRE_PROJECTS_DIR='/home/dev/projects'\n\
                export PUPITRE_URL='https://o'\\''neil.dev'\n\
                export _PUPITRE_ENV_KEYS='PUPITRE PUPITRE_PROJECT PUPITRE_PROJECTS_DIR PUPITRE_URL'\n";

    assert_eq!(got, want);
}

#[test]
fn env_unsets_what_the_new_folder_no_longer_gives() {
    let got = shell_environment(&environment_document(), "/home/dev", "PUPITRE PUPITRE_PROJECT PUPITRE_PROJECTS_DIR PUPITRE_URL");

    assert!(got.starts_with("unset PUPITRE_PROJECT PUPITRE_URL\n"), "leaving the project must unset its variables:\n{got}");
    assert!(got.contains("export PUPITRE='1'\n"), "the machine's variables stay:\n{got}");
}

#[test]
fn env_prints_nothing_for_an_unreadable_document() {
    assert_eq!(shell_environment(b"{", "/home/dev", "PUPITRE"), "", "an unreadable document must leave the shell as it is");
}

#[test]
fn env_reads_the_document_under_the_home_of_whoever_runs_it() {
    let setup = Setup::new();
    let home = tempfile::tempdir().unwrap();
    let home_path = home.path().to_string_lossy().into_owned();

    setup.set_env("HOME", &home_path);
    setup.set_env("_PUPITRE_ENV_KEYS", "");
    setup.set_cwd(&home_path);

    let path = home.path().join(registry::ENVIRONMENT_FILE);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, environment_document()).unwrap();

    let ran = setup.run(&["env"]);
    assert!(
        ran.code == 0 && ran.stdout.contains("export PUPITRE_PROJECTS_DIR='/home/dev/projects'\n"),
        "code = {}, stdout = {}",
        ran.code,
        ran.stdout
    );
}
