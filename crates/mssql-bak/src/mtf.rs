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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ErrorKind,
        fixture::{ContainerOptions, container},
    };

    fn parse(bytes: Vec<u8>) -> Result<Container> {
        read_container(&Source::Bytes(bytes))
    }

    fn parsed(options: ContainerOptions) -> Container {
        parse(container(&[7; 1536], options)).unwrap_or_else(|e| panic!("container parses: {e}"))
    }

    fn error(bytes: Vec<u8>) -> Error {
        match parse(bytes) {
            Ok(_) => panic!("expected an error"),
            Err(error) => error,
        }
    }

    /// The offset of the first `kind` block, searched at 512-byte boundaries.
    fn block(bytes: &[u8], kind: &[u8; 4]) -> usize {
        (0..bytes.len())
            .step_by(512)
            .find(|&at| &bytes[at..at + 4] == kind)
            .expect("block present")
    }

    /// Writes `value` at `at` and refreshes the checksum of the block header or stream header at `header`.
    fn patch(bytes: &mut [u8], header: usize, words: usize, at: usize, value: &[u8]) {
        bytes[at..at + value.len()].copy_from_slice(value);
        let sum = xor_words(&bytes[header..], words);
        bytes[header + 2 * words..header + 2 * words + 2].copy_from_slice(&sum.to_le_bytes());
    }

    fn pack(year: u64, month: u64, day: u64, hour: u64, minute: u64, second: u64) -> [u8; 5] {
        let v = (year << 26) | (month << 22) | (day << 17) | (hour << 12) | (minute << 6) | second;
        let b = v.to_be_bytes();
        [b[3], b[4], b[5], b[6], b[7]]
    }

    #[test]
    fn a_date_is_unpacked_only_with_every_field_in_range() {
        let date = MtfDate::unpack(pack(2003, 4, 5, 6, 7, 8)).unwrap();
        assert_eq!(date.to_string(), "2003-04-05 06:07:08");
        assert_eq!(MtfDate::unpack([0; 5]), None);
        assert!(MtfDate::unpack(pack(2003, 12, 31, 23, 59, 59)).is_some());
        for (month, day, hour, minute, second) in [
            (0, 5, 6, 7, 8),
            (13, 5, 6, 7, 8),
            (4, 0, 6, 7, 8),
            (4, 5, 24, 7, 8),
            (4, 5, 6, 60, 8),
            (4, 5, 6, 7, 60),
        ] {
            assert_eq!(
                MtfDate::unpack(pack(2003, month, day, hour, minute, second)),
                None,
                "{month}-{day} {hour}:{minute}:{second}"
            );
        }
    }

    #[test]
    fn a_stream_maps_logical_offsets_across_its_segments() {
        let stream = DataStream {
            segments: vec![Segment { offset: 100, len: 10 }, Segment { offset: 500, len: 20 }],
        };
        assert_eq!(stream.len(), 30);
        assert_eq!(stream.start(), Some(100));
        let offsets: Vec<u64> = [0, 9, 10, 29, 30, 35].map(|at| stream.file_offset(at)).to_vec();
        assert_eq!(offsets, [100, 109, 500, 519, 520, 525]);
        assert_eq!(DataStream::default().file_offset(3), 3);

        let source = Source::Bytes((0..600u32).map(|i| (i % 251) as u8).collect());
        let mut buf = [0u8; 6];
        stream.read_at(&source, 7, &mut buf).unwrap();
        assert_eq!(
            buf,
            [
                107,
                108,
                109,
                (500 % 251) as u8,
                (501 % 251) as u8,
                (502 % 251) as u8
            ]
        );
        stream.read_at(&source, 12, &mut buf).unwrap();
        assert_eq!(buf, [502, 503, 504, 505, 506, 507].map(|i: u32| (i % 251) as u8));
        let past = stream.read_at(&source, 25, &mut buf).unwrap_err();
        assert!(past.message().contains("past the end of a data stream"), "{past}");
    }

    #[test]
    fn little_endian_fields_and_tags_read_as_written() {
        let bytes: Vec<u8> = (0..16).collect();
        assert_eq!(u32_at(&bytes, 1), 0x0403_0201);
        assert_eq!(u32_at(&bytes, 3), 0x0605_0403);
        assert_eq!(show_tag(*b"MS\x01A"), "MS?A");
        assert_eq!(show_tag(*b"MSDA"), "MSDA");
    }

    #[test]
    fn reads_the_blocks_and_the_data_stream() {
        let container = parsed(ContainerOptions::default());
        let kinds: Vec<(&[u8; 4], usize)> = container.info.blocks.iter().map(|(k, n)| (k, *n)).collect();
        assert_eq!(
            kinds,
            [
                (b"TAPE", 1),
                (b"SFMB", 1),
                (b"SSET", 1),
                (b"MSCI", 1),
                (b"MSDA", 1),
                (b"MSTL", 1),
                (b"ESET", 1),
                (b"SFMB", 1)
            ]
        );
        assert_eq!(container.info.format_logical_block, 1024);
        assert_eq!(container.info.set_type_bits, SSET_NORMAL);
        assert_eq!(container.data_streams.len(), 1);
        let stream = &container.data_streams[0];
        // One segment: the empty closing piece adds none.
        assert_eq!(stream.segments.len(), 1);
        assert!(
            stream.len() >= 1536 && stream.len() < 1536 + 512,
            "{}",
            stream.len()
        );

        // Two data blocks in a row are counted together, and each holds its own stream.
        let later = parsed(ContainerOptions {
            software_major: Some(15),
            ..Default::default()
        });
        assert!(
            later.info.blocks.contains(&(*b"MSDA", 2)),
            "{:?}",
            later.info.blocks
        );
        assert_eq!(later.info.blocks.len(), 8);
        assert_eq!(later.data_streams.len(), 2);

        // A data stream written in one piece, not variable-length.
        let whole = parsed(ContainerOptions {
            whole_data_stream: true,
            ..Default::default()
        });
        assert_eq!(whole.data_streams.len(), 1);
        assert_eq!(whole.data_streams[0].len(), stream.len());
    }

    #[test]
    fn checks_the_format_block_size() {
        let mut bytes = container(&[7; 1536], ContainerOptions::default());
        bytes[84..86].copy_from_slice(&512u16.to_le_bytes());
        assert_eq!(parse(bytes.clone()).unwrap().info.format_logical_block, 512);
        bytes[84..86].copy_from_slice(&2048u16.to_le_bytes());
        let error = error(bytes);
        assert!(
            error.message().contains("format logical block size 2048"),
            "{error}"
        );
    }

    #[test]
    fn checks_a_block_s_offset_to_its_first_stream() {
        for first in [52, 1024] {
            parsed(ContainerOptions {
                info_first_event: Some(first),
                ..Default::default()
            });
        }
        for first in [51, 1025] {
            let bytes = container(
                &[7; 1536],
                ContainerOptions {
                    info_first_event: Some(first),
                    ..Default::default()
                },
            );
            let at = block(&bytes, b"MSCI");
            let error = error(bytes);
            assert_eq!(error.kind(), ErrorKind::Malformed);
            assert!(
                error.message().contains(&format!(
                    "MSCI block at offset {at}: offset to first stream {first}"
                )),
                "{error}"
            );
        }
    }

    #[test]
    fn keeps_the_backup_type_bits_and_refuses_partial_backups() {
        let copy = parsed(ContainerOptions {
            set_attributes: Some(SSET_COPY | 1 << 8),
            ..Default::default()
        });
        assert_eq!(copy.info.set_type_bits, 2);
        let normal = parsed(ContainerOptions {
            set_attributes: Some(4 | 1 << 8),
            ..Default::default()
        });
        assert_eq!(normal.info.set_type_bits, 4);
        for bits in [1 << 3, 1 << 4, 1 << 5] {
            let error = error(container(
                &[7; 1536],
                ContainerOptions {
                    set_attributes: Some(bits),
                    ..Default::default()
                },
            ));
            assert_eq!(error.refusal(), Some(Refusal::Differential), "{bits}: {error}");
        }
    }

    #[test]
    fn refuses_an_encrypted_set_and_a_sparse_stream() {
        let mut bytes = container(&[7; 1536], ContainerOptions::default());
        let sset = block(&bytes, b"SSET");
        patch(&mut bytes, sset, 25, sset + 4, &(1u32 << 17).to_le_bytes());
        let encrypted = error(bytes);
        assert_eq!(encrypted.refusal(), Some(Refusal::Encrypted));
        assert!(encrypted.message().contains("MTF_ENCRYPTION"), "{encrypted}");

        let mut bytes = container(&[7; 1536], ContainerOptions::default());
        let data = block(&bytes, b"MSDA") + 60;
        assert_eq!(&bytes[data..data + 4], b"MQDA");
        patch(&mut bytes, data, 10, data + 4, &(1u16 << 3).to_le_bytes());
        let sparse = error(bytes);
        assert_eq!(sparse.kind(), ErrorKind::Unsupported);
        assert!(sparse.message().contains("sparse stream MQDA"), "{sparse}");
    }

    #[test]
    fn reads_the_time_zone_in_its_range() {
        for (zone, quarters) in [
            (-4i8, Some(-4)),
            (-48, Some(-48)),
            (48, Some(48)),
            (49, None),
            (127, None),
        ] {
            let mut bytes = container(&[7; 1536], ContainerOptions::default());
            let sset = block(&bytes, b"SSET");
            bytes[sset + 95] = zone as u8;
            assert_eq!(parse(bytes).unwrap().info.time_zone_quarters, quarters, "{zone}");
        }
    }

    #[test]
    fn a_file_cut_before_its_end_of_set_is_truncated() {
        let mut bytes = container(&[7; 1536], ContainerOptions::default());
        bytes.truncate(block(&bytes, b"ESET"));
        let error = error(bytes);
        assert!(error.message().contains("no end-of-set (ESET) block"), "{error}");
    }
}
