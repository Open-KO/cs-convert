//! Transcode stock CP949 text to UTF-8 (ARCH-110).

use std::{borrow::Cow, error::Error, fmt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidCp949;

impl fmt::Display for InvalidCp949 {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("invalid CP949 text")
    }
}

impl Error for InvalidCp949 {}

/// Decode with the Windows-949 repertoire exposed as EUC-KR by `encoding_rs`.
/// Malformed input is an error so it cannot silently change a file reference.
pub fn decode_cp949(bytes: &[u8]) -> Result<Cow<'_, str>, InvalidCp949> {
    encoding_rs::EUC_KR
        .decode_without_bom_handling_and_without_replacement(bytes)
        .ok_or(InvalidCp949)
}

/// Measure the stock byte length of text, refusing characters outside CP949.
pub fn cp949_len(text: &str) -> Result<usize, InvalidCp949> {
    let (bytes, _, replaced) = encoding_rs::EUC_KR.encode(text);
    if replaced {
        Err(InvalidCp949)
    } else {
        Ok(bytes.len())
    }
}

/// Decode malformed raw table text with replacement for the invalid byte sequences.
pub fn decode_cp949_lossy(bytes: &[u8]) -> Cow<'_, str> {
    encoding_rs::EUC_KR.decode_without_bom_handling(bytes).0
}

/// Decode the Western text of the `_us` tables (51g: Windows-1252); every byte maps to a character.
pub fn decode_windows1252(bytes: &[u8]) -> Cow<'_, str> {
    encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes).0
}

/// Encode text back to the Windows-1252 bytes it was decoded from (51g: the `_us` tables' Western text). Every byte
/// decodes to one character, so a [`decode_windows1252`] result gives its bytes back exactly; `None` for a character
/// Windows-1252 lacks.
pub fn encode_windows1252(text: &str) -> Option<Cow<'_, [u8]>> {
    let (bytes, _, replaced) = encoding_rs::WINDOWS_1252.encode(text);
    (!replaced).then_some(bytes)
}

/// Whether `lead`, `trail` is a cp949 punctuation pair (52 MAP-325, Q-2285): 0xA1 or 0xA2 then 0xA1–0xBE. 0xBF is left
/// out, since "¡¿" has a use in Western text.
fn is_cp949_sign(lead: u8, trail: u8) -> bool {
    matches!(lead, 0xa1 | 0xa2) && matches!(trail, 0xa1..=0xbe)
}

/// Whether `bytes` hold cp949 letters (52 MAP-325, MAP-673): they decode as cp949 and hold a double-byte character
/// that is not a punctuation pair.
pub fn holds_cp949_letters(bytes: &[u8]) -> bool {
    if decode_cp949(bytes).is_err() {
        return false;
    }
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] < 0x80 {
            at += 1;
            continue;
        }
        if !bytes
            .get(at + 1)
            .is_some_and(|&trail| is_cp949_sign(bytes[at], trail))
        {
            return true;
        }
        at += 2;
    }
    false
}

/// Decode a client table's Western text (51g: Windows-1252) with its cp949 punctuation (52 MAP-325, Q-2285): left to
/// right, each pair 0xA1 or 0xA2 then 0xA1–0xBE is read once as the cp949 sign it is, and every other byte as
/// Windows-1252. Text holding cp949 letters ([`holds_cp949_letters`]) is decoded as Windows-1252 alone, for MAP-673.
pub fn decode_western(bytes: &[u8]) -> Cow<'_, str> {
    let pair = |at: usize| {
        bytes
            .get(at + 1)
            .is_some_and(|&trail| is_cp949_sign(bytes[at], trail))
    };
    if holds_cp949_letters(bytes) || !(0..bytes.len()).any(pair) {
        return decode_windows1252(bytes);
    }
    let mut text = String::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if pair(at) {
            text.push_str(&decode_cp949_lossy(&bytes[at..at + 2]));
            at += 2;
        } else {
            text.push_str(&decode_windows1252(&bytes[at..=at]));
            at += 1;
        }
    }
    Cow::Owned(text)
}

/// [`decode_western`] for text already decoded as Windows-1252 alone; text Windows-1252 cannot hold is returned as is.
pub fn western_signs(text: &str) -> Cow<'_, str> {
    match encode_windows1252(text) {
        Some(bytes) => match decode_western(&bytes) {
            Cow::Owned(signed) => Cow::Owned(signed),
            Cow::Borrowed(_) => Cow::Borrowed(text),
        },
        None => Cow::Borrowed(text),
    }
}

/// Whether `bytes` are cp949 double-byte text (52 MAP-673, Q-1872): they decode as cp949 ([`decode_cp949`]) and hold
/// at least one double-byte character, a character whose first byte has its high bit set (the cp949 lead byte,
/// 51f §2.3).
pub fn is_cp949_double_byte_text(bytes: &[u8]) -> bool {
    bytes.iter().any(|byte| *byte >= 0x80) && decode_cp949(bytes).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arch_110_cp949_to_utf8() {
        assert_eq!(decode_cp949(b"ascii"), Ok(Cow::Borrowed("ascii")));
        assert_eq!(decode_cp949(b""), Ok(Cow::Borrowed("")));
        assert_eq!(decode_cp949(&[0x81, 0x41]).as_deref(), Ok("갂"));
        assert_eq!(decode_cp949(&[0x81]), Err(InvalidCp949));
        assert_eq!(decode_cp949(&[0x81, 0x20]), Err(InvalidCp949));
        assert_eq!(cp949_len("a갂"), Ok(3));
        assert_eq!(cp949_len("🦀"), Err(InvalidCp949));
    }

    /// MAP-325 (Q-2285): the cp949 punctuation pairs in Western text are read as their signs, left to right and each
    /// once; 0xBF is not a sign's second byte; text holding cp949 letters keeps its Windows-1252 reading.
    #[test]
    fn map_325_q_2285_cp949_punctuation_in_western_text() {
        assert_eq!(decode_western(b"didn\xa1\xaft"), "didn\u{2019}t");
        assert_eq!(decode_western(b"wait\xa1\xa6"), "wait\u{2026}");
        assert_eq!(decode_western(b"\xa1\xb0go\xa1\xb1"), "\u{201c}go\u{201d}");
        assert_eq!(decode_western(b"\xa2\xba next"), "\u{25b6} next");
        assert_eq!(decode_western(b"\xa1\xa1\xa1"), "\u{3000}\u{a1}");
        assert_eq!(decode_western(b"\xa1\xbf?"), "\u{a1}\u{bf}?");
        assert_eq!(decode_western(b"caf\xe9 \xa1\xaf"), "caf\u{e9} \u{2019}");
        assert_eq!(decode_western(b"plain"), "plain");
        let korean = b"\xb0\xa1\xa1\xaf";
        assert!(holds_cp949_letters(korean));
        assert_eq!(decode_western(korean), decode_windows1252(korean));
        assert!(!holds_cp949_letters(b"didn\xa1\xaft"));
        assert_eq!(western_signs("didn\u{a1}\u{af}t"), "didn\u{2019}t");
        assert_eq!(western_signs("\u{ac00}"), "\u{ac00}");
    }

    /// Every byte survives a Windows-1252 decode and encode, so a `_us` table's text gives its bytes back.
    #[test]
    fn windows1252_round_trip() {
        let bytes: Vec<u8> = (0..=255).collect();
        assert_eq!(
            encode_windows1252(&decode_windows1252(&bytes)).as_deref(),
            Some(&bytes[..])
        );
        assert_eq!(encode_windows1252("갂"), None);
    }

    /// MAP-673 (Q-1872): cp949 double-byte text is well-formed cp949 with at least one double-byte character; plain
    /// ASCII and Latin text that is not well-formed cp949 are not.
    #[test]
    fn map_673_cp949_double_byte_text() {
        assert!(is_cp949_double_byte_text(&[0xb0, 0xa1, 0x20, 0x41]));
        assert!(is_cp949_double_byte_text(&[0x81, 0x41]));
        assert!(!is_cp949_double_byte_text(b"Plain name (+1)"));
        assert!(!is_cp949_double_byte_text(b""));
        // "Caf\xe9" and "Caf\xe9 x": a Latin letter with no valid trail byte.
        assert!(!is_cp949_double_byte_text(&[0x43, 0x61, 0x66, 0xe9]));
        assert!(!is_cp949_double_byte_text(&[0x43, 0x61, 0x66, 0xe9, 0x20, 0x78]));
    }
}
