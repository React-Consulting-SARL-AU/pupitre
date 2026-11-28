use modules::Registry;
use sys::Output;

mod commands;
pub mod github;
pub mod infisical;
pub mod neon;
pub mod onepassword;
pub mod stripe;
pub mod supabase;
mod token;
pub mod vercel;
pub mod wrangler;

pub use commands::register_commands;

/// Go's blank imports of each tool package: the daemon registers the catalogue through these.
pub fn register(registry: &mut Registry) {
    registry.register(github::Module);
    registry.register(infisical::Module);
    registry.register(neon::Module);
    registry.register(onepassword::Module);
    registry.register(stripe::Module);
    registry.register(supabase::Module);
    registry.register(vercel::Module);
    registry.register(wrangler::Module);
}

/// Go hands back what a command printed even when it fails; the flag says whether it succeeded.
fn answered(result: sys::Result<Output>) -> (Output, bool) {
    match result {
        Ok(out) => (out, true),
        Err(error) => (error.output().cloned().unwrap_or_default(), false),
    }
}

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
