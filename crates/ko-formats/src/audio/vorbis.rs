//! A later client's Ogg Vorbis sound (51g §7.1, Q-2326), decoded to PCM as an MP3 is.
//!
//! The pages follow RFC 3533 (the Ogg encapsulation format) and each stream's first packet the Vorbis I
//! specification's identification header (its §4.2.2); both are checked before decoding. A chained file (streams
//! one after another) is decoded stream by stream and joined when every stream has one rate and channel count.

use std::io::{self, Cursor};

use symphonia_codec_vorbis::VorbisDecoder;
use symphonia_core::{
    codecs::audio::{AudioDecoder, AudioDecoderOptions, well_known::CODEC_ID_VORBIS},
    formats::{FormatOptions, FormatReader},
    io::{MediaSourceStream, MediaSourceStreamOptions},
};
use symphonia_format_ogg::OggReader;

use super::invalid;

/// RFC 3533 §6: the capture pattern that starts every page.
const CAPTURE: &[u8; 4] = b"OggS";
/// RFC 3533 §6: the fixed part of a page header, before its segment table.
const PAGE_HEADER: usize = 27;
/// RFC 3533 §6 header type flags: a continued packet, the first page of a stream, its last page.
const CONTINUED: u8 = 0x01;
const FIRST: u8 = 0x02;
const LAST: u8 = 0x04;
/// Vorbis I §4.2.2: the identification header's length, and the blocksize exponents it allows (64 to 8192).
const IDENTIFICATION: usize = 30;
const BLOCKSIZE_EXPONENTS: std::ops::RangeInclusive<u8> = 6..=13;
/// The decoded sample bound, as for MP3.
const MAX_SAMPLES: usize = 32 * 1024 * 1024;

/// A decoded Vorbis file.
#[derive(Debug)]
pub struct Vorbis {
    pub channels: u16,
    pub sample_rate: u32,
    /// The first stream's nominal bitrate, in bits per second (0 when unset).
    pub nominal_bitrate: i32,
    pub streams: usize,
    pub pages: usize,
    /// The sum of each stream's last granule position: the length its pages declare, in sample frames
    /// (Vorbis I §A.2).
    pub declared_frames: u64,
    /// Zero bytes after the last page, ignored as padding.
    pub padding: usize,
    /// Pages after a stream's first last-page flag that carry on its sequence, kept as part of it.
    pub repeated_last_pages: usize,
    /// Decoded PCM in interleaved order, at the source sample rate.
    pub samples: Vec<f32>,
}

impl Vorbis {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        let Walk {
            streams,
            padding,
            repeated_last_pages,
        } = streams(bytes)?;
        let first = &streams[0];
        if streams
            .iter()
            .any(|stream| (stream.channels, stream.sample_rate) != (first.channels, first.sample_rate))
        {
            return Err(invalid(
                "the chained Vorbis streams differ in sample rate or channel count",
            ));
        }
        let mut samples = Vec::new();
        for stream in &streams {
            decode(stream, &mut samples)?;
        }
        if samples.is_empty() {
            return Err(invalid("the Vorbis stream holds no audio"));
        }
        Ok(Self {
            channels: u16::from(first.channels),
            sample_rate: first.sample_rate,
            nominal_bitrate: first.nominal_bitrate,
            streams: streams.len(),
            pages: streams.iter().map(|stream| stream.pages).sum(),
            declared_frames: streams.iter().map(|stream| stream.frames).sum(),
            padding,
            repeated_last_pages,
            samples,
        })
    }

    pub fn frame_count(&self) -> usize {
        self.samples.len() / usize::from(self.channels)
    }

    /// Q-2326: how many frames fewer the file holds than its pages declare.
    pub fn shortfall(&self) -> u64 {
        self.declared_frames.saturating_sub(self.frame_count() as u64)
    }
}

/// One logical stream of the file, checked page by page.
#[derive(Debug)]
struct Stream<'a> {
    bytes: &'a [u8],
    channels: u8,
    sample_rate: u32,
    nominal_bitrate: i32,
    pages: usize,
    frames: u64,
}

/// What the page walk found.
#[derive(Debug)]
struct Walk<'a> {
    streams: Vec<Stream<'a>>,
    padding: usize,
    repeated_last_pages: usize,
}

/// RFC 3533: the file's streams, one after another. Each runs from a first page to a last page, its pages in
/// sequence and of one serial number; streams that overlap (multiplexed) are refused. Two departures seen in 2613
/// are kept: zero bytes after the last page are padding, and pages that carry on a stream's sequence after its
/// last-page flag (the flag set on each of its final pages) belong to it.
fn streams(bytes: &[u8]) -> io::Result<Walk<'_>> {
    let mut rest = bytes;
    let mut streams: Vec<Stream<'_>> = Vec::new();
    let mut open: Option<(usize, u32)> = None;
    let mut closed: Option<(usize, u32)> = None;
    let mut repeated_last_pages = 0;
    let mut padding = 0;
    while !rest.is_empty() {
        if open.is_none() && !streams.is_empty() && rest.iter().all(|&byte| byte == 0) {
            padding = rest.len();
            break;
        }
        let start = bytes.len() - rest.len();
        let page = Page::read(&mut rest)?;
        let end = bytes.len() - rest.len();
        if open.is_none()
            && let Some((from, serial)) = closed
            && page.flags & FIRST == 0
            && page.serial == serial
            && streams
                .last()
                .is_some_and(|stream| usize::try_from(page.sequence).ok() == Some(stream.pages))
        {
            open = Some((from, serial));
            repeated_last_pages += 1;
        }
        match open {
            None => {
                if page.flags & FIRST == 0 || page.flags & CONTINUED != 0 {
                    return Err(invalid(if streams.is_empty() {
                        "the first Ogg page does not begin a stream"
                    } else {
                        "Ogg data follows a stream's last page without beginning a new stream"
                    }));
                }
                let (channels, sample_rate, nominal_bitrate) = identification(page.body)?;
                streams.push(Stream {
                    bytes: &bytes[start..end],
                    channels,
                    sample_rate,
                    nominal_bitrate,
                    pages: 0,
                    frames: 0,
                });
                open = Some((start, page.serial));
            }
            Some((_, serial)) if page.flags & FIRST != 0 || page.serial != serial => {
                return Err(invalid("the Ogg file holds more than one logical stream at once"));
            }
            Some(_) => {}
        }
        let (from, _) = open.expect("a stream is open");
        let stream = streams.last_mut().expect("a stream is open");
        if usize::try_from(page.sequence).ok() != Some(stream.pages) {
            return Err(invalid("an Ogg page is out of sequence"));
        }
        if page.granule != u64::MAX {
            stream.frames = page.granule;
        }
        stream.pages += 1;
        stream.bytes = &bytes[from..end];
        if page.flags & LAST != 0 {
            closed = open.take();
        }
    }
    if streams.is_empty() {
        return Err(invalid("expected an Ogg page"));
    }
    if open.is_some() {
        return Err(invalid("the Ogg stream has no last page (truncated)"));
    }
    if streams.iter().any(|stream| stream.pages < 2) {
        return Err(invalid("the Vorbis stream holds no audio"));
    }
    Ok(Walk {
        streams,
        padding,
        repeated_last_pages,
    })
}

/// Decode one stream onto `samples`. Past its declared length the output is cut there (Vorbis I §A.2); short of
/// it, what it holds is kept, and [`Vorbis::shortfall`] says by how much.
fn decode(stream: &Stream<'_>, samples: &mut Vec<f32>) -> io::Result<()> {
    let source = MediaSourceStream::new(
        Box::new(Cursor::new(stream.bytes)),
        MediaSourceStreamOptions::default(),
    );
    let mut reader = OggReader::try_new(source, FormatOptions::default()).map_err(codec_error)?;
    let track = reader
        .tracks()
        .first()
        .ok_or_else(|| invalid("expected a Vorbis audio track"))?;
    let id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .filter(|params| params.codec == CODEC_ID_VORBIS)
        .ok_or_else(|| invalid("expected a Vorbis audio track"))?;
    let mut decoder = VorbisDecoder::try_new(params, &AudioDecoderOptions::default()).map_err(codec_error)?;
    let begin = samples.len();
    while let Some(packet) = reader.next_packet().map_err(codec_error)? {
        if packet.track_id != id {
            return Err(invalid("the Ogg file holds more than one logical stream at once"));
        }
        let decoded = decoder.decode(&packet).map_err(codec_error)?;
        if decoded.spec().channels().count() != usize::from(stream.channels)
            || decoded.spec().rate() != stream.sample_rate
        {
            return Err(invalid("the Vorbis stream changes sample format"));
        }
        let start = samples.len();
        let count = decoded.samples_interleaved();
        if count > MAX_SAMPLES - start {
            return Err(invalid("the Vorbis stream exceeds the decoded sample limit"));
        }
        samples.resize(start + count, 0.0_f32);
        decoded.copy_to_slice_interleaved(&mut samples[start..]);
        if samples[start..].iter().any(|sample| !sample.is_finite()) {
            return Err(invalid("non-finite decoded Vorbis sample"));
        }
    }
    let declared = usize::try_from(stream.frames)
        .ok()
        .and_then(|frames| frames.checked_mul(usize::from(stream.channels)))
        .unwrap_or(usize::MAX);
    if samples.len() - begin > declared {
        samples.truncate(begin + declared);
    }
    Ok(())
}

struct Page<'a> {
    flags: u8,
    granule: u64,
    serial: u32,
    sequence: u32,
    body: &'a [u8],
}

impl<'a> Page<'a> {
    /// RFC 3533 §6: one page, its CRC checked.
    fn read(rest: &mut &'a [u8]) -> io::Result<Self> {
        let bytes = *rest;
        if bytes.len() < PAGE_HEADER || &bytes[..4] != CAPTURE {
            return Err(invalid("expected an Ogg page"));
        }
        if bytes[4] != 0 {
            return Err(invalid("unknown Ogg stream structure version"));
        }
        let flags = bytes[5];
        if flags & !(CONTINUED | FIRST | LAST) != 0 {
            return Err(invalid("unknown Ogg header type flags"));
        }
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"));
        let granule = u64::from(word(6)) | (u64::from(word(10)) << 32);
        let (serial, sequence, crc) = (word(14), word(18), word(22));
        let segments = usize::from(bytes[26]);
        let table = bytes
            .get(PAGE_HEADER..PAGE_HEADER + segments)
            .ok_or_else(|| invalid("truncated Ogg segment table"))?;
        let body_len: usize = table.iter().map(|&lace| usize::from(lace)).sum();
        let len = PAGE_HEADER + segments + body_len;
        let page = bytes.get(..len).ok_or_else(|| invalid("truncated Ogg page"))?;
        if page_crc(page) != crc {
            return Err(invalid("an Ogg page's CRC does not match"));
        }
        *rest = &bytes[len..];
        Ok(Self {
            flags,
            granule,
            serial,
            sequence,
            body: &page[PAGE_HEADER + segments..],
        })
    }
}

/// RFC 3533 §6: CRC-32 with generator 0x04c11db7, initial value and final XOR 0, over the page with its CRC field
/// as zeros.
fn page_crc(page: &[u8]) -> u32 {
    let mut crc = 0_u32;
    for (at, &byte) in page.iter().enumerate() {
        let byte = if (22..26).contains(&at) { 0 } else { byte };
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Vorbis I §4.2.2: the identification header, alone on the first page. Returns the channels, the sample rate and
/// the nominal bitrate.
fn identification(body: &[u8]) -> io::Result<(u8, u32, i32)> {
    if body.starts_with(b"OpusHead") {
        return Err(invalid("an Ogg Opus stream, not Vorbis"));
    }
    if body.len() < 7 || body[0] != 1 || &body[1..7] != b"vorbis" {
        return Err(invalid("an Ogg stream that is not Vorbis"));
    }
    if body.len() != IDENTIFICATION {
        return Err(invalid(
            "the Vorbis identification header is not alone on the first page",
        ));
    }
    let word = |at: usize| u32::from_le_bytes(body[at..at + 4].try_into().expect("four bytes"));
    if word(7) != 0 {
        return Err(invalid("unknown Vorbis version"));
    }
    let channels = body[11];
    let sample_rate = word(12);
    if channels == 0 || sample_rate == 0 {
        return Err(invalid("the Vorbis stream has no channels or no sample rate"));
    }
    let nominal_bitrate = word(20) as i32;
    let (short, long) = (body[28] & 0x0f, body[28] >> 4);
    if !BLOCKSIZE_EXPONENTS.contains(&short) || !BLOCKSIZE_EXPONENTS.contains(&long) || short > long {
        return Err(invalid("the Vorbis blocksizes are out of range"));
    }
    if body[29] & 1 == 0 {
        return Err(invalid("the Vorbis identification header has no framing bit"));
    }
    Ok((channels, sample_rate, nominal_bitrate))
}

fn codec_error(error: symphonia_core::errors::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetic tones (440 Hz for 0.1 s at 22,050 Hz, 880 Hz for 0.05 s at 44,100 Hz, both mono), encoded with
    /// libvorbis for these tests.
    const TONE_22050: &[u8] = include_bytes!("../../fuzz/seeds/vorbis_read/tone-22050.ogg");
    const TONE_44100: &[u8] = include_bytes!("../../fuzz/seeds/vorbis_read/tone-44100.ogg");
    const OPUS: &[u8] = include_bytes!("../../fuzz/seeds/vorbis_read/opus-head.ogg");

    /// A synthetic page holding `packets` (each under 255 bytes), its CRC filled in.
    fn page(flags: u8, granule: u64, serial: u32, sequence: u32, packets: &[&[u8]]) -> Vec<u8> {
        let mut bytes = Vec::from(*CAPTURE);
        bytes.push(0);
        bytes.push(flags);
        bytes.extend_from_slice(&granule.to_le_bytes());
        bytes.extend_from_slice(&serial.to_le_bytes());
        bytes.extend_from_slice(&sequence.to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        bytes.push(packets.len() as u8);
        bytes.extend(packets.iter().map(|packet| packet.len() as u8));
        for packet in packets {
            bytes.extend_from_slice(packet);
        }
        let crc = page_crc(&bytes);
        bytes[22..26].copy_from_slice(&crc.to_le_bytes());
        bytes
    }

    fn identification_header(channels: u8, rate: u32) -> Vec<u8> {
        let mut header = vec![1];
        header.extend_from_slice(b"vorbis");
        header.extend_from_slice(&0_u32.to_le_bytes());
        header.push(channels);
        header.extend_from_slice(&rate.to_le_bytes());
        for bitrate in [0_i32, 96_000, 0] {
            header.extend_from_slice(&bitrate.to_le_bytes());
        }
        header.push(0xb8);
        header.push(1);
        header
    }

    /// A synthetic stream's pages (the identification page, a page of other headers and an audio page ending it),
    /// which the page walk checks; its packets are not real Vorbis, so it is not decoded.
    fn pages(serial: u32, frames: u64) -> Vec<u8> {
        let mut bytes = page(FIRST, 0, serial, 0, &[&identification_header(1, 22_050)]);
        bytes.extend(page(0, 0, serial, 1, &[&[3, b'v'], &[5, b'v']]));
        bytes.extend(page(LAST, frames, serial, 2, &[&[0; 12]]));
        bytes
    }

    #[test]
    fn q_2326_a_vorbis_file_decodes_to_pcm() {
        let vorbis = Vorbis::from_slice(TONE_22050).unwrap();
        assert_eq!(
            (vorbis.channels, vorbis.sample_rate, vorbis.streams),
            (1, 22_050, 1)
        );
        assert_eq!(vorbis.frame_count(), 2205);
        assert_eq!((vorbis.declared_frames, vorbis.shortfall()), (2205, 0));
        let peak = vorbis
            .samples
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        assert!((0.05..=1.0).contains(&peak), "{peak}");
    }

    #[test]
    fn q_2326_a_chained_file_is_joined_when_its_streams_agree() {
        let chained = [TONE_22050, TONE_22050].concat();
        let vorbis = Vorbis::from_slice(&chained).unwrap();
        assert_eq!(
            (vorbis.streams, vorbis.frame_count(), vorbis.declared_frames),
            (2, 4410, 4410)
        );
        let mixed = [TONE_22050, TONE_44100].concat();
        assert_eq!(
            Vorbis::from_slice(&mixed).unwrap_err().to_string(),
            "the chained Vorbis streams differ in sample rate or channel count"
        );
    }

    #[test]
    fn q_2326_a_file_declaring_more_than_it_holds_gives_what_it_holds() {
        // Raise the last page's granule position by 1000 frames and refill its CRC.
        let mut bytes = TONE_22050.to_vec();
        let last = (0..bytes.len() - 4)
            .rev()
            .find(|&at| &bytes[at..at + 4] == CAPTURE)
            .unwrap();
        let granule = u64::from_le_bytes(bytes[last + 6..last + 14].try_into().unwrap());
        bytes[last + 6..last + 14].copy_from_slice(&(granule + 1000).to_le_bytes());
        let crc = page_crc(&bytes[last..]);
        bytes[last + 22..last + 26].copy_from_slice(&crc.to_le_bytes());
        let vorbis = Vorbis::from_slice(&bytes).unwrap();
        // Without the trim the last page gave, the decoder keeps its last block whole (the encoder's padding): 2560
        // frames, 645 short of the 3205 declared.
        assert_eq!((vorbis.frame_count(), vorbis.shortfall()), (2560, 645));
    }

    /// Q-2326: as in 2613, zero padding after the last page is ignored, and pages carrying on a stream's sequence
    /// after its last-page flag belong to it.
    #[test]
    fn q_2326_padding_and_repeated_last_pages_are_kept() {
        let padded = [TONE_22050, &[0; 5000]].concat();
        let vorbis = Vorbis::from_slice(&padded).unwrap();
        assert_eq!((vorbis.padding, vorbis.frame_count()), (5000, 2205));

        let mut repeated = page(FIRST, 0, 7, 0, &[&identification_header(1, 22_050)]);
        repeated.extend(page(0, 0, 7, 1, &[&[3, b'v'], &[5, b'v']]));
        repeated.extend(page(LAST, 100, 7, 2, &[&[0; 12]]));
        repeated.extend(page(LAST, 200, 7, 3, &[&[0; 12]]));
        let walk = streams(&repeated).unwrap();
        assert_eq!((walk.streams.len(), walk.repeated_last_pages), (1, 1));
        assert_eq!((walk.streams[0].pages, walk.streams[0].frames), (4, 200));
        // Padding that is not all zeros is not padding.
        let mut junk = TONE_22050.to_vec();
        junk.extend([0, 0, 1]);
        assert_eq!(
            Vorbis::from_slice(&junk).unwrap_err().to_string(),
            "expected an Ogg page"
        );
    }

    #[test]
    fn q_2326_the_crc_is_rfc_3533s() {
        // RFC 3533's CRC-32 (generator 0x04c11db7, no reflection, initial value and final XOR 0) of "123456789"
        // is 0x89a1897f; the page CRC zeroes bytes 22 to 25, which this input does not reach.
        assert_eq!(page_crc(b"123456789"), 0x89a1_897f);
    }

    #[test]
    fn q_2326_any_other_ogg_stream_is_refused_with_its_reason() {
        let reason = |bytes: &[u8]| Vorbis::from_slice(bytes).unwrap_err().to_string();
        let walk = |bytes: &[u8]| streams(bytes).unwrap_err().to_string();
        assert_eq!(reason(OPUS), "an Ogg Opus stream, not Vorbis");
        assert_eq!(
            OPUS,
            &page(
                FIRST | LAST,
                0,
                7,
                0,
                &[b"OpusHead\x01\x01\x38\x01\x80\xbb\0\0\0\0\0"]
            )[..]
        );
        let other = page(FIRST | LAST, 0, 7, 0, &[b"\x80theora"]);
        assert_eq!(reason(&other), "an Ogg stream that is not Vorbis");

        let good = pages(7, 4410);
        assert_eq!(streams(&good).unwrap().streams.len(), 1);
        let mut damaged = good.clone();
        *damaged.last_mut().unwrap() ^= 1;
        assert_eq!(walk(&damaged), "an Ogg page's CRC does not match");
        assert_eq!(walk(&good[..good.len() - 1]), "truncated Ogg page");
        let first_two = page(FIRST, 0, 7, 0, &[&identification_header(1, 22_050)]).len()
            + page(0, 0, 7, 1, &[&[3, b'v'], &[5, b'v']]).len();
        assert_eq!(
            walk(&good[..first_two]),
            "the Ogg stream has no last page (truncated)"
        );
        let mut chained = good.clone();
        chained.extend(pages(9, 10));
        assert_eq!(streams(&chained).unwrap().streams.len(), 2);
        let mut stray = good.clone();
        // Not the next page of the stream (a sequence gap), so not a continuation.
        stray.extend(page(0, 10, 7, 5, &[&[0; 4]]));
        assert_eq!(
            walk(&stray),
            "Ogg data follows a stream's last page without beginning a new stream"
        );
        let mut two_streams = page(FIRST, 0, 7, 0, &[&identification_header(1, 22_050)]);
        two_streams.extend(page(LAST, 10, 8, 1, &[&[0; 4]]));
        assert_eq!(
            walk(&two_streams),
            "the Ogg file holds more than one logical stream at once"
        );
        let silent = page(FIRST | LAST, 0, 7, 0, &[&identification_header(1, 22_050)]);
        assert_eq!(walk(&silent), "the Vorbis stream holds no audio");
        let no_channels = page(FIRST, 0, 7, 0, &[&identification_header(0, 22_050)]);
        assert_eq!(
            walk(&no_channels),
            "the Vorbis stream has no channels or no sample rate"
        );
    }
}
