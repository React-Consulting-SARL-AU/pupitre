mod client;
mod error;
mod multipart;
mod sign;
mod url;
mod xml;

#[cfg(any(test, feature = "fake"))]
pub mod fake;

pub use client::{Backoff, Client, Clock, DEFAULT_PART_BYTES, Object, Upload, Uploaded};
pub use error::{Cause, Error, Kind, UploadError};
pub use sign::{EMPTY_PAYLOAD, UNSIGNED_PAYLOAD};
#[cfg(any(test, feature = "fake"))]
pub use sign::{Request, Unsigned, verify};
