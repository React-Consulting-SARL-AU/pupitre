use base64::Engine as _;
use base64::alphabet::URL_SAFE;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use contract::{Login, Manifest};
use gocompat::json::{self, nullable};
use i18n::t;
use modules::{Account, Context, Result, Status};
use runtime::mise;
use serde::Deserialize;
use sys::file;

use super::manifest::manifest;
use crate::agents::{self, Target};
use crate::answered;
use crate::npm::NpmAgent;

pub const PROGRAM: &str = "codex";

pub(super) const CLI: mise::Cli = mise::Cli { tool: "npm:@openai/codex", program: PROGRAM };
pub(super) const CONFIG_DIR: &str = "/home/dev/.codex";
pub(super) const AUTH_PATH: &str = "/home/dev/.codex/auth.json";

const AGENT: NpmAgent = NpmAgent { cli: CLI, target };

/// Go's RawURLEncoding: no padding, and trailing bits are not checked.
const RAW_URL: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::RequireNone).with_decode_allow_trailing_bits(true),
);

pub fn target() -> Target {
    Target {
        config_dir: CONFIG_DIR.into(),
        context_file: "AGENTS.md",
        skills: true,
        subagents: false,
        mcp: Some(agents::codex_mcp(&CLI.path())),
    }
}

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        AGENT.check(ctx)
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        AGENT.install(ctx)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        AGENT.configure(ctx)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        AGENT.upgrade(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        AGENT.uninstall(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        AGENT.status(ctx)
    }

    fn account(&self) -> Option<&dyn Account> {
        Some(self)
    }

    fn refreshed_on_start(&self) -> bool {
        true
    }
}

impl Account for Module {
    /// codex login status exits 1 when signed out and never reaches OpenAI.
    fn login(&self, ctx: &Context) -> Option<Login> {
        let (out, succeeded) = answered(login::ask(ctx, &[], &[PROGRAM, "login", "status"]));
        let answer = format!("{}\n{}", out.stdout, out.stderr);
        let answer = answer.trim();

        if succeeded && answer.contains("Logged in") {
            return login::signed_in(&account(ctx));
        }

        if answer.contains("Not logged in") {
            return login::signed_out(&t!("login.codex.fix"));
        }

        login::unknown(&t!("login.unanswered", "Codex", format!("{PROGRAM} login status")))
    }
}

#[derive(Default, Deserialize)]
struct Auth {
    #[serde(default, deserialize_with = "nullable")]
    tokens: Tokens,
}

#[derive(Default, Deserialize)]
struct Tokens {
    #[serde(default, deserialize_with = "nullable")]
    id_token: String,
}

#[derive(Default, Deserialize)]
struct Claims {
    #[serde(default, deserialize_with = "nullable")]
    email: String,
}

/// The status names no account: the email is in the ChatGPT sign-in's ID token; an API-key session has none.
fn account(ctx: &Context) -> String {
    let Ok(raw) = file::read(ctx, AUTH_PATH) else {
        return String::new();
    };

    let Ok(auth) = json::unmarshal::<Option<Auth>>(&raw) else {
        return String::new();
    };

    let token = auth.unwrap_or_default().tokens.id_token;
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return String::new();
    }

    let Ok(payload) = RAW_URL.decode(parts[1]) else {
        return String::new();
    };

    json::unmarshal::<Option<Claims>>(&payload).ok().flatten().unwrap_or_default().email
}
