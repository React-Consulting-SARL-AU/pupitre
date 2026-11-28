use std::io::Write;

use crate::usage;

/// The way back when the app does not hold the channel, including a restore for an older agent than the one that configured it.
pub(crate) fn run_migrate(migrator: &migrate::Runner, args: &[String], stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    migrate::run_command(migrator, args, stdout, stderr, usage)
}
