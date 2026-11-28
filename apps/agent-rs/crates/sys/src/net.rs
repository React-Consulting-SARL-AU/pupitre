use std::collections::BTreeSet;

use crate::Context;

/// The kernel's tables rather than ss or lsof: nothing to install, and a fake machine can hold the two files.
const TABLES: [&str; 2] = ["/proc/net/tcp", "/proc/net/tcp6"];

/// TCP_LISTEN, as /proc/net/tcp writes it in hex.
const LISTEN_STATE: &str = "0A";

const LOCAL_COLUMN: usize = 1;
const STATE_COLUMN: usize = 3;
const COLUMNS: usize = 4;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ports(pub BTreeSet<i64>);

impl Ports {
    pub fn has(&self, port: i64) -> bool {
        self.0.contains(&port)
    }
}

pub fn listening(ctx: &dyn Context) -> Ports {
    let mut ports = Ports::default();

    for table in TABLES {
        let Ok(raw) = ctx.sys().read_file(table) else {
            continue;
        };

        ports.0.extend(String::from_utf8_lossy(&raw).split('\n').filter_map(listening_port));
    }

    ports
}

fn listening_port(line: &str) -> Option<i64> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() < COLUMNS || parts[STATE_COLUMN] != LISTEN_STATE {
        return None;
    }

    let (_, hex) = parts[LOCAL_COLUMN].split_once(':')?;

    u32::from_str_radix(hex, 16).ok().filter(|_| !hex.starts_with('+')).map(i64::from)
}

#[cfg(test)]
mod tests;
