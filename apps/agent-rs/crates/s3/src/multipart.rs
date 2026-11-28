use std::io::{self, Read};

use sha2::{Digest, Sha256};

use crate::client::{Call, Client, Uploaded};
use crate::error::{self, Error, UploadError};
use crate::sign::{self, UNSIGNED_PAYLOAD};
use crate::xml::{Element, escape_text};

const MAX_PARTS: usize = 10_000;

/// S3 copies up to 5 GiB in one call; beyond that, in 1 GiB ranges.
const SINGLE_COPY_LIMIT: i64 = 5 << 30;
const COPY_PART_BYTES: i64 = 1 << 30;

struct Completed {
    number: usize,
    etag: String,
}

struct Multipart<'a> {
    client: &'a Client,
    key: &'a str,
    id: String,
    parts: Vec<Completed>,
}

impl Client {
    /// One PUT when the stream fits a part, a multipart upload of equal parts otherwise, aborted if anything fails.
    pub fn upload(&self, key: &str, source: &mut dyn Read) -> Result<Uploaded, UploadError> {
        let mut digest = Sha256::new();
        let mut buffer = vec![0; self.part_bytes()];

        let (read, full) = read_full(source, &mut buffer).map_err(UploadError::Source)?;
        if !full {
            digest.update(&buffer[..read]);
            self.put(key, &buffer[..read], "")?;

            return Ok(Uploaded { bytes: read as i64, sha256: sign::hex(&digest.finalize()) });
        }

        let mut upload = self.begin(key)?;

        let total = match upload.send(source, &mut buffer, read, &mut digest) {
            Ok(total) => total,
            Err(failure) => {
                upload.abort();

                return Err(failure);
            }
        };

        if let Err(failure) = upload.complete(total) {
            upload.abort();

            return Err(failure.into());
        }

        Ok(Uploaded { bytes: total, sha256: sign::hex(&digest.finalize()) })
    }

    pub fn copy(&self, source: &str, destination: &str, size: i64) -> Result<(), Error> {
        let copy_source = self.copy_source(source);

        if size <= SINGLE_COPY_LIMIT {
            let answer = self.exchange(&Call::new("CopyObject", "PUT", destination).header("X-Amz-Copy-Source", &copy_source))?;

            return match error::embedded("CopyObject", &answer.body) {
                Some(failure) => Err(failure),
                None => Ok(()),
            };
        }

        let mut upload = self.begin(destination)?;

        if let Err(failure) = upload.copy_ranges(&copy_source, size).and_then(|()| upload.complete(size)) {
            upload.abort();

            return Err(failure);
        }

        Ok(())
    }

    fn begin<'a>(&'a self, key: &'a str) -> Result<Multipart<'a>, Error> {
        let created = self.decode(&Call::new("CreateMultipartUpload", "POST", key).query(&[("uploads", "")]))?;

        let id = created.text_of("UploadId");
        if id.is_empty() {
            return Err(Error { op: "CreateMultipartUpload", status: 200, code: "NoUploadId".into(), ..Error::default() });
        }

        Ok(Multipart { client: self, key, id, parts: Vec::new() })
    }

    fn copy_source(&self, key: &str) -> String {
        let escaped = sign::escape(key, false);

        format!("/{}/{}", sign::escape(&self.bucket, true), escaped.strip_prefix('/').unwrap_or(&escaped))
    }
}

impl Multipart<'_> {
    fn send(&mut self, source: &mut dyn Read, buffer: &mut [u8], mut read: usize, digest: &mut Sha256) -> Result<i64, UploadError> {
        let mut total = 0;
        let mut number = 1;

        loop {
            if number > MAX_PARTS {
                return Err(UploadError::TooLarge);
            }

            digest.update(&buffer[..read]);
            total += read as i64;

            self.part(number, &buffer[..read])?;

            match read_full(source, buffer).map_err(UploadError::Source)? {
                (0, _) => return Ok(total),
                (next, _) => read = next,
            }

            number += 1;
        }
    }

    fn part(&mut self, number: usize, body: &[u8]) -> Result<(), Error> {
        let call = Call::new("UploadPart", "PUT", self.key)
            .query(&[("partNumber", &number.to_string()), ("uploadId", &self.id)])
            .body(body, UNSIGNED_PAYLOAD.to_string());

        let answer = self.client.exchange(&call)?;
        self.parts.push(Completed { number, etag: answer.etag });

        Ok(())
    }

    fn complete(&mut self, total: i64) -> Result<(), Error> {
        let mut body = String::from("<CompleteMultipartUpload>");
        for part in &self.parts {
            body.push_str(&format!("<Part><PartNumber>{}</PartNumber><ETag>{}</ETag></Part>", part.number, escape_text(&part.etag)));
        }
        body.push_str("</CompleteMultipartUpload>");

        let call = Call::new("CompleteMultipartUpload", "POST", self.key)
            .query(&[("uploadId", &self.id)])
            .header("Content-Type", "application/xml")
            .body(body.as_bytes(), sign::hash_hex(body.as_bytes()));

        match self.client.exchange(&call) {
            Err(failure) if self.landed(&failure, total) => Ok(()),
            Err(failure) => Err(failure),
            Ok(answer) => match error::embedded("CompleteMultipartUpload", &answer.body) {
                Some(failure) => Err(failure),
                None => Ok(()),
            },
        }
    }

    /// A retried completion whose first answer was lost finds NoSuchUpload, yet the whole object is under its key.
    fn landed(&self, failure: &Error, total: i64) -> bool {
        failure.code == "NoSuchUpload" && self.client.size(self.key).is_ok_and(|size| size == total)
    }

    fn abort(&self) {
        let _ = self.client.abort(self.key, &self.id);
    }

    fn copy_ranges(&mut self, copy_source: &str, size: i64) -> Result<(), Error> {
        let mut start = 0;
        let mut number = 1;

        while start < size {
            let end = (start + COPY_PART_BYTES).min(size) - 1;

            let call = Call::new("UploadPartCopy", "PUT", self.key)
                .query(&[("partNumber", &number.to_string()), ("uploadId", &self.id)])
                .header("X-Amz-Copy-Source", copy_source)
                .header("X-Amz-Copy-Source-Range", &format!("bytes={start}-{end}"));

            let answer = self.client.exchange(&call)?;

            if let Some(failure) = error::embedded("UploadPartCopy", &answer.body) {
                return Err(failure);
            }

            let copied = Element::parse(&answer.body).map_err(|cause| Error {
                op: "UploadPartCopy",
                status: 200,
                cause: Some(cause),
                ..Error::default()
            })?;

            self.parts.push(Completed { number, etag: copied.text_of("ETag") });
            start += COPY_PART_BYTES;
            number += 1;
        }

        Ok(())
    }
}

/// io.ReadFull: how much was read, and whether the buffer filled before the stream ended.
fn read_full(source: &mut dyn Read, buffer: &mut [u8]) -> io::Result<(usize, bool)> {
    let mut read = 0;

    while read < buffer.len() {
        match source.read(&mut buffer[read..]) {
            Ok(0) => return Ok((read, false)),
            Ok(count) => read += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }

    Ok((read, true))
}
