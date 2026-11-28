use std::io::{BufReader, Write};
use std::sync::Arc;
use std::time::Instant;

use devcli::{Caller, Elevated};
use gocompat::json::Value;
use modules::Engine;
use protocol::{Raw, Sink};
use selfupdate::VERSION;

use crate::{Cli, Input, Stream};

pub(crate) const COMMAND: &str = "mcp";
const NAME: &str = "pupitre";

impl Cli {
    /// The AI agent launches it as dev over stdio: the same limited session as dev's verbs, and no listener.
    pub(crate) fn run_mcp(&self, engine: &Arc<Engine>, stdin: Input, mut stdout: Stream, mut stderr: Stream) -> i32 {
        let elevation = devcli::real_elevation(self.sys.clone(), &[&self.token_path(), &self.license_path()]);
        let elevated = elevation.caller(|| self.new_server(engine, false), VERSION).map(Arc::new);

        let agent: Arc<dyn Caller> = match &elevated {
            Ok(caller) => caller.clone(),
            Err(error) => Arc::new(Unreachable { error: error.clone() }),
        };

        let toolbox = mcp::Toolbox { agent, sleep: Arc::new(std::thread::sleep), now: Arc::new(Instant::now) };
        let server = mcp::Server {
            name: NAME.to_string(),
            version: VERSION.to_string(),
            instructions: toolbox.instructions(),
            tools: toolbox.tools(),
        };

        let served = server.serve(BufReader::new(stdin), &mut stdout);

        if let Ok(caller) = &elevated
            && let Elevated::Remote(remote) = caller.as_ref()
        {
            remote.close();
        }

        if let Err(error) = served {
            let _ = writeln!(stderr, "{error}");
            return 1;
        }

        0
    }
}

/// A server that cannot reach the agent still starts: each tool then answers why, where the model reads it.
struct Unreachable {
    error: protocol::Error,
}

impl Caller for Unreachable {
    fn call(&self, _: &str, _: &Value, _: Option<Sink>) -> Result<Raw, protocol::Error> {
        Err(self.error.clone())
    }
}
