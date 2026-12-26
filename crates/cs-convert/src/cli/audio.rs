//! Inspect stock sound files and sound IDs.

use std::path::Path;

use serde_json::Value;

use crate::{
    index::{extension, open_data_file},
    plugin::{Format, FormatResult, Registry},
};

use super::{sound::SoundFileFormat, sound_table::SoundTableFormat};

pub(super) fn inspect(key: &str, path: &Path) -> FormatResult<Option<Value>> {
    let value = match extension(key) {
        Some("mp3" | "wav" | "ogg") => {
            let format = SoundFileFormat;
            format.inspect(&format.read_named(key, open_data_file(path)?.into())?.data)?
        }
        Some("tbl") if key == "sound.tbl" => {
            let format = SoundTableFormat;
            format.inspect(&format.read(open_data_file(path)?.into())?.data)?
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}

pub fn register_audio(registry: &mut Registry) -> FormatResult<()> {
    registry.register(SoundFileFormat)?;
    registry.register(SoundTableFormat)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{
        collections::{BTreeMap, BTreeSet},
        env, fs,
        path::Path,
    };

    use cs_formats::table::{self, NoResolver, SourceOptions};
    use cs_pack_core::AssetKind;
    use ko_formats::audio::{
        MpegVersion::{V1, V2},
        Sound, SoundTable, Wav, read_sound_bytes,
    };

    use super::super::sound_table::STOCK as SOUND_TABLE;
    use super::*;
    use crate::{
        index::{ClientIndex, FileClass},
        pipeline,
        report::RunOptions,
    };

    pub(crate) const PCM8: &[u8] =
        include_bytes!("../../../ko-formats/fuzz/seeds/wav_read/pcm8-odd-chunks.wav");
    const PCM16: &[u8] = include_bytes!("../../../ko-formats/fuzz/seeds/wav_read/pcm16-stereo.wav");
    const MPEG1: &[u8] = include_bytes!("../../../ko-formats/fuzz/seeds/mp3_read/tone-mpeg1.mp3");
    const MPEG2: &[u8] = include_bytes!("../../../ko-formats/fuzz/seeds/mp3_read/tone-mpeg2-tagged.mp3");
    const TABLE: &[u8] = include_bytes!("../../../ko-formats/fuzz/seeds/sound_tbl_read/rows.tbl");
    const VORBIS: &[u8] = include_bytes!("../../../ko-formats/fuzz/seeds/vorbis_read/tone-22050.ogg");
    const OPUS: &[u8] = include_bytes!("../../../ko-formats/fuzz/seeds/vorbis_read/opus-head.ogg");

    /// A stock sound table with these rows (id, path, kind), enciphered as the client stores it.
    pub(crate) fn table_bytes(rows: &[(u32, &str, i32)]) -> Vec<u8> {
        let mut bytes: Vec<_> = [4_u32, 6, 7, 5, 5, rows.len() as u32]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        for &(id, path, kind) in rows {
            bytes.extend(id.to_le_bytes());
            bytes.extend((path.len() as u32).to_le_bytes());
            bytes.extend(path.bytes());
            bytes.extend(kind.to_le_bytes());
            bytes.extend(99_i32.to_le_bytes());
        }
        encrypt(&mut bytes);
        bytes
    }

    fn encrypt(bytes: &mut [u8]) {
        let mut key = 0x0816_u16;
        for byte in bytes {
            *byte ^= (key >> 8) as u8;
            key = key
                .wrapping_add(u16::from(*byte))
                .wrapping_mul(0x6081)
                .wrapping_add(0x1608);
        }
    }

    #[test]
    fn t_conv_01_t_kop_02_writes_pcm_and_keeps_silent_sound_ids() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::create_dir(root.join("data")).unwrap();
        fs::create_dir(root.join("snd")).unwrap();
        fs::write(
            root.join(SOUND_TABLE),
            table_bytes(&[
                (1, "SND\\Tone.MP3", 1),
                (2, "snd/synth score.wav", 2),
                (3, "snd/absent.wav", 0),
                (4, "", 2),
                (5, "snd/Other Tune .mp3", 0),
                (6, "snd/absent.wav", 1),
            ]),
        )
        .unwrap();
        fs::write(root.join("snd/Tone.MP3"), PCM8).unwrap();
        fs::write(root.join("snd/synth score.wav"), MPEG2).unwrap();
        fs::write(root.join("snd/Other Tune .mp3"), PCM8).unwrap();
        let index = ClientIndex::build(root).unwrap();
        let mut registry = Registry::default();
        register_audio(&mut registry).unwrap();
        let options = RunOptions {
            only: BTreeSet::from([SoundTableFormat::KIND.to_owned()]),
            ..RunOptions::default()
        };
        let (package, report) = pipeline::run(&index, &registry, None, options, None).unwrap();
        assert!(report.errors.is_empty());
        let counts = report.sound.as_ref().unwrap();
        assert_eq!((counts.rows, counts.missing_files, counts.null_assets), (6, 2, 3));

        let tone = package.asset(&"snd/tone.wav".parse().unwrap()).unwrap();
        assert_eq!(tone.kind, AssetKind::Sound);
        let wav = Wav::from_slice(&tone.bytes).unwrap();
        assert_eq!(wav.samples_i16().collect::<Vec<_>>(), [-32768, 0, 32512]);
        // CONV-020 (Q-1212): spaces become `_`, also one just before the extension.
        let score = package.asset(&"snd/synth_score.wav".parse().unwrap()).unwrap();
        assert_eq!(score.kind, AssetKind::Music);
        let wav = Wav::from_slice(&score.bytes).unwrap();
        let mp3 = ko_formats::audio::Mp3::from_slice(MPEG2).unwrap();
        assert_eq!(wav.frame_count(), mp3.frame_count());
        assert_eq!(wav.sample_rate(), mp3.sample_rate);
        assert!(wav.samples_i16().any(|sample| sample != 0));

        let table_source = package.asset(&"tables/sound.toml".parse().unwrap()).unwrap();
        let tables = cs_profile::engine::engine_tables().unwrap();
        let schema = tables.get("sound").unwrap();
        let compiled = table::compile_with_schema(
            schema,
            table_source.id.as_str(),
            &table_source.bytes,
            &NoResolver,
            &SourceOptions::default(),
        )
        .unwrap();
        let table = table::Table::from_bytes_expecting(&compiled.bytes, schema).unwrap();
        for (id, asset, index, name) in [
            (1_u32, table::Value::Asset("snd/tone.opus"), 1, "positional"),
            (2, table::Value::Asset("snd/synth_score.opus"), 2, "music"),
            (3, table::Value::Null, 0, "ui"),
            (4, table::Value::Null, 2, "music"),
            (5, table::Value::Asset("snd/other_tune_.opus"), 0, "ui"),
            (6, table::Value::Null, 1, "positional"),
        ] {
            let row = table.get(id).unwrap();
            assert_eq!(row.get("asset"), Some(asset));
            assert_eq!(row.get("kind"), Some(table::Value::Enum { index, name }));
            assert_eq!(row.get("max_instances"), Some(table::Value::UInt(0)));
        }
        let out = root.join("out");
        crate::writer::write(&out, package, &report).unwrap();
        let descriptor = fs::read_to_string(out.join("ko1534.base/package.toml")).unwrap();
        let descriptor: toml::Value = toml::from_str(&descriptor).unwrap();
        assert_eq!(
            descriptor["kinds"]["music"][0].as_str(),
            Some("snd/synth_score.wav")
        );
    }

    /// Q-2326 (51g §7.1): a later client's Ogg Vorbis file is decoded and staged as PCM WAV, as an MP3 is: a chained
    /// file is joined, one that declares more than it holds gives what it holds with a warning, and any other Ogg
    /// stream is refused with its reason. Of a `.wav` and an `.ogg` of one stem the table both names, the `.ogg` wins
    /// (CONV-063).
    #[test]
    fn q_2326_a_vorbis_sound_is_decoded_and_staged_as_wav() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::create_dir(root.join("data")).unwrap();
        fs::create_dir(root.join("snd")).unwrap();
        fs::write(
            root.join(SOUND_TABLE),
            table_bytes(&[
                (1, "Snd\\Click 2.ogg", 0),
                (2, "snd/tune.ogg", 2),
                (3, "snd/opus.ogg", 0),
                (4, "snd/riff.ogg", 0),
                (5, "snd/vorbis.wav", 0),
                (6, "snd/pair.wav", 0),
                (7, "snd/pair.ogg", 0),
                (8, "snd/chain.ogg", 0),
                (9, "snd/short.ogg", 0),
            ]),
        )
        .unwrap();
        // The last page's granule position raised by 1000 frames, its CRC refilled (RFC 3533 §6).
        let mut short = VORBIS.to_vec();
        let last = (0..short.len() - 4)
            .rev()
            .find(|&at| &short[at..at + 4] == b"OggS")
            .unwrap();
        let granule = u64::from_le_bytes(short[last + 6..last + 14].try_into().unwrap());
        short[last + 6..last + 14].copy_from_slice(&(granule + 1000).to_le_bytes());
        short[last + 22..last + 26].fill(0);
        let mut crc = 0_u32;
        for &byte in &short[last..] {
            crc ^= u32::from(byte) << 24;
            for _ in 0..8 {
                crc = if crc & 0x8000_0000 != 0 {
                    (crc << 1) ^ 0x04c1_1db7
                } else {
                    crc << 1
                };
            }
        }
        short[last + 22..last + 26].copy_from_slice(&crc.to_le_bytes());
        fs::write(root.join("snd/Click 2.ogg"), VORBIS).unwrap();
        fs::write(root.join("snd/tune.ogg"), VORBIS).unwrap();
        fs::write(root.join("snd/opus.ogg"), OPUS).unwrap();
        fs::write(root.join("snd/riff.ogg"), PCM8).unwrap();
        fs::write(root.join("snd/vorbis.wav"), VORBIS).unwrap();
        fs::write(root.join("snd/pair.wav"), PCM8).unwrap();
        fs::write(root.join("snd/pair.ogg"), VORBIS).unwrap();
        fs::write(root.join("snd/chain.ogg"), [VORBIS, VORBIS].concat()).unwrap();
        fs::write(root.join("snd/short.ogg"), &short).unwrap();
        let index = ClientIndex::build(root).unwrap();
        let mut registry = Registry::default();
        register_audio(&mut registry).unwrap();
        let options = RunOptions {
            only: BTreeSet::from([SoundTableFormat::KIND.to_owned()]),
            ..RunOptions::default()
        };
        let (package, report) = pipeline::run(&index, &registry, None, options, None).unwrap();

        let frames = |id: &str| {
            let asset = package.asset(&id.parse().unwrap()).unwrap();
            (asset.kind, Wav::from_slice(&asset.bytes).unwrap().frame_count())
        };
        assert_eq!(frames("snd/click_2.wav"), (AssetKind::Sound, 2205));
        assert_eq!(frames("snd/tune.wav"), (AssetKind::Music, 2205));
        assert_eq!(frames("snd/chain.wav"), (AssetKind::Sound, 4410));
        assert_eq!(frames("snd/short.wav"), (AssetKind::Sound, 2560));
        assert_eq!(frames("snd/vorbis.wav"), (AssetKind::Sound, 2205));
        assert_eq!(frames("snd/riff.wav"), (AssetKind::Sound, 3));
        // CONV-063: the `.ogg` of the pair wins.
        assert_eq!(frames("snd/pair.wav"), (AssetKind::Sound, 2205));
        let tone = package.asset(&"snd/click_2.wav".parse().unwrap()).unwrap();
        assert!(
            Wav::from_slice(&tone.bytes)
                .unwrap()
                .samples_i16()
                .any(|sample| sample.unsigned_abs() > 1000)
        );

        let errors: Vec<_> = report
            .errors
            .iter()
            .map(|error| (error.file.as_str(), error.reason.as_str()))
            .collect();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].0, "snd/opus.ogg");
        assert!(
            errors[0].1.contains("an Ogg Opus stream, not Vorbis"),
            "{errors:?}"
        );
        let warnings: BTreeSet<_> = report
            .warnings
            .iter()
            .map(|warning| warning.reason.as_str())
            .collect();
        for expected in [
            "Q-2326: the Vorbis stream holds 645 frame(s) fewer than its last page declares",
            "sound filename extension .ogg contains wav data",
            "sound filename extension .wav contains ogg data",
        ] {
            assert!(
                warnings.iter().any(|warning| warning.contains(expected)),
                "{expected}: {warnings:?}"
            );
        }

        let table_source = package.asset(&"tables/sound.toml".parse().unwrap()).unwrap();
        let tables = cs_profile::engine::engine_tables().unwrap();
        let schema = tables.get("sound").unwrap();
        let compiled = table::compile_with_schema(
            schema,
            table_source.id.as_str(),
            &table_source.bytes,
            &NoResolver,
            &SourceOptions::default(),
        )
        .unwrap();
        let table = table::Table::from_bytes_expecting(&compiled.bytes, schema).unwrap();
        for (id, asset) in [
            (1, Some("snd/click_2.opus")),
            (2, Some("snd/tune.opus")),
            (3, None),
            (4, Some("snd/riff.opus")),
            (5, Some("snd/vorbis.opus")),
            (6, Some("snd/pair.opus")),
            (7, Some("snd/pair.opus")),
            (8, Some("snd/chain.opus")),
            (9, Some("snd/short.opus")),
        ] {
            let expected = asset.map_or(table::Value::Null, table::Value::Asset);
            assert_eq!(table.get(id).unwrap().get("asset"), Some(expected), "row {id}");
        }
        let out = root.join("out");
        crate::writer::write(&out, package, &report).unwrap();
        let descriptor = fs::read_to_string(out.join("ko1534.base/package.toml")).unwrap();
        let descriptor: toml::Value = toml::from_str(&descriptor).unwrap();
        assert_eq!(descriptor["kinds"]["music"][0].as_str(), Some("snd/tune.wav"));
    }

    /// Q-2326 (CONV-063): of an `.mp3` and an `.ogg` of one stem the sound table names neither of, the `.ogg` is
    /// converted; of an `.mp3` and a `.wav` alone, neither is superseded.
    #[test]
    fn q_2326_an_unnamed_pair_with_an_ogg_takes_the_ogg() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::create_dir(root.join("data")).unwrap();
        fs::create_dir(root.join("snd")).unwrap();
        fs::write(root.join(SOUND_TABLE), table_bytes(&[(1, "snd/other.wav", 0)])).unwrap();
        for (name, bytes) in [
            ("snd/intro.mp3", MPEG2),
            ("snd/intro.ogg", VORBIS),
            ("snd/old.mp3", MPEG2),
            ("snd/old.wav", PCM8),
            ("snd/other.wav", PCM8),
        ] {
            fs::write(root.join(name), bytes).unwrap();
        }
        let index = ClientIndex::build(root).unwrap();
        assert_eq!(index.superseded(), &BTreeSet::from(["snd/intro.mp3".to_owned()]));
    }

    // CONV-020 (Q-1212): a WAV and an MP3 of one stem give one asset ID, so both fail, each naming the other.
    #[test]
    fn conv_020_wav_and_mp3_of_one_stem_fail_naming_both() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::create_dir(root.join("data")).unwrap();
        fs::create_dir(root.join("snd")).unwrap();
        fs::write(
            root.join(SOUND_TABLE),
            table_bytes(&[
                (1, "snd/pair.wav", 1),
                (2, "snd/pair.mp3", 1),
                (3, "snd/tone.wav", 1),
            ]),
        )
        .unwrap();
        fs::write(root.join("snd/pair.wav"), MPEG2).unwrap();
        fs::write(root.join("snd/Pair.MP3"), PCM8).unwrap();
        fs::write(root.join("snd/tone.wav"), MPEG2).unwrap();
        let index = ClientIndex::build(root).unwrap();
        let mut registry = Registry::default();
        register_audio(&mut registry).unwrap();
        let options = RunOptions {
            only: BTreeSet::from([SoundTableFormat::KIND.to_owned()]),
            ..RunOptions::default()
        };
        let (package, report) = pipeline::run(&index, &registry, None, options, None).unwrap();
        let errors: Vec<_> = report
            .errors
            .iter()
            .map(|error| (error.file.as_str(), error.reason.as_str()))
            .collect();
        assert_eq!(
            errors,
            [
                (
                    "snd/pair.mp3",
                    "CONV-020: snd/pair.mp3 and snd/pair.wav give one asset ID"
                ),
                (
                    "snd/pair.wav",
                    "CONV-020: snd/pair.wav and snd/pair.mp3 give one asset ID"
                ),
            ]
        );
        assert!(package.asset(&"snd/pair.wav".parse().unwrap()).is_none());
        assert!(package.asset(&"snd/tone.wav".parse().unwrap()).is_some());
    }

    // CONV-063: when the sound table names only one file of the pair, that file converts and the other is unused.
    #[test]
    fn conv_063_the_pair_file_the_sound_table_names_wins() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::create_dir(root.join("data")).unwrap();
        fs::create_dir(root.join("snd")).unwrap();
        fs::write(
            root.join(SOUND_TABLE),
            table_bytes(&[(1, "Snd\\Pair.mp3", 1), (3, "snd/tone.wav", 1)]),
        )
        .unwrap();
        fs::write(root.join("snd/pair.wav"), PCM8).unwrap();
        fs::write(root.join("snd/Pair.MP3"), MPEG1).unwrap();
        fs::write(root.join("snd/tone.wav"), PCM16).unwrap();
        let index = ClientIndex::build(root).unwrap();
        assert_eq!(index.superseded(), &BTreeSet::from(["snd/pair.wav".to_owned()]));
        let mut registry = Registry::default();
        register_audio(&mut registry).unwrap();
        for all in [false, true] {
            let options = RunOptions {
                all,
                only: BTreeSet::from([SoundTableFormat::KIND.to_owned()]),
                ..RunOptions::default()
            };
            let (package, report) = pipeline::run(&index, &registry, None, options, None).unwrap();
            assert!(report.errors.is_empty(), "{:?}", report.errors);
            assert!(package.asset(&"snd/pair.wav".parse().unwrap()).is_some());
            assert!(report.unused_files.contains("snd/pair.wav"), "all = {all}");
            assert!(!report.unused_files.contains("snd/pair.mp3"), "all = {all}");
        }
    }

    #[test]
    fn t_kop_02_map_161_effect_references_resolve_to_silent_sound_rows() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::create_dir(root.join("data")).unwrap();
        fs::write(root.join(SOUND_TABLE), table_bytes(&[(12, "snd/absent.wav", 1)])).unwrap();
        let mut effects: Vec<_> = [5_u32, 6, 7, 7, 5, 2, 3]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        for (id, sound) in [(1_u32, 12_i32), (2, 36), (3, 0)] {
            effects.extend(id.to_le_bytes());
            effects.extend([0; 8]);
            effects.extend(sound.to_le_bytes());
            effects.push(0);
        }
        encrypt(&mut effects);
        fs::write(root.join(crate::effects_table::STOCK), effects).unwrap();

        let index = ClientIndex::build(root).unwrap();
        let mut registry = Registry::default();
        register_audio(&mut registry).unwrap();
        crate::effect::register(&mut registry).unwrap();
        let (package, report) = pipeline::run(&index, &registry, None, RunOptions::default(), None).unwrap();
        assert!(report.errors.is_empty());
        assert_eq!(report.effects.unwrap().null_sounds, 2);
        let source = package.asset(&"tables/effects.toml".parse().unwrap()).unwrap();
        let source: toml::Value = toml::from_str(std::str::from_utf8(&source.bytes).unwrap()).unwrap();
        let rows = source["row"].as_array().unwrap();
        assert_eq!(rows[0]["sound"].as_integer(), Some(12));
        assert!(!rows[1].as_table().unwrap().contains_key("sound"));
        assert!(!rows[2].as_table().unwrap().contains_key("sound"));
    }

    #[test]
    fn conv_002_inspects_audio_and_sound_table() {
        let directory = tempfile::tempdir().unwrap();
        let registry = Registry::default();

        // The two sound files deliberately have each other's filename extension.
        for (name, bytes, expected) in [
            ("Synthetic.MP3", PCM8, "wav"),
            ("Synthetic.WAV", MPEG2, "mp3"),
            ("Sound.TBL", TABLE, "sound-table"),
        ] {
            let path = directory.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            let mut output = Vec::new();
            let mut errors = Vec::new();
            let exit = super::super::run(
                &registry,
                ["cs-convert".as_ref(), "inspect".as_ref(), path.as_os_str()],
                &mut output,
                &mut errors,
            );
            assert_eq!(exit, 0, "{}", String::from_utf8_lossy(&errors));
            let value: Value = serde_json::from_slice(&output).unwrap();
            assert_eq!(value["format"], expected);
            match expected {
                "wav" => assert_eq!(value["frames"], 3),
                "mp3" => {
                    assert_eq!(value["mpeg_version"], "MPEG-2");
                    assert_eq!(value["id3v2_tags"], 1);
                    assert_eq!(value["has_id3v1"], true);
                }
                _ => {
                    assert_eq!(value["rows"].as_array().unwrap().len(), 2);
                    assert_eq!(value["rows"][0]["id"], 37);
                    assert_eq!(value["rows"][1]["id"], 91);
                    assert_eq!(value["duplicate_rows"], 1);
                    assert_eq!(value["trailing_bytes"], 2);
                }
            }
        }
    }

    #[test]
    fn arch_121_audio_readers_decode_samples_and_reject_truncation() {
        use ko_formats::audio::Mp3;

        let wav = Wav::from_slice(PCM8).unwrap();
        assert_eq!(wav.samples_i16().collect::<Vec<_>>(), [-32768, 0, 32512]);
        let wav = Wav::from_slice(PCM16).unwrap();
        assert_eq!(wav.samples_i16().collect::<Vec<_>>(), [-32768, 32767, -1, 1]);
        for n in 0..PCM8.len() {
            assert!(Wav::from_slice(&PCM8[..n]).is_err());
        }

        let mp3 = Mp3::from_slice(MPEG1).unwrap();
        assert_eq!(mp3.version, V1);
        assert_eq!(
            (mp3.sample_rate, mp3.channels(), mp3.min_bitrate_kbps),
            (44_100, 2, 96)
        );
        assert!(mp3.samples.iter().any(|sample| sample.abs() > 0.01));
        let truncated = Mp3::from_slice(&MPEG1[..MPEG1.len() - 1]).unwrap();
        assert!(truncated.incomplete_frame_bytes > 0);
        assert!(truncated.frame_count() < mp3.frame_count());
        assert!(Mp3::from_slice(&MPEG1[..20]).is_err());
        assert!(Mp3::from_slice(&MPEG2[..12]).is_err());
        assert!(SoundTable::from_slice(&TABLE[..TABLE.len() - 3]).is_err());
    }

    #[test]
    fn t_conv_02_audio_report_tracks_failures_and_known_defects() {
        use crate::report::{ErrorStage, MissingReason};

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::create_dir(root.join("data")).unwrap();
        fs::create_dir(root.join("snd")).unwrap();
        let mut table = table_bytes(&[(91, "snd/synthetictone.wav", 1), (91, "snd/duplicate.wav", 2)]);
        table.push(0);
        fs::write(root.join(SOUND_TABLE), table).unwrap();
        fs::write(root.join("snd/synthetictone.wav"), b"RIFF").unwrap();
        fs::write(root.join("snd/unreferenced.mp3"), PCM8).unwrap();
        let index = ClientIndex::build(root).unwrap();
        let mut registry = Registry::default();
        register_audio(&mut registry).unwrap();

        for strict in [false, true] {
            let options = RunOptions {
                all: true,
                strict,
                ..RunOptions::default()
            };
            let (_, report) = pipeline::run(&index, &registry, None, options, None).unwrap();
            assert_eq!(report.stopped_early, strict);
            let audio = &report.kinds[SoundFileFormat::KIND];
            assert_eq!(
                (audio.found, audio.failed, audio.skipped),
                (2, 1, usize::from(strict))
            );
            assert_eq!(report.errors.len(), 1);
            assert!(report.errors.iter().all(|error| error.stage == ErrorStage::Read));
            assert!(report.missing_references.iter().any(|entry| {
                entry.reason == MissingReason::FailedToRead && entry.file.as_deref() == Some(SOUND_TABLE)
            }));
            if !strict {
                assert_eq!(report.warnings.len(), 3);
                assert_eq!(report.sound.unwrap().null_assets, 1);
            }
        }
    }

    #[test]
    fn t_conv_02_51g_stock_audio_counts() {
        let Some(client) = env::var_os("CS_KO_CLIENT_DIR") else {
            println!("SKIPPED T-CONV-02 51g stock audio (CS_KO_CLIENT_DIR unset)");
            return;
        };
        let index =
            ClientIndex::build(Path::new(&client)).unwrap_or_else(|_| panic!("could not index stock client"));
        let table = index
            .open(SOUND_TABLE)
            .and_then(SoundTable::read)
            .unwrap_or_else(|_| panic!("could not read sound table"));
        let mut wav_formats = BTreeMap::new();
        let mut mp3_formats = BTreeMap::new();
        let mut file_counts = BTreeMap::new();
        let mut read_errors = 0;
        let mut mismatched_extensions = 0;
        let mut id3v1 = 0;
        let mut id3v2 = 0;
        let mut incomplete_frames = 0;
        let mut sound_files = BTreeSet::new();
        for file in index.files().filter(|file| file.class() == FileClass::Data) {
            let key = file.key();
            let Some(suffix @ ("wav" | "mp3")) = extension(key) else {
                continue;
            };
            if !key.starts_with("snd/") {
                continue;
            }
            sound_files.insert(key);
            *file_counts.entry(suffix).or_insert(0) += 1;
            let Ok(bytes) = index.open(key).and_then(read_sound_bytes) else {
                read_errors += 1;
                continue;
            };
            match Sound::from_slice(&bytes) {
                Ok(Sound::Wav(wav)) => {
                    *wav_formats
                        .entry((wav.channels(), wav.sample_rate(), wav.bits_per_sample()))
                        .or_insert(0) += 1;
                    mismatched_extensions += usize::from(suffix != "wav");
                }
                Ok(Sound::Mp3(mp3)) => {
                    *mp3_formats
                        .entry((
                            mp3.version,
                            mp3.channels(),
                            mp3.sample_rate,
                            mp3.min_bitrate_kbps,
                            mp3.max_bitrate_kbps,
                        ))
                        .or_insert(0) += 1;
                    mismatched_extensions += usize::from(suffix != "mp3");
                    id3v1 += usize::from(mp3.has_id3v1);
                    id3v2 += mp3.id3v2_tags;
                    incomplete_frames += usize::from(mp3.incomplete_frame_bytes != 0);
                }
                // Q-2326: Ogg Vorbis is a later client's; the stock tree has none.
                Ok(Sound::Vorbis(_)) => mismatched_extensions += 1,
                Err(_) => read_errors += 1,
            }
        }

        let referenced: Vec<_> = table
            .rows
            .values()
            .filter_map(|row| index.lookup(&row.path))
            .filter(|file| sound_files.contains(file.key()))
            .map(|file| file.key())
            .collect();
        let unique_references: BTreeSet<_> = referenced.iter().copied().collect();
        let unnamed = sound_files.difference(&unique_references).count();
        let rows = table.rows.len() + table.duplicate_rows;
        let absent = table.rows.len() - referenced.len();
        println!("T-CONV-02 51g WAV formats (channels, Hz, bits) {wav_formats:?}");
        println!("T-CONV-02 51g MP3 formats (version, channels, Hz, min and max kbps) {mp3_formats:?}");
        println!(
            "T-CONV-02 51g WAV {}, MP3 {}, read errors {read_errors}, \
             extension mismatches {mismatched_extensions}, ID3v1 {id3v1}, ID3v2 {id3v2}, \
             incomplete final MP3 frames {incomplete_frames}, table rows {rows}, \
             found {}, absent {absent}, unnamed {unnamed}, duplicate rows {}, trailing bytes {}",
            file_counts.get("wav").copied().unwrap_or_default(),
            file_counts.get("mp3").copied().unwrap_or_default(),
            referenced.len(),
            table.duplicate_rows,
            table.trailing_bytes,
        );
        assert_eq!(file_counts, BTreeMap::from([("mp3", 11), ("wav", 307)]));
        assert_eq!(read_errors, 0);
        assert_eq!(mismatched_extensions, 0);
        assert_eq!(
            wav_formats,
            BTreeMap::from([
                ((1, 22_050, 16), 176),
                ((1, 22_050, 8), 105),
                ((1, 44_100, 8), 10),
                ((2, 22_050, 16), 7),
                ((1, 44_100, 16), 6),
                ((2, 44_100, 16), 3),
            ])
        );
        assert_eq!(
            mp3_formats,
            BTreeMap::from([((V1, 2, 44_100, 128, 128), 6), ((V2, 1, 22_050, 128, 128), 5),])
        );
        assert_eq!((id3v1, id3v2), (1, 1));
        assert_eq!((rows, referenced.len(), absent, unnamed), (577, 302, 275, 42));
        assert_eq!((table.duplicate_rows, table.trailing_bytes), (0, 0));

        let mut registry = Registry::default();
        register_audio(&mut registry).unwrap();
        let options = RunOptions {
            all: true,
            ..RunOptions::default()
        };
        let (_, report) = pipeline::run(&index, &registry, None, options, None)
            .unwrap_or_else(|_| panic!("could not report stock audio"));
        assert_eq!(report.errors.len(), 0);
        let audio = &report.kinds[SoundFileFormat::KIND];
        assert_eq!((audio.found, audio.converted, audio.skipped), (318, 318, 0));
        assert_eq!(report.kinds[SoundTableFormat::KIND].converted, 1);
        let counts = report.sound.unwrap();
        assert_eq!(
            (counts.rows, counts.missing_files, counts.null_assets),
            (577, 275, 275)
        );
        let absent_paths: BTreeSet<_> = table
            .rows
            .values()
            .filter(|row| !row.path.is_empty() && index.lookup(&row.path).is_none())
            .map(|row| row.path.as_str())
            .collect();
        assert_eq!(report.missing_references.len(), absent_paths.len());
        assert_eq!(
            report
                .warnings
                .iter()
                .filter(|warning| warning.reason == "discarded an incomplete final MP3 frame")
                .count(),
            incomplete_frames
        );
    }
}
