use i18n::{Arg, Locale, in_locale};

use crate::LOGIN_PATH;
use crate::handler::safe_next;
use crate::http::Headers;

const HEAD: &str = r#"<!doctype html>
<html lang="{lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex">
<title>{title}</title>
<style>
:root{--bg:#fafafa;--fg:#0a0a0a;--muted:#737373;--line:#e5e5e5;--field:#fff;--danger:#b91c1c}
@media (prefers-color-scheme:dark){:root{--bg:#0a0a0a;--fg:#fafafa;--muted:#a3a3a3;--line:#262626;--field:#171717;--danger:#f87171}}
*{box-sizing:border-box}
body{margin:0;min-height:100vh;display:grid;place-items:center;padding:16px;background:var(--bg);color:var(--fg);font:15px/1.5 ui-sans-serif,system-ui,-apple-system,"Segoe UI",sans-serif}
main{width:100%;max-width:380px}
.mark{font-size:12px;letter-spacing:.08em;text-transform:uppercase;color:var(--muted);margin:0 0 20px}
h1{font-size:22px;font-weight:600;margin:0 0 6px}
p{margin:0;color:var(--muted)}
form{margin-top:24px;display:flex;flex-direction:column;gap:12px}
label{font-size:13px;font-weight:500}
input{width:100%;padding:10px 12px;border:1px solid var(--line);border-radius:8px;background:var(--field);color:var(--fg);font:14px ui-monospace,SFMono-Regular,Menlo,monospace}
input:focus{outline:2px solid var(--fg);outline-offset:1px}
button{padding:10px 12px;border:0;border-radius:8px;background:var(--fg);color:var(--bg);font:inherit;font-weight:500;cursor:pointer}
.problem{margin-top:16px;color:var(--danger);font-size:14px}
.hint{margin-top:24px;font-size:13px}
</style>
</head>
<body>
<main>
<p class="mark">Pupitre</p>
<h1>{title}</h1>
<p>{lead}</p>
"#;

const PROBLEM: &str = r#"<p class="problem" role="alert">{problem}</p>"#;

const FORM: &str = r#"<form method="post" action="{login}">
<input type="hidden" name="next" value="{next}">
<label for="key">{label}</label>
<input id="key" name="key" autocomplete="off" autocapitalize="off" spellcheck="false" placeholder="ppk_…" required autofocus>
<button type="submit">{action}</button>
</form>"#;

const FOOT: &str = r#"
<p class="hint">{hint}</p>
</main>
</body>
</html>
"#;

/// The login page as Go's html/template renders it, every value escaped for where it lands.
pub(crate) fn render(locale: Locale, next: &str, problem: &str, throttled: bool) -> String {
    let say = |key: &str| in_locale(locale, key, &[]);

    let title = say("gate.page.title");
    let mut problem = if problem.is_empty() { String::new() } else { say(problem) };
    if throttled {
        problem = say("gate.page.throttled");
    }

    let mut page = fill(HEAD, &[("lang", locale.as_str()), ("title", &title), ("lead", &say("gate.page.lead"))]);

    if !problem.is_empty() {
        page += &fill(PROBLEM, &[("problem", &problem)]);
    }
    page.push('\n');

    if !throttled {
        page += &fill(
            FORM,
            &[("login", LOGIN_PATH), ("next", &safe_next(next)), ("label", &say("gate.page.label")), ("action", &say("gate.page.action"))],
        );
    }

    page + &fill(FOOT, &[("hint", &say("gate.page.hint"))])
}

/// One pass over the template, so a value that holds a slot's name is never filled in turn.
fn fill(template: &str, slots: &[(&str, &str)]) -> String {
    let mut page = String::with_capacity(template.len());
    let mut rest = template;

    while let Some(open) = rest.find('{') {
        page.push_str(&rest[..open]);
        rest = &rest[open..];

        let slot = rest[1..].find('}').map(|close| &rest[1..=close]);
        match slot.and_then(|name| slots.iter().find(|(slot, _)| *slot == name)) {
            Some((name, value)) => {
                page.push_str(&escape(value));
                rest = &rest[name.len() + 2..];
            }
            None => {
                page.push('{');
                rest = &rest[1..];
            }
        }
    }

    page + rest
}

pub(crate) fn text(locale: Locale, key: &str, args: &[Arg]) -> String {
    in_locale(locale, key, args)
}

/// The visitor's language, not the server's: the page is read by whoever holds the link.
pub(crate) fn locale_of(headers: &Headers) -> Locale {
    let language = headers.get("Accept-Language");
    let first = language.split(',').next().unwrap_or_default();

    if first.trim().to_lowercase().starts_with("fr") {
        return Locale::Fr;
    }

    Locale::En
}

/// html/template's escaper for text, RCDATA and quoted attributes alike.
fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());

    for c in value.chars() {
        match c {
            '\0' => out.push('\u{FFFD}'),
            '"' => out.push_str("&#34;"),
            '&' => out.push_str("&amp;"),
            '\'' => out.push_str("&#39;"),
            '+' => out.push_str("&#43;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }

    out
}

#[cfg(test)]
mod tests;
