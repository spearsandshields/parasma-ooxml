//! The encodings of XML parts. Everything that reads one takes UTF-8.

/// What windows-1252 has at 0x80 to 0x9F. The five bytes that it does not
/// define are the control characters of ISO-8859-1.
#[rustfmt::skip]
const WINDOWS_1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
];

/// The bytes of a part, in UTF-8 if it is XML in UTF-16, which ECMA-376 Part 2
/// allows too, or in the ISO-8859-1 or windows-1252 that its XML declaration
/// names (XML 1.0 section 4.3.3), which some programs write. Any other part comes
/// back as it is. The declaration stays as it is written.
///
/// Text that is UTF-8 is read as that, whatever its declaration names: it is
/// hardly ever anything else by chance. As browsers do, ISO-8859-1 is read as
/// windows-1252, which has characters where the other has controls.
pub fn xml_in_utf8(part: Vec<u8>) -> Vec<u8> {
    let unit: fn([u8; 2]) -> u16 = match part[..] {
        [0xFF, 0xFE, b'<', 0, ..] | [b'<', 0, b'?', 0, ..] => u16::from_le_bytes,
        [0xFE, 0xFF, 0, b'<', ..] | [0, b'<', 0, b'?', ..] => u16::from_be_bytes,
        _ if is_latin(&part) && std::str::from_utf8(&part).is_err() => {
            let text = part.iter().map(|&byte| match byte {
                0x80..=0x9F => WINDOWS_1252[usize::from(byte - 0x80)],
                _ => char::from(byte),
            });
            return text.collect::<String>().into_bytes();
        }
        _ => return part,
    };
    let units = part.chunks_exact(2).map(|pair| unit([pair[0], pair[1]]));
    let text = char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER));
    let text: String = text.collect();
    text.trim_start_matches('\u{FEFF}').as_bytes().to_vec()
}

/// Whether the XML declaration of `part` names ISO-8859-1 or windows-1252.
fn is_latin(part: &[u8]) -> bool {
    let Some(declaration) = part.strip_prefix(b"<?xml") else {
        return false;
    };
    let declaration = declaration.split(|&byte| byte == b'>').next();
    let declaration = String::from_utf8_lossy(declaration.unwrap_or_default());
    let encoding = declaration.split_once("encoding").and_then(|(_, rest)| {
        let value = rest.trim_start().strip_prefix('=')?.trim_start();
        value.split(['"', '\'']).nth(1)
    });
    encoding.is_some_and(|name| {
        ["iso-8859-1", "windows-1252"]
            .iter()
            .any(|latin| name.eq_ignore_ascii_case(latin))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><a b=\"é\">Größe € 語 😀</a>";

    fn read(part: &[u8]) -> String {
        String::from_utf8(xml_in_utf8(part.to_vec())).unwrap()
    }

    #[test]
    fn utf_16_is_read_in_both_byte_orders_with_and_without_a_mark() {
        for mark in ["\u{FEFF}", ""] {
            let units: Vec<u16> = format!("{mark}{TEXT}").encode_utf16().collect();
            let little: Vec<u8> = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
            let big: Vec<u8> = units.iter().flat_map(|unit| unit.to_be_bytes()).collect();
            assert_eq!(read(&little), TEXT);
            assert_eq!(read(&big), TEXT);
            // One byte too many, and half of a pair.
            assert_eq!(read(&[&little[..], b"x"].concat()), TEXT);
            assert_eq!(
                read(&[&little[..], &[0, 0xD8]].concat()),
                format!("{TEXT}\u{FFFD}")
            );
        }
    }

    #[test]
    fn the_declared_latin_encodings_are_read() {
        for head in [
            r#"<?xml version="1.0" encoding="ISO-8859-1"?>"#,
            r#"<?xml version="1.0" encoding="windows-1252" standalone="yes"?>"#,
            "<?xml version = '1.0'  encoding = 'iso-8859-1' ?>",
        ] {
            let part = [head.as_bytes(), b"<a>S\xE9rie N\xBA \x80 \x96</a>"].concat();
            assert_eq!(read(&part), format!("{head}<a>Série Nº € –</a>"));
        }
    }

    #[test]
    fn everything_else_stays_as_it_is() {
        let latin = r#"<?xml version="1.0" encoding="ISO-8859-1"?><a>"#;
        for part in [
            b"".as_slice(),
            "\u{FEFF}<a>é</a>".as_bytes(),
            // It is UTF-8, whatever it says.
            format!("{latin}é€</a>").as_bytes(),
            // Encodings that are not read, and none that is named.
            b"<?xml version=\"1.0\" encoding=\"ISO-8859-2\"?><a>\xE9</a>",
            b"<a encoding=\"ISO-8859-1\">\xE9</a>",
            // Pictures.
            b"\xFF\xFE\xE9\x00",
            b"\x89PNG\r\n\x1A\n",
            b"\xFF\xD8\xFF\xE0",
        ] {
            assert_eq!(xml_in_utf8(part.to_vec()), part);
        }
        // Reading it twice changes nothing more.
        let once = xml_in_utf8([latin.as_bytes(), b"\xE9</a>"].concat());
        assert_eq!(xml_in_utf8(once.clone()), once);
    }
}
