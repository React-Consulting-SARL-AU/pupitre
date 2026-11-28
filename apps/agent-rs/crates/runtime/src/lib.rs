use modules::Registry;

pub mod docker;
pub mod golang;
pub mod java;
pub mod mise;
pub mod node;
pub mod php;
pub mod python;
pub mod ruby;
pub mod rust;
pub mod shell;

/// Go's blank imports of each runtime package: the daemon registers the catalogue through these.
pub fn register(registry: &mut Registry) {
    registry.register(docker::Module);
    registry.register(golang::Module);
    registry.register(java::Module);
    registry.register(node::Module);
    registry.register(php::Module);
    registry.register(python::Module);
    registry.register(ruby::Module);
    registry.register(rust::Module);
}

#[cfg(test)]
mod tests;
