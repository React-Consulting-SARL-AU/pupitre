use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use registry::EnvironmentDocument;

use crate::{Cli, Stream, usage};

pub(crate) const COMMAND: &str = "env";

/// What the last evaluation exported, so that leaving a folder unsets what no longer applies.
const KEYS_VARIABLE: &str = "_PUPITRE_ENV_KEYS";

impl Cli {
    /// Run by the shell at every prompt as the projects user: no engine, no lock, one file read.
    pub(crate) fn run_env(&self, args: &[String], stdout: &mut Stream, stderr: &mut Stream) -> i32 {
        if !args.is_empty() {
            usage(stderr);
            return 2;
        }

        let home = self.env("HOME");
        if home.is_empty() {
            return 0;
        }

        let Ok(raw) = std::fs::read(Path::new(&home).join(registry::ENVIRONMENT_FILE)) else {
            return 0;
        };

        let Some(dir) = (self.cwd)() else {
            return 0;
        };

        let _ = write!(stdout, "{}", shell_environment(&raw, &dir, &self.env(KEYS_VARIABLE)));

        0
    }
}

/// os.Getwd: $PWD when it names the working directory, which keeps the path the shell followed through links.
pub(crate) fn getwd() -> Option<String> {
    let here = std::fs::metadata(".").ok()?;

    if let Some(pwd) = std::env::var_os("PWD").map(|pwd| pwd.to_string_lossy().into_owned())
        && pwd.starts_with('/')
        && std::fs::metadata(&pwd).is_ok_and(|named| named.dev() == here.dev() && named.ino() == here.ino())
    {
        return Some(pwd);
    }

    std::env::current_dir().ok().map(|dir| dir.to_string_lossy().into_owned())
}

/// An unreadable document prints nothing: the shell keeps what it has rather than lose PUPITRE=1.
pub(crate) fn shell_environment(raw: &[u8], dir: &str, previous: &str) -> String {
    let Ok(document) = gocompat::json::unmarshal::<EnvironmentDocument>(raw) else {
        return String::new();
    };

    let pairs = document.at(dir);
    let names: Vec<&str> = pairs.iter().filter_map(|pair| pair.split_once('=').map(|(name, _)| name)).collect();
    let gone: Vec<&str> = previous.split_whitespace().filter(|name| !names.contains(name)).collect();

    let mut out = String::new();

    if !gone.is_empty() {
        out.push_str(&format!("unset {}\n", gone.join(" ")));
    }

    for (name, value) in pairs.iter().filter_map(|pair| pair.split_once('=')) {
        out.push_str(&format!("export {name}={}\n", sys::shell_quote(value)));
    }

    out.push_str(&format!("export {KEYS_VARIABLE}={}\n", sys::shell_quote(&names.join(" "))));

    out
}
