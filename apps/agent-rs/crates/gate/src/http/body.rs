use std::io::{self, BufRead, BufReader, Cursor, Read, Write};
use std::sync::{Arc, Mutex};

use super::{Headers, invalid, read_line};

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
        let line = read_line(&mut self.source)?;
        let size = line.split(';').next().unwrap_or_default().trim();

        self.left = u64::from_str_radix(size, 16).map_err(|_| invalid("malformed chunked encoding"))?;

        if self.left == 0 {
            loop {
                let line = read_line(&mut self.source)?;
                if line.is_empty() {
                    break;
                }

                let (name, value) = line.split_once(':').ok_or_else(|| invalid("malformed trailer"))?;
                self.trailers.add(name, value.trim());
            }

            self.done = true;
        }

        Ok(())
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

        if self.done || buf.is_empty() {
            return Ok(0);
        }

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
