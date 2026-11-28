use std::collections::BTreeMap;
use std::net::IpAddr;

use i18n::t;
use modules::Context;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use sys::Command;

pub(super) const HOST_BINDING_OPTION: &str = "com.docker.network.bridge.host_binding_ipv4";
const DEFAULT_BRIDGE_OPTION: &str = "com.docker.network.bridge.default_bridge";
const DEFAULT_BRIDGE_NAME: &str = "bridge";

#[derive(Deserialize)]
pub(super) struct Network {
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "Options", default)]
    options: Option<BTreeMap<String, String>>,
}

impl Network {
    fn option(&self, key: &str) -> &str {
        self.options.as_ref().and_then(|options| options.get(key)).map(String::as_str).unwrap_or_default()
    }

    pub(super) fn is_default_bridge(&self) -> bool {
        self.option(DEFAULT_BRIDGE_OPTION) == "true" || self.name == DEFAULT_BRIDGE_NAME
    }
}

#[derive(Deserialize)]
struct Binding {
    #[serde(rename = "HostIp", default)]
    host_ip: String,
    #[serde(rename = "HostPort", default)]
    host_port: String,
}

type Bindings = Option<BTreeMap<String, Option<Vec<Binding>>>>;

#[derive(Deserialize, Default)]
struct HostConfig {
    #[serde(rename = "PortBindings", default)]
    port_bindings: Bindings,
}

#[derive(Deserialize, Default)]
struct NetworkSettings {
    #[serde(rename = "Ports", default)]
    ports: Bindings,
}

#[derive(Deserialize)]
struct Container {
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "HostConfig", default)]
    host_config: HostConfig,
    #[serde(rename = "NetworkSettings", default)]
    network_settings: NetworkSettings,
}

/// Read from dockerd, not daemon.json: a network keeps its creation options, and an unset binding means 0.0.0.0 and [::].
pub(super) fn open_networks(ctx: &Context) -> Vec<Network> {
    let listed: Vec<Network> =
        inspect(ctx, &["docker", "network", "ls", "--quiet", "--filter", "driver=bridge"], &["docker", "network", "inspect"])
            .unwrap_or_default();

    listed.into_iter().filter(|candidate| !loopback(candidate.option(HOST_BINDING_OPTION))).collect()
}

/// Only ports published without an address count: one published on 0.0.0.0 explicitly was meant to be open.
pub(super) fn open_containers(ctx: &Context) -> Vec<String> {
    let running: Vec<Container> = inspect(ctx, &["docker", "ps", "--quiet"], &["docker", "inspect"]).unwrap_or_default();

    running
        .iter()
        .filter_map(|candidate| {
            let addresses = default_bound(candidate);
            if addresses.is_empty() {
                return None;
            }

            Some(format!("{} ({})", candidate.name.strip_prefix('/').unwrap_or(&candidate.name), addresses.join(", ")))
        })
        .collect()
}

fn default_bound(candidate: &Container) -> Vec<String> {
    let mut addresses = Vec::new();

    let Some(asked) = &candidate.host_config.port_bindings else {
        return addresses;
    };

    for (port, bindings) in asked {
        if !bindings.iter().flatten().any(|binding| binding.host_ip.is_empty()) {
            continue;
        }

        let bound = candidate.network_settings.ports.as_ref().and_then(|ports| ports.get(port)).and_then(Option::as_ref);

        for binding in bound.into_iter().flatten() {
            if !loopback(&binding.host_ip) {
                addresses.push(join_host_port(&binding.host_ip, &binding.host_port));
            }
        }
    }

    addresses
}

fn inspect<T: DeserializeOwned>(ctx: &Context, list: &[&str], describe: &[&str]) -> Option<T> {
    let out = ctx.sys().run(Command::new(list)).ok()?;

    let ids: Vec<&str> = out.stdout.split_whitespace().collect();
    if ids.is_empty() {
        return None;
    }

    let argv: Vec<&str> = describe.iter().copied().chain(ids).collect();
    let described = ctx.sys().run(Command::new(&argv)).ok()?;

    serde_json::from_str(&described.stdout).ok()
}

pub(super) fn loopback(address: &str) -> bool {
    match address.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|mapped| mapped.is_loopback()),
        Err(_) => false,
    }
}

fn join_host_port(host: &str, port: &str) -> String {
    if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") }
}

pub(super) fn published_warning(networks: &[Network], containers: &[String]) -> String {
    let mut parts = Vec::new();

    if !containers.is_empty() {
        parts.push(t!("warn.docker.published.containers", containers.join(" · ")));
    }

    if !networks.is_empty() {
        let names: Vec<&str> = networks.iter().map(|open| open.name.as_str()).collect();
        parts.push(t!("warn.docker.published.networks", names.join(", ")));
    }

    parts.push(t!("warn.docker.published.fix"));

    parts.join(" ; ")
}
