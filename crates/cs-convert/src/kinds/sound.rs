//! MAP-170 sound and music sources for the packer's Opus encoder: stock WAV and MP3 sounds, and a later client's Ogg
//! Vorbis sounds (Q-2326, 51g §7.1), are staged as PCM WAV.

use crate::index::DataFile;

use cs_pack_core::{AssetId, AssetKind, Role};
use ko_formats::audio::{Sound, SoundTable, read_sound_bytes};
use serde_json::{Value, json};

use crate::{
    asset::{Asset, escape_path, with_extension},
    index::{ClientIndex, extension},
    plugin::{ConversionContext, Converted, DeviationNote, Format, FormatResult, Parsed},
};

use super::sound_table;

/// CONV-020's report line for names with characters outside the asset ID grammar.
pub(crate) const ESCAPED: &str = "replaced characters outside [a-z0-9_.-] with _ (Q-1212)";

pub(crate) struct SoundSource {
    metadata: Value,
    /// The staged PCM WAV.
    bytes: Vec<u8>,
}

pub(crate) struct SoundFileFormat;

impl Format for SoundFileFormat {
    type Data = SoundSource;

    const KIND: &'static str = "audio";
    const EXTENSIONS: &'static [&'static str] = &["mp3", "wav", "ogg"];

    /// CONV-012 (Q-1567): sounds from the sound table (its reader names them). The zones' music rows and the UI
    /// sound columns are followed from the zone and layout sources; a full-client run adds the sounds the converter
    /// opens by a fixed name (`references::fixed_names`).
    fn roots(&self, index: &ClientIndex) -> Vec<String> {
        index
            .lookup(sound_table::STOCK)
            .map(|file| file.key().to_owned())
            .into_iter()
            .collect()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        self.read_named("", file)
    }

    fn read_named(&self, source: &str, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        let bytes = read_sound_bytes(file)?;
        let mut known_defects = Vec::new();
        let (format, metadata, staged) = match Sound::from_slice(&bytes)? {
            Sound::Wav(wav) => (
                "wav",
                json!({
                    "format": "wav",
                    "encoding": "pcm",
                    "channels": wav.channels(),
                    "sample_rate": wav.sample_rate(),
                    "bits_per_sample": wav.bits_per_sample(),
                    "frames": wav.frame_count(),
                    "pcm_bytes": wav.pcm_bytes().len(),
                }),
                pcm_wav(
                    wav.channels(),
                    wav.sample_rate(),
                    wav.frame_count(),
                    wav.samples_i16(),
                )?,
            ),
            Sound::Mp3(mp3) => {
                if mp3.incomplete_frame_bytes != 0 {
                    known_defects.push("discarded an incomplete final MP3 frame".to_owned());
                }
                (
                    "mp3",
                    json!({
                        "format": "mp3",
                        "mpeg_version": mp3.version.name(),
                        "layer": 3,
                        "channels": mp3.channels(),
                        "sample_rate": mp3.sample_rate,
                        "min_bitrate_kbps": mp3.min_bitrate_kbps,
                        "max_bitrate_kbps": mp3.max_bitrate_kbps,
                        "frames": mp3.frame_count(),
                        "id3v2_tags": mp3.id3v2_tags,
                        "has_id3v1": mp3.has_id3v1,
                        "incomplete_frame_bytes": mp3.incomplete_frame_bytes,
                    }),
                    pcm_wav(
                        mp3.channels(),
                        mp3.sample_rate,
                        mp3.frame_count(),
                        mp3.samples
                            .into_iter()
                            .map(|sample| (sample * 32_768.0).round() as i16),
                    )?,
                )
            }
            Sound::Vorbis(vorbis) => {
                // Q-2326 (51g §7.1): decoded and staged as PCM WAV, as an MP3 is; a file that declares more than it
                // holds gives what it holds, with a warning past 256 frames.
                if vorbis.padding != 0 {
                    known_defects.push(format!(
                        "Q-2326: {} zero byte(s) of padding follow the last Ogg page",
                        vorbis.padding
                    ));
                }
                if vorbis.repeated_last_pages != 0 {
                    known_defects.push(format!(
                        "Q-2326: {} page(s) carry on the stream after its last-page flag",
                        vorbis.repeated_last_pages
                    ));
                }
                let shortfall = vorbis.shortfall();
                if shortfall > VORBIS_SHORTFALL_WARNING {
                    known_defects.push(format!(
                        "Q-2326: the Vorbis stream holds {shortfall} frame(s) fewer than its last page declares"
                    ));
                }
                (
                    "ogg",
                    json!({
                        "format": "ogg",
                        "encoding": "vorbis",
                        "channels": vorbis.channels,
                        "sample_rate": vorbis.sample_rate,
                        "nominal_bitrate": vorbis.nominal_bitrate,
                        "streams": vorbis.streams,
                        "pages": vorbis.pages,
                        "declared_frames": vorbis.declared_frames,
                        "frames": vorbis.frame_count(),
                    }),
                    pcm_wav(
                        vorbis.channels,
                        vorbis.sample_rate,
                        vorbis.frame_count(),
                        vorbis
                            .samples
                            .into_iter()
                            .map(|sample| (sample * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16),
                    )?,
                )
            }
        };
        if let Some(suffix) = extension(source)
            && suffix != format
        {
            known_defects.push(format!(
                "sound filename extension .{suffix} contains {format} data"
            ));
        }
        Ok(Parsed {
            data: SoundSource {
                metadata,
                bytes: staged,
            },
            references: Vec::new(),
            known_defects,
        })
    }

    fn inspect(&self, data: &Self::Data) -> FormatResult<Value> {
        Ok(data.metadata.clone())
    }

    fn convert(
        &self,
        source: &str,
        data: &SoundSource,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        let music = source == crate::profile::front::MUSIC
            || context
                .reference::<SoundTable>(sound_table::STOCK)
                .is_some_and(|table| {
                    table.rows.values().any(|row| {
                        row.kind == 2
                            && context
                                .index
                                .lookup(&row.path)
                                .is_some_and(|file| file.key() == source)
                    })
                });
        let mapping = MappedSound::new(context.index, source)?;
        let mut converted = Converted {
            assets: vec![Asset {
                id: mapping.id,
                kind: if music { AssetKind::Music } else { AssetKind::Sound },
                role: Role::Client,
                bytes: data.bytes.clone(),
            }],
            ..Converted::default()
        };
        if mapping.escaped {
            converted.deviations.push(DeviationNote {
                requirement: "CONV-020".into(),
                reason: ESCAPED.into(),
            });
        }
        Ok(converted)
    }
}

pub(crate) struct MappedSound {
    pub(crate) id: AssetId,
    escaped: bool,
}

impl MappedSound {
    pub(crate) fn new(index: &ClientIndex, source: &str) -> FormatResult<Self> {
        let (stem, suffix) = source.rsplit_once('.').ok_or("audio source has no extension")?;
        // CONV-020 (Q-1212): a WAV and an MP3 of one stem would give one asset ID, which fails the conversion.
        if suffix == "mp3"
            && let Some(wav) = index.lookup(&format!("{stem}.wav"))
            && !index.superseded().contains(wav.key())
        {
            return Err(format!("CONV-020: {source} and {} give one asset ID", wav.key()).into());
        }
        let path = escape_path(source);
        Ok(Self {
            id: with_extension(&path, "wav")?,
            escaped: path != source,
        })
    }
}

/// Q-2326: a Vorbis file short of its declared length by more than this many frames is reported.
const VORBIS_SHORTFALL_WARNING: u64 = 256;

fn pcm_wav(
    channels: u16,
    rate: u32,
    frames: usize,
    samples: impl Iterator<Item = i16>,
) -> FormatResult<Vec<u8>> {
    if frames == 0 || u64::try_from(frames)? > cs_formats::audio::MAX_DURATION_SECONDS * u64::from(rate) {
        return Err("audio must contain samples and fit the package duration limit".into());
    }
    let align = channels
        .checked_mul(2)
        .ok_or("WAV block alignment is too large")?;
    let byte_rate = rate
        .checked_mul(u32::from(align))
        .ok_or("WAV byte rate is too large")?;
    let data_len = u32::try_from(frames)?
        .checked_mul(u32::from(align))
        .ok_or("WAV data is too large")?;
    let riff_len = data_len.checked_add(36).ok_or("RIFF data is too large")?;
    let mut bytes = Vec::new();
    let file_len = usize::try_from(riff_len.checked_add(8).ok_or("WAV file is too large")?)?;
    bytes.try_reserve_exact(file_len)?;
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&riff_len.to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&byte_rate.to_le_bytes());
    bytes.extend_from_slice(&align.to_le_bytes());
    bytes.extend_from_slice(&16_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    bytes.extend(samples.flat_map(i16::to_le_bytes));
    Ok(bytes)
}
