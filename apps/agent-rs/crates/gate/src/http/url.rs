//! The parts of Go's net/url the gate leans on, so a path or a query keeps the exact form Go gives it.

const MAX_PARAMS: usize = 10000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Path,
    PathSegment,
    QueryComponent,
}

/// url.PathEscape.
pub(crate) fn path_escape(text: &str) -> String {
    escape(text, Mode::PathSegment)
}

/// r.URL.Path from the escaped path as sent; None where Go refuses the request.
pub(crate) fn unescape_path(raw: &str) -> Option<String> {
    unescape(raw, Mode::Path)
}

/// url.QueryUnescape.
pub(crate) fn query_unescape(raw: &str) -> Option<String> {
    unescape(raw, Mode::QueryComponent)
}

/// url.QueryEscape.
pub(crate) fn query_escape(text: &str) -> String {
    escape(text, Mode::QueryComponent)
}

/// URL.EscapedPath for a path parsed from a request: the path as sent unless it holds a byte Go would have escaped.
pub(crate) fn escaped_path(raw: &str) -> String {
    if valid_encoded(raw) {
        return raw.to_string();
    }

    escape(&unescape_path(raw).unwrap_or_default(), Mode::Path)
}

/// Whether url.Parse takes a reference that starts with a single slash: no control byte, and its path and fragment unescape.
pub(crate) fn valid_reference(reference: &str) -> bool {
    if reference.bytes().any(|byte| byte < 0x20 || byte == 0x7f) {
        return false;
    }

    let (rest, fragment) = reference.split_once('#').unwrap_or((reference, ""));
    let path = rest.split_once('?').map_or(rest, |(path, _)| path);

    unescape_path(path).is_some() && unescape_path(fragment).is_some()
}

/// url.ParseQuery, in the order sent: a pair holding ';' or a bad escape is skipped, and past the cap nothing is read.
pub(crate) fn parse_query(query: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    if over_cap(query) {
        return pairs;
    }

    for pair in query.split('&') {
        if pair.is_empty() || pair.contains(';') {
            continue;
        }

        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (Some(key), Some(value)) = (query_unescape(key), query_unescape(value)) else {
            continue;
        };

        pairs.push((key, value));
    }

    pairs
}

/// Go's defaultMaxParams, counted as it counts them: one more than the ampersands.
pub(crate) fn over_cap(query: &str) -> bool {
    query.matches('&').count() + 1 > MAX_PARAMS
}

/// url.Values.Encode: sorted by key, each key's values in the order they came.
pub(crate) fn encode_query(mut pairs: Vec<(String, String)>) -> String {
    pairs.sort_by(|a, b| a.0.cmp(&b.0));

    pairs.iter().map(|(key, value)| format!("{}={}", query_escape(key), query_escape(value))).collect::<Vec<_>>().join("&")
}

fn unescape(raw: &str, mode: Mode) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;

    while at < bytes.len() {
        match bytes[at] {
            b'%' => {
                if at + 2 >= bytes.len() {
                    return None;
                }

                let high = hex_value(bytes[at + 1])?;
                let low = hex_value(bytes[at + 2])?;
                out.push(high << 4 | low);
                at += 3;
            }
            b'+' if mode == Mode::QueryComponent => {
                out.push(b' ');
                at += 1;
            }
            byte => {
                out.push(byte);
                at += 1;
            }
        }
    }

    Some(String::from_utf8_lossy(&out).into_owned())
}

fn hex_value(byte: u8) -> Option<u8> {
    (byte as char).to_digit(16).map(|digit| digit as u8)
}

fn escape(text: &str, mode: Mode) -> String {
    let mut out = String::with_capacity(text.len());

    for byte in text.bytes() {
        if byte == b' ' && mode == Mode::QueryComponent {
            out.push('+');
        } else if should_escape(byte, mode) {
            out.push_str(&format!("%{byte:02X}"));
        } else {
            out.push(byte as char);
        }
    }

    out
}

fn should_escape(byte: u8, mode: Mode) -> bool {
    if byte.is_ascii_alphanumeric() {
        return false;
    }

    match byte {
        b'-' | b'_' | b'.' | b'~' => false,
        b'$' | b'&' | b'+' | b',' | b'/' | b':' | b';' | b'=' | b'?' | b'@' => match mode {
            Mode::Path => byte == b'?',
            Mode::PathSegment => matches!(byte, b'/' | b';' | b',' | b'?'),
            Mode::QueryComponent => true,
        },
        _ => true,
    }
}

fn valid_encoded(raw: &str) -> bool {
    raw.bytes().all(|byte| {
        matches!(byte, b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'=' | b':' | b'@' | b'[' | b']' | b'%')
            || !should_escape(byte, Mode::Path)
    })
}

#[cfg(test)]
mod tests;
