# Changes from upstream

This repository tracks [pterror/ooxml](https://github.com/pterror/ooxml). Upstream's history is
kept unchanged; the commits below sit on top of it and are rebased onto upstream's `master` when
the fork is synchronised. Each is intended to be offered upstream.

Base: upstream `master` at `28915f1` (2026-10-18).

## Fixes

- **Skip-body loops depth-track nested content** (`fix(codegen)`). The generated parser for an
  element with attributes but no modeled children stopped at the first nested end tag, which
  under-consumed elements such as `<c:extLst>` and silently truncated sibling lists (a
  three-series chart parsed as one). The generator and the committed generated parsers for all
  four schema crates now skip nested content by depth.
- **One canonical relationship-target resolver** (`fix(opc)`). `ooxml_opc::resolve_part_path`
  resolves relative and absolute-form targets to zip entry names; the wml, sml and pml crates
  delegate to it instead of carrying three divergent copies, two of which returned absolute
  targets verbatim.
- **Parts are found by what their names have in common** (`fix(opc)`). ECMA-376 Part 2 compares
  part names without regard to ASCII case. `part_key` does that, and it takes a backslash for a
  slash, which the standard does not allow and some programs write. Of two entries with one key
  the first is read. `.rels` and `[Content_Types].xml` are read with a namespace prefix and with
  end tags. A lookup no longer goes through the names of all parts.
- **Parts in UTF-16, ISO-8859-1 and windows-1252 are read** (`fix(opc)`). ECMA-376 Part 2 allows
  UTF-16, and some programs write parts in the encoding of their system and say so in the XML
  declaration. The parsers take UTF-8 and gave such text as empty. `Package::read_part` now gives
  the XML of these in UTF-8. `xml_in_utf8` does it for a caller of `open_part`.
- **A missing value does not take its neighbours with it** (`fix(codegen)`). An element without an
  attribute that the schema requires was an error for all that is around it, up to the whole
  part. Now a number or a text that is missing is zero or empty, as is a child with a default. An
  element is left out, and it alone, if it lacks its `val` or a word of an enumeration, or if it
  has no children and lacks any required attribute. `w:pgMar` and `col` are read all the same, and a
  header reference without a known type is the default one. `kept` in `ooxml-xml` is where an
  element is left out; `ParseError::MissingAttribute` holds a `&'static str` for it.
- **References are read everywhere** (`fix(codegen)`). The generated parsers dropped a character
  reference such as `&#8364;` in text and gave every reference in an attribute as it is written.
  A number that XML does not allow as a character, such as `&#0;`, gives nothing in either.
- **The other readers take references and CDATA too** (`fix`). The properties of a document kept
  only what follows the last reference in a value, the texts of a chart lost every reference, and
  the names of slide masters, layouts and colour schemes had them as written. `event_text` in
  `ooxml-xml` says what an event has of a text.
- **Relationships and content types are text** (`fix(opc)`). `Relationship::target` and the other
  values have their references read, and are escaped when they are written. A target was as the file
  has it, so a caller of `target` that unescaped it must no longer do so.
- **Relationships keep the order of the file** (`fix(opc)`). `get_by_type` said that it gives the
  first of a type and gave any of them, another one each time. A backslash in a target is a slash,
  as it is in the name of a part. `Document::part_path` and `Document::related_part` say where the
  relationships of a document lead.
- **CDATA is text** (`fix(codegen)`). An element with both text and attributes, such as `w:t`, a
  cell's `f` and a defined name, lost what stands in a CDATA section.
- **A cell can hold a date** (`fix(sml)`). `CellType` has the `d` of §18.18.11.
- **A document opens without its styles and properties** (`fix(wml)`) where these parts are missing
  or broken. Each of them was an error for the whole document.
- **A document without `w:body` reads as empty** (`fix(wml)`) instead of panicking in
  `Document::body()`; `body_mut()` creates the body on demand.
- **References survive a raw element** (`fix(xml)`). `RawXmlElement` dropped a character reference
  in text and escaped every reference in an attribute a second time when it was parsed or written,
  so `parse_as` read other values than a direct parse. `resolve_reference` and `unescape` are the
  one place that resolves them.
- **Nesting of raw elements and math is bounded** (`fix(xml)`, `fix(omml)`). A raw element nested
  past 256 levels, or math past 64 arguments, is an error instead of a stack overflow, which
  aborts the process. The generated parsers have no nesting limit of their own: a caller that
  reads untrusted files has to limit the depth before it parses.
- **Math is read whole** (`fix(omml)`). `m:t` keeps references and CDATA, an argument without
  content stays an argument, a character property without a value means no character rather than
  the default one, and every property is read in both its empty-tag and its start/end-tag form.
  All objects go through one reading loop (`refactor(omml)`).

## Additions

- `Package::open_part()` gives a part as a stream, for a caller that bounds what it reads
  (`fix(opc)`).
- `DrawingExt::extent_emu()` returns a `<w:drawing>`'s `wp:extent` in EMU (`feat(wml)`).
- `parse_numbering()` parses `word/numbering.xml` from bytes (`feat(wml)`).
- `parse_chart_space()` parses a chart part from bytes, behind `dml-charts` (`feat(dml)`).
- The math reader fills run properties (`m:rPr`), the fraction type, limit location, growth and
  hidden limits of an n-ary operator, and the properties of equation arrays and matrices. A math
  run also holds Word's `w:t`, and its `w:br` is the new `MathElement::Break` (`feat(omml)`). The
  serializer writes all of them.
- The math reader fills the properties of the remaining objects: a hidden degree, the position of a
  bar and a group character, the edges and strikes of a border box, what a box and a phantom are,
  and whether a delimiter grows and by which shape. A run also has its manual break and its
  alignment point (`feat(omml)`). A bar with no `m:barPr` is below its base, as in Word and by
  ECMA-376 §22.1.2.84; §22.1.2.8 says above (`fix(omml)`).
- Math keeps Word's own formatting (`feat(omml)`). `MathRun::word_properties` is the `w:rPr` of a
  run and `control` that of an object's `m:ctrlPr`, each as the raw element, which
  `parse_as::<RunProperties>()` reads. `MathElement::control()` and `MathElement::arguments()` reach
  them and the math an object holds without a match on its kind.

## Build and fixtures

- The `zip` dependency is built with `default-features = false, features = ["deflate"]`
  (`build(opc)`). OPC permits only DEFLATE or STORED entries, and the dropped codecs include
  `zstd-sys`, which does not cross-compile to `wasm32-unknown-unknown`.
- `RawXmlElement::parse_as` and the readers of `document.rs` read through `Cursor<&[u8]>`, as all
  callers of the generated parsers do (`build(xml)`). Each is generic over its source, so every
  other one compiles a second copy.
- `zip` is at 9.x (`fix(deps)`), which clears the advisories against 7.x. zip 9 reports an
  undecodable entry name as an error: `has_part` treats such an entry as absent and `parts()`
  skips it.
- The 1×1 fixture PNG is solid red rather than white so a rendered image is distinguishable
  from a blank page (`fixtures(wml)`).
- Clippy lints new in Rust 1.95 are cleared so `cargo clippy --all-targets --all-features
  -- -D warnings` passes. CI is pinned to Rust 1.95.0, so lints added in later releases do not
  fail it (`chore`, `ci`).
- The four codegen tests that read the ECMA-376 RELAX NG schemas skip, with a note, when the
  gitignored `spec/` download is absent instead of panicking on every CI runner (`test(codegen)`).

## Repository

- The README carries the fork notice and the crates.io and docs.rs badges are removed, since
  those describe upstream's published crates.
- `deploy-docs.yml` is removed; the documentation site is upstream's.
- `ci.yml` pins its actions by commit and declares `permissions: contents: read`.
- The workspace version is upstream's with a fork pre-release segment appended
  (`0.1.1-alpha.2.parasma.1`); the last number increments per fork release and resets when the
  upstream version changes.
