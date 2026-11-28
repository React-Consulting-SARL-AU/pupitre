use std::io::Write;

use contract::{ConfigRevision, ConfigState};
use i18n::t;

use crate::Runner;

/// `pupitred migrate`: the way back when the app does not hold the channel, including a restore for an older agent.
pub fn run_command(
    runner: &Runner,
    args: &[String],
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    usage: impl FnOnce(&mut dyn Write),
) -> i32 {
    let mut status = false;
    let mut restore = String::new();

    for arg in args {
        if arg == "--status" {
            status = true;
        } else if let Some(name) = arg.strip_prefix("--restore=") {
            restore = name.to_string();
        } else {
            let _ = writeln!(stderr, "{}", t!("migrate.argument.unknown", arg));
            usage(stderr);

            return 2;
        }
    }

    if status {
        return print_status(runner, stdout);
    }

    if !restore.is_empty() {
        return print_restore(runner, &restore, stdout, stderr);
    }

    print_run(runner, stdout, stderr)
}

fn print_run(runner: &Runner, stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    let outcome = match runner.run() {
        Ok(outcome) => outcome,
        Err(error) => {
            let _ = writeln!(stderr, "{error}");

            return 1;
        }
    };

    if let Some(failure) = &outcome.failure {
        let _ = writeln!(stderr, "{}", t!("migrate.failed", failure.id, &failure.slug, &failure.message));

        if outcome.restored {
            let _ = writeln!(stderr, "{}", t!("migrate.restored", &outcome.backup));
        }

        return 1;
    }

    if outcome.applied.is_empty() {
        let _ = writeln!(stdout, "{}", t!("migrate.nothing", outcome.revision));

        return 0;
    }

    let _ = writeln!(stdout, "{}", t!("migrate.done", outcome.revision));

    0
}

fn print_restore(runner: &Runner, name: &str, stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    match runner.restore(name) {
        Ok(outcome) => {
            let _ = writeln!(stdout, "{}", t!("migrate.restore.done", name, outcome.revision));

            0
        }
        Err(error) => {
            let _ = writeln!(stderr, "{error}");

            1
        }
    }
}

fn print_status(runner: &Runner, stdout: &mut dyn Write) -> i32 {
    let state = runner.state();
    let none = format!("  {}", t!("migrate.status.none"));

    let _ = writeln!(stdout, "{}", t!("migrate.status.revision", state.revision, state.expected, state_name(state.state)));

    let ledger = runner.ledger();
    let _ = writeln!(stdout, "{}", t!("migrate.status.applied"));

    if ledger.applied.is_empty() {
        let _ = writeln!(stdout, "{none}");
    }

    for applied in &ledger.applied {
        let _ = writeln!(stdout, "  {} {}  {}", applied.id, applied.slug, applied.at);
    }

    let _ = writeln!(stdout, "{}", t!("migrate.status.pending"));

    let pending = runner.pending();
    if pending.is_empty() {
        let _ = writeln!(stdout, "{none}");
    }

    for migration in &pending {
        let _ = writeln!(stdout, "  {} {}", migration.id, migration.slug);
    }

    let _ = writeln!(stdout, "{}", t!("migrate.status.backups"));

    let backups = runner.backups();
    if backups.is_empty() {
        let _ = writeln!(stdout, "{none}");
    }

    for backup in &backups {
        let _ = writeln!(stdout, "  {}  r{} → r{}", backup.name, backup.from, backup.to);
    }

    failing(state)
}

fn state_name(state: ConfigState) -> &'static str {
    match state {
        ConfigState::Current => "current",
        ConfigState::Pending => "pending",
        ConfigState::Failed => "failed",
        ConfigState::Ahead => "ahead",
    }
}

fn failing(state: ConfigRevision) -> i32 {
    if state.current() { 0 } else { 1 }
}
