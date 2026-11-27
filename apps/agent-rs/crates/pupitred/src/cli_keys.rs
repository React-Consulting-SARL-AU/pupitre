use std::io::Write;
use std::time::Duration;

use i18n::t;
use keys::{Key, Target};
use modules::Engine;

use crate::{Cli, Stream, pupitred_context};

pub(crate) const COMMAND: &str = "keys";

impl Cli {
    /// The way back from the hosting console when every device is lost: one key becomes the whole block and the only signer.
    pub(crate) fn run_keys(&self, engine: &Engine, args: &[String], stdout: &mut Stream, stderr: &mut Stream) -> i32 {
        let Some(offered) = reset_arguments(args) else {
            let _ = writeln!(stderr, "{}", t!("keys.reset.usage"));
            return 2;
        };

        if (self.euid)() != 0 {
            let _ = writeln!(stderr, "{}", t!("keys.reset.root"));
            return 1;
        }

        let line = match offered_key(engine, &offered) {
            Ok(line) => line,
            Err(error) => {
                let _ = writeln!(stderr, "{}", t!("keys.reset.unreadable", &offered, error.to_string()));
                return 1;
            }
        };

        let Ok(key) = keys::parse_public(&line) else {
            let _ = writeln!(stderr, "{}", t!("keys.reset.refused"));
            return 1;
        };

        if let Err(error) = self.reset(engine, &key) {
            let _ = writeln!(stderr, "{}", t!("keys.reset.failed", error.to_string()));
            return 1;
        }

        let _ = writeln!(stdout, "{}", t!("keys.reset.done", self.keys_path(), key.fingerprint()));
        let _ = writeln!(stdout, "{}", t!("keys.reset.next"));

        0
    }

    fn reset(&self, engine: &Engine, key: &Key) -> sys::Result<()> {
        let _held = sys::lock::hold(&self.keys_lock_path(), Duration::from_secs(5))?;

        let journal = pupitred_context(engine);
        let target = Target { path: self.keys_path(), owner: daemon::DEFAULT_KEYS_OWNER.to_string() };

        keys::reset(&journal, &target, &self.signers_path(), key, gocompat::time::now_local())?;

        journal.log(&format!("keys reset from the machine: {} is the only key of {} and the only signer", key.fingerprint(), target.path));

        Ok(())
    }

    pub(crate) fn keys_path(&self) -> String {
        self.path_from_env("PUPITRE_KEYS_PATH", keys::DEFAULT_PATH)
    }

    pub(crate) fn signers_path(&self) -> String {
        self.path_from_env("PUPITRE_SIGNERS_PATH", keys::DEFAULT_SIGNERS_PATH)
    }

    pub(crate) fn keys_lock_path(&self) -> String {
        self.path_from_env("PUPITRE_KEYS_LOCK_PATH", keys::DEFAULT_LOCK_PATH)
    }
}

fn reset_arguments(args: &[String]) -> Option<String> {
    if args.first().is_none_or(|verb| verb != "reset") {
        return None;
    }

    let mut offered = String::new();
    let mut rest = args[1..].iter();

    while let Some(arg) = rest.next() {
        if arg == "--key"
            && let Some(value) = rest.as_slice().first()
        {
            offered = value.clone();
            rest.next();
            continue;
        }

        offered = arg.strip_prefix("--key=")?.to_string();
    }

    (!offered.trim().is_empty()).then_some(offered)
}

fn offered_key(engine: &Engine, offered: &str) -> sys::Result<String> {
    let bare = offered.trim();

    if contract::KEY_APPROVAL_RULES.key_types.iter().any(|key_type| bare.starts_with(&format!("{key_type} "))) {
        return Ok(offered.to_string());
    }

    Ok(String::from_utf8_lossy(&engine.sys.read_file(offered)?).into_owned())
}
