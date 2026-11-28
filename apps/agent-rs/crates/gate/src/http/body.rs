use std::io::{self, BufRead, BufReader, Cursor, Read, Write};
use std::sync::{Arc, Mutex};

use super::{Headers, invalid, token_byte};

/// Go's maxLineLength for a chunk line, and the read buffer a whole trailer must fit in.
const MAX_LINE: usize = 4096;

/// What chunkedReader tolerates of framing beyond 16 bytes a chunk and twice its data.
const MAX_EXCESS: u64 = 16 * 1024;

/// bufio.Reader.Buffered: a chunk header already received is read on, one still to come is not waited for.
pub(crate) trait Source: BufRead + Send {
    fn buffered(&self) -> &[u8];
}

impl<R: Read + Send> Source for BufReader<R> {
    fn buffered(&self) -> &[u8] {
        self.buffer()
    }
}

impl<R: Read + Send> Source for &mut BufReader<R> {
    fn buffered(&self) -> &[u8] {
        self.buffer()
    }
}

impl Source for Cursor<Vec<u8>> {
    fn buffered(&self) -> &[u8] {
        let at = usize::try_from(self.position()).unwrap_or(usize::MAX).min(self.get_ref().len());

        &self.get_ref()[at..]
    }
}

/// How a body ends, as its headers announce it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Framing {
    Length(u64),
    Chunked,
    /// A response only: read until the other side closes.
    Close,
}

/// The 100 Continue owed to a client, shared so that an answer written first can take it back, as Go's server does.
pub(crate) type Continue<'a> = Arc<Mutex<Option<Box<dyn Write + Send + 'a>>>>;

pub(crate) struct Body<'a> {
    source: Box<dyn Source + 'a>,
    framing: Framing,
    left: u64,
    /// A chunk's data is read; its closing CRLF is checked on the next pass, so a read never waits for it.
    check_end: bool,
    done: bool,
    /// A read failed: where the body ends on the wire is lost, so nothing more is read from it.
    broken: bool,
    /// Chunk framing read beyond what the data it carried allows, as Go's chunkedReader counts it.
    excess: u64,
    expects: bool,
    proceed: Option<Continue<'a>>,
    trailers: Headers,
}

impl<'a> Body<'a> {
    pub(crate) fn new(source: Box<dyn Source + 'a>, framing: Framing) -> Body<'a> {
        let left = match framing {
            Framing::Length(length) => length,
            _ => 0,
        };

        Body {
            source,
            framing,
            left,
            check_end: false,
            done: framing == Framing::Length(0),
            broken: false,
            excess: 0,
            expects: false,
            proceed: None,
            trailers: Headers::default(),
        }
    }

    pub(crate) fn expecting(mut self, writer: Box<dyn Write + Send + 'a>) -> Body<'a> {
        self.expects = true;
        self.proceed = Some(Arc::new(Mutex::new(Some(writer))));

        self
    }

    /// Go's server closes after an answer to a client that expected 100-continue and whose body was not read to its end.
    pub(crate) fn expected_unread(&self) -> bool {
        self.expects && !self.done
    }

    pub(crate) fn proceed(&self) -> Option<Continue<'a>> {
        self.proceed.clone()
    }

    pub(crate) fn framing(&self) -> Framing {
        self.framing
    }

    pub(crate) fn done(&self) -> bool {
        self.done
    }

    pub(crate) fn broken(&self) -> bool {
        self.broken
    }

    /// What followed the last chunk; empty until the body is read to its end.
    pub(crate) fn trailers(&self) -> &Headers {
        &self.trailers
    }

    /// Reads the rest up to limit and says whether the body ended within it.
    pub(crate) fn drain(&mut self, limit: u64) -> bool {
        io::copy(&mut self.by_ref().take(limit), &mut io::sink()).is_ok() && self.done
    }

    /// Go's chunkedReader: several chunks fill one read while their headers are already at hand.
    fn read_chunked(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut read = 0;

        while !self.done {
            if self.check_end {
                if read > 0 && self.source.buffered().len() < 2 {
                    break;
                }

                let mut end = [0u8; 2];
                self.source.read_exact(&mut end)?;
                if &end != b"\r\n" {
                    return Err(invalid("malformed chunked encoding"));
                }

                self.check_end = false;
            }

            if self.left == 0 {
                if read > 0 && !self.source.buffered().contains(&b'\n') {
                    break;
                }

                self.begin_chunk()?;
                continue;
            }

            if read == buf.len() {
                break;
            }

            let wanted = (buf.len() - read).min(usize::try_from(self.left).unwrap_or(usize::MAX));
            let got = self.source.read(&mut buf[read..read + wanted])?;
            if got == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }

            read += got;
            self.left -= got as u64;
            self.check_end = self.left == 0;
        }

        Ok(read)
    }

    /// A last chunk of size zero ends the body; the trailer after it is kept.
    fn begin_chunk(&mut self) -> io::Result<()> {
        let line = chunk_line(&mut self.source)?;
        self.excess += line.len() as u64 + 2;

        let end = line.iter().rposition(|&byte| byte != b' ' && byte != b'\t').map_or(0, |at| at + 1);
        let size = line[..end].split(|&byte| byte == b';').next().unwrap_or_default();
        self.left = chunk_size(size)?;

        self.excess = self.excess.saturating_sub(self.left.saturating_mul(2).saturating_add(16));
        if self.excess > MAX_EXCESS {
            return Err(invalid("chunked encoding contains too much non-data"));
        }

        if self.left == 0 {
            self.read_trailers()?;
            self.done = true;
        }

        Ok(())
    }

    /// body.readTrailer: the whole trailer fits in Go's 4 KB read buffer, so an endless one is refused, never stored.
    fn read_trailers(&mut self) -> io::Result<()> {
        let mut left = MAX_LINE;

        loop {
            let mut line = Vec::new();
            self.source.by_ref().take(left as u64).read_until(b'\n', &mut line)?;
            left -= line.len();

            let Some(line) = line.strip_suffix(b"\r\n") else {
                return Err(invalid("suspiciously long trailer after chunked body"));
            };

            if line.is_empty() {
                return Ok(());
            }

            let (name, value) = header_field(line).ok_or_else(|| invalid("malformed trailer"))?;
            self.trailers.add(&name, value);
        }
    }

    fn read_framed(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.framing {
            Framing::Length(_) => {
                let wanted = buf.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
                let read = self.source.read(&mut buf[..wanted])?;
                if read == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }

                self.left -= read as u64;
                self.done = self.left == 0;

                Ok(read)
            }
            Framing::Chunked => self.read_chunked(buf),
            Framing::Close => {
                let read = self.source.read(buf)?;
                self.done = read == 0;

                Ok(read)
            }
        }
    }
}

impl Read for Body<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(proceed) = self.proceed.take() {
            let mut owed = proceed.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(mut writer) = owed.take() {
                writer.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
                writer.flush()?;
            }
        }

        if self.broken {
            return Err(invalid("body already broken"));
        }

        if self.done || buf.is_empty() {
            return Ok(0);
        }

        let read = self.read_framed(buf);
        self.broken = read.is_err();

        read
    }
}

/// readChunkLine: a chunk line ends on CRLF, never a bare LF, and holds no other CR (CVE-2025-22871).
fn chunk_line(source: &mut dyn BufRead) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    source.take(MAX_LINE as u64).read_until(b'\n', &mut line)?;

    if !line.ends_with(b"\n") {
        return Err(if line.len() == MAX_LINE { invalid("header line too long") } else { io::ErrorKind::UnexpectedEof.into() });
    }

    match line.iter().position(|&byte| byte == b'\r') {
        Some(at) if at == line.len() - 2 => {
            line.truncate(at);

            Ok(line)
        }
        Some(_) => Err(invalid("invalid CR in chunked line")),
        None => Err(invalid("chunked line ends with bare LF")),
    }
}

/// parseHexUint: hexadecimal digits only, at most sixteen of them.
fn chunk_size(digits: &[u8]) -> io::Result<u64> {
    if digits.is_empty() || digits.len() > 16 {
        return Err(invalid("malformed chunk length"));
    }

    digits.iter().try_fold(0u64, |size, &digit| {
        let value = (digit as char).to_digit(16).ok_or_else(|| invalid("invalid byte in chunk length"))?;

        Ok(size << 4 | u64::from(value))
    })
}

/// One `Name: value` line as textproto reads it: a token for the name, no control byte but a tab in the value.
fn header_field(line: &[u8]) -> Option<(String, String)> {
    let colon = line.iter().position(|&byte| byte == b':')?;
    let (name, value) = (&line[..colon], line[colon + 1..].trim_ascii());

    if name.is_empty() || !name.iter().copied().all(token_byte) || value.iter().any(|&byte| byte == 0x7f || (byte < 0x20 && byte != b'\t'))
    {
        return None;
    }

    Some((String::from_utf8_lossy(name).into_owned(), String::from_utf8_lossy(value).into_owned()))
}
