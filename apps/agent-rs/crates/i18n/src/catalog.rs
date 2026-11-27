use crate::Message;

mod access;
mod backup;
mod base;
mod cli;
mod commands;
mod engine;
mod fields;
mod files;
mod gate;
mod harden;
mod hints;
mod keys;
mod login;
mod mcp;
mod migrate;
mod modules;
mod probe;
mod registry;
mod selfupdate;
mod state;
mod sudo;
mod uninstall;
mod validate;
mod warnings;

pub(crate) static PARTS: &[&[(&str, Message)]] = &[
    base::CATALOG,
    modules::CATALOG,
    selfupdate::CATALOG,
    probe::CATALOG,
    harden::CATALOG,
    engine::CATALOG,
    state::CATALOG,
    commands::CATALOG,
    cli::CATALOG,
    warnings::CATALOG,
    validate::CATALOG,
    registry::CATALOG,
    fields::CATALOG,
    hints::CATALOG,
    files::CATALOG,
    migrate::CATALOG,
    login::CATALOG,
    backup::CATALOG,
    keys::CATALOG,
    sudo::CATALOG,
    uninstall::CATALOG,
    gate::CATALOG,
    access::CATALOG,
    mcp::CATALOG,
];
