//! OPC (Open Packaging Conventions) implementation.
//!
//! OOXML files are ZIP archives following the OPC specification (ECMA-376 Part 2).
//! This module handles reading and writing these packages.
//!
//! # Structure
//!
//! An OPC package contains:
//! - `[Content_Types].xml` - MIME type mappings for parts
//! - `_rels/.rels` - Package-level relationships
//! - Various parts (XML files, images, etc.)
//! - Part-specific relationships in `*/_rels/*.rels`

use crate::encoding::xml_in_utf8;
use crate::error::{Error, Result};
use crate::xml::{attribute, for_each_element};
use quick_xml::escape::escape;
use std::collections::HashMap;
use std::io::{Read, Seek, Write};
use zip::read::ZipArchive;
use zip::write::ZipWriter;

/// The name of the part with the content types of the others.
const CONTENT_TYPES: &str = "[Content_Types].xml";

/// What two names of one part have in common: they are compared without
/// regard to the case of ASCII letters (ECMA-376 Part 2, part name
/// equivalence), and the slash in front of a part name is not in the name of
/// its ZIP entry.
///
/// A backslash is not allowed in a part name. Some programs write one between
/// the folders, so it counts as a slash here.
pub fn part_key(name: &str) -> String {
    let name = name.strip_prefix(['/', '\\']).unwrap_or(name);
    name.replace('\\', "/").to_ascii_lowercase()
}

/// An OPC package (ZIP-based container for OOXML files).
///
/// Parts are found by their [`part_key`]. The standard forbids a package with
/// two names for one part. In such a package only the first is read.
pub struct Package<R> {
    archive: ZipArchive<R>,
    /// The entry of each part, by the key of its name.
    parts: HashMap<String, usize>,
    content_types: ContentTypes,
}

impl<R: Read + Seek> Package<R> {
    /// Open an OPC package from a reader.
    pub fn open(reader: R) -> Result<Self> {
        let archive = ZipArchive::new(reader)?;
        let mut parts = HashMap::with_capacity(archive.len());
        for (index, name) in archive.file_names_raw().enumerate() {
            // OPC stores part names as UTF-8, so a name that is not valid
            // UTF-8 is not a part.
            if let Ok(name) = std::str::from_utf8(name) {
                parts.entry(part_key(name)).or_insert(index);
            }
        }
        let mut package = Self {
            archive,
            parts,
            content_types: ContentTypes::new(),
        };

        // Parse [Content_Types].xml (required)
        let content_types = package.read_part(CONTENT_TYPES)?;
        package.content_types = ContentTypes::parse(&content_types[..])?;
        Ok(package)
    }

    /// Get the content types for this package.
    pub fn content_types(&self) -> &ContentTypes {
        &self.content_types
    }

    /// Check if a part exists in the package.
    pub fn has_part(&self, path: &str) -> bool {
        self.parts.contains_key(&part_key(path))
    }

    /// List all parts in the package, by the names that the archive has for
    /// them.
    pub fn parts(&self) -> impl Iterator<Item = &str> {
        self.archive
            .file_names_raw()
            .enumerate()
            .filter_map(|(index, name)| Some((index, std::str::from_utf8(name).ok()?)))
            .filter(|(index, name)| self.parts.get(&part_key(name)) == Some(index))
            .map(|(_, name)| name)
    }

    /// A part's contents as a stream, for a caller that will not take a part
    /// of any size. They are as the package has them ([`xml_in_utf8`]).
    pub fn open_part(&mut self, path: &str) -> Result<impl Read + '_> {
        let entry = self.parts.get(&part_key(path)).copied();
        entry
            .and_then(|entry| self.archive.by_index(entry).ok())
            .ok_or_else(|| Error::MissingPart(path.into()))
    }

    /// Read a part's contents as bytes, those of XML in UTF-8 ([`xml_in_utf8`]).
    pub fn read_part(&mut self, path: &str) -> Result<Vec<u8>> {
        self.read_part_as_stored(path).map(xml_in_utf8)
    }

    fn read_part_as_stored(&mut self, path: &str) -> Result<Vec<u8>> {
        let mut contents = Vec::new();
        self.open_part(path)?.read_to_end(&mut contents)?;
        Ok(contents)
    }

    /// Read a part's contents as a string.
    pub fn read_part_string(&mut self, path: &str) -> Result<String> {
        let bytes = self.read_part(path)?;
        String::from_utf8(bytes)
            .map_err(|e| Error::Invalid(format!("invalid UTF-8 in {}: {}", path, e)))
    }

    /// Get the content type for a part.
    pub fn content_type(&self, path: &str) -> Option<&str> {
        self.content_types.get(path)
    }

    /// Read package-level relationships (_rels/.rels).
    pub fn read_relationships(&mut self) -> Result<crate::relationships::Relationships> {
        self.read_part_relationships("")
    }

    /// Copy all parts to a writer, replacing specific parts with new content.
    ///
    /// This is the core mechanism for roundtrip preservation: it copies every part
    /// from the source package verbatim, except for parts that have replacement
    /// bytes provided. `[Content_Types].xml` is skipped since `PackageWriter::finish()`
    /// regenerates it.
    ///
    /// Both default and override content types from the original package are
    /// transferred to the writer.
    pub fn copy_to_writer<W: Write + Seek>(
        &mut self,
        writer: &mut PackageWriter<W>,
        replacements: &HashMap<&str, &[u8]>,
    ) -> Result<()> {
        // Transfer all default content types from original package
        for (ext, ct) in self.content_types.defaults() {
            writer.add_default_content_type(ext, ct);
        }

        // Collect part names and their content types (excluding [Content_Types].xml)
        let parts_info: Vec<(String, String)> = self
            .parts()
            .filter(|name| part_key(name) != part_key(CONTENT_TYPES))
            .map(|name| {
                let ct = self
                    .content_types
                    .get(name)
                    .unwrap_or("application/octet-stream")
                    .to_string();
                (name.to_string(), ct)
            })
            .collect();

        let replacements: HashMap<String, &[u8]> = replacements
            .iter()
            .map(|(name, bytes)| (part_key(name), *bytes))
            .collect();

        // Copy each part, using replacement bytes when provided
        for (name, ct) in &parts_info {
            let data = if let Some(replacement) = replacements.get(&part_key(name)) {
                replacement.to_vec()
            } else {
                self.read_part_as_stored(name)?
            };
            writer.add_part(name, ct, &data)?;
        }

        Ok(())
    }

    /// Read relationships for a specific part.
    pub fn read_part_relationships(
        &mut self,
        part_path: &str,
    ) -> Result<crate::relationships::Relationships> {
        let rels_path = crate::relationships::rels_path_for(part_path);

        if !self.has_part(&rels_path) {
            return Ok(crate::relationships::Relationships::new());
        }

        let data = self.read_part(&rels_path)?;
        crate::relationships::Relationships::parse(&data[..])
    }
}

/// Builder for creating new OPC packages.
pub struct PackageWriter<W: Write + Seek> {
    writer: ZipWriter<W>,
    content_types: ContentTypes,
}

impl<W: Write + Seek> PackageWriter<W> {
    /// Create a new package writer.
    pub fn new(writer: W) -> Self {
        Self {
            writer: ZipWriter::new(writer),
            content_types: ContentTypes::new(),
        }
    }

    /// Add a part to the package.
    pub fn add_part(&mut self, path: &str, content_type: &str, data: &[u8]) -> Result<()> {
        // Register content type
        self.content_types.add_override(path, content_type);

        // Write to ZIP
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        self.writer.start_file(path, options)?;
        self.writer.write_all(data)?;

        Ok(())
    }

    /// Add a default content type mapping for a file extension.
    pub fn add_default_content_type(&mut self, extension: &str, content_type: &str) {
        self.content_types.add_default(extension, content_type);
    }

    /// Finish writing the package.
    pub fn finish(mut self) -> Result<W> {
        // Write [Content_Types].xml
        let content_types_xml = self.content_types.serialize();
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        self.writer.start_file("[Content_Types].xml", options)?;
        self.writer.write_all(content_types_xml.as_bytes())?;

        Ok(self.writer.finish()?)
    }
}

/// Content type mappings for package parts.
///
/// Maps file extensions and specific part names to MIME types. Both are
/// compared without regard to the case of ASCII letters.
#[derive(Debug, Clone, Default)]
pub struct ContentTypes {
    /// Default mappings by extension (e.g., "xml" -> "application/xml").
    defaults: HashMap<String, String>,
    /// Override mappings for specific parts (e.g., "word/document.xml" -> "..."),
    /// by the [`part_key`] of the name: the name as it is written, and the type.
    overrides: HashMap<String, (String, String)>,
}

impl ContentTypes {
    /// Create empty content types.
    pub fn new() -> Self {
        Self::default()
    }

    /// Parse content types from XML.
    pub fn parse<R: Read>(reader: R) -> Result<Self> {
        let mut content_types = Self::new();
        for_each_element(reader, |element| {
            let content_type = attribute(element, b"ContentType");
            match element.local_name().as_ref() {
                b"Default" => {
                    if let Some((ext, ct)) = attribute(element, b"Extension").zip(content_type) {
                        content_types.add_default(&ext, &ct);
                    }
                }
                b"Override" => {
                    if let Some((part, ct)) = attribute(element, b"PartName").zip(content_type) {
                        content_types.add_override(&part, &ct);
                    }
                }
                _ => {}
            }
        })?;
        Ok(content_types)
    }

    /// Serialize content types to XML.
    pub fn serialize(&self) -> String {
        let mut xml = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
        xml.push('\n');
        xml.push_str(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        );

        for (ext, ct) in &self.defaults {
            xml.push_str(&format!(
                r#"<Default Extension="{}" ContentType="{}"/>"#,
                escape(ext),
                escape(ct)
            ));
        }

        for (part, ct) in self.overrides.values() {
            xml.push_str(&format!(
                r#"<Override PartName="/{}" ContentType="{}"/>"#,
                escape(part),
                escape(ct)
            ));
        }

        xml.push_str("</Types>");
        xml
    }

    /// Add a default content type mapping.
    pub fn add_default(&mut self, extension: &str, content_type: &str) {
        self.defaults
            .insert(extension.to_ascii_lowercase(), content_type.to_string());
    }

    /// Add an override content type mapping.
    pub fn add_override(&mut self, part_name: &str, content_type: &str) {
        let name = part_name.strip_prefix('/').unwrap_or(part_name);
        self.overrides.insert(
            part_key(part_name),
            (name.to_string(), content_type.to_string()),
        );
    }

    /// Get the content type for a part.
    pub fn get(&self, part_name: &str) -> Option<&str> {
        let key = part_key(part_name);

        // Check overrides first
        if let Some((_, ct)) = self.overrides.get(&key) {
            return Some(ct);
        }

        // Fall back to default by extension
        self.defaults
            .get(key.rsplit('.').next()?)
            .map(String::as_str)
    }

    /// Iterate over default mappings.
    pub fn defaults(&self) -> impl Iterator<Item = (&str, &str)> {
        self.defaults.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// Iterate over override mappings.
    pub fn overrides(&self) -> impl Iterator<Item = (&str, &str)> {
        self.overrides
            .values()
            .map(|(name, ct)| (name.as_str(), ct.as_str()))
    }
}

/// Common content types used in OOXML packages.
pub mod content_type {
    /// Relationships content type.
    pub const RELATIONSHIPS: &str = "application/vnd.openxmlformats-package.relationships+xml";

    /// XML content type.
    pub const XML: &str = "application/xml";

    /// WordprocessingML document.
    pub const WORDPROCESSING_DOCUMENT: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";

    /// WordprocessingML styles.
    pub const WORDPROCESSING_STYLES: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml";

    /// WordprocessingML numbering definitions.
    pub const WORDPROCESSING_NUMBERING: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";

    /// WordprocessingML header.
    pub const WORDPROCESSING_HEADER: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml";

    /// WordprocessingML footer.
    pub const WORDPROCESSING_FOOTER: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml";

    /// WordprocessingML footnotes.
    pub const WORDPROCESSING_FOOTNOTES: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml";

    /// WordprocessingML endnotes.
    pub const WORDPROCESSING_ENDNOTES: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml";

    /// WordprocessingML comments.
    pub const WORDPROCESSING_COMMENTS: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml";

    /// Core properties (Dublin Core metadata).
    pub const CORE_PROPERTIES: &str = "application/vnd.openxmlformats-package.core-properties+xml";

    /// Extended properties (app-specific metadata).
    pub const EXTENDED_PROPERTIES: &str =
        "application/vnd.openxmlformats-officedocument.extended-properties+xml";
}

/// Resolve a relationship target to a package zip entry name.
///
/// OPC (ECMA-376 Part 2, §8.3) permits two internal target forms:
///
/// - relative to the source part (`document.xml`, `../media/img.png`)
/// - absolute part-name form (`/word/document.xml`)
///
/// Zip entry names carry no leading slash, so the absolute form is stripped
/// and relative forms are resolved against the source part's directory with
/// `.` and `..` segments normalized. `source` is the source part's own entry
/// name; pass `""` for the package root (`_rels/.rels` targets).
///
/// A `..` past the root stays at the root (RFC 3986 §5.2.4), so no target leads
/// out of the package. A backslash is a slash, as in [`part_key`].
pub fn resolve_part_path(source: &str, target: &str) -> String {
    let slashes = ['/', '\\'];
    let folder = match source.rfind(slashes) {
        Some(end) if !target.starts_with(slashes) => &source[..end],
        _ => "",
    };
    let mut parts: Vec<&str> = Vec::new();
    for segment in folder.split(slashes).chain(target.split(slashes)) {
        match segment {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            name => parts.push(name),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn create_test_package() -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());

        {
            let mut writer = PackageWriter::new(&mut buf);

            // Add default content types
            writer.add_default_content_type("rels", content_type::RELATIONSHIPS);
            writer.add_default_content_type("xml", content_type::XML);

            // Add main document
            let document = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>Hello!</w:t></w:r></w:p>
  </w:body>
</w:document>"#;
            writer
                .add_part(
                    "word/document.xml",
                    content_type::WORDPROCESSING_DOCUMENT,
                    document.as_bytes(),
                )
                .unwrap();

            // Add relationships
            let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;
            writer
                .add_part("_rels/.rels", content_type::RELATIONSHIPS, rels.as_bytes())
                .unwrap();

            writer.finish().unwrap();
        }

        buf.into_inner()
    }

    #[test]
    fn test_create_and_read_package() {
        let data = create_test_package();
        let cursor = Cursor::new(data);

        let mut pkg = Package::open(cursor).unwrap();

        // Check content types
        assert_eq!(
            pkg.content_type("word/document.xml"),
            Some(content_type::WORDPROCESSING_DOCUMENT)
        );
        assert_eq!(
            pkg.content_type("_rels/.rels"),
            Some(content_type::RELATIONSHIPS)
        );

        // Check parts exist
        assert!(pkg.has_part("word/document.xml"));
        assert!(pkg.has_part("_rels/.rels"));
        assert!(pkg.has_part("[Content_Types].xml"));

        // Read document
        let doc = pkg.read_part_string("word/document.xml").unwrap();
        assert!(doc.contains("Hello!"));

        // Read relationships
        let rels = pkg.read_relationships().unwrap();
        assert_eq!(rels.len(), 1);

        let doc_rel = rels
            .get_by_type(crate::relationships::rel_type::OFFICE_DOCUMENT)
            .unwrap();
        assert_eq!(doc_rel.target, "word/document.xml");
    }

    fn zip_of(parts: &[(&str, &str)]) -> Package<Cursor<Vec<u8>>> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in parts {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        Package::open(zip.finish().unwrap()).unwrap()
    }

    #[test]
    fn a_part_is_found_in_another_case_and_behind_backslashes() {
        let mut pkg = zip_of(&[
            (
                "[content_types].xml",
                r#"<Types><Override PartName="/XL/Workbook.xml" ContentType="book"/><Default Extension="XML" ContentType="xml"/></Types>"#,
            ),
            (
                "_rels\\.rels",
                r#"<Relationships><Relationship Id="a" Type="t" Target="xl/workbook.xml"/></Relationships>"#,
            ),
            ("xl\\workbook.xml", "book"),
        ]);
        let rels = pkg.read_relationships().unwrap();
        let target = &rels.get("a").unwrap().target;
        assert!(pkg.has_part(target));
        assert_eq!(pkg.read_part_string(target).unwrap(), "book");
        assert_eq!(pkg.content_type(target), Some("book"));
        assert_eq!(pkg.content_type("a.xml"), Some("xml"));
        assert!(!pkg.has_part("xl/workbook.xm"));
    }

    #[test]
    fn xml_in_another_encoding_is_read_and_copied_as_it_is() {
        let types = "<Types/>".encode_utf16().flat_map(u16::to_le_bytes);
        let types: Vec<u8> = [0xFF, 0xFE].into_iter().chain(types).collect();
        let latin = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><a>\xE9</a>";
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in [(CONTENT_TYPES, &types[..]), ("a.xml", latin)] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        let mut pkg = Package::open(zip.finish().unwrap()).unwrap();
        let part = pkg.read_part_string("a.xml").unwrap();
        assert!(part.ends_with("<a>é</a>"), "{part}");

        let mut writer = PackageWriter::new(Cursor::new(Vec::new()));
        pkg.copy_to_writer(&mut writer, &HashMap::new()).unwrap();
        let mut copy = Package::open(writer.finish().unwrap()).unwrap();
        let mut copied = Vec::new();
        copy.open_part("a.xml")
            .unwrap()
            .read_to_end(&mut copied)
            .unwrap();
        assert_eq!(copied, latin);
    }

    #[test]
    fn of_two_names_for_one_part_the_first_is_read() {
        let mut pkg = zip_of(&[
            (CONTENT_TYPES, "<Types/>"),
            ("xl/sheet1.xml", "first"),
            ("xl/Sheet1.xml", "second"),
            ("XL\\sheet1.xml", "third"),
        ]);
        for name in ["xl/sheet1.xml", "xl/Sheet1.xml", "XL\\sheet1.xml"] {
            assert_eq!(pkg.read_part_string(name).unwrap(), "first", "{name}");
        }
        assert_eq!(
            pkg.parts().collect::<Vec<_>>(),
            [CONTENT_TYPES, "xl/sheet1.xml"]
        );
    }

    #[test]
    fn content_types_are_read_with_a_prefix_and_with_end_tags() {
        let xml = r#"<c:Types xmlns:c="c"><c:Default Extension="png" ContentType="image/png"></c:Default><c:Override PartName="/a.xml" ContentType="a"/></c:Types>"#;
        let types = ContentTypes::parse(xml.as_bytes()).unwrap();
        assert_eq!(types.get("i.png"), Some("image/png"));
        assert_eq!(types.get("a.xml"), Some("a"));
    }

    #[test]
    fn the_name_of_a_part_can_have_a_reference() {
        let xml = r#"<Types><Override PartName="/xl/R&amp;D&#46;xml" ContentType="a"/></Types>"#;
        let types = ContentTypes::parse(xml.as_bytes()).unwrap();
        let written = ContentTypes::parse(types.serialize().as_bytes()).unwrap();
        for types in [types, written] {
            assert_eq!(types.get("xl/R&D.xml"), Some("a"));
        }
    }

    #[test]
    fn test_content_types_roundtrip() {
        let mut ct = ContentTypes::new();
        ct.add_default("xml", "application/xml");
        ct.add_default("rels", content_type::RELATIONSHIPS);
        ct.add_override("/word/document.xml", content_type::WORDPROCESSING_DOCUMENT);

        let xml = ct.serialize();
        let parsed = ContentTypes::parse(xml.as_bytes()).unwrap();

        assert_eq!(parsed.get("foo.xml"), Some("application/xml"));
        assert_eq!(parsed.get("_rels/.rels"), Some(content_type::RELATIONSHIPS));
        assert_eq!(
            parsed.get("word/document.xml"),
            Some(content_type::WORDPROCESSING_DOCUMENT)
        );
    }

    #[test]
    fn absolute_form_strips_the_slash() {
        assert_eq!(
            resolve_part_path("", "/word/document.xml"),
            "word/document.xml"
        );
        assert_eq!(
            resolve_part_path("word/document.xml", "/word/media/i.png"),
            "word/media/i.png"
        );
    }

    #[test]
    fn relative_resolves_against_source_dir() {
        assert_eq!(
            resolve_part_path("", "word/document.xml"),
            "word/document.xml"
        );
        assert_eq!(
            resolve_part_path("word/document.xml", "media/i.png"),
            "word/media/i.png"
        );
        assert_eq!(
            resolve_part_path("word/document.xml", "../customXml/item1.xml"),
            "customXml/item1.xml"
        );
    }

    #[test]
    fn dot_and_empty_segments_normalize() {
        assert_eq!(
            resolve_part_path("word/document.xml", "./media//i.png"),
            "word/media/i.png"
        );
        assert_eq!(
            resolve_part_path("", "/word/../word/document.xml"),
            "word/document.xml"
        );
        assert_eq!(
            resolve_part_path("", "../../word/document.xml"),
            "word/document.xml"
        );
    }

    #[test]
    fn a_backslash_in_a_target_is_a_slash() {
        assert_eq!(
            resolve_part_path("word/document.xml", "..\\customXml\\item1.xml"),
            "customXml/item1.xml"
        );
        assert_eq!(
            resolve_part_path("word\\document.xml", "\\word\\media\\i.png"),
            "word/media/i.png"
        );
    }
}
