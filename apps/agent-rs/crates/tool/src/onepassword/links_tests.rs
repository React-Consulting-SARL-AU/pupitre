use super::env as project_env;
use super::env::{CONFIG_NAME, EXAMPLE_NAME, TEMPLATE_NAME};
use super::module::PKG;
use super::tests::{EXAMPLE, HOME, ROOT, TARGET, TOKEN, context, machine};
use crate::testing::{calls, text};

const SERVER_TOKEN: &str = "PUPITRE_SERVER_TOKEN=ne-doit-jamais-sortir\n";

#[test]
fn env_never_reads_a_link_that_leaves_the_project() {
    let fake = machine();

    {
        let mut state = fake.lock();
        state.files.insert("/etc/pupitre/server.token".into(), SERVER_TOKEN.as_bytes().to_vec());
        state.files.remove(&format!("{HOME}/{TEMPLATE_NAME}"));
        state.files.remove(&format!("{ROOT}/{CONFIG_NAME}"));
        state.links.insert(format!("{HOME}/{TEMPLATE_NAME}"), "/etc/pupitre/server.token".into());
        state.links.insert(format!("{ROOT}/{CONFIG_NAME}"), "../../../../etc/pupitre/server.token".into());
        state.links.insert(format!("{HOME}/{EXAMPLE_NAME}"), "/etc/pupitre/server.token".into());
    }

    let ctx = context(&fake, TOKEN);

    let keys = project_env(&ctx, "flyleaf", "web", false).map(|result| result.keys.join(",")).unwrap_or_default();

    assert!(
        !text(&fake, TARGET).contains("ne-doit-jamais-sortir") && !keys.contains("PUPITRE_SERVER_TOKEN"),
        "the token must not reach .env.local: {:?} {keys}",
        text(&fake, TARGET)
    );

    for call in calls(&fake) {
        assert!(
            !String::from_utf8_lossy(&call.stdin).contains("ne-doit-jamais-sortir"),
            "the token must not reach op inject: {:?}",
            String::from_utf8_lossy(&call.stdin)
        );
    }
}

#[test]
fn env_never_reads_an_env_file_that_is_a_link_out_of_the_project() {
    let fake = machine();

    {
        let mut state = fake.lock();
        state.files.insert("/etc/pupitre/server.token".into(), SERVER_TOKEN.as_bytes().to_vec());
        state.links.insert(TARGET.into(), "/etc/pupitre/server.token".into());
    }

    let ctx = context(&fake, TOKEN);

    let keys = project_env(&ctx, "flyleaf", "web", false).map(|result| result.keys.join(",")).unwrap_or_default();

    assert!(!keys.contains("PUPITRE_SERVER_TOKEN"), "the names of a file out of the project must not be read: {keys}");
}

#[test]
fn env_follows_a_link_that_stays_in_the_project() {
    let fake = machine();

    {
        let mut state = fake.lock();
        state.packages.remove(PKG);
        state.files.remove(&format!("{HOME}/{TEMPLATE_NAME}"));
        state.files.insert(format!("{ROOT}/{EXAMPLE_NAME}"), EXAMPLE.as_bytes().to_vec());
        state.links.insert(format!("{HOME}/{EXAMPLE_NAME}"), format!("../../{EXAMPLE_NAME}"));
    }

    let ctx = context(&fake, "");

    let result = project_env(&ctx, "flyleaf", "web", false).unwrap();

    assert!(
        result.written && text(&fake, TARGET) == EXAMPLE,
        "the example the link leads to is copied: {result:?} {:?}",
        text(&fake, TARGET)
    );
}
