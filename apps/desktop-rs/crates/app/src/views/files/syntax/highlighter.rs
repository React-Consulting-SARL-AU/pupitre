use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui::{AsyncApp, Context, HighlightStyle, SharedString, Task, Window};
use gpui_base::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, Point, Rope,
};
use tree_sitter::{Node, Parser, QueryCursor, StreamingIterator, Tree};

use crate::views::files::syntax::languages::Lang;

fn parser_for(lang: Lang) -> Parser {
    let mut parser = Parser::new();

    parser
        .set_language(&lang.language())
        .unwrap_or_else(|error| panic!("{} grammar: {error}", lang.name()));

    parser
}

/// Nested languages go this deep: a PHP page's HTML, then that HTML's script.
const INJECTION_DEPTH: usize = 2;
const INJECTION_CONTENT: &str = "injection.content";
const INJECTION_LANGUAGE: &str = "injection.language";

/// What the main thread shares with the reparse running in the background: the newest text, the last tree moved
/// by every edit since, the parser while it is home, and the edits made while it was away.
struct Parsed {
    text: Rope,
    tree: Option<Tree>,
    parser: Option<Parser>,
    since: Vec<tree_sitter::InputEdit>,
}

/// What one `styles` call asks for, and the spans found for it so far.
struct Drawing<'a> {
    range: &'a Range<usize>,
    resolver: &'a dyn HighlightStyleResolver,
    spans: Vec<Span>,
}

struct Span {
    range: Range<usize>,
    rank: usize,
    precedence: usize,
    style: HighlightStyle,
}

fn read(text: &Rope, byte: usize) -> &[u8] {
    if byte >= text.len() {
        return &[];
    }

    let (chunk, start) = text.chunk(byte);

    &chunk.as_bytes()[byte - start..]
}

fn point(point: Point) -> tree_sitter::Point {
    tree_sitter::Point::new(point.row, point.column)
}

fn edit_of(edit: &InputEdit) -> tree_sitter::InputEdit {
    tree_sitter::InputEdit {
        start_byte: edit.start_byte,
        old_end_byte: edit.old_end_byte,
        new_end_byte: edit.new_end_byte,
        start_position: point(edit.start_position),
        old_end_position: point(edit.old_end_position),
        new_end_position: point(edit.new_end_position),
    }
}

fn slice<'a>(text: &'a Rope, node: Node) -> impl Iterator<Item = &'a str> + use<'a> {
    let end = node.end_byte().min(text.len());
    let start = node.start_byte().min(end);

    text.slice(start..end).chunks()
}

/// Where another grammar takes over within `range`, as the language's injection query says, and which grammar.
fn injections_in(
    lang: Lang,
    tree: &Tree,
    text: &Rope,
    range: &Range<usize>,
) -> Vec<(Lang, tree_sitter::Range)> {
    let Some(query) = lang.injections() else {
        return Vec::new();
    };

    let content = query.capture_index_for_name(INJECTION_CONTENT);
    let named = query.capture_index_for_name(INJECTION_LANGUAGE);
    let source = |node: Node| slice(text, node).map(str::as_bytes);
    let mut cursor = QueryCursor::new();
    let mut found = Vec::new();

    cursor.set_byte_range(range.clone());

    let mut matches = cursor.matches(query, tree.root_node(), source);

    while let Some(hit) = matches.next() {
        let set = query
            .property_settings(hit.pattern_index)
            .iter()
            .find(|property| &*property.key == INJECTION_LANGUAGE)
            .and_then(|property| property.value.as_deref().map(str::to_owned));
        let name = set.or_else(|| {
            hit.captures
                .iter()
                .find(|capture| Some(capture.index) == named)
                .map(|capture| slice(text, capture.node).collect::<String>())
        });
        let Some(inner) = name.as_deref().and_then(Lang::injected) else {
            continue;
        };

        found.extend(
            hit.captures
                .iter()
                .filter(|capture| Some(capture.index) == content)
                .map(|capture| (inner, capture.node.range())),
        );
    }

    found
}

/// Outer spans first, so an inner token is drawn over the node holding it; on the same node, the higher precedence.
fn paint(range: &Range<usize>, mut spans: Vec<Span>) -> Vec<(Range<usize>, HighlightStyle)> {
    spans.sort_by(|a, b| {
        a.range
            .start
            .cmp(&b.range.start)
            .then(b.range.end.cmp(&a.range.end))
            .then(a.rank.cmp(&b.rank))
            .then(a.precedence.cmp(&b.precedence))
    });

    let mut points: Vec<usize> = spans
        .iter()
        .flat_map(|span| [span.range.start, span.range.end])
        .chain([range.start, range.end])
        .filter(|at| range.contains(at) || *at == range.end)
        .collect();

    points.sort_unstable();
    points.dedup();

    let mut runs: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let mut active: Vec<&Span> = Vec::new();
    let mut next = 0;

    for pair in points.windows(2) {
        let (from, to) = (pair[0], pair[1]);

        active.retain(|span| span.range.end > from);

        while let Some(span) = spans.get(next).filter(|span| span.range.start <= from) {
            if span.range.end > from {
                active.push(span);
            }

            next += 1;
        }

        let style = active
            .iter()
            .fold(HighlightStyle::default(), |style, span| {
                style.highlight(span.style)
            });

        match runs.last_mut() {
            Some((last, drawn)) if *drawn == style => last.end = to,
            _ => runs.push((from..to, style)),
        }
    }

    if runs.is_empty() {
        runs.push((range.clone(), HighlightStyle::default()));
    }

    runs
}

/// Parses off the main thread until the tree has caught up with the text: what is typed meanwhile is parsed after.
async fn reparse(parsed: Rc<RefCell<Parsed>>, cx: &mut AsyncApp) {
    loop {
        let (parser, old, text) = {
            let mut held = parsed.borrow_mut();
            let Some(parser) = held.parser.take() else {
                return;
            };

            (parser, held.tree.clone(), held.text.clone())
        };

        let (parser, tree) = cx
            .background_executor()
            .spawn(async move {
                let mut parser = parser;
                let tree =
                    parser.parse_with_options(&mut |byte, _| read(&text, byte), old.as_ref(), None);

                (parser, tree)
            })
            .await;

        let mut held = parsed.borrow_mut();
        let behind = !held.since.is_empty();
        let mut tree = tree;

        if let Some(tree) = tree.as_mut() {
            for edit in held.since.drain(..) {
                tree.edit(&edit);
            }
        }

        if tree.is_some() {
            held.tree = tree;
        }

        held.parser = Some(parser);

        if !behind {
            return;
        }
    }
}

/// Tree-sitter behind gpui-base's highlighting seam: an edit moves the tree at once, the reparse of what it
/// touched runs in the background, and the editor is redrawn when it lands.
pub struct Highlighter {
    lang: Lang,
    parsed: Rc<RefCell<Parsed>>,
    /// Injected text is parsed when it is drawn, one node at a time: a document-wide reparse of it costs a frame many times over.
    injected: RefCell<HashMap<Lang, Parser>>,
    reparsing: Option<Task<()>>,
}

impl Highlighter {
    pub fn new(lang: Lang) -> Self {
        Self {
            lang,
            parsed: Rc::new(RefCell::new(Parsed {
                text: Rope::new(),
                tree: None,
                parser: Some(parser_for(lang)),
                since: Vec::new(),
            })),
            injected: RefCell::default(),
            reparsing: None,
        }
    }

    fn edit(&mut self, edit: &InputEdit, text: &Rope) {
        let edit = edit_of(edit);
        let mut held = self.parsed.borrow_mut();

        if let Some(tree) = held.tree.as_mut() {
            tree.edit(&edit);
        }

        if held.parser.is_none() {
            held.since.push(edit);
        }

        held.text = text.clone();
    }

    /// The first read is parsed at once, so a file opens coloured.
    fn parse_now(&mut self, text: &Rope) {
        let mut held = self.parsed.borrow_mut();
        let Parsed { tree, parser, .. } = &mut *held;
        let Some(parser) = parser.as_mut() else {
            return;
        };
        let old = tree.take();

        *tree = parser.parse_with_options(&mut |byte, _| read(text, byte), old.as_ref(), None);
        held.text = text.clone();
    }

    fn refresh(&mut self, text: &Rope, cx: &mut Context<EditorState>) {
        let (first, away) = {
            let held = self.parsed.borrow();

            (held.tree.is_none(), held.parser.is_none())
        };

        if first {
            self.parse_now(text);
        } else if !away {
            let parsed = self.parsed.clone();

            self.reparsing = Some(cx.spawn(async move |editor, cx| {
                reparse(parsed, cx).await;

                let _ = editor.update(cx, |_, cx| cx.notify());
            }));
        }
    }

    fn parse_injected(&self, lang: Lang, at: tree_sitter::Range, text: &Rope) -> Option<Tree> {
        let mut parsers = self.injected.borrow_mut();
        let parser = parsers.entry(lang).or_insert_with(|| parser_for(lang));

        parser.set_included_ranges(&[at]).ok()?;
        parser.parse_with_options(&mut |byte, _| read(text, byte), None, None)
    }

    /// Each language another one hands over to is coloured over its own node, drawn above the host's tokens.
    fn inject(&self, host: Lang, tree: &Tree, text: &Rope, depth: usize, drawing: &mut Drawing) {
        if depth > INJECTION_DEPTH {
            return;
        }

        for (inner, at) in injections_in(host, tree, text, drawing.range) {
            if let Some(parsed) = self.parse_injected(inner, at, text) {
                collect(
                    inner,
                    &parsed,
                    text,
                    depth,
                    drawing.range,
                    drawing.resolver,
                    &mut drawing.spans,
                );
                self.inject(inner, &parsed, text, depth + 1, drawing);
            }
        }
    }
}

fn collect(
    lang: Lang,
    tree: &Tree,
    text: &Rope,
    rank: usize,
    range: &Range<usize>,
    resolver: &dyn HighlightStyleResolver,
    spans: &mut Vec<Span>,
) {
    let query = lang.query();
    let names = query.capture_names();
    let later_wins = lang.later_pattern_wins();
    let source = |node: Node| slice(text, node).map(str::as_bytes);
    let mut cursor = QueryCursor::new();

    cursor.set_byte_range(range.clone());

    let mut captures = cursor.captures(query, tree.root_node(), source);

    while let Some((found, index)) = captures.next() {
        let capture = found.captures[*index];

        if let Some(style) = resolver.style(names[capture.index as usize]) {
            spans.push(Span {
                range: capture.node.byte_range(),
                rank,
                precedence: if later_wins {
                    found.pattern_index
                } else {
                    usize::MAX - found.pattern_index
                },
                style,
            });
        }
    }
}

impl InputHighlighter for Highlighter {
    fn language(&self) -> SharedString {
        self.lang.name().into()
    }

    fn update(
        &mut self,
        edit: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        if let Some(edit) = edit {
            self.edit(&edit, text);
        }

        self.refresh(text, cx);
    }

    fn update_batch(
        &mut self,
        edits: &[(InputEdit, Rope)],
        _: bool,
        _: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        for (edit, text) in edits {
            self.edit(edit, text);
        }

        if let Some((_, text)) = edits.last() {
            self.refresh(text, cx);
        }
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let held = self.parsed.borrow();
        let mut drawing = Drawing {
            range,
            resolver,
            spans: Vec::new(),
        };

        if let Some(tree) = held.tree.as_ref() {
            collect(
                self.lang,
                tree,
                &held.text,
                0,
                range,
                resolver,
                &mut drawing.spans,
            );
            self.inject(self.lang, tree, &held.text, 1, &mut drawing);
        }

        paint(range, drawing.spans)
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui::{FontStyle, FontWeight, TestAppContext};
    use gpui_base::input::RopeExt;
    use ui::{Appearance, Theme};

    use super::*;
    use crate::testing;
    use crate::views::files::syntax::Tones;

    fn tones() -> Tones {
        Tones::new(&Theme::new(Appearance::Light))
    }

    fn tone(capture: &str) -> HighlightStyle {
        tones()
            .style(capture)
            .unwrap_or_else(|| panic!("no tone for {capture}"))
    }

    fn opened(lang: Lang, text: &str) -> Highlighter {
        let mut highlighter = Highlighter::new(lang);

        highlighter.parse_now(&Rope::from_str(text));
        highlighter
    }

    fn style_at(highlighter: &Highlighter, text: &str, word: &str) -> HighlightStyle {
        let at = text.find(word).expect("the word is in the text");
        let all = 0..text.len();

        highlighter
            .styles(&all, &tones())
            .into_iter()
            .find(|(range, _)| range.contains(&at))
            .map(|(_, style)| style)
            .unwrap_or_default()
    }

    fn insertion(before: &str, at: usize, typed: &str) -> (InputEdit, Rope, String) {
        let old = Rope::from_str(before);
        let after = format!("{}{typed}{}", &before[..at], &before[at..]);
        let new = Rope::from_str(&after);
        let end = at + typed.len();
        let edit = InputEdit {
            start_byte: at,
            old_end_byte: at,
            new_end_byte: end,
            start_position: old.offset_to_point(at),
            old_end_position: old.offset_to_point(at),
            new_end_position: new.offset_to_point(end),
        };

        (edit, new, after)
    }

    /// What `update` does, with the background reparse handed to the test's executor.
    fn typed(highlighter: &mut Highlighter, edit: &InputEdit, text: &Rope, cx: &TestAppContext) {
        highlighter.edit(edit, text);

        let parsed = highlighter.parsed.clone();

        highlighter.reparsing = Some(cx.spawn(async move |mut cx| reparse(parsed, &mut cx).await));
    }

    #[test]
    fn tokens_take_electron_s_tones() {
        let text = "const answer = 42; // the answer\nexport function ask(name: string) {}\n";
        let highlighter = opened(Lang::TypeScript, text);
        let theme = Theme::new(Appearance::Light);

        assert_eq!(style_at(&highlighter, text, "const"), tone("keyword"));
        assert_eq!(
            style_at(&highlighter, text, "42").color,
            Some(theme.colors.warn)
        );
        assert_eq!(
            style_at(&highlighter, text, "the answer").font_style,
            Some(FontStyle::Italic)
        );
        assert_eq!(style_at(&highlighter, text, "ask"), tone("function"));
        assert_eq!(style_at(&highlighter, text, " = ").color, None);
    }

    #[test]
    fn a_specific_pattern_wins_over_the_generic_one_on_the_same_node() {
        let function = tone("function");
        let rust = "fn launch() { serve() }\n";
        let go = "func main() { serve() }\n";
        let kotlin = "fun greet(name: String) = println(name)\n";
        let python = "class Server:\n    pass\nServer()\n";

        assert_eq!(
            style_at(&opened(Lang::Rust, rust), rust, "launch"),
            function
        );
        assert_eq!(style_at(&opened(Lang::Rust, rust), rust, "serve"), function);
        assert_eq!(style_at(&opened(Lang::Go, go), go, "serve"), function);
        assert_eq!(
            style_at(&opened(Lang::Kotlin, kotlin), kotlin, "greet"),
            function
        );
        assert_eq!(
            style_at(&opened(Lang::Python, python), python, "Server()"),
            tone("constructor")
        );
    }

    #[test]
    fn the_runs_cover_the_asked_range_in_order() {
        let text = "fn main() {\n    let name = \"pupitre\";\n}\n";
        let highlighter = opened(Lang::Rust, text);
        let range = 4..30;
        let runs = highlighter.styles(&range, &tones());

        assert_eq!(runs.first().map(|(run, _)| run.start), Some(range.start));
        assert_eq!(runs.last().map(|(run, _)| run.end), Some(range.end));
        assert!(runs.windows(2).all(|pair| pair[0].0.end == pair[1].0.start));
    }

    #[gpui::test]
    fn edits_typed_during_a_reparse_land_in_the_next_one(cx: &mut TestAppContext) {
        let before = "def greet(name):\n    return name\n";
        let mut highlighter = opened(Lang::Python, before);
        let (first, rope, middle) = insertion(before, before.len(), "\n# a \"note\"\n");

        typed(&mut highlighter, &first, &rope, cx);

        let (second, rope, after) = insertion(&middle, middle.len(), "x = 'text'\n");

        highlighter.edit(&second, &rope);
        testing::settle(&cx.executor());

        let fresh = opened(Lang::Python, &after);
        let all = 0..after.len();

        assert!(highlighter.parsed.borrow().parser.is_some());
        assert_eq!(
            highlighter.styles(&all, &tones()),
            fresh.styles(&all, &tones())
        );
        assert_eq!(style_at(&highlighter, &after, "'text'"), tone("string"));
    }

    #[test]
    fn markdown_reads_its_inline_text_and_html_its_scripts() {
        let page = "# Pupitre\n\nA **server** you own.\n";
        let markdown = opened(Lang::Markdown, page);

        assert_eq!(
            style_at(&markdown, page, "Pupitre").font_weight,
            Some(FontWeight::SEMIBOLD)
        );
        assert_eq!(
            style_at(&markdown, page, "server").font_weight,
            Some(FontWeight::SEMIBOLD)
        );

        let html = "<p>hi</p>\n<script>const a = 1;</script>\n";
        let page = opened(Lang::Html, html);

        assert_eq!(style_at(&page, html, "const"), tone("keyword"));
    }

    #[test]
    fn a_fence_takes_its_language_and_php_its_page() {
        let page = "# Run\n\n```ts\nlet port = 3000;\n```\n";
        let markdown = opened(Lang::Markdown, page);

        assert_eq!(style_at(&markdown, page, "let"), tone("keyword"));
        assert_eq!(
            style_at(&markdown, page, "3000").color,
            tone("number").color
        );

        let php = "<ul class=\"list\"><?php echo $name; ?></ul>\n<script>const a = 1;</script>\n";
        let shop = opened(Lang::Php, php);

        assert_eq!(style_at(&shop, php, "ul"), tone("tag"));
        assert_eq!(style_at(&shop, php, "echo"), tone("keyword"));
        assert_eq!(style_at(&shop, php, "const"), tone("keyword"));
    }

    /// The main thread's share of a keystroke: moving the tree and colouring sixty lines; the reparse runs aside.
    #[gpui::test]
    fn typing_in_ten_thousand_lines_stays_within_a_frame(cx: &mut TestAppContext) {
        for (lang, line) in [
            (
                Lang::TypeScript,
                "export const value = compute(\"label\", 42); // note\n",
            ),
            (Lang::Markdown, "Some **strong** text and `code`.\n\n"),
        ] {
            let text = line.repeat(10_000);
            let mut highlighter = opened(lang, &text);
            let middle = line.len() * 5_000;
            let window = middle..middle + line.len() * 60;
            let mut current = text;
            let mut slowest = Duration::ZERO;
            let mut aside = Duration::ZERO;

            highlighter.styles(&window, &tones());

            for round in 0..20 {
                let (edit, rope, after) = insertion(&current, middle + round, "x");
                let started = Instant::now();

                typed(&mut highlighter, &edit, &rope, cx);
                highlighter.styles(&window, &tones());
                slowest = slowest.max(started.elapsed());

                let parsing = Instant::now();

                testing::settle(&cx.executor());
                aside = aside.max(parsing.elapsed());
                current = after;
            }

            println!(
                "{}, 10 000 lines: keystroke {slowest:?} on the main thread, reparse {aside:?} aside",
                lang.name()
            );
            assert!(slowest < Duration::from_millis(16), "{slowest:?}");
        }
    }
}
