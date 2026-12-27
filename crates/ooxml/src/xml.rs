//! How the package's own two kinds of XML part are read, `[Content_Types].xml`
//! and the `.rels` parts: both are flat lists of elements with attributes.

use crate::error::Result;
use ooxml_xml::attribute_text;
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use std::io::Read;

/// Give each start tag of `reader`'s XML to `element`. Callers compare local
/// names: a prefix may stand in front of any of them (Namespaces in XML 1.0).
pub(crate) fn for_each_element<R: Read>(
    mut reader: R,
    mut element: impl FnMut(&BytesStart),
) -> Result<()> {
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    let mut xml = Reader::from_reader(&bytes[..]);
    loop {
        match xml.read_event()? {
            Event::Empty(e) | Event::Start(e) => element(&e),
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

/// The value of the attribute `name`, with its references read.
pub(crate) fn attribute(element: &BytesStart, name: &[u8]) -> Option<String> {
    let mut attributes = element.attributes().filter_map(|a| a.ok());
    let found = attributes.find(|a| a.key.as_ref() == name)?;
    Some(attribute_text(&found.value).into_owned())
}
