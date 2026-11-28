use std::net::IpAddr;

/// http.ProxyFromEnvironment: the proxy Go's default transport would take for this scheme and host:port, None to dial direct.
pub(crate) fn proxy_for(scheme: &str, hostname: &str, port: &str, getenv: impl Fn(&str) -> String) -> Option<String> {
    let first = |names: [&str; 2]| names.into_iter().map(&getenv).find(|value| !value.is_empty()).unwrap_or_default();

    let proxy = match scheme {
        "https" => first(["HTTPS_PROXY", "https_proxy"]),
        "http" if getenv("REQUEST_METHOD").is_empty() => first(["HTTP_PROXY", "http_proxy"]),
        _ => String::new(),
    };

    if proxy.is_empty() {
        return None;
    }

    let port = if port.is_empty() { default_port(scheme) } else { port };
    if !use_proxy(hostname, port, &first(["NO_PROXY", "no_proxy"])) {
        return None;
    }

    Some(if proxy.contains("://") { proxy } else { format!("http://{proxy}") })
}

fn default_port(scheme: &str) -> &'static str {
    if scheme == "https" { "443" } else { "80" }
}

fn use_proxy(hostname: &str, port: &str, no_proxy: &str) -> bool {
    if hostname == "localhost" {
        return false;
    }

    let ip = hostname.parse::<IpAddr>().ok();
    if ip.is_some_and(|ip| ip.is_loopback()) {
        return false;
    }

    let host = hostname.trim().to_lowercase();

    !no_proxy
        .split(',')
        .map(|entry| entry.trim().to_lowercase())
        .filter(|entry| !entry.is_empty())
        .any(|entry| excluded(&entry, &host, port, ip))
}

/// One NO_PROXY entry, read as golang.org/x/net/http/httpproxy reads it.
fn excluded(entry: &str, host: &str, port: &str, ip: Option<IpAddr>) -> bool {
    if entry == "*" {
        return true;
    }

    if let Some((network, bits)) = cidr(entry) {
        return ip.is_some_and(|ip| contains(network, bits, ip));
    }

    let (entry_host, entry_port) = split_host_port(entry).unwrap_or((entry, ""));
    if entry_host.is_empty() {
        return false;
    }

    if let Ok(entry_ip) = entry_host.parse::<IpAddr>() {
        return ip == Some(entry_ip) && (entry_port.is_empty() || entry_port == port);
    }

    let domain = entry_host.strip_prefix('*').filter(|rest| rest.starts_with('.')).unwrap_or(entry_host);
    let (suffix, match_host) = match domain.strip_prefix('.') {
        Some(_) => (domain.to_string(), false),
        None => (format!(".{domain}"), true),
    };

    (host.ends_with(&suffix) || (match_host && host == &suffix[1..])) && (entry_port.is_empty() || entry_port == port)
}

/// net.SplitHostPort for an entry that names a port; IPv6 brackets are dropped.
fn split_host_port(entry: &str) -> Option<(&str, &str)> {
    if let Some(bracketed) = entry.strip_prefix('[') {
        let (host, rest) = bracketed.split_once(']')?;

        return Some((host, rest.strip_prefix(':')?));
    }

    let (host, port) = entry.rsplit_once(':')?;
    if host.contains(':') {
        return None;
    }

    Some((host, port))
}

fn cidr(entry: &str) -> Option<(IpAddr, u32)> {
    let (address, bits) = entry.split_once('/')?;
    let network = address.parse::<IpAddr>().ok()?;
    let bits = bits.parse::<u32>().ok()?;

    let width = if network.is_ipv4() { 32 } else { 128 };
    (bits <= width).then_some((network, bits))
}

fn contains(network: IpAddr, bits: u32, ip: IpAddr) -> bool {
    match (network, ip) {
        (IpAddr::V4(network), IpAddr::V4(ip)) => {
            let mask = u32::MAX.checked_shl(32 - bits).unwrap_or(0);
            u32::from(network) & mask == u32::from(ip) & mask
        }
        (IpAddr::V6(network), IpAddr::V6(ip)) => {
            let mask = u128::MAX.checked_shl(128 - bits).unwrap_or(0);
            u128::from(network) & mask == u128::from(ip) & mask
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> String + 'a {
        move |name| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string()).unwrap_or_default()
    }

    #[test]
    fn an_https_call_takes_https_proxy_alone() {
        let set = [("HTTPS_PROXY", "proxy.corp:3128"), ("http_proxy", "http://other:80")];

        assert_eq!(proxy_for("https", "app.pupitre.studio", "", env(&set)), Some("http://proxy.corp:3128".into()));
        assert_eq!(proxy_for("http", "app.pupitre.studio", "", env(&set)), Some("http://other:80".into()));
        assert_eq!(proxy_for("https", "app.pupitre.studio", "", env(&[("HTTP_PROXY", "http://other:80")])), None);
        assert_eq!(proxy_for("http", "app.pupitre.studio", "", env(&[("HTTP_PROXY", "x:1"), ("REQUEST_METHOD", "GET")])), None);
    }

    #[test]
    fn the_loopback_and_no_proxy_go_direct() {
        let with = |no_proxy: &'static str| [("HTTPS_PROXY", "http://proxy:3128"), ("NO_PROXY", no_proxy)];

        assert_eq!(proxy_for("https", "127.0.0.1", "8787", env(&with(""))), None);
        assert_eq!(proxy_for("https", "localhost", "", env(&with(""))), None);
        assert_eq!(proxy_for("https", "app.pupitre.studio", "", env(&with("*"))), None);
        assert_eq!(proxy_for("https", "app.pupitre.studio", "", env(&with("pupitre.studio"))), None);
        assert_eq!(proxy_for("https", "pupitre.studio", "", env(&with(".pupitre.studio"))), Some("http://proxy:3128".into()));
        assert_eq!(proxy_for("https", "app.pupitre.studio", "", env(&with("*.pupitre.studio:443"))), None);
        assert_eq!(proxy_for("https", "app.pupitre.studio", "", env(&with("pupitre.studio:8443"))), Some("http://proxy:3128".into()));
        assert_eq!(proxy_for("https", "10.1.2.3", "", env(&with("10.0.0.0/8"))), None);
        assert_eq!(proxy_for("https", "10.1.2.3", "", env(&with("10.1.2.4, 192.168.0.0/16"))), Some("http://proxy:3128".into()));
    }
}
