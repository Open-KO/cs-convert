//! Stock Option.ini integer settings (51l §1.1).

use std::{collections::BTreeMap, io};

pub const MAX_BYTES: usize = 256 * 1024;

#[derive(Default)]
pub struct Options(BTreeMap<(String, String), i64>);

impl Options {
    pub fn read(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Option.ini exceeds 256 KiB",
            ));
        }
        let text = if let Some(bytes) = bytes.strip_prefix(&[0xff, 0xfe]) {
            let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid UTF-16 Option.ini");
            let (units, rest) = bytes.as_chunks::<2>();
            if !rest.is_empty() {
                return Err(invalid());
            }
            String::from_utf16(&units.iter().copied().map(u16::from_le_bytes).collect::<Vec<_>>())
                .map_err(|_| invalid())?
        } else {
            String::from_utf8_lossy(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes)).into_owned()
        };
        let mut section = String::new();
        let mut options = Self::default();
        for line in text.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('[').and_then(|line| line.split_once(']')) {
                section = name.0.trim().to_ascii_lowercase();
            } else if !section.is_empty()
                && !line.starts_with([';', '#'])
                && let Some((key, value)) = line.split_once('=')
            {
                options
                    .0
                    .entry((section.clone(), key.trim().to_ascii_lowercase()))
                    .or_insert_with(|| decimal_prefix(value));
            }
        }
        Ok(options)
    }

    /// Reports whether a key was present, for translation provenance.
    pub fn get(&self, section: &str, key: &str) -> Option<i64> {
        self.0
            .get(&(section.to_ascii_lowercase(), key.to_ascii_lowercase()))
            .copied()
    }
}

fn decimal_prefix(value: &str) -> i64 {
    let value = value.trim().trim_start_matches(['\'', '"']).trim_start();
    let negative = value.starts_with('-');
    let digits = value.strip_prefix(['-', '+']).unwrap_or(value);
    let magnitude = digits
        .bytes()
        .take_while(u8::is_ascii_digit)
        .fold(0i64, |n, digit| {
            n.saturating_mul(10).saturating_add(i64::from(digit - b'0'))
        });
    if negative { -magnitude } else { magnitude }
}
