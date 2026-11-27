use std::io::{self, Read};
use std::time::{Duration, Instant};

use super::form_values;

fn first(values: &[(String, String)], name: &str) -> String {
    values.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone()).unwrap_or_default()
}

/// Each verdict is what Go 1.26's Request.PostFormValue answers for the same body.
#[test]
fn a_multipart_form_reads_as_go_reads_it() {
    let cases = [
        (
            "multipart/form-data; boundary=XyZ",
            "--XyZ\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\nppk_a\r\n--XyZ\r\nContent-Disposition: form-data; name=\"next\"\r\n\r\n/a?b=c\r\n--XyZ--\r\n",
            ("ppk_a", "/a?b=c"),
        ),
        (
            "multipart/form-data; boundary=\"q b\"",
            "preamble\r\n--q b\r\nContent-Disposition: form-data; name=key\r\n\r\nv1\r\n--q b\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\nv2\r\n--q b--",
            ("v1", ""),
        ),
        (
            "multipart/form-data; boundary=B",
            "--B\nContent-Disposition: form-data; name=\"key\"\n\nline1\nline2\n--B\nContent-Disposition: form-data; name=\"next\"; filename=\"x.txt\"\n\nfile\n--B--\n",
            ("line1\nline2", ""),
        ),
        (
            "multipart/form-data; boundary=B",
            "--B\r\nContent-Disposition: form-data; name=\"key\"\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nppk=5Fa=\r\nb\r\n--B--\r\n",
            ("ppk_ab", ""),
        ),
        (
            "multipart/form-data; boundary=B",
            "--B\r\nContent-Disposition: attachment; name=\"key\"\r\n\r\nno\r\n--B\r\nContent-Disposition: form-data; name=\"next\"\r\n\r\n/x\r\n--B",
            ("", ""),
        ),
        ("multipart/form-data", "--B\r\n", ("", "")),
        ("multipart/form-data; boundary=B", "--B\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\nunterminated", ("", "")),
        (
            "multipart/form-data; boundary=B",
            "--B\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\n--B-not\r\n--B--\r\n",
            ("--B-not", ""),
        ),
        ("multipart/form-data; boundary=B", "--B\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\n\r\n--B--\r\n", ("", "")),
    ];

    for (content_type, body, (key, next)) in cases {
        let values = form_values(content_type, &mut body.as_bytes()).unwrap_or_default();

        assert_eq!((first(&values, "key").as_str(), first(&values, "next").as_str()), (key, next), "{body:?}");
    }
}

#[test]
fn a_file_part_is_counted_never_kept() {
    let big = "x".repeat(200_000);
    let body = format!(
        "--B\r\nContent-Disposition: form-data; name=\"upload\"; filename=\"big.bin\"\r\n\r\n{big}\r\n--B\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\nk\r\n--B--\r\n"
    );

    let values = form_values("multipart/form-data; boundary=B", &mut body.as_bytes()).unwrap();
    assert_eq!(values, vec![("key".to_string(), "k".to_string())]);
}

/// The login form is read before any key is checked: a line without end must fail at Go's 4 KB, not fill the memory.
#[test]
fn a_line_without_end_is_refused_at_go_s_buffer() {
    let mut endless = io::repeat(b'a').take(64 << 20);
    let started = Instant::now();

    assert_eq!(form_values("multipart/form-data; boundary=B", &mut endless), None);
    assert!(endless.limit() > (60 << 20), "read {} bytes before giving up", (64 << 20) - endless.limit());
    assert!(started.elapsed() < Duration::from_secs(1));

    let long = format!("--B\r\nContent-Disposition: form-data; name=\"key\"\r\nX-Long: {}\r\n\r\nk\r\n--B--\r\n", "a".repeat(5000));
    assert_eq!(
        form_values("multipart/form-data; boundary=B", &mut long.as_bytes()),
        Some(vec![("key".into(), "k".into())]),
        "textproto reads long header lines"
    );

    let mut endless = io::Cursor::new(b"--B\r\nX-Endless: ".to_vec()).chain(io::repeat(b'a').take(1 << 30));
    let started = Instant::now();
    assert_eq!(form_values("multipart/form-data; boundary=B", &mut endless), None);
    assert!(started.elapsed() < Duration::from_secs(5), "a header line is scanned once, not on every read");
}
