//! Packs of later clients (50 CONV-016): a folder's files kept in one pack, `<folder>\<folder>.hdr` (the index)
//! beside `<folder>\<folder>.src` (the bytes). Each index entry names a file below the folder and its range in the
//! `.src`; nothing else of the pack is read.

use std::{fmt, io};

use crate::text::decode_cp949;

/// The largest index read.
pub const MAX_INDEX_BYTES: u64 = 16 * 1024 * 1024;
/// The most entries an index may hold.
pub const MAX_ENTRIES: usize = 200_000;
/// The longest entry name, in bytes.
pub const MAX_NAME_BYTES: usize = 255;
/// Form B's first field.
const FORM_B_MARK: u32 = 200_000;

/// The two index forms, told apart by which one parses to the exact end of the index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Form {
    /// `u32` entry count, then per entry a `u32` name length, the name, `u32` offset and `u32` size.
    A,
    /// `u32` 200000, a `u32` not interpreted, then entries to the end: a `u16` name length, the name (CP949), `u32`
    /// offset and `u32` size.
    B,
}

impl Form {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
        }
    }
}

impl fmt::Display for Form {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One file of a pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The path below the pack's folder, as stored: `\` separators, any case.
    pub name: String,
    /// The file's first byte in the `.src`.
    pub offset: u64,
    pub size: u64,
}

/// A parsed pack index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Index {
    pub form: Form,
    pub entries: Vec<Entry>,
}

/// Reads a pack index whose `.src` holds `src_len` bytes. An index that parses in neither form (or in both), is over
/// [`MAX_INDEX_BYTES`], has over [`MAX_ENTRIES`] entries, a name of 0 or over [`MAX_NAME_BYTES`] bytes or not in
/// CP949, a name component that is empty, `.` or `..`, or a range outside the `.src`, is refused as a whole.
pub fn read_index(index: &[u8], src_len: u64) -> io::Result<Index> {
    if index.len() as u64 > MAX_INDEX_BYTES {
        return Err(invalid(format!("the index is over {MAX_INDEX_BYTES} bytes")));
    }
    let (form, raw) = match (form_a(index), form_b(index)) {
        (Some(entries), None) => (Form::A, entries),
        (None, Some(entries)) => (Form::B, entries),
        (Some(_), Some(_)) => return Err(invalid("the index parses in both forms".into())),
        (None, None) => return Err(invalid("the index parses in neither form".into())),
    };
    if raw.len() > MAX_ENTRIES {
        return Err(invalid(format!("over {MAX_ENTRIES} entries")));
    }
    let entries = raw
        .into_iter()
        .enumerate()
        .map(|(number, (name, offset, size))| {
            entry(name, offset, size, src_len).map_err(|reason| invalid(format!("entry {number}: {reason}")))
        })
        .collect::<io::Result<_>>()?;
    Ok(Index { form, entries })
}

type Raw<'a> = (&'a [u8], u32, u32);

fn entry(name: &[u8], offset: u32, size: u32, src_len: u64) -> Result<Entry, String> {
    if name.is_empty() || name.len() > MAX_NAME_BYTES {
        return Err(format!("a name of {} bytes", name.len()));
    }
    let name = decode_cp949(name).map_err(|_| "a name not in CP949".to_owned())?;
    if name
        .split(['\\', '/'])
        .any(|component| matches!(component, "" | "." | ".."))
    {
        return Err("a name with an empty, `.` or `..` component".into());
    }
    let (offset, size) = (u64::from(offset), u64::from(size));
    if offset + size > src_len {
        return Err(format!("a range outside the {src_len}-byte .src"));
    }
    Ok(Entry {
        name: name.into_owned(),
        offset,
        size,
    })
}

/// Form A, or `None` when it does not parse to the exact end.
fn form_a(index: &[u8]) -> Option<Vec<Raw<'_>>> {
    let mut fields = index;
    let count = u32_field(&mut fields)? as usize;
    // Each entry takes at least 12 bytes, which bounds what is allocated whatever the count says.
    let mut entries = Vec::with_capacity(count.min(fields.len() / 12));
    for _ in 0..count {
        let len = u32_field(&mut fields)? as usize;
        entries.push(name_and_range(&mut fields, len)?);
    }
    fields.is_empty().then_some(entries)
}

/// Form B, or `None` when it does not parse to the exact end.
fn form_b(index: &[u8]) -> Option<Vec<Raw<'_>>> {
    let mut fields = index;
    if u32_field(&mut fields)? != FORM_B_MARK {
        return None;
    }
    u32_field(&mut fields)?;
    let mut entries = Vec::new();
    while !fields.is_empty() {
        let (len, rest) = fields.split_first_chunk::<2>()?;
        fields = rest;
        entries.push(name_and_range(
            &mut fields,
            usize::from(u16::from_le_bytes(*len)),
        )?);
    }
    Some(entries)
}

fn name_and_range<'a>(fields: &mut &'a [u8], len: usize) -> Option<Raw<'a>> {
    let (name, rest) = fields.split_at_checked(len)?;
    *fields = rest;
    let offset = u32_field(fields)?;
    let size = u32_field(fields)?;
    Some((name, offset, size))
}

fn u32_field(fields: &mut &[u8]) -> Option<u32> {
    let (value, rest) = fields.split_first_chunk::<4>()?;
    *fields = rest;
    Some(u32::from_le_bytes(*value))
}

fn invalid(reason: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic form A index of `entries` (name, offset, size).
    fn form_a_index(entries: &[(&[u8], u32, u32)]) -> Vec<u8> {
        let mut bytes = (entries.len() as u32).to_le_bytes().to_vec();
        for (name, offset, size) in entries {
            bytes.extend((name.len() as u32).to_le_bytes());
            bytes.extend(*name);
            bytes.extend(offset.to_le_bytes());
            bytes.extend(size.to_le_bytes());
        }
        bytes
    }

    /// A synthetic form B index of `entries`.
    fn form_b_index(entries: &[(&[u8], u32, u32)]) -> Vec<u8> {
        let mut bytes = FORM_B_MARK.to_le_bytes().to_vec();
        bytes.extend(0x1234_5678_u32.to_le_bytes());
        for (name, offset, size) in entries {
            bytes.extend((name.len() as u16).to_le_bytes());
            bytes.extend(*name);
            bytes.extend(offset.to_le_bytes());
            bytes.extend(size.to_le_bytes());
        }
        bytes
    }

    // CONV-016: both forms parse to their entries, in index order.
    #[test]
    fn both_index_forms_parse() {
        let entries: &[(&[u8], u32, u32)] = &[(b"a.uif", 0, 3), (b"Sub\\B.DXT", 3, 4), (b"c.tbl", 7, 0)];
        for (form, index) in [(Form::A, form_a_index(entries)), (Form::B, form_b_index(entries))] {
            let parsed = read_index(&index, 7).unwrap();
            assert_eq!(parsed.form, form);
            assert_eq!(
                parsed
                    .entries
                    .iter()
                    .map(|entry| (entry.name.as_str(), entry.offset, entry.size))
                    .collect::<Vec<_>>(),
                [("a.uif", 0, 3), ("Sub\\B.DXT", 3, 4), ("c.tbl", 7, 0)]
            );
        }
        // An empty pack of either form.
        assert_eq!(read_index(&form_a_index(&[]), 0).unwrap().entries, []);
        assert_eq!(read_index(&form_b_index(&[]), 0).unwrap().form, Form::B);
    }

    // CONV-016: each refusal fails the pack as a whole.
    #[test]
    fn every_refusal_fails_the_whole_index() {
        let refused = |index: Vec<u8>, src_len: u64, reason: &str| {
            let error = read_index(&index, src_len).unwrap_err();
            assert!(error.to_string().contains(reason), "{error} (expected {reason})");
        };
        // Neither form: a short index, bytes left over after form A's count, a form B entry cut short.
        refused(vec![1, 0], 10, "neither form");
        let mut extra = form_a_index(&[(b"a", 0, 1)]);
        extra.push(0);
        refused(extra, 10, "neither form");
        let mut cut = form_b_index(&[(b"a", 0, 1)]);
        cut.pop();
        refused(cut, 10, "neither form");
        // Over the size limit.
        refused(vec![0; MAX_INDEX_BYTES as usize + 1], 0, "over");
        // Over 200,000 entries, in each form.
        let mut many = ((MAX_ENTRIES + 1) as u32).to_le_bytes().to_vec();
        for _ in 0..=MAX_ENTRIES {
            many.extend(1_u32.to_le_bytes());
            many.push(b'a');
            many.extend([0; 8]);
        }
        refused(many, 0, "over 200000 entries");
        let names = vec![(&b"a"[..], 0, 0); MAX_ENTRIES + 1];
        refused(form_b_index(&names), 0, "over 200000 entries");
        // Exactly 200,000 is allowed.
        assert_eq!(
            read_index(&form_b_index(&names[1..]), 0).unwrap().entries.len(),
            MAX_ENTRIES
        );
        // Names of 0 and 256 bytes; 255 is allowed.
        refused(form_a_index(&[(b"", 0, 0)]), 0, "a name of 0 bytes");
        let long = vec![b'a'; MAX_NAME_BYTES + 1];
        refused(form_b_index(&[(&long, 0, 0)]), 0, "a name of 256 bytes");
        assert!(read_index(&form_b_index(&[(&long[1..], 0, 0)]), 0).is_ok());
        // Empty, `.` and `..` components.
        for name in [&b"a\\\\b"[..], b"\\a", b"a\\", b".\\a", b"a\\..\\b", b".."] {
            refused(form_a_index(&[(name, 0, 0)]), 0, "component");
        }
        // A range past the end of the `.src`, by its offset or its size.
        refused(form_a_index(&[(b"a", 0, 11)]), 10, "outside");
        refused(form_b_index(&[(b"a", 11, 0)]), 10, "outside");
        refused(form_b_index(&[(b"a", u32::MAX, u32::MAX)]), 10, "outside");
        // A name that is not CP949.
        refused(form_b_index(&[(b"\xff\xff", 0, 0)]), 0, "CP949");
    }
}
