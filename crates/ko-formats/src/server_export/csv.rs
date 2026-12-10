use std::borrow::Cow;
use std::io::{self, BufRead, Read};

use super::{Encoding, MAX_FILE_BYTES, MAX_ROW_BYTES};

/// Read the header without buffering any data rows.
pub(super) fn header(reader: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut byte = [0];
    while bytes.len() <= MAX_ROW_BYTES + 1 && reader.read(&mut byte)? != 0 {
        if byte[0] == b'\n' {
            break;
        }
        bytes.push(byte[0]);
    }
    Ok(bytes)
}

pub(super) struct Records<R> {
    reader: R,
    remaining: u64,
    pub line: usize,
}

impl<R: BufRead> Records<R> {
    pub fn new(reader: R, header_len: usize) -> Self {
        Self {
            reader,
            remaining: MAX_FILE_BYTES.saturating_sub(header_len as u64),
            line: 1,
        }
    }

    pub fn next(&mut self, bytes: &mut Vec<u8>) -> io::Result<bool> {
        bytes.clear();
        let mut state = FieldState::Start;
        loop {
            let chunk = self.reader.fill_buf()?;
            if chunk.is_empty() {
                if state == FieldState::Quoted {
                    return Err(io::Error::other("unterminated quoted field"));
                }
                if bytes.len() > MAX_ROW_BYTES {
                    return Err(io::Error::other("row exceeds 64 KiB"));
                }
                let has_record = !bytes.is_empty();
                self.line += usize::from(has_record);
                return Ok(has_record);
            }
            let mut consumed = 0;
            let mut ended = false;
            for &byte in chunk {
                consumed += 1;
                if byte == b'\n' {
                    self.line += 1;
                    if state != FieldState::Quoted {
                        if bytes.last() == Some(&b'\r') {
                            bytes.pop();
                        }
                        ended = true;
                        break;
                    }
                }
                state = match (state, byte) {
                    (FieldState::Start | FieldState::AfterQuote, b'"') => FieldState::Quoted,
                    (FieldState::Quoted, b'"') => FieldState::AfterQuote,
                    (FieldState::Quoted, _) => FieldState::Quoted,
                    (_, b',') => FieldState::Start,
                    _ => FieldState::Unquoted,
                };
                // Only a possible CR LF terminator may extend past the record limit.
                if bytes.len() >= MAX_ROW_BYTES
                    && !(bytes.len() == MAX_ROW_BYTES && byte == b'\r' && state != FieldState::Quoted)
                {
                    return Err(io::Error::other("row exceeds 64 KiB"));
                }
                bytes.push(byte);
            }
            self.remaining = self
                .remaining
                .checked_sub(consumed as u64)
                .ok_or_else(|| io::Error::other("file exceeds 1 GiB"))?;
            self.reader.consume(consumed);
            if ended {
                return Ok(true);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FieldState {
    Start,
    Unquoted,
    Quoted,
    AfterQuote,
}

pub(super) fn header_fields(bytes: &[u8], encoding: Encoding) -> Result<Vec<Cow<'_, [u8]>>, &'static str> {
    let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    if bytes.len() > MAX_ROW_BYTES {
        return Err("row exceeds 64 KiB");
    }
    let bytes = if let Some(bytes) = bytes.strip_prefix(b"\xef\xbb\xbf") {
        if encoding != Encoding::Utf8 {
            return Err("BOM requires utf-8");
        }
        bytes
    } else {
        bytes
    };
    fields(bytes)
}

pub(super) const DECODE_ERROR: &str = "cannot decode CSV in the declared encoding";
pub(super) const UNREAD_DECODE_WARNING: &str = "cannot decode unread CSV column in the declared encoding";

pub(super) fn decode(bytes: &[u8], encoding: Encoding) -> Result<Cow<'_, str>, &'static str> {
    encoding.decode(bytes).ok_or(DECODE_ERROR)
}

pub(super) fn fields(mut row: &[u8]) -> Result<Vec<Cow<'_, [u8]>>, &'static str> {
    let mut result = Vec::new();
    loop {
        if let Some(content) = row.strip_prefix(b"\"") {
            let mut rest = content;
            let mut unescaped = None::<Vec<u8>>;
            loop {
                let quote = rest
                    .iter()
                    .position(|&byte| byte == b'"')
                    .ok_or("unterminated quoted field")?;
                let part = &rest[..quote];
                rest = &rest[quote + 1..];
                if let Some(next) = rest.strip_prefix(b"\"") {
                    let value = unescaped.get_or_insert_with(Vec::new);
                    value.extend_from_slice(part);
                    value.push(b'"');
                    rest = next;
                } else {
                    result.push(match unescaped {
                        Some(mut value) => {
                            value.extend_from_slice(part);
                            Cow::Owned(value)
                        }
                        None => Cow::Borrowed(part),
                    });
                    row = rest;
                    break;
                }
            }
        } else {
            let end = row.iter().position(|&byte| byte == b',').unwrap_or(row.len());
            let field = &row[..end];
            if field.iter().any(|&byte| matches!(byte, b'"' | b'\r' | b'\n')) {
                return Err("invalid unquoted field");
            }
            result.push(Cow::Borrowed(field));
            row = &row[end..];
        }
        if row.is_empty() {
            return Ok(result);
        }
        row = row
            .strip_prefix(b",")
            .ok_or("expected comma after quoted field")?;
    }
}

/// Exercise the same bounded record, decoding and field parsers used by the export reader.
#[doc(hidden)]
pub fn check_csv(bytes: &[u8], encoding: Encoding) -> Result<(), String> {
    check_csv_cells(bytes, encoding, |_| true)
}

/// Exercise both strict and unread cell decoding on the same byte tokenizer.
#[doc(hidden)]
pub fn check_csv_cells(
    bytes: &[u8],
    encoding: Encoding,
    is_read: impl Fn(usize) -> bool,
) -> Result<(), String> {
    let mut bytes = bytes;
    let header_bytes = header(&mut bytes).map_err(|error| error.to_string())?;
    check_cells(header_fields(&header_bytes, encoding)?, encoding, &is_read)?;
    let mut records = Records::new(bytes, header_bytes.len() + 1);
    let mut row = Vec::new();
    loop {
        let line = records.line + 1;
        if !records
            .next(&mut row)
            .map_err(|error| format!("line {line}: {error}"))?
        {
            return Ok(());
        }
        check_cells(fields(&row)?, encoding, &is_read)?;
    }
}

fn check_cells(
    fields: Vec<Cow<'_, [u8]>>,
    encoding: Encoding,
    is_read: &impl Fn(usize) -> bool,
) -> Result<(), &'static str> {
    for (index, field) in fields.iter().enumerate() {
        if let Err(reason) = decode(field, encoding)
            && is_read(index)
        {
            return Err(reason);
        }
    }
    Ok(())
}
