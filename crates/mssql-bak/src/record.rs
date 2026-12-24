//! Data records in the FixedVar format.
//!
//! Byte 0 holds the status bits: the record type in bits 1–3 (0 primary, 1 forwarded, 2 forwarding stub,
//! 3 index, 4 blob fragment, 5 ghost index, 6 ghost data, 7 ghost version), 0x10 a null bitmap, 0x20 variable-length
//! columns, 0x40 a versioning tag. Bytes 2–3 give the offset of the column count, which follows the fixed-length
//! data. Then: the null bitmap (one bit per column, set for NULL); the count of variable-length columns; one 2-byte
//! end offset per variable-length column (from the record start; the high bit marks a "complex" column such as a
//! text pointer); the variable-length data. A forwarding stub is a status byte and the 8-byte address of the
//! forwarded record.

use crate::{
    error::{Error, Result},
    page::{Page, PageId, le16},
};

/// A record's type from its status bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecordType {
    Primary,
    Forwarded,
    ForwardingStub,
    Index,
    BlobFragment,
    GhostIndex,
    GhostData,
    GhostVersion,
}

impl RecordType {
    fn from_status(status: u8) -> Self {
        match (status >> 1) & 7 {
            0 => Self::Primary,
            1 => Self::Forwarded,
            2 => Self::ForwardingStub,
            3 => Self::Index,
            4 => Self::BlobFragment,
            5 => Self::GhostIndex,
            6 => Self::GhostData,
            _ => Self::GhostVersion,
        }
    }
}

pub(crate) fn record_type(page: &Page, offset: usize) -> RecordType {
    RecordType::from_status(page.bytes()[offset])
}

/// A row address: page and slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Rid {
    pub page: PageId,
    pub slot: u16,
}

impl Rid {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Rid {
            page: PageId::from_bytes(&bytes[0..6]),
            slot: le16(bytes, 6),
        }
    }
}

/// Reads a forwarding stub's target.
pub(crate) fn forwarding_target(page: &Page, offset: usize) -> Result<Rid> {
    if offset + 9 > page.record_limit() {
        return Err(Error::malformed(format!(
            "page {}: forwarding stub at {offset} runs past the slot array",
            page.id
        )));
    }
    Ok(Rid::from_bytes(&page.bytes()[offset + 1..offset + 9]))
}

/// A parsed primary or forwarded data record, borrowing its page.
pub(crate) struct DataRecord<'a> {
    bytes: &'a [u8],
    start: usize,
    end_fixed: usize,
    column_count: usize,
    null_bitmap: &'a [u8],
    /// (start, end, complex) of each variable-length column, offsets into the page.
    vars: Vec<(usize, usize, bool)>,
    page: PageId,
}

impl<'a> DataRecord<'a> {
    pub fn parse(page: &'a Page, start: usize) -> Result<Self> {
        let bytes = page.bytes();
        let limit = page.record_limit();
        let id = page.id;
        let bad = |what: &str| Error::malformed(format!("page {id}: record at {start}: {what}"));
        if start + 4 > limit {
            return Err(bad("header runs past the slot array"));
        }
        let status = bytes[start];
        match RecordType::from_status(status) {
            RecordType::Primary | RecordType::Forwarded => {}
            other => return Err(bad(&format!("not a data record ({other:?})"))),
        }
        if status & 0x10 == 0 {
            return Err(Error::unsupported(format!(
                "page {id}: record at {start} has no null bitmap (a layout this reader does not know)"
            )));
        }
        let end_fixed = usize::from(le16(bytes, start + 2));
        if end_fixed < 4 || start + end_fixed + 2 > limit {
            return Err(bad("fixed-length part out of range"));
        }
        let mut at = start + end_fixed;
        let column_count = usize::from(le16(bytes, at));
        at += 2;
        let bitmap_len = column_count.div_ceil(8);
        if at + bitmap_len > limit {
            return Err(bad("null bitmap runs past the slot array"));
        }
        let null_bitmap = &bytes[at..at + bitmap_len];
        at += bitmap_len;
        let mut vars = Vec::new();
        if status & 0x20 != 0 {
            if at + 2 > limit {
                return Err(bad("variable column count runs past the slot array"));
            }
            let var_count = usize::from(le16(bytes, at));
            at += 2;
            if at + 2 * var_count > limit {
                return Err(bad("variable column offsets run past the slot array"));
            }
            let mut data = at + 2 * var_count;
            for k in 0..var_count {
                let raw = le16(bytes, at + 2 * k);
                let end = start + usize::from(raw & 0x7fff);
                if end < data || end > limit {
                    return Err(bad(&format!("variable column {} ends at {end}", k + 1)));
                }
                vars.push((data, end, raw & 0x8000 != 0));
                data = end;
            }
        }
        Ok(Self {
            bytes,
            start,
            end_fixed,
            column_count,
            null_bitmap,
            vars,
            page: id,
        })
    }

    pub fn column_count(&self) -> usize {
        self.column_count
    }

    /// Whether the null bit at `index` (0-based) is set. The index must be below the record's column count.
    pub fn is_null(&self, index: usize) -> Result<bool> {
        if index >= self.column_count {
            return Err(Error::unsupported(format!(
                "page {}: record at {} has {} columns, fewer than the table's column {} \
                 (a row written before the column was added)",
                self.page,
                self.start,
                self.column_count,
                index + 1
            )));
        }
        Ok(self.null_bitmap[index / 8] >> (index % 8) & 1 == 1)
    }

    /// The fixed-length bytes at record offset `offset`, `len` long.
    pub fn fixed(&self, offset: usize, len: usize) -> Result<&'a [u8]> {
        if offset < 4 || offset + len > self.end_fixed {
            return Err(Error::malformed(format!(
                "page {}: record at {}: fixed column at {offset} (+{len}) outside the fixed part ({} bytes)",
                self.page, self.start, self.end_fixed
            )));
        }
        Ok(&self.bytes[self.start + offset..self.start + offset + len])
    }

    /// Variable-length column `index` (1-based), with its complex bit, or `None` past the record's count.
    pub fn var(&self, index: usize) -> Option<(&'a [u8], bool)> {
        let &(start, end, complex) = self.vars.get(index.checked_sub(1)?)?;
        Some((&self.bytes[start..end], complex))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ErrorKind,
        fixture::{PageSpec, forwarding_stub, pid},
    };

    /// A data page with one slot (its record limit 8190) and `record` placed to end `room` bytes before that limit.
    fn page_with(record: &[u8], room: usize) -> (Page, usize) {
        let mut bytes = PageSpec::new(pid(40), 1, 77, 0).build();
        bytes[22..24].copy_from_slice(&1u16.to_le_bytes());
        let start = 8190 - room - record.len();
        bytes[start..start + record.len()].copy_from_slice(record);
        bytes[8190..8192].copy_from_slice(&(start as u16).to_le_bytes());
        let page = Page::from_raw(pid(40), bytes.into_boxed_slice()).unwrap();
        assert_eq!(page.record_limit(), 8190);
        (page, start)
    }

    /// A record's column count and its variable-length columns with their complex bits.
    type Parsed = (usize, Vec<(Vec<u8>, bool)>);

    /// Parses `record` placed to end exactly at the record limit.
    fn parse_at_limit(record: &[u8]) -> Result<Parsed> {
        let (page, start) = page_with(record, 0);
        let parsed = DataRecord::parse(&page, start)?;
        let vars = (1..)
            .map_while(|k| parsed.var(k))
            .map(|(bytes, complex)| (bytes.to_vec(), complex))
            .collect();
        Ok((parsed.column_count(), vars))
    }

    fn malformed(record: &[u8], what: &str) {
        match parse_at_limit(record) {
            Ok(_) => panic!("{record:?}: expected {what}"),
            Err(error) => {
                assert_eq!(error.kind(), ErrorKind::Malformed, "{error}");
                assert!(error.message().contains(what), "{record:?}: {error}");
            }
        }
    }

    #[test]
    fn reads_every_record_type() {
        let kinds: Vec<RecordType> = (0..8u8).map(|t| RecordType::from_status(t << 1 | 0x30)).collect();
        assert_eq!(
            kinds,
            [
                RecordType::Primary,
                RecordType::Forwarded,
                RecordType::ForwardingStub,
                RecordType::Index,
                RecordType::BlobFragment,
                RecordType::GhostIndex,
                RecordType::GhostData,
                RecordType::GhostVersion,
            ]
        );
        for (t, name) in [
            (3u8, "Index"),
            (5, "GhostIndex"),
            (6, "GhostData"),
            (7, "GhostVersion"),
        ] {
            malformed(
                &[t << 1 | 0x10, 0, 4, 0, 0, 0],
                &format!("not a data record ({name})"),
            );
        }
    }

    #[test]
    fn a_record_that_fills_its_room_exactly_is_read() {
        // Two variable-length columns, the second ending at the record limit: the header, two fixed bytes, the
        // column count and null bitmap, the variable column count and end offsets, then the data.
        let mut record = vec![0x30, 0, 6, 0, 0xaa, 0xbb, 3, 0, 0b100, 2, 0];
        record.extend_from_slice(&16u16.to_le_bytes());
        record.extend_from_slice(&(19u16 | 0x8000).to_le_bytes());
        record.extend_from_slice(b"xyzw");
        let (columns, vars) = parse_at_limit(&record).unwrap();
        assert_eq!(columns, 3);
        assert_eq!(vars, [(b"x".to_vec(), false), (b"yzw".to_vec(), true)]);

        let (page, start) = page_with(&record, 0);
        let parsed = DataRecord::parse(&page, start).unwrap();
        assert_eq!(parsed.fixed(4, 2).unwrap(), [0xaa, 0xbb]);
        assert!(parsed.is_null(2).unwrap());
        assert!(!parsed.is_null(1).unwrap());
        assert!(parsed.is_null(3).is_err());
        assert_eq!(parsed.var(0), None);
        for (offset, len) in [(3, 1), (5, 2)] {
            let error = parsed.fixed(offset, len).unwrap_err();
            assert!(
                error.message().contains("outside the fixed part (6 bytes)"),
                "{error}"
            );
        }
    }

    #[test]
    fn checks_each_part_of_a_record_against_the_slot_array() {
        // The header alone fits; then its column count does not.
        malformed(&[0x10, 0, 4, 0], "fixed-length part out of range");
        malformed(&[0x10, 0, 4], "header runs past the slot array");
        // The column count fits exactly, with no columns.
        assert_eq!(parse_at_limit(&[0x10, 0, 4, 0, 0, 0]).unwrap(), (0, vec![]));
        malformed(&[0x10, 0, 4, 0, 0], "fixed-length part out of range");
        // A fixed part shorter than the header.
        let (page, start) = page_with(&[0x10, 0, 3, 0, 0, 0, 0, 0], 40);
        let error = DataRecord::parse(&page, start).err().expect("refused");
        assert!(
            error.message().contains("fixed-length part out of range"),
            "{error}"
        );
        // The null bitmap: nine columns take two bytes.
        assert_eq!(parse_at_limit(&[0x10, 0, 4, 0, 9, 0, 0, 1]).unwrap(), (9, vec![]));
        malformed(&[0x10, 0, 4, 0, 9, 0, 0], "null bitmap runs past the slot array");
        // The variable-length column count.
        assert_eq!(
            parse_at_limit(&[0x30, 0, 4, 0, 1, 0, 0, 0, 0]).unwrap(),
            (1, vec![])
        );
        malformed(
            &[0x30, 0, 4, 0, 1, 0, 0, 0],
            "variable column count runs past the slot array",
        );
        // Three column end offsets take six bytes; the columns are empty and end at the limit.
        let ends = [15u8, 0, 15, 0, 15, 0];
        let mut fits = vec![0x30, 0, 4, 0, 1, 0, 0, 3, 0];
        fits.extend_from_slice(&ends);
        let (_, vars) = parse_at_limit(&fits).unwrap();
        assert_eq!(vars.len(), 3);
        fits.pop();
        malformed(&fits, "variable column offsets run past the slot array");
    }

    #[test]
    fn refuses_a_record_without_a_null_bitmap() {
        let (page, start) = page_with(&[0x00, 0, 4, 0, 0, 0], 40);
        let error = DataRecord::parse(&page, start).err().expect("refused");
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        assert!(error.message().contains("no null bitmap"), "{error}");
    }

    #[test]
    fn reads_a_forwarding_stub_that_ends_at_the_slot_array() {
        let stub = forwarding_stub(pid(812), 5);
        let (page, start) = page_with(&stub, 0);
        assert_eq!(record_type(&page, start), RecordType::ForwardingStub);
        assert_eq!(
            forwarding_target(&page, start).unwrap(),
            Rid {
                page: pid(812),
                slot: 5
            }
        );
        let (page, start) = page_with(&stub[..8], 0);
        let error = forwarding_target(&page, start).unwrap_err();
        assert!(
            error
                .message()
                .contains("forwarding stub at 8182 runs past the slot array"),
            "{error}"
        );
    }
}
