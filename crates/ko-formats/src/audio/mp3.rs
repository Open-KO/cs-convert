use std::io::{self, Cursor};

use symphonia_bundle_mp3::{MpaDecoder, MpaReader};
use symphonia_core::{
    codecs::audio::{AudioDecoder, AudioDecoderOptions, well_known::CODEC_ID_MP3},
    formats::{FormatOptions, FormatReader},
    io::{MediaSourceStream, MediaSourceStreamOptions},
};

use super::invalid;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum MpegVersion {
    V1,
    V2,
}

impl MpegVersion {
    pub fn name(self) -> &'static str {
        match self {
            Self::V1 => "MPEG-1",
            Self::V2 => "MPEG-2",
        }
    }
}

#[derive(Debug)]
pub struct Mp3 {
    pub version: MpegVersion,
    pub sample_rate: u32,
    channels: u16,
    pub min_bitrate_kbps: u16,
    pub max_bitrate_kbps: u16,
    pub id3v2_tags: usize,
    pub has_id3v1: bool,
    /// Bytes discarded from an incomplete final MPEG frame.
    pub incomplete_frame_bytes: usize,
    /// Decoded PCM in interleaved order, at the source sample rate.
    pub samples: Vec<f32>,
}

impl Mp3 {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        let (audio, id3v2_tags) = skip_id3v2(bytes)?;
        let has_id3v1 = audio
            .len()
            .checked_sub(128)
            .is_some_and(|offset| audio[offset..].starts_with(b"TAG"));
        let audio = &audio[..audio.len() - usize::from(has_id3v1) * 128];
        let first = FrameHeader::read(audio)?;
        let mut rest = audio;
        let mut min_bitrate_kbps = first.bitrate_kbps;
        let mut max_bitrate_kbps = first.bitrate_kbps;
        // The streaming demuxer treats a short final frame as EOF. Walk the
        // headers to report that tail and reject earlier lost synchronization.
        while !rest.is_empty() {
            let frame = FrameHeader::read(rest)?;
            if frame.version != first.version
                || frame.sample_rate != first.sample_rate
                || frame.channels != first.channels
            {
                return Err(invalid("MP3 stream changes sample format"));
            }
            min_bitrate_kbps = min_bitrate_kbps.min(frame.bitrate_kbps);
            max_bitrate_kbps = max_bitrate_kbps.max(frame.bitrate_kbps);
            let Some(next) = rest.get(frame.byte_len..) else {
                break;
            };
            rest = next;
        }
        let audio = &audio[..audio.len() - rest.len()];
        if audio.is_empty() {
            return Err(invalid("MP3 contains no complete MPEG frame"));
        }

        let source =
            MediaSourceStream::new(Box::new(Cursor::new(audio)), MediaSourceStreamOptions::default());
        let mut reader = MpaReader::try_new(source, FormatOptions::default()).map_err(codec_error)?;
        let params = reader
            .tracks()
            .first()
            .and_then(|track| track.codec_params.as_ref())
            .and_then(|params| params.audio())
            .filter(|params| params.codec == CODEC_ID_MP3)
            .ok_or_else(|| invalid("expected an MP3 audio track"))?;
        let mut decoder =
            MpaDecoder::try_new(params, &AudioDecoderOptions::default()).map_err(codec_error)?;

        const MAX_SAMPLES: usize = 32 * 1024 * 1024;
        let mut samples = Vec::new();
        while let Some(packet) = reader.next_packet().map_err(codec_error)? {
            let decoded = decoder.decode(&packet).map_err(codec_error)?;
            let start = samples.len();
            let count = decoded.samples_interleaved();
            if count > MAX_SAMPLES - start {
                return Err(invalid("MP3 exceeds the decoded sample limit"));
            }
            samples.resize(start + count, 0.0_f32);
            decoded.copy_to_slice_interleaved(&mut samples[start..]);
            if samples[start..].iter().any(|sample| !sample.is_finite()) {
                return Err(invalid("non-finite decoded MP3 sample"));
            }
        }
        if samples.is_empty() {
            return Err(invalid("MP3 contains no audio samples"));
        }
        Ok(Self {
            version: first.version,
            sample_rate: first.sample_rate,
            channels: first.channels,
            min_bitrate_kbps,
            max_bitrate_kbps,
            id3v2_tags,
            has_id3v1,
            incomplete_frame_bytes: rest.len(),
            samples,
        })
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    pub fn frame_count(&self) -> usize {
        self.samples.len() / usize::from(self.channels)
    }
}

struct FrameHeader {
    version: MpegVersion,
    sample_rate: u32,
    channels: u16,
    bitrate_kbps: u16,
    byte_len: usize,
}

impl FrameHeader {
    fn read(bytes: &[u8]) -> io::Result<Self> {
        let Some(&[sync, version_layer, rate, mode]) = bytes.first_chunk::<4>() else {
            return Err(invalid("truncated MP3 frame header"));
        };
        if sync != 0xff || version_layer & 0xe6 != 0xe2 {
            return Err(invalid("expected an MPEG Layer III frame"));
        }
        let (version, rate_divisor, bitrates) = match (version_layer >> 3) & 3 {
            3 => (
                MpegVersion::V1,
                1,
                [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
            ),
            2 => (
                MpegVersion::V2,
                2,
                [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
            ),
            _ => return Err(invalid("unsupported MP3 MPEG version")),
        };
        let sample_rate = [44_100, 48_000, 32_000]
            .get(usize::from((rate >> 2) & 3))
            .ok_or_else(|| invalid("invalid MP3 sample rate index"))?
            / rate_divisor;
        let bitrate_kbps = (rate >> 4)
            .checked_sub(1)
            .and_then(|index| bitrates.get(usize::from(index)))
            .copied()
            .ok_or_else(|| invalid("unsupported MP3 bitrate index"))?;
        let padding = u32::from((rate >> 1) & 1);
        // Layer III carries 1152 samples per MPEG-1 frame and 576 per MPEG-2 frame.
        let byte_len = (144_000 / rate_divisor * u32::from(bitrate_kbps) / sample_rate + padding) as usize;
        Ok(Self {
            version,
            sample_rate,
            channels: if mode >> 6 == 3 { 1 } else { 2 },
            bitrate_kbps,
            byte_len,
        })
    }
}

fn skip_id3v2(mut bytes: &[u8]) -> io::Result<(&[u8], usize)> {
    let mut tags = 0;
    while bytes.starts_with(b"ID3") {
        let header = bytes
            .first_chunk::<10>()
            .ok_or_else(|| invalid("truncated ID3v2 header"))?;
        let version = header[3];
        if !matches!(version, 2..=4) || header[4] == 0xff || header[6..].iter().any(|b| b & 0x80 != 0) {
            return Err(invalid("invalid ID3v2 header"));
        }
        let body_len = header[6..]
            .iter()
            .fold(0_usize, |size, &b| (size << 7) | usize::from(b));
        let body_end = header.len() + body_len;
        bytes = bytes
            .get(body_end..)
            .ok_or_else(|| invalid("truncated ID3v2 tag"))?;
        if version == 4 && header[5] & 0x10 != 0 {
            let footer = bytes
                .first_chunk::<10>()
                .ok_or_else(|| invalid("truncated ID3v2 footer"))?;
            if &footer[..3] != b"3DI" || footer[3..] != header[3..] {
                return Err(invalid("invalid ID3v2 footer"));
            }
            bytes = &bytes[footer.len()..];
        }
        tags += 1;
    }
    Ok((bytes, tags))
}

fn codec_error(error: symphonia_core::errors::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}
