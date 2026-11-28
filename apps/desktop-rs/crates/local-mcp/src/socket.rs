use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use crate::session::{McpServer, serve_lines};

const SOCKET_MODE: u32 = 0o600;

/// The socket a laptop's Claude or Codex reaches through `nc -U`; dropping it closes and removes the path.
pub struct McpSocket {
    path: PathBuf,
}

impl McpSocket {
    /// A socket left by an app that died is removed: nothing else binds this path.
    pub fn listen(
        path: impl Into<PathBuf>,
        server: Arc<dyn McpServer + Send + Sync>,
    ) -> io::Result<Self> {
        let path = path.into();

        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }

        let listener = UnixListener::bind(&path)?;

        fs::set_permissions(&path, fs::Permissions::from_mode(SOCKET_MODE))?;

        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let server = Arc::clone(&server);

                thread::spawn(move || {
                    if let Ok(output) = stream.try_clone() {
                        let _ = serve_lines(server.as_ref(), stream, output);
                    }
                });
            }
        });

        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for McpSocket {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    use serde_json::{Value, json};

    use super::*;
    use crate::session::{ToolInfo, ToolResult};

    struct Empty;

    impl McpServer for Empty {
        fn name(&self) -> &str {
            "pupitre"
        }

        fn version(&self) -> &str {
            "3.0.0"
        }

        fn instructions(&self) -> &str {
            ""
        }

        fn tools(&self) -> Vec<ToolInfo> {
            Vec::new()
        }

        fn call(&self, _: &str, _: &Value) -> ToolResult {
            ToolResult::refusal("none")
        }
    }

    #[test]
    fn a_client_talks_through_a_private_socket_that_goes_away() {
        let folder = tempfile::tempdir().expect("tempdir");
        let path = folder.path().join("mcp.sock");
        fs::write(&path, b"left by a dead app").expect("stale");

        let socket = McpSocket::listen(&path, Arc::new(Empty)).expect("listen");
        let mode = fs::metadata(&path)
            .map(|meta| meta.permissions().mode() & 0o777)
            .ok();

        assert_eq!(mode, Some(0o600));

        let mut client = UnixStream::connect(socket.path()).expect("connect");
        client
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\n")
            .expect("write");

        let mut line = String::new();
        BufReader::new(&client).read_line(&mut line).expect("read");
        let reply: Value = serde_json::from_str(&line).unwrap_or_default();

        assert_eq!(reply["id"], json!(7));
        assert_eq!(reply["result"], json!({}));

        drop(socket);

        assert!(!path.exists());
    }
}
