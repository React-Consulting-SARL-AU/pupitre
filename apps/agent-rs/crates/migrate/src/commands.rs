use std::sync::Arc;

use protocol::Server;

use crate::{Error, Runner};

/// Takes the process's runner: only it remembers a refusal, a fresh one would report the machine merely pending.
pub fn register_commands(server: &mut Server, runner: Arc<Runner>) {
    server.register("agent.migrate", move |_, _| runner.run().map_err(Error::into_protocol));
}
