use super::detect_content_type;

/// Each verdict is what Go 1.26's http.DetectContentType answers for the same bytes.
#[test]
fn every_body_sniffs_as_go_sniffs_it() {
    let cases: [(&[u8], &str); 18] = [
        (b"", "text/plain; charset=utf-8"),
        (b"  <!doctype html><p>", "text/html; charset=utf-8"),
        (b"<html>", "text/html; charset=utf-8"),
        (b"<htmlx", "text/plain; charset=utf-8"),
        (b"\n <?xml version", "text/xml; charset=utf-8"),
        (b"%PDF-1.4", "application/pdf"),
        (b"\x89PNG\x0D\x0A\x1A\x0A..", "image/png"),
        (b"GIF89a", "image/gif"),
        (b"hello world", "text/plain; charset=utf-8"),
        (b"hello\x00world", "application/octet-stream"),
        (b"{\"a\":1}", "text/plain; charset=utf-8"),
        (b"\xEF\xBB\xBFabc", "text/plain; charset=utf-8"),
        (b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00mp42isom", "video/mp4"),
        (b"RIFF\x01\x02\x03\x04WEBPVP8 ", "image/webp"),
        (b"\x1F\x8B\x08\x00", "application/x-gzip"),
        (b"<!-- c -->", "text/html; charset=utf-8"),
        (b"<B>bold", "text/html; charset=utf-8"),
        (b"<br/>", "text/plain; charset=utf-8"),
    ];

    for (body, kind) in cases {
        assert_eq!(detect_content_type(body), kind, "{:?}", String::from_utf8_lossy(body));
    }
}
