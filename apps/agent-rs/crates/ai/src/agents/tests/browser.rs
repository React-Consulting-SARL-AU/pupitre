use modtest::FakeSys;
use runtime::mise;

use super::super::browser::{browser_laid_in, lay_browser_in, playwright_server};
use super::super::mcp::{claude_servers, codex_registered, pupitre_server};
use super::super::{
    BROWSER_ALLOW_RULE, BROWSERS, HEADLESS_DIR, MCP_NAME, PLAYWRIGHT, PLAYWRIGHT_NAME, PLAYWRIGHT_OUTPUT, PLAYWRIGHT_VERSION, configured,
    deploy,
};
use super::{CLAUDE_CLI, context, mcp_calls, with_claude, with_codex};
use crate::testing::{present, text};

const CHROME: &str = "/opt/google/chrome/google-chrome";
const CLAUDE_JSON: &str = "/home/dev/.claude.json";
const SETTINGS: &str = "/home/dev/.claude/settings.json";
const CODEX_CONFIG: &str = "/home/dev/.codex/config.toml";

fn with_browser(fake: &FakeSys) {
    let mut state = fake.lock();
    state.files.insert(CHROME.into(), b"chrome".to_vec());
    state.files.insert(mise::PATH.into(), b"mise\n".to_vec());
}

fn playwright_command() -> Vec<String> {
    [&PLAYWRIGHT.path(), "--headless", "--isolated", "--no-sandbox", "--executable-path", CHROME, "--output-dir", PLAYWRIGHT_OUTPUT]
        .map(String::from)
        .to_vec()
}

fn holds_playwright(fake: &FakeSys) -> bool {
    claude_servers(text(fake, CLAUDE_JSON).as_bytes()).contains_key(PLAYWRIGHT_NAME)
}

#[test]
fn claude_is_given_the_servers_browser_through_playwright() {
    let fake = FakeSys::new();
    with_browser(&fake);

    deploy(&context(&fake), &with_claude()).unwrap();

    let tools = fake.lock().tools.clone();
    assert_eq!(
        tools.get(PLAYWRIGHT.tool).map(String::as_str),
        Some(PLAYWRIGHT_VERSION),
        "Playwright MCP must be installed at its pinned version: {tools:?}"
    );

    let servers = claude_servers(text(&fake, CLAUDE_JSON).as_bytes());
    let server = &servers[PLAYWRIGHT_NAME];
    assert!(
        server.command == PLAYWRIGHT.path() && server.args == playwright_command()[1..],
        "playwright must run the shim on the installed Chrome, headless and isolated: {server:?}"
    );

    assert!(
        text(&fake, SETTINGS).contains(&format!("\"{BROWSER_ALLOW_RULE}\"")),
        "the browser's tools must run without a prompt: {}",
        text(&fake, SETTINGS)
    );

    assert!(configured(&context(&fake), &with_claude()), "a client holding both servers reads as configured");

    fake.lock().calls.clear();

    deploy(&context(&fake), &with_claude()).unwrap();
    assert!(mcp_calls(&fake).is_empty(), "a laid browser is not laid again: {:?}", fake.lock().commands());
}

#[test]
fn a_browser_without_its_server_reads_behind() {
    let fake = FakeSys::new();

    deploy(&context(&fake), &with_claude()).unwrap();

    assert!(!holds_playwright(&fake), "no browser, no playwright");

    with_browser(&fake);

    assert!(!configured(&context(&fake), &with_claude()), "a browser installed after the client must make it read as behind");
}

#[test]
fn the_server_leaves_with_the_browser() {
    let fake = FakeSys::new();
    with_browser(&fake);

    deploy(&context(&fake), &with_claude()).unwrap();

    fake.lock().files.remove(CHROME);

    assert!(!configured(&context(&fake), &with_claude()), "a server left without its browser reads as behind");

    deploy(&context(&fake), &with_claude()).unwrap();

    assert!(!holds_playwright(&fake), "playwright must go with the browser: {}", text(&fake, CLAUDE_JSON));
    assert!(!text(&fake, SETTINGS).contains(BROWSER_ALLOW_RULE), "its rule goes too");

    assert!(
        claude_servers(text(&fake, CLAUDE_JSON).as_bytes()).contains_key(MCP_NAME) && configured(&context(&fake), &with_claude()),
        "the pupitre server stays"
    );
}

#[test]
fn codex_takes_the_playwright_table() {
    let fake = FakeSys::new();
    with_browser(&fake);

    deploy(&context(&fake), &with_codex()).unwrap();

    let config = text(&fake, CODEX_CONFIG);
    assert!(
        codex_registered(config.as_bytes(), &playwright_server(CHROME)) && codex_registered(config.as_bytes(), &pupitre_server()),
        "both tables must be declared: {config}"
    );
}

#[test]
fn only_the_clients_on_the_machine_are_reached() {
    let fake = FakeSys::new();
    with_browser(&fake);
    fake.lock().files.insert(CLAUDE_CLI.into(), b"claude".to_vec());

    let clients = [with_claude(), with_codex()];
    let ctx = context(&fake);

    assert!(!browser_laid_in(&ctx, &clients), "Claude is on the machine without playwright");

    lay_browser_in(&ctx, &clients).unwrap();

    assert!(
        holds_playwright(&fake) && browser_laid_in(&context(&fake), &clients),
        "Claude must hold playwright: {}",
        text(&fake, CLAUDE_JSON)
    );
    assert!(!present(&fake, CODEX_CONFIG), "a client absent from the machine is left alone");
}

#[test]
fn the_headless_shell_is_among_the_browsers() {
    assert!(BROWSERS.iter().any(|candidate| candidate.starts_with(&format!("{HEADLESS_DIR}/"))));
}
