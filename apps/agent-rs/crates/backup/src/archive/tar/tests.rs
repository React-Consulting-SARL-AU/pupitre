use super::*;
use crate::testing::{decoded, go_vectors};

fn written(header: &Header<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    write_header(&mut out, header).unwrap();

    out
}

/// The same headers, in the same order, as vectors/go_vectors_test.go hands archive/tar.
#[test]
fn every_header_shape_is_written_as_go_writes_it() {
    let longlink = format!("src/{}main.go", "x/../".repeat(25));
    let split_dir = format!("{}/{}/", "d".repeat(120), "e".repeat(40));
    let unsplittable = format!("{}/{}", "f".repeat(30), "g".repeat(130));

    let headers = [
        Header { name: b"link", typeflag: TYPE_SYMLINK, mode: 0o777, size: 0, mtime: 1_700_000_000, linkname: longlink.as_bytes() },
        Header {
            name: "caf\u{e9}".as_bytes(),
            typeflag: TYPE_SYMLINK,
            mode: 0o777,
            size: 0,
            mtime: 1_700_000_000,
            linkname: "d\u{e9}j\u{e0}".as_bytes(),
        },
        Header { name: b"huge.bin", typeflag: TYPE_REG, mode: 0o644, size: 9 << 30, mtime: 1_700_000_000, linkname: b"" },
        Header { name: b"old.txt", typeflag: TYPE_REG, mode: 0o644, size: 0, mtime: -86_400, linkname: b"" },
        Header { name: split_dir.as_bytes(), typeflag: TYPE_DIR, mode: 0o755, size: 0, mtime: 1_700_000_000, linkname: b"" },
        Header { name: unsplittable.as_bytes(), typeflag: TYPE_REG, mode: 0o600, size: 0, mtime: 1_700_000_000, linkname: b"" },
    ];

    let vectors = go_vectors();
    assert_eq!(vectors.headers.len(), headers.len());

    for (header, want) in headers.iter().zip(&vectors.headers) {
        assert_eq!(written(header), decoded(want), "{}", String::from_utf8_lossy(header.name));
    }
}

#[test]
fn a_pax_record_counts_its_own_length() {
    assert_eq!(pax_record("path", b"a"), b"9 path=a\n");
    assert_eq!(pax_record("path", &[b'x'; 91]), [b"101 path=".as_slice(), &[b'x'; 91], b"\n"].concat());
}

#[test]
fn a_long_ascii_name_splits_at_a_slash() {
    let name = format!("{}/{}", "p".repeat(150), "n".repeat(90));

    assert_eq!(split_ustar_path(name.as_bytes()), Some(("p".repeat(150).as_bytes(), "n".repeat(90).as_bytes())));
    assert_eq!(split_ustar_path(b"short"), None);
    assert_eq!(split_ustar_path("n".repeat(120).as_bytes()), None);
}
