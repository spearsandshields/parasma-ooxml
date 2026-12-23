//! Office Math Markup Language (OMML) types.
//!
//! OMML is used for mathematical formulas in Word, Excel, and PowerPoint.
//! Defined in ECMA-376 Part 4, Section 22.
//!
//! # Structure
//!
//! Math content is organized as:
//! - `MathZone` (`m:oMath`) - top-level container for inline math
//! - `MathParagraph` (`m:oMathPara`) - display math with alignment
//! - Various math constructs: fractions, radicals, scripts, etc.

use crate::error::{Error, Result};
use ooxml_xml::RawXmlElement;
use ooxml_xml::{resolve_reference, unescape};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, Writer};
use std::io::{BufRead, Cursor};
use std::sync::Arc;

/// A math zone (`<m:oMath>`).
///
/// Contains a sequence of math elements that form a mathematical expression.
#[derive(Debug, Clone, Default)]
pub struct MathZone {
    /// Math elements in this zone.
    pub elements: Vec<MathElement>,
}

impl MathZone {
    /// Create a new empty math zone.
    pub fn new() -> Self {
        Self::default()
    }

    /// Extract plain text representation of the math content.
    pub fn text(&self) -> String {
        self.elements.iter().map(|e| e.text()).collect()
    }
}

impl ooxml_xml::FromXml for MathZone {
    fn from_xml<R: BufRead>(
        reader: &mut Reader<R>,
        _start_tag: &BytesStart,
        is_empty: bool,
    ) -> std::result::Result<Self, ooxml_xml::ParseError> {
        if is_empty {
            return Ok(Self::default());
        }
        parse_math_zone_from_reader(reader).map_err(|e| match e {
            Error::Xml(xml_err) => ooxml_xml::ParseError::Xml(xml_err),
            Error::Invalid(msg) => ooxml_xml::ParseError::InvalidValue(msg),
        })
    }
}

/// A math element - one of the possible OMML constructs.
#[derive(Debug, Clone)]
pub enum MathElement {
    /// Text run (`m:r`).
    Run(MathRun),
    /// Fraction (`m:f`).
    Fraction(Fraction),
    /// Radical/root (`m:rad`).
    Radical(Radical),
    /// N-ary operator like sum or integral (`m:nary`).
    Nary(Nary),
    /// Subscript (`m:sSub`).
    Subscript(Script),
    /// Superscript (`m:sSup`).
    Superscript(Script),
    /// Subscript and superscript (`m:sSubSup`).
    SubSuperscript(SubSuperscript),
    /// Pre-subscript/superscript (`m:sPre`).
    PreScript(PreScript),
    /// Delimiter/parentheses (`m:d`).
    Delimiter(Delimiter),
    /// Matrix (`m:m`).
    Matrix(Matrix),
    /// Function like sin, cos (`m:func`).
    Function(Function),
    /// Accent like hat, tilde (`m:acc`).
    Accent(Accent),
    /// Bar over/under (`m:bar`).
    Bar(Bar),
    /// Box (`m:box`).
    Box(MathBox),
    /// Border box (`m:borderBox`).
    BorderBox(BorderBox),
    /// Equation array (`m:eqArr`).
    EquationArray(EquationArray),
    /// Lower limit (`m:limLow`).
    LowerLimit(Limit),
    /// Upper limit (`m:limUpp`).
    UpperLimit(Limit),
    /// Group character/brace (`m:groupChr`).
    GroupChar(GroupChar),
    /// Phantom (`m:phant`).
    Phantom(Phantom),
    /// A line break (`w:br` in an `m:r`, §22.1.2.78).
    Break,
}

impl MathElement {
    /// Get text representation.
    pub fn text(&self) -> String {
        match self {
            MathElement::Run(r) => r.text.clone(),
            MathElement::Fraction(f) => {
                format!("({})/({})", f.numerator.text(), f.denominator.text())
            }
            MathElement::Radical(r) => {
                if r.degree.elements.is_empty() {
                    format!("sqrt({})", r.base.text())
                } else {
                    format!("root[{}]({})", r.degree.text(), r.base.text())
                }
            }
            MathElement::Nary(n) => {
                let op = n.operator.as_deref().unwrap_or("∫");
                format!(
                    "{}[{},{}]({})",
                    op,
                    n.subscript.text(),
                    n.superscript.text(),
                    n.base.text()
                )
            }
            MathElement::Subscript(s) => format!("{}_{}", s.base.text(), s.script.text()),
            MathElement::Superscript(s) => format!("{}^{}", s.base.text(), s.script.text()),
            MathElement::SubSuperscript(s) => format!(
                "{}_{}^{}",
                s.base.text(),
                s.subscript.text(),
                s.superscript.text()
            ),
            MathElement::PreScript(p) => format!(
                "_{}^{}{}",
                p.subscript.text(),
                p.superscript.text(),
                p.base.text()
            ),
            MathElement::Delimiter(d) => {
                let begin = d.begin_char.as_deref().unwrap_or("(");
                let end = d.end_char.as_deref().unwrap_or(")");
                let inner: Vec<_> = d.elements.iter().map(|e| e.text()).collect();
                format!(
                    "{}{}{}",
                    begin,
                    inner.join(d.separator_char.as_deref().unwrap_or("\u{2502}")),
                    end
                )
            }
            MathElement::Matrix(m) => {
                let rows: Vec<_> = m
                    .rows
                    .iter()
                    .map(|row| {
                        let cells: Vec<_> = row.iter().map(|c| c.text()).collect();
                        cells.join(", ")
                    })
                    .collect();
                format!("[{}]", rows.join("; "))
            }
            MathElement::Function(f) => format!("{}({})", f.name.text(), f.argument.text()),
            MathElement::Accent(a) => format!(
                "{}({})",
                a.character.as_deref().unwrap_or("^"),
                a.base.text()
            ),
            MathElement::Bar(b) => format!("bar({})", b.base.text()),
            MathElement::Box(b) => b.content.text(),
            MathElement::BorderBox(b) => format!("[{}]", b.content.text()),
            MathElement::EquationArray(e) => {
                let eqs: Vec<_> = e.equations.iter().map(|eq| eq.text()).collect();
                eqs.join("\n")
            }
            MathElement::LowerLimit(l) => format!("lim_{}({})", l.limit.text(), l.base.text()),
            MathElement::UpperLimit(l) => format!("lim^{}({})", l.limit.text(), l.base.text()),
            MathElement::GroupChar(g) => format!(
                "group[{}]({})",
                g.character.as_deref().unwrap_or("⏟"),
                g.base.text()
            ),
            MathElement::Phantom(p) => p.content.text(),
            MathElement::Break => "\n".to_string(),
        }
    }

    /// Its arguments, such as a numerator or a cell, in the order the file has
    /// them.
    pub fn arguments(&self) -> Vec<&MathZone> {
        match self {
            MathElement::Run(_) | MathElement::Break => Vec::new(),
            MathElement::Fraction(f) => vec![&f.numerator, &f.denominator],
            MathElement::Radical(r) => vec![&r.degree, &r.base],
            MathElement::Nary(n) => vec![&n.subscript, &n.superscript, &n.base],
            MathElement::Subscript(s) | MathElement::Superscript(s) => vec![&s.base, &s.script],
            MathElement::SubSuperscript(s) => vec![&s.base, &s.subscript, &s.superscript],
            MathElement::PreScript(p) => vec![&p.subscript, &p.superscript, &p.base],
            MathElement::Delimiter(d) => d.elements.iter().collect(),
            MathElement::Matrix(m) => m.rows.iter().flatten().collect(),
            MathElement::Function(f) => vec![&f.name, &f.argument],
            MathElement::Accent(a) => vec![&a.base],
            MathElement::Bar(b) => vec![&b.base],
            MathElement::Box(b) => vec![&b.content],
            MathElement::BorderBox(b) => vec![&b.content],
            MathElement::EquationArray(a) => a.equations.iter().collect(),
            MathElement::LowerLimit(l) | MathElement::UpperLimit(l) => vec![&l.base, &l.limit],
            MathElement::GroupChar(g) => vec![&g.base],
            MathElement::Phantom(p) => vec![&p.content],
        }
    }

    /// Word's formatting of the characters an object draws itself, such as a
    /// bracket or a fraction bar (`m:ctrlPr`, §22.1.2.23). A run has none.
    pub fn control(&self) -> Option<&WordProperties> {
        match self {
            MathElement::Run(_) | MathElement::Break => &None,
            MathElement::Fraction(f) => &f.control,
            MathElement::Radical(r) => &r.control,
            MathElement::Nary(n) => &n.control,
            MathElement::Subscript(s) | MathElement::Superscript(s) => &s.control,
            MathElement::SubSuperscript(s) => &s.control,
            MathElement::PreScript(p) => &p.control,
            MathElement::Delimiter(d) => &d.control,
            MathElement::Matrix(m) => &m.control,
            MathElement::Function(f) => &f.control,
            MathElement::Accent(a) => &a.control,
            MathElement::Bar(b) => &b.control,
            MathElement::Box(b) => &b.control,
            MathElement::BorderBox(b) => &b.control,
            MathElement::EquationArray(a) => &a.control,
            MathElement::LowerLimit(l) | MathElement::UpperLimit(l) => &l.control,
            MathElement::GroupChar(g) => &g.control,
            MathElement::Phantom(p) => &p.control,
        }
        .as_ref()
    }
}

/// Word's formatting of a math run or of the characters an object draws
/// itself, such as its font, size and color: a `<w:rPr>` as the file has it.
///
/// This crate does not know WordprocessingML, which depends on it.
/// [`RawXmlElement::parse_as`] reads the element as its type there. The parts a
/// `w:br` splits a run into share one.
pub type WordProperties = Arc<RawXmlElement>;

/// A math text run (`<m:r>`).
#[derive(Debug, Clone, Default)]
pub struct MathRun {
    /// Text content.
    pub text: String,
    /// Run properties (`m:rPr`).
    pub properties: Option<MathRunProperties>,
    /// Word's run properties (`w:rPr`).
    pub word_properties: Option<WordProperties>,
}

/// Math run properties (`<m:rPr>`).
#[derive(Debug, Clone, Default)]
pub struct MathRunProperties {
    /// Script type (roman, script, fraktur, etc.).
    pub script: Option<MathScript>,
    /// Style (plain, bold, italic, bold-italic).
    pub style: Option<MathStyle>,
    /// The characters are literal, never built up into an object (`m:lit`).
    pub literal: bool,
    /// Normal text: no math italics and no math spacing (`m:nor`).
    pub normal: bool,
    /// A line break before the run (`m:brk`).
    pub manual_break: Option<ManualBreak>,
    /// The run's first operator is an alignment point (`m:aln`).
    pub align_point: bool,
}

/// A line break the author put before a run or a box (`<m:brk>`, §22.1.2.15).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ManualBreak {
    /// Which operator of the previous line the new one lines up with, from 1
    /// (`m:alnAt`). With none it starts where that line does.
    pub align_at: Option<u8>,
}

/// Math script types (`m:scr`).
///
/// Controls the mathematical alphabet used for a run's characters.
/// Defined in ECMA-376 §22.1.2.94 and §22.1.3.9 (ST_Script).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MathScript {
    /// Serif (roman) alphabet — the default mathematical alphabet.
    Roman,
    /// Script (calligraphic) alphabet, e.g. ℒ, ℱ.
    Script,
    /// Fraktur (Gothic) alphabet, e.g. ℌ, ℨ.
    Fraktur,
    /// Double-struck (blackboard bold) alphabet, e.g. ℝ, ℤ.
    DoubleStruck,
    /// Sans-serif alphabet.
    SansSerif,
    /// Monospace (typewriter) alphabet.
    Monospace,
}

impl MathScript {
    fn to_xml_value(self) -> &'static str {
        match self {
            MathScript::Roman => "roman",
            MathScript::Script => "script",
            MathScript::Fraktur => "fraktur",
            MathScript::DoubleStruck => "double-struck",
            MathScript::SansSerif => "sans-serif",
            MathScript::Monospace => "monospace",
        }
    }
}

/// Math text styles (`m:sty`).
///
/// Controls whether characters in a run are rendered plain, bold, italic, or bold-italic.
/// Defined in ECMA-376 §22.1.2.111 and §22.1.3.12 (ST_Style).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MathStyle {
    /// Plain (upright, not bold) — value `"p"`.
    Plain,
    /// Bold — value `"b"`.
    Bold,
    /// Italic — value `"i"`.
    Italic,
    /// Bold italic — value `"bi"`.
    BoldItalic,
}

impl MathStyle {
    fn to_xml_value(self) -> &'static str {
        match self {
            MathStyle::Plain => "p",
            MathStyle::Bold => "b",
            MathStyle::Italic => "i",
            MathStyle::BoldItalic => "bi",
        }
    }
}

/// A fraction (`<m:f>`).
#[derive(Debug, Clone, Default)]
pub struct Fraction {
    /// Numerator.
    pub numerator: MathZone,
    /// Denominator.
    pub denominator: MathZone,
    /// Fraction type.
    pub fraction_type: Option<FractionType>,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

/// Fraction display types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FractionType {
    /// Normal fraction bar.
    Bar,
    /// Skewed (diagonal).
    Skewed,
    /// Linear (inline).
    Linear,
    /// No bar.
    NoBar,
}

impl FractionType {
    fn to_xml_value(self) -> &'static str {
        match self {
            FractionType::Bar => "bar",
            FractionType::Skewed => "skw",
            FractionType::Linear => "lin",
            FractionType::NoBar => "noBar",
        }
    }
}

/// A radical/root (`<m:rad>`).
#[derive(Debug, Clone, Default)]
pub struct Radical {
    /// Base expression (under the radical).
    pub base: MathZone,
    /// Degree (for nth roots).
    pub degree: MathZone,
    /// Whether the degree is hidden (`m:degHide`).
    pub hide_degree: bool,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

/// An n-ary operator (`<m:nary>`).
#[derive(Debug, Clone, Default)]
pub struct Nary {
    /// Operator character (∑, ∏, etc.; default: '∫'). Empty for no operator.
    pub operator: Option<String>,
    /// Subscript (lower bound).
    pub subscript: MathZone,
    /// Superscript (upper bound).
    pub superscript: MathZone,
    /// Base expression.
    pub base: MathZone,
    /// Limit location (under/over or subscript/superscript).
    pub limit_location: Option<LimitLocation>,
    /// Whether operator grows with content.
    pub grow: bool,
    /// Whether the subscript is hidden (`m:subHide`).
    pub hide_sub: bool,
    /// Whether the superscript is hidden (`m:supHide`).
    pub hide_sup: bool,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

/// Limit location for n-ary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitLocation {
    /// Under and over the operator.
    UnderOver,
    /// Subscript and superscript.
    SubSup,
}

impl LimitLocation {
    fn to_xml_value(self) -> &'static str {
        match self {
            LimitLocation::UnderOver => "undOvr",
            LimitLocation::SubSup => "subSup",
        }
    }
}

/// A script (subscript or superscript).
#[derive(Debug, Clone, Default)]
pub struct Script {
    /// Base expression.
    pub base: MathZone,
    /// Script expression.
    pub script: MathZone,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

/// Combined subscript and superscript (`<m:sSubSup>`).
#[derive(Debug, Clone, Default)]
pub struct SubSuperscript {
    /// Base expression.
    pub base: MathZone,
    /// Subscript.
    pub subscript: MathZone,
    /// Superscript.
    pub superscript: MathZone,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

/// Pre-script (subscript/superscript before base) (`<m:sPre>`).
#[derive(Debug, Clone, Default)]
pub struct PreScript {
    /// Subscript.
    pub subscript: MathZone,
    /// Superscript.
    pub superscript: MathZone,
    /// Base expression.
    pub base: MathZone,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

/// A delimiter/parentheses (`<m:d>`).
#[derive(Debug, Clone)]
pub struct Delimiter {
    /// Beginning character (default: '('). Empty for no character.
    pub begin_char: Option<String>,
    /// Separator character (default: U+2502, '│'). Empty for no character.
    pub separator_char: Option<String>,
    /// Ending character (default: ')'). Empty for no character.
    pub end_char: Option<String>,
    /// Elements inside the delimiter.
    pub elements: Vec<MathZone>,
    /// Whether delimiters grow with content (`m:grow`), which they do unless
    /// the file says otherwise (§22.1.2.43).
    pub grow: bool,
    /// How they fit it (`m:shp`).
    pub shape: DelimiterShape,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

impl Default for Delimiter {
    fn default() -> Self {
        Delimiter {
            begin_char: None,
            separator_char: None,
            end_char: None,
            elements: Vec::new(),
            grow: true,
            shape: DelimiterShape::default(),
            control: None,
        }
    }
}

/// How delimiters fit their content (`m:shp`, §22.1.2.97).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DelimiterShape {
    /// Centered on the math axis, and tall enough for the content.
    #[default]
    Centered,
    /// From the top of the content to its bottom.
    Match,
}

impl DelimiterShape {
    fn to_xml_value(self) -> &'static str {
        match self {
            DelimiterShape::Centered => "centered",
            DelimiterShape::Match => "match",
        }
    }
}

/// A matrix (`<m:m>`).
#[derive(Debug, Clone, Default)]
pub struct Matrix {
    /// Rows of the matrix.
    pub rows: Vec<Vec<MathZone>>,
    /// Matrix properties.
    pub properties: MatrixProperties,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

/// Matrix properties (`<m:mPr>`, §22.1.2.68).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MatrixProperties {
    /// Which row the text around the matrix lines up with (`m:baseJc`).
    pub base_align: BaseAlign,
    /// Whether an empty cell shows no placeholder (`m:plcHide`).
    pub hide_placeholders: bool,
    /// Spacing between rows (`m:rSpRule`, `m:rSp`).
    pub row_spacing: Spacing,
    /// Gap between columns (`m:cGpRule`, `m:cGp`).
    pub column_gap: Spacing,
    /// The least width of a column, in twips (`m:cSp`).
    pub min_column_width: u32,
    /// Properties of the columns, from the first on (`m:mcs`).
    pub columns: Vec<MatrixColumns>,
}

/// Properties shared by adjacent columns of a matrix (`<m:mc>`, §22.1.2.64).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatrixColumns {
    /// How many columns they apply to, 1 to 255 (`m:count`).
    pub count: u8,
    /// How the cells of a column align (`m:mcJc`).
    pub align: ColumnAlign,
}

/// What the text around a matrix or an equation array lines up with
/// (`m:baseJc`, §22.1.2.9).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BaseAlign {
    /// The first row.
    Top,
    /// The middle of the object.
    #[default]
    Center,
    /// The last row.
    Bottom,
}

impl BaseAlign {
    fn to_xml_value(self) -> &'static str {
        match self {
            BaseAlign::Top => "top",
            BaseAlign::Center => "center",
            BaseAlign::Bottom => "bottom",
        }
    }
}

/// How the cells of a matrix column align (`m:mcJc`, §22.1.2.65).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ColumnAlign {
    /// To the left.
    Left,
    /// Centered.
    #[default]
    Center,
    /// To the right.
    Right,
}

impl ColumnAlign {
    fn to_xml_value(self) -> &'static str {
        match self {
            ColumnAlign::Left => "left",
            ColumnAlign::Center => "center",
            ColumnAlign::Right => "right",
        }
    }
}

/// Spacing between the rows of an array or a matrix, or the columns of a
/// matrix.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Spacing {
    /// How the spacing is given.
    pub rule: SpacingRule,
    /// The amount (`m:rSp`, `m:cGp`). Only the rules `Exactly` and `Multiple`
    /// use it, each in its own unit (§22.1.2.18, §22.1.2.92).
    pub value: u32,
}

/// A spacing rule (`m:rSpRule`, `m:cGpRule`, §22.1.3.11).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SpacingRule {
    /// Single spacing — value `0`.
    #[default]
    Single,
    /// One and a half — value `1`.
    OneAndHalf,
    /// Double — value `2`.
    Double,
    /// The amount itself — value `3`.
    Exactly,
    /// The amount times a unit of spacing — value `4`.
    Multiple,
}

impl SpacingRule {
    fn to_xml_value(self) -> &'static str {
        match self {
            SpacingRule::Single => "0",
            SpacingRule::OneAndHalf => "1",
            SpacingRule::Double => "2",
            SpacingRule::Exactly => "3",
            SpacingRule::Multiple => "4",
        }
    }
}

/// A function application (`<m:func>`).
#[derive(Debug, Clone, Default)]
pub struct Function {
    /// Function name.
    pub name: MathZone,
    /// Function argument.
    pub argument: MathZone,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

/// An accent (`<m:acc>`).
#[derive(Debug, Clone, Default)]
pub struct Accent {
    /// Accent character (default: combining circumflex). Empty for no accent.
    pub character: Option<String>,
    /// Base expression.
    pub base: MathZone,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

/// A bar over or under expression (`<m:bar>`).
#[derive(Debug, Clone)]
pub struct Bar {
    /// Base expression.
    pub base: MathZone,
    /// Where the bar is (`m:pos`): below, but above in a bar with no
    /// `m:barPr` (§22.1.2.8, §22.1.2.84).
    pub position: VerticalPosition,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

impl Default for Bar {
    fn default() -> Self {
        Bar {
            base: MathZone::default(),
            position: VerticalPosition::Top,
            control: None,
        }
    }
}

/// Above or below (`ST_TopBot`, §22.1.3.13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerticalPosition {
    /// Above, or the top — value `"top"`.
    Top,
    /// Below, or the bottom — value `"bot"`.
    Bottom,
}

impl VerticalPosition {
    fn to_xml_value(self) -> &'static str {
        match self {
            VerticalPosition::Top => "top",
            VerticalPosition::Bottom => "bot",
        }
    }
}

/// A box around content (`<m:box>`).
#[derive(Debug, Clone, Default)]
pub struct MathBox {
    /// Box content.
    pub content: MathZone,
    /// Box properties.
    pub properties: BoxProperties,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

/// Box properties (`<m:boxPr>`, §22.1.2.14).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BoxProperties {
    /// The box is spaced as an operator (`m:opEmu`).
    pub operator: bool,
    /// Whether no line breaks inside the box (`m:noBreak`). `None` where the
    /// file does not say, for which §22.1.2.73 gives both answers.
    pub no_break: Option<bool>,
    /// The box is a differential, with a space before it (`m:diff`).
    pub differential: bool,
    /// A line break before the box (`m:brk`).
    pub manual_break: Option<ManualBreak>,
    /// The box is an alignment point (`m:aln`).
    pub align_point: bool,
}

/// A bordered box (`<m:borderBox>`).
#[derive(Debug, Clone, Default)]
pub struct BorderBox {
    /// Box content.
    pub content: MathZone,
    /// Whether the top edge is hidden (`m:hideTop`).
    pub hide_top: bool,
    /// Whether the bottom edge is hidden (`m:hideBot`).
    pub hide_bottom: bool,
    /// Whether the left edge is hidden (`m:hideLeft`).
    pub hide_left: bool,
    /// Whether the right edge is hidden (`m:hideRight`).
    pub hide_right: bool,
    /// A horizontal line through the content (`m:strikeH`).
    pub strike_horizontal: bool,
    /// A vertical line through it (`m:strikeV`).
    pub strike_vertical: bool,
    /// A line from the bottom left to the top right (`m:strikeBLTR`).
    pub strike_rising: bool,
    /// A line from the top left to the bottom right (`m:strikeTLBR`).
    pub strike_falling: bool,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

/// An equation array (`<m:eqArr>`).
#[derive(Debug, Clone, Default)]
pub struct EquationArray {
    /// Equations in the array. An `&` in their text is a mark, not a
    /// character: odd ones align the rows and even ones are where space goes
    /// (§22.1.2.34).
    pub equations: Vec<MathZone>,
    /// Array properties.
    pub properties: ArrayProperties,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

/// Equation array properties (`<m:eqArrPr>`, §22.1.2.35).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArrayProperties {
    /// Which row the text around the array lines up with (`m:baseJc`).
    pub base_align: BaseAlign,
    /// Whether the array spreads to the width of its container (`m:maxDist`).
    pub max_distribution: bool,
    /// Whether the contents spread to the width of the array (`m:objDist`).
    pub object_distribution: bool,
    /// Spacing between rows (`m:rSpRule`, `m:rSp`).
    pub row_spacing: Spacing,
}

/// A limit expression (`<m:limLow>` or `<m:limUpp>`).
#[derive(Debug, Clone, Default)]
pub struct Limit {
    /// Base expression.
    pub base: MathZone,
    /// Limit expression.
    pub limit: MathZone,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

/// A group character/brace (`<m:groupChr>`).
#[derive(Debug, Clone)]
pub struct GroupChar {
    /// Grouping character (default: underbrace). Empty for no character.
    pub character: Option<String>,
    /// Where the character is, below the base by default (`m:pos`).
    pub position: VerticalPosition,
    /// What of the object, character and base, is on the baseline: its top by
    /// default, or its bottom (`m:vertJc`, §22.1.2.119).
    pub baseline: VerticalPosition,
    /// Base expression.
    pub base: MathZone,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

impl Default for GroupChar {
    fn default() -> Self {
        GroupChar {
            character: None,
            position: VerticalPosition::Bottom,
            baseline: VerticalPosition::Top,
            base: MathZone::default(),
            control: None,
        }
    }
}

/// A phantom, content that can be hidden or take no room (`<m:phant>`).
#[derive(Debug, Clone)]
pub struct Phantom {
    /// Content.
    pub content: MathZone,
    /// Whether the content shows (`m:show`), which it does unless the file says
    /// otherwise (§22.1.2.96).
    pub show: bool,
    /// The content takes no width (`m:zeroWid`).
    pub zero_width: bool,
    /// The content takes no height above the baseline (`m:zeroAsc`).
    pub zero_ascent: bool,
    /// The content takes no depth below the baseline (`m:zeroDesc`).
    pub zero_descent: bool,
    /// The content is spaced as the operators in it, and not as a letter
    /// (`m:transp`).
    pub transparent: bool,
    /// Word's formatting of its control characters (`m:ctrlPr`, §22.1.2.23).
    pub control: Option<WordProperties>,
}

impl Default for Phantom {
    fn default() -> Self {
        Phantom {
            content: MathZone::default(),
            show: true,
            zero_width: false,
            zero_ascent: false,
            zero_descent: false,
            transparent: false,
            control: None,
        }
    }
}

// ============================================================================
// Parsing
// ============================================================================

/// How deep arguments may nest in one math zone. Reading a zone, laying it out
/// and dropping it all recurse, so a document that nests objects without end
/// would overflow the stack.
pub const MAX_DEPTH: usize = 64;

/// Parse an OMML math zone from XML.
pub fn parse_math_zone(xml: &[u8]) -> Result<MathZone> {
    let mut reader = Reader::from_reader(Cursor::new(xml));
    parse_math_zone_from_reader(&mut reader)
}

/// Parse an OMML math zone from a reader that stands before the zone's start
/// tag or just after it.
pub fn parse_math_zone_from_reader<R: BufRead>(reader: &mut Reader<R>) -> Result<MathZone> {
    let mut zone = MathZone::new();
    let mut math = MathReader {
        xml: reader,
        depth: 0,
        closed: 0,
    };
    math.content(&mut |math, child| math.element(child, &mut zone.elements))?;
    Ok(zone)
}

/// A child element the reader has just opened.
struct Child<'b> {
    tag: BytesStart<'b>,
    /// Written as an empty-element tag, so there is no end tag to come.
    empty: bool,
}

impl Child<'_> {
    /// The element's name without the `m:` prefix. Another prefix stays on.
    fn name(&self) -> &[u8] {
        let name = self.tag.name().into_inner();
        name.strip_prefix(b"m:").unwrap_or(name)
    }

    /// The value of an attribute, with or without the `m:` prefix.
    fn attribute(&self, name: &str) -> Option<String> {
        self.tag
            .attributes()
            .filter_map(|a| a.ok())
            .find(|a| {
                let key = a.key.into_inner();
                key.strip_prefix(b"m:").unwrap_or(key) == name.as_bytes()
            })
            .map(|a| unescape(&String::from_utf8_lossy(&a.value)).into_owned())
    }

    /// The `m:val` attribute.
    fn val(&self) -> Option<String> {
        self.attribute("val")
    }

    /// Whether an on-off property is on: without a value it is (§22.9.2.7).
    fn on(&self) -> bool {
        !matches!(self.val().as_deref(), Some("0" | "false" | "off"))
    }

    /// An `ST_UnSignedInteger`, 0 without a value.
    fn number(&self) -> u32 {
        self.val().and_then(|v| v.parse().ok()).unwrap_or(0)
    }

    /// `m:type`, `bar` without a value (§22.1.2.118).
    fn fraction_type(&self) -> Option<FractionType> {
        Some(match self.val().as_deref().unwrap_or("bar") {
            "bar" => FractionType::Bar,
            "skw" => FractionType::Skewed,
            "lin" => FractionType::Linear,
            "noBar" => FractionType::NoBar,
            _ => return None,
        })
    }

    /// `m:limLoc`, `undOvr` without a value (§22.1.2.53).
    fn limit_location(&self) -> Option<LimitLocation> {
        Some(match self.val().as_deref().unwrap_or("undOvr") {
            "undOvr" => LimitLocation::UnderOver,
            "subSup" => LimitLocation::SubSup,
            _ => return None,
        })
    }

    /// `m:baseJc`. Office writes `bot` for the schema's `bottom`.
    fn base_align(&self) -> BaseAlign {
        match self.val().as_deref() {
            Some("top") => BaseAlign::Top,
            Some("bottom" | "bot") => BaseAlign::Bottom,
            _ => BaseAlign::Center,
        }
    }

    /// `m:mcJc`.
    fn column_align(&self) -> ColumnAlign {
        match self.val().as_deref() {
            Some("left") => ColumnAlign::Left,
            Some("right") => ColumnAlign::Right,
            _ => ColumnAlign::Center,
        }
    }

    /// `m:pos` or `m:vertJc`, `bot` without a value (§22.1.2.84, §22.1.2.119).
    fn position(&self) -> VerticalPosition {
        match self.val().as_deref() {
            Some("top") => VerticalPosition::Top,
            _ => VerticalPosition::Bottom,
        }
    }

    /// `m:shp`.
    fn delimiter_shape(&self) -> DelimiterShape {
        match self.val().as_deref() {
            Some("match") => DelimiterShape::Match,
            _ => DelimiterShape::Centered,
        }
    }

    /// `m:brk`. An `m:alnAt` is 1 to 255.
    fn manual_break(&self) -> ManualBreak {
        let align_at: Option<u8> = self.attribute("alnAt").and_then(|v| v.parse().ok());
        ManualBreak {
            align_at: align_at.filter(|at| *at > 0),
        }
    }

    /// `m:rSpRule` or `m:cGpRule`.
    fn spacing_rule(&self) -> SpacingRule {
        match self.number() {
            1 => SpacingRule::OneAndHalf,
            2 => SpacingRule::Double,
            3 => SpacingRule::Exactly,
            4 => SpacingRule::Multiple,
            _ => SpacingRule::Single,
        }
    }

    /// `m:scr`, `roman` without a value (§22.1.2.94).
    fn script(&self) -> Option<MathScript> {
        Some(match self.val().as_deref().unwrap_or("roman") {
            "roman" => MathScript::Roman,
            "script" => MathScript::Script,
            "fraktur" => MathScript::Fraktur,
            "double-struck" => MathScript::DoubleStruck,
            "sans-serif" => MathScript::SansSerif,
            "monospace" => MathScript::Monospace,
            _ => return None,
        })
    }

    /// `m:sty`, `i` without a value (§22.1.2.111).
    fn style(&self) -> Option<MathStyle> {
        Some(match self.val().as_deref().unwrap_or("i") {
            "p" => MathStyle::Plain,
            "b" => MathStyle::Bold,
            "i" => MathStyle::Italic,
            "bi" => MathStyle::BoldItalic,
            _ => return None,
        })
    }

    /// The character a property such as `m:chr` or `m:begChr` sets. Without a
    /// value it sets none (§22.1.2.10, §22.1.2.20, §22.1.2.33, §22.1.2.95),
    /// which is not the default an absent property leaves.
    fn character(&self) -> Option<String> {
        Some(self.val().unwrap_or_default())
    }
}

/// What [`MathReader::children`] calls with each child element.
type OnChild<'f, 'r, R> = dyn FnMut(&mut MathReader<'r, R>, &Child) -> Result<()> + 'f;

/// Reads math objects, each from just after its start tag to its end tag.
struct MathReader<'r, R: BufRead> {
    xml: &'r mut Reader<R>,
    /// How many arguments the reader is inside.
    depth: usize,
    /// How many elements have been read to their end tag.
    closed: usize,
}

impl<'r, R: BufRead> MathReader<'r, R> {
    /// Calls `on_child` with every child of `parent`.
    fn children(&mut self, parent: &Child, on_child: &mut OnChild<'_, 'r, R>) -> Result<()> {
        if parent.empty {
            return Ok(());
        }
        self.content(on_child)
    }

    /// Calls `on_child` with every child of the object `parent`, and returns
    /// what its `m:ctrlPr` holds.
    fn object(
        &mut self,
        parent: &Child,
        on_child: &mut OnChild<'_, 'r, R>,
    ) -> Result<Option<WordProperties>> {
        let mut control = None;
        self.children(parent, &mut |math, child| {
            if child.name() == b"w:rPr" {
                control = Some(math.word_properties(child)?);
                return Ok(());
            }
            on_child(math, child)
        })?;
        Ok(control)
    }

    /// The `w:rPr` that `parent` is.
    fn word_properties(&mut self, parent: &Child) -> Result<WordProperties> {
        if parent.empty {
            return Ok(Arc::new(RawXmlElement::from_empty(&parent.tag)));
        }
        let element = RawXmlElement::from_reader(self.xml, &parent.tag).map_err(|e| match e {
            ooxml_xml::Error::Xml(e) => Error::Xml(e),
            other => Error::Invalid(other.to_string()),
        })?;
        self.closed += 1;
        Ok(Arc::new(element))
    }

    /// Calls `on_child` with every child of the element that is open, and
    /// reads its end tag. A child whose own children `on_child` leaves unread
    /// is a wrapper: they count as children here. That is how the properties
    /// in an `m:fPr` reach the fraction, and a run in a `w:ins` its argument.
    fn content(&mut self, on_child: &mut OnChild<'_, 'r, R>) -> Result<()> {
        let mut buf = Vec::new();
        let mut wrappers = 0usize;
        loop {
            match self.xml.read_event_into(&mut buf) {
                Ok(Event::Start(tag)) => {
                    let closed = self.closed;
                    on_child(self, &Child { tag, empty: false })?;
                    if self.closed == closed {
                        wrappers += 1;
                    }
                }
                Ok(Event::Empty(tag)) => on_child(self, &Child { tag, empty: true })?,
                Ok(Event::End(tag)) => {
                    // The zone also ends here when its own start tag was still
                    // to come, and so counts as a wrapper.
                    let zone =
                        self.depth == 0 && matches!(tag.name().as_ref(), b"m:oMath" | b"oMath");
                    if wrappers == 0 || zone {
                        break;
                    }
                    wrappers -= 1;
                }
                Ok(Event::Eof) => break,
                Err(e) => return Err(Error::Xml(e)),
                _ => {}
            }
            buf.clear();
        }
        self.closed += 1;
        Ok(())
    }

    /// The text of `parent`.
    fn text(&mut self, parent: &Child) -> Result<String> {
        let mut text = String::new();
        if parent.empty {
            return Ok(text);
        }
        let mut buf = Vec::new();
        let mut inside = 0usize;
        loop {
            match self.xml.read_event_into(&mut buf) {
                Ok(Event::Text(e)) => text.push_str(&e.decode().unwrap_or_default()),
                Ok(Event::CData(e)) => text.push_str(&e.decode().unwrap_or_default()),
                Ok(Event::GeneralRef(e)) => {
                    text.extend(resolve_reference(&e.decode().unwrap_or_default()));
                }
                Ok(Event::Start(_)) => inside += 1,
                Ok(Event::End(_)) if inside == 0 => break,
                Ok(Event::End(_)) => inside -= 1,
                Ok(Event::Eof) => break,
                Err(e) => return Err(Error::Xml(e)),
                _ => {}
            }
            buf.clear();
        }
        self.closed += 1;
        Ok(text)
    }

    /// The math in an argument such as `m:e` or `m:num`.
    fn arg(&mut self, arg: &Child) -> Result<MathZone> {
        if self.depth == MAX_DEPTH {
            return Err(Error::Invalid(format!(
                "math nested more than {MAX_DEPTH} arguments deep"
            )));
        }
        let mut zone = MathZone::new();
        self.depth += 1;
        self.children(arg, &mut |math, child| {
            math.element(child, &mut zone.elements)
        })?;
        self.depth -= 1;
        Ok(zone)
    }

    /// Adds to `out` what `child` is, if it is a run or a math object.
    fn element(&mut self, child: &Child, out: &mut Vec<MathElement>) -> Result<()> {
        out.push(match child.name() {
            b"r" => return self.run(child, out),
            b"f" => MathElement::Fraction(self.fraction(child)?),
            b"rad" => MathElement::Radical(self.radical(child)?),
            b"nary" => MathElement::Nary(self.nary(child)?),
            b"sSub" => MathElement::Subscript(self.script(child)?),
            b"sSup" => MathElement::Superscript(self.script(child)?),
            b"sSubSup" => MathElement::SubSuperscript(self.sub_superscript(child)?),
            b"sPre" => MathElement::PreScript(self.pre_script(child)?),
            b"d" => MathElement::Delimiter(self.delimiter(child)?),
            b"m" => MathElement::Matrix(self.matrix(child)?),
            b"func" => MathElement::Function(self.function(child)?),
            b"acc" => MathElement::Accent(self.accent(child)?),
            b"bar" => MathElement::Bar(self.bar(child)?),
            b"box" => MathElement::Box(self.math_box(child)?),
            b"borderBox" => MathElement::BorderBox(self.border_box(child)?),
            b"eqArr" => MathElement::EquationArray(self.equation_array(child)?),
            b"limLow" => MathElement::LowerLimit(self.limit(child)?),
            b"limUpp" => MathElement::UpperLimit(self.limit(child)?),
            b"groupChr" => MathElement::GroupChar(self.group_char(child)?),
            b"phant" => MathElement::Phantom(self.phantom(child)?),
            _ => return Ok(()),
        });
        Ok(())
    }

    /// Adds a run's text to `out`. A `w:br` splits the run around a break.
    fn run(&mut self, parent: &Child, out: &mut Vec<MathElement>) -> Result<()> {
        let mut text = String::new();
        let mut properties: Option<MathRunProperties> = None;
        let mut word_properties: Option<WordProperties> = None;
        let mut broken = false;
        self.children(parent, &mut |math, child| {
            match child.name() {
                b"t" | b"w:t" => text.push_str(&math.text(child)?),
                b"w:rPr" => word_properties = Some(math.word_properties(child)?),
                b"w:br" => {
                    if !text.is_empty() {
                        out.push(MathElement::Run(MathRun {
                            text: std::mem::take(&mut text),
                            properties: properties.clone(),
                            word_properties: word_properties.clone(),
                        }));
                    }
                    out.push(MathElement::Break);
                    broken = true;
                }
                b"scr" => properties.get_or_insert_default().script = child.script(),
                b"sty" => properties.get_or_insert_default().style = child.style(),
                b"lit" => properties.get_or_insert_default().literal = child.on(),
                b"nor" => properties.get_or_insert_default().normal = child.on(),
                b"brk" => {
                    properties.get_or_insert_default().manual_break = Some(child.manual_break());
                }
                b"aln" => properties.get_or_insert_default().align_point = child.on(),
                _ => {}
            }
            Ok(())
        })?;
        if !text.is_empty() || !broken {
            out.push(MathElement::Run(MathRun {
                text,
                properties,
                word_properties,
            }));
        }
        Ok(())
    }

    fn fraction(&mut self, parent: &Child) -> Result<Fraction> {
        let mut fraction = Fraction::default();
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"num" => fraction.numerator = math.arg(child)?,
                b"den" => fraction.denominator = math.arg(child)?,
                b"type" => fraction.fraction_type = child.fraction_type(),
                _ => {}
            }
            Ok(())
        })?;
        fraction.control = control;
        Ok(fraction)
    }

    fn radical(&mut self, parent: &Child) -> Result<Radical> {
        let mut radical = Radical::default();
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"e" => radical.base = math.arg(child)?,
                b"deg" => radical.degree = math.arg(child)?,
                b"degHide" => radical.hide_degree = child.on(),
                _ => {}
            }
            Ok(())
        })?;
        radical.control = control;
        Ok(radical)
    }

    fn nary(&mut self, parent: &Child) -> Result<Nary> {
        let mut nary = Nary::default();
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"e" => nary.base = math.arg(child)?,
                b"sub" => nary.subscript = math.arg(child)?,
                b"sup" => nary.superscript = math.arg(child)?,
                b"chr" => nary.operator = child.character(),
                b"limLoc" => nary.limit_location = child.limit_location(),
                b"grow" => nary.grow = child.on(),
                b"subHide" => nary.hide_sub = child.on(),
                b"supHide" => nary.hide_sup = child.on(),
                _ => {}
            }
            Ok(())
        })?;
        nary.control = control;
        Ok(nary)
    }

    /// `m:sSub` or `m:sSup`.
    fn script(&mut self, parent: &Child) -> Result<Script> {
        let mut script = Script::default();
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"e" => script.base = math.arg(child)?,
                b"sub" | b"sup" => script.script = math.arg(child)?,
                _ => {}
            }
            Ok(())
        })?;
        script.control = control;
        Ok(script)
    }

    fn sub_superscript(&mut self, parent: &Child) -> Result<SubSuperscript> {
        let mut scripts = SubSuperscript::default();
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"e" => scripts.base = math.arg(child)?,
                b"sub" => scripts.subscript = math.arg(child)?,
                b"sup" => scripts.superscript = math.arg(child)?,
                _ => {}
            }
            Ok(())
        })?;
        scripts.control = control;
        Ok(scripts)
    }

    fn pre_script(&mut self, parent: &Child) -> Result<PreScript> {
        let mut scripts = PreScript::default();
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"e" => scripts.base = math.arg(child)?,
                b"sub" => scripts.subscript = math.arg(child)?,
                b"sup" => scripts.superscript = math.arg(child)?,
                _ => {}
            }
            Ok(())
        })?;
        scripts.control = control;
        Ok(scripts)
    }

    fn delimiter(&mut self, parent: &Child) -> Result<Delimiter> {
        let mut delimiter = Delimiter::default();
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"e" => delimiter.elements.push(math.arg(child)?),
                b"begChr" => delimiter.begin_char = child.character(),
                b"sepChr" => delimiter.separator_char = child.character(),
                b"endChr" => delimiter.end_char = child.character(),
                b"grow" => delimiter.grow = child.on(),
                b"shp" => delimiter.shape = child.delimiter_shape(),
                _ => {}
            }
            Ok(())
        })?;
        delimiter.control = control;
        Ok(delimiter)
    }

    fn matrix(&mut self, parent: &Child) -> Result<Matrix> {
        let mut matrix = Matrix::default();
        let properties = &mut matrix.properties;
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"mr" => {
                    let mut row = Vec::new();
                    math.children(child, &mut |math, cell| {
                        if cell.name() == b"e" {
                            row.push(math.arg(cell)?);
                        }
                        Ok(())
                    })?;
                    matrix.rows.push(row);
                }
                b"baseJc" => properties.base_align = child.base_align(),
                b"plcHide" => properties.hide_placeholders = child.on(),
                b"rSpRule" => properties.row_spacing.rule = child.spacing_rule(),
                b"rSp" => properties.row_spacing.value = child.number(),
                b"cGpRule" => properties.column_gap.rule = child.spacing_rule(),
                b"cGp" => properties.column_gap.value = child.number(),
                b"cSp" => properties.min_column_width = child.number(),
                b"mc" => properties.columns.push(MatrixColumns {
                    count: 1,
                    align: ColumnAlign::Center,
                }),
                b"count" => {
                    if let Some(columns) = properties.columns.last_mut() {
                        columns.count = child.number().clamp(1, 255) as u8;
                    }
                }
                b"mcJc" => {
                    if let Some(columns) = properties.columns.last_mut() {
                        columns.align = child.column_align();
                    }
                }
                _ => {}
            }
            Ok(())
        })?;
        matrix.control = control;
        Ok(matrix)
    }

    fn function(&mut self, parent: &Child) -> Result<Function> {
        let mut function = Function::default();
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"fName" => function.name = math.arg(child)?,
                b"e" => function.argument = math.arg(child)?,
                _ => {}
            }
            Ok(())
        })?;
        function.control = control;
        Ok(function)
    }

    fn accent(&mut self, parent: &Child) -> Result<Accent> {
        let mut accent = Accent::default();
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"e" => accent.base = math.arg(child)?,
                b"chr" => accent.character = child.character(),
                _ => {}
            }
            Ok(())
        })?;
        accent.control = control;
        Ok(accent)
    }

    fn bar(&mut self, parent: &Child) -> Result<Bar> {
        let mut bar = Bar::default();
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"e" => bar.base = math.arg(child)?,
                b"barPr" => bar.position = VerticalPosition::Bottom,
                b"pos" => bar.position = child.position(),
                _ => {}
            }
            Ok(())
        })?;
        bar.control = control;
        Ok(bar)
    }

    fn math_box(&mut self, parent: &Child) -> Result<MathBox> {
        let mut math_box = MathBox::default();
        let properties = &mut math_box.properties;
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"e" => math_box.content = math.arg(child)?,
                b"opEmu" => properties.operator = child.on(),
                b"noBreak" => properties.no_break = Some(child.on()),
                b"diff" => properties.differential = child.on(),
                b"brk" => properties.manual_break = Some(child.manual_break()),
                b"aln" => properties.align_point = child.on(),
                _ => {}
            }
            Ok(())
        })?;
        math_box.control = control;
        Ok(math_box)
    }

    fn border_box(&mut self, parent: &Child) -> Result<BorderBox> {
        let mut border_box = BorderBox::default();
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"e" => border_box.content = math.arg(child)?,
                b"hideTop" => border_box.hide_top = child.on(),
                b"hideBot" => border_box.hide_bottom = child.on(),
                b"hideLeft" => border_box.hide_left = child.on(),
                b"hideRight" => border_box.hide_right = child.on(),
                b"strikeH" => border_box.strike_horizontal = child.on(),
                b"strikeV" => border_box.strike_vertical = child.on(),
                b"strikeBLTR" => border_box.strike_rising = child.on(),
                b"strikeTLBR" => border_box.strike_falling = child.on(),
                _ => {}
            }
            Ok(())
        })?;
        border_box.control = control;
        Ok(border_box)
    }

    fn phantom(&mut self, parent: &Child) -> Result<Phantom> {
        let mut phantom = Phantom::default();
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"e" => phantom.content = math.arg(child)?,
                b"show" => phantom.show = child.on(),
                b"zeroWid" => phantom.zero_width = child.on(),
                b"zeroAsc" => phantom.zero_ascent = child.on(),
                b"zeroDesc" => phantom.zero_descent = child.on(),
                b"transp" => phantom.transparent = child.on(),
                _ => {}
            }
            Ok(())
        })?;
        phantom.control = control;
        Ok(phantom)
    }

    fn equation_array(&mut self, parent: &Child) -> Result<EquationArray> {
        let mut array = EquationArray::default();
        let properties = &mut array.properties;
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"e" => array.equations.push(math.arg(child)?),
                b"baseJc" => properties.base_align = child.base_align(),
                b"maxDist" => properties.max_distribution = child.on(),
                b"objDist" => properties.object_distribution = child.on(),
                b"rSpRule" => properties.row_spacing.rule = child.spacing_rule(),
                b"rSp" => properties.row_spacing.value = child.number(),
                _ => {}
            }
            Ok(())
        })?;
        array.control = control;
        Ok(array)
    }

    /// `m:limLow` or `m:limUpp`.
    fn limit(&mut self, parent: &Child) -> Result<Limit> {
        let mut limit = Limit::default();
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"e" => limit.base = math.arg(child)?,
                b"lim" => limit.limit = math.arg(child)?,
                _ => {}
            }
            Ok(())
        })?;
        limit.control = control;
        Ok(limit)
    }

    fn group_char(&mut self, parent: &Child) -> Result<GroupChar> {
        let mut group = GroupChar::default();
        let control = self.object(parent, &mut |math, child| {
            match child.name() {
                b"e" => group.base = math.arg(child)?,
                b"chr" => group.character = child.character(),
                b"pos" => group.position = child.position(),
                b"vertJc" => group.baseline = child.position(),
                _ => {}
            }
            Ok(())
        })?;
        group.control = control;
        Ok(group)
    }
}

// ============================================================================
// Serialization
// ============================================================================

/// Serialize a math zone to XML.
pub fn serialize_math_zone(zone: &MathZone) -> String {
    let mut xml = String::new();
    xml.push_str("<m:oMath>");
    for element in &zone.elements {
        serialize_math_element(element, &mut xml);
    }
    xml.push_str("</m:oMath>");
    xml
}

/// Serialize a math element to XML.
fn serialize_math_element(element: &MathElement, xml: &mut String) {
    match element {
        MathElement::Run(run) => serialize_math_run(run, xml),
        MathElement::Break => xml.push_str("<m:r><w:br/></m:r>"),
        MathElement::Fraction(f) => push_element(xml, "f", |xml| {
            push_object_properties(xml, "fPr", &f.control, |xml| {
                if let Some(fraction_type) = f.fraction_type {
                    push_property(xml, "type", fraction_type.to_xml_value());
                }
            });
            push_argument(xml, "num", &f.numerator);
            push_argument(xml, "den", &f.denominator);
        }),
        MathElement::Radical(r) => push_element(xml, "rad", |xml| {
            push_object_properties(xml, "radPr", &r.control, |xml| {
                push_flag(xml, "degHide", r.hide_degree);
            });
            push_argument(xml, "deg", &r.degree);
            push_argument(xml, "e", &r.base);
        }),
        MathElement::Nary(n) => push_element(xml, "nary", |xml| {
            push_object_properties(xml, "naryPr", &n.control, |xml| {
                push_character(xml, "chr", &n.operator);
                if let Some(location) = n.limit_location {
                    push_property(xml, "limLoc", location.to_xml_value());
                }
                push_flag(xml, "grow", n.grow);
                push_flag(xml, "subHide", n.hide_sub);
                push_flag(xml, "supHide", n.hide_sup);
            });
            push_argument(xml, "sub", &n.subscript);
            push_argument(xml, "sup", &n.superscript);
            push_argument(xml, "e", &n.base);
        }),
        MathElement::Subscript(s) => push_element(xml, "sSub", |xml| {
            push_object_properties(xml, "sSubPr", &s.control, |_| {});
            push_argument(xml, "e", &s.base);
            push_argument(xml, "sub", &s.script);
        }),
        MathElement::Superscript(s) => push_element(xml, "sSup", |xml| {
            push_object_properties(xml, "sSupPr", &s.control, |_| {});
            push_argument(xml, "e", &s.base);
            push_argument(xml, "sup", &s.script);
        }),
        MathElement::SubSuperscript(s) => push_element(xml, "sSubSup", |xml| {
            push_object_properties(xml, "sSubSupPr", &s.control, |_| {});
            push_argument(xml, "e", &s.base);
            push_argument(xml, "sub", &s.subscript);
            push_argument(xml, "sup", &s.superscript);
        }),
        MathElement::PreScript(p) => push_element(xml, "sPre", |xml| {
            push_object_properties(xml, "sPrePr", &p.control, |_| {});
            push_argument(xml, "sub", &p.subscript);
            push_argument(xml, "sup", &p.superscript);
            push_argument(xml, "e", &p.base);
        }),
        MathElement::Delimiter(d) => push_element(xml, "d", |xml| {
            push_object_properties(xml, "dPr", &d.control, |xml| {
                push_character(xml, "begChr", &d.begin_char);
                push_character(xml, "sepChr", &d.separator_char);
                push_character(xml, "endChr", &d.end_char);
                if !d.grow {
                    push_property(xml, "grow", "0");
                }
                if d.shape != DelimiterShape::default() {
                    push_property(xml, "shp", d.shape.to_xml_value());
                }
            });
            for e in &d.elements {
                push_argument(xml, "e", e);
            }
        }),
        MathElement::Matrix(m) => push_element(xml, "m", |xml| {
            push_object_properties(xml, "mPr", &m.control, |xml| {
                push_matrix_properties(xml, &m.properties);
            });
            for row in &m.rows {
                push_element(xml, "mr", |xml| {
                    for cell in row {
                        push_argument(xml, "e", cell);
                    }
                });
            }
        }),
        MathElement::Function(f) => push_element(xml, "func", |xml| {
            push_object_properties(xml, "funcPr", &f.control, |_| {});
            push_argument(xml, "fName", &f.name);
            push_argument(xml, "e", &f.argument);
        }),
        MathElement::Accent(a) => push_element(xml, "acc", |xml| {
            push_object_properties(xml, "accPr", &a.control, |xml| {
                push_character(xml, "chr", &a.character);
            });
            push_argument(xml, "e", &a.base);
        }),
        MathElement::Bar(b) => push_element(xml, "bar", |xml| {
            push_object_properties(xml, "barPr", &b.control, |xml| {
                // With an `m:barPr` and no `m:pos` it would be below.
                if b.position != Bar::default().position || b.control.is_some() {
                    push_property(xml, "pos", b.position.to_xml_value());
                }
            });
            push_argument(xml, "e", &b.base);
        }),
        MathElement::Box(b) => push_element(xml, "box", |xml| {
            push_object_properties(xml, "boxPr", &b.control, |xml| {
                let properties = &b.properties;
                push_flag(xml, "opEmu", properties.operator);
                if let Some(no_break) = properties.no_break {
                    push_property(xml, "noBreak", if no_break { "1" } else { "0" });
                }
                push_flag(xml, "diff", properties.differential);
                push_break(xml, properties.manual_break);
                push_flag(xml, "aln", properties.align_point);
            });
            push_argument(xml, "e", &b.content);
        }),
        MathElement::BorderBox(b) => push_element(xml, "borderBox", |xml| {
            push_object_properties(xml, "borderBoxPr", &b.control, |xml| {
                push_flag(xml, "hideTop", b.hide_top);
                push_flag(xml, "hideBot", b.hide_bottom);
                push_flag(xml, "hideLeft", b.hide_left);
                push_flag(xml, "hideRight", b.hide_right);
                push_flag(xml, "strikeH", b.strike_horizontal);
                push_flag(xml, "strikeV", b.strike_vertical);
                push_flag(xml, "strikeBLTR", b.strike_rising);
                push_flag(xml, "strikeTLBR", b.strike_falling);
            });
            push_argument(xml, "e", &b.content);
        }),
        MathElement::EquationArray(a) => push_element(xml, "eqArr", |xml| {
            push_object_properties(xml, "eqArrPr", &a.control, |xml| {
                push_array_properties(xml, &a.properties);
            });
            for equation in &a.equations {
                push_argument(xml, "e", equation);
            }
        }),
        MathElement::LowerLimit(l) => push_element(xml, "limLow", |xml| {
            push_object_properties(xml, "limLowPr", &l.control, |_| {});
            push_argument(xml, "e", &l.base);
            push_argument(xml, "lim", &l.limit);
        }),
        MathElement::UpperLimit(l) => push_element(xml, "limUpp", |xml| {
            push_object_properties(xml, "limUppPr", &l.control, |_| {});
            push_argument(xml, "e", &l.base);
            push_argument(xml, "lim", &l.limit);
        }),
        MathElement::GroupChar(g) => push_element(xml, "groupChr", |xml| {
            push_object_properties(xml, "groupChrPr", &g.control, |xml| {
                push_character(xml, "chr", &g.character);
                let default = GroupChar::default();
                if g.position != default.position {
                    push_property(xml, "pos", g.position.to_xml_value());
                }
                if g.baseline != default.baseline {
                    push_property(xml, "vertJc", g.baseline.to_xml_value());
                }
            });
            push_argument(xml, "e", &g.base);
        }),
        MathElement::Phantom(p) => push_element(xml, "phant", |xml| {
            push_object_properties(xml, "phantPr", &p.control, |xml| {
                if !p.show {
                    push_property(xml, "show", "0");
                }
                push_flag(xml, "zeroWid", p.zero_width);
                push_flag(xml, "zeroAsc", p.zero_ascent);
                push_flag(xml, "zeroDesc", p.zero_descent);
                push_flag(xml, "transp", p.transparent);
            });
            push_argument(xml, "e", &p.content);
        }),
    }
}

/// Write what an `m:mPr` holds.
fn push_matrix_properties(xml: &mut String, properties: &MatrixProperties) {
    if *properties == MatrixProperties::default() {
        return;
    }
    push_property(xml, "baseJc", properties.base_align.to_xml_value());
    push_flag(xml, "plcHide", properties.hide_placeholders);
    let (rows, columns) = (properties.row_spacing, properties.column_gap);
    push_property(xml, "rSpRule", rows.rule.to_xml_value());
    push_property(xml, "cGpRule", columns.rule.to_xml_value());
    push_property(xml, "rSp", &rows.value.to_string());
    push_property(xml, "cSp", &properties.min_column_width.to_string());
    push_property(xml, "cGp", &columns.value.to_string());
    push_properties(xml, "mcs", |xml| {
        for column in &properties.columns {
            xml.push_str("<m:mc><m:mcPr>");
            push_property(xml, "count", &column.count.to_string());
            push_property(xml, "mcJc", column.align.to_xml_value());
            xml.push_str("</m:mcPr></m:mc>");
        }
    });
}

/// Write what an `m:eqArrPr` holds.
fn push_array_properties(xml: &mut String, properties: &ArrayProperties) {
    if *properties == ArrayProperties::default() {
        return;
    }
    push_property(xml, "baseJc", properties.base_align.to_xml_value());
    push_flag(xml, "maxDist", properties.max_distribution);
    push_flag(xml, "objDist", properties.object_distribution);
    push_property(xml, "rSpRule", properties.row_spacing.rule.to_xml_value());
    push_property(xml, "rSp", &properties.row_spacing.value.to_string());
}

/// Serialize a math run.
fn serialize_math_run(run: &MathRun, xml: &mut String) {
    push_element(xml, "r", |xml| {
        push_properties(xml, "rPr", |xml| {
            if let Some(properties) = &run.properties {
                push_run_properties(xml, properties);
            }
        });
        if let Some(properties) = &run.word_properties {
            push_word_properties(xml, properties);
        }
        xml.push_str("<m:t>");
        xml.push_str(&escape_xml(&run.text));
        xml.push_str("</m:t>");
    });
}

/// Write what an `m:rPr` holds.
fn push_run_properties(xml: &mut String, properties: &MathRunProperties) {
    push_flag(xml, "lit", properties.literal);
    push_flag(xml, "nor", properties.normal);
    if let Some(script) = properties.script {
        push_property(xml, "scr", script.to_xml_value());
    }
    if let Some(style) = properties.style {
        push_property(xml, "sty", style.to_xml_value());
    }
    push_break(xml, properties.manual_break);
    push_flag(xml, "aln", properties.align_point);
}

/// Write an `m:brk`, if there is one.
fn push_break(xml: &mut String, manual_break: Option<ManualBreak>) {
    match manual_break.map(|b| b.align_at) {
        None => {}
        Some(None) => xml.push_str("<m:brk/>"),
        Some(Some(at)) => xml.push_str(&format!("<m:brk m:alnAt=\"{at}\"/>")),
    }
}

/// Write an element of the math namespace around what `content` writes.
fn push_element(xml: &mut String, name: &str, content: impl FnOnce(&mut String)) {
    xml.push_str("<m:");
    xml.push_str(name);
    xml.push('>');
    content(xml);
    xml.push_str("</m:");
    xml.push_str(name);
    xml.push('>');
}

/// Write an argument such as `m:e` or `m:num`.
fn push_argument(xml: &mut String, name: &str, zone: &MathZone) {
    push_element(xml, name, |xml| {
        for element in &zone.elements {
            serialize_math_element(element, xml);
        }
    });
}

/// Write an element of properties such as `m:fPr` around those that `content`
/// writes, or nothing around none.
fn push_properties(xml: &mut String, name: &str, content: impl FnOnce(&mut String)) {
    let mut properties = String::new();
    content(&mut properties);
    if !properties.is_empty() {
        push_element(xml, name, |xml| xml.push_str(&properties));
    }
}

/// Write the properties of an object: those that `content` writes, and the
/// formatting of its control characters.
fn push_object_properties(
    xml: &mut String,
    name: &str,
    control: &Option<WordProperties>,
    content: impl FnOnce(&mut String),
) {
    push_properties(xml, name, |xml| {
        content(xml);
        if let Some(control) = control {
            push_element(xml, "ctrlPr", |xml| push_word_properties(xml, control));
        }
    });
}

/// Write a `w:rPr`.
fn push_word_properties(xml: &mut String, properties: &WordProperties) {
    let mut writer = Writer::new(Vec::new());
    if properties.write_to(&mut writer).is_ok() {
        xml.push_str(&String::from_utf8_lossy(&writer.into_inner()));
    }
}

/// Write an on-off property that is on.
fn push_flag(xml: &mut String, name: &str, on: bool) {
    if on {
        push_property(xml, name, "1");
    }
}

/// Write the character a property such as `m:chr` sets.
fn push_character(xml: &mut String, name: &str, character: &Option<String>) {
    if let Some(character) = character {
        push_property(xml, name, character);
    }
}

/// Write a property element with its value.
fn push_property(xml: &mut String, name: &str, val: &str) {
    xml.push_str("<m:");
    xml.push_str(name);
    xml.push_str(" m:val=\"");
    xml.push_str(&escape_xml(val));
    xml.push_str("\"/>");
}

/// Escape special XML characters.
fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_simple_math() {
        let xml = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
            <m:r><m:t>x+y</m:t></m:r>
        </m:oMath>"#;

        let zone = parse_math_zone(xml.as_bytes()).unwrap();
        assert_eq!(zone.text(), "x+y");
    }

    #[test]
    fn test_parse_fraction() {
        let xml = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
            <m:f>
                <m:num><m:r><m:t>1</m:t></m:r></m:num>
                <m:den><m:r><m:t>2</m:t></m:r></m:den>
            </m:f>
        </m:oMath>"#;

        let zone = parse_math_zone(xml.as_bytes()).unwrap();
        assert_eq!(zone.text(), "(1)/(2)");
    }

    #[test]
    fn test_parse_nested_fraction() {
        let xml = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
            <m:f>
                <m:num>
                    <m:r><m:t>a+</m:t></m:r>
                    <m:f>
                        <m:num><m:r><m:t>b</m:t></m:r></m:num>
                        <m:den><m:r><m:t>c</m:t></m:r></m:den>
                    </m:f>
                </m:num>
                <m:den><m:r><m:t>d</m:t></m:r></m:den>
            </m:f>
        </m:oMath>"#;

        let zone = parse_math_zone(xml.as_bytes()).unwrap();
        assert_eq!(zone.text(), "(a+(b)/(c))/(d)");
    }

    #[test]
    fn test_parse_radical() {
        let xml = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
            <m:rad>
                <m:deg></m:deg>
                <m:e><m:r><m:t>x</m:t></m:r></m:e>
            </m:rad>
        </m:oMath>"#;

        let zone = parse_math_zone(xml.as_bytes()).unwrap();
        assert_eq!(zone.text(), "sqrt(x)");
    }

    #[test]
    fn test_parse_subscript() {
        let xml = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
            <m:sSub>
                <m:e><m:r><m:t>x</m:t></m:r></m:e>
                <m:sub><m:r><m:t>i</m:t></m:r></m:sub>
            </m:sSub>
        </m:oMath>"#;

        let zone = parse_math_zone(xml.as_bytes()).unwrap();
        assert_eq!(zone.text(), "x_i");
    }

    #[test]
    fn test_parse_delimiter() {
        let xml = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
            <m:d>
                <m:e><m:r><m:t>a+b</m:t></m:r></m:e>
            </m:d>
        </m:oMath>"#;

        let zone = parse_math_zone(xml.as_bytes()).unwrap();
        assert_eq!(zone.text(), "(a+b)");
    }

    #[test]
    fn an_unprefixed_matrix_ends_at_its_own_end_tag() {
        let xml = "<oMath><m><mr><e><r><t>1</t></r></e></mr></m><r><t>x</t></r></oMath>";
        assert_eq!(parse_math_zone(xml.as_bytes()).unwrap().text(), "[1]x");
    }

    #[test]
    fn a_zone_reads_the_same_from_before_or_after_its_start_tag() {
        let xml =
            "<m:oMath><m:r><m:t>x</m:t></m:r></m:oMath><m:oMath><m:r><m:t>y</m:t></m:r></m:oMath>";
        assert_eq!(parse_math_zone(xml.as_bytes()).unwrap().text(), "x");
        let mut reader = Reader::from_str(xml);
        reader.read_event_into(&mut Vec::new()).unwrap();
        let zone = parse_math_zone_from_reader(&mut reader).unwrap();
        assert_eq!(zone.text(), "x");
    }

    /// The math in `body`, read straight from the text and through a raw
    /// element, as a reader of unknown elements meets it. The two agree.
    fn elements(body: &str) -> Vec<MathElement> {
        let xml = format!("<m:oMath>{body}</m:oMath>");
        let direct = parse_math_zone(xml.as_bytes()).unwrap();
        let mut reader = Reader::from_str(&xml);
        let Ok(Event::Start(start)) = reader.read_event() else {
            panic!("no zone");
        };
        let raw = ooxml_xml::RawXmlElement::from_reader(&mut reader, &start).unwrap();
        let through_raw = raw.parse_as::<MathZone>().unwrap();
        assert_eq!(format!("{direct:?}"), format!("{through_raw:?}"));
        direct.elements
    }

    /// The one object in `body`.
    fn object(body: &str) -> MathElement {
        let mut elements = elements(body);
        assert_eq!(elements.len(), 1);
        elements.remove(0)
    }

    fn delimiter(properties: &str, args: &str) -> Delimiter {
        match object(&format!("<m:d><m:dPr>{properties}</m:dPr>{args}</m:d>")) {
            MathElement::Delimiter(d) => d,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn references_in_text_are_the_characters_they_name() {
        for (markup, text) in [
            ("x&lt;y", "x<y"),
            ("a&gt;0&amp;b", "a>0&b"),
            ("&#8747;x&#x1D465;", "\u{222B}x\u{1D465}"),
            ("a&#0;&bogus;b", "ab"),
            ("<![CDATA[x<y&amp;]]>", "x<y&amp;"),
        ] {
            let run = object(&format!("<m:r><m:t>{markup}</m:t></m:r>"));
            assert_eq!(run.text(), text, "{markup}");
        }
    }

    #[test]
    fn references_in_a_value_are_the_characters_they_name() {
        let d = delimiter(
            r#"<m:begChr m:val="&lt;"/><m:sepChr m:val="&amp;"/><m:endChr m:val="&#x232A;"/>"#,
            "",
        );
        assert_eq!(d.begin_char.as_deref(), Some("<"));
        assert_eq!(d.separator_char.as_deref(), Some("&"));
        assert_eq!(d.end_char.as_deref(), Some("\u{232A}"));
        for object_xml in [
            r#"<m:nary><m:naryPr><m:chr m:val="&#8721;"/></m:naryPr></m:nary>"#,
            r#"<m:acc><m:accPr><m:chr m:val="&#8721;"/></m:accPr></m:acc>"#,
            r#"<m:groupChr><m:groupChrPr><m:chr m:val="&#8721;"/></m:groupChrPr></m:groupChr>"#,
        ] {
            assert_eq!(character(object_xml).as_deref(), Some("\u{2211}"));
        }
    }

    /// The `m:chr` of an n-ary operator, an accent or a group character.
    fn character(body: &str) -> Option<String> {
        match object(body) {
            MathElement::Nary(n) => n.operator,
            MathElement::Accent(a) => a.character,
            MathElement::GroupChar(g) => g.character,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_character_without_a_value_is_no_character() {
        // Absent leaves the default to the reader of the tree.
        let d = delimiter("", "");
        assert_eq!(
            (d.begin_char, d.separator_char, d.end_char),
            (None, None, None)
        );
        let none = Some(String::new());
        for (beg, sep, end) in [
            ("<m:begChr/>", "<m:sepChr/>", "<m:endChr/>"),
            (
                "<m:begChr></m:begChr>",
                "<m:sepChr></m:sepChr>",
                "<m:endChr></m:endChr>",
            ),
        ] {
            let d = delimiter(&format!("{beg}{sep}{end}"), "");
            assert_eq!(d.begin_char, none);
            assert_eq!(d.separator_char, none);
            assert_eq!(d.end_char, none);
        }
        for (tag, properties) in [
            ("nary", "naryPr"),
            ("acc", "accPr"),
            ("groupChr", "groupChrPr"),
        ] {
            let with = |chr: &str| {
                character(&format!(
                    "<m:{tag}><m:{properties}>{chr}</m:{properties}></m:{tag}>"
                ))
            };
            assert_eq!(with(""), None);
            assert_eq!(with("<m:chr/>"), none);
            assert_eq!(with("<m:chr></m:chr>"), none);
        }
    }

    #[test]
    fn a_property_with_an_end_tag_reads_like_an_empty_tag() {
        let d = delimiter(
            r#"<m:sepChr m:val=";"></m:sepChr><m:endChr m:val="]"/>"#,
            "",
        );
        assert_eq!(d.separator_char.as_deref(), Some(";"));
        assert_eq!(d.end_char.as_deref(), Some("]"));
    }

    #[test]
    fn an_empty_argument_keeps_its_place() {
        let d = delimiter("", "<m:e><m:r><m:t>a</m:t></m:r></m:e><m:e/><m:e></m:e>");
        let args: Vec<String> = d.elements.iter().map(MathZone::text).collect();
        assert_eq!(args, ["a", "", ""]);

        let matrix = object("<m:m><m:mr><m:e/><m:e><m:r><m:t>b</m:t></m:r></m:e></m:mr></m:m>");
        assert_eq!(matrix.text(), "[, b]");

        let array = object("<m:eqArr><m:e/><m:e><m:r><m:t>b</m:t></m:r></m:e></m:eqArr>");
        assert_eq!(array.text(), "\nb");
    }

    #[test]
    fn defaults_are_the_ones_the_format_names() {
        let args = "<m:e><m:r><m:t>a</m:t></m:r></m:e><m:e><m:r><m:t>b</m:t></m:r></m:e>";
        assert_eq!(
            MathElement::Delimiter(delimiter("", args)).text(),
            "(a\u{2502}b)"
        );
        assert_eq!(object("<m:nary><m:e/></m:nary>").text(), "\u{222B}[,]()");
    }

    fn runs(body: &str) -> Vec<(String, Option<MathRunProperties>)> {
        elements(body)
            .into_iter()
            .map(|e| match e {
                MathElement::Run(run) => (run.text, run.properties),
                MathElement::Break => ("BREAK".to_string(), None),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn a_run_keeps_its_properties() {
        let properties = |xml: &str| {
            let run = format!("<m:r><m:rPr>{xml}</m:rPr><m:t>x</m:t></m:r>");
            runs(&run).remove(0).1.unwrap_or_default()
        };
        for (val, style) in [
            ("p", MathStyle::Plain),
            ("b", MathStyle::Bold),
            ("i", MathStyle::Italic),
            ("bi", MathStyle::BoldItalic),
        ] {
            assert_eq!(
                properties(&format!(r#"<m:sty m:val="{val}"/>"#)).style,
                Some(style)
            );
        }
        for (val, script) in [
            ("roman", MathScript::Roman),
            ("script", MathScript::Script),
            ("fraktur", MathScript::Fraktur),
            ("double-struck", MathScript::DoubleStruck),
            ("sans-serif", MathScript::SansSerif),
            ("monospace", MathScript::Monospace),
        ] {
            assert_eq!(
                properties(&format!(r#"<m:scr m:val="{val}"/>"#)).script,
                Some(script)
            );
        }
        // Present without a value, and with a value the format does not have.
        assert_eq!(properties("<m:sty/>").style, Some(MathStyle::Italic));
        assert_eq!(properties("<m:scr/>").script, Some(MathScript::Roman));
        assert_eq!(
            properties(r#"<m:sty m:val="x"/><m:scr m:val="x"/>"#).style,
            None
        );
        for (xml, on) in [
            ("", false),
            ("<m:nor/><m:lit/>", true),
            (r#"<m:nor m:val="on"/><m:lit m:val="1"/>"#, true),
            (r#"<m:nor m:val="off"/><m:lit m:val="0"/>"#, false),
        ] {
            assert_eq!(
                (properties(xml).normal, properties(xml).literal),
                (on, on),
                "{xml}"
            );
        }
    }

    #[test]
    fn a_word_run_property_is_not_a_math_one() {
        let run = runs("<m:r><w:rPr><w:b/><w:sty/><w:nor/></w:rPr><m:t>x</m:t></m:r>");
        assert!(run[0].1.is_none());
    }

    #[test]
    fn a_math_run_holds_word_text_and_breaks() {
        let texts = |xml: &str| -> Vec<String> { runs(xml).into_iter().map(|r| r.0).collect() };
        assert_eq!(texts("<m:r><w:t>a&lt;</w:t><m:t>b</m:t></m:r>"), ["a<b"]);
        assert_eq!(texts("<m:r><w:br/></m:r>"), ["BREAK"]);
        let run =
            r#"<m:r><m:rPr><m:sty m:val="p"/></m:rPr><m:t>a</m:t><w:br></w:br><m:t>b</m:t></m:r>"#;
        assert_eq!(texts(run), ["a", "BREAK", "b"]);
        // Both halves are the same run.
        for half in [0, 2] {
            let properties = runs(run).swap_remove(half).1;
            assert_eq!(properties.unwrap().style, Some(MathStyle::Plain));
        }
    }

    #[test]
    fn every_object_gives_its_arguments_in_order() {
        let arg =
            |tag: &str, text: &str| format!("<m:{tag}><m:r><m:t>{text}</m:t></m:r></m:{tag}>");
        for (object_tag, tags) in [
            ("f", &["num", "den"][..]),
            ("rad", &["deg", "e"]),
            ("nary", &["sub", "sup", "e"]),
            ("sSub", &["e", "sub"]),
            ("sSup", &["e", "sup"]),
            ("sSubSup", &["e", "sub", "sup"]),
            ("sPre", &["sub", "sup", "e"]),
            ("d", &["e", "e", "e"]),
            ("func", &["fName", "e"]),
            ("acc", &["e"]),
            ("bar", &["e"]),
            ("box", &["e"]),
            ("borderBox", &["e"]),
            ("eqArr", &["e", "e"]),
            ("limLow", &["e", "lim"]),
            ("limUpp", &["e", "lim"]),
            ("groupChr", &["e"]),
            ("phant", &["e"]),
        ] {
            let names: Vec<String> = (0..tags.len()).map(|i| i.to_string()).collect();
            let args: String = tags.iter().zip(&names).map(|(t, n)| arg(t, n)).collect();
            let object = object(&format!("<m:{object_tag}>{args}</m:{object_tag}>"));
            let read: Vec<String> = object.arguments().iter().map(|z| z.text()).collect();
            assert_eq!(read, names, "{object_tag}");
        }
        let row = format!("<m:mr>{}{}</m:mr>", arg("e", "1"), arg("e", "2"));
        let matrix = object(&format!("<m:m>{row}{row}</m:m>"));
        let read: Vec<String> = matrix.arguments().iter().map(|z| z.text()).collect();
        assert_eq!(read, ["1", "2", "1", "2"]);
        assert!(object("<m:r><m:t>x</m:t></m:r>").arguments().is_empty());
    }

    /// A `w:rPr` of three properties.
    const WORD: &str =
        r#"<w:rPr><w:rFonts w:ascii="Arial"/><w:color w:val="FF0000"/><w:sz w:val="28"/></w:rPr>"#;

    /// The names and values of what a `w:rPr` holds.
    fn values(properties: &WordProperties) -> Vec<(String, String)> {
        assert_eq!(properties.name, "w:rPr");
        let elements = properties.children.iter().filter_map(|node| match node {
            ooxml_xml::RawXmlNode::Element(e) => Some(e),
            _ => None,
        });
        elements
            .map(|e| (e.name.clone(), e.attributes[0].1.clone()))
            .collect()
    }

    fn word() -> Vec<(String, String)> {
        [("w:rFonts", "Arial"), ("w:color", "FF0000"), ("w:sz", "28")]
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .to_vec()
    }

    #[test]
    fn a_run_keeps_its_word_formatting() {
        let word_properties = |body: &str| -> Vec<Option<WordProperties>> {
            let run = |e| match e {
                MathElement::Run(run) => Some(run.word_properties),
                _ => None,
            };
            elements(body).into_iter().filter_map(run).collect()
        };
        let run = |rpr: &str| format!("<m:r><m:rPr><m:nor/></m:rPr>{rpr}<m:t>x</m:t></m:r>");
        let read = word_properties(&run(WORD)).remove(0);
        assert_eq!(values(&read.unwrap()), word());
        assert_eq!(word_properties(&run("")), [None]);
        let empty = word_properties(&run("<w:rPr/>")).remove(0);
        assert_eq!(values(&empty.unwrap()), []);
        // What it was before a change is inside the element, and not the run's.
        let changed = format!(
            "<w:rPr><w:b w:val=\"0\"/><w:rPrChange w:id=\"1\">{WORD}</w:rPrChange></w:rPr>"
        );
        let read = word_properties(&run(&changed)).remove(0).unwrap();
        assert_eq!(values(&read)[0], ("w:b".to_string(), "0".to_string()));
        assert_eq!(runs(&run(&changed))[0].0, "x");
        // The parts of a run that breaks share it.
        let broken = format!("<m:r>{WORD}<m:t>a</m:t><w:br/><m:t>b</m:t></m:r>");
        let read = word_properties(&broken);
        let (Some(a), Some(b)) = (&read[0], &read[1]) else {
            panic!("{read:?}");
        };
        assert!(Arc::ptr_eq(a, b));
    }

    #[test]
    fn every_object_keeps_the_formatting_of_its_control_characters() {
        let run = "<m:r><w:rPr><w:b/></w:rPr><m:t>x</m:t></m:r>";
        for (tag, properties, arg) in [
            ("acc", "accPr", "e"),
            ("bar", "barPr", "e"),
            ("box", "boxPr", "e"),
            ("borderBox", "borderBoxPr", "e"),
            ("d", "dPr", "e"),
            ("eqArr", "eqArrPr", "e"),
            ("f", "fPr", "num"),
            ("func", "funcPr", "fName"),
            ("groupChr", "groupChrPr", "e"),
            ("limLow", "limLowPr", "e"),
            ("limUpp", "limUppPr", "e"),
            ("m", "mPr", "mr"),
            ("nary", "naryPr", "sub"),
            ("phant", "phantPr", "e"),
            ("rad", "radPr", "deg"),
            ("sPre", "sPrePr", "sub"),
            ("sSub", "sSubPr", "e"),
            ("sSubSup", "sSubSupPr", "e"),
            ("sSup", "sSupPr", "e"),
        ] {
            let xml = |control: &str| {
                format!(
                    "<m:{tag}><m:{properties}><m:ctrlPr>{control}</m:ctrlPr></m:{properties}>\
                     <m:{arg}>{run}<m:ctrlPr><w:rPr><w:i/></w:rPr></m:ctrlPr></m:{arg}></m:{tag}>"
                )
            };
            let read = object(&xml(WORD));
            assert_eq!(values(read.control().unwrap()), word(), "{tag}");
            // Neither its content's nor an argument's is the object's.
            assert_eq!(object(&xml("")).control(), None, "{tag}");
            // Formatting whose insertion is tracked.
            let inserted = object(&xml(&format!("<w:ins w:id=\"1\">{WORD}</w:ins>")));
            assert_eq!(values(inserted.control().unwrap()), word(), "{tag}");
        }
        assert_eq!(object(run).control(), None);
    }

    /// A raw element may nest only so deep, so one in a run may be refused, and
    /// the math with it.
    #[test]
    fn word_formatting_nested_without_end_is_an_error() {
        let deep = format!("<m:oMath><m:r><w:rPr>{}", "<w:x>".repeat(100_000));
        let zone = parse_math_zone(deep.as_bytes());
        assert!(matches!(zone, Err(Error::Invalid(_))));
        // So is one that never ends.
        let cut = format!("<m:oMath><m:r>{}", &WORD[..WORD.len() - 8]);
        assert!(parse_math_zone(cut.as_bytes()).is_err());
    }

    /// `body` is written back as it was read.
    fn round_trips(body: &str) {
        let zone = MathZone {
            elements: elements(body),
        };
        assert_eq!(
            serialize_math_zone(&zone),
            format!("<m:oMath>{body}</m:oMath>")
        );
    }

    #[test]
    fn a_run_is_written_as_it_was_read() {
        round_trips(concat!(
            r#"<m:r><m:rPr><m:lit m:val="1"/><m:nor m:val="1"/></m:rPr><m:t>a&lt;b</m:t></m:r>"#,
            r#"<m:r><w:br/></m:r>"#,
            r#"<m:r><m:rPr><m:scr m:val="fraktur"/><m:sty m:val="b"/></m:rPr><m:t>F</m:t></m:r>"#,
            r#"<m:r><m:rPr><m:brk m:alnAt="3"/><m:aln m:val="1"/></m:rPr><m:t>=</m:t></m:r>"#,
            r#"<m:r><m:rPr><m:brk/></m:rPr><m:t>=</m:t></m:r>"#,
            r#"<m:r><m:rPr><m:nor m:val="1"/></m:rPr><w:rPr><w:rFonts w:ascii="A&amp;B"/><w:b/>"#,
            r#"</w:rPr><m:t>x</m:t></m:r>"#,
        ));
    }

    #[test]
    fn a_fraction_keeps_its_type() {
        let fraction_type = |xml: &str| match object(&format!("<m:f><m:fPr>{xml}</m:fPr></m:f>")) {
            MathElement::Fraction(f) => f.fraction_type,
            other => panic!("{other:?}"),
        };
        for (xml, expected) in [
            ("", None),
            ("<m:type/>", Some(FractionType::Bar)),
            (r#"<m:type m:val="bar"/>"#, Some(FractionType::Bar)),
            (r#"<m:type m:val="skw"/>"#, Some(FractionType::Skewed)),
            (r#"<m:type m:val="lin"/>"#, Some(FractionType::Linear)),
            (r#"<m:type m:val="noBar"/>"#, Some(FractionType::NoBar)),
            (r#"<m:type m:val="x"/>"#, None),
        ] {
            assert_eq!(fraction_type(xml), expected, "{xml}");
        }
    }

    #[test]
    fn an_nary_operator_keeps_its_properties() {
        let nary = |xml: &str| match object(&format!("<m:nary><m:naryPr>{xml}</m:naryPr></m:nary>"))
        {
            MathElement::Nary(n) => n,
            other => panic!("{other:?}"),
        };
        for (xml, expected) in [
            ("", None),
            ("<m:limLoc/>", Some(LimitLocation::UnderOver)),
            (
                r#"<m:limLoc m:val="undOvr"/>"#,
                Some(LimitLocation::UnderOver),
            ),
            (r#"<m:limLoc m:val="subSup"/>"#, Some(LimitLocation::SubSup)),
        ] {
            assert_eq!(nary(xml).limit_location, expected, "{xml}");
        }
        for (xml, on) in [
            ("", false),
            ("<m:grow/><m:subHide/><m:supHide/>", true),
            (
                r#"<m:grow m:val="on"/><m:subHide m:val="1"/><m:supHide m:val="true"/>"#,
                true,
            ),
            (
                r#"<m:grow m:val="off"/><m:subHide m:val="0"/><m:supHide m:val="false"/>"#,
                false,
            ),
        ] {
            let n = nary(xml);
            assert_eq!((n.grow, n.hide_sub, n.hide_sup), (on, on, on), "{xml}");
        }
    }

    /// The value forms of an on-off property, and whether each is on.
    const FLAGS: [(&str, bool); 6] = [
        ("/", true),
        (r#" m:val="1"/"#, true),
        (r#" m:val="on"/"#, true),
        (r#" m:val="0"/"#, false),
        (r#" m:val="false"/"#, false),
        (r#" m:val="off"/"#, false),
    ];

    /// Every property of `names`, where `read` finds each alone on, is on or
    /// off as its value says and nothing else is with it.
    fn reads_flags(names: &[&str], read: impl Fn(&str) -> Vec<bool>) {
        let absent = read("");
        assert_eq!(absent.len(), names.len());
        for (i, name) in names.iter().enumerate() {
            for (form, on) in FLAGS {
                let mut expected = absent.clone();
                expected[i] = on;
                let xml = format!("<m:{name}{form}>");
                assert_eq!(read(&xml), expected, "{xml}");
            }
        }
    }

    #[test]
    fn a_radical_hides_its_degree() {
        reads_flags(&["degHide"], |xml| {
            let xml = format!("<m:rad><m:radPr>{xml}</m:radPr><m:deg/><m:e/></m:rad>");
            match object(&xml) {
                MathElement::Radical(r) => vec![r.hide_degree],
                other => panic!("{other:?}"),
            }
        });
    }

    /// §22.1.2.8 puts a bar without `m:barPr` above, and §22.1.2.84 one whose
    /// `m:pos` is absent or has no value below.
    #[test]
    fn a_bar_stands_above_or_below() {
        use VerticalPosition::{Bottom, Top};
        for (xml, expected) in [
            ("", Top),
            ("<m:barPr/>", Bottom),
            ("<m:barPr><m:pos/></m:barPr>", Bottom),
            (r#"<m:barPr><m:pos m:val="top"/></m:barPr>"#, Top),
            (r#"<m:barPr><m:pos m:val="bot"/></m:barPr>"#, Bottom),
        ] {
            let xml = format!("<m:bar>{xml}<m:e/></m:bar>");
            match object(&xml) {
                MathElement::Bar(b) => assert_eq!(b.position, expected, "{xml}"),
                other => panic!("{other:?}"),
            }
        }
    }

    /// The character is below its base (§22.1.2.42) and the base's top on the
    /// baseline unless the file says otherwise; `m:vertJc` without a value is
    /// `bot` (§22.1.2.119).
    #[test]
    fn a_group_character_stands_where_its_properties_say() {
        use VerticalPosition::{Bottom, Top};
        for (xml, expected) in [
            ("", (Bottom, Top)),
            ("<m:pos/><m:vertJc/>", (Bottom, Bottom)),
            (
                r#"<m:pos m:val="top"/><m:vertJc m:val="bot"/>"#,
                (Top, Bottom),
            ),
            (
                r#"<m:pos m:val="bot"/><m:vertJc m:val="top"/>"#,
                (Bottom, Top),
            ),
            (r#"<m:pos m:val="top"/>"#, (Top, Top)),
        ] {
            let xml = format!("<m:groupChr><m:groupChrPr>{xml}</m:groupChrPr><m:e/></m:groupChr>");
            match object(&xml) {
                MathElement::GroupChar(g) => {
                    assert_eq!((g.position, g.baseline), expected, "{xml}");
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_border_box_keeps_its_edges_and_strikes() {
        let names = [
            "hideTop",
            "hideBot",
            "hideLeft",
            "hideRight",
            "strikeH",
            "strikeV",
            "strikeBLTR",
            "strikeTLBR",
        ];
        reads_flags(&names, |xml| {
            let xml =
                format!("<m:borderBox><m:borderBoxPr>{xml}</m:borderBoxPr><m:e/></m:borderBox>");
            match object(&xml) {
                MathElement::BorderBox(b) => vec![
                    b.hide_top,
                    b.hide_bottom,
                    b.hide_left,
                    b.hide_right,
                    b.strike_horizontal,
                    b.strike_vertical,
                    b.strike_rising,
                    b.strike_falling,
                ],
                other => panic!("{other:?}"),
            }
        });
    }

    /// What it holds is shown unless the file says otherwise (§22.1.2.96).
    #[test]
    fn a_phantom_keeps_its_properties() {
        let names = ["show", "zeroWid", "zeroAsc", "zeroDesc", "transp"];
        let read = |xml: &str| match object(&format!("<m:phant>{xml}<m:e/></m:phant>")) {
            MathElement::Phantom(p) => vec![
                p.show,
                p.zero_width,
                p.zero_ascent,
                p.zero_descent,
                p.transparent,
            ],
            other => panic!("{other:?}"),
        };
        reads_flags(&names, |xml| read(&format!("<m:phantPr>{xml}</m:phantPr>")));
        assert_eq!(read(""), [true, false, false, false, false]);
    }

    /// Brackets grow unless the file says otherwise, unlike an n-ary operator
    /// (§22.1.2.43), and are centred (§22.1.2.97).
    #[test]
    fn a_delimiter_keeps_its_growth_and_shape() {
        reads_flags(&["grow"], |xml| vec![delimiter(xml, "").grow]);
        assert!(delimiter("", "").grow);
        for (xml, expected) in [
            ("", DelimiterShape::Centered),
            ("<m:shp/>", DelimiterShape::Centered),
            (r#"<m:shp m:val="centered"/>"#, DelimiterShape::Centered),
            (r#"<m:shp m:val="match"/>"#, DelimiterShape::Match),
            (r#"<m:shp m:val="x"/>"#, DelimiterShape::Centered),
        ] {
            assert_eq!(delimiter(xml, "").shape, expected, "{xml}");
        }
        assert!(matches!(object("<m:d/>"), MathElement::Delimiter(d) if d.grow));
    }

    fn math_box(properties: &str) -> BoxProperties {
        match object(&format!(
            "<m:box><m:boxPr>{properties}</m:boxPr><m:e/></m:box>"
        )) {
            MathElement::Box(b) => b.properties,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_box_keeps_its_properties() {
        assert_eq!(math_box(""), BoxProperties::default());
        reads_flags(&["opEmu", "diff", "aln"], |xml| {
            let p = math_box(xml);
            vec![p.operator, p.differential, p.align_point]
        });
        // The format gives two answers for one that says nothing.
        assert_eq!(math_box("").no_break, None);
        for (form, on) in FLAGS {
            let xml = format!("<m:noBreak{form}>");
            assert_eq!(math_box(&xml).no_break, Some(on), "{xml}");
        }
    }

    /// `m:alnAt` counts the operators of the previous line from 1, and an
    /// `m:brk` without it breaks the line all the same (§22.1.2.15).
    #[test]
    fn a_box_and_a_run_break_the_line_before_them() {
        let run = |xml: &str| {
            let xml = format!("<m:r><m:rPr>{xml}</m:rPr><m:t>x</m:t></m:r>");
            runs(&xml).remove(0).1.unwrap_or_default().manual_break
        };
        let at = |align_at| Some(ManualBreak { align_at });
        for (xml, expected) in [
            ("", None),
            ("<m:brk/>", at(None)),
            ("<m:brk></m:brk>", at(None)),
            (r#"<m:brk m:alnAt="1"/>"#, at(Some(1))),
            (r#"<m:brk alnAt="255"/>"#, at(Some(255))),
            (r#"<m:brk m:alnAt="0"/>"#, at(None)),
            (r#"<m:brk m:alnAt="256"/>"#, at(None)),
            (r#"<m:brk m:alnAt="x"/>"#, at(None)),
        ] {
            assert_eq!(math_box(xml).manual_break, expected, "{xml}");
            assert_eq!(run(xml), expected, "{xml}");
        }
    }

    #[test]
    fn a_run_is_an_alignment_point() {
        reads_flags(&["aln"], |xml| {
            let xml = format!("<m:r><m:rPr>{xml}</m:rPr><m:t>x</m:t></m:r>");
            vec![runs(&xml).remove(0).1.unwrap_or_default().align_point]
        });
    }

    fn array(properties: &str) -> ArrayProperties {
        let xml = format!("<m:eqArr><m:eqArrPr>{properties}</m:eqArrPr><m:e/></m:eqArr>");
        match object(&xml) {
            MathElement::EquationArray(a) => a.properties,
            other => panic!("{other:?}"),
        }
    }

    fn matrix(properties: &str) -> MatrixProperties {
        let xml = format!("<m:m><m:mPr>{properties}</m:mPr><m:mr><m:e/></m:mr></m:m>");
        match object(&xml) {
            MathElement::Matrix(m) => m.properties,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_array_keeps_its_properties_and_marks() {
        assert_eq!(array(""), ArrayProperties::default());
        assert_eq!(
            array(
                r#"<m:baseJc m:val="top"/><m:maxDist/><m:objDist m:val="1"/>
                   <m:rSpRule m:val="4"/><m:rSp m:val="3"/>"#
            ),
            ArrayProperties {
                base_align: BaseAlign::Top,
                max_distribution: true,
                object_distribution: true,
                row_spacing: Spacing {
                    rule: SpacingRule::Multiple,
                    value: 3
                },
            }
        );
        for val in ["bottom", "bot"] {
            let xml = format!(r#"<m:baseJc m:val="{val}"/>"#);
            assert_eq!(array(&xml).base_align, BaseAlign::Bottom);
        }
        let row = object("<m:eqArr><m:e><m:r><m:t>a&amp;=b</m:t></m:r></m:e></m:eqArr>");
        assert_eq!(row.text(), "a&=b");
    }

    #[test]
    fn a_spacing_value_out_of_range_is_the_default() {
        for (rule, expected) in [
            ("0", SpacingRule::Single),
            ("1", SpacingRule::OneAndHalf),
            ("2", SpacingRule::Double),
            ("3", SpacingRule::Exactly),
            ("4", SpacingRule::Multiple),
            ("5", SpacingRule::Single),
            ("-1", SpacingRule::Single),
            ("99999999999", SpacingRule::Single),
        ] {
            let xml = format!(r#"<m:rSpRule m:val="{rule}"/>"#);
            assert_eq!(array(&xml).row_spacing.rule, expected, "{rule}");
        }
        for (value, expected) in [("720", 720), ("-20", 0), ("99999999999", 0), ("1.5", 0)] {
            let xml = format!(r#"<m:rSp m:val="{value}"/>"#);
            assert_eq!(array(&xml).row_spacing.value, expected, "{value}");
        }
    }

    #[test]
    fn a_matrix_keeps_its_properties() {
        assert_eq!(matrix(""), MatrixProperties::default());
        assert_eq!(
            matrix(
                r#"<m:baseJc m:val="bot"/><m:plcHide/><m:rSpRule m:val="2"/><m:cGpRule m:val="3"/>
                   <m:rSp m:val="0"/><m:cSp m:val="1440"/><m:cGp m:val="240"/>
                   <m:mcs>
                     <m:mc><m:mcPr><m:count m:val="2"/><m:mcJc m:val="left"/></m:mcPr></m:mc>
                     <m:mc/>
                     <m:mc><m:mcPr><m:mcJc m:val="right"/></m:mcPr></m:mc>
                   </m:mcs>"#
            ),
            MatrixProperties {
                base_align: BaseAlign::Bottom,
                hide_placeholders: true,
                row_spacing: Spacing {
                    rule: SpacingRule::Double,
                    value: 0
                },
                column_gap: Spacing {
                    rule: SpacingRule::Exactly,
                    value: 240
                },
                min_column_width: 1440,
                columns: vec![
                    MatrixColumns {
                        count: 2,
                        align: ColumnAlign::Left
                    },
                    MatrixColumns {
                        count: 1,
                        align: ColumnAlign::Center
                    },
                    MatrixColumns {
                        count: 1,
                        align: ColumnAlign::Right
                    },
                ],
            }
        );
        // `m:count` is 1 to 255, whatever the file says.
        for (val, count) in [("0", 1), ("255", 255), ("4000000000", 255), ("x", 1)] {
            let xml =
                format!(r#"<m:mcs><m:mc><m:mcPr><m:count m:val="{val}"/></m:mcPr></m:mc></m:mcs>"#);
            assert_eq!(matrix(&xml).columns[0].count, count, "{val}");
        }
        // A column property outside every column has nothing to apply to.
        assert_eq!(
            matrix(r#"<m:count m:val="9"/><m:mcJc/>"#),
            MatrixProperties::default()
        );
    }

    #[test]
    fn an_object_is_written_as_it_was_read() {
        round_trips(concat!(
            r#"<m:f><m:fPr><m:type m:val="lin"/></m:fPr><m:num></m:num><m:den></m:den></m:f>"#,
            r#"<m:nary><m:naryPr><m:chr m:val=""/><m:limLoc m:val="subSup"/><m:grow m:val="1"/>"#,
            r#"<m:subHide m:val="1"/><m:supHide m:val="1"/></m:naryPr>"#,
            r#"<m:sub></m:sub><m:sup></m:sup><m:e></m:e></m:nary>"#,
            r#"<m:d><m:dPr><m:begChr m:val="&lt;"/><m:sepChr m:val=";"/><m:endChr m:val=""/></m:dPr>"#,
            r#"<m:e></m:e><m:e></m:e></m:d>"#,
            r#"<m:eqArr><m:eqArrPr><m:baseJc m:val="top"/><m:maxDist m:val="1"/>"#,
            r#"<m:objDist m:val="1"/><m:rSpRule m:val="3"/><m:rSp m:val="720"/></m:eqArrPr>"#,
            r#"<m:e><m:r><m:t>a&amp;=b</m:t></m:r></m:e></m:eqArr>"#,
            r#"<m:m><m:mPr><m:baseJc m:val="bottom"/><m:plcHide m:val="1"/><m:rSpRule m:val="1"/>"#,
            r#"<m:cGpRule m:val="4"/><m:rSp m:val="0"/><m:cSp m:val="120"/><m:cGp m:val="6"/>"#,
            r#"<m:mcs><m:mc><m:mcPr><m:count m:val="2"/><m:mcJc m:val="right"/></m:mcPr></m:mc>"#,
            r#"</m:mcs></m:mPr><m:mr><m:e></m:e></m:mr></m:m>"#,
        ));
        round_trips(concat!(
            r#"<m:rad><m:radPr><m:degHide m:val="1"/></m:radPr><m:deg></m:deg><m:e></m:e></m:rad>"#,
            r#"<m:bar><m:e></m:e></m:bar>"#,
            r#"<m:bar><m:barPr><m:pos m:val="bot"/></m:barPr><m:e></m:e></m:bar>"#,
            r#"<m:groupChr><m:groupChrPr><m:chr m:val="x"/><m:pos m:val="top"/>"#,
            r#"<m:vertJc m:val="bot"/></m:groupChrPr><m:e></m:e></m:groupChr>"#,
            r#"<m:groupChr><m:e></m:e></m:groupChr>"#,
            r#"<m:borderBox><m:borderBoxPr><m:hideTop m:val="1"/><m:hideBot m:val="1"/>"#,
            r#"<m:hideLeft m:val="1"/><m:hideRight m:val="1"/><m:strikeH m:val="1"/>"#,
            r#"<m:strikeV m:val="1"/><m:strikeBLTR m:val="1"/><m:strikeTLBR m:val="1"/>"#,
            r#"</m:borderBoxPr><m:e></m:e></m:borderBox>"#,
            r#"<m:phant><m:phantPr><m:show m:val="0"/><m:zeroWid m:val="1"/>"#,
            r#"<m:zeroAsc m:val="1"/><m:zeroDesc m:val="1"/><m:transp m:val="1"/></m:phantPr>"#,
            r#"<m:e></m:e></m:phant>"#,
            r#"<m:phant><m:e></m:e></m:phant>"#,
            r#"<m:d><m:dPr><m:grow m:val="0"/><m:shp m:val="match"/></m:dPr></m:d>"#,
            r#"<m:box><m:boxPr><m:opEmu m:val="1"/><m:noBreak m:val="0"/><m:diff m:val="1"/>"#,
            r#"<m:brk m:alnAt="2"/><m:aln m:val="1"/></m:boxPr><m:e></m:e></m:box>"#,
            r#"<m:box><m:e></m:e></m:box>"#,
        ));
        round_trips(concat!(
            r#"<m:f><m:fPr><m:ctrlPr><w:rPr><w:i/></w:rPr></m:ctrlPr></m:fPr>"#,
            r#"<m:num></m:num><m:den></m:den></m:f>"#,
            r#"<m:func><m:funcPr><m:ctrlPr><w:rPr/></m:ctrlPr></m:funcPr>"#,
            r#"<m:fName></m:fName><m:e></m:e></m:func>"#,
            r#"<m:bar><m:barPr><m:pos m:val="top"/><m:ctrlPr><w:rPr/></m:ctrlPr></m:barPr>"#,
            r#"<m:e></m:e></m:bar>"#,
        ));
        for (tag, args) in [
            ("acc", "<m:e></m:e>"),
            ("borderBox", "<m:e></m:e>"),
            ("box", "<m:e></m:e>"),
            ("d", "<m:e></m:e>"),
            ("eqArr", "<m:e></m:e>"),
            ("groupChr", "<m:e></m:e>"),
            ("limLow", "<m:e></m:e><m:lim></m:lim>"),
            ("limUpp", "<m:e></m:e><m:lim></m:lim>"),
            ("m", "<m:mr><m:e></m:e></m:mr>"),
            ("nary", "<m:sub></m:sub><m:sup></m:sup><m:e></m:e>"),
            ("phant", "<m:e></m:e>"),
            ("rad", "<m:deg></m:deg><m:e></m:e>"),
            ("sPre", "<m:sub></m:sub><m:sup></m:sup><m:e></m:e>"),
            ("sSub", "<m:e></m:e><m:sub></m:sub>"),
            ("sSubSup", "<m:e></m:e><m:sub></m:sub><m:sup></m:sup>"),
            ("sSup", "<m:e></m:e><m:sup></m:sup>"),
        ] {
            let control = "<m:ctrlPr><w:rPr><w:i/></w:rPr></m:ctrlPr>";
            round_trips(&format!(
                "<m:{tag}><m:{tag}Pr>{control}</m:{tag}Pr>{args}</m:{tag}>"
            ));
        }
    }

    #[test]
    fn math_nested_past_the_limit_is_an_error() {
        let nested = |depth: usize| {
            format!(
                "<m:oMath>{}{}</m:oMath>",
                "<m:d><m:e>".repeat(depth),
                "</m:e></m:d>".repeat(depth)
            )
        };
        assert!(parse_math_zone(nested(MAX_DEPTH).as_bytes()).is_ok());
        for depth in [MAX_DEPTH + 1, 1_000_000] {
            let zone = parse_math_zone(nested(depth).as_bytes());
            assert!(matches!(zone, Err(Error::Invalid(_))), "{depth}");
        }
        // Elements that are no math only wrap what they hold.
        let wrapped = "<w:ins>".repeat(100_000) + "<m:r><m:t>x</m:t></m:r>";
        let zone = parse_math_zone(format!("<m:oMath>{wrapped}").as_bytes());
        assert_eq!(zone.unwrap().text(), "x");
    }

    #[test]
    fn test_parse_real_world_formula() {
        // Real formula from NapierOne corpus: ((30 + (90/2)) / 900) * 100 = 8%
        // Simplified version without WML formatting elements
        let xml = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
            <m:r><m:t>       </m:t></m:r>
            <m:d>
                <m:e>
                    <m:f>
                        <m:num>
                            <m:r><m:t>30+</m:t></m:r>
                            <m:d>
                                <m:e>
                                    <m:f>
                                        <m:num><m:r><m:t>90</m:t></m:r></m:num>
                                        <m:den><m:r><m:t>2</m:t></m:r></m:den>
                                    </m:f>
                                </m:e>
                            </m:d>
                        </m:num>
                        <m:den><m:r><m:t>900</m:t></m:r></m:den>
                    </m:f>
                </m:e>
            </m:d>
            <m:r><m:t>*100=8%</m:t></m:r>
        </m:oMath>"#;

        let zone = parse_math_zone(xml.as_bytes()).unwrap();
        let text = zone.text();
        // Verify key parts are present
        assert!(text.contains("30+"));
        assert!(text.contains("90"));
        assert!(text.contains("900"));
        assert!(text.contains("*100=8%"));
    }
}
