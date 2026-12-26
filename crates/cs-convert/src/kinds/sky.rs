//! Stock sky schedules and the weather shared by their environments (MAP-180 through MAP-185).

use std::f32::consts::PI;

use crate::index::DataFile;

use cs_formats::environment::{
    self, Change, Colour, Environment, Fog, FogMeasure, FogMode, Initial, LightColours, Lightning, Lights,
    PetalDrift, PetalGust, Petals, Preset, Rain, ScheduleTime, Snow, SnowAddress, SunPart, Target, Weather,
    WeatherClouds,
};
use cs_pack_core::{AssetKind, Role};
use ko_formats::zones::{self, PETAL_TEXTURES, SNOW_TEXTURE, Sky, SkyChange, ZonesTable};
use serde_json::{Value, json};

use crate::{
    asset::{Asset, Target as AssetTarget},
    index::{ClientIndex, extension, fold},
    plugin::{ConversionContext, Converted, Format, FormatResult, Parsed},
    texture,
};

pub(crate) const ZONES_TABLE: &str = "data/zones.tbl";
const STARS_MAX: u16 = 200;
/// MAP-180 (Q-2310): the environment a zones row takes when its own sky is absent or refused.
pub(crate) const FALLBACK_ENVIRONMENT: &str = "misc/sky/elmorad.csenv";
/// MAP-182 (Q-2310): the largest sun part size param2 (in thousandths of the viewport) taken as a size.
const SIZE_MAX: u32 = 1000;

/// Discover sky roots independently of whether the zone asset kind is selected.
pub(crate) fn zone_roots(index: &ClientIndex) -> FormatResult<Vec<String>> {
    let table = ZonesTable::from_slice(&zones::read_bytes(index.open(ZONES_TABLE)?)?)?;
    Ok(table
        .rows
        .into_iter()
        .filter(|row| row.full_zone_id != 0)
        .filter_map(|row| {
            let sky = row.sky_file.trim_end_matches(' ');
            (extension(&fold(sky)) == Some("n3sky")).then(|| sky.to_owned())
        })
        .collect())
}

pub struct SkyFormat;

impl Format for SkyFormat {
    type Data = Sky;

    const KIND: &'static str = "n3sky";
    const EXTENSIONS: &'static [&'static str] = &["n3sky"];

    fn roots(&self, _index: &ClientIndex) -> Vec<String> {
        Vec::new()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        let data = Sky::from_slice(&zones::read_bytes(file)?)?;
        let references = data
            .textures()
            .chain([SNOW_TEXTURE])
            .chain(PETAL_TEXTURES)
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
            .collect();
        Ok(Parsed {
            data,
            references,
            known_defects: Vec::new(),
        })
    }

    fn conversion_warnings(&self, _: &str, data: &Sky, context: &ConversionContext<'_>) -> Vec<String> {
        let mut warnings: Vec<String> = sorted_changes(data)
            .into_iter()
            .enumerate()
            .filter(|(_, change)| oversized(change))
            .map(|(index, change)| {
                format!(
                    "MAP-182 (Q-2310): change {index} (kind {}) holds {:#010X} in its size: size 0",
                    change.kind, change.param2
                )
            })
            .collect();
        if !PETAL_TEXTURES
            .into_iter()
            .all(|path| texture::referenced_asset_id(context, path, None).is_ok_and(|id| id.is_some()))
        {
            warnings.push("CONV-062: the petal textures are absent; the weather has no petals".into());
        }
        warnings
    }

    fn convert(&self, source: &str, data: &Sky, context: &ConversionContext<'_>) -> FormatResult<Converted> {
        let texture_id = |path: &str| -> FormatResult<String> {
            texture::referenced_asset_id(context, path, None)?
                .map(|id| id.to_string())
                .ok_or_else(|| format!("required environment texture {path:?} is unavailable").into())
        };
        let id = AssetTarget::Environment.asset_id(source)?;
        let environment = environment(data, texture_id)?;
        Ok(Converted {
            assets: vec![Asset {
                id,
                kind: AssetKind::Environment,
                role: Role::Both,
                bytes: environment.to_toml()?.into_bytes(),
            }],
            ..Converted::default()
        })
    }

    fn inspect(&self, data: &Sky) -> FormatResult<Value> {
        Ok(json!({
            "sun_texture": data.sun_texture, "glow_texture": data.glow_texture,
            "flare_texture": data.flare_texture, "cloud_textures": data.cloud_textures,
            "moon_texture": data.moon_texture,
            "changes": data.changes.iter().map(|change| json!({
                "label": change.label, "kind": change.kind, "when": change.when,
                "param1": change.param1, "param2": change.param2, "duration": change.duration,
            })).collect::<Vec<_>>(),
        }))
    }
}

/// The environment of one stock sky file (MAP-180 to MAP-185), with its textures named by `texture_id`.
pub(crate) fn environment(
    data: &Sky,
    texture_id: impl Fn(&str) -> FormatResult<String>,
) -> FormatResult<Environment> {
    let sky = environment::Sky {
        sun_disc: texture_id(&data.sun_texture)?,
        sun_glow: texture_id(&data.glow_texture)?,
        sun_flare: texture_id(&data.flare_texture)?,
        moon: texture_id(&data.moon_texture)?,
        moon_grid: [6, 4],
        moon_size: 0.2,
        // MAP-180: the moon sits half a turn from the sun.
        moon_offset: PI,
        moon_phase_per_month: 30,
        sun_offset: 3.0 * PI / 2.0,
        clouds: data
            .cloud_textures
            .iter()
            .map(|path| texture_id(path))
            .collect::<FormatResult<_>>()?,
        cloud_rotation: -1.3 * PI,
        cloud_scroll: [[0.005, 0.015], [0.015, 0.025]],
        cloud_scroll_step: 0.05,
        stars_max: STARS_MAX,
    };
    let changes = sorted_changes(data)
        .into_iter()
        .map(schedule_change)
        .collect::<FormatResult<Vec<_>>>()?;
    let snow_texture = texture_id(SNOW_TEXTURE)?;
    // CONV-062: a client without the petal textures (the 1.298 client) has no petals: the presets show none, and
    // the list the format requires names the snow texture, which no preset then draws with petals.
    let petal_textures = PETAL_TEXTURES
        .into_iter()
        .map(&texture_id)
        .collect::<FormatResult<Vec<_>>>()
        .ok();
    Ok(Environment {
        format: environment::FORMAT_VERSION,
        sky,
        initial: initial(),
        changes,
        lights: Lights {
            sun_base: [-1.0, 0.0, -1.0],
            support_direction: [2.0, -3.0, -2.0],
            camera_offset: [5.0, 3.0, -5.0],
            camera_range: 128.0,
            // Q-253: the stock range-32 light with factor 0.5 becomes range 128 and (1 − 0.5, 0.5/32, 0.5/32²).
            camera_attenuation: [0.5, 0.015625, 0.000_488_281_25],
            ambient: Colour::BLACK,
            lightning: Lightning {
                duration: 2.0,
                split: 1.6,
                gain: [0.4, 0.5, 1.0],
            },
        },
        fog: Fog {
            mode: FogMode::Linear,
            start: 0.1,
            density: 0.0,
            measure: FogMeasure::Range,
        },
        weather: weather(snow_texture, petal_textures),
    })
}

fn initial() -> Initial {
    let sun = |size| SunPart {
        colour: Colour::WHITE,
        size,
    };
    let light = LightColours {
        diffuse: Colour::WHITE,
        ambient: Colour::WHITE,
    };
    Initial {
        sky_colour: Colour([0x08, 0x10, 0x21, 0xff]),
        fog_colour: Colour([0x10, 0x29, 0x42, 0xff]),
        sun_disc: sun(0.1),
        sun_glow: sun(0.25),
        sun_flare: sun(0.13),
        cloud_colour_1: Colour::WHITE,
        cloud_colour_2: Colour::WHITE,
        cloud_textures: [0, 1],
        light_sun: light,
        light_support: light,
        light_camera: light,
        stars: 0,
        moon_phase: 10,
    }
}

fn rgba(argb: u32) -> Colour {
    let [a, r, g, b] = argb.to_be_bytes();
    Colour([r, g, b, a])
}

/// The changes by time, file order kept among equal times (MAP-182).
fn sorted_changes(data: &Sky) -> Vec<&SkyChange> {
    let mut changes: Vec<_> = data.changes.iter().collect();
    changes.sort_by_key(|change| change.when);
    changes
}

/// MAP-182 (Q-2310): a sun part whose size field holds more than the whole viewport, a colour written there by
/// mistake in some later files; the stock client stops drawing such a part.
fn oversized(change: &SkyChange) -> bool {
    matches!(change.kind, 4..=6) && change.param2 > SIZE_MAX
}

fn schedule_change(change: &SkyChange) -> FormatResult<Change> {
    let colour = rgba(change.param1);
    let ambient = rgba(change.param2);
    let size = if oversized(change) {
        0.0
    } else {
        change.param2 as f32 / SIZE_MAX as f32
    };
    let target = match change.kind {
        0 => Target::SkyColour { colour },
        1 => Target::FogColour { colour },
        2 => Target::Stars {
            count: change.param1.min(u32::from(STARS_MAX)) as u16,
        },
        3 => Target::MoonPhase,
        4 => Target::SunDisc { colour, size },
        5 => Target::SunGlow { colour, size },
        6 => Target::SunFlare { colour, size },
        7 => Target::CloudColour1 { colour },
        8 => Target::CloudColour2 { colour },
        9 => Target::CloudTextures {
            textures: [u8::try_from(change.param1)?, u8::try_from(change.param2)?],
        },
        10 => Target::LightSun { colour, ambient },
        11 => Target::LightSupport { colour, ambient },
        12 => Target::LightCamera { colour, ambient },
        kind => return Err(format!("unsupported sky change kind {kind}").into()),
    };
    Ok(Change {
        at: ScheduleTime::Seconds(change.when),
        duration: change.duration,
        label: Some(change.label.clone()),
        target,
    })
}

fn weather(snow_texture: String, petal_textures: Option<Vec<String>>) -> Weather {
    let petals = petal_textures.is_some();
    let petal_textures = petal_textures.unwrap_or_else(|| vec![snow_texture.clone()]);
    Weather {
        box_size: 20.0,
        fade_in: 10.0,
        fade_out: 3.0,
        max_particles: 20_000,
        visibility_min: 0.25,
        visibility_ease: 5.0,
        change_delay: 10.0,
        change_duration: 10.0,
        restore_duration: 10.0,
        // MAP-184 (Q-1308): the seven colour kinds and the three sky lights of 51d §19.2, which the engine's
        // default list holds.
        restore: environment::DEFAULT_RESTORE.to_vec(),
        restore_size: 0.1,
        darken_sky: [0.5, 0.003],
        darken_light: 0.8,
        darken_clouds: [0.75, 0.5],
        rain_colours: [Colour([191, 191, 191, 0]), Colour([191, 191, 191, 128])],
        snow_texture,
        snow_address: SnowAddress::Border,
        snow_border: Colour([255, 0, 0, 255]),
        snow_circle: [1.0, 0.1 * PI],
        petal_textures,
        petal_spin: 0.5 * PI,
        petal_reshape: 0.09,
        petal_drift: PetalDrift {
            interval: [1.0, 2.0],
            step: 0.2,
            steps: 10,
            rise: -0.01,
            rise_steps: 5,
        },
        petal_gust: PetalGust {
            interval: [15.0, 20.0],
            duration: 8.0,
            strength: [2.0, 4.0],
            strength_step: 0.2,
        },
        clouds: [(80.0, [5, 4]), (60.0, [4, 3]), (40.0, [3, 2]), (-1.0, [2, 1])]
            .into_iter()
            .map(|(above, textures)| WeatherClouds { above, textures })
            .collect(),
        presets: presets(petals),
    }
}

fn presets(with_petals: bool) -> Vec<Preset> {
    use environment::Role::{Base, Clear, Wet};
    let rain = Rain {
        density: [0.0, 0.03],
        fall: [10.0, 8.0],
        drift: [0.0, 0.0],
        drift_random: [3.0, 0.0],
        length: [0.4, 0.6],
    };
    let snow = Snow {
        density: [0.0, 0.03],
        fall: [2.0, 2.0],
        drift: [0.0, 3.0],
        drift_random: [3.0, 0.0],
        size: [0.1, 0.1],
    };
    let petals = with_petals.then_some(Petals {
        density: [0.0, 0.009],
        size: [0.2, 0.1],
        fall: [0.8, 0.0],
    });
    [
        (1, Base, 100.0, 0.01, [0.5, 0.5], None, None, None),
        (2, Wet, 70.0, 0.01, [0.25, 0.75], Some(rain), None, None),
        (3, Wet, 70.0, 0.01, [0.25, 0.75], None, Some(snow), None),
        (4, Clear, 70.0, 0.01, [1.0, 0.0], None, None, petals),
        (5, Wet, 70.0, 0.004, [1.0, 0.0], Some(rain), None, petals),
    ]
    .into_iter()
    .map(|(id, role, max, scale, visibility, rain, snow, petals)| Preset {
        id,
        role,
        intensity: [20.0, max],
        scale,
        visibility,
        rain,
        snow,
        petals,
        lightning: None,
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use cs_formats::environment::{
        self, ChangeKind, Colour, FogMeasure, FogMode, Role as WeatherRole, ScheduleTime, SnowAddress, Target,
    };
    use ko_formats::{
        tbl::{Cell, Column},
        zones::{PETAL_TEXTURES, SNOW_TEXTURE, ZONE_COLUMNS},
    };

    use crate::{
        test_support::{Client, convert, tbl, text},
        zone::zone_fixture,
    };

    const SKY: &str = "misc/sky/sample.n3sky";
    const ORPHAN: &str = "misc/sky/orphan.n3sky";
    const TEXTURES: [&str; 10] = [
        "sample/disc.bmp",
        "sample/glow.bmp",
        "sample/flare.bmp",
        "sample/cloud-a.tga",
        "sample/cloud-b.tga",
        "sample/cloud-c.tga",
        "sample/cloud-d.tga",
        "sample/cloud-e.tga",
        "sample/cloud-f.tga",
        "sample/moon.tga",
    ];

    /// A stock zone table whose row 10 names `SKY` (in stock spelling) and whose placeholder row names `ORPHAN`.
    fn zone_table() -> Vec<u8> {
        let rows: Vec<Vec<Cell>> = [
            (0, ORPHAN.to_owned()),
            (10, format!("{} ", SKY.to_uppercase().replace('/', "\\"))),
        ]
        .into_iter()
        .map(|(id, sky)| {
            ZONE_COLUMNS
                .iter()
                .enumerate()
                .map(|(index, column)| match (index, column) {
                    (0, _) => Cell::U32(id),
                    (8, _) => text(&sky),
                    (_, Column::String) => text(""),
                    (_, Column::U32) => Cell::U32(0),
                    (_, Column::I32) => Cell::I32(0),
                    (_, Column::F32) => Cell::F32(0.0),
                    (_, other) => panic!("zone column {other:?}"),
                })
                .collect()
        })
        .collect();
        tbl(&ZONE_COLUMNS, &rows)
    }

    /// A stock `.n3sky` (51d §16): the ten texture names, then the changes (kind, when, param1, param2, duration).
    fn sky() -> Vec<u8> {
        sky_with(|_| {})
    }

    /// [`sky`] with its changes as `edit` leaves them.
    fn sky_with(edit: impl FnOnce(&mut [(u32, u32, u32, u32, f32); 14])) -> Vec<u8> {
        let string = |bytes: &mut Vec<u8>, text: &str| {
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(text.bytes());
        };
        let mut bytes = Vec::new();
        for path in TEXTURES {
            string(&mut bytes, path);
        }
        let mut changes: [(u32, u32, u32, u32, f32); 14] = [
            (3, 70_000, 99, 0, 0.0),
            (0, 1_000, 0x7150_3020, 0, 9.0),
            (1, 1_000, 0xdd10_30f0, 0, 4.0),
            (2, 1_000, u32::MAX, 0, 0.0),
            (4, 1_000, 0xfe60_542a, 212, 4.0),
            (5, 1_000, 0xff74_3220, 330, 5.0),
            (6, 1_000, 0xff23_4567, 123, 6.0),
            (7, 1_000, 0xffd0_e0f0, 0, 8.0),
            (8, 1_000, 0xb0d0_e0f0, 0, 8.0),
            (9, 1_000, 5, 4, 20.0),
            (10, 1_000, 0xff1f_2f3f, 0xff90_a0b0, 6.0),
            (11, 1_000, 0xffaf_9f8f, 0xff60_5040, 6.0),
            (12, 1_000, 0xffee_1110, 0xff22_3344, 6.0),
            (0, 22_000, 0x71a0_9360, 0, 10.0),
        ];
        edit(&mut changes);
        bytes.extend((changes.len() as u32).to_le_bytes());
        for (index, (kind, when, p1, p2, duration)) in changes.into_iter().enumerate() {
            string(&mut bytes, &format!("synthetic {index}"));
            bytes.extend([kind, when, p1, p2].into_iter().flat_map(u32::to_le_bytes));
            bytes.extend(duration.to_le_bytes());
        }
        bytes
    }

    /// MAP-182 (Q-2310): a sun part whose size field holds a colour (a param2 above 1000) gets size 0 and a warning
    /// naming the change; a size of exactly 1000 is the whole viewport and stays.
    #[test]
    fn q_2310_a_colour_in_a_sun_size_gives_size_0() {
        let client = Client::new();
        client.file("data/zones.tbl", zone_table());
        client.file(
            SKY,
            sky_with(|changes| {
                changes[5].3 = 0xFF80_3D46;
                changes[6].3 = 1_000;
            }),
        );
        for (index, path) in TEXTURES.into_iter().enumerate() {
            client.file(
                path,
                if index < 3 {
                    zone_fixture::bmp()
                } else {
                    zone_fixture::tga()
                },
            );
        }
        client.file(SNOW_TEXTURE, zone_fixture::tga());
        let (package, report) = convert(&client);
        let id = "misc/sky/sample.csenv";
        let bytes = &package
            .asset(&id.parse().unwrap())
            .unwrap_or_else(|| panic!("{:?}", report.errors))
            .bytes;
        let env = environment::parse(id, bytes, environment::DEFAULT_DAY_LENGTH).unwrap();
        assert_eq!(
            env.changes[4].target,
            Target::SunGlow {
                colour: Colour([0x74, 0x32, 0x20, 0xff]),
                size: 0.0
            }
        );
        assert_eq!(
            env.changes[5].target,
            Target::SunFlare {
                colour: Colour([0x23, 0x45, 0x67, 0xff]),
                size: 1.0
            }
        );
        let warnings: Vec<_> = report
            .warnings
            .iter()
            .filter(|warning| warning.file == SKY && warning.reason.starts_with("MAP-182"))
            .map(|warning| warning.reason.as_str())
            .collect();
        assert_eq!(
            warnings,
            ["MAP-182 (Q-2310): change 4 (kind 5) holds 0xFF803D46 in its size: size 0"]
        );
    }

    /// MAP-180 to MAP-185: a synthetic zone table and `.n3sky` through the stock readers and a whole conversion run
    /// in process; the written environment read back by the pinned parser.
    #[test]
    fn map_180_to_185_synthetic_environment_and_weather() {
        let client = Client::new();
        client.file("data/zones.tbl", zone_table());
        client.file(SKY, sky());
        client.file(ORPHAN, b"malformed unreferenced sky");
        for (index, path) in TEXTURES.into_iter().enumerate() {
            client.file(
                path,
                if index < 3 {
                    zone_fixture::bmp()
                } else {
                    zone_fixture::tga()
                },
            );
        }
        client.file(SNOW_TEXTURE, zone_fixture::tga());
        for path in PETAL_TEXTURES {
            client.file(path, zone_fixture::dxt());
        }
        let (package, report) = convert(&client);

        // MAP-180: only the sky a converted row names becomes an environment.
        let counts = &report.kinds["n3sky"];
        assert_eq!((counts.found, counts.converted, counts.skipped), (2, 1, 1));
        assert!(report.unused_files.contains(ORPHAN));
        let id = "misc/sky/sample.csenv";
        let bytes = &package.asset(&id.parse().unwrap()).unwrap().bytes;
        let env = environment::parse(id, bytes, environment::DEFAULT_DAY_LENGTH).unwrap();
        let sky = &env.sky;
        assert_eq!(
            [&sky.sun_disc, &sky.sun_glow, &sky.sun_flare, &sky.moon].map(String::as_str),
            [
                "sample/disc.ktx2",
                "sample/glow.ktx2",
                "sample/flare.ktx2",
                "sample/moon.ktx2"
            ]
        );
        assert_eq!(
            sky.clouds,
            ["a", "b", "c", "d", "e", "f"].map(|n| format!("sample/cloud-{n}.ktx2"))
        );
        assert_eq!(sky.moon_grid, [6, 4]);
        assert_eq!(sky.moon_size, 0.2);
        assert_eq!(sky.moon_offset, std::f32::consts::PI);
        assert_eq!(sky.sun_offset, 1.5 * std::f32::consts::PI);
        assert_eq!(sky.moon_phase_per_month, 30);
        assert_eq!(sky.cloud_rotation, -1.3 * std::f32::consts::PI);
        assert_eq!(sky.cloud_scroll, [[0.005, 0.015], [0.015, 0.025]]);
        assert_eq!(sky.cloud_scroll_step, 0.05);
        assert_eq!(sky.stars_max, 200);

        // MAP-181: the stock interpolators' start.
        let initial = &env.initial;
        assert_eq!(initial.sky_colour, Colour([0x08, 0x10, 0x21, 0xff]));
        assert_eq!(initial.fog_colour, Colour([0x10, 0x29, 0x42, 0xff]));
        assert_eq!(
            [initial.sun_disc, initial.sun_glow, initial.sun_flare].map(|part| (part.colour, part.size)),
            [(Colour::WHITE, 0.1), (Colour::WHITE, 0.25), (Colour::WHITE, 0.13)]
        );
        assert_eq!(
            [initial.cloud_colour_1, initial.cloud_colour_2],
            [Colour::WHITE; 2]
        );
        assert_eq!(initial.cloud_textures, [0, 1]);
        for light in [initial.light_sun, initial.light_support, initial.light_camera] {
            assert_eq!(light.diffuse, Colour::WHITE);
        }
        assert_eq!((initial.stars, initial.moon_phase), (0, 10));

        // MAP-182: kinds, parameters and `#RRGGBBAA` colours, sorted by time with file order kept.
        assert_eq!(env.changes.len(), 14);
        for (change, index) in env.changes.iter().zip((1..14).chain([0])) {
            assert_eq!(
                change.label.as_deref(),
                Some(format!("synthetic {index}").as_str())
            );
        }
        assert_eq!(env.changes[0].at, ScheduleTime::Seconds(1_000));
        assert_eq!(env.changes[0].duration, 9.0);
        assert_eq!(
            env.changes[0].target,
            Target::SkyColour {
                colour: Colour([0x50, 0x30, 0x20, 0x71])
            }
        );
        assert_eq!(env.changes[2].target, Target::Stars { count: 200 });
        assert_eq!(
            env.changes[3].target,
            Target::SunDisc {
                colour: Colour([0x60, 0x54, 0x2a, 0xfe]),
                size: 0.212
            }
        );
        assert_eq!(env.changes[8].target, Target::CloudTextures { textures: [5, 4] });
        assert_eq!(
            env.changes[9].target,
            Target::LightSun {
                colour: Colour([0x1f, 0x2f, 0x3f, 0xff]),
                ambient: Colour([0x90, 0xa0, 0xb0, 0xff]),
            }
        );
        assert_eq!(env.changes[11].target.kind(), ChangeKind::LightCamera);
        assert_eq!(env.changes[12].at, ScheduleTime::Seconds(22_000));
        assert_eq!(env.changes[12].target.kind(), ChangeKind::SkyColour);
        assert_eq!(env.changes[13].target.kind(), ChangeKind::MoonPhase);

        // MAP-183.
        let lights = &env.lights;
        assert_eq!(lights.sun_base, [-1.0, 0.0, -1.0]);
        assert_eq!(lights.support_direction, [2.0, -3.0, -2.0]);
        assert_eq!(lights.camera_offset, [5.0, 3.0, -5.0]);
        assert_eq!(lights.camera_range, 128.0);
        assert_eq!(lights.camera_attenuation, [0.5, 0.015625, 0.000_488_281_25]);
        assert_eq!(lights.ambient, Colour::BLACK);
        assert_eq!(
            (
                lights.lightning.duration,
                lights.lightning.split,
                lights.lightning.gain
            ),
            (2.0, 1.6, [0.4, 0.5, 1.0])
        );
        assert_eq!((env.fog.mode, env.fog.start), (FogMode::Linear, 0.1));
        assert_eq!(env.fog.measure, FogMeasure::Range);

        // MAP-184.
        let weather = &env.weather;
        assert_eq!(weather.box_size, 20.0);
        assert_eq!((weather.fade_in, weather.fade_out), (10.0, 3.0));
        assert_eq!((weather.visibility_min, weather.visibility_ease), (0.25, 5.0));
        assert_eq!(weather.change_delay, 10.0);
        assert_eq!((weather.change_duration, weather.restore_duration), (10.0, 10.0));
        assert_eq!(weather.restore, environment::DEFAULT_RESTORE);
        assert_eq!(weather.restore_size, 0.1);
        assert_eq!(weather.darken_sky, [0.5, 0.003]);
        assert_eq!(weather.darken_light, 0.8);
        assert_eq!(weather.darken_clouds, [0.75, 0.5]);
        assert_eq!(
            weather.rain_colours,
            [Colour([0xbf, 0xbf, 0xbf, 0]), Colour([0xbf, 0xbf, 0xbf, 0x80])]
        );
        assert_eq!(weather.snow_texture, "misc/snow.ktx2");
        assert_eq!(weather.snow_address, SnowAddress::Border);
        assert_eq!(weather.snow_border, Colour([0xff, 0, 0, 0xff]));
        assert_eq!(weather.snow_circle, [1.0, 0.1 * std::f32::consts::PI]);
        assert_eq!(
            weather.petal_textures,
            (1..=3)
                .map(|n| format!("misc/fx_but_flower_0{n}_0000.ktx2"))
                .collect::<Vec<_>>()
        );
        assert_eq!(weather.petal_spin, 0.5 * std::f32::consts::PI);
        assert_eq!(weather.petal_reshape, 0.09);
        assert_eq!(
            weather.clouds.iter().map(|cloud| cloud.above).collect::<Vec<_>>(),
            [80.0, 60.0, 40.0, -1.0]
        );
        assert!(
            report
                .deviations
                .iter()
                .any(|note| { note.requirement == "MAP-184" && note.files.iter().eq([SNOW_TEXTURE]) })
        );

        // MAP-185: the stock weather kinds as presets.
        let [base, rain, snow, petals, wet_petals] = weather.presets.as_slice() else {
            panic!("five presets")
        };
        assert_eq!(
            weather.presets.iter().map(|preset| preset.id).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5]
        );
        assert_eq!(
            weather
                .presets
                .iter()
                .map(|preset| preset.role)
                .collect::<Vec<_>>(),
            [
                WeatherRole::Base,
                WeatherRole::Wet,
                WeatherRole::Wet,
                WeatherRole::Clear,
                WeatherRole::Wet
            ]
        );
        assert_eq!(base.intensity, [20.0, 100.0]);
        assert_eq!(rain.intensity, [20.0, 70.0]);
        assert_eq!(base.visibility, [0.5, 0.5]);
        assert_eq!(rain.visibility, [0.25, 0.75]);
        assert_eq!(petals.visibility, [1.0, 0.0]);
        assert!(base.rain.is_none() && base.snow.is_none() && base.petals.is_none());
        let rain_system = rain.rain.unwrap();
        assert_eq!(
            (rain_system.density, rain_system.fall),
            ([0.0, 0.03], [10.0, 8.0])
        );
        assert_eq!(rain_system.length, [0.4, 0.6]);
        let snow_system = snow.snow.unwrap();
        assert_eq!((snow_system.fall, snow_system.drift), ([2.0, 2.0], [0.0, 3.0]));
        assert_eq!(petals.petals.unwrap().density, [0.0, 0.009]);
        assert_eq!(wet_petals.petals, petals.petals);
        assert_eq!(wet_petals.rain, rain.rain);
        assert_eq!((base.scale, wet_petals.scale), (0.01, 0.004));
    }
}
