use std::process::Command;

use keys::{APPROVAL_HEADER, APPROVAL_NAMESPACE, Error};

use crate::support::{blob_of, fixtures, join_wire, split, wire_fields};

#[test]
fn the_real_signatures_verify() {
    let loaded = fixtures();

    for (name, signer) in [("ed25519", "ed25519"), ("ed25519_sha256", "ed25519"), ("ecdsa", "ecdsa")] {
        let envelope = keys::verify_signature(&loaded.approval(name).signature, APPROVAL_NAMESPACE, loaded.message.as_bytes())
            .unwrap_or_else(|error| panic!("{name}: verify: {error}"));

        assert_eq!(envelope.public_key, blob_of(loaded.signer(signer)), "{name}: the envelope carries another key than the signer's");
    }
}

#[test]
fn the_namespace_and_the_header_are_the_contract_ones() {
    let loaded = fixtures();

    assert!(loaded.message.starts_with(&format!("{APPROVAL_HEADER}\n")), "message = {:?}", loaded.message);

    for name in ["ed25519", "ed25519_sha256", "ecdsa"] {
        let approval = loaded.approval(name);

        assert_eq!(String::from_utf8(keys::approval_message(approval)).unwrap(), loaded.message, "{name}");
        assert_eq!(
            keys::parse_signature(&approval.signature).map(|envelope| envelope.namespace),
            Ok(APPROVAL_NAMESPACE.to_string()),
            "{name}"
        );
    }
}

#[test]
fn a_signature_for_another_namespace_is_refused() {
    let loaded = fixtures();

    let refused = keys::verify_signature(&loaded.approval("wrong_namespace").signature, APPROVAL_NAMESPACE, loaded.message.as_bytes());
    assert_eq!(refused, Err(Error::SignatureNamespace));
}

#[test]
fn a_tampered_message_or_signature_does_not_verify() {
    let loaded = fixtures();

    for name in ["ed25519", "ecdsa"] {
        let signature = &loaded.approval(name).signature;

        let tampered = loaded.message.replacen("user_id:X", "user_id:Y", 1);
        assert_eq!(
            keys::verify_signature(signature, APPROVAL_NAMESPACE, tampered.as_bytes()),
            Err(Error::SignatureInvalid),
            "{name}, tampered"
        );

        let mut flipped = split(signature);
        let last = flipped.signature.len() - 1;
        flipped.signature[last] ^= 1;
        assert_eq!(
            keys::verify_signature(&flipped.armor(), APPROVAL_NAMESPACE, loaded.message.as_bytes()),
            Err(Error::SignatureInvalid),
            "{name}, flipped bit"
        );

        let mut other_hash = split(signature);
        other_hash.hash = if name.contains("sha256") { b"sha512".to_vec() } else { b"sha256".to_vec() };
        assert_eq!(
            keys::verify_signature(&other_hash.armor(), APPROVAL_NAMESPACE, loaded.message.as_bytes()),
            Err(Error::SignatureInvalid),
            "{name}, another hash named"
        );
    }
}

#[test]
fn an_envelope_of_the_wrong_shape_is_unreadable() {
    let loaded = fixtures();
    let signature = &loaded.approval("ed25519").signature;

    let mut trailing = split(signature);
    trailing.trailing = vec![0];

    let mut reserved = split(signature);
    reserved.reserved = b"x".to_vec();

    let mut extra_signature_field = split(signature);
    extra_signature_field.signature.extend_from_slice(&[0, 0, 0, 0]);

    let mut truncated_key = split(signature);
    truncated_key.public_key.pop();

    let armored = signature.trim();
    let body = armored.trim_start_matches("-----BEGIN SSH SIGNATURE-----\n").trim_end_matches("\n-----END SSH SIGNATURE-----");

    for (name, candidate) in [
        ("trailing bytes", trailing.armor()),
        ("reserved not empty", reserved.armor()),
        ("extra signature bytes", extra_signature_field.armor()),
        ("truncated key", truncated_key.armor()),
        ("truncated blob", format!("-----BEGIN SSH SIGNATURE-----\n{}\n-----END SSH SIGNATURE-----\n", &body[..40])),
        ("no armor", body.to_string()),
        ("another armor", format!("-----BEGIN OPENSSH PRIVATE KEY-----\n{body}\n-----END OPENSSH PRIVATE KEY-----\n")),
        ("not base64", "-----BEGIN SSH SIGNATURE-----\n!!!!\n-----END SSH SIGNATURE-----\n".to_string()),
        ("another magic", "-----BEGIN SSH SIGNATURE-----\nU1NIU0lI\n-----END SSH SIGNATURE-----\n".to_string()),
        ("empty", String::new()),
        ("version two", signature.replacen("U1NIU0lHAAAAAQ", "U1NIU0lHAAAAAg", 1)),
        ("unreadable after magic", "-----BEGIN SSH SIGNATURE-----\nU1NIU0lHAAAA\n-----END SSH SIGNATURE-----\n".to_string()),
    ] {
        assert_eq!(
            keys::verify_signature(&candidate, APPROVAL_NAMESPACE, loaded.message.as_bytes()),
            Err(Error::SignatureUnreadable),
            "{name}"
        );
    }
}

#[test]
fn only_sha512_and_sha256_are_accepted() {
    let loaded = fixtures();

    let mut other = split(&loaded.approval("ed25519").signature);
    other.hash = b"sha384".to_vec();

    assert_eq!(keys::verify_signature(&other.armor(), APPROVAL_NAMESPACE, loaded.message.as_bytes()), Err(Error::SignatureHash));
}

#[test]
fn the_signature_type_must_be_the_key_type() {
    let loaded = fixtures();

    let mut mismatch = split(&loaded.approval("ed25519").signature);
    let fields = wire_fields(&mismatch.signature);
    mismatch.signature = join_wire(&[b"ecdsa-sha2-nistp256", &fields[1]]);

    assert_eq!(keys::verify_signature(&mismatch.armor(), APPROVAL_NAMESPACE, loaded.message.as_bytes()), Err(Error::SignatureInvalid));
}

#[test]
fn an_ecdsa_signature_with_a_padded_integer_is_refused() {
    let loaded = fixtures();

    let mut padded = split(&loaded.approval("ecdsa").signature);
    let outer = wire_fields(&padded.signature);
    let mut integers = wire_fields(&outer[1]);
    integers[0].insert(0, 0);
    padded.signature = join_wire(&[&outer[0], &join_wire(&[&integers[0], &integers[1]])]);

    assert_eq!(keys::verify_signature(&padded.armor(), APPROVAL_NAMESPACE, loaded.message.as_bytes()), Err(Error::SignatureInvalid));
}

#[test]
fn rsa_dsa_and_security_keys_are_refused() {
    let loaded = fixtures();

    for key_type in ["ssh-rsa", "ssh-dss", "sk-ssh-ed25519@openssh.com", "sk-ecdsa-sha2-nistp256@openssh.com", "ecdsa-sha2-nistp224"] {
        let mut forged = split(&loaded.approval("ed25519").signature);
        let fields = wire_fields(&forged.public_key);
        forged.public_key = join_wire(&[key_type.as_bytes(), &fields[1]]);

        assert_eq!(
            keys::verify_signature(&forged.armor(), APPROVAL_NAMESPACE, loaded.message.as_bytes()),
            Err(Error::KeyUnsupported),
            "{key_type}"
        );
    }
}

#[test]
fn signatures_from_the_local_ssh_keygen_verify() {
    if Command::new("ssh-keygen").arg("-?").output().is_err() {
        eprintln!("ssh-keygen is not installed");
        return;
    }

    let message = fixtures().message.into_bytes();

    for (name, args, valid) in [
        ("ecdsa-256", &["-t", "ecdsa", "-b", "256"][..], true),
        ("ecdsa-384", &["-t", "ecdsa", "-b", "384"][..], true),
        ("ecdsa-521", &["-t", "ecdsa", "-b", "521"][..], true),
        ("ed25519", &["-t", "ed25519"][..], true),
        ("rsa", &["-t", "rsa", "-b", "2048"][..], false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("id");
        let data = dir.path().join("message");

        let generated = Command::new("ssh-keygen").args(args).args(["-q", "-N", "", "-C", "", "-f"]).arg(&key).output().unwrap();
        if !generated.status.success() {
            eprintln!("{name}: ssh-keygen {args:?}: {}", String::from_utf8_lossy(&generated.stderr));
            continue;
        }

        std::fs::write(&data, &message).unwrap();

        let signed = Command::new("ssh-keygen")
            .args(["-Y", "sign", "-q", "-f"])
            .arg(&key)
            .args(["-n", APPROVAL_NAMESPACE])
            .arg(&data)
            .output()
            .unwrap();
        if !signed.status.success() {
            eprintln!("{name}: ssh-keygen -Y sign: {}", String::from_utf8_lossy(&signed.stderr));
            continue;
        }

        let signature = std::fs::read_to_string(dir.path().join("message.sig")).unwrap();
        let public = std::fs::read_to_string(dir.path().join("id.pub")).unwrap();

        let verified = keys::verify_signature(&signature, APPROVAL_NAMESPACE, &message);
        if !valid {
            assert_eq!(verified.map(|_| ()), Err(Error::KeyUnsupported), "{name}");
            continue;
        }

        assert_eq!(verified.map(|envelope| envelope.public_key), Ok(blob_of(&public)), "{name}");

        let longer = [message.as_slice(), b"\n"].concat();
        assert_eq!(keys::verify_signature(&signature, APPROVAL_NAMESPACE, &longer).map(|_| ()), Err(Error::SignatureInvalid), "{name}");
    }
}
