//! Stock NTF textures and concatenated terrain texture groups (51a §1).

use std::{
    error, fmt,
    io::{self, Read},
};

use crate::text::decode_cp949;

pub const MAX_FILE_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_DIMENSION: u32 = 16_384;
const MAX_RECORDS: usize = 16_384;

/// The NTF version whose main levels are encrypted (51a §1.11).
pub const ENCRYPTED_VERSION: u8 = 7;
/// How a version 7 texture is reported: recognised by its header, its pixel data not decoded.
pub const ENCRYPTED: &str = "version 7 texture (encrypted pixel data, 51a §1.11): found, not decoded";

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Invalid(&'static str),
    UnsupportedFormat(u32),
    /// A version 7 texture (51a §1.11): its main levels are encrypted, and this reader does not decrypt them.
    Encrypted,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "reading NTF texture: {error}"),
            Self::Invalid(reason) => write!(f, "invalid NTF texture: {reason}"),
            Self::UnsupportedFormat(code) => write!(f, "unsupported NTF pixel format {code:#010x}"),
            Self::Encrypted => f.write_str(ENCRYPTED),
        }
    }
}

impl error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Dxt1,
    Dxt2,
    Dxt3,
    Dxt4,
    Dxt5,
    A1R5G5B5,
    A4R4G4B4,
    R8G8B8,
    A8R8G8B8,
    X8R8G8B8,
}

impl Format {
    fn from_code(code: u32) -> Result<Self, Error> {
        Ok(match code.to_le_bytes() {
            [b'D', b'X', b'T', b'1'] => Self::Dxt1,
            [b'D', b'X', b'T', b'2'] => Self::Dxt2,
            [b'D', b'X', b'T', b'3'] => Self::Dxt3,
            [b'D', b'X', b'T', b'4'] => Self::Dxt4,
            [b'D', b'X', b'T', b'5'] => Self::Dxt5,
            _ => match code {
                20 => Self::R8G8B8,
                21 => Self::A8R8G8B8,
                22 => Self::X8R8G8B8,
                25 => Self::A1R5G5B5,
                26 => Self::A4R4G4B4,
                _ => return Err(Error::UnsupportedFormat(code)),
            },
        })
    }

    pub fn fallback_format(self) -> Option<Self> {
        match self {
            Self::Dxt1 => Some(Self::A1R5G5B5),
            Self::Dxt2 | Self::Dxt3 | Self::Dxt4 | Self::Dxt5 => Some(Self::A4R4G4B4),
            _ => None,
        }
    }

    pub fn layout(self, width: u32, height: u32) -> Result<Layout, Error> {
        if width > MAX_DIMENSION || height > MAX_DIMENSION {
            return Err(Error::Invalid("dimensions outside texture limits"));
        }
        let (block, stride) = match self {
            Self::Dxt1 => (4, 8),
            Self::Dxt2 | Self::Dxt3 | Self::Dxt4 | Self::Dxt5 => (4, 16),
            Self::A1R5G5B5 | Self::A4R4G4B4 => (1, 2),
            Self::R8G8B8 => (1, 3),
            Self::A8R8G8B8 | Self::X8R8G8B8 => (1, 4),
        };
        let elements = width.div_ceil(block) as usize * height.div_ceil(block) as usize;
        Ok(Layout {
            width,
            height,
            byte_len: elements * stride,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub width: u32,
    pub height: u32,
    pub byte_len: usize,
}

#[derive(Debug)]
pub struct Level {
    pub layout: Layout,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
pub struct Crest {
    pub id: u32,
    pub revision: u32,
}

#[derive(Debug)]
pub struct Record {
    pub name_length: i32,
    pub name: String,
    pub magic: [u8; 3],
    pub version: u8,
    pub format: Format,
    pub has_mips: bool,
    pub crest: Option<Crest>,
    pub levels: Vec<Level>,
    pub fallback: Vec<Layout>,
    pub extra: Option<Layout>,
}

impl Record {
    pub fn has_unknown_signature(&self) -> bool {
        self.magic != *b"NTF" || !matches!(self.version, 3 | 4)
    }
}

/// Read exactly one record, including checking the presence of skipped copies.
/// `byte_len` is the physical input length, independent of its header.
pub fn read(input: impl Read, byte_len: u64) -> Result<Record, Error> {
    let mut reader = Reader::new(input, byte_len)?;
    reader.record(true)
}

/// Read one record from a larger binary section and advance to the next field.
pub(crate) fn read_prefix(input: &mut &[u8]) -> Result<Record, Error> {
    let mut reader = Reader::new(*input, input.len() as u64)?;
    let record = reader.record(false)?;
    *input = reader.input;
    Ok(record)
}

/// Read complete records to EOF. A single-record group still has a numbered ID.
pub fn read_group(input: impl Read, byte_len: u64) -> Result<Vec<Record>, Error> {
    let mut reader = Reader::new(input, byte_len)?;
    let mut records = Vec::new();
    while reader.remaining != 0 {
        if records.len() == MAX_RECORDS {
            return Err(Error::Invalid("too many texture records"));
        }
        records.push(reader.record(false)?);
    }
    if records.is_empty() {
        return Err(Error::Invalid("empty texture group"));
    }
    Ok(records)
}

struct Reader<R> {
    input: R,
    remaining: usize,
}

impl<R: Read> Reader<R> {
    fn new(input: R, byte_len: u64) -> Result<Self, Error> {
        if byte_len > MAX_FILE_BYTES as u64 {
            return Err(Error::Invalid("file exceeds size limit"));
        }
        Ok(Self {
            input,
            remaining: byte_len as usize,
        })
    }

    fn take(&mut self, bytes: &mut [u8]) -> Result<(), Error> {
        if bytes.len() > self.remaining {
            return Err(Error::Invalid("truncated header or pixel data"));
        }
        self.input.read_exact(bytes)?;
        self.remaining -= bytes.len();
        Ok(())
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let mut bytes = [0; N];
        self.take(&mut bytes)?;
        Ok(bytes)
    }

    fn skip(&mut self, len: usize) -> Result<(), Error> {
        let copied = io::copy(&mut self.input.by_ref().take(len as u64), &mut io::sink())?;
        if copied != len as u64 {
            return Err(Error::Invalid("truncated fallback pixel data"));
        }
        self.remaining -= len;
        Ok(())
    }

    fn record(&mut self, standalone: bool) -> Result<Record, Error> {
        let name_length = i32::from_le_bytes(self.array()?);
        let mut name_bytes = [0; 255];
        let name_bytes = if (1..256).contains(&name_length) {
            &mut name_bytes[..name_length as usize]
        } else {
            &mut []
        };
        self.take(name_bytes)?;
        let name = decode_cp949(name_bytes)
            .map_err(|_| Error::Invalid("object name is not CP949"))?
            .into_owned();
        let [n, t, f, version] = self.array()?;
        let magic = [n, t, f];
        let width = u32::from_le_bytes(self.array()?);
        let height = u32::from_le_bytes(self.array()?);
        if !(1..=MAX_DIMENSION).contains(&width) || !(1..=MAX_DIMENSION).contains(&height) {
            return Err(Error::Invalid("dimensions outside texture limits"));
        }
        let format = Format::from_code(u32::from_le_bytes(self.array()?))?;
        let has_mips = self.array::<4>()? != [0; 4];
        // 51a §1.11: told by the header's version alone; nothing of the pixel data is read.
        if magic == *b"NTF" && version == ENCRYPTED_VERSION {
            return Err(Error::Encrypted);
        }
        let crest = if magic == *b"NTF" && version == 4 {
            Some(Crest {
                id: u32::from_le_bytes(self.array()?),
                revision: u32::from_le_bytes(self.array()?),
            })
        } else {
            None
        };

        let mut layouts = vec![format.layout(width, height)?];
        if has_mips {
            let (mut w, mut h) = (width / 2, height / 2);
            while w >= 4 && h >= 4 {
                layouts.push(format.layout(w, h)?);
                (w, h) = (w / 2, h / 2);
            }
        }
        let mut fallback = Vec::new();
        if let Some(fallback_format) = format.fallback_format() {
            if has_mips {
                for level in &layouts[1..] {
                    fallback.push(fallback_format.layout(level.width, level.height)?);
                }
            } else {
                fallback.push(fallback_format.layout(width / 2, height / 2)?);
            }
        }
        let extra = (!has_mips
            && width
                >= if format.fallback_format().is_some() {
                    1024
                } else {
                    512
                })
        .then_some(Layout {
            width: 256,
            height: 256,
            byte_len: 256 * 256 * 2,
        });
        let skipped: usize = fallback.iter().chain(&extra).map(|layout| layout.byte_len).sum();
        let required = layouts.iter().map(|layout| layout.byte_len).sum::<usize>() + skipped;
        if required > self.remaining {
            return Err(Error::Invalid("truncated pixel data or fallback copies"));
        }
        if standalone && required != self.remaining {
            return Err(Error::Invalid("trailing bytes after texture record"));
        }

        let mut levels = Vec::with_capacity(layouts.len());
        for layout in layouts {
            let mut bytes = vec![0; layout.byte_len];
            self.take(&mut bytes)?;
            levels.push(Level { layout, bytes });
        }
        self.skip(skipped)?;
        Ok(Record {
            name_length,
            name,
            magic,
            version,
            format,
            has_mips,
            crest,
            levels,
            fallback,
            extra,
        })
    }
}
