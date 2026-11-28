use std::io::{self, Read};

pub mod archive;
mod commands;
mod contents;
mod data;
mod engines;
pub mod manifest;
mod open;
pub mod part;
mod parts;
pub mod record;
mod restore;
pub mod retention;
mod run;
mod schedule;
pub mod seal;
mod service;

pub use commands::{nameable, register_commands};
pub use run::Overrides;
pub use schedule::next;
pub use service::{DEFAULT_HOME, DEFAULT_OWNER, MigrateOptions, Options, Paths, PlatformSource, Reach, Service, SetupFile, Zone, setup};

#[cfg(test)]
mod testing;

#[cfg(test)]
mod tests;

/// io.ReadFull: how much was read, and whether the buffer filled before the stream ended.
pub(crate) fn read_full(source: &mut impl Read, buffer: &mut [u8]) -> io::Result<(usize, bool)> {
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
