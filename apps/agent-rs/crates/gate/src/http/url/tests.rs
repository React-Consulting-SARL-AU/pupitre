use super::{encode_query, escaped_path, parse_query, path_escape, query_unescape, unescape_path, valid_reference};

#[test]
fn an_escaped_path_comes_back_as_sent_unless_go_would_have_escaped_a_byte() {
    assert_eq!(escaped_path("/deep/path%2Fencoded"), "/deep/path%2Fencoded");
    assert_eq!(escaped_path("/a(b)*[c]!"), "/a(b)*[c]!");
    assert_eq!(escaped_path("/a{b}|c"), "/a%7Bb%7D%7Cc");
    assert_eq!(escaped_path("/caf%C3%A9"), "/caf%C3%A9");
}

#[test]
fn a_bad_escape_is_refused_where_go_refuses_it() {
    assert_eq!(unescape_path("/a%2"), None);
    assert_eq!(unescape_path("/a%zz"), None);
    assert_eq!(unescape_path("/a+b%20c").as_deref(), Some("/a+b c"));
    assert_eq!(query_unescape("a+b%20c").as_deref(), Some("a b c"));
}

#[test]
fn a_query_parses_as_go_parses_it() {
    let pairs = parse_query("a=1&&b&c=%zz&d;e=2&a=3&f=x=y");

    assert_eq!(pairs, vec![("a".into(), "1".into()), ("b".into(), String::new()), ("a".into(), "3".into()), ("f".into(), "x=y".into())]);
}

#[test]
fn values_encode_sorted_by_key_in_their_order() {
    let pairs = vec![("z".into(), "a b".into()), ("a".into(), "2".into()), ("a".into(), "1&".into())];

    assert_eq!(encode_query(pairs), "a=2&a=1%26&z=a+b");
}

#[test]
fn a_name_is_escaped_as_a_path_segment() {
    assert_eq!(path_escape("Simulateur iOS"), "Simulateur%20iOS");
    assert_eq!(path_escape("a/b;c,d?e+f&g"), "a%2Fb%3Bc%2Cd%3Fe+f&g");
    assert_eq!(path_escape("Clé"), "Cl%C3%A9");
}

#[test]
fn a_reference_with_a_control_byte_or_a_bad_escape_is_not_a_url() {
    assert!(valid_reference("/shop/cart?ref=x&tab=2#top"));
    assert!(valid_reference("/a?b=%zz"), "Go leaves the query unchecked");
    assert!(!valid_reference("/a%zz"));
    assert!(!valid_reference("/a#%zz"));
    assert!(!valid_reference("/a\tb"));
}
