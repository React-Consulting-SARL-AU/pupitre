use modules::Registry;

pub mod jetbrains;
pub mod vscode;
pub mod zed;

/// Go's blank imports of each editor package: the daemon registers the catalogue through these.
pub fn register(registry: &mut Registry) {
    registry.register(jetbrains::Module);
    registry.register(vscode::Module);
    registry.register(zed::Module);
}

#[cfg(test)]
mod tests;
