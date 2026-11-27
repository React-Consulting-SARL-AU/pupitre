use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};

pub fn fingerprint(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn base64_of(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

/// What the agent's receipt promises: any mismatch yields nothing, a truncated file shown as the file would misreport the server.
pub struct Receipt<'a> {
    pub chunks: u64,
    pub size_bytes: u64,
    pub sha256: &'a str,
}

pub fn checked_bytes(chunks: &BTreeMap<u64, String>, receipt: &Receipt) -> Option<Vec<u8>> {
    if chunks.len() as u64 != receipt.chunks {
        return None;
    }

    let mut bytes = Vec::new();

    for seq in 0..receipt.chunks {
        bytes.extend(STANDARD.decode(chunks.get(&seq)?).ok()?);
    }

    let whole = bytes.len() as u64 == receipt.size_bytes && fingerprint(&bytes) == receipt.sha256;

    whole.then_some(bytes)
}

pub fn text_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunked(parts: &[&[u8]]) -> BTreeMap<u64, String> {
        parts
            .iter()
            .enumerate()
            .map(|(seq, part)| (seq as u64, base64_of(part)))
            .collect()
    }

    #[test]
    fn the_chunks_are_put_back_in_order_and_checked() {
        let whole = b"PORT=3000\n";
        let sha256 = fingerprint(whole);
        let receipt = Receipt {
            chunks: 2,
            size_bytes: whole.len() as u64,
            sha256: &sha256,
        };

        assert_eq!(
            checked_bytes(&chunked(&[b"PORT=", b"3000\n"]), &receipt),
            Some(whole.to_vec())
        );
    }

    #[test]
    fn a_missing_chunk_a_wrong_size_or_digest_is_refused() {
        let whole = b"PORT=3000\n";
        let sha256 = fingerprint(whole);
        let receipt = |chunks, size_bytes| Receipt {
            chunks,
            size_bytes,
            sha256: &sha256,
        };

        assert_eq!(checked_bytes(&chunked(&[b"PORT="]), &receipt(2, 10)), None);
        assert_eq!(checked_bytes(&chunked(&[whole]), &receipt(1, 9)), None);
        assert_eq!(
            checked_bytes(
                &chunked(&[b"PORT=4000\n"]),
                &Receipt {
                    chunks: 1,
                    size_bytes: 10,
                    sha256: &sha256,
                }
            ),
            None
        );
    }

    #[test]
    fn a_chunk_that_is_not_base64_is_refused() {
        let chunks = BTreeMap::from([(0, "%%%".to_owned())]);

        assert_eq!(
            checked_bytes(
                &chunks,
                &Receipt {
                    chunks: 1,
                    size_bytes: 0,
                    sha256: ""
                }
            ),
            None
        );
    }
}
