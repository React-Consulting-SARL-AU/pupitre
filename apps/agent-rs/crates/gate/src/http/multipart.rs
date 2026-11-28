//! The values of a multipart/form-data body as Go's Request.ParseMultipartForm reads them: files are counted, never kept.

use std::io::{self, Read};

use super::canonical;
use super::media::parse_media_type;

/// Go's defaultMaxMemory, and the 10 MB ReadForm allows on top of it for values.
const MAX_MEMORY: i64 = 32 << 20;
const VALUE_ALLOWANCE: i64 = 10 << 20;

const MAX_PARTS: usize = 1000;
const MAX_HEADERS: i64 = 10000;
const PEEK: usize = 4096;
const MAP_ENTRY_OVERHEAD: i64 = 200;
const FILE_HEADER_SIZE: i64 = 100;

/// None where Go's ReadForm fails, which leaves the form empty.
pub(crate) fn form_values(content_type: &str, body: &mut dyn Read) -> Option<Vec<(String, String)>> {
    let media = parse_media_type(content_type)?;
    if media.kind != "multipart/form-data" {
        return None;
    }

    let boundary = media.params?.remove("boundary")?;
    if boundary.is_empty() {
        return None;
    }

    Reader::new(body, &boundary).values()
}

struct Reader<'a> {
    source: &'a mut dyn Read,
    buffer: Vec<u8>,
    at: usize,
    ended: bool,
    nl: Vec<u8>,
    dash_boundary: Vec<u8>,
    parts_read: usize,
}

struct Part {
    headers: Vec<(String, String)>,
}

impl<'a> Reader<'a> {
    fn new(source: &'a mut dyn Read, boundary: &str) -> Reader<'a> {
        Reader {
            source,
            buffer: Vec::new(),
            at: 0,
            ended: false,
            nl: b"\r\n".to_vec(),
            dash_boundary: format!("--{boundary}").into_bytes(),
            parts_read: 0,
        }
    }

    fn values(mut self) -> Option<Vec<(String, String)>> {
        let mut values = Vec::new();
        let mut budget = MAX_MEMORY + VALUE_ALLOWANCE;
        let mut file_budget = MAX_MEMORY;
        let mut headers_left = MAX_HEADERS;
        let mut parts_left = MAX_PARTS;

        while let Some(part) = self.next_part(budget, headers_left)? {
            if parts_left == 0 {
                return None;
            }
            parts_left -= 1;

            let (disposition, name, filename) = part.disposition();
            if disposition != "form-data" || name.is_empty() {
                self.skip_part()?;
                continue;
            }

            budget -= name.len() as i64 + MAP_ENTRY_OVERHEAD;
            if budget < 0 {
                return None;
            }

            let quoted = part.header("Content-Transfer-Encoding").eq_ignore_ascii_case("quoted-printable");

            if filename.is_empty() {
                let raw = self.part_bytes(budget + 1)?;
                let value = if quoted { quoted_printable(&raw) } else { raw };

                budget -= value.len() as i64;
                if budget < 0 {
                    return None;
                }

                values.push((name, String::from_utf8_lossy(&value).into_owned()));
                continue;
            }

            budget -= part.header_size() + MAP_ENTRY_OVERHEAD + FILE_HEADER_SIZE;
            if budget < 0 {
                return None;
            }
            headers_left -= part.headers.len() as i64;

            let size = self.skip_part()? as i64;
            if size <= file_budget {
                file_budget -= size;
                budget -= size;
            }
        }

        Some(values)
    }

    fn buffered(&self) -> &[u8] {
        &self.buffer[self.at..]
    }

    /// Reads more into the buffer; false once the source is spent.
    fn fill(&mut self) -> Option<bool> {
        if self.ended {
            return Some(false);
        }

        if self.at > 0 {
            self.buffer.drain(..self.at);
            self.at = 0;
        }

        let mut chunk = [0u8; PEEK];
        match self.source.read(&mut chunk) {
            Ok(0) => {
                self.ended = true;
                Some(false)
            }
            Ok(read) => {
                self.buffer.extend_from_slice(&chunk[..read]);
                Some(true)
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Some(true),
            Err(_) => None,
        }
    }

    /// A line up to its newline, or what is left before the end; None once it outgrows limit, so a line without end is never kept.
    fn line(&mut self, limit: usize) -> Option<(Vec<u8>, bool)> {
        let mut searched = 0;

        loop {
            if let Some(end) = self.buffered()[searched..].iter().position(|&byte| byte == b'\n') {
                let end = searched + end;
                let line = self.buffered()[..=end].to_vec();
                self.at += end + 1;
                return Some((line, true));
            }

            searched = self.buffered().len();
            if searched >= limit {
                return None;
            }

            if !self.fill()? {
                let line = self.buffered().to_vec();
                self.at = self.buffer.len();
                return Some((line, false));
            }
        }
    }

    fn next_part(&mut self, header_budget: i64, headers_left: i64) -> Option<Option<Part>> {
        let mut expect_new_part = false;

        loop {
            let (line, complete) = self.line(PEEK)?;

            if !complete && self.final_boundary(&line) {
                return Some(None);
            }

            if !complete {
                return None;
            }

            if self.delimiter_line(&line) {
                self.parts_read += 1;
                return self.headers(header_budget, headers_left).map(Some);
            }

            if self.final_boundary(&line) {
                return Some(None);
            }

            if expect_new_part {
                return None;
            }

            if self.parts_read == 0 {
                continue;
            }

            if line == self.nl {
                expect_new_part = true;
                continue;
            }

            return None;
        }
    }

    fn final_boundary(&self, line: &[u8]) -> bool {
        let Some(rest) = line.strip_prefix(self.dash_boundary.as_slice()).and_then(|rest| rest.strip_prefix(b"--")) else {
            return false;
        };

        let rest = skip_lwsp(rest);
        rest.is_empty() || rest == self.nl.as_slice()
    }

    fn delimiter_line(&mut self, line: &[u8]) -> bool {
        let Some(rest) = line.strip_prefix(self.dash_boundary.as_slice()) else {
            return false;
        };

        let rest = skip_lwsp(rest);
        if self.parts_read == 0 && rest == b"\n" {
            self.nl = b"\n".to_vec();
        }

        rest == self.nl.as_slice()
    }

    /// textproto's MIME header block, up to its blank line.
    fn headers(&mut self, mut budget: i64, mut headers_left: i64) -> Option<Part> {
        let mut headers: Vec<(String, String)> = Vec::new();

        loop {
            let (line, complete) = self.line(usize::try_from(budget).unwrap_or(0))?;
            if !complete {
                return None;
            }

            let text = String::from_utf8_lossy(&line);
            let text = text.trim_end_matches(['\r', '\n']);
            if text.is_empty() {
                return Some(Part { headers });
            }

            if text.starts_with([' ', '\t']) {
                let (_, value) = headers.last_mut()?;
                value.push(' ');
                value.push_str(text.trim());
                continue;
            }

            let (key, value) = text.split_once(':')?;
            if key.is_empty() || key.ends_with([' ', '\t']) {
                return None;
            }

            budget -= (key.len() + value.len()) as i64;
            headers_left -= 1;
            if budget < 0 || headers_left < 0 {
                return None;
            }

            headers.push((canonical(key), value.trim().to_string()));
        }
    }

    /// The part's bytes up to its closing delimiter, at most limit of them kept.
    fn part_bytes(&mut self, limit: i64) -> Option<Vec<u8>> {
        let mut kept = Vec::new();
        self.each_piece(|piece| {
            let room = usize::try_from(limit).unwrap_or(0).saturating_sub(kept.len());
            kept.extend_from_slice(&piece[..piece.len().min(room)]);
        })?;

        Some(kept)
    }

    fn skip_part(&mut self) -> Option<usize> {
        let mut size = 0;
        self.each_piece(|piece| size += piece.len())?;

        Some(size)
    }

    /// partReader: hands over what lies before the next delimiter, never the delimiter itself.
    fn each_piece(&mut self, mut take: impl FnMut(&[u8])) -> Option<()> {
        let mut total = 0usize;
        let mut nl_dash = self.nl.clone();
        nl_dash.extend_from_slice(&self.dash_boundary);

        loop {
            let (usable, done) = scan(self.buffered(), &self.dash_boundary, &nl_dash, total, self.ended);

            if usable > 0 {
                take(&self.buffered()[..usable]);
                self.at += usable;
                total += usable;
            }

            match done {
                Scan::End => return Some(()),
                Scan::Broken => return None,
                Scan::More if usable == 0 => {
                    if !self.fill()? && self.buffered().is_empty() {
                        return None;
                    }
                }
                Scan::More => {}
            }
        }
    }
}

#[derive(PartialEq, Eq)]
enum Scan {
    More,
    End,
    Broken,
}

/// scanUntilBoundary: how many buffered bytes belong to the part, and whether its end is in sight.
fn scan(buffer: &[u8], dash_boundary: &[u8], nl_dash: &[u8], total: usize, ended: bool) -> (usize, Scan) {
    let unexpected = if ended { Scan::Broken } else { Scan::More };

    if total == 0 && buffer.starts_with(dash_boundary) {
        match after_prefix(buffer, dash_boundary, ended) {
            Matched::No => return (dash_boundary.len(), Scan::More),
            Matched::Unsure => return (0, Scan::More),
            Matched::Yes => return (0, Scan::End),
        }
    }

    if total == 0 && dash_boundary.starts_with(buffer) {
        return (0, unexpected);
    }

    if let Some(at) = buffer.windows(nl_dash.len()).position(|window| window == nl_dash) {
        return match after_prefix(&buffer[at..], nl_dash, ended) {
            Matched::No => (at + nl_dash.len(), Scan::More),
            Matched::Unsure => (at, Scan::More),
            Matched::Yes => (at, Scan::End),
        };
    }

    if nl_dash.starts_with(buffer) {
        return (0, unexpected);
    }

    if let Some(at) = buffer.iter().rposition(|&byte| byte == nl_dash[0])
        && nl_dash.starts_with(&buffer[at..])
    {
        return (at, Scan::More);
    }

    (buffer.len(), if ended { Scan::Broken } else { Scan::More })
}

enum Matched {
    No,
    Unsure,
    Yes,
}

fn after_prefix(buffer: &[u8], prefix: &[u8], ended: bool) -> Matched {
    if buffer.len() == prefix.len() {
        return if ended { Matched::Yes } else { Matched::Unsure };
    }

    match buffer[prefix.len()] {
        b' ' | b'\t' | b'\r' | b'\n' => Matched::Yes,
        b'-' if buffer.len() == prefix.len() + 1 => {
            if ended {
                Matched::No
            } else {
                Matched::Unsure
            }
        }
        b'-' if buffer[prefix.len() + 1] == b'-' => Matched::Yes,
        _ => Matched::No,
    }
}

fn skip_lwsp(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().position(|&byte| byte != b' ' && byte != b'\t').unwrap_or(bytes.len());

    &bytes[start..]
}

impl Part {
    fn header(&self, name: &str) -> &str {
        let name = canonical(name);

        self.headers.iter().find(|(key, _)| *key == name).map(|(_, value)| value.as_str()).unwrap_or_default()
    }

    /// FormName and FileName: a disposition Go cannot parse names nothing.
    fn disposition(&self) -> (String, String, String) {
        let Some(media) = parse_media_type(self.header("Content-Disposition")) else {
            return (String::new(), String::new(), String::new());
        };

        let param = |key: &str| media.params.as_ref().and_then(|params| params.get(key)).cloned().unwrap_or_default();

        (media.kind.clone(), param("name"), param("filename"))
    }

    /// mimeHeaderSize.
    fn header_size(&self) -> i64 {
        let mut names: Vec<&str> = self.headers.iter().map(|(key, _)| key.as_str()).collect();
        names.sort_unstable();
        names.dedup();

        400 + names.iter().map(|name| name.len() as i64 + 200).sum::<i64>()
            + self.headers.iter().map(|(_, value)| value.len() as i64).sum::<i64>()
    }
}

/// mime/quotedprintable: soft breaks dropped, hard ones kept as sent, an "=" before no hex digits taken literally.
fn quoted_printable(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());

    for line in raw.split_inclusive(|&byte| byte == b'\n') {
        let newline: &[u8] = if line.ends_with(b"\r\n") {
            b"\r\n"
        } else if line.ends_with(b"\n") {
            b"\n"
        } else {
            b""
        };

        let end = line.iter().rposition(|&byte| !matches!(byte, b' ' | b'\t' | b'\r' | b'\n')).map_or(0, |at| at + 1);
        let (body, soft) = match line[..end].strip_suffix(b"=") {
            Some(body) => (body, true),
            None => (&line[..end], false),
        };

        let mut at = 0;
        while at < body.len() {
            let hex = |at: usize| body.get(at).and_then(|&byte| (byte as char).to_digit(16));
            if body[at] == b'='
                && let (Some(high), Some(low)) = (hex(at + 1), hex(at + 2))
            {
                out.push((high * 16 + low) as u8);
                at += 3;
                continue;
            }

            out.push(body[at]);
            at += 1;
        }

        if !soft {
            out.extend_from_slice(newline);
        }
    }

    out
}

#[cfg(test)]
mod tests;
