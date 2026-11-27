use i18n::t;
use modules::{Context, Result, not_installed};
use sys::apt;

use super::manifest::ID;
use super::module::{PKG, port};
use crate::query::{self, Client, QueryResult};

const LOOPBACK: &str = "127.0.0.1";

/// redis.conf's own default, which the module leaves alone.
const DATABASES: i64 = 16;

/// --no-raw marks an error reply so, whatever redis-cli's exit code says about the last one.
const ERROR_REPLY: &str = "(error) ";

/// The default user is the only one, so the module's password; the commands go on stdin, one per line.
pub fn query(ctx: &Context, name: &str, statement: &str) -> Result<QueryResult> {
    if !apt::installed(ctx, PKG) {
        return Err(not_installed(ID, "Redis").into());
    }

    let mut argv: Vec<String> = ["redis-cli", "--no-auth-warning", "--no-raw", "-h", LOOPBACK, "-p"].map(String::from).to_vec();
    argv.push(port(ctx).to_string());

    if !name.is_empty() {
        let index = name.parse::<i64>().ok().filter(|index| (0..DATABASES).contains(index) && index.to_string() == name);
        if index.is_none() {
            return Err(protocol::Error::bad_request(t!("db.redis.index.invalid", name))
                .with_fix(t!("db.redis.index.invalid.fix", DATABASES - 1))
                .into());
        }

        argv.extend(["-n".to_string(), name.to_string()]);
    }

    let mut result =
        query::run(ctx, Client { argv, stdin: statement.to_string(), env: vec![format!("REDISCLI_AUTH={}", ctx.secret("password"))] });

    if replied(&result.output, ERROR_REPLY) {
        result.failed = true;
    }

    Ok(result)
}

fn replied(output: &str, prefix: &str) -> bool {
    output.split('\n').any(|line| line.starts_with(prefix))
}
