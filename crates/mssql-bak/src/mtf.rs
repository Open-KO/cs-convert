//! The backup container: Microsoft Tape Format (MTF) 1.00a descriptor blocks (DBLKs) and data streams.
//!
//! Layouts follow the MTF specification (see the README): the 52-byte common block header with its word-wise XOR
//! checksum, the TAPE and SSET fixed fields, the soft filemark block, and the 22-byte stream header with its own
//! checksum. Streams are 4-byte aligned; the SPAD stream ends a DBLK's streams. A SQL Server backup adds its own
//! DBLK types (`MSCI`, `MSDA`, `MSTL`, `MSLS`); the database's data file pages travel in `MQDA` streams inside
//! `MSDA` blocks, written as a variable-length stream (STREAM_VARIABLE, the last piece STREAM_VAR_END).

use crate::{
    error::{Error, Refusal, Result},
    source::Source,
};

pub(crate) const DB_HEADER_LEN: usize = 52;
pub(crate) const STREAM_HEADER_LEN: usize = 22;
/// MTF 1.00a: a DBLK is at most 1024 bytes.
const MAX_DBLK_LEN: u16 = 1024;

// Common block header attribute bits.
const MTF_COMPRESSION: u32 = 1 << 2;
const MTF_ENCRYPTION: u32 = 1 << 17; // SSET only

// SSET attribute bits.
const SSET_COPY: u32 = 1 << 1;
const SSET_NORMAL: u32 = 1 << 2;
const SSET_DIFFERENTIAL: u32 = 1 << 3;
const SSET_INCREMENTAL: u32 = 1 << 4;
const SSET_DAILY: u32 = 1 << 5;

// Stream file system attribute bits.
const STREAM_IS_SPARSE: u16 = 1 << 3;
// Stream media format attribute bits.
const STREAM_CONTINUE: u16 = 1 << 0;
const STREAM_VARIABLE: u16 = 1 << 1;
const STREAM_VAR_END: u16 = 1 << 2;
const STREAM_ENCRYPTED: u16 = 1 << 3;
const STREAM_COMPRESSED: u16 = 1 << 4;

/// What the MTF layer found.
#[derive(Debug, Clone)]
pub struct MtfInfo {
    /// The format logical block size from the TAPE DBLK: 512 or 1024.
    pub format_logical_block: u16,
    /// The MTF major version from the TAPE DBLK.
    pub mtf_major: u8,
    /// The backup software's version from the SSET DBLK (for SQL Server, its major version: 8 for SQL Server 2000).
    pub software_version: (u8, u8),
    /// The SSET backup-type attribute bits 1–5 (copy, normal, differential, incremental, daily).
    pub set_type_bits: u32,
    /// The DBLK types in file order, with their counts, for diagnostics.
    pub blocks: Vec<([u8; 4], usize)>,
    /// The SSET's media write date: when the backup set was written.
    pub written: Option<MtfDate>,
    /// The SSET's time zone: the local time's offset from UTC in 15-minute steps, or `None` when the time is local
    /// and not coordinated with UTC (the value 127).
    pub time_zone_quarters: Option<i8>,
    /// The bytes of the streams in `MSTL` blocks, the backup's transaction log section (not replayed).
    pub log_bytes: u64,
}

/// An MTF_DATE_TIME: a 40-bit big-endian packed date and time (MTF 1.00a §4.3): year 14 bits, month 4, day 5,
/// hour 5, minute 6, second 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MtfDate {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl MtfDate {
    /// Unpacks the five bytes; all zeros (an unknown date) and out-of-range fields give `None`.
    pub fn unpack(bytes: [u8; 5]) -> Option<Self> {
        let mut packed = [0u8; 8];
        packed[3..].copy_from_slice(&bytes);
        let v = u64::from_be_bytes(packed);
        let date = Self {
            year: (v >> 26) as u16,
            month: (v >> 22 & 0xf) as u8,
            day: (v >> 17 & 0x1f) as u8,
            hour: (v >> 12 & 0x1f) as u8,
            minute: (v >> 6 & 0x3f) as u8,
            second: (v & 0x3f) as u8,
        };
        let valid = v != 0
            && (1..=12).contains(&date.month)
            && (1..=31).contains(&date.day)
            && date.hour < 24
            && date.minute < 60
            && date.second < 60;
        valid.then_some(date)
    }
}

impl std::fmt::Display for MtfDate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// One piece of a data stream: `len` bytes at file offset `offset`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Segment {
    pub offset: u64,
    pub len: u64,
}

/// A logical data stream made of one or more segments.
#[derive(Debug, Clone, Default)]
pub(crate) struct DataStream {
    pub segments: Vec<Segment>,
}

impl DataStream {
    pub fn len(&self) -> u64 {
        self.segments.iter().map(|s| s.len).sum()
    }

    /// The file offset of logical offset `offset`.
    pub fn file_offset(&self, mut offset: u64) -> u64 {
        for segment in &self.segments {
            if offset < segment.len {
                return segment.offset + offset;
            }
            offset -= segment.len;
        }
        self.segments
            .last()
            .map_or(offset, |segment| segment.offset + segment.len + offset)
    }

    /// Reads `buf.len()` bytes at logical offset `offset`, across segment boundaries.
    pub fn read_at(&self, source: &Source, mut offset: u64, mut buf: &mut [u8]) -> Result<()> {
        for segment in &self.segments {
            if buf.is_empty() {
                return Ok(());
            }
            if offset >= segment.len {
                offset -= segment.len;
                continue;
            }
            let take = (segment.len - offset).min(buf.len() as u64) as usize;
            let (head, tail) = buf.split_at_mut(take);
            source.read_at(segment.offset + offset, head)?;
            buf = tail;
            offset = 0;
        }
        if buf.is_empty() {
            Ok(())
        } else {
            Err(Error::malformed("read past the end of a data stream"))
        }
    }

    /// The file offset of logical offset 0.
    pub fn start(&self) -> Option<u64> {
        self.segments.first().map(|s| s.offset)
    }
}

/// The parsed container: its summary and the database data streams.
pub(crate) struct Container {
    pub info: MtfInfo,
    pub data_streams: Vec<DataStream>,
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    let mut b = [0; 8];
    b.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(b)
}

/// The word-wise XOR of the first `words` 16-bit words.
fn xor_words(bytes: &[u8], words: usize) -> u16 {
    (0..words).fold(0, |acc, i| acc ^ u16_at(bytes, 2 * i))
}

fn tag(bytes: &[u8]) -> [u8; 4] {
    [bytes[0], bytes[1], bytes[2], bytes[3]]
}

fn show_tag(tag: [u8; 4]) -> String {
    tag.iter()
        .map(|&b| if b.is_ascii_graphic() { b as char } else { '?' })
        .collect()
}

/// A checked common block header.
struct DbHeader {
    kind: [u8; 4],
    attributes: u32,
    first_event: u16,
}

fn read_db_header(source: &Source, pos: u64) -> Result<DbHeader> {
    let mut h = [0u8; DB_HEADER_LEN];
    source.read_at(pos, &mut h)?;
    if xor_words(&h, 25) != u16_at(&h, 50) {
        return Err(Error::malformed(format!(
            "descriptor block at offset {pos}: header checksum mismatch"
        )));
    }
    Ok(DbHeader {
        kind: tag(&h),
        attributes: u32_at(&h, 4),
        first_event: u16_at(&h, 8),
    })
}

/// The first eight bytes of a backup SQL Server 2022 wrote compressed or encrypted (seen in its backups made with
/// `COMPRESSION` and with `ENCRYPTION`), in place of the TAPE block. No published document describes the format.
const WRAPPED_SIGNATURE: &[u8; 8] = b"MSSQLBAK";

/// Walks every DBLK and stream of the file.
pub(crate) fn read_container(source: &Source) -> Result<Container> {
    let len = source.len();
    if len >= WRAPPED_SIGNATURE.len() as u64 {
        let mut signature = [0u8; 8];
        source.read_at(0, &mut signature)?;
        if &signature == WRAPPED_SIGNATURE {
            return Err(Error::refused(
                Refusal::CompressedOrEncrypted,
                "a compressed or encrypted backup (the file starts with an MSSQLBAK header in place of the tape \
                 format, as SQL Server 2022 writes backups made with COMPRESSION or ENCRYPTION)",
            ));
        }
    }
    let tape = read_db_header(source, 0).map_err(|e| match e.kind() {
        crate::ErrorKind::Malformed => {
            Error::unsupported("not a Microsoft Tape Format backup (no TAPE block)")
        }
        _ => e,
    })?;
    if &tape.kind != b"TAPE" {
        return Err(Error::unsupported(
            "not a Microsoft Tape Format backup (no TAPE block)",
        ));
    }
    let mut fixed = [0u8; 94];
    source.read_at(0, &mut fixed)?;
    let media_sequence = u16_at(&fixed, 60);
    let soft_filemark_blocks = u16_at(&fixed, 64);
    let format_logical_block = u16_at(&fixed, 84);
    let mtf_major = fixed[93];
    if mtf_major != 1 {
        return Err(Error::unsupported(format!(
            "MTF major version {mtf_major} (only 1 is known)"
        )));
    }
    if media_sequence != 1 {
        return Err(Error::refused(
            Refusal::Striped,
            format!(
                "this file is medium {media_sequence} of a backup spanning several files; only a backup written to \
                 a single file is read"
            ),
        ));
    }
    if format_logical_block != 512 && format_logical_block != 1024 {
        return Err(Error::malformed(format!(
            "format logical block size {format_logical_block}"
        )));
    }

    let mut info = MtfInfo {
        format_logical_block,
        mtf_major,
        software_version: (0, 0),
        set_type_bits: 0,
        blocks: Vec::new(),
        written: None,
        time_zone_quarters: None,
        log_bytes: 0,
    };
    let mut saw_sset = false;
    let mut saw_eset = false;
    let mut data_streams = Vec::new();
    let mut open: Option<DataStream> = None;
    let mut pos = 0u64;
    while pos < len {
        let header = read_db_header(source, pos)?;
        match info.blocks.last_mut() {
            Some((kind, count)) if *kind == header.kind => *count += 1,
            _ => info.blocks.push((header.kind, 1)),
        }
        if header.attributes & MTF_COMPRESSION != 0 {
            return Err(Error::refused(
                Refusal::Compressed,
                format!(
                    "compressed backup (MTF_COMPRESSION set on the {} block at offset {pos})",
                    show_tag(header.kind)
                ),
            ));
        }
        if &header.kind == b"SFMB" {
            if soft_filemark_blocks == 0 {
                return Err(Error::malformed("soft filemark block found but its size is 0"));
            }
            pos += u64::from(soft_filemark_blocks) * 512;
            continue;
        }
        if header.first_event < DB_HEADER_LEN as u16 || header.first_event > MAX_DBLK_LEN {
            return Err(Error::malformed(format!(
                "{} block at offset {pos}: offset to first stream {}",
                show_tag(header.kind),
                header.first_event
            )));
        }
        if &header.kind == b"SSET" {
            let mut sset = [0u8; 98];
            source.read_at(pos, &mut sset)?;
            if header.attributes & MTF_ENCRYPTION != 0 {
                return Err(Error::refused(
                    Refusal::Encrypted,
                    "encrypted backup (MTF_ENCRYPTION set on the SSET block)",
                ));
            }
            let attributes = u32_at(&sset, 52);
            let compression = u16_at(&sset, 58);
            if compression != 0 {
                return Err(Error::refused(
                    Refusal::Compressed,
                    format!("compressed backup (software compression algorithm {compression})"),
                ));
            }
            let type_bits =
                attributes & (SSET_COPY | SSET_NORMAL | SSET_DIFFERENTIAL | SSET_INCREMENTAL | SSET_DAILY);
            if type_bits & (SSET_DIFFERENTIAL | SSET_INCREMENTAL | SSET_DAILY) != 0 {
                return Err(Error::refused(
                    Refusal::Differential,
                    "differential or incremental backup: only a full database backup holds every page",
                ));
            }
            if saw_sset {
                return Err(Error::unsupported("more than one backup set in the file"));
            }
            saw_sset = true;
            info.set_type_bits = type_bits;
            info.software_version = (sset[93], sset[94]);
            let mut written = [0u8; 5];
            written.copy_from_slice(&sset[88..93]);
            info.written = MtfDate::unpack(written);
            let zone = sset[95] as i8;
            info.time_zone_quarters = (-48..=48).contains(&zone).then_some(zone);
        }
        saw_eset |= &header.kind == b"ESET";
        let is_data_block = &header.kind == b"MSDA";
        let is_log_block = &header.kind == b"MSTL";
        let mut s = pos + u64::from(header.first_event);
        loop {
            let mut h = [0u8; STREAM_HEADER_LEN];
            source.read_at(s, &mut h)?;
            if xor_words(&h, 10) != u16_at(&h, 20) {
                return Err(Error::malformed(format!(
                    "stream header at offset {s}: checksum mismatch"
                )));
            }
            let id = tag(&h);
            let fs_attributes = u16_at(&h, 4);
            let media_attributes = u16_at(&h, 6);
            let stream_len = u64_at(&h, 8);
            let encryption = u16_at(&h, 16);
            let compression = u16_at(&h, 18);
            if media_attributes & STREAM_ENCRYPTED != 0 || encryption != 0 {
                return Err(Error::refused(
                    Refusal::Encrypted,
                    format!("encrypted stream {} at offset {s}", show_tag(id)),
                ));
            }
            if media_attributes & STREAM_COMPRESSED != 0 || compression != 0 {
                return Err(Error::refused(
                    Refusal::Compressed,
                    format!("compressed stream {} at offset {s}", show_tag(id)),
                ));
            }
            if fs_attributes & STREAM_IS_SPARSE != 0 {
                return Err(Error::unsupported(format!(
                    "sparse stream {} at offset {s}",
                    show_tag(id)
                )));
            }
            if media_attributes & STREAM_CONTINUE != 0 {
                return Err(Error::refused(
                    Refusal::Striped,
                    "a stream continued from another file of a backup spanning several files",
                ));
            }
            let data = s + STREAM_HEADER_LEN as u64;
            let end = data
                .checked_add(stream_len)
                .filter(|&end| end <= len)
                .ok_or_else(|| {
                    Error::malformed(format!("stream at offset {s} runs past the end of the file"))
                })?;
            if is_data_block && &id == b"MQDA" {
                let stream = open.get_or_insert_with(DataStream::default);
                if stream_len > 0 {
                    stream.segments.push(Segment {
                        offset: data,
                        len: stream_len,
                    });
                }
                if media_attributes & STREAM_VARIABLE == 0 || media_attributes & STREAM_VAR_END != 0 {
                    data_streams.extend(open.take());
                }
            } else if open.is_some() {
                return Err(Error::malformed(format!(
                    "data stream interrupted by stream {} at offset {s}",
                    show_tag(id)
                )));
            } else if is_log_block && &id != b"SPAD" {
                info.log_bytes = info.log_bytes.saturating_add(stream_len);
            }
            s = end.next_multiple_of(4);
            if &id == b"SPAD" {
                break;
            }
        }
        if open.is_some() {
            return Err(Error::malformed(
                "a variable-length data stream has no final piece",
            ));
        }
        pos = s;
    }
    if !saw_sset {
        return Err(Error::malformed("no start-of-set (SSET) block"));
    }
    if pos != len {
        return Err(Error::malformed("the file ends inside a block (truncated)"));
    }
    if !saw_eset {
        return Err(Error::malformed("no end-of-set (ESET) block (truncated)"));
    }
    if data_streams.is_empty() {
        return Err(Error::refused(
            Refusal::Log,
            "no database data stream (MSDA/MQDA): a log or file backup, or an unknown backup kind",
        ));
    }
    Ok(Container { info, data_streams })
}
