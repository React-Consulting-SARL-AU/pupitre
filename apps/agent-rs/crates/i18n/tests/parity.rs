use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

const GO_CATALOGUE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../agent/internal/i18n/");

type Phrases = BTreeMap<String, (String, String)>;

#[test]
fn every_sentence_is_byte_identical_to_the_go_catalogue() {
    let go = go_catalogue();

    let rust_keys: Vec<&str> = i18n::keys();
    let go_keys: Vec<&str> = go.keys().map(String::as_str).collect();
    assert_eq!(rust_keys, go_keys, "the Rust and Go catalogues hold different keys");

    for (key, (fr, en)) in &go {
        let message = i18n::message(key).expect("a key listed by keys() resolves");

        assert_eq!(message.fr, fr, "{key}: the French phrase differs from Go");
        assert_eq!(message.en, en, "{key}: the English phrase differs from Go");
    }
}

#[test]
fn the_go_parser_reads_every_string_form() {
    let source = r#"var sample = map[string]Message{
	// a comment
	"a": {
		FR: `raw "quoted" \n`,
		EN: "tab\there \"q\" \U000000e9\x41\101\\" + ` joined`,
	},
}"#;

    let catalogues = parse_file(source);
    let (fr, en) = &catalogues["sample"]["a"];

    assert_eq!(fr, "raw \"quoted\" \\n");
    assert_eq!(en, "tab\there \"q\" \u{e9}AA\\ joined");
}

/// The catalogue as Go's init builds it: the base map, then each part in order, a later part winning a shared key.
fn go_catalogue() -> Phrases {
    let directory = Path::new(GO_CATALOGUE);
    let mut catalogues: HashMap<String, Phrases> = HashMap::new();

    for entry in fs::read_dir(directory).expect("the Go catalogue folder is readable") {
        let path = entry.expect("a folder entry").path();
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();

        if name.starts_with("catalog") && name.ends_with(".go") && !name.ends_with("_test.go") {
            catalogues.extend(parse_file(&fs::read_to_string(&path).expect("a readable Go file")));
        }
    }

    let init = fs::read_to_string(directory.join("i18n.go")).expect("i18n.go is readable");
    let mut merged = catalogues.remove("catalog").expect("the base catalogue");

    for part in parts_order(&init) {
        let phrases = catalogues.remove(&part).unwrap_or_else(|| panic!("{part} is listed in init but defined nowhere"));
        merged.extend(phrases);
    }

    assert!(catalogues.is_empty(), "catalogues missing from init's parts: {:?}", catalogues.keys());

    merged
}

fn parts_order(init: &str) -> Vec<String> {
    let start = init.find("parts := []map[string]Message{").expect("init lists its parts");
    let body = &init[start..];
    let open = body.find('{').expect("the parts literal opens") + 1;
    let close = body.find('}').expect("the parts literal closes");

    body[open..close].split(',').map(str::trim).filter(|name| !name.is_empty()).map(str::to_string).collect()
}

fn parse_file(source: &str) -> HashMap<String, Phrases> {
    let mut catalogues = HashMap::new();
    let mut rest = source;

    while let Some(at) = rest.find("var ") {
        rest = &rest[at + 4..];

        let Some((name, after)) = rest.split_once(" = map[string]Message{") else {
            continue;
        };

        let mut reader = Reader { text: after };
        catalogues.insert(name.trim().to_string(), reader.entries());
        rest = reader.text;
    }

    catalogues
}

struct Reader<'a> {
    text: &'a str,
}

impl Reader<'_> {
    fn entries(&mut self) -> Phrases {
        let mut phrases = Phrases::new();

        loop {
            self.skip_blanks();

            if self.eat('}') {
                return phrases;
            }

            let key = self.string();
            self.expect(':');
            self.expect('{');

            let mut fr = None;
            let mut en = None;

            loop {
                self.skip_blanks();

                if self.eat('}') {
                    break;
                }

                let field = self.identifier();
                self.expect(':');
                let value = self.expression();
                self.expect(',');

                match field.as_str() {
                    "FR" => fr = Some(value),
                    "EN" => en = Some(value),
                    other => panic!("{key}: unexpected field {other}"),
                }
            }

            self.expect(',');

            let fr = fr.unwrap_or_else(|| panic!("{key}: no FR"));
            let en = en.unwrap_or_else(|| panic!("{key}: no EN"));
            phrases.insert(key, (fr, en));
        }
    }

    fn expression(&mut self) -> String {
        let mut value = self.string();

        while self.eat('+') {
            value.push_str(&self.string());
        }

        value
    }

    fn skip_blanks(&mut self) {
        loop {
            self.text = self.text.trim_start();

            let Some(comment) = self.text.strip_prefix("//") else {
                return;
            };

            self.text = comment.split_once('\n').map_or("", |(_, after)| after);
        }
    }

    fn eat(&mut self, expected: char) -> bool {
        self.skip_blanks();

        match self.text.strip_prefix(expected) {
            Some(after) => {
                self.text = after;
                true
            }
            None => false,
        }
    }

    fn expect(&mut self, expected: char) {
        assert!(self.eat(expected), "expected {expected:?} before {:?}", self.excerpt());
    }

    fn excerpt(&self) -> String {
        self.text.chars().take(60).collect()
    }

    fn identifier(&mut self) -> String {
        self.skip_blanks();

        let end = self.text.find(|character: char| !character.is_ascii_alphanumeric()).unwrap_or(self.text.len());
        let (identifier, after) = self.text.split_at(end);
        self.text = after;

        identifier.to_string()
    }

    fn string(&mut self) -> String {
        self.skip_blanks();

        if let Some(raw) = self.text.strip_prefix('`') {
            let (value, after) = raw.split_once('`').expect("a closed raw string");
            self.text = after;
            return value.replace('\r', "");
        }

        let mut chars = self.text.strip_prefix('"').unwrap_or_else(|| panic!("a string before {:?}", self.excerpt())).chars();
        let mut bytes = Vec::new();

        loop {
            let character = chars.next().expect("a closed interpreted string");

            match character {
                '"' => break,
                '\\' => unescape(&mut chars, &mut bytes),
                other => bytes.extend_from_slice(other.encode_utf8(&mut [0; 4]).as_bytes()),
            }
        }

        self.text = chars.as_str();

        String::from_utf8(bytes).expect("a catalogue phrase is valid UTF-8")
    }
}

fn unescape(chars: &mut std::str::Chars<'_>, bytes: &mut Vec<u8>) {
    let escape = chars.next().expect("an escape sequence");

    let simple = match escape {
        'a' => Some(0x07),
        'b' => Some(0x08),
        'f' => Some(0x0c),
        'n' => Some(b'\n'),
        'r' => Some(b'\r'),
        't' => Some(b'\t'),
        'v' => Some(0x0b),
        '\\' => Some(b'\\'),
        '"' => Some(b'"'),
        '\'' => Some(b'\''),
        _ => None,
    };

    if let Some(byte) = simple {
        bytes.push(byte);
        return;
    }

    match escape {
        'x' => bytes.push(number(chars, 2, 16) as u8),
        'u' | 'U' => {
            let width = if escape == 'u' { 4 } else { 8 };
            let character = char::from_u32(number(chars, width, 16)).expect("a valid code point");
            bytes.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
        }
        '0'..='7' => {
            let rest = number(chars, 2, 8);
            let first = escape.to_digit(8).expect("an octal digit");
            bytes.push((first * 64 + rest) as u8);
        }
        other => panic!("unknown Go escape \\{other}"),
    }
}

fn number(chars: &mut std::str::Chars<'_>, width: usize, radix: u32) -> u32 {
    let digits: String = chars.take(width).collect();

    u32::from_str_radix(&digits, radix).unwrap_or_else(|_| panic!("bad escape digits {digits:?}"))
}
