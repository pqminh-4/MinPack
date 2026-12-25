/// Returns true if `c` is a distinctively Vietnamese precomposed letter
/// (Latin Extended Additional U+1EA0..=U+1EF9, or Ă/ă/Đ/đ/Ơ/ơ/Ư/ư).
pub fn is_distinctive_vietnamese(c: char) -> bool {
    matches!(
        c,
        '\u{1EA0}'
            ..='\u{1EF9}' | 'Ă' | 'ă' | 'Đ' | 'đ' | 'Ơ' | 'ơ' | 'Ư' | 'ư' | 'Ĩ' | 'ĩ' | 'Ũ' | 'ũ'
    )
}

/// Returns true if `c` is a broader Vietnamese letter (including shared Latin-1 vowels like á, è, ô, ù).
pub fn is_vietnamese_letter(c: char) -> bool {
    is_distinctive_vietnamese(c)
        || matches!(
            c,
            'À' | 'Á'
                | 'Â'
                | 'Ã'
                | 'È'
                | 'É'
                | 'Ê'
                | 'Ì'
                | 'Í'
                | 'Ò'
                | 'Ó'
                | 'Ô'
                | 'Õ'
                | 'Ù'
                | 'Ú'
                | 'Ý'
                | 'à'
                | 'á'
                | 'â'
                | 'ã'
                | 'è'
                | 'é'
                | 'ê'
                | 'ì'
                | 'í'
                | 'ò'
                | 'ó'
                | 'ô'
                | 'õ'
                | 'ù'
                | 'ú'
                | 'ý'
        )
}

/// Returns true if `c` is a CJK Unified Ideograph, Kana, or Hangul syllable.
pub fn is_cjk_char(c: char) -> bool {
    matches!(
        c as u32,
        0x3040..=0x309F // Hiragana
        | 0x30A0..=0x30FF // Katakana
        | 0x4E00..=0x9FFF // CJK Unified Ideographs
        | 0x3400..=0x4DBF // CJK Ext A
        | 0xAC00..=0xD7AF // Hangul Syllables
        | 0x3000..=0x303F // CJK Punctuation
        | 0xFF01..=0xFF60 // Fullwidth forms
    )
}

/// Returns true if `c` is a box-drawing or block-element character (telltale CP437 mojibake!).
fn is_box_drawing_or_garbage(c: char) -> bool {
    matches!(c as u32, 0x2500..=0x259F | 0x2310..=0x2321)
}

/// Returns true if `c` is a combining diacritical mark (left over if CP1258/NFD fails to compose!).
fn is_combining_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F)
}

/// Evaluates how natural and clean a decoded filename corpus is for Vietnamese, CJK, and Western languages.
/// Higher score = much more likely to be the true encoding.
pub fn score_text(text: &str) -> f64 {
    let mut score = 0.0f64;
    let chars: Vec<char> = text.chars().collect();

    for (idx, &c) in chars.iter().enumerate() {
        if c == '\u{FFFD}' {
            score -= 18.0;
            continue;
        }
        let code = c as u32;
        if code < 0x20 && c != '\n' && c != '\r' && c != '\t' {
            score -= 20.0;
            continue;
        }
        if (0x80..=0x9F).contains(&code) {
            score -= 14.0;
            continue;
        }

        // Box-drawing chars (e.g. `ß╗`, `║`) in filenames are almost always CP437 mojibake
        if is_box_drawing_or_garbage(c) {
            score -= 10.0;
            continue;
        }

        // Uncomposed combining marks after NFC normalization indicate broken CP1258 byte alignment!
        if is_combining_mark(c) {
            score -= 12.0;
            continue;
        }

        // Distinctively Vietnamese characters (ệ, ư, ơ, đ, ă, ắ, ồ...) carry strong positive signal
        if is_distinctive_vietnamese(c) {
            score += 4.5;
            continue;
        }

        // CJK characters (Hiragana, Katakana, Kanji, Hanzi, Hangul)
        if is_cjk_char(c) {
            score += 3.8;
            // Bonus for Hiragana/Katakana next to Kanji (very strong Japanese signal)
            if matches!(c as u32, 0x3040..=0x30FF) {
                score += 1.2;
            }
            continue;
        }

        // Penalize classic double-UTF8 mojibake bigrams (`Ã¡`, `Â `, `Ä‘`, `Äƒ`, `áº`, `á»`)
        // Only trigger when followed by a non-ASCII char (continuation byte decoded via CP1252/Latin-1),
        // so valid uppercase Vietnamese/German words like `ÂM_NHẠC`, `MÃ-SỐ`, `Ä_file` are never penalized.
        let next = chars.get(idx + 1).copied();
        if matches!(c, 'Ã' | 'Â' | 'Ä') && next.is_some_and(|n| !n.is_ascii()) {
            score -= 9.0;
            continue;
        }

        // Shared Latin-1 accented vowels (could be Vietnamese OR Western OR mojibake like `áº¿`)
        if is_vietnamese_letter(c) {
            if c == 'á' && next.is_some_and(|n| matches!(n, 'º' | '»')) {
                score -= 12.0;
            } else {
                score += 1.6;
            }
            continue;
        }

        // Odd symbols rarely found inside real filenames (`º`, `»`, `¿`, `‡`, `¡`, `¤`, `¦`, `¬`)
        if matches!(
            c,
            'º' | '»' | '«' | '¿' | '¡' | '‡' | '†' | '¤' | '¦' | '¬' | '±' | 'µ' | '¶'
        ) {
            score -= 5.5;
            continue;
        }

        // Normal ASCII filename characters
        if c.is_ascii_alphanumeric()
            || matches!(
                c,
                '/' | '\\' | '.' | '_' | '-' | ' ' | '(' | ')' | '[' | ']'
            )
        {
            score += 0.15;
        }
    }

    // Bonus for recognizable Vietnamese word patterns (syllables with Vietnamese vowels surrounded by ASCII consonants)
    for token in text.split(|c: char| !c.is_alphabetic()) {
        if token.is_empty() || token.is_ascii() {
            continue;
        }
        let vn_count = token.chars().filter(|&c| is_vietnamese_letter(c)).count();
        let len = token.chars().count();
        if (1..=3).contains(&vn_count)
            && len <= 7
            && token
                .chars()
                .all(|c| c.is_ascii_alphabetic() || is_vietnamese_letter(c))
        {
            score += 2.5;
        }
    }

    score
}
