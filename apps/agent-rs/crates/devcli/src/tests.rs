use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use contract::License;
use protocol::Server;

use super::*;

mod backup;
mod elevate;
mod grammar;
mod remote;
mod run;

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Buffer {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);

        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Debug)]
struct Ran {
    code: i32,
    stdout: String,
    stderr: String,
}

fn server(granted: License) -> Server {
    Server::new(protocol::Options { agent_version: "0.0.0-test".into(), license: Some(license::fixed(granted)), ..Default::default() })
}

fn dev(server: &Server, args: &[&str]) -> Ran {
    let stdout = Buffer::default();
    let stderr = Buffer::default();

    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let code = run(&Options { server, tmux: tmux::Options::default() }, &args, stdout.clone(), stderr.clone());

    Ran { code, stdout: stdout.text(), stderr: stderr.text() }
}
