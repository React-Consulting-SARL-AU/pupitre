//! net/http's DetectContentType, signature for signature, in Go's order.

const SNIFF_LEN: usize = 512;

enum Signature {
    Html(&'static [u8]),
    Masked { mask: &'static [u8], pattern: &'static [u8], skip_ws: bool, kind: &'static str },
    Exact(&'static [u8], &'static str),
    Mp4,
    Text,
}

const SIGNATURES: &[Signature] = &[
    Signature::Html(b"<!DOCTYPE HTML"),
    Signature::Html(b"<HTML"),
    Signature::Html(b"<HEAD"),
    Signature::Html(b"<SCRIPT"),
    Signature::Html(b"<IFRAME"),
    Signature::Html(b"<H1"),
    Signature::Html(b"<DIV"),
    Signature::Html(b"<FONT"),
    Signature::Html(b"<TABLE"),
    Signature::Html(b"<A"),
    Signature::Html(b"<STYLE"),
    Signature::Html(b"<TITLE"),
    Signature::Html(b"<B"),
    Signature::Html(b"<BODY"),
    Signature::Html(b"<BR"),
    Signature::Html(b"<P"),
    Signature::Html(b"<!--"),
    Signature::Masked { mask: b"\xFF\xFF\xFF\xFF\xFF", pattern: b"<?xml", skip_ws: true, kind: "text/xml; charset=utf-8" },
    Signature::Exact(b"%PDF-", "application/pdf"),
    Signature::Exact(b"%!PS-Adobe-", "application/postscript"),
    Signature::Masked { mask: b"\xFF\xFF\x00\x00", pattern: b"\xFE\xFF\x00\x00", skip_ws: false, kind: "text/plain; charset=utf-16be" },
    Signature::Masked { mask: b"\xFF\xFF\x00\x00", pattern: b"\xFF\xFE\x00\x00", skip_ws: false, kind: "text/plain; charset=utf-16le" },
    Signature::Masked { mask: b"\xFF\xFF\xFF\x00", pattern: b"\xEF\xBB\xBF\x00", skip_ws: false, kind: "text/plain; charset=utf-8" },
    Signature::Exact(b"\x00\x00\x01\x00", "image/x-icon"),
    Signature::Exact(b"\x00\x00\x02\x00", "image/x-icon"),
    Signature::Exact(b"BM", "image/bmp"),
    Signature::Exact(b"GIF87a", "image/gif"),
    Signature::Exact(b"GIF89a", "image/gif"),
    Signature::Masked {
        mask: b"\xFF\xFF\xFF\xFF\x00\x00\x00\x00\xFF\xFF\xFF\xFF\xFF\xFF",
        pattern: b"RIFF\x00\x00\x00\x00WEBPVP",
        skip_ws: false,
        kind: "image/webp",
    },
    Signature::Exact(b"\x89PNG\x0D\x0A\x1A\x0A", "image/png"),
    Signature::Exact(b"\xFF\xD8\xFF", "image/jpeg"),
    Signature::Masked {
        mask: b"\xFF\xFF\xFF\xFF\x00\x00\x00\x00\xFF\xFF\xFF\xFF",
        pattern: b"FORM\x00\x00\x00\x00AIFF",
        skip_ws: false,
        kind: "audio/aiff",
    },
    Signature::Masked { mask: b"\xFF\xFF\xFF", pattern: b"ID3", skip_ws: false, kind: "audio/mpeg" },
    Signature::Masked { mask: b"\xFF\xFF\xFF\xFF\xFF", pattern: b"OggS\x00", skip_ws: false, kind: "application/ogg" },
    Signature::Masked { mask: b"\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF", pattern: b"MThd\x00\x00\x00\x06", skip_ws: false, kind: "audio/midi" },
    Signature::Masked {
        mask: b"\xFF\xFF\xFF\xFF\x00\x00\x00\x00\xFF\xFF\xFF\xFF",
        pattern: b"RIFF\x00\x00\x00\x00AVI ",
        skip_ws: false,
        kind: "video/avi",
    },
    Signature::Masked {
        mask: b"\xFF\xFF\xFF\xFF\x00\x00\x00\x00\xFF\xFF\xFF\xFF",
        pattern: b"RIFF\x00\x00\x00\x00WAVE",
        skip_ws: false,
        kind: "audio/wave",
    },
    Signature::Mp4,
    Signature::Exact(b"\x1A\x45\xDF\xA3", "video/webm"),
    Signature::Masked {
        mask: b"\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\xFF\xFF",
        pattern: b"\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00LP",
        skip_ws: false,
        kind: "application/vnd.ms-fontobject",
    },
    Signature::Exact(b"\x00\x01\x00\x00", "font/ttf"),
    Signature::Exact(b"OTTO", "font/otf"),
    Signature::Exact(b"ttcf", "font/collection"),
    Signature::Exact(b"wOFF", "font/woff"),
    Signature::Exact(b"wOF2", "font/woff2"),
    Signature::Exact(b"\x1F\x8B\x08", "application/x-gzip"),
    Signature::Exact(b"PK\x03\x04", "application/zip"),
    Signature::Exact(b"Rar!\x1A\x07\x00", "application/x-rar-compressed"),
    Signature::Exact(b"Rar!\x1A\x07\x01\x00", "application/x-rar-compressed"),
    Signature::Exact(b"\x00\x61\x73\x6D", "application/wasm"),
    Signature::Text,
];

pub(crate) fn detect_content_type(data: &[u8]) -> &'static str {
    let data = &data[..data.len().min(SNIFF_LEN)];
    let first = data.iter().position(|&byte| !white(byte)).unwrap_or(data.len());

    SIGNATURES.iter().find_map(|signature| matches(signature, data, first)).unwrap_or("application/octet-stream")
}

fn white(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')
}

fn matches(signature: &Signature, data: &[u8], first: usize) -> Option<&'static str> {
    match *signature {
        Signature::Html(tag) => {
            let data = &data[first..];
            if data.len() < tag.len() + 1 {
                return None;
            }

            let same = tag.iter().zip(data).all(|(&want, &got)| if want.is_ascii_uppercase() { got & 0xDF == want } else { got == want });

            (same && matches!(data[tag.len()], b' ' | b'>')).then_some("text/html; charset=utf-8")
        }
        Signature::Masked { mask, pattern, skip_ws, kind } => {
            let data = if skip_ws { &data[first..] } else { data };
            if data.len() < pattern.len() {
                return None;
            }

            pattern.iter().zip(mask).zip(data).all(|((&want, &mask), &got)| got & mask == want).then_some(kind)
        }
        Signature::Exact(prefix, kind) => data.starts_with(prefix).then_some(kind),
        Signature::Mp4 => mp4(data).then_some("video/mp4"),
        Signature::Text => {
            let binary = data[first..]
                .iter()
                .any(|&byte| byte <= 0x08 || byte == 0x0B || (0x0E..=0x1A).contains(&byte) || (0x1C..=0x1F).contains(&byte));

            (!binary).then_some("text/plain; charset=utf-8")
        }
    }
}

fn mp4(data: &[u8]) -> bool {
    if data.len() < 12 {
        return false;
    }

    let size = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
    if data.len() < size || !size.is_multiple_of(4) || &data[4..8] != b"ftyp" {
        return false;
    }

    (8..size).step_by(4).filter(|&at| at != 12).any(|at| &data[at..at + 3] == b"mp4")
}

#[cfg(test)]
mod tests;
