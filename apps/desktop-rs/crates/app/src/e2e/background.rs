//! Step 13: the app with no window — the laptop's agents on the MCP socket, kept forwards held by the supervisor.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::working::{PROJECT, on_server};
use super::{Pump, Trial, read};
use crate::background::{AgentsListening, needs};
use crate::runtime::mcp;
use crate::views::forwards::store::{Forwards, Opening};
use crate::views::settings::LocalAgents;
use gpui::{AppContext, Empty, TestAppContext, WindowHandle, WindowOptions};
use integration::{LastWindow, on_last_window_closed};
use serde_json::{Value, json};

const MINUTE: Duration = Duration::from_secs(60);

fn short(text: &str) -> &str {
    &text[..text.len().min(700)]
}

fn listening(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| {
        cx.try_global::<AgentsListening>()
            .is_some_and(|held| held.0)
    })
}

fn decided(cx: &mut TestAppContext) -> &'static str {
    match on_last_window_closed(&cx.update(needs)) {
        LastWindow::Quit => "quit",
        LastWindow::Background => "stay in the background",
    }
}

/// An MCP client on the app's Unix socket, one JSON-RPC line each way, as `nc -U` carries it for Claude Code.
struct McpClient {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
    next: u64,
}

impl McpClient {
    fn connect(socket: &PathBuf) -> std::io::Result<Self> {
        let stream = UnixStream::connect(socket)?;

        stream.set_read_timeout(Some(Duration::from_secs(150)))?;

        Ok(Self {
            reader: BufReader::new(stream.try_clone()?),
            stream,
            next: 1,
        })
    }

    fn notify(&mut self, method: &str) {
        let line = json!({ "jsonrpc": "2.0", "method": method });
        let _ = writeln!(self.stream, "{line}");
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;

        self.next += 1;

        let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });

        if writeln!(self.stream, "{line}").is_err() {
            return json!({ "error": "the socket refused the write" });
        }

        let mut answer = String::new();

        match self.reader.read_line(&mut answer) {
            Ok(0) | Err(_) => json!({ "error": "the socket closed" }),
            Ok(_) => serde_json::from_str(&answer).unwrap_or(Value::Null),
        }
    }

    fn tool(&mut self, name: &str, arguments: Value) -> Value {
        self.ask(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )
    }
}

/// The client works on its own thread, as the agent's process would; the app's loop keeps turning meanwhile.
fn on_the_side<T: Send + 'static>(
    pump: &mut Pump,
    cx: &mut TestAppContext,
    what: &str,
    mut answered: impl FnMut(&mut TestAppContext) -> bool,
    work: impl FnOnce() -> T + Send + 'static,
) -> (T, Duration) {
    let (sender, received) = mpsc::channel();

    std::thread::spawn(move || {
        let _ = sender.send(work());
    });

    pump.until(cx, what, 3 * MINUTE, |cx| {
        answered(cx);
        received.try_recv().ok()
    })
}

fn text_of(answer: &Value) -> String {
    answer["result"]["content"][0]["text"]
        .as_str()
        .map_or_else(|| answer.to_string(), str::to_owned)
}

fn socket_of(trial: &Trial) -> PathBuf {
    trial.home.join(".pupitre").join("data").join("mcp.sock")
}

fn open_window(cx: &mut TestAppContext) -> WindowHandle<Empty> {
    cx.update(|cx| cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| Empty)))
        .unwrap_or_else(|error| panic!("{error}"))
}

fn close_window(window: WindowHandle<Empty>, cx: &mut TestAppContext) {
    let _ = window.update(cx, |_, window, _| window.remove_window());
}

/// (a) the switch, the socket and the approval paths; (b) the last window closed, the forward kept alive.
pub fn background(trial: &Trial, id: &str, pump: &mut Pump, cx: &mut TestAppContext) {
    let claude = trial.home.join(".claude.json");

    trial.note(format!(
        "13. the switch writes under {} (canonical {:?}); socket {}",
        trial.home.display(),
        std::fs::canonicalize(&trial.home).ok(),
        socket_of(trial).display()
    ));

    let agents = cx.update(LocalAgents::get);

    agents.update(cx, |agents, cx| agents.set(true, cx));

    let (_, took) = pump.until(cx, "the socket", MINUTE, |cx| listening(cx).then_some(()));

    pump.for_a_while(cx, Duration::from_secs(2));
    trial.note(format!(
        "13. AI agents switch on, the app listens after {took:?}"
    ));
    trial.note(format!(
        "13. {} now holds: {}",
        claude.display(),
        short(&read(&claude))
    ));

    let socket = socket_of(trial);
    let (client, _) = on_the_side(
        pump,
        cx,
        "the MCP connection",
        |_| false,
        move || McpClient::connect(&socket),
    );
    let Ok(mut client) = client else {
        trial.note("13. the socket refused the connection");
        return;
    };

    let (asked, _) = on_the_side(
        pump,
        cx,
        "initialize",
        |_| false,
        move || {
            let initialized = client.ask(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "trial", "version": "1" } }),
        );

            client.notify("notifications/initialized");

            let tools = client.ask("tools/list", json!({}));
            let servers = client.tool("servers", json!({}));

            (client, initialized, tools, servers)
        },
    );
    let (mut client, initialized, tools, servers) = asked;
    let names: Vec<String> = tools["result"]["tools"]
        .as_array()
        .map(|tools| {
            tools
                .iter()
                .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();

    trial.note(format!(
        "13. initialize: {}",
        short(&initialized.to_string())
    ));
    trial.note(format!("13. tools/list: {} tools {names:?}", names.len()));
    trial.note(format!("13. servers: {}", short(&text_of(&servers))));

    let server = id.to_owned();
    let (listed, _) = on_the_side(
        pump,
        cx,
        "project_list",
        |_| false,
        move || {
            let listed = client.tool("project_list", json!({ "server": server }));

            (client, listed)
        },
    );
    let (mut client, listed) = listed;

    trial.note(format!("13. project_list: {}", short(&text_of(&listed))));

    let change = |boot: bool| json!({ "server": id, "name": PROJECT, "patch": { "boot": boot } });
    let asked = change(true);
    let (refused, took) = on_the_side(
        pump,
        cx,
        "project_update without a window",
        |_| false,
        move || {
            let refused = client.tool("project_update", asked);

            (client, refused)
        },
    );
    let (mut client, refused) = refused;

    trial.note(format!(
        "13. project_update with no window open, after {took:?}: {}",
        short(&text_of(&refused))
    ));

    let window = open_window(cx);
    let asked = change(true);
    let mut seen = None;
    let (allowed, took) = on_the_side(
        pump,
        cx,
        "project_update with the owner's yes",
        |cx| {
            if let Some(pending) = cx.update(mcp::pending) {
                seen = Some(format!("{pending:?}"));
                cx.update(|cx| mcp::answer(pending.id, true, cx));
            }

            false
        },
        move || {
            let allowed = client.tool("project_update", asked);

            (client, allowed)
        },
    );
    let (mut client, allowed) = allowed;

    trial.note(format!(
        "13. with a window the change waited for the owner: {}",
        short(seen.as_deref().unwrap_or("NEVER ASKED"))
    ));
    trial.note(format!(
        "13. allowed after {took:?}: {}",
        short(&text_of(&allowed))
    ));
    trial.note(format!("13. boot on the server: {}", on_server(trial, "grep -o '\"boot\":[a-z]*' /home/dev/.pupitre/projects.json 2>/dev/null || cat /home/dev/.pupitre/projects.json 2>/dev/null | head -c 300")));

    agents.update(cx, |agents, cx| agents.set_unattended(true, cx));

    let asked = change(false);
    let mut asked_owner = false;
    let (unattended, took) = on_the_side(
        pump,
        cx,
        "project_update unattended",
        |cx| {
            asked_owner |= cx.update(mcp::pending).is_some();
            false
        },
        move || {
            let unattended = client.tool("project_update", asked);

            (client, unattended)
        },
    );
    let (client, unattended) = unattended;

    trial.note(format!(
        "13. unattended after {took:?}, owner asked: {asked_owner}: {}",
        short(&text_of(&unattended))
    ));
    agents.update(cx, |agents, cx| agents.set_unattended(false, cx));
    drop(client);

    kept_forward_without_a_window(trial, id, window, pump, cx);
}

fn port_answers(port: u16) -> bool {
    std::process::Command::new("curl")
        .args(["-s", "-m", "2", &format!("http://127.0.0.1:{port}/")])
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains("hello"))
}

fn kept_forward_without_a_window(
    trial: &Trial,
    id: &str,
    window: WindowHandle<Empty>,
    pump: &mut Pump,
    cx: &mut TestAppContext,
) {
    let store = cx.update(Forwards::get);
    let opening = Opening {
        local_port: None,
        prefer_remote: false,
        keep: true,
    };
    let opened = store.update(cx, |forwards, cx| {
        forwards.open(id, 3000, Some("hello/hello"), opening, cx)
    });
    let Ok(forward) = opened else {
        trial.note(format!("13. the kept forward was refused: {opened:?}"));
        return;
    };
    let port = forward.local_port;

    pump.until(cx, "the kept forward", MINUTE, |_| {
        port_answers(port).then_some(())
    });
    close_window(window, cx);
    pump.for_a_while(cx, Duration::from_secs(1));
    trial.note(format!(
        "13. last window closed with the switch on and a kept forward on {port}: the app would {} (windows left: {})",
        decided(cx),
        cx.update(|cx| cx.windows().len())
    ));

    let socket = socket_of(trial);
    let (still, _) = on_the_side(
        pump,
        cx,
        "the socket without a window",
        |_| false,
        move || {
            McpClient::connect(&socket).map(|mut client| {
            client.ask("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "trial", "version": "1" } }));
            client.tool("servers", json!({}))
        })
        },
    );

    trial.note(format!(
        "13. without a window the socket answers: {}; the forward answers: {}",
        still
            .as_ref()
            .map(|answer| short(&text_of(answer)).to_owned())
            .unwrap_or_else(|error| error.to_string()),
        port_answers(port)
    ));

    let killed = std::process::Command::new("pkill")
        .args(["-f", "--", &format!("-L {port}:")])
        .status();
    let cut = Instant::now();

    trial.note(format!("13. the forward's ssh killed: {killed:?}"));

    let mut went_down = false;
    let (_, took) = pump.until(cx, "the forward back", 3 * MINUTE, |cx| {
        let reconnecting = store.read_with(cx, |forwards, _| {
            forwards.list().iter().any(|held| held.reconnecting)
        });

        went_down |= reconnecting;

        (cut.elapsed() > Duration::from_secs(1) && !reconnecting && port_answers(port))
            .then_some(())
    });

    trial.note(format!("13. the supervisor brought it back after {took:?} (seen reconnecting: {went_down}), same port {port}"));
    let before = forward_ssh(port);

    store.update(cx, |forwards, cx| forwards.revive(cx));

    let (_, took) = pump.until(cx, "the forward after the wake", MINUTE, |cx| {
        let reconnecting = store.read_with(cx, |forwards, _| {
            forwards.list().iter().any(|held| held.reconnecting)
        });

        (!reconnecting && port_answers(port) && forward_ssh(port) != before).then_some(())
    });

    trial.note(format!(
        "13. wake simulated through Forwards::revive (the wake event itself is the system lot's): a new ssh ({before:?} → {:?}) answers after {took:?}",
        forward_ssh(port)
    ));
    trial.note(format!(
        "13. forwards.json: {}",
        short(&read(&trial.folder.join("forwards.json")))
    ));
}

fn forward_ssh(port: u16) -> Option<String> {
    let found = std::process::Command::new("pgrep")
        .args(["-f", "--", &format!("-L {port}:")])
        .output()
        .ok()?;

    Some(String::from_utf8_lossy(&found.stdout).trim().to_owned()).filter(|pids| !pids.is_empty())
}

/// The app's own quit path: every `ssh` ends, the kept forward stays remembered for the next start.
pub fn quit(trial: &Trial, cx: &mut TestAppContext) {
    let port = cx.update(|cx| {
        Forwards::get(cx)
            .read(cx)
            .list()
            .into_iter()
            .find(|forward| forward.kept)
            .map(|forward| forward.local_port)
    });

    cx.update(mcp::shutdown);
    std::thread::sleep(Duration::from_secs(2));
    trial.note(format!(
        "13. quit: forward ssh left {:?}, port {port:?} free: {}",
        port.and_then(forward_ssh),
        port.is_some_and(|port| !port_answers(port))
    ));
}

/// (b), last part: with nothing kept and the switch off, the same decision quits.
pub fn let_go(trial: &Trial, pump: &mut Pump, cx: &mut TestAppContext) {
    let store = cx.update(Forwards::get);
    let ids: Vec<String> = store.read_with(cx, |forwards, _| {
        forwards
            .list()
            .into_iter()
            .map(|forward| forward.id)
            .collect()
    });

    for id in &ids {
        store.update(cx, |forwards, cx| forwards.close(id, cx));
    }

    cx.update(LocalAgents::get)
        .update(cx, |agents, cx| agents.set(false, cx));
    pump.for_a_while(cx, Duration::from_secs(2));
    trial.note(format!(
        "13. forwards closed ({}) and the switch off: the app would {}; socket left on disk: {}",
        ids.len(),
        decided(cx),
        socket_of(trial).exists()
    ));
}

/// (c) a relaunch with the switch left on and a forward kept: both come back with no window and no gesture.
pub fn after_a_relaunch(trial: &Trial, pump: &mut Pump, cx: &mut TestAppContext) {
    let (_, took) = pump.until(cx, "the socket again", MINUTE, |cx| {
        listening(cx).then_some(())
    });
    let store = cx.update(Forwards::get);
    let (port, took_forward) = pump.until(cx, "the kept forward again", MINUTE, |cx| {
        store
            .read_with(cx, |forwards, _| {
                forwards.list().into_iter().find(|forward| forward.kept)
            })
            .map(|forward| forward.local_port)
            .filter(|port| port_answers(*port))
    });

    trial.note(format!(
        "13. relaunched with no window: the socket listens after {took:?}, the kept forward answers on {port} after {took_forward:?}; windows: {}",
        cx.update(|cx| cx.windows().len())
    ));
}
