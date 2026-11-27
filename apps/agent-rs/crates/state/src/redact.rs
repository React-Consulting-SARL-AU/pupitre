use std::sync::LazyLock;

use regex::Regex;

const REDACTED: &str = "[secret]";

static SECRET_WORD: LazyLock<Regex> = LazyLock::new(|| {
    gocompat::regex::must(r"(?i)(pass(word|wd)?|secret|token|api[-_]?key|access[-_]?key|private[-_]?key|(^|[-_])key$|auth|credentials?)")
});

static USERINFO: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"(://[^/:@\s]*:)[^@\s]+@"));

/// These take the password glued to -p: mysql -pS3cret.
const GLUED_PASSWORD: [&str; 6] = ["mysql", "mysqldump", "mysqladmin", "mariadb", "mariadb-dump", "mariadb-admin"];

/// Diagnostics travel to support, so the values of secret-looking arguments are dropped.
pub(crate) fn redact_command(line: &str) -> String {
    let mut words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
    if words.is_empty() {
        return line.to_string();
    }

    let glued = GLUED_PASSWORD.contains(&sys::path::base(&words[0]).as_str());
    let mut hide_next = false;

    for word in &mut words {
        if hide_next && !word.starts_with('-') {
            *word = REDACTED.to_string();
            hide_next = false;

            continue;
        }

        hide_next = false;
        let original = word.clone();
        *word = USERINFO.replace_all(&original, format!("${{1}}{REDACTED}@")).into_owned();

        match original.split_once('=') {
            Some((name, value)) if !value.is_empty() && SECRET_WORD.is_match(name) => *word = format!("{name}={REDACTED}"),
            _ if glued && original.len() > 2 && original.starts_with("-p") && !original.starts_with("--") => {
                *word = format!("-p{REDACTED}");
            }
            None if original == "-p"
                || original.eq_ignore_ascii_case("bearer")
                || (original.starts_with('-') && SECRET_WORD.is_match(&original)) =>
            {
                hide_next = true;
            }
            _ => {}
        }
    }

    words.join(" ")
}
