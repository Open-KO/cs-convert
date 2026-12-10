//! The chat word-filter list `Data\slander_us.tbl` (51g §3).

use std::io::{self, Read};

const MAX_BYTES: usize = 1024 * 1024;
const MAGIC: &[u8] = b"SLAM";

/// The words of the list in file order, as stock bytes: lower-cased, and with each space dropped together with the
/// byte after it (51g §3.2). An encrypted body without the `SLAM` magic gives no words, as in the stock client.
pub fn read(reader: impl Read) -> io::Result<Vec<Vec<u8>>> {
    let mut bytes = Vec::new();
    reader.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "word list exceeds the reader size limit",
        ));
    }
    Ok(from_slice(&bytes))
}

pub fn from_slice(bytes: &[u8]) -> Vec<Vec<u8>> {
    let text = match bytes.split_first_chunk::<4>() {
        Some((checksum, body)) if !body.is_empty() && u32::from_le_bytes(*checksum) == crc32(body) => {
            let mut body = body.to_vec();
            cipher(&mut body, false);
            match body.strip_prefix(MAGIC) {
                Some(text) => text.to_vec(),
                None => return Vec::new(),
            }
        }
        _ => bytes.to_vec(),
    };
    text.split(|byte| matches!(byte, b'\r' | b'\n'))
        .filter(|line| !line.is_empty())
        .map(|line| {
            let mut word = Vec::with_capacity(line.len());
            let mut bytes = line.iter();
            while let Some(&byte) = bytes.next() {
                if byte == b' ' {
                    bytes.next();
                } else {
                    word.push(byte.to_ascii_lowercase());
                }
            }
            word
        })
        .collect()
}

/// The encrypted form of a word-list text: checksum, then the `SLAM` magic and the text under the stream cipher.
pub fn encode(text: &[u8]) -> Vec<u8> {
    let mut body = [MAGIC, text].concat();
    cipher(&mut body, true);
    let mut bytes = crc32(&body).to_le_bytes().to_vec();
    bytes.extend(body);
    bytes
}

/// 51g §1.2's stream cipher with the word list's constants; the key advances with each stored byte.
fn cipher(bytes: &mut [u8], encode: bool) {
    let mut key = 1124_u16;
    for byte in bytes {
        let plain_or_stored = *byte;
        *byte ^= (key >> 8) as u8;
        let stored = if encode { *byte } else { plain_or_stored };
        key = key
            .wrapping_add(u16::from(stored))
            .wrapping_mul(52845)
            .wrapping_add(22719);
    }
}

/// The common CRC-32 (reflected polynomial 0xEDB88320, initial value and final complement 0xFFFFFFFF).
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slander_crc32_is_the_common_one() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn slander_encrypted_and_plain_lists_split_into_words() {
        let text = b"Alpha\r\n\r\nab cd\nlast \r";
        let expected = [b"alpha".to_vec(), b"abd".to_vec(), b"last".to_vec()];
        let encoded = encode(text);
        assert_ne!(&encoded[4..8], MAGIC);
        assert_eq!(from_slice(&encoded), expected);
        assert_eq!(read(encoded.as_slice()).unwrap(), expected);
        // A checksum that does not match makes the whole file plain text.
        assert_eq!(from_slice(text), expected);
        assert_eq!(from_slice(b"abc"), [b"abc".to_vec()]);
        assert!(from_slice(b"").is_empty());
    }

    #[test]
    fn slander_encrypted_list_without_the_magic_is_empty() {
        let mut body = b"SLAXword".to_vec();
        cipher(&mut body, true);
        let mut bytes = crc32(&body).to_le_bytes().to_vec();
        bytes.extend(body);
        assert!(from_slice(&bytes).is_empty());
    }

    #[test]
    fn slander_oversized_list_is_refused() {
        assert!(read(vec![b'a'; MAX_BYTES + 1].as_slice()).is_err());
    }
}
