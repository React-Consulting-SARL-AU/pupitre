use std::io::{self, Write};
use std::sync::{Mutex, mpsc};
use std::time::Duration as Wait;

use protocol::Server;
use time::OffsetDateTime;

use super::*;

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);

        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_follow_ends_when_the_channel_is_cut() {
    let fake = FakeSys::new();
    machine(&fake);
    {
        let mut state = fake.lock();
        state.files.insert(registry::DEFAULT_CONF.into(), CONF.as_bytes().to_vec());
        state.dirs.insert("/home/dev/projects/web".into());
        state.serves("web/web", 3000);
    }

    let reader = Reader::new(Options {
        sys: Some(Arc::new(fake)),
        now: Some(Arc::new(OffsetDateTime::now_utc)),
        registry: Some(Arc::new(Registry::new())),
        license: Some(Arc::new(|| License::Dev)),
        agent_version: "0.0.0-test".into(),
        follow: FollowOptions { interval: Duration::milliseconds(1), limit: Duration::hours(1), sleep: None },
        ..Options::default()
    });
    reader.up("web", "").unwrap();

    let mut server = Server::new(protocol::Options {
        agent_version: "0.0.0-test".into(),
        license: Some(license::fixed(License::Dev)),
        ..protocol::Options::default()
    });
    register_commands(&mut server, Arc::new(reader));

    let (input, mut stdin) = io::pipe().unwrap();
    let out = Buffer::default();
    let written = out.clone();
    let (served, ended) = mpsc::channel();

    std::thread::spawn(move || {
        let _ = served.send(server.serve(input, written).map_err(|error| error.to_string()));
    });

    writeln!(stdin, r#"{{"id":1,"cmd":"hello","params":{{"app_version":"0.2.0","protocol":3}}}}"#).unwrap();
    writeln!(stdin, r#"{{"id":2,"cmd":"project.logs","params":{{"name":"web","process":"web","lines":5,"follow":true}}}}"#).unwrap();
    std::thread::sleep(Wait::from_millis(20));
    drop(stdin);

    let result = ended.recv_timeout(Wait::from_secs(5)).expect("the follow outlived the channel that read it");
    result.expect("serve");

    let text = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
    assert!(text.contains(r#""id":2,"ok":true"#), "the follow must answer once it ends:\n{text}");
}
