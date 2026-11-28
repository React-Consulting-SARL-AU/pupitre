use std::io;
use std::sync::{Arc, Mutex};

use contract::ErrorCode;
use protocol::Fields;
use serde_json::json;

use super::*;

const SUDO_PATH: &str = "/usr/bin/sudo";

/// Each launch runs a real protocol server over pipes, limited unless --privileged, as main does.
#[derive(Clone, Default)]
struct SudoBench {
    launched: Arc<Mutex<Vec<Vec<String>>>>,
    ran: Arc<Mutex<Vec<String>>>,
}

impl SudoBench {
    fn launch(&self, argv: &[String]) -> io::Result<Pipe> {
        self.launched.lock().unwrap().push(argv.to_vec());

        let limited = !argv.iter().any(|arg| arg == "--privileged");
        let ran = self.ran.clone();

        let (requests, to_server) = io::pipe()?;
        let (from_server, answers) = io::pipe()?;

        let serving = std::thread::spawn(move || {
            let mut server = Server::new(protocol::Options {
                agent_version: "1.2.0".into(),
                license: Some(license::fixed(License::Valid)),
                limited,
                ..Default::default()
            });

            let logged = ran.clone();
            server.register("project.logs", move |ctx, _| {
                logged.lock().unwrap().push("project.logs".into());
                ctx.emit("log", Fields::new().with("line", "vite v7 ready"));

                Ok(json!({"lines": []}))
            });

            let imported = ran.clone();
            server.register("db.import", move |_, _| {
                imported.lock().unwrap().push("db.import".into());

                Ok(json!({"imported": ["shop"]}))
            });

            server.register("project.up", |_, _| -> Result<(), protocol::Error> {
                Err(protocol::Error::new(ErrorCode::ProjectNotFound, "no such project").with_fix("Declare it first."))
            });

            server.serve(requests, answers)
        });

        let wait = move || serving.join().unwrap_or_else(|_| Err(io::Error::other("the server panicked")));

        Ok(Pipe { input: Box::new(to_server), output: Box::new(from_server), wait: Some(Box::new(wait)) })
    }

    fn launched(&self) -> Vec<Vec<String>> {
        self.launched.lock().unwrap().clone()
    }
}

fn remote_on(bench: &SudoBench) -> Remote {
    let bench = bench.clone();

    Remote::new(SUDO_PATH, "1.2.0", Arc::new(move |argv| bench.launch(argv)))
}

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

fn logs() -> serde_json::Value {
    json!({"name": "web", "process": "web"})
}

#[test]
fn a_limited_verb_rides_the_session_sudo_opens_without_a_password() {
    let bench = SudoBench::default();
    let remote = remote_on(&bench);

    let lines = Arc::new(Mutex::new(Vec::new()));
    let seen = lines.clone();

    let emit: protocol::Sink = Arc::new(move |event: &str, fields: Fields| {
        if event == "log" {
            seen.lock().unwrap().push(fields.get("line").unwrap().get().to_string());
        }
    });

    let result = remote.call("project.logs", &logs(), Some(emit)).unwrap();
    remote.close();

    assert_eq!(result.get(), r#"{"lines":[]}"#);
    assert_eq!(*lines.lock().unwrap(), vec![r#""vite v7 ready""#.to_string()]);
    assert_eq!(bench.launched(), vec![argv(&[SUDO_PATH, "-n", BINARY, "serve"])]);
}

#[test]
fn a_privileged_verb_opens_the_session_the_password_guards() {
    let bench = SudoBench::default();
    let remote = remote_on(&bench);

    remote.call("project.logs", &logs(), None).unwrap();
    remote.call("db.import", &json!({"engine": "mysql"}), None).unwrap();
    remote.call("project.logs", &logs(), None).unwrap();
    remote.close();

    assert_eq!(bench.launched(), vec![argv(&[SUDO_PATH, "-n", BINARY, "serve"]), argv(&[SUDO_PATH, BINARY, "serve", "--privileged"])]);
    assert_eq!(*bench.ran.lock().unwrap(), argv(&["project.logs", "db.import", "project.logs"]));
}

#[test]
fn the_agents_refusal_reaches_the_verb_as_it_stands() {
    let remote = remote_on(&SudoBench::default());

    let refusal = remote.call("project.up", &json!({"name": "nope"}), None).unwrap_err();

    assert_eq!(refusal.code, ErrorCode::ProjectNotFound);
    assert_eq!(refusal.fix, "Declare it first.");
}

/// sudo without a terminal cannot ask for the password, so the session never answers hello.
#[test]
fn a_privileged_verb_without_the_password_says_what_it_needs() {
    i18n::isolated(|| {
        i18n::use_locale("en");

        let remote = Remote::new(
            SUDO_PATH,
            "1.2.0",
            Arc::new(|_| Ok(Pipe { input: Box::new(io::sink()), output: Box::new(io::empty()), wait: None })),
        );

        let refusal = remote.call("db.import", &json!({"engine": "mysql"}), None).unwrap_err();

        assert_eq!(refusal.code, ErrorCode::PrivilegeRequired);
        assert_eq!(refusal.fix, i18n::t!("devcli.elevate.privileged.fix"));
    });
}
