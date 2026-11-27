use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use contract::KeyApproval;
use keys::Key;
use serde::Deserialize;
use time::OffsetDateTime;
use time::macros::datetime;

/// Signed by the real `ssh-keygen -Y sign`, exported by `bun run contracts:export`.
#[derive(Deserialize)]
pub struct Fixtures {
    pub message: String,
    pub signers: BTreeMap<String, String>,
    pub approvals: BTreeMap<String, KeyApproval>,
}

impl Fixtures {
    pub fn signer(&self, name: &str) -> &str {
        &self.signers[name]
    }

    pub fn approval(&self, name: &str) -> &KeyApproval {
        &self.approvals[name]
    }
}

pub const ISSUED: OffsetDateTime = datetime!(2026-09-25 10:00 UTC);

pub fn fixtures() -> Fixtures {
    let path = golden::go_agent().join("internal/contract/key-approval.fixtures.json");
    let raw = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));

    gocompat::json::unmarshal(&raw).unwrap()
}

pub fn approved(line: &str) -> Key {
    keys::parse_approved(line).unwrap_or_else(|error| panic!("{line}: {error}"))
}

pub fn blob_of(line: &str) -> Vec<u8> {
    STANDARD.decode(line.split_whitespace().nth(1).unwrap()).unwrap()
}

#[derive(Clone)]
pub struct Envelope {
    pub public_key: Vec<u8>,
    pub namespace: Vec<u8>,
    pub reserved: Vec<u8>,
    pub hash: Vec<u8>,
    pub signature: Vec<u8>,
    pub trailing: Vec<u8>,
}

pub fn split(armored: &str) -> Envelope {
    let body = armored.trim().trim_start_matches("-----BEGIN SSH SIGNATURE-----").trim_end_matches("-----END SSH SIGNATURE-----");
    let blob = STANDARD.decode(body.split_whitespace().collect::<String>()).unwrap();
    assert_eq!(&blob[..6], b"SSHSIG", "unreadable fixture");

    let fields = wire_fields(&blob[10..]);

    Envelope {
        public_key: fields[0].clone(),
        namespace: fields[1].clone(),
        reserved: fields[2].clone(),
        hash: fields[3].clone(),
        signature: fields[4].clone(),
        trailing: Vec::new(),
    }
}

impl Envelope {
    pub fn armor(&self) -> String {
        let mut blob = b"SSHSIG".to_vec();
        blob.extend_from_slice(&1u32.to_be_bytes());

        for field in [&self.public_key, &self.namespace, &self.reserved, &self.hash, &self.signature] {
            wire_string(&mut blob, field);
        }

        blob.extend_from_slice(&self.trailing);

        let encoded = STANDARD.encode(blob);
        let lines: Vec<&str> = encoded.as_bytes().chunks(70).map(|chunk| std::str::from_utf8(chunk).unwrap()).collect();

        format!("-----BEGIN SSH SIGNATURE-----\n{}\n-----END SSH SIGNATURE-----\n", lines.join("\n"))
    }
}

fn wire_string(data: &mut Vec<u8>, value: &[u8]) {
    data.extend_from_slice(&(value.len() as u32).to_be_bytes());
    data.extend_from_slice(value);
}

pub fn wire_fields(mut raw: &[u8]) -> Vec<Vec<u8>> {
    let mut fields = Vec::new();

    while raw.len() >= 4 {
        let length = u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize;
        fields.push(raw[4..4 + length].to_vec());
        raw = &raw[4 + length..];
    }

    fields
}

pub fn join_wire(fields: &[&[u8]]) -> Vec<u8> {
    let mut raw = Vec::new();
    for field in fields {
        wire_string(&mut raw, field);
    }

    raw
}
