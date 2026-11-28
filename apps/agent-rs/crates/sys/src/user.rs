use gocompat::context::Context as Channel;

use crate::{Command, Context, Result, describe, exec};

const BASE_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// tmux and every command run as the user open this shell, whatever root runs.
pub const SHELL: &str = "/usr/bin/zsh";

pub fn home(name: &str) -> String {
    if name.is_empty() || name == "root" {
        return "/root".to_string();
    }

    format!("/home/{name}")
}

/// Stdin, unlike argv, never reaches the journal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Input {
    pub dir: String,
    pub stdin: Vec<u8>,
    pub env: Vec<String>,
}

pub fn run<S: AsRef<str>>(ctx: &dyn Context, name: &str, argv: &[S]) -> Result<String> {
    run_with(ctx, name, Input::default(), argv)
}

pub fn run_in<S: AsRef<str>>(ctx: &dyn Context, name: &str, dir: &str, argv: &[S]) -> Result<String> {
    run_with(ctx, name, Input { dir: dir.to_string(), ..Input::default() }, argv)
}

/// Ends with gone, the channel that asked, rather than outliving a reader who hung up.
pub fn stream_in<S: AsRef<str>>(
    gone: &Channel,
    ctx: &dyn Context,
    name: &str,
    dir: &str,
    emit: &mut dyn FnMut(&str),
    argv: &[S],
) -> Result<()> {
    let command = Command { context: Some(gone.clone()), ..as_user(name, dir, Vec::new(), argv) };

    ctx.log(&format!("$ {}", describe(&command)));

    ctx.sys().stream(command, &mut |line| {
        ctx.log(&format!("  {line}"));
        emit(line);
    })
}

/// On a refusal, what the command printed is in the error's output.
pub fn run_with<S: AsRef<str>>(ctx: &dyn Context, name: &str, input: Input, argv: &[S]) -> Result<String> {
    let command = Command { stdin: input.stdin, ..as_user(name, &input.dir, input.env, argv) };

    exec(ctx, command).map(|out| out.stdout)
}

fn as_user<S: AsRef<str>>(name: &str, dir: &str, extra: Vec<String>, argv: &[S]) -> Command {
    let account = if name.is_empty() { "root" } else { name };
    let dir = if dir.is_empty() { home(name) } else { dir.to_string() };

    let mut env = environment(name);
    env.extend(extra);

    Command { user: account.to_string(), dir, env, ..Command::new(argv) }
}

/// A child of the root daemon would otherwise inherit root's HOME and SHELL.
pub fn environment(name: &str) -> Vec<String> {
    let home = home(name);
    let name = if name.is_empty() { "root" } else { name };

    let mut env = vec![
        format!("HOME={home}"),
        format!("USER={name}"),
        format!("LOGNAME={name}"),
        format!("PATH={home}/.local/bin:{home}/.local/share/mise/shims:{home}/.bun/bin:{BASE_PATH}"),
        "MISE_YES=1".to_string(),
        "MISE_NPM_PACKAGE_MANAGER=npm".to_string(),
        "COREPACK_ENABLE_DOWNLOAD_PROMPT=0".to_string(),
    ];

    if name != "root" {
        env.push(format!("SHELL={SHELL}"));
    }

    env
}

pub fn exists(ctx: &dyn Context, name: &str) -> bool {
    ctx.sys().run(Command::new(&["id", "-u", name])).is_ok()
}

pub fn create(ctx: &dyn Context, name: &str, shell: &str) -> Result<()> {
    let mut argv = vec!["useradd", "--create-home", "--user-group"];
    if !shell.is_empty() {
        argv.extend(["--shell", shell]);
    }

    argv.push(name);

    exec(ctx, Command::new(&argv)).map(|_| ())
}

pub fn groups(ctx: &dyn Context, name: &str) -> Result<Vec<String>> {
    let out = ctx.sys().run(Command::new(&["id", "-Gn", name]))?;

    Ok(out.stdout.split_whitespace().map(str::to_string).collect())
}

#[cfg(test)]
mod tests;
