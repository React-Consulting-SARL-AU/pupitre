use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::Event;
use quick_xml::reader::Reader;
use time::OffsetDateTime;

/// An element as encoding/xml reads it into a struct: its name, its own character data, its children.
#[derive(Debug, Default)]
pub(crate) struct Element {
    pub(crate) name: String,
    text: String,
    children: Vec<Element>,
}

pub(crate) type Malformed = Box<dyn std::error::Error + Send + Sync>;

impl Element {
    /// The first element of the document; what follows it is not read, as Go does not.
    pub(crate) fn parse(body: &[u8]) -> Result<Element, Malformed> {
        let text = std::str::from_utf8(body)?;
        let mut reader = Reader::from_str(text);
        let mut open: Vec<Element> = Vec::new();

        loop {
            match reader.read_event()? {
                Event::Start(start) => {
                    open.push(Element { name: local(start.local_name().as_ref())?, ..Element::default() });
                }
                Event::Empty(start) => {
                    let element = Element { name: local(start.local_name().as_ref())?, ..Element::default() };

                    match open.last_mut() {
                        Some(parent) => parent.children.push(element),
                        None => return Ok(element),
                    }
                }
                Event::End(_) => {
                    let closed = open.pop().ok_or("an end tag closes nothing")?;

                    match open.last_mut() {
                        Some(parent) => parent.children.push(closed),
                        None => return Ok(closed),
                    }
                }
                Event::Text(text) => {
                    if let Some(current) = open.last_mut() {
                        current.text.push_str(&text.xml10_content()?);
                    }
                }
                Event::CData(data) => {
                    if let Some(current) = open.last_mut() {
                        current.text.push_str(&data.xml10_content()?);
                    }
                }
                Event::GeneralRef(reference) => {
                    if let Some(current) = open.last_mut() {
                        match reference.resolve_char_ref()? {
                            Some(character) => current.text.push(character),
                            None => {
                                let name = reference.decode()?;
                                current.text.push_str(resolve_predefined_entity(&name).ok_or("an unknown entity")?);
                            }
                        }
                    }
                }
                Event::Eof => return Err("the document ends before its first element closes".into()),
                Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::DocType(_) => {}
            }
        }
    }

    /// The last child of that name wins, as when encoding/xml fills a field twice.
    pub(crate) fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().rev().find(|child| child.name == name)
    }

    pub(crate) fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |child| child.name == name)
    }

    pub(crate) fn text_of(&self, name: &str) -> String {
        self.child(name).map(|child| child.text.clone()).unwrap_or_default()
    }

    pub(crate) fn int_of(&self, name: &str) -> Result<i64, Malformed> {
        match self.child(name).map(|child| child.text.trim()) {
            None | Some("") => Ok(0),
            Some(value) => Ok(value.parse()?),
        }
    }

    pub(crate) fn bool_of(&self, name: &str) -> Result<bool, Malformed> {
        match self.child(name).map(|child| child.text.trim()) {
            None | Some("") => Ok(false),
            Some("1" | "t" | "T" | "TRUE" | "true" | "True") => Ok(true),
            Some("0" | "f" | "F" | "FALSE" | "false" | "False") => Ok(false),
            Some(other) => Err(format!("invalid boolean {other:?}").into()),
        }
    }

    pub(crate) fn time_of(&self, name: &str) -> Result<OffsetDateTime, Malformed> {
        match self.child(name) {
            None => Ok(gocompat::time::ZERO),
            Some(child) => gocompat::time::parse_rfc3339(&child.text).ok_or_else(|| format!("invalid time {:?}", child.text).into()),
        }
    }
}

fn local(name: &[u8]) -> Result<String, Malformed> {
    Ok(std::str::from_utf8(name)?.to_string())
}

/// encoding/xml's EscapeText, so a body this client writes is the one Go wrote.
pub(crate) fn escape_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());

    for character in text.chars() {
        match character {
            '"' => escaped.push_str("&#34;"),
            '\'' => escaped.push_str("&#39;"),
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '\t' => escaped.push_str("&#x9;"),
            '\n' => escaped.push_str("&#xA;"),
            '\r' => escaped.push_str("&#xD;"),
            character if allowed(character) => escaped.push(character),
            _ => escaped.push('\u{FFFD}'),
        }
    }

    escaped
}

fn allowed(character: char) -> bool {
    matches!(character, '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

#[cfg(test)]
mod tests;
