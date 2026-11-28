use std::io::{Read, Write};
use std::time::Duration;

/// A dump streams at the uplink's pace: its length is the upload's, not the database's.
pub const TIMEOUT: Duration = Duration::from_secs(24 * 60 * 60);

pub type Reader = Box<dyn Read + Send>;
pub type Writer = Box<dyn Write + Send>;

#[cfg(test)]
pub(crate) use captured::Captured;

#[cfg(test)]
mod captured {
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};

    /// What a stream wrote, readable once the command holding the writer is gone.
    #[derive(Clone, Default)]
    pub(crate) struct Captured(Arc<Mutex<Vec<u8>>>);

    impl Captured {
        pub(crate) fn bytes(&self) -> Vec<u8> {
            self.0.lock().unwrap().clone()
        }

        pub(crate) fn text(&self) -> String {
            String::from_utf8_lossy(&self.bytes()).into_owned()
        }
    }

    impl Write for Captured {
        fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(chunk);

            Ok(chunk.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
}
