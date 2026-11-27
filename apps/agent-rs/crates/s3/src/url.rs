/// What net/url's Parse keeps of an endpoint: the scheme lowered, the host with its port, the path unescaped.
pub(crate) struct Endpoint {
    pub(crate) scheme: String,
    pub(crate) host: String,
    pub(crate) path: String,
}

impl Endpoint {
    pub(crate) fn parse(raw: &str) -> Option<Endpoint> {
        let (scheme, rest) = raw.split_once("://")?;

        if scheme.is_empty() || !scheme.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')) {
            return None;
        }

        let rest = rest.split(['?', '#']).next().unwrap_or_default();
        let (authority, path) = rest.find('/').map_or((rest, ""), |at| rest.split_at(at));
        let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);

        Some(Endpoint { scheme: scheme.to_ascii_lowercase(), host: host.to_string(), path: unescape(path, false)? })
    }
}

/// url.PathUnescape, or url.QueryUnescape when `plus` turns '+' into a space; a broken escape is refused.
pub(crate) fn unescape(text: &str, plus: bool) -> Option<String> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;

    while at < bytes.len() {
        match bytes[at] {
            b'%' => {
                let high = (*bytes.get(at + 1)? as char).to_digit(16)?;
                let low = (*bytes.get(at + 2)? as char).to_digit(16)?;

                decoded.push((high * 16 + low) as u8);
                at += 3;
            }
            b'+' if plus => {
                decoded.push(b' ');
                at += 1;
            }
            byte => {
                decoded.push(byte);
                at += 1;
            }
        }
    }

    String::from_utf8(decoded).ok()
}
