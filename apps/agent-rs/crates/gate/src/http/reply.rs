use std::io::{self, Write};

use time::OffsetDateTime;
use time::format_description::FormatItem;
use time::macros::format_description;

use super::Headers;
use super::sniff::detect_content_type;

/// Go's bufferBeforeChunkingSize: a handler that writes more before it returns is answered chunked.
const BUFFERED: usize = 2048;

const HTTP_DATE: &[FormatItem<'static>] =
    format_description!("[weekday repr:short], [day] [month repr:short] [year] [hour]:[minute]:[second] GMT");

/// What the request says about how its answer may be framed and whether the connection survives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Exchange {
    pub(crate) is11: bool,
    pub(crate) head: bool,
    pub(crate) wants_close: bool,
    pub(crate) wants10_keep_alive: bool,
}

/// An answer's status line and headers as Go's server writes them, and how its body goes on the wire.
pub(crate) struct Framed {
    pub(crate) bytes: Vec<u8>,
    pub(crate) chunking: bool,
    pub(crate) close: bool,
}

/// chunkWriter.writeHeader: `finished` is a body's length known before any flush, `first` the bytes Go sniffs without a type.
pub(crate) fn frame(exchange: Exchange, status: u16, headers: &Headers, finished: Option<usize>, first: &[u8]) -> Framed {
    let mut header = headers.clone();

    let te = header.get("Transfer-Encoding").to_string();
    let has_te = !te.is_empty();
    let trailers = header.has("Trailer");

    let mut content_length: Option<u64> = None;
    if header.has("Content-Length") {
        match header.get("Content-Length").parse::<u64>() {
            Ok(length) => content_length = Some(length),
            Err(_) => header.del("Content-Length"),
        }
    }

    let mut extra_length = None;
    if let Some(length) = finished
        && !trailers
        && !has_te
        && body_allowed(status)
        && !header.has("Content-Length")
        && (!exchange.head || length > 0)
    {
        content_length = Some(length as u64);
        extra_length = Some(length);
    }

    let mut close = false;
    let mut connection = "";
    let mut has_cl = content_length.is_some();

    if exchange.wants10_keep_alive && (exchange.head || has_cl || !body_allowed(status)) {
        if !header.has("Connection") {
            connection = "keep-alive";
        }
    } else if !exchange.is11 || exchange.wants_close {
        close = true;
    }

    if header.get("Connection") == "close" {
        close = true;
    }

    let mut sniffed = "";
    if body_allowed(status) {
        if !header.has("Content-Type") && header.get("Content-Encoding").is_empty() && !has_te && !first.is_empty() {
            sniffed = detect_content_type(first);
        }
    } else {
        let suppressed: &[&str] =
            if status == 304 { &["Content-Type", "Content-Length", "Transfer-Encoding"] } else { &["Content-Length", "Transfer-Encoding"] };
        for name in suppressed {
            header.del(name);
        }
    }

    let date = !header.has("Date");

    if has_cl && has_te && te != "identity" {
        header.del("Content-Length");
        has_cl = false;
    }

    let mut chunking = false;
    if exchange.head || !body_allowed(status) || status == 204 || has_cl {
        header.del("Transfer-Encoding");
    } else if exchange.is11 {
        if te == "identity" {
            close = true;
            header.del("Transfer-Encoding");
        } else {
            chunking = true;
            if te == "chunked" {
                header.del("Transfer-Encoding");
            }
        }
    } else {
        close = true;
        header.del("Transfer-Encoding");
    }

    if chunking {
        header.del("Content-Length");
    }

    let switching = status == 101 && header.has("Upgrade");
    if close && !has_token(header.get("Connection"), "close") && !switching {
        header.del("Connection");
        connection = if exchange.is11 { "close" } else { "" };
    }

    let mut bytes = status_line(exchange.is11, status).into_bytes();
    header.write(&mut bytes);

    if date {
        bytes.extend_from_slice(format!("Date: {}\r\n", http_date(OffsetDateTime::now_utc())).as_bytes());
    }

    if let Some(length) = extra_length {
        bytes.extend_from_slice(format!("Content-Length: {length}\r\n").as_bytes());
    }

    if !sniffed.is_empty() {
        bytes.extend_from_slice(format!("Content-Type: {sniffed}\r\n").as_bytes());
    }

    if !connection.is_empty() {
        bytes.extend_from_slice(format!("Connection: {connection}\r\n").as_bytes());
    }

    if chunking {
        bytes.extend_from_slice(b"Transfer-Encoding: chunked\r\n");
    }

    bytes.extend_from_slice(b"\r\n");

    Framed { bytes, chunking, close }
}

/// A 1xx, or the 101 a WebSocket switches on, which Go writes as it is, without a Date.
pub(crate) fn interim(is11: bool, status: u16, headers: &Headers) -> Vec<u8> {
    let mut bytes = status_line(is11, status).into_bytes();
    headers.write(&mut bytes);
    bytes.extend_from_slice(b"\r\n");

    bytes
}

/// One write of a streamed body, as a chunk when the answer is chunked.
pub(crate) fn piece(out: &mut dyn Write, data: &[u8], chunking: bool) -> io::Result<()> {
    if chunking {
        out.write_all(format!("{:x}\r\n", data.len()).as_bytes())?;
        out.write_all(data)?;
        out.write_all(b"\r\n")?;
    } else {
        out.write_all(data)?;
    }

    out.flush()
}

/// The last chunk and the trailers after it, in key order; an answer that is not chunked has nowhere to carry them.
pub(crate) fn finish(out: &mut dyn Write, chunking: bool, trailers: &Headers) -> io::Result<()> {
    if chunking {
        let mut end = b"0\r\n".to_vec();
        trailers.write(&mut end);
        end.extend_from_slice(b"\r\n");

        out.write_all(&end)?;
    }

    out.flush()
}

/// A response the gate writes itself: a refusal, a redirect, a login page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Response {
    pub(crate) status: u16,
    pub(crate) headers: Headers,
    pub(crate) body: Vec<u8>,
}

impl Response {
    pub(crate) fn new(status: u16) -> Response {
        Response { status, ..Response::default() }
    }

    /// http.Error: the message as plain text, never sniffed.
    pub(crate) fn error(status: u16, message: &str) -> Response {
        let mut response = Response::new(status);
        response.headers.set("Content-Type", "text/plain; charset=utf-8");
        response.headers.set("X-Content-Type-Options", "nosniff");
        response.body = format!("{message}\n").into_bytes();

        response
    }

    /// Says whether the connection must close once the answer is out.
    pub(crate) fn write(self, out: &mut dyn Write, exchange: Exchange) -> io::Result<bool> {
        let finished = (self.body.len() <= BUFFERED).then_some(self.body.len());
        let first = &self.body[..self.body.len().min(BUFFERED)];
        let framed = frame(exchange, self.status, &self.headers, finished, first);

        out.write_all(&framed.bytes)?;

        if !exchange.head && body_allowed(self.status) && !self.body.is_empty() {
            if framed.chunking {
                for chunk in self.body.chunks(BUFFERED) {
                    piece(out, chunk, true)?;
                }
            } else {
                out.write_all(&self.body)?;
            }
        }

        finish(out, framed.chunking, &Headers::default())?;

        Ok(framed.close)
    }
}

pub(crate) fn body_allowed(status: u16) -> bool {
    !((100..200).contains(&status) || status == 204 || status == 304)
}

fn has_token(value: &str, token: &str) -> bool {
    value.split([',', ' ', '\t']).any(|part| part.eq_ignore_ascii_case(token))
}

fn http_date(moment: OffsetDateTime) -> String {
    moment.format(HTTP_DATE).unwrap_or_default()
}

fn status_line(is11: bool, status: u16) -> String {
    let version = if is11 { "HTTP/1.1" } else { "HTTP/1.0" };
    let text = status_text(status);

    if text.is_empty() {
        return format!("{version} {status} status code {status}\r\n");
    }

    format!("{version} {status} {text}\r\n")
}

/// http.StatusText.
fn status_text(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        101 => "Switching Protocols",
        102 => "Processing",
        103 => "Early Hints",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        203 => "Non-Authoritative Information",
        204 => "No Content",
        205 => "Reset Content",
        206 => "Partial Content",
        207 => "Multi-Status",
        208 => "Already Reported",
        226 => "IM Used",
        300 => "Multiple Choices",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        305 => "Use Proxy",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        407 => "Proxy Authentication Required",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "Length Required",
        412 => "Precondition Failed",
        413 => "Request Entity Too Large",
        414 => "Request URI Too Long",
        415 => "Unsupported Media Type",
        416 => "Requested Range Not Satisfiable",
        417 => "Expectation Failed",
        418 => "I'm a teapot",
        421 => "Misdirected Request",
        422 => "Unprocessable Entity",
        423 => "Locked",
        424 => "Failed Dependency",
        425 => "Too Early",
        426 => "Upgrade Required",
        428 => "Precondition Required",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        451 => "Unavailable For Legal Reasons",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        505 => "HTTP Version Not Supported",
        506 => "Variant Also Negotiates",
        507 => "Insufficient Storage",
        508 => "Loop Detected",
        510 => "Not Extended",
        511 => "Network Authentication Required",
        _ => "",
    }
}
