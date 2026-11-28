/// The parts of an absolute URL the client reads, split as url.Parse splits them.
pub(crate) struct Address<'a> {
    pub(crate) scheme: String,
    /// Host and port, without the user information.
    pub(crate) host: &'a str,
}

pub(crate) fn parse(url: &str) -> Option<Address<'_>> {
    let (scheme, rest) = url.split_once("://")?;

    let valid_scheme = scheme.chars().next().is_some_and(|first| first.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !valid_scheme {
        return None;
    }

    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);

    if host.is_empty() {
        return None;
    }

    Some(Address { scheme: scheme.to_lowercase(), host })
}

impl Address<'_> {
    /// url.URL.Hostname: the host without its port or IPv6 brackets.
    pub(crate) fn hostname(&self) -> &str {
        if let Some(bracketed) = self.host.strip_prefix('[') {
            return bracketed.split(']').next().unwrap_or_default();
        }

        match self.host.rsplit_once(':') {
            Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) => name,
            _ => self.host,
        }
    }

    pub(crate) fn port(&self) -> &str {
        match self.host.rsplit_once(':') {
            Some((_, port)) if port.chars().all(|c| c.is_ascii_digit()) => port,
            _ => "",
        }
    }
}

/// url.PathEscape: one path segment, `/ ; , ?` escaped with everything outside the unreserved set but `$ & + : = @`.
pub(crate) fn path_escape(segment: &str) -> String {
    let mut escaped = String::with_capacity(segment.len());

    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~$&+:=@".contains(&byte) {
            escaped.push(byte as char);
        } else {
            escaped.push_str(&format!("%{byte:02X}"));
        }
    }

    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_splits_as_url_parse_splits_it() {
        let address = parse("HTTP://user:pw@127.0.0.1:8787/api/v1").unwrap();
        assert_eq!(
            (address.scheme.as_str(), address.host, address.hostname(), address.port()),
            ("http", "127.0.0.1:8787", "127.0.0.1", "8787")
        );

        let bracketed = parse("https://[::1]:443/x").unwrap();
        assert_eq!((bracketed.hostname(), bracketed.port()), ("::1", "443"));

        assert!(parse("not an address").is_none() && parse("https:///path").is_none());
    }

    #[test]
    fn a_version_is_escaped_as_one_path_segment() {
        assert_eq!(path_escape("1.2.3"), "1.2.3");
        assert_eq!(path_escape("1.2.3-rc.1+build"), "1.2.3-rc.1+build");
        assert_eq!(path_escape("../a b/é?,;"), "..%2Fa%20b%2F%C3%A9%3F%2C%3B");
    }
}
