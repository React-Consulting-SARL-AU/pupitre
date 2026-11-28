//! mime.ParseMediaType for the two places the gate reads one: a form's Content-Type and a part's Content-Disposition.

use std::collections::BTreeMap;

pub(crate) struct MediaType {
    pub(crate) kind: String,
    /// None for a malformed parameter list, where Go still names the type beside its error.
    pub(crate) params: Option<BTreeMap<String, String>>,
}

/// None where Go names no type at all: a malformed type, or a parameter given twice.
pub(crate) fn parse_media_type(value: &str) -> Option<MediaType> {
    let (base, _) = value.split_once(';').unwrap_or((value, ""));
    let kind = base.to_lowercase().trim().to_string();
    if !valid_kind(&kind) {
        return None;
    }

    let mut params = BTreeMap::new();
    let mut rest = &value[base.len()..];

    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }

        let Some((key, value, after)) = parameter(rest) else {
            if rest.trim() == ";" {
                break;
            }

            return Some(MediaType { kind, params: None });
        };

        if params.insert(key, value).is_some() {
            return None;
        }

        rest = after;
    }

    Some(MediaType { kind, params: Some(params) })
}

/// checkMediaTypeDisposition: a token, optionally "/" and a second token.
fn valid_kind(kind: &str) -> bool {
    let (major, minor) = match kind.split_once('/') {
        Some((major, minor)) => (major, Some(minor)),
        None => (kind, None),
    };

    !major.is_empty() && major.bytes().all(token_byte) && minor.is_none_or(|minor| !minor.is_empty() && minor.bytes().all(token_byte))
}

fn parameter(text: &str) -> Option<(String, String, &str)> {
    let rest = text.trim_start().strip_prefix(';')?.trim_start();
    let (key, rest) = token(rest);
    if key.is_empty() {
        return None;
    }

    let rest = rest.trim_start().strip_prefix('=')?.trim_start();
    let (value, after) = parameter_value(rest)?;

    Some((key.to_lowercase(), value, after))
}

fn parameter_value(text: &str) -> Option<(String, &str)> {
    let Some(quoted) = text.strip_prefix('"') else {
        let (value, rest) = token(text);
        return (!value.is_empty()).then(|| (value.to_string(), rest));
    };

    let bytes = quoted.as_bytes();
    let mut value = Vec::new();
    let mut at = 0;

    while at < bytes.len() {
        match bytes[at] {
            b'"' => return Some((String::from_utf8_lossy(&value).into_owned(), &quoted[at + 1..])),
            b'\\' if at + 1 < bytes.len() && special(bytes[at + 1]) => {
                value.push(bytes[at + 1]);
                at += 2;
                continue;
            }
            b'\r' | b'\n' => return None,
            byte => value.push(byte),
        }

        at += 1;
    }

    None
}

fn token(text: &str) -> (&str, &str) {
    let end = text.bytes().position(|byte| !token_byte(byte)).unwrap_or(text.len());

    text.split_at(end)
}

fn token_byte(byte: u8) -> bool {
    byte.is_ascii_graphic() && !special(byte)
}

fn special(byte: u8) -> bool {
    b"()<>@,;:\\\"/[]?=".contains(&byte)
}
