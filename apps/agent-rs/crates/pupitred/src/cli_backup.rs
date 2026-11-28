use std::io::{self, BufRead, BufReader, Write};

use backup::seal::{self, SealError};
use flate2::read::GzDecoder;
use i18n::t;

use crate::{Input, Stream};

/// The secret comes on standard input, never on the command line where ps would show it.
pub(crate) fn run_backup(args: &[String], stdin: Input, stdout: &mut Stream, stderr: &mut Stream) -> i32 {
    if args.first().is_none_or(|verb| verb != "open") {
        let _ = writeln!(stderr, "{}", t!("cli.backup.usage"));
        return 2;
    }

    let (mut salt, mut path) = (String::new(), String::new());
    let mut iterations = contract::BACKUP.kdf.iterations;
    let mut by_key = false;

    for arg in &args[1..] {
        if let Some(value) = arg.strip_prefix("--salt=") {
            salt = value.to_string();
        } else if let Some(value) = arg.strip_prefix("--iterations=") {
            match value.parse::<i64>().ok().filter(|parsed| *parsed > 0).and_then(|parsed| u32::try_from(parsed).ok()) {
                Some(parsed) => iterations = parsed,
                None => {
                    let _ = writeln!(stderr, "{}", t!("cli.argument.unknown", arg));
                    return 2;
                }
            }
        } else if arg == "--private-key" {
            by_key = true;
        } else if arg.starts_with('-') || !path.is_empty() {
            let _ = writeln!(stderr, "{}", t!("cli.argument.unknown", arg));
            let _ = writeln!(stderr, "{}", t!("cli.backup.usage"));
            return 2;
        } else {
            path = arg.clone();
        }
    }

    if path.is_empty() || (salt.is_empty() && !by_key) {
        let _ = writeln!(stderr, "{}", t!("cli.backup.usage"));
        return 2;
    }

    if let Err(error) = open_part(&path, &secret_line(stdin), &salt, iterations, by_key, stdout) {
        let _ = writeln!(stderr, "{}", t!("cli.backup.failed", &path, open_failure(&error)));
        return 1;
    }

    0
}

fn secret_line(stdin: Input) -> String {
    let mut line = String::new();
    let _ = BufReader::new(stdin).read_line(&mut line);

    line.trim_end_matches(['\r', '\n']).to_string()
}

fn open_part(path: &str, secret: &str, salt: &str, iterations: u32, by_key: bool, out: &mut Stream) -> io::Result<()> {
    let private = if by_key { seal::decode_key(secret)? } else { seal::derive(secret, salt, iterations)?.private_key };

    let file = std::fs::File::open(path).map_err(|error| io::Error::new(error.kind(), sys::Error::io("open", path, error)))?;
    let opened = seal::Reader::new(file, &private)?;

    io::copy(&mut GzDecoder::new(opened), out)?;

    Ok(())
}

fn open_failure(error: &io::Error) -> String {
    match seal::refusal(error) {
        Some(SealError::DoesNotOpen) => t!("cli.backup.wrong"),
        Some(SealError::Decomposed) => t!("cli.backup.decomposed"),
        Some(SealError::NotABackup | SealError::HeaderOnly | SealError::ChunkSize) => t!("cli.backup.foreign"),
        Some(SealError::KeySize) => t!("cli.backup.key"),
        _ => error.to_string(),
    }
}
