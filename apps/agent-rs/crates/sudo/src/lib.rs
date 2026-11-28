use contract::SudoState;
use sys::{Command, Context, file};

pub const PATH: &str = "/etc/sudoers.d/90-dev";
pub const USER: &str = "dev";
pub const BINARY: &str = "/usr/local/bin/pupitred";

/// sudo skips sudoers.d names holding a dot, so the candidate is checked there without being read as a rule.
pub const CANDIDATE_PATH: &str = "/etc/sudoers.d/.90-dev.pupitre";

/// The pre-0015 rule, kept until the client accepts a password.
pub const OPEN: &str = "dev ALL=(ALL) NOPASSWD:ALL\n";

/// What dev keeps once the agent is gone: sudo, on the password the hardening gave it.
pub const PASSWORD: &str = "dev ALL=(ALL:ALL) ALL\n";

/// sudo applies the last match and argument lists match exactly (no wildcard): only these two lines skip the password.
pub const RESTRICTED: &str =
    "dev ALL=(ALL:ALL) ALL\ndev ALL=(root) NOPASSWD: /usr/local/bin/pupitred serve, /usr/local/bin/pupitred binary install\n";

const RULE_MODE: u32 = 0o440;

pub fn state(ctx: &dyn Context) -> Option<SudoState> {
    let raw = ctx.sys().read_file(PATH).ok()?;

    match raw.as_slice() {
        rule if rule == RESTRICTED.as_bytes() => Some(SudoState::Password),
        rule if rule == OPEN.as_bytes() => Some(SudoState::NopasswdAll),
        _ => None,
    }
}

/// A sudoers.d file visudo refuses breaks sudo for every account, so the rule lands only once its candidate passes.
pub fn write(ctx: &dyn Context, rule: &str) -> sys::Result<()> {
    let written = write_checked(ctx, rule);
    let _ = file::remove(ctx, CANDIDATE_PATH);

    written
}

fn write_checked(ctx: &dyn Context, rule: &str) -> sys::Result<()> {
    file::write_atomic(ctx, CANDIDATE_PATH, rule.as_bytes(), RULE_MODE)?;

    sys::exec(ctx, Command::new(&["visudo", "-c", "-f", CANDIDATE_PATH]))?;

    file::write_atomic(ctx, PATH, rule.as_bytes(), RULE_MODE)
}

#[cfg(test)]
mod tests {
    use sys::fake::{FakeSys, SysContext};

    use super::*;

    #[test]
    fn the_state_is_read_off_the_rule_on_disk() {
        let cases: [(&str, Option<&str>, Option<SudoState>); 5] = [
            ("every server before decision 0015", Some(OPEN), Some(SudoState::NopasswdAll)),
            ("a password accepted", Some(RESTRICTED), Some(SudoState::Password)),
            ("a rule nobody at Pupitre wrote", Some("dev ALL=(ALL) ALL\n"), None),
            ("pupitred with any argument", Some("dev ALL=(ALL:ALL) ALL\ndev ALL=(root) NOPASSWD: /usr/local/bin/pupitred\n"), None),
            ("no rule at all", None, None),
        ];

        for (name, file, want) in cases {
            let fake = FakeSys::new();
            if let Some(file) = file {
                fake.lock().files.insert(PATH.to_string(), file.as_bytes().to_vec());
            }

            assert_eq!(state(&SysContext::new(&fake)), want, "{name}");
        }
    }

    #[test]
    fn the_rules_are_built_from_the_user_and_the_binary() {
        assert_eq!(OPEN, format!("{USER} ALL=(ALL) NOPASSWD:ALL\n"));
        assert_eq!(PASSWORD, format!("{USER} ALL=(ALL:ALL) ALL\n"));
        assert_eq!(RESTRICTED, format!("{PASSWORD}{USER} ALL=(root) NOPASSWD: {BINARY} serve, {BINARY} binary install\n"));
    }

    #[test]
    fn the_restricted_rule_lets_pupitred_through_last() {
        let lines: Vec<&str> = RESTRICTED.trim().split('\n').collect();

        assert_eq!(lines.len(), 2, "rule = {RESTRICTED:?}");
        assert_eq!(lines[0], "dev ALL=(ALL:ALL) ALL");
        assert!(lines[1].starts_with("dev ALL=(root) NOPASSWD: "), "rule = {RESTRICTED:?}");
    }

    #[test]
    fn the_restricted_rule_names_exact_command_lines() {
        let line = RESTRICTED.trim().split('\n').nth(1).unwrap_or_default();
        let (_, commands) = line.split_once("NOPASSWD: ").unwrap_or_default();

        let listed: Vec<&str> = commands.split(", ").collect();
        assert_eq!(listed, ["/usr/local/bin/pupitred serve", "/usr/local/bin/pupitred binary install"]);

        assert!(!commands.contains(['*', '?', '[', ']', '\\', '"']), "the rule holds a pattern: {commands:?}");
    }

    #[test]
    fn a_rule_lands_once_visudo_accepts_its_candidate() {
        let fake = FakeSys::new();

        write(&SysContext::new(&fake), RESTRICTED).unwrap();

        let state = fake.lock();
        assert_eq!(state.files.get(PATH).map(Vec::as_slice), Some(RESTRICTED.as_bytes()));
        assert_eq!(state.modes.get(PATH), Some(&0o440));
        assert!(!state.files.contains_key(CANDIDATE_PATH));
        assert!(state.commands().iter().any(|line| line == "visudo -c -f /etc/sudoers.d/.90-dev.pupitre"));
    }

    #[test]
    fn a_rule_visudo_refuses_never_lands() {
        let fake = FakeSys::new();
        fake.lock().fail_program("visudo", "parse error");

        assert!(write(&SysContext::new(&fake), RESTRICTED).is_err());

        let state = fake.lock();
        assert!(!state.files.contains_key(PATH) && !state.files.contains_key(CANDIDATE_PATH));
    }
}
