//! Stock sound files and sound IDs (51g §7.1–7.2), and a later client's Ogg Vorbis files (Q-2326).

mod mp3;
mod sound_table;
mod vorbis;
mod wav;

use std::io::{self, Read};

pub use mp3::{Mp3, MpegVersion};
pub use sound_table::{SoundRow, SoundTable};
pub use vorbis::Vorbis;
pub use wav::Wav;

/// Recognize a sound by its contents. The WAV reader borrows the PCM bytes; MP3 and Vorbis are decoded.
#[derive(Debug)]
pub enum Sound<'a> {
    Wav(Wav<'a>),
    Mp3(Mp3),
    Vorbis(Vorbis),
}

impl<'a> Sound<'a> {
    pub fn from_slice(bytes: &'a [u8]) -> io::Result<Self> {
        if bytes.starts_with(b"RIFF") {
            Wav::from_slice(bytes).map(Self::Wav)
        } else if bytes.starts_with(b"OggS") {
            Vorbis::from_slice(bytes).map(Self::Vorbis)
        } else {
            Mp3::from_slice(bytes).map(Self::Mp3)
        }
    }
}

/// Bound input allocation when opening a sound file for decoding.
pub fn read_sound_bytes(reader: impl Read) -> io::Result<Vec<u8>> {
    const MAX_BYTES: u64 = 64 * 1024 * 1024;
    let mut bytes = Vec::new();
    reader.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(invalid("sound file exceeds the reader size limit"));
    }
    Ok(bytes)
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}
