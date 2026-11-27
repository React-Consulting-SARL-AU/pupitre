use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::run::Artefacts;

/// A feed is a few kilobytes: anything past this is not a feed.
const FEED_CAP: u64 = 1024 * 1024;

const CHUNK: usize = 64 * 1024;

pub struct HttpResponse {
    pub status: u16,
    pub body: Box<dyn Read>,
}

/// One GET, from byte `from` (a `Range` header when it is above zero); the transport lives behind this.
pub trait Http {
    fn get(&self, url: &str, from: u64) -> Result<HttpResponse, String>;
}

pub struct Downloader<H: Http> {
    http: H,
}

fn partial_of(into: &Path) -> PathBuf {
    let mut name = into.file_name().unwrap_or_default().to_os_string();

    name.push(".part");
    into.with_file_name(name)
}

impl<H: Http> Downloader<H> {
    pub fn new(http: H) -> Self {
        Self { http }
    }
}

impl<H: Http> Artefacts for Downloader<H> {
    fn fetch(&self, url: &str) -> Result<Vec<u8>, String> {
        let response = self.http.get(url, 0)?;

        if response.status != 200 {
            return Err(format!("{url} answered {}", response.status));
        }

        let mut body = Vec::new();

        response
            .body
            .take(FEED_CAP + 1)
            .read_to_end(&mut body)
            .map_err(|error| error.to_string())?;

        if body.len() as u64 > FEED_CAP {
            return Err(format!("{url} is larger than a feed"));
        }

        Ok(body)
    }

    /// Resumes a `.part` left by an interrupted run; the file only takes its final name once complete.
    fn download(
        &self,
        url: &str,
        bytes: u64,
        into: &Path,
        progress: &mut dyn FnMut(f64),
    ) -> Result<(), String> {
        let partial = partial_of(into);
        let held = fs::metadata(&partial).map_or(0, |meta| meta.len());
        let from = if held < bytes { held } else { 0 };

        let response = self.http.get(url, from)?;
        let (append, mut done) = match (response.status, from) {
            (206, from) if from > 0 => (true, from),
            (200, _) => (false, 0),
            (status, _) => return Err(format!("{url} answered {status}")),
        };

        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(&partial)
            .map_err(|error| error.to_string())?;
        let mut body = response.body.take(bytes - done + 1);
        let mut buffer = vec![0; CHUNK];

        loop {
            let read = body.read(&mut buffer).map_err(|error| error.to_string())?;

            if read == 0 {
                break;
            }

            done += read as u64;

            if done > bytes {
                drop(file);
                let _ = fs::remove_file(&partial);
                return Err(format!("{url} sent more than the {bytes} bytes announced"));
            }

            file.write_all(&buffer[..read])
                .map_err(|error| error.to_string())?;
            progress(done as f64 * 100.0 / bytes.max(1) as f64);
        }

        file.sync_all().map_err(|error| error.to_string())?;

        if done != bytes {
            return Err(format!("{url} stopped at {done} of {bytes} bytes"));
        }

        fs::rename(&partial, into).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::Cursor;

    use super::*;

    struct Server {
        content: Vec<u8>,
        ranges: bool,
        cut_at: Option<usize>,
        asked: RefCell<Vec<u64>>,
    }

    impl Server {
        fn new(content: &[u8]) -> Self {
            Self {
                content: content.to_vec(),
                ranges: true,
                cut_at: None,
                asked: RefCell::new(Vec::new()),
            }
        }
    }

    impl Http for &Server {
        fn get(&self, _: &str, from: u64) -> Result<HttpResponse, String> {
            self.asked.borrow_mut().push(from);

            let (status, start) = if from > 0 && self.ranges {
                (206, from as usize)
            } else {
                (200, 0)
            };
            let end = self.cut_at.unwrap_or(self.content.len()).max(start);

            Ok(HttpResponse {
                status,
                body: Box::new(Cursor::new(self.content[start..end].to_vec())),
            })
        }
    }

    fn target(folder: &tempfile::TempDir) -> PathBuf {
        folder.path().join("Pupitre.app.tar.gz")
    }

    #[test]
    fn a_complete_download_takes_its_final_name() {
        let folder = tempfile::tempdir().expect("tempdir");
        let server = Server::new(b"0123456789");
        let mut seen = Vec::new();

        Downloader::new(&server)
            .download("u", 10, &target(&folder), &mut |percent| seen.push(percent))
            .expect("download");

        assert_eq!(fs::read(target(&folder)).ok(), Some(b"0123456789".to_vec()));
        assert!(!partial_of(&target(&folder)).exists());
        assert_eq!(seen.last(), Some(&100.0));
    }

    #[test]
    fn an_interrupted_download_resumes_from_its_part() {
        let folder = tempfile::tempdir().expect("tempdir");
        let mut server = Server::new(b"0123456789");
        server.cut_at = Some(4);

        let first = Downloader::new(&server).download("u", 10, &target(&folder), &mut |_| {});

        assert!(first.is_err());
        assert_eq!(
            fs::read(partial_of(&target(&folder))).ok(),
            Some(b"0123".to_vec())
        );

        server.cut_at = None;
        Downloader::new(&server)
            .download("u", 10, &target(&folder), &mut |_| {})
            .expect("resume");

        assert_eq!(server.asked.borrow().as_slice(), [0, 4]);
        assert_eq!(fs::read(target(&folder)).ok(), Some(b"0123456789".to_vec()));
    }

    #[test]
    fn a_server_without_ranges_restarts_from_zero() {
        let folder = tempfile::tempdir().expect("tempdir");
        let mut server = Server::new(b"0123456789");
        server.ranges = false;
        fs::write(partial_of(&target(&folder)), b"01").expect("part");

        Downloader::new(&server)
            .download("u", 10, &target(&folder), &mut |_| {})
            .expect("download");

        assert_eq!(fs::read(target(&folder)).ok(), Some(b"0123456789".to_vec()));
    }

    #[test]
    fn more_bytes_than_announced_are_cut_off() {
        let folder = tempfile::tempdir().expect("tempdir");
        let server = Server::new(b"0123456789-and-more");

        let outcome = Downloader::new(&server).download("u", 10, &target(&folder), &mut |_| {});

        assert!(outcome.is_err());
        assert!(!target(&folder).exists());
        assert!(!partial_of(&target(&folder)).exists());
    }

    #[test]
    fn a_feed_larger_than_a_feed_is_refused() {
        let big = Server::new(&vec![b'x'; (FEED_CAP + 1) as usize]);
        let small = Server::new(b"{}");

        assert!(Downloader::new(&big).fetch("u").is_err());
        assert_eq!(
            Downloader::new(&small).fetch("u").ok(),
            Some(b"{}".to_vec())
        );
    }
}
