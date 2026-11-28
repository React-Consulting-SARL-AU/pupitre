use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::Duration;

use contract::BackupPart;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};

use core_modules::backup::storage_refused;

use crate::manifest::corrupt;
use crate::seal;

const PART_FLOOR: Duration = Duration::from_secs(10 * 60);
/// Slower means stalled: the restore lets go of the run lock rather than hold it forever.
const SLOWEST_BYTES_PER_SECOND: u64 = 256 << 10;

/// Gzip inside the seal: what `produce` writes is compressed, then sealed for the recipient.
pub fn seal_part<E: From<io::Error>>(
    out: &mut dyn Write,
    recipient: &[u8],
    produce: impl FnOnce(&mut dyn Write) -> Result<(), E>,
) -> Result<(), E> {
    let mut sealer = seal::Writer::new(out, recipient, seal::Options::default())?;
    let mut zipped = GzEncoder::new(&mut sealer, Compression::default());

    produce(&mut zipped)?;
    zipped.finish()?;

    Ok(sealer.close()?)
}

#[derive(Debug)]
pub enum StreamError<E> {
    Producer(E),
    Upload(s3::UploadError),
}

/// Seals what `produce` writes and uploads it as it comes; a producer that fails aborts the upload, its error first.
pub fn upload_sealed<E: From<io::Error> + Send>(
    client: &s3::Client,
    key: &str,
    recipient: &[u8],
    produce: impl FnOnce(&mut dyn Write) -> Result<(), E> + Send,
) -> Result<s3::Uploaded, StreamError<E>> {
    let (mut writer, mut reader) = pipe();
    let stopped = writer.stopped.clone();

    std::thread::scope(|scope| {
        let producer = scope.spawn(move || {
            let produced = seal_part(&mut writer, recipient, produce);
            writer.end(produced.is_ok());

            produced
        });

        let uploaded = client.upload(key, &mut reader);
        drop(reader);

        match producer.join().expect("the producer does not panic") {
            Err(failure) if !stopped.load(Ordering::SeqCst) => Err(StreamError::Producer(failure)),
            _ => uploaded.map_err(StreamError::Upload),
        }
    })
}

/// Hands a producer that wants a writer of its own (a database dump) the borrowed `out`, through a pipe a scoped thread fills.
pub fn feed<E: From<io::Error> + Send>(
    out: &mut dyn Write,
    produce: impl FnOnce(Box<dyn Write + Send>) -> Result<(), E> + Send,
) -> Result<(), E> {
    let (writer, mut reader) = pipe();
    let lent = writer.clone();

    std::thread::scope(|scope| {
        let producer = scope.spawn(move || {
            let produced = produce(Box::new(lent));
            writer.end(produced.is_ok());

            produced
        });

        let copied = io::copy(&mut reader, out);
        drop(reader);

        producer.join().expect("the producer does not panic")?;

        copied.map(drop).map_err(E::from)
    })
}

const PIPE_DEPTH: usize = 4;

/// io.Pipe with a little room: the reader sees the writer's end, or an error when it gave up.
fn pipe() -> (PipeWriter, PipeReader) {
    let (sender, receiver) = sync_channel(PIPE_DEPTH);

    (PipeWriter { sender, stopped: Arc::default() }, PipeReader { receiver, chunk: Vec::new(), offset: 0, ended: false })
}

#[derive(Clone)]
struct PipeWriter {
    sender: SyncSender<Option<Vec<u8>>>,
    /// Set when a write found the reader gone: the producer's failure is then the upload's doing.
    stopped: Arc<AtomicBool>,
}

impl PipeWriter {
    fn end(self, whole: bool) {
        if whole {
            let _ = self.sender.send(None);
        }
    }
}

impl Write for PipeWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.sender.send(Some(data.to_vec())).is_err() {
            self.stopped.store(true, Ordering::SeqCst);

            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "the upload stopped"));
        }

        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct PipeReader {
    receiver: Receiver<Option<Vec<u8>>>,
    chunk: Vec<u8>,
    offset: usize,
    ended: bool,
}

impl Read for PipeReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.offset == self.chunk.len() {
            if self.ended {
                return Ok(0);
            }

            match self.receiver.recv() {
                Ok(Some(chunk)) => (self.chunk, self.offset) = (chunk, 0),
                Ok(None) => self.ended = true,
                Err(_) => return Err(io::Error::other("the producer of the part failed")),
            }
        }

        let copied = out.len().min(self.chunk.len() - self.offset);
        out[..copied].copy_from_slice(&self.chunk[self.offset..self.offset + copied]);
        self.offset += copied;

        Ok(copied)
    }
}

/// The plaintext of a sealed part: opened with the private key, then unzipped.
pub fn open_part<R: Read>(sealed: R, private: &[u8]) -> io::Result<GzDecoder<seal::Reader<R>>> {
    Ok(GzDecoder::new(seal::Reader::new(sealed, private)?))
}

/// Reading through also proves every sealed chunk and the gzip trailer whole.
pub fn measure<R: Read>(sealed: R, private: &[u8], key: &str) -> Result<u64, protocol::Error> {
    let broken = |error: io::Error| corrupt(i18n::t!("backup.corrupt.part", key, error.to_string()));

    io::copy(&mut open_part(sealed, private).map_err(broken)?, &mut io::sink()).map_err(broken)
}

/// An object longer than the manifest says is not the part: past its length, not one more byte lands in `into`.
pub fn download(client: &s3::Client, key: &str, part: &BackupPart, into: &mut dyn Write) -> Result<(), protocol::Error> {
    let body = match client.get(&format!("{key}/{}", part.key), part_deadline(part.bytes)) {
        Err(error) if error.kind() == s3::Kind::NoKey => return Err(corrupt(i18n::t!("backup.corrupt.absent", &part.key))),
        outcome => outcome.map_err(|error| storage_refused(&error))?,
    };

    let mut digest = Sha256::new();
    let mut copied = 0;
    let mut limited = body.take(part.bytes.max(0) as u64 + 1);
    let mut buffer = vec![0; 64 << 10];

    loop {
        let read = match limited.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(storage_refused(&error)),
        };

        into.write_all(&buffer[..read]).map_err(|error| storage_refused(&error))?;
        digest.update(&buffer[..read]);
        copied += read as i64;
    }

    if copied != part.bytes || crate::archive::hex(&digest.finalize()) != part.sha256 {
        return Err(corrupt(i18n::t!("backup.corrupt.digest", &part.key)));
    }

    Ok(())
}

pub fn part_deadline(bytes: i64) -> Duration {
    PART_FLOOR + Duration::from_secs(bytes.max(0) as u64 / SLOWEST_BYTES_PER_SECOND)
}

#[cfg(test)]
mod tests;
