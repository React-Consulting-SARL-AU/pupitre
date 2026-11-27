use std::io::Write;
use std::sync::Arc;

use i18n::t;

use crate::Stream;

pub(crate) const COMMAND: &str = "gate";

/// Run by the pupitre-gate unit; the exposure sends it every public name of the server.
pub(crate) fn run_gate(args: &[String], mut stderr: Stream) -> i32 {
    let (mut dir, mut listen) = (gate::DIR.to_string(), gate::ADDRESS.to_string());

    for argument in args {
        if let Some(value) = argument.strip_prefix("--dir=") {
            dir = value.to_string();
        } else if let Some(value) = argument.strip_prefix("--listen=") {
            listen = value.to_string();
        } else {
            let _ = writeln!(stderr, "{}", t!("cli.argument.unknown", argument));
            return 2;
        }
    }

    let log = {
        let stderr = stderr.clone();

        Arc::new(move |line: &str| {
            let _ = writeln!(stderr.clone(), "{line}");
        })
    };

    if let Err(error) = gate::serve(&dir, &listen, log) {
        let _ = writeln!(stderr, "{error}");
        return 1;
    }

    0
}
