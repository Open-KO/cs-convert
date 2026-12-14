//! The [Version] Files value of Server.ini (51l §1, MAP-201; CONV-060).

use std::io::{self, ErrorKind};

pub const MAX_BYTES: usize = 65_536;

/// The longest build text [`version_files_text`] keeps, in characters.
pub const MAX_TEXT_CHARS: usize = 32;

/// The raw value of the first `Files` key under `[Version]`. Other keys and sections are ignored.
fn files_value(bytes: &[u8]) -> io::Result<Option<&[u8]>> {
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "Server.ini exceeds its input limit",
        ));
    }
    let mut version = false;
    for line in bytes
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(bytes)
        .split(|&byte| byte == b'\n')
    {
        let line = line.trim_ascii();
        if let Some(section) = line.strip_prefix(b"[").and_then(|line| line.strip_suffix(b"]")) {
            version = section.trim_ascii().eq_ignore_ascii_case(b"Version");
        } else if version
            && let Some(equal) = line.iter().position(|&byte| byte == b'=')
            && line[..equal].trim_ascii().eq_ignore_ascii_case(b"Files")
        {
            return Ok(Some(line[equal + 1..].trim_ascii()));
        }
    }
    Ok(None)
}

/// Read the decimal version of a stock data set. Other keys and sections are ignored.
pub fn version_files(bytes: &[u8]) -> io::Result<i32> {
    let Some(value) = files_value(bytes)? else {
        return Ok(0);
    };
    let sign = usize::from(value.starts_with(b"-") || value.starts_with(b"+"));
    let digits = value[sign..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let text = std::str::from_utf8(&value[..sign + digits]).map_err(io::Error::other)?;
    text.parse().map_err(|_| {
        io::Error::new(
            ErrorKind::InvalidData,
            "Server.ini [Version] Files is outside the decimal integer range",
        )
    })
}

/// CONV-060 (Q-1852): the client's own build, the `Files` value under `[Version]`, as the text the file gives. It is
/// the client's claim, never a fingerprint. `None` when the key is missing or its value empty. Control characters
/// become `?` and the text keeps at most [`MAX_TEXT_CHARS`] characters, so nothing else of the file can show.
pub fn version_files_text(bytes: &[u8]) -> io::Result<Option<String>> {
    let Some(value) = files_value(bytes)? else {
        return Ok(None);
    };
    let text: String = String::from_utf8_lossy(value)
        .chars()
        .take(MAX_TEXT_CHARS)
        .map(|c| if c.is_control() { '?' } else { c })
        .collect();
    let text = text.trim();
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::{MAX_BYTES, MAX_TEXT_CHARS, version_files, version_files_text};

    #[test]
    fn conv_060_the_build_is_read_as_text_from_the_version_section_only() {
        let ini = b"\xef\xbb\xbf[Server]\r\nFiles=7\r\n[ Version ]\r\nIP=10\r\nfiles = 1861 \r\nFiles=9\r\n";
        assert_eq!(version_files_text(ini).unwrap().as_deref(), Some("1861"));
        assert_eq!(version_files(ini).unwrap(), 1861);
        // Text, not a number: whatever the file says is the claim.
        assert_eq!(
            version_files_text(b"[Version]\nFiles=2083b").unwrap().as_deref(),
            Some("2083b")
        );
        // A missing key, a missing section and an empty value give no build.
        assert_eq!(version_files_text(b"[Version]\nOther=1").unwrap(), None);
        assert_eq!(version_files_text(b"[Other]\nFiles=1").unwrap(), None);
        assert_eq!(version_files_text(b"[Version]\nFiles=  \n").unwrap(), None);
        assert_eq!(version_files_text(b"").unwrap(), None);
        // A long or odd value is cut and cleaned.
        let long = format!("[Version]\nFiles={}\u{7}", "9".repeat(100));
        let text = version_files_text(long.as_bytes()).unwrap().unwrap();
        assert_eq!(text.chars().count(), MAX_TEXT_CHARS);
        assert_eq!(
            version_files_text(b"[Version]\nFiles=12\x0734")
                .unwrap()
                .as_deref(),
            Some("12?34")
        );
        assert!(version_files_text(&vec![b' '; MAX_BYTES + 1]).is_err());
    }
}
