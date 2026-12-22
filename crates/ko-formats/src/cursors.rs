//! Stock Windows cursor resources (51f §1.8.8, CONV-013).

use std::io::{self, Read, Seek};

use object::{
    LittleEndian as LE, pe,
    read::{
        ReadCache, ReadRef,
        pe::{ImageNtHeaders, ResourceDirectory},
    },
};

pub const SIDE: usize = 32;
const GROUP_SIZE: u64 = 20;
const IMAGE_SIZE: u64 = (4 + 40 + 256 * 4 + SIDE * SIDE + SIDE * SIDE / 8) as u64;

// The permitted (group ID, image ID, language) entries from 51f §1.8.8.
const CURSORS: [(u16, u16, u16); 10] = [
    (1, 3, 0),
    (2, 4, 0),
    (3, 8, 0),
    (4, 5, 0),
    (5, 9, 0),
    (6, 6, 0),
    (7, 7, 0),
    (122, 10, 1042),
    (123, 11, 1042),
    (124, 12, 1042),
];

#[derive(Debug)]
pub struct Image {
    pub hotspot: [u16; 2],
    pub rgba: Vec<u8>,
}

pub type Groups = Vec<(u16, io::Result<Image>)>;

/// Reads PE32 headers and just the directory records and payloads for the named cursors.
pub fn read(reader: impl Read + Seek) -> io::Result<Groups> {
    // ReadCache seeks and reads exactly each requested range instead of buffering whole sections.
    let cache = ReadCache::new(reader);
    let resources = Resources::open(&cache)?;
    let groups = resources.child(0, pe::RT_GROUP_CURSOR, true);
    let images = resources.child(0, pe::RT_CURSOR, true);
    Ok(CURSORS
        .into_iter()
        .map(|(group, image, language)| {
            let result = (|| {
                let groups = *groups.as_ref().map_err(|error| invalid(error.to_string()))?;
                let images = *images.as_ref().map_err(|error| invalid(error.to_string()))?;
                let entry = resources.payload(groups, group, language, GROUP_SIZE, false)?;
                check_group(entry, image)?;
                let dib = resources.payload(images, image, language, IMAGE_SIZE, true)?;
                decode(dib)
            })();
            (group, result)
        })
        .collect())
}

struct Resources<R> {
    reader: R,
    rva: u32,
    offset: u64,
    size: u64,
}

impl<'a, R: ReadRef<'a>> Resources<R> {
    fn open(reader: R) -> io::Result<Self> {
        let dos = pe::ImageDosHeader::parse(reader).map_err(invalid)?;
        let mut sections_offset = u64::from(dos.nt_headers_offset());
        if sections_offset < size_of::<pe::ImageDosHeader>() as u64 {
            return Err(invalid("overlapping DOS and PE headers"));
        }
        let (nt, dirs) = pe::ImageNtHeaders32::parse(reader, &mut sections_offset).map_err(invalid)?;
        let sections = nt.sections(reader, sections_offset).map_err(invalid)?;
        let directory = dirs
            .get(pe::IMAGE_DIRECTORY_ENTRY_RESOURCE)
            .ok_or_else(|| invalid("missing PE resource directory"))?;
        let (rva, size) = directory.address_range();
        let section = sections
            .section_containing(rva)
            .filter(|section| {
                section.name == *b".rsrc\0\0\0"
                    && section.characteristics.get(LE) & (pe::IMAGE_SCN_CNT_CODE | pe::IMAGE_SCN_MEM_EXECUTE)
                        == pe::SectionFlags(0)
            })
            .ok_or_else(|| invalid("resource directory is outside a non-executable .rsrc section"))?;
        let (offset, available) = section
            .pe_file_range_at(rva)
            .ok_or_else(|| invalid("invalid PE resource directory offset"))?;
        let (offset, size) = (u64::from(offset), u64::from(size));
        let headers_end = sections_offset + (sections.len() * size_of::<pe::ImageSectionHeader>()) as u64;
        // PE/COFF: a section whose file data is shorter than its virtual size is zero-filled past that data at load,
        // so a resource directory may extend past the file data (1.506's does). Only the bytes in the file are read;
        // a cursor that would lie past them is an error when it is read.
        let size = size.min(u64::from(available));
        let end = offset + size;
        // Each other failure is named, so a report says which bound a client's program breaks.
        if offset < headers_end {
            return Err(invalid("PE resource directory overlaps the PE headers"));
        }
        if end
            > reader
                .len()
                .map_err(|()| invalid("cannot determine PE file size"))?
        {
            return Err(invalid("PE resource directory runs past the end of the file"));
        }
        if sections.iter().any(|other| {
            let start = u64::from(other.pointer_to_raw_data.get(LE));
            let length = u64::from(other.size_of_raw_data.get(LE));
            !std::ptr::eq(section, other) && length != 0 && start < end && offset < start + length
        }) {
            return Err(invalid(
                "PE resource directory overlaps another section's file data",
            ));
        }
        Ok(Self {
            reader,
            rva,
            offset,
            size,
        })
    }

    fn bytes(&self, offset: u32, size: u64) -> io::Result<&'a [u8]> {
        let offset = u64::from(offset);
        if offset + size > self.size {
            return Err(invalid("cursor data outside PE resource directory"));
        }
        self.reader
            .read_bytes_at(self.offset + offset, size)
            .map_err(|()| invalid("truncated PE resource data"))
    }

    fn child(&self, table: u32, id: u16, is_table: bool) -> io::Result<u32> {
        let header_size = size_of::<pe::ImageResourceDirectory>() as u64;
        let header = self
            .bytes(table, header_size)?
            .read_at::<pe::ImageResourceDirectory>(0)
            .map_err(|()| invalid("invalid PE resource directory header"))?;
        let count = u64::from(header.number_of_named_entries.get(LE))
            + u64::from(header.number_of_id_entries.get(LE));
        let size = header_size + count * size_of::<pe::ImageResourceDirectoryEntry>() as u64;
        let directory = ResourceDirectory::new(self.bytes(table, size)?);
        let table = directory.root().map_err(invalid)?;
        let mut matches = table
            .entries
            .iter()
            .filter(|entry| entry.name_or_id.get(LE) == u32::from(id));
        let entry = matches.next().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, format!("missing PE resource entry {id}"))
        })?;
        if matches.next().is_some() || entry.is_table() != is_table {
            return Err(invalid(format!("invalid PE resource entry {id}")));
        }
        Ok(entry.data_offset())
    }

    fn payload(
        &self,
        table: u32,
        id: u16,
        language: u16,
        size: u64,
        neutral_image: bool,
    ) -> io::Result<&'a [u8]> {
        let languages = self.child(table, id, true)?;
        let entry = match self.child(languages, language, false) {
            Err(error) if neutral_image && language != 0 && error.kind() == io::ErrorKind::NotFound => {
                self.child(languages, 0, false)?
            }
            result => result?,
        };
        let data = self
            .bytes(entry, size_of::<pe::ImageResourceDataEntry>() as u64)?
            .read_at::<pe::ImageResourceDataEntry>(0)
            .map_err(|()| invalid("invalid PE resource data entry"))?;
        if u64::from(data.size.get(LE)) != size {
            return Err(invalid(format!("unexpected size for cursor resource {id}")));
        }
        let offset = data
            .offset_to_data
            .get(LE)
            .checked_sub(self.rva)
            .ok_or_else(|| invalid("cursor payload starts before PE resource directory"))?;
        self.bytes(offset, size)
    }
}

fn check_group(bytes: &[u8], image: u16) -> io::Result<()> {
    let word = |offset| u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
    if word(0) != 0
        || word(2) != 2
        || word(4) != 1
        || word(6) != SIDE as u16
        || !matches!(word(8), 32 | 64)
        || word(12) != 8
        || word(18) != image
    {
        return Err(invalid("unexpected cursor group format or image ID"));
    }
    Ok(())
}

fn decode(bytes: &[u8]) -> io::Result<Image> {
    let word = |offset| u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
    let dword = |offset| {
        u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ])
    };
    let hotspot = [word(0), word(2)];
    if hotspot.iter().any(|&coordinate| usize::from(coordinate) >= SIDE)
        || dword(4) != 40
        || dword(8) != SIDE as u32
        || dword(12) != 2 * SIDE as u32
        || word(16) != 1
        || word(18) != 8
        || dword(20) != 0
        || !matches!(dword(36), 0 | 256)
    {
        return Err(invalid("invalid 32×32 paletted cursor bitmap or hot spot"));
    }
    let (palette, bitmap) = bytes[44..].split_at(256 * 4);
    let (color, mask) = bitmap.split_at(SIDE * SIDE);
    let mut rgba = Vec::with_capacity(SIDE * SIDE * 4);
    for row in (0..SIDE).rev() {
        for x in 0..SIDE {
            if mask[row * (SIDE / 8) + x / 8] & (0x80 >> (x % 8)) != 0 {
                rgba.extend([0, 0, 0, 0]);
            } else {
                let entry = usize::from(color[row * SIDE + x]) * 4;
                rgba.extend([palette[entry + 2], palette[entry + 1], palette[entry], 255]);
            }
        }
    }
    Ok(Image { hotspot, rgba })
}

fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
mod tests {
    use std::{io::Cursor, ops::Range};

    use super::*;

    const FIXTURE: &[u8] = include_bytes!("../fuzz/seed_corpus/cursor_resources_read/synthetic.pe");

    struct GuardedReader {
        input: Cursor<&'static [u8]>,
        forbidden: [Range<usize>; 2],
    }

    impl Read for GuardedReader {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let start = self.input.position() as usize;
            let end = start + buffer.len();
            for range in &self.forbidden {
                assert!(
                    start >= range.end || end <= range.start,
                    "read unrelated PE payload"
                );
            }
            self.input.read(buffer)
        }
    }

    impl Seek for GuardedReader {
        fn seek(&mut self, position: io::SeekFrom) -> io::Result<u64> {
            self.input.seek(position)
        }
    }

    /// MAP-129: a resource directory whose declared size runs past its section's file data (zero-filled at load, as
    /// PE/COFF allows) is read for the part in the file, so cursors there still read.
    #[test]
    fn map_129_a_resource_directory_larger_than_its_file_data_is_read() {
        let mut program = FIXTURE.to_vec();
        let nt = u32::from_le_bytes(program[0x3c..0x40].try_into().unwrap()) as usize;
        // PE32: the optional header follows the 4-byte signature and the 20-byte file header; the resource entry is
        // the third data directory, at 96 bytes into it, and its size the entry's second word.
        let size_at = nt + 24 + 96 + 2 * 8 + 4;
        let size = u32::from_le_bytes(program[size_at..size_at + 4].try_into().unwrap());
        program[size_at..size_at + 4].copy_from_slice(&(size + 0x10000).to_le_bytes());
        let groups = read(Cursor::new(program)).unwrap();
        assert_eq!(groups.len(), CURSORS.len());
        assert!(groups.iter().all(|(_, image)| image.is_ok()));
    }

    #[test]
    fn t_conv_04_t_kop_100_read_only_selected_cursor_resources() {
        let extra = b"SYNTHETIC-RCDATA-DO-NOT-READ";
        let start = FIXTURE
            .windows(extra.len())
            .position(|bytes| bytes == extra)
            .unwrap();
        let reader = GuardedReader {
            input: Cursor::new(FIXTURE),
            forbidden: [0x200..0x400, start..start + extra.len()],
        };
        let groups = read(reader).unwrap();
        assert_eq!(groups.len(), CURSORS.len());
        for (_, image) in groups {
            let image = image.unwrap();
            assert_eq!(image.hotspot, [11, 19]);
            assert_eq!(&image.rgba[..8], &[0, 0, 0, 0, 47, 29, 13, 255]);
            assert_eq!(&image.rgba[(SIDE - 1) * SIDE * 4..][..4], &[79, 61, 53, 255]);
        }
    }
}
