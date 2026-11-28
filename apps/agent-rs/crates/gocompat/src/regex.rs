use regex::Regex;

/// Compiles an RE2 pattern the way Go's regexp reads it: `\d`, `\w`, `\s` and `\b` stay ASCII, where Rust's are Unicode.
pub fn compile(pattern: &str) -> Result<Regex, regex::Error> {
    Regex::new(&translate(pattern))
}

/// `regexp.MustCompile` for patterns written in the source.
pub fn must(pattern: &str) -> Regex {
    match compile(pattern) {
        Ok(compiled) => compiled,
        Err(error) => panic!("regexp: {pattern}: {error}"),
    }
}

fn translate(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len() + 16);
    let mut chars = pattern.chars();
    let mut in_class = false;

    while let Some(character) = chars.next() {
        match character {
            '\\' => {
                let Some(escaped) = chars.next() else {
                    out.push('\\');
                    break;
                };

                out.push_str(&escape(escaped, in_class));
            }
            '[' if !in_class => {
                in_class = true;
                out.push('[');

                let mut lookahead = chars.clone();
                if lookahead.next() == Some('^') {
                    out.push('^');
                    chars.next();
                    lookahead = chars.clone();
                }

                if lookahead.next() == Some(']') {
                    out.push_str("\\]");
                    chars.next();
                }
            }
            '[' if in_class => {
                let mut lookahead = chars.clone();
                if lookahead.next() == Some(':') {
                    out.push('[');
                } else {
                    out.push_str("\\[");
                }
            }
            ']' if in_class => {
                in_class = false;
                out.push(']');
            }
            other => out.push(other),
        }
    }

    out
}

fn escape(escaped: char, in_class: bool) -> String {
    let ascii = match (escaped, in_class) {
        ('d', true) => "0-9",
        ('w', true) => "0-9A-Za-z_",
        ('s', true) => "\\t\\n\\f\\r ",
        ('d' | 'D' | 'w' | 'W' | 'b' | 'B', false) => return format!("(?-u:\\{escaped})"),
        ('s', false) => "[\\t\\n\\f\\r ]",
        ('S', false) => "[^\\t\\n\\f\\r ]",
        _ => return format!("\\{escaped}"),
    };

    ascii.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_stay_ascii_as_in_go() {
        assert!(!must(r"^\d+$").is_match("٣"));
        assert!(must(r"^\d+$").is_match("42"));
        assert!(must(r"^[\d.]+$").is_match("1.2"));
        assert!(!must(r"^\w+$").is_match("é"));
        assert!(!must(r"^\s$").is_match("\u{a0}"));
        assert!(must(r"^[^\]]+$").is_match("ab"));
        assert!(must(r"^[[:alpha:]]+$").is_match("ab"));
    }
}
