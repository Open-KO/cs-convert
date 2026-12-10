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
}
