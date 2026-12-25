pub mod codepages;
pub mod vietnamese;

use crate::format::RawEntry;
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(Default)]
pub enum EncodingChoice {
    #[default]
    Auto,
    Utf8,
    Cp1258,
    ShiftJis,
    Gb18030,
    EucKr,
    Windows1252,
    Cp437,
    Cp850,
    Tcvn3,
}

impl EncodingChoice {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Utf8 => "UTF-8",
            Self::Cp1258 => "CP1258 (Vietnamese)",
            Self::ShiftJis => "Shift-JIS (Japanese)",
            Self::Gb18030 => "GB18030 / GBK (Chinese)",
            Self::EucKr => "EUC-KR (Korean)",
            Self::Windows1252 => "Windows-1252 (Western)",
            Self::Cp437 => "CP437 (DOS OEM)",
            Self::Cp850 => "CP850 (OEM Latin-1)",
            Self::Tcvn3 => "TCVN3 (Vietnamese ABC)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SampleFix {
    pub original: String,
    pub repaired: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EncodingReport {
    pub detected_encoding: String,
    pub applied_encoding: String,
    pub confidence: f32,
    pub was_repaired: bool,
    pub nfd_normalized_count: usize,
    pub double_utf8_fixed_count: usize,
    pub sample_fixes: Vec<SampleFix>,
}

/// Decodes raw bytes with a specific encoding and normalizes to Unicode NFC.
pub fn decode_bytes_with(bytes: &[u8], choice: EncodingChoice) -> String {
    let raw_str = match choice {
        EncodingChoice::Auto | EncodingChoice::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        EncodingChoice::Cp1258 => {
            let (cow, _, _) = encoding_rs::WINDOWS_1258.decode(bytes);
            cow.into_owned()
        }
        EncodingChoice::ShiftJis => {
            let (cow, _, _) = encoding_rs::SHIFT_JIS.decode(bytes);
            cow.into_owned()
        }
        EncodingChoice::Gb18030 => {
            let (cow, _, _) = encoding_rs::GB18030.decode(bytes);
            cow.into_owned()
        }
        EncodingChoice::EucKr => {
            let (cow, _, _) = encoding_rs::EUC_KR.decode(bytes);
            cow.into_owned()
        }
        EncodingChoice::Windows1252 => {
            let (cow, _, _) = encoding_rs::WINDOWS_1252.decode(bytes);
            cow.into_owned()
        }
        EncodingChoice::Cp437 => codepages::decode_cp437(bytes),
        EncodingChoice::Cp850 => codepages::decode_cp850(bytes),
        EncodingChoice::Tcvn3 => codepages::decode_tcvn3(bytes),
    };
    // Always normalize to NFC so CP1258 combining tones and macOS NFD render cleanly on Windows!
    raw_str.nfc().collect()
}

/// Decodes a single text file payload (e.g. for in-archive code/text preview) with automatic encoding detection.
pub fn decode_text_preview(
    bytes: &[u8],
    override_choice: Option<EncodingChoice>,
) -> (String, String) {
    if let Some(choice) = override_choice
        && choice != EncodingChoice::Auto
    {
        return (
            decode_bytes_with(bytes, choice),
            choice.display_name().to_string(),
        );
    }

    // Check UTF-8 / UTF-32 / UTF-16 BOMs first (UTF-32 LE starts with FF FE 00 00 so check before UTF-16 LE)
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        match std::str::from_utf8(rest) {
            Ok(s) => return (s.to_string(), "UTF-8 (BOM)".to_string()),
            Err(err) if err.error_len().is_none() && err.valid_up_to() + 4 >= rest.len() => {
                let valid_prefix = std::str::from_utf8(&rest[..err.valid_up_to()]).unwrap_or("");
                return (valid_prefix.to_string(), "UTF-8 (BOM)".to_string());
            }
            Err(_) => {}
        }
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE, 0x00, 0x00]) {
        let mut s = String::with_capacity(rest.len() / 4);
        for &chunk in rest.as_chunks::<4>().0 {
            let cp = u32::from_le_bytes(chunk);
            s.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
        }
        return (s, "UTF-32 LE".to_string());
    }
    if let Some(rest) = bytes.strip_prefix(&[0x00, 0x00, 0xFE, 0xFF]) {
        let mut s = String::with_capacity(rest.len() / 4);
        for &chunk in rest.as_chunks::<4>().0 {
            let cp = u32::from_be_bytes(chunk);
            s.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
        }
        return (s, "UTF-32 BE".to_string());
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let (cow, _, _) = encoding_rs::UTF_16LE.decode(&bytes[2..]);
        return (cow.into_owned(), "UTF-16 LE".to_string());
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let (cow, _, _) = encoding_rs::UTF_16BE.decode(&bytes[2..]);
        return (cow.into_owned(), "UTF-16 BE".to_string());
    }

    match std::str::from_utf8(bytes) {
        Ok(valid_utf8) => return (valid_utf8.to_string(), "UTF-8".to_string()),
        Err(err) if err.error_len().is_none() && err.valid_up_to() + 4 >= bytes.len() => {
            // Valid UTF-8 whose trailing multi-byte char was truncated by preview slice limit
            let valid_prefix = std::str::from_utf8(&bytes[..err.valid_up_to()]).unwrap_or("");
            return (valid_prefix.to_string(), "UTF-8".to_string());
        }
        Err(_) => {}
    }

    // Non-UTF-8 text: score candidates including CP1258 & Shift-JIS & GB18030
    let sample = &bytes[..bytes.len().min(32 * 1024)];
    let best = detect_non_utf8_encoding(&[sample]);
    (
        decode_bytes_with(bytes, best.0),
        best.0.display_name().to_string(),
    )
}

/// Corpus-level filename decoder & Vietnamese/CJK Mojibake Auto-Repair Engine.
pub fn decode_archive_paths(
    entries: &[RawEntry],
    choice: EncodingChoice,
) -> (Vec<String>, EncodingReport) {
    // Explicit manual override path
    if choice != EncodingChoice::Auto {
        let mut decoded = Vec::with_capacity(entries.len());
        let mut sample_fixes = Vec::new();
        for e in entries {
            let fixed = decode_bytes_with(&e.raw_path_bytes, choice);
            let baseline = baseline_cp437_or_utf8(&e.raw_path_bytes, e.is_utf8_flagged);
            if fixed != baseline && sample_fixes.len() < 12 {
                sample_fixes.push(SampleFix {
                    original: baseline,
                    repaired: fixed.clone(),
                });
            }
            decoded.push(fixed);
        }
        let was_repaired = !sample_fixes.is_empty();
        return (
            decoded,
            EncodingReport {
                detected_encoding: choice.display_name().to_string(),
                applied_encoding: choice.display_name().to_string(),
                confidence: 1.0,
                was_repaired,
                nfd_normalized_count: 0,
                double_utf8_fixed_count: 0,
                sample_fixes,
            },
        );
    }

    // Automatic mode: inspect corpus of non-ASCII entries
    let mut non_utf8_samples: Vec<&[u8]> = Vec::new();
    let mut any_non_ascii = false;
    let mut all_valid_utf8 = true;

    for e in entries {
        if !e.raw_path_bytes.is_ascii() {
            any_non_ascii = true;
            if std::str::from_utf8(&e.raw_path_bytes).is_err() {
                all_valid_utf8 = false;
                non_utf8_samples.push(&e.raw_path_bytes);
            }
        }
    }

    if !any_non_ascii {
        let paths = entries
            .iter()
            .map(|e| String::from_utf8_lossy(&e.raw_path_bytes).into_owned())
            .collect();
        return (
            paths,
            EncodingReport {
                detected_encoding: "UTF-8 / ASCII".to_string(),
                applied_encoding: "UTF-8".to_string(),
                confidence: 1.0,
                was_repaired: false,
                nfd_normalized_count: 0,
                double_utf8_fixed_count: 0,
                sample_fixes: Vec::new(),
            },
        );
    }

    // Stage 1: All bytes are valid UTF-8 -> check for macOS NFD & Double-Encoded UTF-8 mojibake!
    if all_valid_utf8 {
        let mut decoded = Vec::with_capacity(entries.len());
        let mut nfd_count = 0usize;
        let mut double_utf8_count = 0usize;
        let mut sample_fixes = Vec::new();
        let mut double_label: Option<&'static str> = None;

        for e in entries {
            let raw_utf8 = std::str::from_utf8(&e.raw_path_bytes).unwrap_or("");
            // First check double-encoded UTF-8 mojibake (e.g. `Tiáº¿ng Viá»‡t` or `Hß╗ìc tß║¡p`)
            if let Some((repaired, label)) = codepages::try_reverse_double_utf8(raw_utf8) {
                let nfc: String = repaired.nfc().collect();
                double_utf8_count += 1;
                double_label = Some(label);
                if sample_fixes.len() < 12 {
                    sample_fixes.push(SampleFix {
                        original: raw_utf8.to_string(),
                        repaired: nfc.clone(),
                    });
                }
                decoded.push(nfc);
                continue;
            }

            // Otherwise check macOS NFD -> NFC normalization
            let nfc: String = raw_utf8.nfc().collect();
            if nfc != raw_utf8 {
                nfd_count += 1;
                if sample_fixes.len() < 12 {
                    sample_fixes.push(SampleFix {
                        original: format!("{raw_utf8} [NFD]"),
                        repaired: nfc.clone(),
                    });
                }
            }
            decoded.push(nfc);
        }

        let detected = if let Some(lbl) = double_label {
            lbl.to_string()
        } else if nfd_count > 0 {
            "UTF-8 (macOS NFD → NFC)".to_string()
        } else {
            "UTF-8".to_string()
        };

        return (
            decoded,
            EncodingReport {
                detected_encoding: detected,
                applied_encoding: "UTF-8 (NFC)".to_string(),
                confidence: 0.99,
                was_repaired: nfd_count > 0 || double_utf8_count > 0,
                nfd_normalized_count: nfd_count,
                double_utf8_fixed_count: double_utf8_count,
                sample_fixes,
            },
        );
    }

    // Stage 2: Contains legacy non-UTF-8 raw bytes (ZIP Bit 11 = 0, legacy RAR/TAR)
    // Detect best encoding across the entire corpus of non-UTF-8 names!
    let (best_choice, confidence) = detect_non_utf8_encoding(&non_utf8_samples);
    let mut decoded = Vec::with_capacity(entries.len());
    let mut sample_fixes = Vec::new();
    let mut nfd_count = 0usize;
    let mut double_utf8_count = 0usize;

    for e in entries {
        // Mixed archives can have some entries flagged UTF-8 and others legacy ANSI!
        if e.is_utf8_flagged
            && let Ok(s) = std::str::from_utf8(&e.raw_path_bytes)
        {
            if let Some((repaired, _)) = codepages::try_reverse_double_utf8(s) {
                let nfc: String = repaired.nfc().collect();
                double_utf8_count += 1;
                if sample_fixes.len() < 12 {
                    sample_fixes.push(SampleFix {
                        original: s.to_string(),
                        repaired: nfc.clone(),
                    });
                }
                decoded.push(nfc);
                continue;
            }
            let nfc: String = s.nfc().collect();
            if nfc != s {
                nfd_count += 1;
            }
            decoded.push(nfc);
            continue;
        }
        // Even without flag, if an individual entry is valid multi-byte UTF-8 with high score, check it
        if !e.raw_path_bytes.is_ascii()
            && let Ok(s) = std::str::from_utf8(&e.raw_path_bytes)
        {
            if let Some((repaired, _)) = codepages::try_reverse_double_utf8(s) {
                let nfc: String = repaired.nfc().collect();
                double_utf8_count += 1;
                if sample_fixes.len() < 12 {
                    sample_fixes.push(SampleFix {
                        original: s.to_string(),
                        repaired: nfc.clone(),
                    });
                }
                decoded.push(nfc);
                continue;
            }
            let candidate_legacy = decode_bytes_with(&e.raw_path_bytes, best_choice);
            if vietnamese::score_text(s) >= vietnamese::score_text(&candidate_legacy) {
                let nfc: String = s.nfc().collect();
                if nfc != s {
                    nfd_count += 1;
                }
                decoded.push(nfc);
                continue;
            }
        }

        let fixed = decode_bytes_with(&e.raw_path_bytes, best_choice);
        let naive_broken = codepages::decode_cp437(&e.raw_path_bytes);
        if fixed != naive_broken && sample_fixes.len() < 12 {
            sample_fixes.push(SampleFix {
                original: naive_broken,
                repaired: fixed.clone(),
            });
        }
        decoded.push(fixed);
    }

    let was_repaired = best_choice != EncodingChoice::Cp437
        || nfd_count > 0
        || double_utf8_count > 0
        || !sample_fixes.is_empty();
    (
        decoded,
        EncodingReport {
            detected_encoding: best_choice.display_name().to_string(),
            applied_encoding: format!("{} → UTF-8 (NFC)", best_choice.display_name()),
            confidence,
            was_repaired,
            nfd_normalized_count: nfd_count,
            double_utf8_fixed_count: double_utf8_count,
            sample_fixes,
        },
    )
}

fn baseline_cp437_or_utf8(bytes: &[u8], is_utf8: bool) -> String {
    if is_utf8 {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        codepages::decode_cp437(bytes)
    }
}

/// Evaluates all candidate legacy encodings over the concatenated non-UTF-8 corpus using
/// both `chardetng` statistical detection and our Vietnamese/CJK linguistic scorer.
fn detect_non_utf8_encoding(samples: &[&[u8]]) -> (EncodingChoice, f32) {
    // Bound corpus size to avoid huge allocation spikes on 500k+ entry archives
    const MAX_CORPUS_BYTES: usize = 64 * 1024;
    let mut corpus = Vec::with_capacity(MAX_CORPUS_BYTES.min(samples.len() * 64));
    for s in samples {
        if corpus.len() + s.len() + 1 > MAX_CORPUS_BYTES {
            if corpus.is_empty() {
                corpus.extend_from_slice(&s[..s.len().min(MAX_CORPUS_BYTES)]);
            }
            break;
        }
        corpus.extend_from_slice(s);
        corpus.push(b'\n');
    }

    // Statistical hint from chardetng
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    detector.feed(&corpus, true);
    let guessed_enc = detector.guess(None, chardetng::Utf8Detection::Deny);

    let candidates = [
        EncodingChoice::Cp1258,
        EncodingChoice::ShiftJis,
        EncodingChoice::Gb18030,
        EncodingChoice::EucKr,
        EncodingChoice::Windows1252,
        EncodingChoice::Cp437,
        EncodingChoice::Cp850,
        EncodingChoice::Tcvn3,
    ];

    let mut scored: Vec<(EncodingChoice, f64)> = candidates
        .iter()
        .map(|&choice| {
            let decoded = decode_bytes_with(&corpus, choice);
            let mut sc = vietnamese::score_text(&decoded);

            // Bonus when chardetng agrees with a multi-byte CJK encoding
            if (choice == EncodingChoice::ShiftJis && guessed_enc == encoding_rs::SHIFT_JIS)
                || (choice == EncodingChoice::Gb18030
                    && (guessed_enc == encoding_rs::GBK || guessed_enc == encoding_rs::GB18030))
                || (choice == EncodingChoice::EucKr && guessed_enc == encoding_rs::EUC_KR)
                || (choice == EncodingChoice::Cp1258 && guessed_enc == encoding_rs::WINDOWS_1258)
            {
                sc += 6.0;
            }

            // Extra signal for CP1258: combining tone bytes (0xCC, 0xD2, 0xDE, 0xEC, 0xF2)
            // immediately following a Vietnamese vowel or `a, e, i, o, u, y, ă, â, ê, ô, ơ, ư`!
            if choice == EncodingChoice::Cp1258 {
                let cp1258_pairs = count_valid_cp1258_combining_pairs(&corpus);
                sc += cp1258_pairs as f64 * 5.0;
            }

            // Slight penalty for TCVN3 unless it overwhelmingly outperforms CP1258
            // (because TCVN3 shares high bytes with CP1252/CP1258)
            if choice == EncodingChoice::Tcvn3 {
                sc -= 2.5;
            }

            (choice, sc)
        })
        .collect();

    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let (best, best_score) = scored[0];
    let second_score = scored.get(1).map(|s| s.1).unwrap_or(best_score - 10.0);
    let margin = (best_score - second_score).max(0.0);
    let confidence = (0.55 + (margin / (margin + 12.0)) * 0.44).clamp(0.50, 0.99) as f32;

    (best, confidence)
}

fn count_valid_cp1258_combining_pairs(bytes: &[u8]) -> usize {
    let mut count = 0;
    for w in bytes.windows(2) {
        let base = w[0];
        let tone = w[1];
        // CP1258 tone marks: 0xCC (grave), 0xD2 (hook), 0xDE (tilde), 0xEC (acute), 0xF2 (dot below)
        let is_tone = matches!(tone, 0xCC | 0xD2 | 0xDE | 0xEC | 0xF2);
        // Valid vowels in CP1258: ASCII vowels + Ă(C3)/ă(E3)/Â(C2)/â(E2)/Ê(CA)/ê(EA)/Ô(D4)/ô(F4)/Ơ(D5)/ơ(F5)/Ư(DD)/ư(FD)
        let is_vowel = matches!(
            base,
            b'a' | b'e'
                | b'i'
                | b'o'
                | b'u'
                | b'y'
                | b'A'
                | b'E'
                | b'I'
                | b'O'
                | b'U'
                | b'Y'
                | 0xC2
                | 0xC3
                | 0xCA
                | 0xD4
                | 0xD5
                | 0xDD
                | 0xE2
                | 0xE3
                | 0xEA
                | 0xF4
                | 0xF5
                | 0xFD
        );
        if is_tone && is_vowel {
            count += 1;
        }
    }
    count
}
