use std::path::PathBuf;

use crate::i18n::Locale;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Demo,
    Data(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub source: Option<Source>,
    pub gallery: bool,
    pub locale: Option<Locale>,
    pub ssh: Option<PathBuf>,
}

pub const USAGE: &str =
    "usage: pupitre [--demo | --data <folder>] [--locale fr|en] [--ssh <program>]
       pupitre --gallery

  (no flag)        this app's own folder; the system's link and `--background` are read by the app itself
  --demo           no server at all: recorded servers answer from inside the app
  --data <folder>  the Electron app's data folder, read only (or PUPITRE_DATA)
  --locale fr|en   the language of the screens (or PUPITRE_LOCALE, LANG)
  --ssh <program>  the ssh to launch, `ssh` by default (or PUPITRE_SSH)
  --gallery        every interface primitive in every state";

pub fn parse(arguments: &[String], env: impl Fn(&str) -> Option<String>) -> Result<Args, String> {
    let mut args = Args {
        source: env("PUPITRE_DATA").map(|folder| Source::Data(PathBuf::from(folder))),
        gallery: false,
        locale: env("PUPITRE_LOCALE").and_then(|tag| Locale::parse(&tag)),
        ssh: env("PUPITRE_SSH").map(PathBuf::from),
    };

    let mut words = arguments.iter();

    while let Some(word) = words.next() {
        let mut value = |flag: &str| {
            words
                .next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };

        match word.as_str() {
            "--demo" => args.source = Some(Source::Demo),
            "--gallery" => args.gallery = true,
            "--data" => args.source = Some(Source::Data(PathBuf::from(value("--data")?))),
            "--ssh" => args.ssh = Some(PathBuf::from(value("--ssh")?)),
            "--locale" => {
                let tag = value("--locale")?;

                args.locale =
                    Some(Locale::parse(&tag).ok_or_else(|| format!("unknown locale {tag}"))?);
            }
            "--background" => {}
            link if link.starts_with("pupitre://") => {}
            other => return Err(format!("unknown argument {other}")),
        }
    }

    Ok(args)
}

/// The reader's language when nothing names one: the shell's, then macOS's own list.
pub fn system_locale(env: impl Fn(&str) -> Option<String>) -> Locale {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| env(name))
        .find_map(|tag| Locale::parse(&tag))
        .or_else(apple_language)
        .unwrap_or(Locale::En)
}

fn apple_language() -> Option<Locale> {
    let output = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
        .ok()?;

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.trim().trim_matches(['"', ',', '(', ')']))
        .find(|line| !line.is_empty())
        .and_then(Locale::parse)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn the_demo_and_a_language_are_read_from_flags() {
        let args = parse(&words("--demo --locale fr"), |_| None);

        assert_eq!(
            args.map(|args| (args.source, args.locale)),
            Ok((Some(Source::Demo), Some(Locale::Fr)))
        );
    }

    #[test]
    fn a_flag_wins_over_the_environment() {
        let args = parse(&words("--data /tmp/flag"), |name| {
            (name == "PUPITRE_DATA").then(|| "/tmp/env".to_owned())
        });

        assert_eq!(
            args.map(|args| args.source),
            Ok(Some(Source::Data(PathBuf::from("/tmp/flag"))))
        );
    }

    #[test]
    fn an_unknown_word_is_named() {
        assert_eq!(
            parse(&words("--fast"), |_| None),
            Err("unknown argument --fast".to_owned())
        );
    }

    #[test]
    fn the_shell_language_is_read_first() {
        assert_eq!(
            system_locale(|name| (name == "LANG").then(|| "fr_FR.UTF-8".to_owned())),
            Locale::Fr
        );
    }
}
