//! The [Version] Files value of Server.ini (51l §1, MAP-201).

use std::io::{self, ErrorKind};

pub const MAX_BYTES: usize = 65_536;

/// Read the decimal version of a stock data set. Other keys and sections are ignored.
pub fn version_files(bytes: &[u8]) -> io::Result<i32> {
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
            let value = line[equal + 1..].trim_ascii_start();
            let sign = usize::from(value.starts_with(b"-") || value.starts_with(b"+"));
            let digits = value[sign..]
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            let text = std::str::from_utf8(&value[..sign + digits]).map_err(io::Error::other)?;
            return text.parse().map_err(|_| {
                io::Error::new(
                    ErrorKind::InvalidData,
                    "Server.ini [Version] Files is outside the decimal integer range",
                )
            });
        }
    }
    Ok(0)
}
