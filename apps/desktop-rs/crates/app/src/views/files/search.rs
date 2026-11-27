use std::ops::Range;

use regex::{Regex, RegexBuilder};

/// Counting stops here so a huge file never stalls the panel, as Electron's `MATCH_CAP`.
pub const MATCH_CAP: usize = 1000;

/// CodeMirror's `SearchQuery`: the words looked for, and how.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub case: bool,
    pub word: bool,
    pub regexp: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Nothing,
    Invalid,
    Matches(Vec<Range<usize>>),
}

impl Found {
    pub fn ranges(&self) -> &[Range<usize>] {
        match self {
            Self::Matches(ranges) => ranges,
            Self::Nothing | Self::Invalid => &[],
        }
    }

    pub fn capped(&self) -> bool {
        self.ranges().len() >= MATCH_CAP
    }
}

impl Query {
    fn regex(&self) -> Option<Regex> {
        let pattern = if self.regexp {
            self.text.clone()
        } else {
            regex::escape(&self.text)
        };
        let pattern = if self.word {
            format!(r"\b(?:{pattern})\b")
        } else {
            pattern
        };

        RegexBuilder::new(&pattern)
            .case_insensitive(!self.case)
            .multi_line(true)
            .build()
            .ok()
    }

    /// Empty matches are skipped, as CodeMirror does: `a*` would otherwise match between every letter.
    pub fn find(&self, text: &str) -> Found {
        if self.text.is_empty() {
            return Found::Nothing;
        }

        let Some(regex) = self.regex() else {
            return Found::Invalid;
        };

        Found::Matches(
            regex
                .find_iter(text)
                .filter(|found| !found.is_empty())
                .take(MATCH_CAP)
                .map(|found| found.range())
                .collect(),
        )
    }

    /// In a regular expression, `$1` and `${name}` take what the match captured.
    pub fn replacement(&self, text: &str, at: &Range<usize>, with: &str) -> String {
        let captured = self
            .regexp
            .then(|| self.regex())
            .flatten()
            .and_then(|regex| regex.captures_at(text, at.start))
            .filter(|captured| captured.get(0).is_some_and(|whole| whole.range() == *at));

        match captured {
            Some(captured) => {
                let mut expanded = String::new();

                captured.expand(with, &mut expanded);
                expanded
            }
            None => with.to_owned(),
        }
    }

    /// Every match, past the count's cap too; `None` when nothing matches.
    pub fn replace_all(&self, text: &str, with: &str) -> Option<String> {
        let regex = self.regex().filter(|_| !self.text.is_empty())?;
        let mut replaced = String::with_capacity(text.len());
        let mut last = 0;
        let mut any = false;

        for captured in regex.captures_iter(text) {
            let Some(whole) = captured.get(0).filter(|whole| !whole.is_empty()) else {
                continue;
            };

            replaced.push_str(&text[last..whole.start()]);

            if self.regexp {
                captured.expand(with, &mut replaced);
            } else {
                replaced.push_str(with);
            }

            last = whole.end();
            any = true;
        }

        replaced.push_str(&text[last..]);
        any.then_some(replaced)
    }
}

/// The match after the selection, or before it, wrapping round the file.
pub fn step(ranges: &[Range<usize>], selected: &Range<usize>, forward: bool) -> Option<usize> {
    if ranges.is_empty() {
        return None;
    }

    let found = if forward {
        ranges
            .iter()
            .position(|range| range.start >= selected.end && *range != *selected)
            .unwrap_or(0)
    } else {
        ranges
            .iter()
            .rposition(|range| range.end <= selected.start && *range != *selected)
            .unwrap_or(ranges.len() - 1)
    };

    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(text: &str) -> Query {
        Query {
            text: text.to_owned(),
            ..Query::default()
        }
    }

    #[test]
    fn a_plain_query_ignores_case_unless_asked() {
        let text = "Port port PORT";

        assert_eq!(query("port").find(text).ranges().len(), 3);
        assert_eq!(
            Query {
                case: true,
                ..query("port")
            }
            .find(text)
            .ranges(),
            [Range { start: 5, end: 9 }]
        );
        assert_eq!(
            query("a.b").find("axb a.b").ranges(),
            [Range { start: 4, end: 7 }]
        );
    }

    #[test]
    fn a_whole_word_skips_the_word_inside_another() {
        let whole = Query {
            word: true,
            ..query("port")
        };

        assert_eq!(
            whole.find("port export ports port"),
            Found::Matches(vec![0..4, 18..22])
        );
    }

    #[test]
    fn a_regular_expression_finds_and_replaces_with_its_groups() {
        let regexp = Query {
            regexp: true,
            ..query(r"(\w+)=(\d+)")
        };
        let text = "PORT=3000\nHOST=x\nWORKERS=4";

        assert_eq!(regexp.find(text), Found::Matches(vec![0..9, 17..26]));
        assert_eq!(regexp.replacement(text, &(0..9), "$2:$1"), "3000:PORT");
        assert_eq!(
            regexp.replace_all(text, "${1}_SET").as_deref(),
            Some("PORT_SET\nHOST=x\nWORKERS_SET")
        );
        assert_eq!(
            Query {
                regexp: true,
                ..query("(unclosed")
            }
            .find(text),
            Found::Invalid
        );
        assert_eq!(
            Query {
                regexp: true,
                ..query("x*")
            }
            .find("ab"),
            Found::Matches(Vec::new())
        );
    }

    #[test]
    fn counting_stops_at_the_cap() {
        let found = query("a").find(&"a".repeat(MATCH_CAP + 5));

        assert_eq!(found.ranges().len(), MATCH_CAP);
        assert!(found.capped());
    }

    #[test]
    fn stepping_wraps_round_the_file() {
        let ranges = [2..4, 10..12, 20..22];

        assert_eq!(step(&ranges, &(0..0), true), Some(0));
        assert_eq!(step(&ranges, &(2..4), true), Some(1));
        assert_eq!(step(&ranges, &(20..22), true), Some(0));
        assert_eq!(step(&ranges, &(10..12), false), Some(0));
        assert_eq!(step(&ranges, &(1..1), false), Some(2));
        assert_eq!(step(&[], &(0..0), true), None);
    }
}
