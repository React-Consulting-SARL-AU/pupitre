use std::rc::Rc;
use std::sync::Arc;

use agent_client::{AgentClient, Call, CallError, EventSink};
use contract::schema::{CompletionsResult, FsStatResult};
use futures::FutureExt;
use futures::future::LocalBoxFuture;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::views::files::paths::dirname_of;

/// The agent as the files and the transfers reach it: the app's client, or a fake in the tests.
pub trait Remote {
    fn request(
        &self,
        server: &str,
        cmd: &str,
        params: Value,
        events: Option<EventSink>,
    ) -> LocalBoxFuture<'static, Result<Value, CallError>>;
}

impl Remote for Arc<AgentClient> {
    fn request(
        &self,
        server: &str,
        cmd: &str,
        params: Value,
        events: Option<EventSink>,
    ) -> LocalBoxFuture<'static, Result<Value, CallError>> {
        let client = self.clone();
        let (server, cmd) = (server.to_owned(), cmd.to_owned());
        let call = match events {
            Some(events) => Call::new().on_event(events),
            None => Call::new(),
        };

        async move { AgentClient::request(&client, &server, &cmd, Some(params), call).await }
            .boxed_local()
    }
}

pub type Shared = Rc<dyn Remote>;

pub async fn call<R: DeserializeOwned>(
    remote: &Shared,
    server: &str,
    cmd: &str,
    params: Value,
) -> Result<R, CallError> {
    let answer = remote.request(server, cmd, params, None).await?;

    serde_json::from_value(answer).map_err(|error| CallError::Shape {
        cmd: cmd.to_owned(),
        detail: error.to_string(),
    })
}

/// The folder above the projects root, as the agent names it: never a path this side chose.
pub async fn work_root(remote: &Shared, server: &str) -> Result<String, CallError> {
    let named: CompletionsResult =
        call(remote, server, "completions", json!({ "path": "" })).await?;

    Ok(dirname_of(&named.root).to_owned())
}

pub async fn stat(
    remote: &Shared,
    server: &str,
    path: &str,
    hash: bool,
) -> Result<FsStatResult, CallError> {
    let params = if hash {
        json!({ "path": path, "hash": true })
    } else {
        json!({ "path": path })
    };

    call(remote, server, "fs.stat", params).await
}
