use modtest::{FakeSys, Options, new_context};

use super::*;
use crate::shell::has_block;

const SECRET: &str = "napi_s3cret'quoted";

fn content(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

#[test]
fn set_user_env_is_read_by_dev_alone_and_sourced_by_the_shell() {
    let fake = FakeSys::new();
    let ctx = new_context(&fake, Options::default());

    assert!(set_user_env(&ctx, "NEON_API_KEY", SECRET).unwrap());

    {
        let state = fake.lock();
        assert!(
            state.modes[USER_ENV_PATH] == 0o600 && state.owners[USER_ENV_PATH] == "dev:dev",
            "file: mode {:o}",
            state.modes[USER_ENV_PATH]
        );
        assert_eq!(state.owners[USER_ENV_DIR], "dev:dev");
    }

    assert_eq!(content(&fake, USER_ENV_PATH), "export NEON_API_KEY='napi_s3cret'\\''quoted'\n");
    assert!(
        has_block(&ctx, "pupitre-env") && content(&fake, ENV_PATH).contains(r#"source "$HOME/.config/pupitre/env""#),
        "{}",
        content(&fake, ENV_PATH)
    );

    let mutations = fake.lock().mutations.len();
    assert!(!set_user_env(&ctx, "NEON_API_KEY", SECRET).unwrap(), "the same value must not write");
    assert_eq!(fake.lock().mutations.len(), mutations);

    for line in ctx.output() {
        assert!(!line.contains(SECRET), "value leaked into the journal: {line}");
    }
}

#[test]
fn unset_user_env_leaves_the_other_keys_and_cleans_up_after_the_last() {
    let fake = FakeSys::new();
    let ctx = new_context(&fake, Options::default());

    for (key, value) in [("NEON_API_KEY", "a"), ("OP_SERVICE_ACCOUNT_TOKEN", "b")] {
        set_user_env(&ctx, key, value).unwrap();
    }

    assert!(unset_user_env(&ctx, "NEON_API_KEY").unwrap());
    assert_eq!(content(&fake, USER_ENV_PATH), "export OP_SERVICE_ACCOUNT_TOKEN='b'\n");

    assert!(!unset_user_env(&ctx, "NEON_API_KEY").unwrap(), "a second unset changes nothing");

    unset_user_env(&ctx, "OP_SERVICE_ACCOUNT_TOKEN").unwrap();

    assert!(
        !fake.lock().files.contains_key(USER_ENV_PATH) && !has_block(&ctx, "pupitre-env"),
        "the last key takes the file and the hook with it: {:?}",
        content(&fake, ENV_PATH)
    );
}
