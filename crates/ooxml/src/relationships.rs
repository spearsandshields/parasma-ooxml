//! Relationships handling for OPC packages.
//!
//! Relationships (.rels files) define connections between package parts.
//! For example, a document has relationships to its styles, images, etc.
//!
//! # Structure
//!
//! Relationships are stored in `_rels/*.rels` files:
//! - `_rels/.rels` - Package-level relationships
//! - `word/_rels/document.xml.rels` - Relationships for word/document.xml
//!
//! Each relationship has:
//! - `Id` - Unique identifier within the .rels file (e.g., "rId1")
//! - `Type` - URI identifying the relationship type
//! - `Target` - Path to the target part (relative or absolute)
//! - `TargetMode` (optional) - "Internal" (default) or "External"

use crate::error::Result;
use crate::xml::{attribute, for_each_element};
use quick_xml::escape::escape;
use std::collections::HashMap;
use std::io::Read;

/// The relationships of a .rels file, in its order.
#[derive(Debug, Clone, Default)]
pub struct Relationships {
    relationships: Vec<Relationship>,
    /// The place of each by its ID.
    places: HashMap<String, usize>,
}

impl Relationships {
    /// Create an empty relationships collection.
    pub fn new() -> Self {
        Self::default()
    }

    /// Parse relationships from XML.
    pub fn parse<R: Read>(reader: R) -> Result<Self> {
        let mut relationships = Self::new();
        for_each_element(reader, |element| {
            if element.local_name().as_ref() != b"Relationship" {
                return;
            }
            let id = attribute(element, b"Id");
            let relationship_type = attribute(element, b"Type");
            let target = attribute(element, b"Target");
            let target_mode = match attribute(element, b"TargetMode").as_deref() {
                Some("External") => TargetMode::External,
                _ => TargetMode::Internal,
            };
            if let (Some(id), Some(relationship_type), Some(target)) =
                (id, relationship_type, target)
            {
                relationships.add(Relationship {
                    id,
                    relationship_type,
                    target,
                    target_mode,
                });
            }
        })?;
        Ok(relationships)
    }

    /// Serialize relationships to XML.
    pub fn serialize(&self) -> String {
        let mut xml = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
        xml.push('\n');
        xml.push_str(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        );

        for rel in &self.relationships {
            xml.push_str(&format!(
                r#"<Relationship Id="{}" Type="{}" Target="{}""#,
                escape(&rel.id),
                escape(&rel.relationship_type),
                escape(&rel.target)
            ));
            if rel.target_mode == TargetMode::External {
                xml.push_str(r#" TargetMode="External""#);
            }
            xml.push_str("/>");
        }

        xml.push_str("</Relationships>");
        xml
    }

    /// Add a relationship. It takes the place of one with the same ID.
    pub fn add(&mut self, rel: Relationship) {
        if let Some(&place) = self.places.get(&rel.id) {
            self.relationships[place] = rel;
        } else {
            self.places.insert(rel.id.clone(), self.relationships.len());
            self.relationships.push(rel);
        }
    }

    /// Get a relationship by ID.
    pub fn get(&self, id: &str) -> Option<&Relationship> {
        self.places.get(id).map(|&place| &self.relationships[place])
    }

    /// Get the first relationship of a given type.
    pub fn get_by_type(&self, rel_type: &str) -> Option<&Relationship> {
        self.relationships
            .iter()
            .find(|r| r.relationship_type == rel_type)
    }

    /// Get all relationships of a given type.
    pub fn get_all_by_type(&self, rel_type: &str) -> impl Iterator<Item = &Relationship> {
        self.relationships
            .iter()
            .filter(move |r| r.relationship_type == rel_type)
    }

    /// Iterate over all relationships.
    pub fn iter(&self) -> impl Iterator<Item = &Relationship> {
        self.relationships.iter()
    }

    /// Get the number of relationships.
    pub fn len(&self) -> usize {
        self.relationships.len()
    }

    /// Check if there are no relationships.
    pub fn is_empty(&self) -> bool {
        self.relationships.is_empty()
    }

    /// Generate a new unique relationship ID.
    pub fn next_id(&self) -> String {
        let mut n = 1;
        loop {
            let id = format!("rId{}", n);
            if !self.places.contains_key(&id) {
                return id;
            }
            n += 1;
        }
    }
}

/// A single relationship in an OPC package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relationship {
    /// Unique identifier (e.g., "rId1").
    pub id: String,
    /// Relationship type URI.
    pub relationship_type: String,
    /// Target path (relative to the source part, or absolute if external), as text:
    /// what the file has as `&amp;` is `&` here.
    pub target: String,
    /// Whether the target is internal or external.
    pub target_mode: TargetMode,
}

impl Relationship {
    /// Create a new internal relationship.
    pub fn new(
        id: impl Into<String>,
        rel_type: impl Into<String>,
        target: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            relationship_type: rel_type.into(),
            target: target.into(),
            target_mode: TargetMode::Internal,
        }
    }

    /// Create a new external relationship.
    pub fn external(
        id: impl Into<String>,
        rel_type: impl Into<String>,
        target: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            relationship_type: rel_type.into(),
            target: target.into(),
            target_mode: TargetMode::External,
        }
    }

    /// Check if this is an external relationship (e.g., hyperlink).
    pub fn is_external(&self) -> bool {
        self.target_mode == TargetMode::External
    }
}

/// Whether a relationship target is internal or external.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TargetMode {
    /// Target is within the package.
    #[default]
    Internal,
    /// Target is external (e.g., a URL).
    External,
}

/// Common relationship type URIs.
pub mod rel_type {
    /// Office document (main document part).
    pub const OFFICE_DOCUMENT: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";

    /// Styles part.
    pub const STYLES: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";

    /// Numbering definitions.
    pub const NUMBERING: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering";

    /// Font table.
    pub const FONT_TABLE: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/fontTable";

    /// Settings.
    pub const SETTINGS: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings";

    /// Web settings.
    pub const WEB_SETTINGS: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/webSettings";

    /// Theme.
    pub const THEME: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";

    /// Image.
    pub const IMAGE: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";

    /// Hyperlink.
    pub const HYPERLINK: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";

    /// Header.
    pub const HEADER: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/header";

    /// Footer.
    pub const FOOTER: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer";

    /// Footnotes.
    pub const FOOTNOTES: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes";

    /// Endnotes.
    pub const ENDNOTES: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes";

    /// Comments.
    pub const COMMENTS: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments";

    /// Chart.
    pub const CHART: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart";

    /// Core properties.
    pub const CORE_PROPERTIES: &str =
        "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";

    /// Extended properties.
    pub const EXTENDED_PROPERTIES: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties";

    /// SmartArt diagram data part.
    pub const DIAGRAM_DATA: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramData";

    /// SmartArt diagram layout definition part.
    pub const DIAGRAM_LAYOUT: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramLayout";

    /// SmartArt diagram quick style part.
    pub const DIAGRAM_QUICK_STYLE: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramQuickStyle";

    /// SmartArt diagram colors part.
    pub const DIAGRAM_COLORS: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramColors";

    /// Pivot table part (worksheet relationship).
    pub const PIVOT_TABLE: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable";

    /// Pivot cache definition part (workbook relationship).
    pub const PIVOT_CACHE_DEFINITION: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition";
}

/// Get the relationships file path for a given part.
///
/// For example:
/// - `word/document.xml` -> `word/_rels/document.xml.rels`
/// - Package root -> `_rels/.rels`
pub fn rels_path_for(part_path: &str) -> String {
    if part_path.is_empty() {
        return "_rels/.rels".to_string();
    }

    if let Some(slash_pos) = part_path.rfind('/') {
        let dir = &part_path[..slash_pos];
        let file = &part_path[slash_pos + 1..];
        format!("{}/_rels/{}.rels", dir, file)
    } else {
        format!("_rels/{}.rels", part_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_relationships() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="word/styles.xml"/>
</Relationships>"#;

        let rels = Relationships::parse(xml.as_bytes()).unwrap();

        assert_eq!(rels.len(), 2);

        let r1 = rels.get("rId1").unwrap();
        assert_eq!(r1.target, "word/document.xml");
        assert_eq!(r1.relationship_type, rel_type::OFFICE_DOCUMENT);
        assert!(!r1.is_external());

        let doc = rels.get_by_type(rel_type::OFFICE_DOCUMENT).unwrap();
        assert_eq!(doc.id, "rId1");
    }

    #[test]
    fn relationships_are_read_with_a_prefix_and_with_end_tags() {
        let xml = r#"<p:Relationships xmlns:p="p"><p:Relationship Id="a" Type="t" Target="b.xml"></p:Relationship><p:Relationship Id="c" Type="t" Target="d.xml"/></p:Relationships>"#;
        let rels = Relationships::parse(xml.as_bytes()).unwrap();
        assert_eq!(rels.get("a").unwrap().target, "b.xml");
        assert_eq!(rels.get("c").unwrap().target, "d.xml");
        assert_eq!(rels.len(), 2);
    }

    #[test]
    fn test_external_relationship() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com" TargetMode="External"/>
</Relationships>"#;

        let rels = Relationships::parse(xml.as_bytes()).unwrap();
        let r1 = rels.get("rId1").unwrap();

        assert!(r1.is_external());
        assert_eq!(r1.target, "https://example.com");
    }

    #[test]
    fn test_relationships_roundtrip() {
        let mut rels = Relationships::new();
        rels.add(Relationship::new(
            "rId1",
            rel_type::OFFICE_DOCUMENT,
            "word/document.xml",
        ));
        rels.add(Relationship::external(
            "rId2",
            rel_type::HYPERLINK,
            "https://example.com",
        ));

        let xml = rels.serialize();
        let parsed = Relationships::parse(xml.as_bytes()).unwrap();

        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed.get("rId1").unwrap().target, "word/document.xml");
        assert!(parsed.get("rId2").unwrap().is_external());
    }

    /// XML 1.0 section 4.1. A value goes back into the file with what would end it
    /// escaped.
    #[test]
    fn references_are_read_and_written() {
        let xml = r#"<Relationships><Relationship Id="a" Type="t" Target="https://a.test/?x=1&amp;y=&#x201C;2&#8221;&#38;amp;" TargetMode="External"/><Relationship Id="&#98;" Type="t" Target="media/R&amp;D.png"/></Relationships>"#;
        let read = Relationships::parse(xml.as_bytes()).unwrap();
        let written = Relationships::parse(read.serialize().as_bytes()).unwrap();
        for rels in [read, written] {
            let target = |id: &str| rels.get(id).unwrap().target.as_str();
            assert_eq!(target("a"), "https://a.test/?x=1&y=\u{201C}2\u{201D}&amp;");
            assert_eq!(target("b"), "media/R&D.png");
        }
        let mut rels = Relationships::new();
        rels.add(Relationship::external(
            "c",
            "t",
            "https://a.test/?q=\"<a>\"&b",
        ));
        let written = Relationships::parse(rels.serialize().as_bytes()).unwrap();
        assert_eq!(
            written.get("c").unwrap().target,
            "https://a.test/?q=\"<a>\"&b"
        );
    }

    #[test]
    fn test_rels_path_for() {
        assert_eq!(rels_path_for(""), "_rels/.rels");
        assert_eq!(
            rels_path_for("word/document.xml"),
            "word/_rels/document.xml.rels"
        );
        assert_eq!(rels_path_for("document.xml"), "_rels/document.xml.rels");
    }

    #[test]
    fn test_next_id() {
        let mut rels = Relationships::new();
        assert_eq!(rels.next_id(), "rId1");

        rels.add(Relationship::new("rId1", "type", "target"));
        assert_eq!(rels.next_id(), "rId2");

        rels.add(Relationship::new("rId2", "type", "target"));
        rels.add(Relationship::new("rId3", "type", "target"));
        assert_eq!(rels.next_id(), "rId4");
    }

    #[test]
    fn relationships_keep_the_order_of_the_file() {
        let ids = ["z", "b", "y", "a", "x", "c", "w", "d"];
        let xml: String = ids
            .iter()
            .map(|id| format!(r#"<Relationship Id="{id}" Type="t" Target="{id}.xml"/>"#))
            .collect();
        let xml = format!(
            r#"<Relationships>{xml}<Relationship Id="b" Type="t" Target="other.xml"/></Relationships>"#
        );
        let rels = Relationships::parse(xml.as_bytes()).unwrap();
        assert!(rels.iter().map(|rel| rel.id.as_str()).eq(ids));
        assert_eq!(rels.len(), ids.len());
        assert_eq!(rels.get_by_type("t").unwrap().id, "z");
        assert_eq!(rels.get("b").unwrap().target, "other.xml");
        assert_eq!(rels.get("nobody"), None);
    }
}
