use super::*;

#[test]
fn a_refusal_reads_its_code_message_and_region() {
    let body = br#"<?xml version="1.0" encoding="UTF-8"?>
<!-- a comment -->
<Error><Code>PermanentRedirect</Code><Message>use &quot;eu&quot; &amp; retry&#33;</Message><Region><![CDATA[eu-west-3]]></Region><Nested><Code>ignored</Code></Nested></Error>"#;

    let parsed = Element::parse(body).unwrap();

    assert_eq!(parsed.name, "Error");
    assert_eq!(parsed.text_of("Code"), "PermanentRedirect");
    assert_eq!(parsed.text_of("Message"), "use \"eu\" & retry!");
    assert_eq!(parsed.text_of("Region"), "eu-west-3");
    assert_eq!(parsed.text_of("Absent"), "");
}

#[test]
fn values_parse_as_go_reads_them_into_fields() {
    let parsed =
        Element::parse(b"<R><Size> 42 </Size><Empty/><IsTruncated>true</IsTruncated><At>2026-09-24T03:00:00.000Z</At><Size>43</Size></R>")
            .unwrap();

    assert_eq!(parsed.int_of("Size").unwrap(), 43);
    assert_eq!(parsed.int_of("Empty").unwrap(), 0);
    assert!(parsed.bool_of("IsTruncated").unwrap());
    assert!(!parsed.bool_of("Absent").unwrap());
    assert_eq!(parsed.time_of("At").unwrap(), time::macros::datetime!(2026-09-24 3:00 UTC));
    assert!(Element::parse(b"<R><Size>x</Size></R>").unwrap().int_of("Size").is_err());
}

#[test]
fn a_cut_or_foreign_body_does_not_parse() {
    assert!(Element::parse(b"").is_err());
    assert!(Element::parse(b"<Error><Code>x</Code>").is_err());
    assert!(Element::parse(b"not xml").is_err());
}

#[test]
fn text_is_escaped_as_encoding_xml_does() {
    assert_eq!(escape_text("\"a\"&<b>'\t\n\r\u{1}"), "&#34;a&#34;&amp;&lt;b&gt;&#39;&#x9;&#xA;&#xD;\u{FFFD}");
}
