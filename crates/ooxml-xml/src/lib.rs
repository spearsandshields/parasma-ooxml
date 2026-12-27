//! Shared XML utilities for the ooxml library.
//!
//! This crate provides common XML types and utilities used across OOXML format crates
//! for features like roundtrip fidelity (preserving unknown elements/attributes).

use quick_xml::events::{BytesEnd, BytesStart};
use quick_xml::{Reader, Writer};
use std::borrow::Cow;
use std::io::{BufRead, Write};

mod raw_xml;
pub mod serde_helpers;

pub use raw_xml::{
    MAX_DEPTH, PositionedAttr, PositionedNode, RawXmlElement, RawXmlNode, RawXmlStreamReader,
    event_text, resolve_reference, unescape,
};
pub use serde_helpers::{ooxml_bool, ooxml_bool_required};

/// Error type for XML operations.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("XML error: {0}")]
    Xml(#[from] quick_xml::Error),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid XML: {0}")]
    Invalid(String),
}

/// Result type for XML operations.
pub type Result<T> = std::result::Result<T, Error>;

/// Error type for XML parsing (used by generated parsers).
#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("XML error: {0}")]
    Xml(#[from] quick_xml::Error),
    #[error("raw XML error: {0}")]
    RawXml(#[from] Error),
    #[error("unexpected element: {0}")]
    UnexpectedElement(String),
    /// An attribute or a child without which the element says nothing. It is
    /// raised when the element has been read to its end, so [`kept`] can go on
    /// after it.
    #[error("missing attribute: {0}")]
    MissingAttribute(&'static str),
    #[error("invalid value: {0}")]
    InvalidValue(String),
}

/// What was read of a child element, and `None` for one that lacks what it needs
/// to say something. Only that element is left out: its parent and the elements
/// beside it are read on.
pub fn kept<T>(
    read: std::result::Result<T, ParseError>,
) -> std::result::Result<Option<T>, ParseError> {
    match read {
        Err(ParseError::MissingAttribute(_)) => Ok(None),
        read => read.map(Some),
    }
}

/// The text of an attribute whose value stands in the file as `value`: its
/// references are read.
pub fn attribute_text(value: &[u8]) -> Cow<'_, str> {
    match String::from_utf8_lossy(value) {
        Cow::Borrowed(text) => unescape(text),
        Cow::Owned(text) => Cow::Owned(unescape(&text).into_owned()),
    }
}

/// Error type for XML serialization (used by generated serializers).
#[derive(Debug, thiserror::Error)]
pub enum SerializeError {
    #[error("XML error: {0}")]
    Xml(#[from] quick_xml::Error),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("raw XML error: {0}")]
    RawXml(#[from] Error),
}

/// Trait for types that can be parsed from XML elements.
///
/// Implemented by generated OOXML types to enable event-based parsing.
pub trait FromXml: Sized {
    /// Parse from an XML reader positioned at the start tag.
    ///
    /// - `reader`: The XML reader
    /// - `start_tag`: The start tag that was just read
    /// - `is_empty`: True if this is an empty element (e.g., `<foo/>`)
    fn from_xml<R: BufRead>(
        reader: &mut Reader<R>,
        start_tag: &BytesStart,
        is_empty: bool,
    ) -> std::result::Result<Self, ParseError>;
}

/// Trait for types that can be serialized to XML elements.
///
/// Implemented by generated OOXML types to enable roundtrip serialization.
pub trait ToXml {
    /// Write attributes onto the start tag and return it.
    fn write_attrs<'a>(&self, start: BytesStart<'a>) -> BytesStart<'a> {
        start
    }

    /// Write child elements and text content inside the element.
    fn write_children<W: Write>(
        &self,
        _writer: &mut Writer<W>,
    ) -> std::result::Result<(), SerializeError> {
        Ok(())
    }

    /// Whether this element has no children (self-closing).
    fn is_empty_element(&self) -> bool {
        false
    }

    /// Write a complete element: `<tag attrs>children</tag>` or `<tag attrs/>`.
    fn write_element<W: Write>(
        &self,
        tag: &str,
        writer: &mut Writer<W>,
    ) -> std::result::Result<(), SerializeError> {
        use quick_xml::events::Event;
        let start = BytesStart::new(tag);
        let start = self.write_attrs(start);
        if self.is_empty_element() {
            writer.write_event(Event::Empty(start))?;
        } else {
            writer.write_event(Event::Start(start))?;
            self.write_children(writer)?;
            writer.write_event(Event::End(BytesEnd::new(tag)))?;
        }
        Ok(())
    }
}

// Blanket implementation for Box<T> where T: ToXml
impl<T: ToXml> ToXml for Box<T> {
    fn write_attrs<'a>(&self, start: BytesStart<'a>) -> BytesStart<'a> {
        (**self).write_attrs(start)
    }

    fn write_children<W: Write>(
        &self,
        writer: &mut Writer<W>,
    ) -> std::result::Result<(), SerializeError> {
        (**self).write_children(writer)
    }

    fn is_empty_element(&self) -> bool {
        (**self).is_empty_element()
    }

    fn write_element<W: Write>(
        &self,
        tag: &str,
        writer: &mut Writer<W>,
    ) -> std::result::Result<(), SerializeError> {
        (**self).write_element(tag, writer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_element_that_lacks_something_is_left_out() {
        assert_eq!(kept(Ok(1)).unwrap(), Some(1));
        assert_eq!(
            kept::<i32>(Err(ParseError::MissingAttribute("val"))).unwrap(),
            None
        );
        assert!(kept::<i32>(Err(ParseError::InvalidValue("x".into()))).is_err());
    }

    #[test]
    fn an_attribute_is_read_with_its_references() {
        assert_eq!(
            attribute_text(b"a &amp;amp; &#8364; &#x20AC;"),
            "a &amp; \u{20AC} \u{20AC}"
        );
        assert_eq!(attribute_text(b"R&D"), "R&D");
        assert_eq!(attribute_text(b"\xff&lt;"), "\u{FFFD}<");
        assert!(matches!(attribute_text(b"plain"), Cow::Borrowed("plain")));
    }
}
