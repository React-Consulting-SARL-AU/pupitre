use std::path::PathBuf;

use pupitre_contract::naming::{Naming, valid_affix};
use pupitre_contract::schema::AGENT_CONTRACT_DIR;
use serde_json::Value;

fn cases(kind: &str) -> Vec<Value> {
    let path = PathBuf::from(AGENT_CONTRACT_DIR).join("naming.fixtures.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} unreadable: {error}", path.display()));
    let fixtures: Value = serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}"));
    let cases = fixtures[kind].as_array().cloned().unwrap_or_default();

    assert!(!cases.is_empty(), "{kind}");
    cases
}

fn text<'a>(case: &'a Value, key: &str) -> &'a str {
    case[key].as_str().unwrap_or_default()
}

fn naming(case: &Value) -> Naming {
    Naming::new(text(case, "prefix"), text(case, "suffix"))
}

#[test]
fn a_name_gets_and_loses_its_affixes_as_the_agent_says() {
    for case in cases("cases") {
        let naming = naming(&case);
        let subdomain = text(&case, "subdomain");

        assert_eq!(
            naming.affixed(subdomain).as_deref(),
            case["affixed"].as_str(),
            "{}",
            text(&case, "name")
        );
        assert_eq!(
            naming.bare(subdomain),
            text(&case, "bare"),
            "{}",
            text(&case, "name")
        );
    }
}

#[test]
fn the_number_of_a_taken_name_goes_before_the_suffix() {
    for case in cases("numbered") {
        let naming = naming(&case);
        let bare = naming.bare(text(&case, "subdomain"));
        let ranked = match case["rank"].as_u64() {
            Some(rank) if rank > 1 => format!("{bare}-{rank}"),
            _ => bare,
        };

        assert_eq!(
            naming.affixed(&ranked).as_deref(),
            case["expect"].as_str(),
            "{}",
            text(&case, "name")
        );
    }
}

#[test]
fn an_affix_is_one_label_with_or_without_its_dash() {
    for valid in ["", "dev", "-dev", "dev-", "a-b", " dev "] {
        assert!(valid_affix(valid), "{valid:?}");
    }

    for refused in ["-", "Dev", "a.b", "a b", "a_b"] {
        assert!(!valid_affix(refused), "{refused:?}");
    }

    assert!(!valid_affix(&"a".repeat(31)));
}

#[test]
fn an_empty_affix_follows_the_server() {
    let server = Naming::new("", "dev");

    assert_eq!(
        Naming::new("lab", "").or(&server),
        Naming::new("lab", "dev")
    );
    assert_eq!(Naming::new("", "-qa").or(&server), Naming::new("", "qa"));
}
