use std::io::{self, Write};

use serde::de::Deserialize;
use serde::{Serialize, Serializer};
use serde_json::ser::{CharEscape, Formatter};

pub use serde_json::value::RawValue;
pub use serde_json::{Map, Number, Value};

#[derive(Debug)]
pub enum DecodeError {
    Syntax(serde_json::Error),
    TrailingData,
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::Syntax(error) => error.fmt(f),
            DecodeError::TrailingData => f.write_str("trailing data"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// `json.Marshal`: HTML-escaped, compact, no trailing newline.
pub fn marshal<T: Serialize + ?Sized>(value: &T) -> Vec<u8> {
    encode(value, true)
}

pub fn marshal_string<T: Serialize + ?Sized>(value: &T) -> String {
    String::from_utf8(marshal(value)).unwrap_or_default()
}

/// `json.NewEncoder` with `SetEscapeHTML(false)`: what goes on the protocol's stdout, newline included.
pub fn line<T: Serialize + ?Sized>(value: &T) -> Vec<u8> {
    let mut bytes = encode(value, false);
    bytes.push(b'\n');

    bytes
}

/// `json.MarshalIndent(value, prefix, indent)`: Marshal, then Indent over the bytes, as Go does.
pub fn marshal_indent<T: Serialize + ?Sized>(value: &T, prefix: &str, indent: &str) -> Vec<u8> {
    reindent(&marshal(value), prefix.as_bytes(), indent.as_bytes())
}

/// A value already encoded as an Encoder without HTML escaping would encode it, to embed as is.
pub fn raw<T: Serialize + ?Sized>(value: &T) -> Box<RawValue> {
    let text = String::from_utf8(encode(value, false)).unwrap_or_else(|_| "null".into());

    RawValue::from_string(text).unwrap_or_else(|_| null())
}

pub fn null() -> Box<RawValue> {
    RawValue::from_string("null".into()).expect("null is JSON")
}

/// A Go `MarshalJSON` method: the type encodes itself through json.Marshal, HTML escaping included,
/// and the outer encoder copies those bytes whatever its own setting.
pub fn marshaler<S: Serializer>(
    serializer: S,
    encode_self: impl FnOnce(&mut Encoder<'_>) -> Result<(), serde_json::Error>,
) -> Result<S::Ok, S::Error> {
    let mut bytes = Vec::with_capacity(128);
    let mut encoder = serde_json::Serializer::with_formatter(&mut bytes, GoFormatter { escape_html: true });

    encode_self(&mut encoder).map_err(serde::ser::Error::custom)?;

    let text = String::from_utf8(bytes).map_err(serde::ser::Error::custom)?;
    let raw = RawValue::from_string(text).map_err(serde::ser::Error::custom)?;

    raw.serialize(serializer)
}

pub type Encoder<'a> = serde_json::Serializer<&'a mut Vec<u8>, GoFormatter>;

fn encode<T: Serialize + ?Sized>(value: &T, escape_html: bool) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(128);
    let mut serializer = serde_json::Serializer::with_formatter(&mut bytes, GoFormatter { escape_html });

    if value.serialize(&mut serializer).is_err() {
        bytes.clear();
        bytes.extend_from_slice(b"null");
    }

    bytes
}

/// json.Indent over compact JSON: empty arrays and objects stay closed, a colon gets one space.
fn reindent(compact: &[u8], prefix: &[u8], indent: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(compact.len() * 2);
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut opened = false;

    let newline = |out: &mut Vec<u8>, depth: usize| {
        out.push(b'\n');
        out.extend_from_slice(prefix);
        for _ in 0..depth {
            out.extend_from_slice(indent);
        }
    };

    for &byte in compact {
        if in_string {
            out.push(byte);

            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }

            continue;
        }

        if opened && byte != b']' && byte != b'}' {
            opened = false;
            depth += 1;
            newline(&mut out, depth);
        }

        match byte {
            b'"' => {
                in_string = true;
                out.push(byte);
            }
            b'[' | b'{' => {
                opened = true;
                out.push(byte);
            }
            b']' | b'}' => {
                if opened {
                    opened = false;
                } else {
                    depth = depth.saturating_sub(1);
                    newline(&mut out, depth);
                }

                out.push(byte);
            }
            b',' => {
                out.push(byte);
                newline(&mut out, depth);
            }
            b':' => out.extend_from_slice(b": "),
            other => out.push(other),
        }
    }

    out
}

pub fn to_value<T: Serialize + ?Sized>(value: &T) -> Value {
    decode(&marshal(value)).unwrap_or(Value::Null)
}

/// `contract.Decode`: one value, numbers kept as written, invalid UTF-8 replaced byte by byte.
pub fn decode(data: &[u8]) -> Result<Value, DecodeError> {
    let text = crate::utf8::lossy(data);
    let mut deserializer = serde_json::Deserializer::from_str(&text);

    let value = Value::deserialize(&mut deserializer).map_err(DecodeError::Syntax)?;

    if deserializer.end().is_err() {
        return Err(DecodeError::TrailingData);
    }

    Ok(value)
}

/// `omitempty`: Go leaves out a zero number, false, "", and an empty slice or map.
pub fn is_zero<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// `json.Unmarshal` into a typed value; unknown fields are ignored as Go ignores them.
pub fn unmarshal<'a, T: Deserialize<'a>>(data: &'a [u8]) -> Result<T, serde_json::Error> {
    serde_json::from_slice(data)
}

/// `deserialize_with` for a field `json.Unmarshal` leaves at its zero value on null, where serde would refuse null.
pub fn nullable<'de, D: serde::Deserializer<'de>, T: Deserialize<'de> + Default>(deserializer: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// What `json.Unmarshal` into `any` keeps of a value: every number is a float64, encoded back as one.
pub fn as_any(value: Value) -> Value {
    match value {
        Value::Number(number) => {
            let float = number.as_f64().and_then(|float| serde_json::from_str(&format_float(float, false)).ok());

            Value::Number(float.unwrap_or(number))
        }
        Value::Array(items) => Value::Array(items.into_iter().map(as_any).collect()),
        Value::Object(object) => Value::Object(object.into_iter().map(|(key, item)| (key, as_any(item))).collect()),
        other => other,
    }
}

pub struct GoFormatter {
    escape_html: bool,
}

impl Formatter for GoFormatter {
    fn write_f64<W: ?Sized + Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        writer.write_all(format_float(value, false).as_bytes())
    }

    fn write_f32<W: ?Sized + Write>(&mut self, writer: &mut W, value: f32) -> io::Result<()> {
        writer.write_all(format_float(f64::from(value), true).as_bytes())
    }

    fn write_string_fragment<W: ?Sized + Write>(&mut self, writer: &mut W, fragment: &str) -> io::Result<()> {
        let mut start = 0;

        for (index, character) in fragment.char_indices() {
            let escaped: &[u8] = match character {
                '<' if self.escape_html => b"\\u003c",
                '>' if self.escape_html => b"\\u003e",
                '&' if self.escape_html => b"\\u0026",
                '\u{2028}' => b"\\u2028",
                '\u{2029}' => b"\\u2029",
                _ => continue,
            };

            writer.write_all(&fragment.as_bytes()[start..index])?;
            writer.write_all(escaped)?;
            start = index + character.len_utf8();
        }

        writer.write_all(&fragment.as_bytes()[start..])
    }

    fn write_char_escape<W: ?Sized + Write>(&mut self, writer: &mut W, escape: CharEscape) -> io::Result<()> {
        let short: &[u8] = match escape {
            CharEscape::Quote => b"\\\"",
            CharEscape::ReverseSolidus => b"\\\\",
            CharEscape::Solidus => b"/",
            CharEscape::Backspace => b"\\b",
            CharEscape::FormFeed => b"\\f",
            CharEscape::LineFeed => b"\\n",
            CharEscape::CarriageReturn => b"\\r",
            CharEscape::Tab => b"\\t",
            CharEscape::AsciiControl(byte) => {
                const HEX: &[u8; 16] = b"0123456789abcdef";
                let bytes = [b'\\', b'u', b'0', b'0', HEX[(byte >> 4) as usize], HEX[(byte & 0xf) as usize]];

                return writer.write_all(&bytes);
            }
        };

        writer.write_all(short)
    }
}

/// strconv.FormatFloat(f, 'f' or 'e', -1, bits) as encoding/json chooses between them.
pub fn format_float(value: f64, single: bool) -> String {
    let magnitude = value.abs();
    let exponent = magnitude != 0.0 && !(1e-6..1e21).contains(&magnitude);

    if !exponent {
        if single {
            return format!("{}", value as f32);
        }

        return format!("{value}");
    }

    let text = if single { format!("{:e}", value as f32) } else { format!("{value:e}") };
    let (mantissa, power) = text.split_once('e').unwrap_or((&text, "0"));

    let (sign, digits) = match power.strip_prefix('-') {
        Some(digits) => ('-', digits),
        None => ('+', power),
    };

    if sign == '+' && digits.len() < 2 {
        return format!("{mantissa}e+0{digits}");
    }

    format!("{mantissa}e{sign}{digits}")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn strings_escape_as_go_does() {
        let text = "a\u{8}\u{c}\n\r\t\u{1}\u{7f}<>&\u{2028}\u{2029}é😀";
        let expected = "\"a\\b\\f\\n\\r\\t\\u0001\u{7f}\\u003c\\u003e\\u0026\\u2028\\u2029é😀\"";

        assert_eq!(String::from_utf8(marshal(text)).unwrap(), expected);
        assert_eq!(String::from_utf8(line("<&>\u{2028}")).unwrap(), "\"<&>\\u2028\"\n");
    }

    #[test]
    fn floats_format_as_go_does() {
        let values = [1.0, 0.5, 1e20, 1e21, 1e-6, 1e-7, 123456789.125, 3e-10, -2.5, 0.0];

        assert_eq!(
            String::from_utf8(marshal(&values)).unwrap(),
            "[1,0.5,100000000000000000000,1e+21,0.000001,1e-7,123456789.125,3e-10,-2.5,0]"
        );
    }

    #[test]
    fn maps_sort_their_keys_and_indent_like_marshal_indent() {
        let mut map = BTreeMap::new();
        map.insert("c", vec![1]);
        map.insert("a", vec![]);
        map.insert("b", vec![]);

        let nested = BTreeMap::from([("x", map.clone()), ("y", BTreeMap::new())]);

        assert_eq!(String::from_utf8(marshal(&map)).unwrap(), r#"{"a":[],"b":[],"c":[1]}"#);
        assert_eq!(String::from_utf8(marshal_indent(&map, "", "  ")).unwrap(), "{\n  \"a\": [],\n  \"b\": [],\n  \"c\": [\n    1\n  ]\n}");
        assert_eq!(
            String::from_utf8(marshal_indent(&nested, "", "\t")).unwrap(),
            "{\n\t\"x\": {\n\t\t\"a\": [],\n\t\t\"b\": [],\n\t\t\"c\": [\n\t\t\t1\n\t\t]\n\t},\n\t\"y\": {}\n}"
        );
        assert_eq!(String::from_utf8(marshal_indent("a:{,}\\\"", "", "  ")).unwrap(), "\"a:{,}\\\\\\\"\"");
    }

    #[test]
    fn a_marshaler_keeps_its_html_escaping_inside_an_unescaped_line() {
        struct Escaped;

        impl Serialize for Escaped {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                marshaler(serializer, |encoder| "a<b".serialize(encoder))
            }
        }

        let line = String::from_utf8(line(&BTreeMap::from([("m", Escaped)]))).unwrap();

        assert_eq!(line, "{\"m\":\"a\\u003cb\"}\n");
        assert_eq!(raw(&"x<y").get(), "\"x<y\"");
    }

    #[test]
    fn as_any_turns_every_number_into_a_float64() {
        let value = decode(br#"{"port":8080.0,"big":1e21,"list":[1.50,"2.0"],"flag":true}"#).unwrap();

        assert_eq!(String::from_utf8(marshal(&as_any(value))).unwrap(), r#"{"big":1e+21,"flag":true,"list":[1.5,"2.0"],"port":8080}"#);
    }

    #[test]
    fn decode_keeps_numbers_as_written_and_refuses_trailing_data() {
        let value = decode(br#"{"id":1.50,"n":9007199254740993}"#).unwrap();

        assert_eq!(String::from_utf8(marshal(&value)).unwrap(), r#"{"id":1.50,"n":9007199254740993}"#);
        assert!(matches!(decode(b"{} {}"), Err(DecodeError::TrailingData)));
        assert!(decode(b"{}  \n").is_ok());
    }
}
