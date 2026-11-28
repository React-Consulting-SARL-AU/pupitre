use std::time::Duration;

use crate::{Command, Context, Output, Result, exec};

/// ufw rewrites every rule through iptables and can hang on a kernel that refuses it; a minute is ample.
pub const TIMEOUT: Duration = Duration::from_secs(60);

pub fn run<S: AsRef<str>>(ctx: &dyn Context, args: &[S]) -> Result<Output> {
    exec(ctx, ufw(args))
}

/// ufw show added lists the rules as given, comments included, even while the firewall is down.
pub fn added(ctx: &dyn Context) -> Vec<String> {
    let Ok(out) = ctx.sys().run(ufw(&["show", "added"])) else {
        return Vec::new();
    };

    out.stdout.split('\n').map(str::trim).filter(|rule| rule.starts_with("ufw ")).map(str::to_string).collect()
}

pub fn commented(ctx: &dyn Context, comment: &str) -> Vec<String> {
    let tag = format!("'{comment}'");

    added(ctx)
        .iter()
        .filter_map(|rule| {
            let fields: Vec<&str> = rule.split_whitespace().collect();

            (fields.len() == 5 && fields[1] == "allow" && fields[3] == "comment" && fields[4] == tag).then(|| fields[2].to_string())
        })
        .collect()
}

fn ufw<S: AsRef<str>>(args: &[S]) -> Command {
    let argv: Vec<&str> = std::iter::once("ufw").chain(args.iter().map(AsRef::as_ref)).collect();

    Command { timeout: Some(TIMEOUT), ..Command::new(&argv) }
}

#[cfg(test)]
mod tests;
