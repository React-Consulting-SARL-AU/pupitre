use std::io::Write;

use contract::ConfigRevision;

/// A configuration this binary does not read is left untouched: a registry read the wrong way would be emptied.
pub(crate) fn run_resume(reader: &state::Reader, config: ConfigRevision, stdout: &mut dyn Write) -> i32 {
    if !config.current() {
        return 0;
    }

    let started = reader.resume();

    if !started.is_empty() {
        let _ = writeln!(stdout, "{}", started.join("\n"));
    }

    0
}
