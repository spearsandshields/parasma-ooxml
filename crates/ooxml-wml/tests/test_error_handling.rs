//! Error-handling tests for malformed / adversarial DOCX inputs.
//!
//! These tests verify that the WML reader produces useful errors rather than
//! panicking when given invalid data.

use std::io::Cursor;

type Doc = ooxml_wml::Document<Cursor<Vec<u8>>>;

/// Feeding random bytes (not a ZIP) should produce an error, not a panic.
#[test]
fn test_not_a_zip() {
    let garbage = vec![0u8; 256];
    let result = Doc::from_reader(Cursor::new(garbage));
    assert!(result.is_err(), "should fail on non-ZIP input");
}

/// An empty byte stream should fail gracefully.
#[test]
fn test_empty_input() {
    let result = Doc::from_reader(Cursor::new(Vec::new()));
    assert!(result.is_err(), "should fail on empty input");
}

/// A valid ZIP with no OOXML parts should fail.
#[test]
fn test_empty_zip() {
    let mut buf = Cursor::new(Vec::new());
    {
        let _writer = zip::ZipWriter::new(&mut buf);
        // writer drops, finalizing the empty ZIP
    }
    let bytes = buf.into_inner();
    let result = Doc::from_reader(Cursor::new(bytes));
    assert!(result.is_err(), "should fail on empty ZIP");
}

/// A ZIP containing [Content_Types].xml but no document.xml.
#[test]
fn test_missing_document_xml() {
    let mut buf = Cursor::new(Vec::new());
    {
        use std::io::Write;
        let mut writer = zip::ZipWriter::new(&mut buf);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("[Content_Types].xml", options).unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
</Types>"#,
            )
            .unwrap();
        writer.finish().unwrap();
    }
    let bytes = buf.into_inner();
    let result = Doc::from_reader(Cursor::new(bytes));
    assert!(result.is_err(), "should fail when document.xml is missing");
}

/// A ZIP with document.xml containing malformed XML.
#[test]
fn test_malformed_xml_in_document() {
    let mut buf = Cursor::new(Vec::new());
    {
        use std::io::Write;
        let mut writer = zip::ZipWriter::new(&mut buf);
        let options = zip::write::SimpleFileOptions::default();

        writer.start_file("[Content_Types].xml", options).unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#,
            )
            .unwrap();

        writer.start_file("_rels/.rels", options).unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#,
            )
            .unwrap();

        writer.start_file("word/document.xml", options).unwrap();
        writer
            .write_all(b"this is not XML at all & has no elements")
            .unwrap();

        writer.finish().unwrap();
    }
    let bytes = buf.into_inner();
    let result = Doc::from_reader(Cursor::new(bytes));
    assert!(
        result.is_err(),
        "should fail when document.xml has malformed XML"
    );
}

/// OPC allows a relationship Target in ABSOLUTE part-name form ("/word/document.xml");
/// zip entry names carry no leading slash, so the target must be resolved, not used
/// verbatim. (Corpus: 13 LibreOffice tdf*.docx regression files write this form —
/// Word opens them; we said "missing part: /word/document.xml".)
#[test]
fn test_absolute_officedocument_target() {
    let mut buf = Cursor::new(Vec::new());
    {
        use std::io::Write;
        let mut writer = zip::ZipWriter::new(&mut buf);
        let options = zip::write::SimpleFileOptions::default();

        writer.start_file("[Content_Types].xml", options).unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#,
            )
            .unwrap();

        writer.start_file("_rels/.rels", options).unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="/word/document.xml"/>
</Relationships>"#,
            )
            .unwrap();

        writer.start_file("word/document.xml", options).unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p/></w:body></w:document>"#,
            )
            .unwrap();

        writer.finish().unwrap();
    }
    let bytes = buf.into_inner();
    let result = Doc::from_reader(Cursor::new(bytes));
    assert!(
        result.is_ok(),
        "an absolute officeDocument Target must resolve: {:?}",
        result.err()
    );
}

/// `w:body` is optional in the schema. A document without one must open and
/// read as empty, not panic in `body()`.
#[test]
fn test_document_without_body() {
    let mut buf = Cursor::new(Vec::new());
    {
        use std::io::Write;
        let mut writer = zip::ZipWriter::new(&mut buf);
        let options = zip::write::SimpleFileOptions::default();

        writer.start_file("[Content_Types].xml", options).unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#,
            )
            .unwrap();

        writer.start_file("_rels/.rels", options).unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#,
            )
            .unwrap();

        writer.start_file("word/document.xml", options).unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#,
            )
            .unwrap();

        writer.finish().unwrap();
    }
    let mut doc = Doc::from_reader(Cursor::new(buf.into_inner())).expect("must open");
    assert!(doc.body().block_content.is_empty());
    assert!(doc.body_mut().block_content.is_empty());
    assert!(doc.gen_doc().body.is_some(), "body_mut materialises a body");
}

/// The text of a document does not need its styles or its properties: one whose
/// relationships lead to parts that are missing or broken opens without them.
#[test]
fn a_document_opens_without_its_styles_and_properties() {
    use std::io::Write;
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const META: &str =
        "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
    let root = format!(
        r#"<Relationships><Relationship Id="a" Type="{REL}/officeDocument" Target="word/document.xml"/><Relationship Id="b" Type="{META}" Target="docProps/core.xml"/><Relationship Id="c" Type="{REL}/extended-properties" Target="docProps/app.xml"/></Relationships>"#
    );
    let own = format!(
        r#"<Relationships><Relationship Id="s" Type="{REL}/styles" Target="styles.xml"/></Relationships>"#
    );
    let parts = [
        ("[Content_Types].xml", "<Types/>"),
        ("_rels/.rels", &root),
        ("word/_rels/document.xml.rels", &own),
        (
            "word/document.xml",
            "<w:document><w:body><w:p><w:r><w:t>text</w:t></w:r></w:p></w:body></w:document>",
        ),
    ];
    let broken = [
        ("docProps/core.xml", "<a></b>"),
        ("docProps/app.xml", "<a></b>"),
        ("word/styles.xml", "<w:styles></w:style>"),
    ];
    for parts in [&parts[..], &[&parts[..], &broken[..]].concat()] {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, xml) in parts {
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file(*name, options).unwrap();
            writer.write_all(xml.as_bytes()).unwrap();
        }
        let doc = Doc::from_reader(writer.finish().unwrap()).unwrap();
        assert_eq!(doc.body().block_content.len(), 1);
        assert!(doc.core_properties().is_none() && doc.app_properties().is_none());
    }
}
