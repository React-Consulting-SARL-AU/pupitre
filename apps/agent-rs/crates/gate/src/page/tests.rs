use i18n::Locale;

use super::render;

#[test]
fn the_page_carries_where_to_come_back_escaped_for_an_attribute() {
    let page = render(Locale::En, "/a?b='c'&d=\"e\"+<f>", "gate.page.refused", false);

    assert!(page.contains(r#"<input type="hidden" name="next" value="/a?b=&#39;c&#39;&amp;d=&#34;e&#34;&#43;&lt;f&gt;">"#), "{page}");
    assert!(page.contains(r#"<form method="post" action="/.pupitre/login">"#), "{page}");
    assert!(page.contains(r#"<p class="problem" role="alert">"#), "{page}");
    assert!(page.starts_with("<!doctype html>\n<html lang=\"en\">\n"), "{page}");
}

#[test]
fn a_throttled_page_holds_no_form_and_says_why() {
    let page = render(Locale::Fr, "/", "gate.page.refused", true);

    assert!(!page.contains("<form"), "{page}");
    assert!(page.contains("<html lang=\"fr\">"), "{page}");
    assert!(
        page.contains(&format!(
            r#"<p class="problem" role="alert">{}</p>"#,
            super::escape(&i18n::in_locale(Locale::Fr, "gate.page.throttled", &[]))
        )),
        "{page}"
    );
}

#[test]
fn a_page_without_a_problem_keeps_its_empty_line() {
    let page = render(Locale::En, "//evil.example", "", false);

    assert!(page.contains("</p>\n\n<form"), "{page}");
    assert!(page.contains(r#"name="next" value="/""#), "an address of another site comes back as the root:\n{page}");
}

#[test]
fn a_value_holding_a_slot_name_is_never_filled_in_turn() {
    let page = render(Locale::En, "/{label}", "", false);

    assert!(page.contains(r#"value="/{label}""#), "{page}");
}
