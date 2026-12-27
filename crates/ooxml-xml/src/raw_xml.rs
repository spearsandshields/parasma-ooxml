//! Raw XML preservation for round-trip fidelity.
//!
//! This module provides types for storing unparsed XML elements,
//! allowing documents to survive read→write cycles without losing
//! features we don't explicitly understand.

use quick_xml::events::{BytesCData, BytesEnd, BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer};
use std::borrow::Cow;
use std::io::{BufRead, Cursor, Read, Write};

use crate::{Error, FromXml, ParseError, Result};

/// How deep the elements of one raw tree may nest. Reading, writing, cloning
/// and dropping a tree all recurse, so a document that nests elements without
/// end would overflow the stack. No producer comes near this depth.
pub const MAX_DEPTH: usize = 256;

/// The character a reference stands for, given the `name` between its `&` and
/// `;`: one of the five predefined entities, or a character number
/// (XML 1.0 §4.1, §4.6).
///
/// `None` for an entity nothing declares, and for a number that is no XML
/// character (§2.2).
pub fn resolve_reference(name: &str) -> Option<char> {
    let Some(number) = name.strip_prefix('#') else {
        return quick_xml::escape::resolve_xml_entity(name)?.chars().next();
    };
    let (digits, radix) = match number.strip_prefix('x') {
        Some(hex) => (hex, 16),
        None => (number, 10),
    };
    // `from_str_radix` would take a sign.
    if digits.starts_with('+') {
        return None;
    }
    let code = u32::from_str_radix(digits, radix).ok()?;
    char::from_u32(code).filter(|c| {
        !matches!(c, '\0'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}')
    })
}

/// What `event` has of the text of the element around it, which comes in several
/// events where there are references or CDATA in it. Empty for all others, and for a
/// reference that stands for no character.
pub fn event_text<'a>(event: &'a Event<'_>) -> Cow<'a, str> {
    match event {
        Event::Text(text) => text.decode().unwrap_or_default(),
        Event::CData(text) => text.decode().unwrap_or_default(),
        Event::GeneralRef(name) => {
            let c = name.decode().ok().and_then(|name| resolve_reference(&name));
            c.map_or(Cow::Borrowed(""), |c| Cow::Owned(c.to_string()))
        }
        _ => Cow::Borrowed(""),
    }
}

/// Escaped text, such as the value of a [`RawXmlElement`] attribute, with its
/// references read. One by a number that XML does not allow as a character
/// gives nothing, as in a text. What is no reference, or names an entity that is
/// not known, stays as it is written.
pub fn unescape(escaped: &str) -> Cow<'_, str> {
    if !escaped.contains('&') {
        return Cow::Borrowed(escaped);
    }
    let mut text = String::with_capacity(escaped.len());
    let mut rest = escaped;
    while let Some(at) = rest.find('&') {
        text.push_str(&rest[..at]);
        rest = &rest[at..];
        let reference = leading_reference(rest).map(|name| (name, resolve_reference(name)));
        let (c, len) = match reference {
            Some((name, c)) if c.is_some() || name.starts_with('#') => (c, name.len() + 2),
            _ => (Some('&'), 1),
        };
        text.extend(c);
        rest = &rest[len..];
    }
    text.push_str(rest);
    Cow::Owned(text)
}

/// The name of the reference `text` starts with (`&name;`).
fn leading_reference(text: &str) -> Option<&str> {
    let body = text.strip_prefix('&')?;
    let end = body.find(|c: char| c != '#' && !c.is_ascii_alphanumeric())?;
    (end > 0 && body[end..].starts_with(';')).then(|| &body[..end])
}

/// A stored attribute value as it goes between double quotes. The value is
/// escaped text already, so only what would end or break the tag is escaped:
/// the quote, `<`, and an `&` that starts no reference.
fn quotable(value: &str) -> Cow<'_, str> {
    if !value.contains(['"', '<', '&']) {
        return Cow::Borrowed(value);
    }
    let mut out = String::with_capacity(value.len());
    for (at, c) in value.char_indices() {
        match c {
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '&' if leading_reference(&value[at..]).is_none() => out.push_str("&amp;"),
            _ => out.push(c),
        }
    }
    Cow::Owned(out)
}

/// A raw XML node with its original position for correct round-trip ordering.
///
/// When unknown elements are captured during parsing, we store their position
/// among siblings so they can be interleaved correctly during serialization.
#[derive(Clone, Debug, PartialEq)]
pub struct PositionedNode {
    /// Original position among sibling elements (0-indexed).
    pub position: usize,
    /// The preserved XML node.
    pub node: RawXmlNode,
}

impl PositionedNode {
    /// Create a new positioned node.
    pub fn new(position: usize, node: RawXmlNode) -> Self {
        Self { position, node }
    }
}

/// An XML attribute with its original position for correct round-trip ordering.
///
/// When unknown attributes are captured during parsing, we store their position
/// among sibling attributes so they can be serialized in the original order.
#[derive(Clone, Debug, PartialEq)]
pub struct PositionedAttr {
    /// Original position among sibling attributes (0-indexed).
    pub position: usize,
    /// The attribute name (including namespace prefix if present).
    pub name: String,
    /// The attribute value.
    pub value: String,
}

impl PositionedAttr {
    /// Create a new positioned attribute.
    pub fn new(position: usize, name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            position,
            name: name.into(),
            value: value.into(),
        }
    }
}

/// A raw XML node that can be preserved during round-trip.
#[derive(Clone, Debug, PartialEq)]
pub enum RawXmlNode {
    /// An XML element with name, attributes, and children.
    Element(RawXmlElement),
    /// Text content.
    Text(String),
    /// CDATA content.
    CData(String),
    /// A comment.
    Comment(String),
}

/// A raw XML element with its name, attributes, and children preserved.
#[derive(Clone, Debug, PartialEq)]
pub struct RawXmlElement {
    /// The full element name (including namespace prefix if present).
    pub name: String,
    /// Element attributes as (name, value) pairs. A value is the text between
    /// the quotes, its references unread: [`unescape`] reads them.
    pub attributes: Vec<(String, String)>,
    /// Child nodes.
    pub children: Vec<RawXmlNode>,
    /// Whether this was a self-closing element.
    pub self_closing: bool,
}

impl RawXmlElement {
    /// Create a new empty element.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            attributes: Vec::new(),
            children: Vec::new(),
            self_closing: false,
        }
    }

    /// Parse a raw XML element from a reader, starting after the opening tag.
    ///
    /// The `start` parameter should be the BytesStart event that opened this element.
    ///
    /// # Errors
    /// Malformed XML, and elements nested more than [`MAX_DEPTH`] deep.
    pub fn from_reader<R: BufRead>(reader: &mut Reader<R>, start: &BytesStart) -> Result<Self> {
        Self::read(reader, start, 1)
    }

    /// [`Self::from_reader`] for an element `depth` levels down the tree.
    fn read<R: BufRead>(reader: &mut Reader<R>, start: &BytesStart, depth: usize) -> Result<Self> {
        if depth > MAX_DEPTH {
            return Err(Error::Invalid(format!(
                "elements nested more than {MAX_DEPTH} deep"
            )));
        }
        let name = String::from_utf8_lossy(start.name().as_ref()).to_string();

        let attributes = start
            .attributes()
            .filter_map(|a| a.ok())
            .map(|a| {
                (
                    String::from_utf8_lossy(a.key.as_ref()).to_string(),
                    String::from_utf8_lossy(&a.value).to_string(),
                )
            })
            .collect();

        let mut element = RawXmlElement {
            name: name.clone(),
            attributes,
            children: Vec::new(),
            self_closing: false,
        };

        let mut buf = Vec::new();
        let target_name = start.name().as_ref().to_vec();

        loop {
            match reader.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => {
                    let child = RawXmlElement::read(reader, &e, depth + 1)?;
                    element.children.push(RawXmlNode::Element(child));
                }
                Ok(Event::Empty(e)) => {
                    let child = RawXmlElement::from_empty(&e);
                    element.children.push(RawXmlNode::Element(child));
                }
                Ok(Event::Text(e)) => {
                    element.push_text(&e.decode().unwrap_or_default());
                }
                Ok(Event::GeneralRef(e)) => {
                    if let Some(c) = resolve_reference(&e.decode().unwrap_or_default()) {
                        element.push_text(c.encode_utf8(&mut [0; 4]));
                    }
                }
                Ok(Event::CData(e)) => {
                    let text = String::from_utf8_lossy(&e).to_string();
                    element.children.push(RawXmlNode::CData(text));
                }
                Ok(Event::Comment(e)) => {
                    let text = String::from_utf8_lossy(&e).to_string();
                    element.children.push(RawXmlNode::Comment(text));
                }
                Ok(Event::End(e)) if e.name().as_ref() == target_name => {
                    break;
                }
                Ok(Event::Eof) => {
                    return Err(Error::Invalid(format!(
                        "Unexpected EOF while parsing element '{}'",
                        name
                    )));
                }
                Err(e) => return Err(Error::Xml(e)),
                _ => {}
            }
            buf.clear();
        }

        Ok(element)
    }

    /// Add text, to the text node the children end with if there is one: a
    /// reader hands the text around a reference over in parts.
    fn push_text(&mut self, text: &str) {
        if let Some(RawXmlNode::Text(last)) = self.children.last_mut() {
            last.push_str(text);
        } else if !text.is_empty() {
            self.children.push(RawXmlNode::Text(text.to_string()));
        }
    }

    /// Create from an empty/self-closing element.
    pub fn from_empty(start: &BytesStart) -> Self {
        let name = String::from_utf8_lossy(start.name().as_ref()).to_string();

        let attributes = start
            .attributes()
            .filter_map(|a| a.ok())
            .map(|a| {
                (
                    String::from_utf8_lossy(a.key.as_ref()).to_string(),
                    String::from_utf8_lossy(&a.value).to_string(),
                )
            })
            .collect();

        RawXmlElement {
            name,
            attributes,
            children: Vec::new(),
            self_closing: true,
        }
    }

    /// Parse this element as a typed struct using the FromXml trait.
    ///
    /// The element is written out and read again through a cursor over its bytes,
    /// as the parts of a package are. A generated parser is compiled once for each
    /// type it reads from, so a second one would double the code.
    ///
    /// # Example
    /// ```ignore
    /// use ooxml_dml::types::CTTable;
    /// if let Some(table) = raw_element.parse_as::<CTTable>() {
    ///     // Use the parsed table
    /// }
    /// ```
    pub fn parse_as<T: FromXml>(&self) -> std::result::Result<T, ParseError> {
        let mut xml = Vec::new();
        RawXmlStreamReader::new(self)
            .read_to_end(&mut xml)
            .map_err(Error::Io)?;
        let mut reader = Reader::from_reader(Cursor::new(xml.as_slice()));
        let mut buf = Vec::new();

        loop {
            match reader.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => {
                    return T::from_xml(&mut reader, &e, false);
                }
                Ok(Event::Empty(e)) => {
                    return T::from_xml(&mut reader, &e, true);
                }
                Ok(Event::Eof) => {
                    return Err(ParseError::UnexpectedElement(
                        "empty XML in parse_as".to_string(),
                    ));
                }
                Err(e) => return Err(ParseError::Xml(e)),
                _ => {}
            }
            buf.clear();
        }
    }

    /// Write this element to an XML writer.
    pub fn write_to<W: Write>(&self, writer: &mut Writer<W>) -> Result<()> {
        let mut start = BytesStart::new(&self.name);
        for (key, value) in &self.attributes {
            start.push_attribute((key.as_bytes(), quotable(value).as_bytes()));
        }

        if self.self_closing && self.children.is_empty() {
            writer.write_event(Event::Empty(start))?;
        } else {
            writer.write_event(Event::Start(start))?;

            for child in &self.children {
                child.write_to(writer)?;
            }

            writer.write_event(Event::End(BytesEnd::new(&self.name)))?;
        }

        Ok(())
    }
}

impl RawXmlNode {
    /// Write this node to an XML writer.
    pub fn write_to<W: Write>(&self, writer: &mut Writer<W>) -> Result<()> {
        match self {
            RawXmlNode::Element(elem) => elem.write_to(writer),
            RawXmlNode::Text(text) => {
                writer.write_event(Event::Text(BytesText::new(text)))?;
                Ok(())
            }
            RawXmlNode::CData(text) => {
                writer.write_event(Event::CData(BytesCData::new(text)))?;
                Ok(())
            }
            RawXmlNode::Comment(text) => {
                writer.write_event(Event::Comment(BytesText::new(text)))?;
                Ok(())
            }
        }
    }
}

/// A streaming reader that produces XML bytes lazily from a RawXmlElement tree.
///
/// Implements `BufRead` so it can be used with `quick_xml::Reader::from_reader()`.
/// This avoids allocating the full XML string upfront - bytes are generated
/// on-demand as the parser reads.
pub struct RawXmlStreamReader<'a> {
    /// Stack of elements being processed (element, child_index, state)
    stack: Vec<(&'a RawXmlElement, usize, ElementState)>,
    /// Current buffered output
    buffer: Vec<u8>,
    /// Current read position in buffer
    pos: usize,
    /// Whether we've finished
    done: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum ElementState {
    /// About to emit start tag
    Start,
    /// Emitting children
    Children,
    /// About to emit end tag
    End,
}

impl<'a> RawXmlStreamReader<'a> {
    /// Create a new streaming reader for the given element.
    pub fn new(elem: &'a RawXmlElement) -> Self {
        Self {
            stack: vec![(elem, 0, ElementState::Start)],
            buffer: Vec::with_capacity(256),
            pos: 0,
            done: false,
        }
    }

    /// Generate the next chunk of XML into the buffer.
    fn generate_next(&mut self) {
        self.buffer.clear();
        self.pos = 0;

        while self.buffer.is_empty() && !self.stack.is_empty() {
            let (elem, child_idx, state) = self.stack.pop().unwrap();

            match state {
                ElementState::Start => {
                    // Emit start tag or empty tag
                    self.buffer.push(b'<');
                    self.buffer.extend_from_slice(elem.name.as_bytes());

                    for (key, value) in &elem.attributes {
                        self.buffer.push(b' ');
                        self.buffer.extend_from_slice(key.as_bytes());
                        self.buffer.extend_from_slice(b"=\"");
                        self.buffer.extend_from_slice(quotable(value).as_bytes());
                        self.buffer.push(b'"');
                    }

                    if elem.self_closing && elem.children.is_empty() {
                        self.buffer.extend_from_slice(b"/>");
                        // Done with this element
                    } else {
                        self.buffer.push(b'>');
                        // Push back to process children
                        self.stack.push((elem, 0, ElementState::Children));
                    }
                }
                ElementState::Children => {
                    if child_idx < elem.children.len() {
                        // Push back with next child index
                        self.stack
                            .push((elem, child_idx + 1, ElementState::Children));

                        // Process current child
                        match &elem.children[child_idx] {
                            RawXmlNode::Element(child) => {
                                self.stack.push((child, 0, ElementState::Start));
                            }
                            RawXmlNode::Text(text) => {
                                // Escape text content
                                for &b in text.as_bytes() {
                                    match b {
                                        b'&' => self.buffer.extend_from_slice(b"&amp;"),
                                        b'<' => self.buffer.extend_from_slice(b"&lt;"),
                                        b'>' => self.buffer.extend_from_slice(b"&gt;"),
                                        _ => self.buffer.push(b),
                                    }
                                }
                            }
                            RawXmlNode::CData(text) => {
                                self.buffer.extend_from_slice(b"<![CDATA[");
                                self.buffer.extend_from_slice(text.as_bytes());
                                self.buffer.extend_from_slice(b"]]>");
                            }
                            RawXmlNode::Comment(text) => {
                                self.buffer.extend_from_slice(b"<!--");
                                self.buffer.extend_from_slice(text.as_bytes());
                                self.buffer.extend_from_slice(b"-->");
                            }
                        }
                    } else {
                        // Done with children, emit end tag
                        self.stack.push((elem, 0, ElementState::End));
                    }
                }
                ElementState::End => {
                    self.buffer.extend_from_slice(b"</");
                    self.buffer.extend_from_slice(elem.name.as_bytes());
                    self.buffer.push(b'>');
                }
            }
        }

        if self.stack.is_empty() && self.buffer.is_empty() {
            self.done = true;
        }
    }
}

impl<'a> std::io::Read for RawXmlStreamReader<'a> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.buffer.len() {
            if self.done {
                return Ok(0);
            }
            self.generate_next();
            if self.done && self.buffer.is_empty() {
                return Ok(0);
            }
        }

        let remaining = &self.buffer[self.pos..];
        let to_copy = remaining.len().min(buf.len());
        buf[..to_copy].copy_from_slice(&remaining[..to_copy]);
        self.pos += to_copy;
        Ok(to_copy)
    }
}

impl<'a> BufRead for RawXmlStreamReader<'a> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.pos >= self.buffer.len() {
            if self.done {
                return Ok(&[]);
            }
            self.generate_next();
        }
        Ok(&self.buffer[self.pos..])
    }

    fn consume(&mut self, amt: usize) {
        self.pos += amt;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_parse_simple_element() {
        let xml = r#"<w:test attr="value">content</w:test>"#;
        let mut reader = Reader::from_str(xml);
        let mut buf = Vec::new();

        if let Ok(Event::Start(e)) = reader.read_event_into(&mut buf) {
            let elem = RawXmlElement::from_reader(&mut reader, &e).unwrap();
            assert_eq!(elem.name, "w:test");
            assert_eq!(
                elem.attributes,
                vec![("attr".to_string(), "value".to_string())]
            );
            assert_eq!(elem.children.len(), 1);
            if let RawXmlNode::Text(t) = &elem.children[0] {
                assert_eq!(t, "content");
            } else {
                panic!("Expected text node");
            }
        }
    }

    #[test]
    fn test_parse_nested_elements() {
        let xml = r#"<parent><child1/><child2>text</child2></parent>"#;
        let mut reader = Reader::from_str(xml);
        let mut buf = Vec::new();

        if let Ok(Event::Start(e)) = reader.read_event_into(&mut buf) {
            let elem = RawXmlElement::from_reader(&mut reader, &e).unwrap();
            assert_eq!(elem.name, "parent");
            assert_eq!(elem.children.len(), 2);
        }
    }

    #[test]
    fn test_roundtrip() {
        let xml = r#"<w:test attr="value"><w:child>text</w:child></w:test>"#;
        let mut reader = Reader::from_str(xml);
        let mut buf = Vec::new();

        if let Ok(Event::Start(e)) = reader.read_event_into(&mut buf) {
            let elem = RawXmlElement::from_reader(&mut reader, &e).unwrap();

            let mut output = Vec::new();
            let mut writer = Writer::new(Cursor::new(&mut output));
            elem.write_to(&mut writer).unwrap();

            let output_str = String::from_utf8(output).unwrap();
            assert_eq!(output_str, xml);
        }
    }

    #[test]
    fn test_streaming_reader() {
        use std::io::Read;

        let xml = r#"<parent attr="val"><child>text</child></parent>"#;
        let mut reader = Reader::from_str(xml);
        let mut buf = Vec::new();

        if let Ok(Event::Start(e)) = reader.read_event_into(&mut buf) {
            let elem = RawXmlElement::from_reader(&mut reader, &e).unwrap();

            // Read from streaming reader
            let mut stream_reader = RawXmlStreamReader::new(&elem);
            let mut output = String::new();
            stream_reader.read_to_string(&mut output).unwrap();

            assert_eq!(output, xml);
        }
    }

    #[test]
    fn test_streaming_reader_escaping() {
        use std::io::Read;

        // Test that special characters are properly escaped
        let mut elem = RawXmlElement::new("test");
        elem.attributes
            .push(("attr".to_string(), "val\"ue".to_string()));
        elem.children
            .push(RawXmlNode::Text("a < b & c > d".to_string()));

        let mut stream_reader = RawXmlStreamReader::new(&elem);
        let mut output = String::new();
        stream_reader.read_to_string(&mut output).unwrap();

        assert_eq!(
            output,
            r#"<test attr="val&quot;ue">a &lt; b &amp; c &gt; d</test>"#
        );
    }

    /// The element that is the whole of `xml`.
    fn read(xml: &str) -> Result<RawXmlElement> {
        let mut reader = Reader::from_str(xml);
        match reader.read_event_into(&mut Vec::new()) {
            Ok(Event::Start(e)) => RawXmlElement::from_reader(&mut reader, &e),
            Ok(Event::Empty(e)) => Ok(RawXmlElement::from_empty(&e)),
            other => panic!("no element: {other:?}"),
        }
    }

    fn element(xml: &str) -> RawXmlElement {
        read(xml).unwrap()
    }

    /// `elem` written through [`RawXmlElement::write_to`].
    fn written(elem: &RawXmlElement) -> String {
        let mut writer = Writer::new(Vec::new());
        elem.write_to(&mut writer).unwrap();
        String::from_utf8(writer.into_inner()).unwrap()
    }

    /// `elem` streamed through [`RawXmlStreamReader`].
    fn streamed(elem: &RawXmlElement) -> String {
        let mut out = String::new();
        std::io::Read::read_to_string(&mut RawXmlStreamReader::new(elem), &mut out).unwrap();
        out
    }

    /// `depth` elements, each inside the one before.
    fn nested(depth: usize) -> String {
        "<a>".repeat(depth) + &"</a>".repeat(depth)
    }

    #[test]
    fn an_element_nested_past_the_limit_is_an_error() {
        let deepest = nested(MAX_DEPTH);
        assert_eq!(streamed(&element(&deepest)), deepest);
        assert!(matches!(
            read(&nested(MAX_DEPTH + 1)),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(read(&nested(1_000_000)), Err(Error::Invalid(_))));
    }

    #[test]
    fn attribute_references_are_written_once_escaped() {
        let xml = r#"<c a="&lt;x&gt; &amp; &quot;y&quot;" b="&#8721;&#xA;"><d e="&amp;lt;"/></c>"#;
        let elem = element(xml);
        assert_eq!(streamed(&elem), xml);
        assert_eq!(written(&elem), xml);
    }

    #[test]
    fn typed_parse_sees_the_attribute_the_file_holds() {
        struct Val(String);
        impl FromXml for Val {
            fn from_xml<R: BufRead>(
                _: &mut Reader<R>,
                start: &BytesStart,
                _: bool,
            ) -> std::result::Result<Self, ParseError> {
                let attr = start.attributes().next().unwrap().unwrap();
                Ok(Val(String::from_utf8_lossy(&attr.value).into_owned()))
            }
        }
        let val = element(r#"<m:begChr m:val="&lt;"/>"#).parse_as::<Val>();
        assert_eq!(val.unwrap().0, "&lt;");
    }

    #[test]
    fn character_references_in_text_become_characters() {
        let elem = element("<t>&#8747;x &#x1D465;&lt;y&#10;</t>");
        assert_eq!(
            elem.children,
            vec![RawXmlNode::Text("\u{222B}x \u{1D465}<y\n".to_string())]
        );
    }

    #[test]
    fn a_reference_to_no_character_adds_nothing() {
        // Past U+10FFFF, past u32, a surrogate, NUL, a control character, a
        // signed number, no digits, and an entity nothing declares.
        for name in [
            "#1114112",
            "#99999999999999999999",
            "#xD800",
            "#0",
            "#x1",
            "#+65",
            "#",
            "#x",
            "bogus",
        ] {
            assert_eq!(resolve_reference(name), None, "{name}");
            let elem = element(&format!("<t>a&{name};b</t>"));
            assert_eq!(elem.children, vec![RawXmlNode::Text("ab".to_string())]);
        }
    }

    #[test]
    fn unescape_reads_each_reference_and_keeps_the_rest() {
        for (raw, text) in [
            ("plain", "plain"),
            ("&lt;&#x2211;&amp;lt;", "<\u{2211}&lt;"),
            ("a & b &bogus; &gt;", "a & b &bogus; >"),
            // As in a text: no character is nothing.
            ("a&#0;b&#xFFFE;c&#x1F;&#1114112;&#x;d", "abcd"),
            ("&#8721", "&#8721"),
            ("&", "&"),
            ("&;&", "&;&"),
        ] {
            assert_eq!(unescape(raw), text, "{raw}");
        }
    }

    #[test]
    fn test_from_reader_preserves_xml_entities() {
        // Verify that XML entity references (&amp;, &lt;, etc.) survive
        // the parse→store→re-serialize roundtrip through RawXmlElement.
        let xml = r#"<root><t>A &amp; B &lt; C &gt; D &quot;E&quot; &apos;F&apos;</t></root>"#;
        let mut reader = Reader::from_str(xml);
        let mut buf = Vec::new();

        if let Ok(Event::Start(e)) = reader.read_event_into(&mut buf) {
            let elem = RawXmlElement::from_reader(&mut reader, &e).unwrap();

            // The text node should contain the decoded characters
            let child = &elem.children[0];
            if let RawXmlNode::Element(t_elem) = child {
                if let Some(RawXmlNode::Text(text)) = t_elem.children.first() {
                    assert_eq!(text, "A & B < C > D \"E\" 'F'");
                } else {
                    panic!("Expected text child in <t> element");
                }
            } else {
                panic!("Expected element child");
            }

            // Re-serialize via streaming reader and verify entities are escaped
            use std::io::Read;
            let mut stream_reader = RawXmlStreamReader::new(&elem);
            let mut output = String::new();
            stream_reader.read_to_string(&mut output).unwrap();
            assert!(output.contains("A &amp; B &lt; C &gt; D"));
        }
    }
}
