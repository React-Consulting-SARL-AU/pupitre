//! Stands in for `ssh` in the client's tests: each connection replays the next transcript its `-F` file names.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use pupitre_agent_client::replay::Transcript;

struct Fake {
    transcripts: Vec<PathBuf>,
    state: PathBuf,
    stderr: Vec<String>,
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();

    let Some(fake) = configuration(&arguments) else {
        eprintln!("fake-ssh: no -F file naming its State folder");
        std::process::exit(255);
    };

    if let Ok(mut log) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(fake.state.join("argv.log"))
    {
        let _ = writeln!(log, "{}", arguments.join(" "));
    }

    let connection = claim_connection(&fake.state);

    for line in &fake.stderr {
        eprint!("{line}");
    }

    let Some(path) = fake
        .transcripts
        .get(connection)
        .or_else(|| fake.transcripts.last())
    else {
        eprintln!("ssh: connect to host fake port 22: Connection refused");
        std::process::exit(255);
    };

    let transcript = std::fs::read_to_string(path)
        .map_err(|error| error.to_string())
        .and_then(|text| Transcript::parse(&text));

    match transcript {
        Ok(transcript) => transcript.serve(io::stdin().lock(), io::stdout().lock()),
        Err(error) => {
            eprintln!("fake-ssh: {}: {error}", path.display());
            std::process::exit(255);
        }
    }
}

/// `Transcript <path>` lines in order, one `State <folder>` where the connections are counted, `Stderr <text>` said first.
fn configuration(arguments: &[String]) -> Option<Fake> {
    let at = arguments.iter().position(|argument| argument == "-F")?;
    let text = std::fs::read_to_string(arguments.get(at + 1)?).ok()?;
    let mut transcripts = Vec::new();
    let mut state = None;
    let mut stderr = Vec::new();

    for line in text.lines() {
        match line.split_once(' ') {
            Some(("Transcript", path)) => transcripts.push(PathBuf::from(path)),
            Some(("State", folder)) => state = Some(PathBuf::from(folder)),
            Some(("Stderr", said)) => stderr.push(said.to_owned()),
            _ => {}
        }
    }

    Some(Fake {
        transcripts,
        state: state?,
        stderr,
    })
}

/// Atomic across concurrent spawns: the first marker a connection manages to create is its number.
fn claim_connection(state: &Path) -> usize {
    (0..)
        .find(|index| {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(state.join(format!("connection-{index}")))
                .is_ok()
        })
        .unwrap_or_default()
}
