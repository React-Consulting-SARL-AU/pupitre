use crate::json::format_float;

/// A value handed to `sprintf`, typed the way Go's fmt sees its operand.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    Str(String),
    Int(i64),
    Uint(u64),
    Float(f64),
    Bool(bool),
    Strs(Vec<String>),
}

impl Arg {
    fn type_name(&self) -> &'static str {
        match self {
            Arg::Str(_) => "string",
            Arg::Int(_) => "int",
            Arg::Uint(_) => "uint",
            Arg::Float(_) => "float64",
            Arg::Bool(_) => "bool",
            Arg::Strs(_) => "[]string",
        }
    }

    fn plain(&self) -> String {
        match self {
            Arg::Str(text) => text.clone(),
            Arg::Int(number) => number.to_string(),
            Arg::Uint(number) => number.to_string(),
            Arg::Float(number) => format_g(*number),
            Arg::Bool(flag) => flag.to_string(),
            Arg::Strs(items) => format!("[{}]", items.join(" ")),
        }
    }
}

macro_rules! from_signed {
    ($($kind:ty),*) => {
        $(impl From<$kind> for Arg {
            fn from(value: $kind) -> Self {
                Arg::Int(i64::from(value))
            }
        })*
    };
}

macro_rules! from_unsigned {
    ($($kind:ty),*) => {
        $(impl From<$kind> for Arg {
            fn from(value: $kind) -> Self {
                Arg::Uint(u64::from(value))
            }
        })*
    };
}

from_signed!(i8, i16, i32, i64);
from_unsigned!(u8, u16, u32, u64);

impl From<isize> for Arg {
    fn from(value: isize) -> Self {
        Arg::Int(value as i64)
    }
}

impl From<usize> for Arg {
    fn from(value: usize) -> Self {
        Arg::Int(value as i64)
    }
}

impl From<f64> for Arg {
    fn from(value: f64) -> Self {
        Arg::Float(value)
    }
}

impl From<bool> for Arg {
    fn from(value: bool) -> Self {
        Arg::Bool(value)
    }
}

impl From<&str> for Arg {
    fn from(value: &str) -> Self {
        Arg::Str(value.to_string())
    }
}

impl From<String> for Arg {
    fn from(value: String) -> Self {
        Arg::Str(value)
    }
}

impl From<&String> for Arg {
    fn from(value: &String) -> Self {
        Arg::Str(value.clone())
    }
}

impl From<Vec<String>> for Arg {
    fn from(value: Vec<String>) -> Self {
        Arg::Strs(value)
    }
}

impl From<&[String]> for Arg {
    fn from(value: &[String]) -> Self {
        Arg::Strs(value.to_vec())
    }
}

#[derive(Default)]
struct Spec {
    minus: bool,
    zero: bool,
    plus: bool,
    width: Option<usize>,
    precision: Option<usize>,
}

/// `fmt.Sprintf` for the verbs the agent uses: %s %v %d %q %o %x %f %t %%, flags, width, precision and `[n]` indexes.
pub fn sprintf(format: &str, args: &[Arg]) -> String {
    let mut out = String::with_capacity(format.len() + 16);
    let mut chars = format.chars().peekable();
    let mut cursor = Cursor::default();

    while let Some(character) = chars.next() {
        if character != '%' {
            out.push(character);
            continue;
        }

        let mut spec = Spec::default();
        cursor.good = true;

        while let Some(&flag) = chars.peek() {
            match flag {
                '-' => spec.minus = true,
                '0' => spec.zero = true,
                '+' => spec.plus = true,
                ' ' | '#' => {}
                _ => break,
            }
            chars.next();
        }

        let indexed = cursor.explicit_index(&mut chars, args.len());

        spec.width = digits(&mut chars);

        if chars.peek() == Some(&'.') {
            chars.next();
            spec.precision = Some(digits(&mut chars).unwrap_or(0));
        }

        if !indexed {
            cursor.explicit_index(&mut chars, args.len());
        }

        let Some(verb) = chars.next() else {
            out.push_str("%!(NOVERB)");
            break;
        };

        if verb == '%' {
            out.push('%');
            continue;
        }

        if !cursor.good {
            out.push_str(&format!("%!{verb}(BADINDEX)"));
            continue;
        }

        let Some(arg) = args.get(cursor.next) else {
            out.push_str(&format!("%!{verb}(MISSING)"));
            continue;
        };
        cursor.next += 1;

        let text = render(verb, arg, &spec);
        out.push_str(&pad(text, &spec, arg));
    }

    if !cursor.reordered && cursor.next < args.len() {
        let extra: Vec<String> = args[cursor.next..].iter().map(|arg| format!("{}={}", arg.type_name(), arg.plain())).collect();
        out.push_str(&format!("%!(EXTRA {})", extra.join(", ")));
    }

    out
}

#[derive(Default)]
struct Cursor {
    next: usize,
    reordered: bool,
    good: bool,
}

impl Cursor {
    /// `%[n]verb` takes the nth operand, and the verbs after it carry on from there, as fmt's argNumber does.
    fn explicit_index(&mut self, chars: &mut std::iter::Peekable<std::str::Chars<'_>>, arity: usize) -> bool {
        if chars.peek() != Some(&'[') {
            return false;
        }

        self.reordered = true;

        let mut probe = chars.clone();
        probe.next();

        let mut inside = String::new();
        let closed = probe.clone().count() >= 2
            && loop {
                match probe.next() {
                    Some(']') => break true,
                    Some(character) => inside.push(character),
                    None => break false,
                }
            };

        if !closed {
            chars.next();
            self.good = false;
            return false;
        }

        *chars = probe;

        let digits_only = inside.bytes().all(|byte| byte.is_ascii_digit());
        let number = if digits_only { inside.parse::<usize>().ok() } else { None };

        let Some(number) = number else {
            self.good = false;
            return false;
        };

        if number == 0 || number > arity {
            self.good = false;
            return true;
        }

        self.next = number - 1;

        true
    }
}

fn digits(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<usize> {
    let mut value: Option<usize> = None;

    while let Some(digit) = chars.peek().and_then(|c| c.to_digit(10)) {
        value = Some(value.unwrap_or(0) * 10 + digit as usize);
        chars.next();
    }

    value
}

fn render(verb: char, arg: &Arg, spec: &Spec) -> String {
    match (verb, arg) {
        ('s' | 'v', Arg::Str(text)) => truncate(text, spec.precision),
        ('q', Arg::Str(text)) => quote(text),
        ('x', Arg::Str(text)) => text.bytes().map(|byte| format!("{byte:02x}")).collect(),
        ('d' | 'v', Arg::Int(number)) => signed(*number, spec.plus),
        ('d' | 'v', Arg::Uint(number)) => number.to_string(),
        ('o', Arg::Int(number)) => format!("{number:o}"),
        ('o', Arg::Uint(number)) => format!("{number:o}"),
        ('x', Arg::Int(number)) => format!("{number:x}"),
        ('x', Arg::Uint(number)) => format!("{number:x}"),
        ('f' | 'F', Arg::Float(number)) => format!("{:.*}", spec.precision.unwrap_or(6), number),
        ('v' | 'g', Arg::Float(number)) => match spec.precision {
            Some(precision) => format!("{:.*}", precision, number),
            None => format_g(*number),
        },
        ('v' | 't', Arg::Bool(flag)) => flag.to_string(),
        ('v' | 's', Arg::Strs(items)) => format!("[{}]", items.join(" ")),
        ('q', Arg::Strs(items)) => format!("[{}]", items.iter().map(|item| quote(item)).collect::<Vec<_>>().join(" ")),
        _ => format!("%!{verb}({}={})", arg.type_name(), arg.plain()),
    }
}

fn signed(number: i64, plus: bool) -> String {
    if plus && number >= 0 {
        return format!("+{number}");
    }

    number.to_string()
}

fn truncate(text: &str, precision: Option<usize>) -> String {
    match precision {
        Some(limit) => text.chars().take(limit).collect(),
        None => text.to_string(),
    }
}

fn pad(text: String, spec: &Spec, arg: &Arg) -> String {
    let Some(width) = spec.width else {
        return text;
    };

    let length = text.chars().count();
    if length >= width {
        return text;
    }

    let fill = width - length;

    if spec.minus {
        return format!("{text}{}", " ".repeat(fill));
    }

    let numeric = matches!(arg, Arg::Int(_) | Arg::Uint(_) | Arg::Float(_));
    if spec.zero && numeric {
        let (sign, body) = match text.strip_prefix('-') {
            Some(body) => ("-", body),
            None => ("", text.as_str()),
        };

        return format!("{sign}{}{body}", "0".repeat(fill));
    }

    format!("{}{text}", " ".repeat(fill))
}

/// %v of a float64: the shortest form, switching to an exponent below 1e-4 or from 1e21.
fn format_g(value: f64) -> String {
    let magnitude = value.abs();

    if magnitude != 0.0 && !(1e-4..1e21).contains(&magnitude) {
        return format_float(value, false);
    }

    format!("{value}")
}

/// strconv.Quote: printable runes as they are, the rest escaped.
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');

    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{7}' => out.push_str("\\a"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{b}' => out.push_str("\\v"),
            '\u{FFFD}' => out.push_str("\\ufffd"),
            c if printable(c) => out.push(c),
            c if (c as u32) < 0x80 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push_str(&format!("\\U{:08x}", c as u32)),
        }
    }

    out.push('"');

    out
}

/// unicode.IsPrint without its tables: controls, format characters and every space but U+0020 are not printable.
fn printable(character: char) -> bool {
    if character == ' ' {
        return true;
    }

    if character.is_control() || character.is_whitespace() {
        return false;
    }

    !matches!(
        character,
        '\u{AD}'
            | '\u{600}'..='\u{605}'
            | '\u{61C}'
            | '\u{6DD}'
            | '\u{70F}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E000}'..='\u{F8FF}'
            | '\u{F0000}'..='\u{10FFFF}'
    )
}

#[macro_export]
macro_rules! sprintf {
    ($format:expr $(, $arg:expr)* $(,)?) => {
        $crate::fmt::sprintf($format, &[$($crate::fmt::Arg::from($arg)),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbs_render_as_go_renders_them() {
        assert_eq!(sprintf!("%s and %d", "a", 5), "a and 5");
        assert_eq!(sprintf!("%.2f|%.0f|%.0f|%.1f", 2.345, 2.5, 3.5, 0.25), "2.35|2|4|0.2");
        assert_eq!(sprintf!("%o", 0o755u32), "755");
        assert_eq!(sprintf!("%v", vec!["a".to_string(), "b".to_string()]), "[a b]");
        assert_eq!(sprintf!("%v %v", 1.5, true), "1.5 true");
        assert_eq!(sprintf!("%5d|%-4s|%03d", 42, "ab", 7), "   42|ab  |007");
        assert_eq!(sprintf!("100%%"), "100%");
    }

    #[test]
    fn explicit_indexes_point_at_an_operand() {
        assert_eq!(sprintf!("%s to %s (\"%[1]s\", %[2]s)", "7.0", "8.0"), "7.0 to 8.0 (\"7.0\", 8.0)");
        assert_eq!(sprintf!("%[2]s %s", "a", "b", "c"), "b c");
        assert_eq!(sprintf!("%[2]s", "a", "b"), "b");
        assert_eq!(sprintf!("%[3]s|%[0]d|%[x]s", "a"), "%!s(BADINDEX)|%!d(BADINDEX)|%!s(BADINDEX)");
        assert_eq!(sprintf!("%[1s", "a"), "%!s(BADINDEX)");
    }

    #[test]
    fn mistakes_render_as_go_renders_them() {
        assert_eq!(sprintf!("%d|%s", "x", 5), "%!d(string=x)|%!s(int=5)");
        assert_eq!(sprintf!("%s %s", "a"), "a %!s(MISSING)");
        assert_eq!(sprintf!("%s", "a", 3, "b"), "a%!(EXTRA int=3, string=b)");
    }

    #[test]
    fn quote_escapes_what_strconv_quote_escapes() {
        assert_eq!(quote("a\"b\u{0}é\u{a0}\u{200b}😀"), "\"a\\\"b\\x00é\\u00a0\\u200b😀\"");
    }
}
