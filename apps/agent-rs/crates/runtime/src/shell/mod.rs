use gocompat::fmt::quote;
use modules::{Context, Outcome, Result};
use sys::file;

mod userenv;

pub use userenv::{USER_ENV_DIR, USER_ENV_PATH, set_user_env, unset_user_env};

/// concat! takes only literals, so a path under dev's home is built here to stay a const.
#[macro_export]
macro_rules! home_path {
    ($path:literal) => {
        concat!("/home/dev", $path)
    };
}

pub const USER: &str = "dev";
pub const HOME: &str = home_path!("");

/// zsh reads .zshenv for every shell; `ssh host 'node -v'` skips .zshrc, hiding a runtime activated only there.
pub const ENV_PATH: &str = "/home/dev/.zshenv";

pub const LOCAL_BIN: &str = "$HOME/.local/bin";
pub const MISE_SHIMS: &str = "$HOME/.local/share/mise/shims";
pub const BUN_BIN: &str = "$HOME/.bun/bin";

pub fn ensure_block(ctx: &Context, step: &str, name: &str, content: &[u8]) -> Result<()> {
    ctx.step(step, || {
        if !file::ensure_block(ctx, ENV_PATH, name, content)? {
            return Ok(Outcome::Skipped);
        }

        file::chown(ctx, ENV_PATH, USER, USER)?;

        Ok(Outcome::Done)
    })
}

pub fn remove_block(ctx: &Context, step: &str, name: &str) -> Result<()> {
    ctx.step(step, || {
        let removed = file::remove_block(ctx, ENV_PATH, name)?;

        Ok(if removed { Outcome::Done } else { Outcome::Skipped })
    })
}

pub fn has_block(ctx: &Context, name: &str) -> bool {
    file::has_block(ctx, ENV_PATH, name)
}

/// Guarded so three runtime blocks in the same file never stack the same directory twice.
pub fn path_lines(dirs: &[&str]) -> String {
    let lines: Vec<String> =
        dirs.iter().rev().map(|dir| format!(r#"[[ ":$PATH:" == *":{dir}:"* ]] || export PATH="{dir}:$PATH""#)).collect();

    lines.join("\n") + "\n"
}

pub fn export(key: &str, value: &str) -> String {
    format!("export {key}={}\n", quote(value))
}
