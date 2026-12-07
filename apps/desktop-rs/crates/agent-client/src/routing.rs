use std::time::Duration;

use contract::commands::{FOLLOW_COMMANDS, WORK_ABOVE_MS, WORK_COMMANDS, requires_privilege};
use serde_json::Value;

use crate::launch::Purpose;

pub use contract::commands::{call_timeout, timeout_of};

/// A followed journal holds its channel while it is read; a long or channel-holding command takes the work one.
pub fn purpose_of(cmd: &str, params: Option<&Value>, polled: bool) -> Purpose {
    if requires_privilege(cmd, params) {
        return Purpose::Privileged;
    }

    if polled {
        return Purpose::Beat;
    }

    if FOLLOW_COMMANDS.contains(&cmd) {
        return Purpose::Follow;
    }

    if timeout_of(cmd) > Duration::from_millis(WORK_ABOVE_MS) || WORK_COMMANDS.contains(&cmd) {
        Purpose::Work
    } else {
        Purpose::Control
    }
}

#[cfg(test)]
mod tests {
    use contract::commands::DEFAULT_TIMEOUT;
    use serde_json::json;

    use super::*;

    #[test]
    fn each_kind_of_command_rides_its_own_channel() {
        assert_eq!(purpose_of("snapshot", None, true), Purpose::Beat);
        assert_eq!(purpose_of("project.logs", None, false), Purpose::Follow);
        assert_eq!(purpose_of("project.sync", None, false), Purpose::Work);
        assert_eq!(purpose_of("project.git_status", None, false), Purpose::Work);
        assert_eq!(purpose_of("project.restart", None, false), Purpose::Control);
    }

    #[test]
    fn a_privileged_command_rides_the_root_channel_even_when_polled() {
        let open = json!({ "name": "shop", "protected": false });

        assert_eq!(purpose_of("install", None, false), Purpose::Privileged);
        assert_eq!(purpose_of("harden", None, true), Purpose::Privileged);
        assert_eq!(
            purpose_of("project.add", Some(&open), false),
            Purpose::Privileged
        );
    }

    #[test]
    fn a_command_the_table_does_not_name_gets_a_minute() {
        assert_eq!(timeout_of("project.restart"), DEFAULT_TIMEOUT);
        assert_eq!(timeout_of("hello"), Duration::from_secs(10));
    }
}
