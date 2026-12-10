use std::io::{self, Read};

use super::invalid;

#[derive(Debug)]
pub struct Wav<'a> {
    channels: u16,
    sample_rate: u32,
    bits_per_sample: u16,
    pcm: &'a [u8],
}

impl<'a> Wav<'a> {
    pub fn from_slice(mut bytes: &'a [u8]) -> io::Result<Self> {
        if &array::<4>(&mut bytes)? != b"RIFF" {
            return Err(invalid("expected a RIFF container"));
        }
        let riff_size = chunk_size(&mut bytes)?;
        if riff_size != bytes.len() {
            return Err(invalid("RIFF size does not match the file size"));
        }
        if &array::<4>(&mut bytes)? != b"WAVE" {
            return Err(invalid("expected WAVE in the RIFF container"));
        }

        let mut format = None;
        let mut data = None;
        while !bytes.is_empty() {
            let id = array::<4>(&mut bytes)?;
            let size = chunk_size(&mut bytes)?;
            let (chunk, rest) = bytes
                .split_at_checked(size)
                .ok_or_else(|| invalid("truncated WAVE chunk"))?;
            bytes = rest
                .get(size % 2..)
                .ok_or_else(|| invalid("missing WAVE chunk pad byte"))?;
            match &id {
                b"fmt " if format.is_none() => format = Some(Format::read(chunk)?),
                b"data" if data.is_none() => data = Some(chunk),
                b"fmt " | b"data" => return Err(invalid("duplicate WAVE fmt or data chunk")),
                _ => {}
            }
        }

        let format = format.ok_or_else(|| invalid("missing WAVE fmt chunk"))?;
        let pcm = data.ok_or_else(|| invalid("missing WAVE data chunk"))?;
        if pcm.len() % usize::from(format.block_align) != 0 {
            return Err(invalid("WAVE data ends in a partial sample frame"));
        }
        Ok(Self {
            channels: format.channels,
            sample_rate: format.sample_rate,
            bits_per_sample: format.bits,
            pcm,
        })
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn bits_per_sample(&self) -> u16 {
        self.bits_per_sample
    }

    /// PCM as stored, unsigned bytes or signed little-endian words.
    pub fn pcm_bytes(&self) -> &'a [u8] {
        self.pcm
    }

    pub fn frame_count(&self) -> usize {
        self.pcm.len() / (usize::from(self.channels) * self.bytes_per_sample())
    }

    /// Interleaved signed samples. Unsigned 8-bit PCM is centered and scaled to i16.
    pub fn samples_i16(&self) -> impl Iterator<Item = i16> + '_ {
        self.pcm.chunks_exact(self.bytes_per_sample()).map(|sample| {
            if let [low, high] = *sample {
                i16::from_le_bytes([low, high])
            } else {
                (i16::from(sample[0]) - 128) << 8
            }
        })
    }

    fn bytes_per_sample(&self) -> usize {
        usize::from(self.bits_per_sample / 8)
    }
}

struct Format {
    channels: u16,
    sample_rate: u32,
    block_align: u16,
    bits: u16,
}

impl Format {
    fn read(mut bytes: &[u8]) -> io::Result<Self> {
        if u16::from_le_bytes(array(&mut bytes)?) != 1 {
            return Err(invalid("unsupported WAVE encoding (expected PCM)"));
        }
        let channels = u16::from_le_bytes(array(&mut bytes)?);
        let sample_rate = u32::from_le_bytes(array(&mut bytes)?);
        let byte_rate = u32::from_le_bytes(array(&mut bytes)?);
        let block_align = u16::from_le_bytes(array(&mut bytes)?);
        let bits = u16::from_le_bytes(array(&mut bytes)?);
        if !matches!(bits, 8 | 16) {
            return Err(invalid("unsupported WAVE PCM sample width"));
        }
        if channels == 0
            || sample_rate == 0
            || channels.checked_mul(bits / 8) != Some(block_align)
            || sample_rate.checked_mul(u32::from(block_align)) != Some(byte_rate)
        {
            return Err(invalid("inconsistent WAVE PCM format"));
        }
        Ok(Self {
            channels,
            sample_rate,
            block_align,
            bits,
        })
    }
}

fn array<const N: usize>(bytes: &mut &[u8]) -> io::Result<[u8; N]> {
    let mut field = [0; N];
    bytes.read_exact(&mut field)?;
    Ok(field)
}

fn chunk_size(bytes: &mut &[u8]) -> io::Result<usize> {
    usize::try_from(u32::from_le_bytes(array(bytes)?)).map_err(|_| invalid("WAVE chunk too large"))
}
