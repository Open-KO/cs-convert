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
