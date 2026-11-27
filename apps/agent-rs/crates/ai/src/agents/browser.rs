use modules::{Context, Result};
use runtime::mise;
use sys::file;

use super::mcp::{Server, has_name, has_server, register, unregister_name};
use super::{Target, allow, declared};

/// Where ai.browser unpacks Chrome for Testing's headless shell on arm64, which Google's apt repository does not serve.
pub const HEADLESS_DIR: &str = "/opt/chrome-headless-shell";

pub const PLAYWRIGHT_NAME: &str = "playwright";
pub const PLAYWRIGHT_VERSION: &str = "0.0.83";
/// A screenshot taken without a name lands here, never in the project's repository.
pub const PLAYWRIGHT_OUTPUT: &str = "/home/dev/.cache/playwright-mcp";

pub const BROWSER_ALLOW_RULE: &str = "mcp__playwright";

/// Ubuntu's chromium-browser is left out: it is a snap stub, not a browser.
pub const BROWSERS: [&str; 4] = [
    "/usr/bin/google-chrome-stable",
    "/opt/google/chrome/google-chrome",
    "/opt/chrome-headless-shell/chrome-headless-shell-linux-arm64/chrome-headless-shell",
    "/usr/bin/chromium",
];

pub const PLAYWRIGHT: mise::Cli = mise::Cli { tool: "npm:@playwright/mcp", program: "playwright-mcp" };

pub fn browser(ctx: &dyn sys::Context) -> Option<&'static str> {
    BROWSERS.into_iter().find(|candidate| file::exists(ctx, candidate))
}

pub(super) fn playwright_server(browser: &str) -> Server {
    let command =
        [&PLAYWRIGHT.path(), "--headless", "--isolated", "--no-sandbox", "--executable-path", browser, "--output-dir", PLAYWRIGHT_OUTPUT];

    Server { name: PLAYWRIGHT_NAME.into(), command: command.map(String::from).to_vec() }
}

/// The registration exists exactly when a browser does.
pub fn lay_browser(ctx: &Context, target: &Target) -> Result<()> {
    let Some(client) = &target.mcp else {
        return Ok(());
    };

    let Some(browser) = browser(ctx) else {
        return forget_browser(ctx, target);
    };

    mise::add(ctx, "install-browser-mcp", PLAYWRIGHT.tool, PLAYWRIGHT_VERSION)?;
    register(ctx, client, "register-browser-mcp", &playwright_server(browser))?;

    allow::allow_tools(ctx, target, "allow-browser-tools", BROWSER_ALLOW_RULE)
}

pub(super) fn forget_browser(ctx: &Context, target: &Target) -> Result<()> {
    let Some(client) = &target.mcp else {
        return Ok(());
    };

    allow::disallow_tools(ctx, target, "disallow-browser-tools", BROWSER_ALLOW_RULE)?;

    unregister_name(ctx, client, "unregister-browser-mcp", PLAYWRIGHT_NAME)
}

pub fn browser_laid(ctx: &Context, target: &Target) -> bool {
    let Some(client) = &target.mcp else {
        return true;
    };

    let Some(browser) = browser(ctx) else {
        return !has_name(ctx, client, PLAYWRIGHT_NAME);
    };

    mise::matches(mise::installed(ctx).get(PLAYWRIGHT.tool).map(String::as_str).unwrap_or_default(), PLAYWRIGHT_VERSION)
        && has_server(ctx, client, &playwright_server(browser))
        && allow::tools_allowed(ctx, target, BROWSER_ALLOW_RULE)
}

pub fn lay_browser_everywhere(ctx: &Context) -> Result<()> {
    lay_browser_in(ctx, &declared())
}

pub(super) fn lay_browser_in(ctx: &Context, clients: &[Target]) -> Result<()> {
    for target in installed_clients(ctx, clients) {
        lay_browser(ctx, &target)?;
    }

    Ok(())
}

pub fn browser_laid_everywhere(ctx: &Context) -> bool {
    browser_laid_in(ctx, &declared())
}

pub(super) fn browser_laid_in(ctx: &Context, clients: &[Target]) -> bool {
    installed_clients(ctx, clients).iter().all(|target| browser_laid(ctx, target))
}

/// A machine without mise never held it: no AI client was there to lay it.
pub fn remove_browser_server(ctx: &Context) -> Result<()> {
    if !mise::present(ctx) {
        return Ok(());
    }

    mise::remove(ctx, "remove-browser-mcp", PLAYWRIGHT.tool)
}

fn installed_clients(ctx: &Context, clients: &[Target]) -> Vec<Target> {
    clients.iter().filter(|target| target.mcp.as_ref().is_some_and(|client| file::exists(ctx, &client.cli))).cloned().collect()
}
