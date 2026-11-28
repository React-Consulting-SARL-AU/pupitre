use super::*;
use crate::fake::{FakeSys, SysContext};

const PASSWORD: &str = "s3cret-de-test";

#[test]
fn set_writes_root_only_and_is_idempotent() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    assert!(set(&ctx, "REDIS_PASSWORD", PASSWORD).unwrap());

    {
        let state = fake.lock();
        assert_eq!(state.modes[PATH], 0o600);
        assert_eq!(state.modes["/etc/pupitre"], 0o700);
        assert_eq!(state.env_value("REDIS_PASSWORD"), PASSWORD);
    }

    let mutations = fake.lock().mutations.len();
    assert!(!set(&ctx, "REDIS_PASSWORD", PASSWORD).unwrap(), "same value must not write");
    assert_eq!(fake.lock().mutations.len(), mutations);

    set(&ctx, "MYSQL_APP_PASSWORD", "other").unwrap();

    assert_eq!(keys(&ctx).unwrap(), ["MYSQL_APP_PASSWORD", "REDIS_PASSWORD"]);
    assert_eq!(get(&ctx, "REDIS_PASSWORD").unwrap().as_deref(), Some(PASSWORD));
    assert_eq!(get(&ctx, "ABSENT").unwrap(), None);

    for line in ctx.output() {
        assert!(!line.contains(PASSWORD) && !line.contains("other"), "value leaked into the journal: {line}");
    }
}

#[test]
fn unset_and_validation() {
    let fake = FakeSys::new();
    fake.lock().files.insert(PATH.into(), b"A=1\nB=2\n".to_vec());
    let ctx = SysContext::new(&fake);

    assert!(unset(&ctx, "A").unwrap());
    assert_eq!(fake.lock().files[PATH], b"B=2\n");
    assert!(!unset(&ctx, "A").unwrap());

    assert_eq!(set(&ctx, "lower", "x").unwrap_err().to_string(), "invalid environment key: \"lower\"");
    assert_eq!(set(&ctx, "MULTI", "a\nb").unwrap_err().to_string(), "the value of MULTI cannot contain a newline");
}
