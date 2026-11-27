use std::borrow::Cow;

/// Go replaces every invalid byte with its own U+FFFD, where `String::from_utf8_lossy` folds a broken sequence into one.
pub fn lossy(bytes: &[u8]) -> Cow<'_, str> {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Cow::Borrowed(text);
    }

    let mut text = String::with_capacity(bytes.len() + 8);
    let mut rest = bytes;

    loop {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                text.push_str(valid);

                return Cow::Owned(text);
            }
            Err(error) => {
                let (valid, after) = rest.split_at(error.valid_up_to());
                text.push_str(std::str::from_utf8(valid).unwrap_or_default());

                let invalid = error.error_len().unwrap_or(after.len());
                for _ in 0..invalid {
                    text.push('\u{FFFD}');
                }

                rest = &after[invalid..];
            }
        }
    }
}

pub fn lossy_string(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => lossy(error.as_bytes()).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_invalid_byte_gets_its_own_replacement() {
        assert_eq!(lossy(b"a\xe2\x82A"), "a\u{FFFD}\u{FFFD}A");
        assert_eq!(lossy(b"\xff\xfe"), "\u{FFFD}\u{FFFD}");
        assert_eq!(lossy(b"ok\xe2\x82"), "ok\u{FFFD}\u{FFFD}");
        assert_eq!(lossy("été".as_bytes()), "été");
    }
}
