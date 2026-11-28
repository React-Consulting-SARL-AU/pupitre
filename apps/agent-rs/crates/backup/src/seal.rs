use std::io::{self, BufRead, BufReader, Read, Write};
use std::{error, fmt};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use contract::BACKUP;
use curve25519_dalek::MontgomeryPoint;
use hkdf::Hkdf;
use sha2::Sha256;

use crate::read_full;

mod key;

pub use key::{Identity, decode_key, derive, normalize, recipient_of};

const MAGIC_BYTES: usize = 8;
const PUBLIC_KEY_BYTES: usize = 32;
const NONCE_PREFIX_BYTES: usize = 8;
const KEY_BYTES: usize = 32;

const FINAL: &[u8] = &[1];
const NOT_FINAL: &[u8] = &[0];

#[derive(Debug, PartialEq, Eq)]
pub enum SealError {
    NotABackup,
    ChunkSize,
    ShortChunk,
    DoesNotOpen,
    HeaderOnly,
    TooManyChunks,
    KeySize,
    Decomposed,
    LowOrder,
    Salt(String),
}

impl fmt::Display for SealError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SealError::NotABackup => f.write_str("the file is not a Pupitre backup"),
            SealError::ChunkSize => f.write_str("the chunk size is out of bounds"),
            SealError::ShortChunk => f.write_str("a chunk is shorter than its tag"),
            SealError::DoesNotOpen => f.write_str("a chunk does not open: wrong key, or the file was altered or cut"),
            SealError::HeaderOnly => f.write_str("the file ends after its header"),
            SealError::TooManyChunks => f.write_str("the file holds more chunks than a counter numbers"),
            SealError::KeySize => f.write_str("a backup key is 32 bytes, base64"),
            SealError::Decomposed => f.write_str("the passphrase holds a combining mark this tool cannot compose"),
            SealError::LowOrder => f.write_str("crypto/ecdh: bad X25519 remote ECDH input: low order point"),
            SealError::Salt(cause) => write!(f, "salt: {cause}"),
        }
    }
}

impl error::Error for SealError {}

impl From<SealError> for io::Error {
    fn from(error: SealError) -> io::Error {
        io::Error::other(error)
    }
}

/// The seal refusal behind an I/O error, so a caller tells a wrong key or a cut file from a broken disk.
pub fn refusal(error: &io::Error) -> Option<&SealError> {
    error.get_ref()?.downcast_ref()
}

/// Fix what a real seal draws at random; only the fixtures set them.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub ephemeral_private_key: Option<[u8; KEY_BYTES]>,
    pub nonce_prefix: Option<[u8; NONCE_PREFIX_BYTES]>,
    pub chunk_bytes: usize,
}

pub struct Writer<W: Write> {
    out: W,
    cipher: Aes256Gcm,
    prefix: [u8; NONCE_PREFIX_BYTES],
    buffer: Vec<u8>,
    chunk: usize,
    counter: u32,
    closed: bool,
}

impl<W: Write> Writer<W> {
    pub fn new(mut out: W, recipient: &[u8], options: Options) -> io::Result<Writer<W>> {
        let chunk = if options.chunk_bytes == 0 { BACKUP.container.chunk_bytes } else { options.chunk_bytes };
        if !(BACKUP.container.min_chunk_bytes..=BACKUP.container.max_chunk_bytes).contains(&chunk) {
            return Err(SealError::ChunkSize.into());
        }

        let ephemeral = match options.ephemeral_private_key {
            Some(fixed) => fixed,
            None => random()?,
        };

        let prefix = match options.nonce_prefix {
            Some(fixed) => fixed,
            None => random()?,
        };

        let mut header = Vec::with_capacity(BACKUP.container.header_bytes);
        header.extend_from_slice(BACKUP.container.magic.as_bytes());
        header.extend_from_slice(&MontgomeryPoint::mul_base_clamped(ephemeral).to_bytes());
        header.extend_from_slice(&prefix);
        header.extend_from_slice(&(chunk as u32).to_be_bytes());

        let peer: [u8; PUBLIC_KEY_BYTES] = recipient.try_into().map_err(|_| SealError::KeySize)?;
        let shared = agree(ephemeral, peer).ok_or(SealError::LowOrder)?;
        let cipher = chunk_cipher(&shared, &header);

        out.write_all(&header)?;

        Ok(Writer { out, cipher, prefix, buffer: Vec::with_capacity(chunk), chunk, counter: 0, closed: false })
    }

    /// Seals the last chunk, which always holds less than a full one, possibly nothing.
    pub fn close(&mut self) -> io::Result<()> {
        if self.closed {
            return Ok(());
        }

        self.closed = true;

        self.flush_chunk(FINAL)
    }

    fn flush_chunk(&mut self, aad: &[u8]) -> io::Result<()> {
        if self.counter == u32::MAX {
            return Err(SealError::TooManyChunks.into());
        }

        let sealed = self
            .cipher
            .encrypt(&nonce(&self.prefix, self.counter), Payload { msg: &self.buffer, aad })
            .map_err(|_| io::Error::other("AES-GCM refused to seal a chunk"))?;

        self.counter += 1;
        self.buffer.clear();

        self.out.write_all(&sealed)
    }
}

/// A full chunk is never the last one: the last always holds less, possibly nothing.
impl<W: Write> Write for Writer<W> {
    fn write(&mut self, mut data: &[u8]) -> io::Result<usize> {
        let mut written = 0;

        while !data.is_empty() {
            let taken = (self.chunk - self.buffer.len()).min(data.len());

            self.buffer.extend_from_slice(&data[..taken]);
            data = &data[taken..];
            written += taken;

            if self.buffer.len() == self.chunk {
                self.flush_chunk(NOT_FINAL)?;
            }
        }

        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

pub struct Reader<R: Read> {
    input: BufReader<R>,
    cipher: Aes256Gcm,
    prefix: [u8; NONCE_PREFIX_BYTES],
    sealed: Vec<u8>,
    pending: Vec<u8>,
    offset: usize,
    counter: u32,
    done: bool,
}

impl<R: Read> Reader<R> {
    /// Only the last chunk is sealed as final and it is always present, so a file cut at a chunk boundary does not open.
    pub fn new(input: R, private: &[u8]) -> io::Result<Reader<R>> {
        let mut input = BufReader::new(input);

        let mut header = vec![0; BACKUP.container.header_bytes];
        if !matches!(read_full(&mut input, &mut header), Ok((_, true))) || &header[..MAGIC_BYTES] != BACKUP.container.magic.as_bytes() {
            return Err(SealError::NotABackup.into());
        }

        let size_at = MAGIC_BYTES + PUBLIC_KEY_BYTES + NONCE_PREFIX_BYTES;
        let chunk = u32::from_be_bytes(header[size_at..size_at + 4].try_into().expect("four bytes")) as usize;
        if !(BACKUP.container.min_chunk_bytes..=BACKUP.container.max_chunk_bytes).contains(&chunk) {
            return Err(SealError::ChunkSize.into());
        }

        let key: [u8; KEY_BYTES] = private.try_into().map_err(|_| SealError::KeySize)?;
        let ephemeral: [u8; PUBLIC_KEY_BYTES] = header[MAGIC_BYTES..MAGIC_BYTES + PUBLIC_KEY_BYTES].try_into().expect("32 bytes");

        let shared = agree(key, ephemeral).ok_or(SealError::DoesNotOpen)?;
        let cipher = chunk_cipher(&shared, &header);
        let prefix = header[MAGIC_BYTES + PUBLIC_KEY_BYTES..size_at].try_into().expect("8 bytes");

        Ok(Reader {
            input,
            cipher,
            prefix,
            sealed: vec![0; chunk + BACKUP.container.tag_bytes],
            pending: Vec::new(),
            offset: 0,
            counter: 0,
            done: false,
        })
    }

    /// A full-sized chunk at the end of the file was sealed as not final, so it does not open as final.
    fn next_chunk(&mut self) -> io::Result<()> {
        let (read, full) = read_full(&mut self.input, &mut self.sealed)?;

        match (read, full) {
            (0, false) if self.counter == 0 => return Err(SealError::HeaderOnly.into()),
            (0, false) => return Err(SealError::DoesNotOpen.into()),
            (_, false) => self.done = true,
            (_, true) => self.done = self.input.fill_buf()?.is_empty(),
        }

        if read < BACKUP.container.tag_bytes {
            return Err(SealError::ShortChunk.into());
        }

        let aad = if self.done { FINAL } else { NOT_FINAL };
        let opened = self
            .cipher
            .decrypt(&nonce(&self.prefix, self.counter), Payload { msg: &self.sealed[..read], aad })
            .map_err(|_| SealError::DoesNotOpen)?;

        if self.counter == u32::MAX {
            return Err(SealError::TooManyChunks.into());
        }

        self.counter += 1;
        self.pending = opened;
        self.offset = 0;

        Ok(())
    }
}

impl<R: Read> Read for Reader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.offset == self.pending.len() {
            if self.done {
                return Ok(0);
            }

            self.next_chunk()?;
        }

        let copied = out.len().min(self.pending.len() - self.offset);
        out[..copied].copy_from_slice(&self.pending[self.offset..self.offset + copied]);
        self.offset += copied;

        Ok(copied)
    }
}

/// X25519, refusing the all-zero secret a low-order point yields, as crypto/ecdh does.
fn agree(private: [u8; KEY_BYTES], public: [u8; PUBLIC_KEY_BYTES]) -> Option<[u8; 32]> {
    let shared = MontgomeryPoint(public).mul_clamped(private).to_bytes();

    (shared != [0; 32]).then_some(shared)
}

fn chunk_cipher(shared: &[u8], header: &[u8]) -> Aes256Gcm {
    let mut key = [0; KEY_BYTES];
    Hkdf::<Sha256>::new(Some(header), shared)
        .expand(BACKUP.container.info.as_bytes(), &mut key)
        .expect("32 bytes is a valid HKDF-SHA256 length");

    Aes256Gcm::new(&key.into())
}

fn nonce(prefix: &[u8; NONCE_PREFIX_BYTES], counter: u32) -> Nonce<aes_gcm::aead::consts::U12> {
    let mut nonce = [0; 12];
    nonce[..NONCE_PREFIX_BYTES].copy_from_slice(prefix);
    nonce[NONCE_PREFIX_BYTES..].copy_from_slice(&counter.to_be_bytes());

    nonce.into()
}

fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;

    Ok(bytes)
}

#[cfg(test)]
mod tests;
