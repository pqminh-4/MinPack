/// Exact DOS OEM CP437 high-byte table (0x80..=0xFF).
pub const CP437_HIGH: [char; 128] = [
    '\u{00C7}', '\u{00FC}', '\u{00E9}', '\u{00E2}', '\u{00E4}', '\u{00E0}', '\u{00E5}', '\u{00E7}',
    '\u{00EA}', '\u{00EB}', '\u{00E8}', '\u{00EF}', '\u{00EE}', '\u{00EC}', '\u{00C4}', '\u{00C5}',
    '\u{00C9}', '\u{00E6}', '\u{00C6}', '\u{00F4}', '\u{00F6}', '\u{00F2}', '\u{00FB}', '\u{00F9}',
    '\u{00FF}', '\u{00D6}', '\u{00DC}', '\u{00A2}', '\u{00A3}', '\u{00A5}', '\u{20A7}', '\u{0192}',
    '\u{00E1}', '\u{00ED}', '\u{00F3}', '\u{00FA}', '\u{00F1}', '\u{00D1}', '\u{00AA}', '\u{00BA}',
    '\u{00BF}', '\u{2310}', '\u{00AC}', '\u{00BD}', '\u{00BC}', '\u{00A1}', '\u{00AB}', '\u{00BB}',
    '\u{2591}', '\u{2592}', '\u{2593}', '\u{2502}', '\u{2524}', '\u{2561}', '\u{2562}', '\u{2556}',
    '\u{2555}', '\u{2563}', '\u{2551}', '\u{2557}', '\u{255D}', '\u{255C}', '\u{255B}', '\u{2510}',
    '\u{2514}', '\u{2534}', '\u{252C}', '\u{251C}', '\u{2500}', '\u{253C}', '\u{255E}', '\u{255F}',
    '\u{255A}', '\u{2554}', '\u{2569}', '\u{2566}', '\u{2560}', '\u{2550}', '\u{256C}', '\u{2567}',
    '\u{2568}', '\u{2564}', '\u{2565}', '\u{2559}', '\u{2558}', '\u{2552}', '\u{2553}', '\u{256B}',
    '\u{256A}', '\u{2518}', '\u{250C}', '\u{2588}', '\u{2584}', '\u{258C}', '\u{2590}', '\u{2580}',
    '\u{03B1}', '\u{00DF}', '\u{0393}', '\u{03C0}', '\u{03A3}', '\u{03C3}', '\u{00B5}', '\u{03C4}',
    '\u{03A6}', '\u{0398}', '\u{03A9}', '\u{03B4}', '\u{221E}', '\u{03C6}', '\u{03B5}', '\u{2229}',
    '\u{2261}', '\u{00B1}', '\u{2265}', '\u{2264}', '\u{2320}', '\u{2321}', '\u{00F7}', '\u{2248}',
    '\u{00B0}', '\u{2219}', '\u{00B7}', '\u{221A}', '\u{207F}', '\u{00B2}', '\u{25A0}', '\u{00A0}',
];

/// Exact DOS OEM CP850 high-byte table (0x80..=0xFF).
pub const CP850_HIGH: [char; 128] = [
    '\u{00C7}', '\u{00FC}', '\u{00E9}', '\u{00E2}', '\u{00E4}', '\u{00E0}', '\u{00E5}', '\u{00E7}',
    '\u{00EA}', '\u{00EB}', '\u{00E8}', '\u{00EF}', '\u{00EE}', '\u{00EC}', '\u{00C4}', '\u{00C5}',
    '\u{00C9}', '\u{00E6}', '\u{00C6}', '\u{00F4}', '\u{00F6}', '\u{00F2}', '\u{00FB}', '\u{00F9}',
    '\u{00FF}', '\u{00D6}', '\u{00DC}', '\u{00F8}', '\u{00A3}', '\u{00D8}', '\u{00D7}', '\u{0192}',
    '\u{00E1}', '\u{00ED}', '\u{00F3}', '\u{00FA}', '\u{00F1}', '\u{00D1}', '\u{00AA}', '\u{00BA}',
    '\u{00BF}', '\u{00AE}', '\u{00AC}', '\u{00BD}', '\u{00BC}', '\u{00A1}', '\u{00AB}', '\u{00BB}',
    '\u{2591}', '\u{2592}', '\u{2593}', '\u{2502}', '\u{2524}', '\u{00C1}', '\u{00C2}', '\u{00C0}',
    '\u{00A9}', '\u{2563}', '\u{2551}', '\u{2557}', '\u{255D}', '\u{00A2}', '\u{00A5}', '\u{2510}',
    '\u{2514}', '\u{2534}', '\u{252C}', '\u{251C}', '\u{2500}', '\u{253C}', '\u{00E3}', '\u{00C3}',
    '\u{255A}', '\u{2554}', '\u{2569}', '\u{2566}', '\u{2560}', '\u{2550}', '\u{256C}', '\u{00A4}',
    '\u{00F0}', '\u{00D0}', '\u{00CA}', '\u{00CB}', '\u{00C8}', '\u{0131}', '\u{00CD}', '\u{00CE}',
    '\u{00CF}', '\u{2518}', '\u{250C}', '\u{2588}', '\u{2584}', '\u{00A6}', '\u{00CC}', '\u{2580}',
    '\u{00D3}', '\u{00DF}', '\u{00D4}', '\u{00D2}', '\u{00F5}', '\u{00D5}', '\u{00B5}', '\u{00FE}',
    '\u{00DE}', '\u{00DA}', '\u{00DB}', '\u{00D9}', '\u{00FD}', '\u{00DD}', '\u{00AF}', '\u{00B4}',
    '\u{00AD}', '\u{00B1}', '\u{2017}', '\u{00BE}', '\u{00B6}', '\u{00A7}', '\u{00F7}', '\u{00B8}',
    '\u{00B0}', '\u{00A8}', '\u{00B7}', '\u{00B9}', '\u{00B3}', '\u{00B2}', '\u{25A0}', '\u{00A0}',
];

pub fn decode_cp437(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| {
            if b < 0x80 {
                b as char
            } else {
                CP437_HIGH[(b - 0x80) as usize]
            }
        })
        .collect()
}

pub fn decode_cp850(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| {
            if b < 0x80 {
                b as char
            } else {
                CP850_HIGH[(b - 0x80) as usize]
            }
        })
        .collect()
}

/// Decodes legacy Vietnamese TCVN3 (ABC / TCVN 5712:1993) single-byte text.
pub fn decode_tcvn3(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0x00..=0x7F => b as char,
            0xA1 => 'Ă',
            0xA2 => 'Â',
            0xA3 => 'Ê',
            0xA4 => 'Ô',
            0xA5 => 'Ơ',
            0xA6 => 'Ư',
            0xA7 => 'Đ',
            0xA8 => 'ă',
            0xA9 => 'â',
            0xAA => 'ê',
            0xAB => 'ô',
            0xAC => 'ơ',
            0xAD => 'ư',
            0xAE => 'đ',
            0xB5 => 'à',
            0xB6 => 'ả',
            0xB7 => 'ã',
            0xB8 => 'á',
            0xB9 => 'ạ',
            0xBB => 'ằ',
            0xBC => 'ẳ',
            0xBD => 'ẵ',
            0xBE => 'ắ',
            0xC6 => 'ặ',
            0xC7 => 'ầ',
            0xC8 => 'ẩ',
            0xC9 => 'ẫ',
            0xCA => 'ấ',
            0xCB => 'ậ',
            0xCC => 'è',
            0xCE => 'ẻ',
            0xCF => 'ẽ',
            0xD0 => 'é',
            0xD1 => 'ẹ',
            0xD2 => 'ề',
            0xD3 => 'ể',
            0xD4 => 'ễ',
            0xD5 => 'ế',
            0xD6 => 'ệ',
            0xD7 => 'ì',
            0xD8 => 'ỉ',
            0xDC => 'ĩ',
            0xDD => 'í',
            0xDE => 'ị',
            0xDF => 'ò',
            0xE1 => 'ỏ',
            0xE2 => 'õ',
            0xE3 => 'ó',
            0xE4 => 'ọ',
            0xE5 => 'ồ',
            0xE6 => 'ổ',
            0xE7 => 'ỗ',
            0xE8 => 'ố',
            0xE9 => 'ộ',
            0xEA => 'ờ',
            0xEB => 'ở',
            0xEC => 'ỡ',
            0xED => 'ớ',
            0xEE => 'ợ',
            0xEF => 'ù',
            0xF1 => 'ủ',
            0xF2 => 'ũ',
            0xF3 => 'ú',
            0xF4 => 'ụ',
            0xF5 => 'ừ',
            0xF6 => 'ử',
            0xF7 => 'ữ',
            0xF8 => 'ứ',
            0xF9 => 'ự',
            0xFA => 'ỳ',
            0xFB => 'ỷ',
            0xFC => 'ỹ',
            0xFD => 'ý',
            0xFE => 'ỵ',
            _ => '\u{FFFD}',
        })
        .collect()
}

/// Maps a Unicode char back to its original Windows-1252 single byte, if representable.
pub fn char_to_cp1252_byte(c: char) -> Option<u8> {
    let code = c as u32;
    if code <= 0x7F || (0xA0..=0xFF).contains(&code) {
        return Some(code as u8);
    }
    match c {
        '\u{20AC}' => Some(0x80),
        '\u{0081}' => Some(0x81),
        '\u{201A}' => Some(0x82),
        '\u{0192}' => Some(0x83),
        '\u{201E}' => Some(0x84),
        '\u{2026}' => Some(0x85),
        '\u{2020}' => Some(0x86),
        '\u{2021}' => Some(0x87),
        '\u{02C6}' => Some(0x88),
        '\u{2030}' => Some(0x89),
        '\u{0160}' => Some(0x8A),
        '\u{2039}' => Some(0x8B),
        '\u{0152}' => Some(0x8C),
        '\u{008D}' => Some(0x8D),
        '\u{017D}' => Some(0x8E),
        '\u{008F}' => Some(0x8F),
        '\u{0090}' => Some(0x90),
        '\u{2018}' => Some(0x91),
        '\u{2019}' => Some(0x92),
        '\u{201C}' => Some(0x93),
        '\u{201D}' => Some(0x94),
        '\u{2022}' => Some(0x95),
        '\u{2013}' => Some(0x96),
        '\u{2014}' => Some(0x97),
        '\u{02DC}' => Some(0x98),
        '\u{2122}' => Some(0x99),
        '\u{0161}' => Some(0x9A),
        '\u{203A}' => Some(0x9B),
        '\u{0153}' => Some(0x9C),
        '\u{009D}' => Some(0x9D),
        '\u{017E}' => Some(0x9E),
        '\u{0178}' => Some(0x9F),
        _ => None,
    }
}

/// Maps a Unicode char back to its original CP437 single byte, if representable.
pub fn char_to_cp437_byte(c: char) -> Option<u8> {
    let code = c as u32;
    if code <= 0x7F {
        return Some(code as u8);
    }
    CP437_HIGH
        .iter()
        .position(|&entry| entry == c)
        .map(|idx| (idx + 0x80) as u8)
}

/// Attempts to reverse double-encoded UTF-8 mojibake:
/// - Windows-1252 mojibake: `Tiáº¿ng Viá»‡t` -> `Tiếng Việt`, `BÃ¡o cÃ¡o` -> `Báo cáo`
/// - DOS CP437 mojibake:    `Hß╗ìc tß║¡p`   -> `Học tập`
pub fn try_reverse_double_utf8(input: &str) -> Option<(String, &'static str)> {
    use unicode_normalization::UnicodeNormalization;

    if input.is_ascii() {
        return None;
    }

    let input_score = crate::encoding::vietnamese::score_text(input);

    // Try CP1252 reversal first (most common on Windows/Web/Zalo/Drive)
    if let Some(bytes) = input
        .chars()
        .map(char_to_cp1252_byte)
        .collect::<Option<Vec<u8>>>()
        && let Ok(decoded) = String::from_utf8(bytes)
        && decoded != input
    {
        let decoded_nfc: String = decoded.nfc().collect();
        if crate::encoding::vietnamese::score_text(&decoded_nfc) > input_score + 1.5 {
            return Some((decoded_nfc, "UTF-8 (Double-Encoded CP1252 Fixed)"));
        }
    }

    // Try CP437 reversal (classic 7-Zip/DOS OEM re-encoded as UTF-8, e.g. `Hß╗ìc tß║¡p`)
    if let Some(bytes) = input
        .chars()
        .map(char_to_cp437_byte)
        .collect::<Option<Vec<u8>>>()
        && let Ok(decoded) = String::from_utf8(bytes)
        && decoded != input
    {
        let decoded_nfc: String = decoded.nfc().collect();
        if crate::encoding::vietnamese::score_text(&decoded_nfc) > input_score + 1.5 {
            return Some((decoded_nfc, "UTF-8 (Double-Encoded CP437 Fixed)"));
        }
    }

    None
}
