use url::Url;

use crate::folded::{ScreenRow, fold_rows};

// A machine can print any address: only these hosts, or a flow back to the machine, become a button.
const LOGIN_HOSTS: [&str; 15] = [
    "claude.ai",
    "claude.com",
    "anthropic.com",
    "openai.com",
    "chatgpt.com",
    "nousresearch.com",
    "cursor.com",
    "google.com",
    "opencode.ai",
    "neon.tech",
    "vercel.com",
    "supabase.com",
    "stripe.com",
    "tailscale.com",
    "github.com",
];

const LOOPBACK_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];
const SCHEME: &str = "https://";
const ADDRESS_MIN: usize = 4;
const ADDRESS_MAX: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginAddress {
    pub url: String,
    pub host: String,
}

fn known_host(host: &str) -> bool {
    LOGIN_HOSTS.iter().any(|name| {
        host == *name
            || host
                .strip_suffix(name)
                .is_some_and(|rest| rest.ends_with('.'))
    })
}

/// The CLI listens on the server's loopback while the browser is here: that port must be forwarded.
pub fn loopback_redirect(raw: &str) -> Option<u16> {
    let parsed = Url::parse(raw).ok()?;
    let redirect = parsed
        .query_pairs()
        .find(|(key, _)| key == "redirect_uri")
        .map(|(_, value)| value.into_owned())?;
    let target = Url::parse(&redirect).ok()?;
    let host = target.host_str()?;

    if !LOOPBACK_HOSTS.contains(&host) {
        return None;
    }

    target.port().filter(|port| *port > 0)
}

fn login_of(raw: &str) -> Option<LoginAddress> {
    let trimmed = raw.trim_end_matches(['.', ',', ';', ':', '!', '?']);
    let parsed = Url::parse(trimmed).ok()?;
    let host = parsed.host_str()?.to_owned();
    let url = parsed.to_string();

    (known_host(&host) || loopback_redirect(&url).is_some()).then_some(LoginAddress { url, host })
}

fn ends_address(character: char) -> bool {
    character.is_whitespace() || matches!(character, '"' | '\'' | '<' | '>' | '`' | ')' | ']')
}

fn addresses(row: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = row;

    while let Some(start) = rest.find(SCHEME) {
        let tail = &rest[start + SCHEME.len()..];
        let length = tail.find(ends_address).unwrap_or(tail.len());
        let body: String = tail[..length].chars().take(ADDRESS_MAX).collect();

        if body.chars().count() >= ADDRESS_MIN {
            let end = start + SCHEME.len() + body.len();

            found.push(&rest[start..end]);
            rest = &rest[end..];
        } else {
            rest = &rest[start + SCHEME.len()..];
        }
    }

    found
}

pub fn unwrap(rows: &[String], cols: usize) -> Vec<String> {
    let rows: Vec<ScreenRow> = rows
        .iter()
        .map(|text| ScreenRow {
            text: text.clone(),
            width: text.chars().count(),
        })
        .collect();

    fold_rows(&rows, cols)
        .into_iter()
        .map(|line| line.text)
        .collect()
}

/// The last address wins (a reprint is the live one); a prefix of a known address is a fragment, not a new one.
pub fn login_address(
    rows: &[String],
    cols: usize,
    known: Option<LoginAddress>,
) -> Option<LoginAddress> {
    let mut found = known;

    for line in unwrap(rows, cols) {
        for raw in addresses(&line) {
            let Some(address) = login_of(raw) else {
                continue;
            };

            if !found
                .as_ref()
                .is_some_and(|known| known.url.starts_with(&address.url))
            {
                found = Some(address);
            }
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLS: usize = 40;
    const CLAUDE: &str = "https://claude.ai/oauth/authorize?code=true&client_id=abc&redirect_uri=https%3A%2F%2Fplatform.claude.com%2Foauth%2Fcode%2Fcallback&scope=org%3Acreate_api_key+user%3Aprofile&state=xyz";
    const CODEX: &str = "https://auth.openai.com/oauth/authorize?response_type=code&client_id=app_EMoamEEZ73f0CkXaXp7hrann&redirect_uri=http%3A%2F%2Flocalhost%3A1457%2Fauth%2Fcallback&scope=openid%20profile%20email%20offline_access&code_challenge=XV067cyPa7ZgBs0KFgypllzdYY_SDcD2RiYOLvfsIyw&code_challenge_method=S256&state=zWUR3I5fTFUEZTLSh5J8mytJsWQ1_L6PDi7Hi-HLL0U&originator=codex-tui";

    fn rows(text: &[&str]) -> Vec<String> {
        text.iter().map(|row| (*row).to_owned()).collect()
    }

    fn folded(url: &str, width: usize, margin: usize) -> Vec<String> {
        url.as_bytes()
            .chunks(width)
            .map(|piece| format!("{}{}", " ".repeat(margin), String::from_utf8_lossy(piece)))
            .collect()
    }

    fn address(host: &str, url: &str) -> Option<LoginAddress> {
        Some(LoginAddress {
            host: host.into(),
            url: url.into(),
        })
    }

    fn host_of(rows_: &[&str], cols: usize) -> Option<String> {
        login_address(&rows(rows_), cols, None).map(|address| address.host)
    }

    #[test]
    fn rejoins_a_line_full_to_the_edge_with_the_one_that_follows() {
        let full = "a".repeat(COLS);

        assert_eq!(
            unwrap(&rows(&[&full, "bcd", "e"]), COLS),
            [format!("{full}bcd"), "e".into()]
        );
    }

    #[test]
    fn rejoins_an_indented_line_the_terminal_wrapped_at_the_edge() {
        let first = format!("  {}", "a".repeat(COLS - 2));
        let second = "b".repeat(COLS);

        assert_eq!(
            unwrap(&rows(&[&first, &second, "cd", "e"]), COLS),
            [format!("{first}{second}cd"), "e".into()]
        );
    }

    #[test]
    fn rejoins_a_line_that_stops_at_the_margin_of_a_symmetric_frame() {
        let first = format!(" {}", "a".repeat(COLS - 2));

        assert_eq!(
            unwrap(&rows(&[&first, " bcd", "e"]), COLS),
            [format!("{first}bcd"), "e".into()]
        );
    }

    #[test]
    fn leaves_alone_a_short_line_an_indented_continuation_and_an_empty_line() {
        let full = "a".repeat(COLS);

        assert_eq!(unwrap(&rows(&["abc", "def"]), COLS), ["abc", "def"]);
        assert_eq!(
            unwrap(&rows(&[&full, " def"]), COLS),
            [full.clone(), " def".into()]
        );
        assert_eq!(
            unwrap(&rows(&[&full, "", "def"]), COLS),
            [full, String::new(), "def".into()]
        );
    }

    #[test]
    fn reads_on_a_single_line_amid_what_the_agent_draws() {
        let screen = rows(&[
            "Ouvre https://claude.ai/oauth/authorize?code=true&state=abc",
            "Paste code here if prompted >",
        ]);

        assert_eq!(
            login_address(&screen, 80, None),
            address(
                "claude.ai",
                "https://claude.ai/oauth/authorize?code=true&state=abc"
            )
        );
    }

    #[test]
    fn is_read_back_whole_when_wrapped_or_framed() {
        assert_eq!(
            login_address(&folded(CLAUDE, COLS, 0), COLS, None),
            address("claude.ai", CLAUDE)
        );
        assert_eq!(
            login_address(&folded(CLAUDE, COLS - 2, 1), COLS, None),
            address("claude.ai", CLAUDE)
        );
    }

    #[test]
    fn is_read_back_whole_as_codex_writes_it_indented_then_wrapped_at_the_edge() {
        let mut screen = rows(&[
            "  If the link doesn't open automatically, open the following link to authenticate:",
            " ",
        ]);

        screen.push(format!("  {}", &CODEX[..COLS - 2]));
        screen.extend(folded(&CODEX[COLS - 2..], COLS, 0));
        screen.extend(rows(&["", "  Press esc to cancel"]));

        assert_eq!(
            login_address(&screen, COLS, None),
            address("auth.openai.com", CODEX)
        );
    }

    #[test]
    fn is_read_back_whole_from_a_pane_drawn_beside_a_task_list() {
        const WRANGLER: &str = "https://dash.cloudflare.com/oauth2/auth?response_type=code&client_id=54d11594-84e4-41aa-b438-e81b8fa78ee7&redirect_uri=http%3A%2F%2Flocalhost%3A8976%2Foauth%2Fcallback&scope=k2.read%20offline_access&state=WxjiAZTo&code_challenge=JpvURTkw&code_challenge_method=S256";
        const COLS: usize = 80;
        const LIST: usize = 22;

        let pane = COLS - LIST - 2;
        let text = format!("Opening a link in your default browser: {WRANGLER}");
        let pieces: Vec<String> = text
            .as_bytes()
            .chunks(pane)
            .map(|piece| String::from_utf8_lossy(piece).into_owned())
            .collect();
        let mut screen = vec![format!("{:<LIST$}│ $ vp dev", " »  @pro-drinks/admin#dev")];

        for (index, piece) in pieces.iter().enumerate() {
            let task = if index == 0 {
                " ◎  @pro-drinks/db"
            } else {
                ""
            };

            screen.push(format!("{task:<LIST$}│ {piece}"));
        }

        screen.push(format!("{:<LIST$}│", ""));

        assert_eq!(
            login_address(&screen, COLS, None),
            address("dash.cloudflare.com", WRANGLER)
        );
    }

    #[test]
    fn does_not_mistake_a_piece_of_the_known_address_for_a_new_one() {
        let known = address("claude.ai", CLAUDE);
        let first = folded(CLAUDE, COLS, 0).remove(0);

        assert_eq!(login_address(&[first], COLS, known.clone()), known);
        assert!(
            login_address(
                &rows(&["https://claude.ai/oauth/authorize?state=abc"]),
                COLS,
                known.clone()
            )
            .is_some_and(|found| found.url.contains("state=abc"))
        );
        assert_eq!(login_address(&rows(&["Rien."]), COLS, known.clone()), known);
    }

    #[test]
    fn keeps_the_last_one_when_the_agent_reprints_one() {
        let screen = rows(&[
            "https://claude.ai/oauth/authorize?state=un",
            "https://claude.ai/oauth/authorize?state=deux",
        ]);

        assert!(
            login_address(&screen, 80, None).is_some_and(|found| found.url.contains("state=deux"))
        );
    }

    #[test]
    fn recognises_a_flow_returning_on_a_port_of_the_machine_whatever_the_host() {
        assert_eq!(
            host_of(&["Auth Url: https://oauth2.neon.tech/oauth2/auth?client_id=neonctl&redirect_uri=http%3A%2F%2F127.0.0.1%3A41233%2Fcallback&state=x"], 200).as_deref(),
            Some("oauth2.neon.tech")
        );
        assert_eq!(
            host_of(&["https://auth.exemple.test/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback"], 200).as_deref(),
            Some("auth.exemple.test")
        );
    }

    #[test]
    fn recognises_cursor_and_gemini_logins() {
        assert_eq!(
            host_of(&["Open a browser and navigate to this link: https://cursor.com/loginDeepControl?challenge=abc&uuid=67d2eb92&mode=login&redirectTarget=cli"], 200).as_deref(),
            Some("cursor.com")
        );
        assert_eq!(
            host_of(&["Please visit the following URL to authorize the application:\n\nhttps://accounts.google.com/o/oauth2/v2/auth?client_id=abc&redirect_uri=https%3A%2F%2Fcodeassist.google.com%2Fauthcode&scope=x&state=y"], 200).as_deref(),
            Some("accounts.google.com")
        );
    }

    #[test]
    fn does_not_make_one_out_of_an_arbitrary_address() {
        assert_eq!(host_of(&["https://exemple.test/connexion"], 80), None);
        assert_eq!(
            host_of(
                &["https://exemple.test/a?redirect_uri=https%3A%2F%2Fexemple.test%2Fretour"],
                80
            ),
            None
        );
        assert_eq!(host_of(&["Rien à ouvrir ici."], 80), None);
    }

    #[test]
    fn reads_the_return_port_from_a_loopback_redirect_uri() {
        assert_eq!(
            loopback_redirect(
                "https://claude.ai/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback&state=x"
            ),
            Some(54_545)
        );
        assert_eq!(
            loopback_redirect(
                "https://oauth2.neon.tech/oauth2/auth?redirect_uri=http%3A%2F%2F127.0.0.1%3A41233%2Fcallback"
            ),
            Some(41_233)
        );
    }

    #[test]
    fn has_no_return_port_elsewhere_nor_without_a_port() {
        assert_eq!(
            loopback_redirect(
                "https://claude.ai/oauth/authorize?redirect_uri=https%3A%2F%2Fconsole.anthropic.com%2Foauth%2Fcode%2Fcallback"
            ),
            None
        );
        assert_eq!(
            loopback_redirect(
                "https://exemple.test/a?redirect_uri=http%3A%2F%2Flocalhost%2Fcallback"
            ),
            None
        );
        assert_eq!(loopback_redirect("https://claude.ai/oauth/authorize"), None);
        assert_eq!(loopback_redirect("pas une adresse"), None);
    }

    #[test]
    fn reads_the_address_off_the_headless_grid_once_wrapped_by_the_terminal() {
        let mut screen = crate::screen::Screen::new(crate::screen::Size { cols: 40, rows: 10 });

        screen.feed(format!("Ouvre ce lien :\r\n{CLAUDE}\r\n> ").as_bytes());

        assert_eq!(
            login_address(&screen.lines(), 40, None),
            address("claude.ai", CLAUDE)
        );
    }
}
