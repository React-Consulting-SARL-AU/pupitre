/// What encoding/json's checkValid says of malformed input, word for word: the text reaches the user in a refusal.
pub fn syntax_error(data: &[u8]) -> Option<String> {
    let mut scanner = Scanner::default();

    for &byte in data {
        if let Err(context) = scanner.step(byte) {
            return Some(format!("invalid character {} {context}", quote_char(byte)));
        }
    }

    if scanner.ended || scanner.step(b' ').is_ok() && scanner.ended {
        return None;
    }

    Some("unexpected end of JSON input".to_string())
}

/// What the encoder does to a json.RawMessage it embeds: insignificant space gone, <, > and & escaped.
pub fn compact(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_string = false;
    let mut escaped = false;

    for character in raw.chars() {
        if !in_string {
            if !matches!(character, ' ' | '\t' | '\r' | '\n') {
                in_string = character == '"';
                out.push(character);
            }

            continue;
        }

        match character {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            other => {
                out.push(other);

                if escaped {
                    escaped = false;
                } else if other == '\\' {
                    escaped = true;
                } else if other == '"' {
                    in_string = false;
                }
            }
        }
    }

    out
}

fn quote_char(byte: u8) -> String {
    match byte {
        b'\'' => r"'\''".to_string(),
        b'"' => "'\"'".to_string(),
        other => {
            let quoted = gocompat::fmt::quote(&char::from(other).to_string());

            format!("'{}'", &quoted[1..quoted.len() - 1])
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Parse {
    ObjectKey,
    ObjectValue,
    ArrayValue,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    BeginValue,
    BeginValueOrEmpty,
    BeginStringOrEmpty,
    BeginString,
    EndValue,
    EndTop,
    InString,
    InStringEsc,
    InStringEscU(u8),
    Neg,
    One,
    Zero,
    Dot,
    Dot0,
    E,
    ESign,
    E0,
    Literal(&'static [u8], usize),
}

const MAX_DEPTH: usize = 10000;

#[derive(Default)]
struct Scanner {
    state: State,
    stack: Vec<Parse>,
    ended: bool,
}

fn space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

impl Scanner {
    fn step(&mut self, byte: u8) -> Result<(), String> {
        match self.state {
            State::BeginValueOrEmpty if space(byte) => Ok(()),
            State::BeginValueOrEmpty if byte == b']' => self.end_value(byte),
            State::BeginValueOrEmpty => self.begin_value(byte),
            State::BeginValue => self.begin_value(byte),
            State::BeginStringOrEmpty if space(byte) => Ok(()),
            State::BeginStringOrEmpty if byte == b'}' => {
                if let Some(top) = self.stack.last_mut() {
                    *top = Parse::ObjectValue;
                }

                self.end_value(byte)
            }
            State::BeginStringOrEmpty | State::BeginString => self.begin_string(byte),
            State::EndValue => self.end_value(byte),
            State::EndTop => {
                if space(byte) {
                    return Ok(());
                }

                Err("after top-level value".into())
            }
            State::InString => {
                match byte {
                    b'"' => self.state = State::EndValue,
                    b'\\' => self.state = State::InStringEsc,
                    byte if byte < 0x20 => return Err("in string literal".into()),
                    _ => {}
                }

                Ok(())
            }
            State::InStringEsc => match byte {
                b'b' | b'f' | b'n' | b'r' | b't' | b'\\' | b'/' | b'"' => {
                    self.state = State::InString;
                    Ok(())
                }
                b'u' => {
                    self.state = State::InStringEscU(0);
                    Ok(())
                }
                _ => Err("in string escape code".into()),
            },
            State::InStringEscU(read) => {
                if !byte.is_ascii_hexdigit() {
                    return Err("in \\u hexadecimal character escape".into());
                }

                self.state = if read == 3 { State::InString } else { State::InStringEscU(read + 1) };

                Ok(())
            }
            State::Neg => match byte {
                b'0' => {
                    self.state = State::Zero;
                    Ok(())
                }
                b'1'..=b'9' => {
                    self.state = State::One;
                    Ok(())
                }
                _ => Err("in numeric literal".into()),
            },
            State::One if byte.is_ascii_digit() => Ok(()),
            State::One | State::Zero => match byte {
                b'.' => {
                    self.state = State::Dot;
                    Ok(())
                }
                b'e' | b'E' => {
                    self.state = State::E;
                    Ok(())
                }
                _ => self.end_value(byte),
            },
            State::Dot => {
                if !byte.is_ascii_digit() {
                    return Err("after decimal point in numeric literal".into());
                }

                self.state = State::Dot0;

                Ok(())
            }
            State::Dot0 => match byte {
                byte if byte.is_ascii_digit() => Ok(()),
                b'e' | b'E' => {
                    self.state = State::E;
                    Ok(())
                }
                _ => self.end_value(byte),
            },
            State::E if byte == b'+' || byte == b'-' => {
                self.state = State::ESign;
                Ok(())
            }
            State::E | State::ESign => {
                if !byte.is_ascii_digit() {
                    return Err("in exponent of numeric literal".into());
                }

                self.state = State::E0;

                Ok(())
            }
            State::E0 if byte.is_ascii_digit() => Ok(()),
            State::E0 => self.end_value(byte),
            State::Literal(word, at) => {
                if byte != word[at] {
                    return Err(format!("in literal {} (expecting {})", String::from_utf8_lossy(word), quote_char(word[at])));
                }

                self.state = if at + 1 == word.len() { State::EndValue } else { State::Literal(word, at + 1) };

                Ok(())
            }
        }
    }

    fn begin_value(&mut self, byte: u8) -> Result<(), String> {
        self.state = match byte {
            byte if space(byte) => return Ok(()),
            b'{' => {
                self.push(Parse::ObjectKey)?;
                State::BeginStringOrEmpty
            }
            b'[' => {
                self.push(Parse::ArrayValue)?;
                State::BeginValueOrEmpty
            }
            b'"' => State::InString,
            b'-' => State::Neg,
            b'0' => State::Zero,
            b'1'..=b'9' => State::One,
            b't' => State::Literal(b"true", 1),
            b'f' => State::Literal(b"false", 1),
            b'n' => State::Literal(b"null", 1),
            _ => return Err("looking for beginning of value".into()),
        };

        Ok(())
    }

    fn begin_string(&mut self, byte: u8) -> Result<(), String> {
        if space(byte) {
            return Ok(());
        }

        if byte != b'"' {
            return Err("looking for beginning of object key string".into());
        }

        self.state = State::InString;

        Ok(())
    }

    fn push(&mut self, parse: Parse) -> Result<(), String> {
        if self.stack.len() >= MAX_DEPTH {
            return Err("exceeded max depth".into());
        }

        self.stack.push(parse);

        Ok(())
    }

    fn end_value(&mut self, byte: u8) -> Result<(), String> {
        let Some(&top) = self.stack.last() else {
            self.state = State::EndTop;
            self.ended = true;

            return if space(byte) { Ok(()) } else { Err("after top-level value".into()) };
        };

        if space(byte) {
            self.state = State::EndValue;

            return Ok(());
        }

        match (top, byte) {
            (Parse::ObjectKey, b':') => {
                self.stack.pop();
                self.stack.push(Parse::ObjectValue);
                self.state = State::BeginValue;
            }
            (Parse::ObjectKey, _) => return Err("after object key".into()),
            (Parse::ObjectValue, b',') => {
                self.stack.pop();
                self.stack.push(Parse::ObjectKey);
                self.state = State::BeginString;
            }
            (Parse::ObjectValue, b'}') | (Parse::ArrayValue, b']') => {
                self.stack.pop();

                return self.close();
            }
            (Parse::ObjectValue, _) => return Err("after object key:value pair".into()),
            (Parse::ArrayValue, b',') => self.state = State::BeginValue,
            (Parse::ArrayValue, _) => return Err("after array element".into()),
        }

        Ok(())
    }

    fn close(&mut self) -> Result<(), String> {
        if self.stack.is_empty() {
            self.state = State::EndTop;
            self.ended = true;
        } else {
            self.state = State::EndValue;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_input_is_described_as_encoding_json_describes_it() {
        for (input, want) in [
            ("{\"projects\": [ oops\n", Some("invalid character 'o' looking for beginning of value")),
            ("", Some("unexpected end of JSON input")),
            ("  ", Some("unexpected end of JSON input")),
            ("{\"projects\": [", Some("unexpected end of JSON input")),
            ("{} x", Some("invalid character 'x' after top-level value")),
            ("{\"a\" 1}", Some("invalid character '1' after object key")),
            ("{\"a\":1 \"b\"}", Some("invalid character '\"' after object key:value pair")),
            ("[1 2]", Some("invalid character '2' after array element")),
            ("{1:2}", Some("invalid character '1' looking for beginning of object key string")),
            ("[tru]", Some("invalid character ']' in literal true (expecting 'e')")),
            ("[nul,", Some("invalid character ',' in literal null (expecting 'l')")),
            ("[-a]", Some("invalid character 'a' in numeric literal")),
            ("[1.]", Some("invalid character ']' after decimal point in numeric literal")),
            ("[1e]", Some("invalid character ']' in exponent of numeric literal")),
            ("[\"\\x\"]", Some("invalid character 'x' in string escape code")),
            ("[\"\\u12g4\"]", Some("invalid character 'g' in \\u hexadecimal character escape")),
            ("[\"a\tb\"]", Some("invalid character '\\t' in string literal")),
            ("['a']", Some(r"invalid character '\'' looking for beginning of value")),
            ("[\u{e9}]", Some("invalid character 'Ã' looking for beginning of value")),
            ("12", None),
            ("-0.5e+3 ", None),
            ("{\"projects\": [{\"a\": [true, false, null, \"\\u00e9\"]}], \"b\": {}}", None),
            ("[]", None),
        ] {
            assert_eq!(syntax_error(input.as_bytes()).as_deref(), want, "{input:?}");
        }
    }

    #[test]
    fn a_raw_row_is_compacted_with_its_markup_escaped() {
        assert_eq!(
            compact("{ \"name\": \"a <b> & c\",\n  \"quote\": \"\\\" x\", \"list\": [ 1, 2 ] }"),
            r#"{"name":"a \u003cb\u003e \u0026 c","quote":"\" x","list":[1,2]}"#
        );
    }
}
