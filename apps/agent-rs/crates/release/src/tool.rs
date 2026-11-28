use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;

use gocompat::json::marshal_indent;

use crate::{DEFAULT_CHANNEL, Error, Publication, arch_of, generate_key_pair, manifest_of, parse_private_key, public_key_of, sign};

pub const PRIVATE_KEY_VARIABLE: &str = "PUPITRE_RELEASE_PRIVATE_KEY";

const USAGE: &str = "usage: release <keygen|public-key|sign --version=X [--channel=beta] [--out=FILE] [--release=FILE] BINARY...>";

/// What Go's flag package prints for the sign flag set, sorted by name.
const SIGN_DEFAULTS: &str = "Usage of sign:
  -channel string
    \tpublication channel (default \"beta\")
  -out string
    \tfile to write the publications to; standard output by default
  -release string
    \trelease.json file the app reads next to the binaries it ships
  -version string
    \tpublished version, in semver
";

/// The release command: keygen, public-key, sign. Returns the process's exit code.
pub fn run(args: &[String], stdout: &mut dyn Write, stderr: &mut dyn Write, env: &dyn Fn(&str) -> String) -> i32 {
    match args.first().map(String::as_str) {
        Some("keygen") => keygen(stdout, stderr),
        Some("public-key") => public_key(stdout, stderr, env),
        Some("sign") => run_sign(&args[1..], stdout, stderr, env),
        _ => {
            let _ = writeln!(stderr, "{USAGE}");

            2
        }
    }
}

/// Standard output only: the private half belongs in a secret store, never in a file the repository could pick up.
fn keygen(stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    match generate_key_pair() {
        Ok((public, private)) => {
            let _ = writeln!(stdout, "public {public}");
            let _ = writeln!(stdout, "private {private}");

            0
        }
        Err(error) => fail(stderr, &error),
    }
}

fn public_key(stdout: &mut dyn Write, stderr: &mut dyn Write, env: &dyn Fn(&str) -> String) -> i32 {
    match private_key(env) {
        Ok(private) => {
            let _ = writeln!(stdout, "{}", public_key_of(&private));

            0
        }
        Err(error) => fail(stderr, &error),
    }
}

struct SignFlags {
    version: String,
    channel: String,
    out: String,
    release: String,
    binaries: Vec<String>,
}

/// Go's flag package, as far as these four string flags use it: -name=value, -name value, either with one or two dashes.
fn parse_sign(args: &[String], stderr: &mut dyn Write) -> Option<SignFlags> {
    let mut flags = SignFlags {
        version: String::new(),
        channel: DEFAULT_CHANNEL.to_string(),
        out: String::new(),
        release: String::new(),
        binaries: Vec::new(),
    };

    let mut at = 0;

    while at < args.len() {
        let arg = &args[at];

        if arg == "--" {
            at += 1;
            break;
        }

        let Some(flag) = arg.strip_prefix('-').filter(|flag| !flag.is_empty()) else {
            break;
        };

        let flag = flag.strip_prefix('-').unwrap_or(flag);
        if flag.is_empty() || flag.starts_with(['-', '=']) {
            let _ = writeln!(stderr, "bad flag syntax: {arg}");
            let _ = write!(stderr, "{SIGN_DEFAULTS}");

            return None;
        }

        let (name, inline) = match flag.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (flag, None),
        };

        if name == "h" || name == "help" {
            let _ = write!(stderr, "{SIGN_DEFAULTS}");

            return None;
        }

        let target = match name {
            "version" => &mut flags.version,
            "channel" => &mut flags.channel,
            "out" => &mut flags.out,
            "release" => &mut flags.release,
            _ => {
                let _ = writeln!(stderr, "flag provided but not defined: -{name}");
                let _ = write!(stderr, "{SIGN_DEFAULTS}");

                return None;
            }
        };

        *target = match inline {
            Some(value) => value,
            None if at + 1 < args.len() => {
                at += 1;
                args[at].clone()
            }
            None => {
                let _ = writeln!(stderr, "flag needs an argument: -{name}");
                let _ = write!(stderr, "{SIGN_DEFAULTS}");

                return None;
            }
        };

        at += 1;
    }

    flags.binaries = args[at..].to_vec();

    Some(flags)
}

fn run_sign(args: &[String], stdout: &mut dyn Write, stderr: &mut dyn Write, env: &dyn Fn(&str) -> String) -> i32 {
    let Some(flags) = parse_sign(args, stderr) else {
        return 2;
    };

    if flags.binaries.is_empty() {
        return fail(stderr, &Error("no binary to sign".to_string()));
    }

    let private = match private_key(env) {
        Ok(private) => private,
        Err(error) => return fail(stderr, &error),
    };

    let mut publications = Vec::with_capacity(flags.binaries.len());

    for path in &flags.binaries {
        let publication = match signed(&private, path, &flags) {
            Ok(publication) => publication,
            Err(error) => return fail(stderr, &error),
        };

        let _ = writeln!(stderr, "{path} signed for {} {}, fingerprint {}", flags.version, publication.arch, publication.sha256);

        publications.push(publication);
    }

    if !flags.release.is_empty() {
        if let Err(error) = write_manifest(&flags.release, &publications) {
            return fail(stderr, &error);
        }

        let _ = writeln!(stderr, "{} written for the app", flags.release);
    }

    let mut encoded = marshal_indent(&publications, "", "  ");
    encoded.push(b'\n');

    if flags.out.is_empty() {
        let _ = stdout.write_all(&encoded);

        return 0;
    }

    match write_file(&flags.out, &encoded) {
        Ok(()) => 0,
        Err(error) => fail(stderr, &error),
    }
}

fn signed(private: &[u8], path: &str, flags: &SignFlags) -> Result<Publication, Error> {
    let arch = arch_of(path)?;
    let binary = std::fs::read(path).map_err(|error| Error(gocompat::errno::path_error("open", path, &error)))?;

    sign(private, &flags.version, &arch, &flags.channel, &binary)
}

fn write_manifest(path: &str, publications: &[Publication]) -> Result<(), Error> {
    let manifest = manifest_of(publications)?;

    let mut encoded = marshal_indent(&manifest, "", "  ");
    encoded.push(b'\n');

    write_file(path, &encoded)
}

/// os.WriteFile with 0644: a new file gets that mode, an existing one keeps its own.
fn write_file(path: &str, content: &[u8]) -> Result<(), Error> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(path)
        .and_then(|mut file| file.write_all(content))
        .map_err(|error| Error(gocompat::errno::path_error("open", path, &error)))
}

/// Environment only: a flag would leave the private key in the process list and in the workflow logs.
fn private_key(env: &dyn Fn(&str) -> String) -> Result<Vec<u8>, Error> {
    let encoded = env(PRIVATE_KEY_VARIABLE);
    if encoded.is_empty() {
        return Err(Error(format!(
            "{PRIVATE_KEY_VARIABLE} is empty: the signing key comes from the secret, not from a file in the repository"
        )));
    }

    parse_private_key(&encoded)
}

fn fail(stderr: &mut dyn Write, error: &Error) -> i32 {
    let _ = writeln!(stderr, "{error}");

    1
}
