//! The agent's own update, the configuration migration it may owe, and the modules' `upgrade`, in the order the
//! guide imposes: `agent.upgrade`, the channel closed, `agent.migrate`, then the modules.

pub mod banner;
pub mod modules;
#[cfg(all(test, target_os = "macos"))]
mod screenshots;
pub mod store;
