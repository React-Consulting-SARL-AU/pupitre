use std::ops::Range;

const SCHEMES: [&str; 4] = ["https://", "http://", "ssh://", "file://"];
const STOPS: [char; 5] = ['"', '\'', '<', '>', '`'];
const TRAILING: [char; 8] = ['.', ',', ';', ':', '!', '?', '\'', '"'];
const LONGEST: usize = 2048;
const SHORTEST_BODY: usize = 4;

/// The addresses a journal line holds, as `lib/addresses.ts` finds them, in byte ranges of the line.
pub fn addresses(line: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut from = 0;

    while let Some((start, scheme)) = next_scheme(line, from) {
        let body_start = start + scheme.len();
        let body_end = line[body_start..]
            .char_indices()
            .find(|(_, c)| c.is_whitespace() || STOPS.contains(c))
            .map_or(line.len(), |(at, _)| body_start + at)
            .min(body_start + LONGEST);

        if body_end - body_start < SHORTEST_BODY {
            from = body_start;
            continue;
        }

        let end = start + trimmed(&line[start..body_end]).len();

        found.push(start..end);
        from = end.max(body_start);
    }

    found
}

fn next_scheme(line: &str, from: usize) -> Option<(usize, &'static str)> {
    SCHEMES
        .iter()
        .filter_map(|scheme| line[from..].find(scheme).map(|at| (from + at, *scheme)))
        .min_by_key(|(at, _)| *at)
}

/// A closing bracket only belongs to the address when it closes one opened inside it.
fn trimmed(raw: &str) -> &str {
    let mut address = raw.trim_end_matches(TRAILING);

    while address.ends_with(')') && address.matches('(').count() < address.matches(')').count() {
        address = address[..address.len() - 1].trim_end_matches(TRAILING);
    }

    address
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(line: &str) -> Vec<&str> {
        addresses(line)
            .into_iter()
            .map(|range| &line[range])
            .collect()
    }

    #[test]
    fn finds_an_address_and_leaves_the_sentence_end() {
        assert_eq!(
            found("Local: http://127.0.0.1:3000/."),
            ["http://127.0.0.1:3000/"]
        );
    }

    #[test]
    fn keeps_a_bracket_opened_inside_the_address() {
        assert_eq!(
            found("see (https://en.wikipedia.org/wiki/Rust_(language))"),
            ["https://en.wikipedia.org/wiki/Rust_(language)"]
        );
    }

    #[test]
    fn a_line_without_address_has_none() {
        assert!(found("GET /api/health 200 3ms").is_empty());
        assert!(found("http://").is_empty());
    }
}
