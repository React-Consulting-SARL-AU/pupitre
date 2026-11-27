use percent_encoding::percent_decode_str;
use url::Url;

pub const SCHEME: &str = "pupitre";

const LONGEST_ID: usize = 81;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountQuery {
    DeviceApproved,
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeepLink {
    Server { server_id: String },
    Project { server_id: String, name: String },
    Account(AccountQuery),
}

pub trait Directory {
    fn knows(&self, server_id: &str) -> bool;

    fn declares(&self, server_id: &str, project: &str) -> bool;
}

fn id_ok(value: &str) -> bool {
    let mut chars = value.chars();

    value.len() <= LONGEST_ID
        && chars
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn decoded(part: &str) -> Option<String> {
    let value = percent_decode_str(part).decode_utf8().ok()?;

    id_ok(&value).then(|| value.into_owned())
}

/// A link is someone else's string: its identifiers are looked up among known servers and projects, never trusted.
pub fn parse_deep_link(raw: &str, directory: &dyn Directory) -> Option<DeepLink> {
    let url = Url::parse(raw).ok()?;

    if url.scheme() != SCHEME {
        return None;
    }

    let segments: Vec<&str> = url
        .host_str()
        .into_iter()
        .chain(url.path().split('/'))
        .filter(|part| !part.is_empty())
        .collect();

    match segments.as_slice() {
        ["server", first] => {
            let server_id = decoded(first)?;

            directory
                .knows(&server_id)
                .then_some(DeepLink::Server { server_id })
        }
        ["project", first, second] => {
            let server_id = decoded(first)?;
            let name = decoded(second)?;

            (directory.knows(&server_id) && directory.declares(&server_id, &name))
                .then_some(DeepLink::Project { server_id, name })
        }
        ["account", "callback"] => {
            let approved = url
                .query_pairs()
                .any(|(key, value)| key == "device" && value == "approved");

            Some(DeepLink::Account(if approved {
                AccountQuery::DeviceApproved
            } else {
                AccountQuery::Nothing
            }))
        }
        _ => None,
    }
}

pub fn deep_link_argument(argv: &[String]) -> Option<&str> {
    let prefix = format!("{SCHEME}://");

    argv.iter()
        .map(String::as_str)
        .find(|arg| arg.starts_with(&prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Known;

    impl Directory for Known {
        fn knows(&self, server_id: &str) -> bool {
            server_id == "srv_1"
        }

        fn declares(&self, server_id: &str, project: &str) -> bool {
            server_id == "srv_1" && project == "shop"
        }
    }

    fn parse(raw: &str) -> Option<DeepLink> {
        parse_deep_link(raw, &Known)
    }

    #[test]
    fn a_known_server_opens() {
        assert_eq!(
            parse("pupitre://server/srv_1"),
            Some(DeepLink::Server {
                server_id: "srv_1".into()
            })
        );
        assert_eq!(parse("pupitre://server/srv_2"), None);
    }

    #[test]
    fn a_declared_project_opens() {
        assert_eq!(
            parse("pupitre://project/srv_1/shop"),
            Some(DeepLink::Project {
                server_id: "srv_1".into(),
                name: "shop".into()
            })
        );
        assert_eq!(parse("pupitre://project/srv_1/blog"), None);
        assert_eq!(parse("pupitre://project/srv_1"), None);
    }

    #[test]
    fn identifiers_are_decoded_then_checked() {
        assert_eq!(
            parse("pupitre://server/srv%5F1"),
            Some(DeepLink::Server {
                server_id: "srv_1".into()
            })
        );
        assert_eq!(parse("pupitre://server/%2E%2E"), None);
        assert_eq!(parse("pupitre://server/a%2Fb"), None);
        assert_eq!(parse("pupitre://server/%FF"), None);
    }

    #[test]
    fn extra_segments_and_other_schemes_are_refused() {
        assert_eq!(parse("pupitre://server/srv_1/more"), None);
        assert_eq!(parse("pupitre://project/srv_1/shop/x"), None);
        assert_eq!(parse("https://server/srv_1"), None);
        assert_eq!(parse("pupitre://unknown/srv_1"), None);
        assert_eq!(parse("not a url"), None);
    }

    #[test]
    fn the_account_callback_keeps_only_a_device_approval() {
        assert_eq!(
            parse("pupitre://account/callback?device=approved"),
            Some(DeepLink::Account(AccountQuery::DeviceApproved))
        );
        assert_eq!(
            parse("pupitre://account/callback?token=stolen"),
            Some(DeepLink::Account(AccountQuery::Nothing))
        );
        assert_eq!(parse("pupitre://account/other"), None);
    }

    #[test]
    fn identifiers_are_bounded() {
        let long = "a".repeat(82);

        assert!(id_ok(&"a".repeat(81)));
        assert!(!id_ok(&long));
        assert!(!id_ok("-leading"));
    }

    #[test]
    fn the_argument_is_found_among_argv() {
        let argv = vec![
            "/Applications/Pupitre.app/Contents/MacOS/pupitre".to_owned(),
            "--flag".to_owned(),
            "pupitre://server/srv_1".to_owned(),
        ];

        assert_eq!(deep_link_argument(&argv), Some("pupitre://server/srv_1"));
        assert_eq!(deep_link_argument(&argv[..2]), None);
    }
}
