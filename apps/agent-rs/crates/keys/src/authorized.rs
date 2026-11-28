use crate::encoding;
use crate::error::LineError;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Key {
    pub options: String,
    pub key_type: String,
    pub blob: String,
    pub comment: String,
}

const TYPES: [&str; 8] = [
    "ssh-ed25519",
    "ssh-rsa",
    "ssh-dss",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "sk-ssh-ed25519@openssh.com",
    "sk-ecdsa-sha2-nistp256@openssh.com",
];

impl Key {
    pub fn line(&self) -> String {
        let mut fields = Vec::with_capacity(4);

        if !self.options.is_empty() {
            fields.push(self.options.as_str());
        }

        fields.extend([self.key_type.as_str(), self.blob.as_str()]);

        if !self.comment.is_empty() {
            fields.push(self.comment.as_str());
        }

        fields.join(" ")
    }

    pub fn restricted(&self) -> bool {
        self.options.contains("command=")
    }
}

fn known(key_type: &str) -> bool {
    TYPES.contains(&key_type)
}

pub fn parse_line(line: &str) -> Result<Key, LineError> {
    let mut fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() < 2 {
        return Err(LineError::Incomplete);
    }

    let mut key = Key::default();
    if !known(fields[0]) {
        let (options, rest) = split_options(line.trim());
        key.options = options.to_string();
        fields = rest.split_whitespace().collect();
    }

    if fields.len() < 2 || !known(fields[0]) {
        return Err(LineError::UnknownType);
    }

    key.key_type = fields[0].to_string();
    key.blob = fields[1].to_string();
    key.comment = fields[2..].join(" ");

    if !blob_matches(&key.key_type, &key.blob) {
        return Err(LineError::BodyMismatch);
    }

    Ok(key)
}

/// Options may quote spaces, as in command="echo hi": the split ends at the first unquoted blank.
fn split_options(line: &str) -> (&str, &str) {
    let mut quoted = false;

    for (index, character) in line.char_indices() {
        match character {
            '"' => quoted = !quoted,
            ' ' | '\t' if !quoted => return (&line[..index], &line[index..]),
            _ => {}
        }
    }

    (line, "")
}

fn blob_matches(key_type: &str, blob: &str) -> bool {
    let Some(raw) = encoding::decode(blob) else {
        return false;
    };

    let Some(length) = raw.get(..4).map(|head| u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize) else {
        return false;
    };

    length == key_type.len() && raw.get(4..4 + length) == Some(key_type.as_bytes())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub keys: Vec<Key>,
    pub malformed: Vec<usize>,
}

pub fn parse(content: &[u8]) -> Parsed {
    let mut parsed = Parsed::default();

    for (index, line) in gocompat::utf8::lossy(content).split('\n').enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        match parse_line(trimmed) {
            Ok(key) => parsed.keys.push(key),
            Err(_) => parsed.malformed.push(index + 1),
        }
    }

    parsed
}

impl Parsed {
    pub fn has(&self, key: &Key) -> bool {
        self.keys.iter().any(|existing| existing.key_type == key.key_type && existing.blob == key.blob)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ED25519: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILykUfO8a7qKBQHbW/KSfnaTtl1nAJxVpOzifJBri1Hl jordan@laptop";

    #[test]
    fn parse_line_accepts_well_formed_keys() {
        let key = parse_line(ED25519).unwrap();
        assert!(key.key_type == "ssh-ed25519" && key.comment == "jordan@laptop" && key.options.is_empty(), "{key:?}");
        assert_eq!(key.line(), ED25519);

        let restricted = parse_line(&format!(r#"no-port-forwarding,command="echo hi" {ED25519}"#)).unwrap();
        assert!(restricted.restricted() && restricted.blob == key.blob, "{restricted:?}");
        assert_eq!(restricted.options, r#"no-port-forwarding,command="echo hi""#);
    }

    #[test]
    fn parse_line_rejects_malformed_keys() {
        for line in [
            "",
            "ssh-ed25519",
            "ssh-ed25519 AAAA",
            "ssh-ed25519 not-base64!! comment",
            "ssh-rsa AAAAC3NzaC1lZDI1NTE5AAAAILykUfO8a7qKBQHbW/KSfnaTtl1nAJxVpOzifJBri1Hl",
            "ssh-foo AAAAC3NzaC1lZDI1NTE5AAAAILykUfO8a7qKBQHbW/KSfnaTtl1nAJxVpOzifJBri1Hl",
        ] {
            assert!(parse_line(line).is_err(), "{line:?} accepted");
        }
    }

    #[test]
    fn parse_skips_comments_and_counts_malformed_lines() {
        let parsed = parse(format!("# comment\n\n{ED25519}\nssh-ed25519 broken\n").as_bytes());

        assert_eq!(parsed.keys.len(), 1);
        assert_eq!(parsed.malformed, [4]);
        assert!(parsed.has(&parsed.keys[0]));
        assert!(!parsed.has(&Key { key_type: "ssh-rsa".into(), blob: "x".into(), ..Key::default() }));
    }
}
