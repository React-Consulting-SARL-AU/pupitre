use std::sync::{Arc, LazyLock};

use contract::{License, enumeration};

mod cache;
mod resolver;

pub use cache::{Cache, read_cache, write_cache};
pub use resolver::{Clock, DEFAULT_CACHE_PATH, DEFAULT_TOLERANCE, Options, Resolver};

/// The `dev` feature is Go's `-tags dev`: an embedded licence, no token and no platform.
#[cfg(feature = "dev")]
const BUILD_LICENSE: License = License::Dev;

#[cfg(not(feature = "dev"))]
const BUILD_LICENSE: License = License::Restricted;

/// enroll stays open: it repairs a restricted server and grants nothing the account could not already get.
pub static RESTRICTED_COMMANDS: LazyLock<Vec<String>> = LazyLock::new(|| enumeration("RestrictedCommands"));

pub static UNENROLLED_COMMANDS: LazyLock<Vec<String>> = LazyLock::new(|| enumeration("UnenrolledCommands"));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub license: License,
    pub enrolled: bool,
}

impl State {
    pub fn allows(&self, cmd: &str) -> bool {
        if self.license == License::Dev {
            return true;
        }

        if !self.enrolled {
            return allowed_without_enrolment(cmd);
        }

        if self.license == License::Restricted {
            return allowed_in_restricted_mode(cmd);
        }

        true
    }
}

pub type Source = Arc<dyn Fn() -> State + Send + Sync>;

pub fn fixed(granted: License) -> Source {
    Arc::new(move || State { license: granted, enrolled: true })
}

pub fn current() -> License {
    BUILD_LICENSE
}

pub fn allowed_in_restricted_mode(cmd: &str) -> bool {
    RESTRICTED_COMMANDS.iter().any(|allowed| allowed == cmd)
}

pub fn allowed_without_enrolment(cmd: &str) -> bool {
    UNENROLLED_COMMANDS.iter().any(|allowed| allowed == cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restricted_server_answers_only_what_repairs_it() {
        let restricted = State { license: License::Restricted, enrolled: true };

        assert!(restricted.allows("enroll"));
        assert!(restricted.allows("snapshot"));
        assert!(!restricted.allows("install"));
        assert!(State { license: License::Dev, enrolled: false }.allows("install"));
        assert!(State { license: License::Valid, enrolled: true }.allows("install"));
        assert!(!State { license: License::Valid, enrolled: false }.allows("snapshot"));
    }

    fn enum_of(definition: &str) -> Vec<String> {
        let schema = contract::definition(definition).unwrap_or_else(|| panic!("schema.json has no {definition} definition"));

        schema["enum"]
            .as_array()
            .map(|values| values.iter().filter_map(|value| value.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    }

    #[test]
    fn restricted_commands_match_the_contract() {
        let declared = enum_of("RestrictedCommands");

        assert!(!declared.is_empty(), "RestrictedCommands enum is empty");
        assert_eq!(*RESTRICTED_COMMANDS, declared);

        for cmd in &declared {
            assert!(allowed_in_restricted_mode(cmd), "{cmd} should be allowed in restricted mode");
        }

        for cmd in ["probe", "install", "project.up", "secrets.set"] {
            assert!(!allowed_in_restricted_mode(cmd), "{cmd} should be refused in restricted mode");
        }
    }

    #[test]
    fn unenrolled_commands_match_the_contract() {
        let declared = enum_of("UnenrolledCommands");

        assert!(!declared.is_empty());
        assert_eq!(*UNENROLLED_COMMANDS, declared);
    }

    #[test]
    fn restricted_mode_lets_a_server_enrol_again() {
        assert!(allowed_in_restricted_mode("enroll"), "a restricted server can no longer re-enrol");
        assert!(
            State { license: License::Restricted, enrolled: true }.allows("enroll"),
            "the guard refuses enroll to an enrolled but restricted server"
        );
    }

    #[test]
    fn unenrolled_commands_are_open_in_restricted_mode() {
        for cmd in UNENROLLED_COMMANDS.iter() {
            assert!(allowed_in_restricted_mode(cmd), "{cmd} open without a token but closed in restricted mode");
        }

        assert!(allowed_without_enrolment("enroll"), "a binary without a token cannot enrol");
        assert!(
            !allowed_without_enrolment("install") && !allowed_without_enrolment("snapshot"),
            "a binary without a token opens more than its enrolment"
        );
    }

    #[test]
    fn the_cache_knows_every_license_the_platform_grants() {
        let schema = contract::definition("AgentState").expect("AgentState is not in the contract");
        let granted: Vec<&str> =
            schema["properties"]["license"]["enum"].as_array().into_iter().flatten().filter_map(|value| value.as_str()).collect();

        assert_eq!(granted, [cache::PLATFORM_VALID, cache::PLATFORM_GRACE, cache::PLATFORM_SUSPENDED]);
    }
}
