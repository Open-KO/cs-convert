//! Compare the converted environment as evaluated by the pinned engine with 51d §16.

use cs_formats::environment::{self, Colour, Environment as Asset};
use cs_world::environment::{
    Camera, Date, Environment, Frame, PresentationRandom, ServerTime, Settings, WeatherState, ZoneHolds,
};
use ko_eval::zone_sky::{self, Argb, SkyCycle};
use ko_formats::zones::{Sky, read_bytes};

use serde::Serialize;

use super::{Package, Verification};
use crate::{asset::Target, index::ClientIndex};

/// MAP-105: the schedule runs at 30 frames per second; at the reference clock's ×10 a game minute is 180 frames.
const FRAMES_PER_SECOND: f64 = 30.0;
const FRAMES_PER_MINUTE: u32 = 180;
const DAY_MINUTES: u32 = 1_440;
const SET_TIME_SAMPLES: &str = "MAP-105 set-time samples";
const RUN_SAMPLES: &str = "51d §16 sky samples";

pub(super) fn check(
    index: &ClientIndex,
    package: &Package,
    source: &str,
    settings: Settings,
    result: &mut Verification,
) -> Result<(), &'static str> {
    let file = index.open(source).map_err(|_| "51d stock sky unreadable")?;
    let bytes = read_bytes(file).map_err(|_| "51d stock sky unreadable")?;
    let stock = Sky::from_slice(&bytes).map_err(|_| "51d stock sky invalid")?;
    let id = super::target_id(Target::Environment, source)?;
    let asset = environment::parse(id.as_str(), &package.read(&id)?, settings.clock.day_length)
        .map_err(|_| "MAP-180 converted environment invalid")?;
    check_set_time(&stock, (id.as_str(), asset.clone()), settings, result)?;
    check_run(&stock, (id.as_str(), asset), settings, DAY_MINUTES, result)?;
    result.count("MAP-182 environment schedules", 1);
    Ok(())
}

/// One value of one failed sample: the environment asset, the game minute and (for a run) the frame, the
/// value by name, index (sun part, cloud layer or light) and channel (r, g, b, a or x, y, z as 0 to 3), and
/// the reference and engine numbers.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct Detail {
    asset: String,
    minute: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    frame: Option<u32>,
    value: &'static str,
    index: u8,
    channel: u8,
    expected: f64,
    actual: f64,
}

/// Record every differing value of the failed sample under the failure of the first one.
fn fail(
    differences: Vec<Difference>,
    differs: &Differs,
    (asset, minute, frame): (&str, u32, Option<u32>),
    result: &mut Verification,
) -> Result<(), &'static str> {
    let Some(first) = differences.first() else {
        return Ok(());
    };
    let key = differs[first.group];
    result.detail(
        key,
        differences.into_iter().map(|difference| Detail {
            asset: asset.to_owned(),
            minute,
            frame,
            value: difference.value,
            index: difference.index,
            channel: difference.channel,
            expected: difference.expected,
            actual: difference.actual,
        }),
    );
    Err(key)
}

/// The reference evaluator and the engine, both set (51d §16.3, ENV-033) to 00:00 on the year's last day,
/// so that a run reaches the calendar rollover at the next midnight.
fn start(
    stock: &Sky,
    asset: Asset,
    settings: Settings,
) -> Result<(SkyCycle, Environment, PresentationRandom), &'static str> {
    let changes = stock
        .changes
        .iter()
        .map(|change| zone_sky::Change {
            kind: change.kind,
            when: change.when,
            param1: change.param1,
            param2: change.param2,
            duration: f64::from(change.duration),
        })
        .collect();
    let mut expected = SkyCycle::new(changes, None);
    if !expected.set_time(START, 0.0) {
        return Err("51d sky clock initialization failed");
    }
    let mut random = PresentationRandom::new(0);
    let actual = Environment::load(
        asset,
        settings,
        0.0,
        ZoneHolds::default(),
        Some(ServerTime {
            game_time: 0.0,
            date: Date {
                year: START.year as u64,
                month: u16::from(START.month),
                day: u16::from(START.day),
            },
            weather: WeatherState {
                preset: 1,
                intensity: 20.0,
            },
        }),
        Camera::default(),
        &mut random,
    )
    .map_err(|_| "MAP-180 environment initialization failed")?;
    Ok((expected, actual, random))
}

const START: zone_sky::Date = zone_sky::Date {
    year: 2,
    month: 12,
    day: 30,
};

/// MAP-105: the values right after setting the time (ENV-033, 51d §16.3) to each game minute of the day.
fn check_set_time(
    stock: &Sky,
    (id, asset): (&str, Asset),
    settings: Settings,
    result: &mut Verification,
) -> Result<(), &'static str> {
    let (mut expected, mut actual, _) = start(stock, asset, settings)?;
    for minute in 0..DAY_MINUTES {
        let time = f64::from(minute * 60);
        if !expected.set_time(START, time) || actual.set_time(time).is_err() {
            return Err("MAP-105 setting the time failed");
        }
        compare_clocks(&expected, &actual)?;
        let differences = compare(&expected, &actual.frame(512.0));
        fail(differences, &SET_TIME_DIFFERS, (id, minute, None), result)?;
        result.count(SET_TIME_SAMPLES, 1);
    }
    Ok(())
}

/// MAP-105: the values at each game minute of a run of `minutes` game minutes from 00:00 at 30 frames per
/// second. Both clocks read the same frame times (51d §16.1), so the interpolators' strict 0.1 s threshold
/// (51d §16.5) falls on the same frames.
fn check_run(
    stock: &Sky,
    (id, asset): (&str, Asset),
    settings: Settings,
    minutes: u32,
    result: &mut Verification,
) -> Result<(), &'static str> {
    let (mut expected, mut actual, mut random) = start(stock, asset, settings)?;
    for frame in 0..=minutes * FRAMES_PER_MINUTE {
        if frame > 0 {
            let now = f64::from(frame) / FRAMES_PER_SECOND;
            if !expected.advance_to(now, 1) {
                return Err("51d sky clock advance failed");
            }
            actual
                .advance(now, Camera::default(), &mut random)
                .map_err(|_| "MAP-180 environment advance failed")?;
        }
        if frame % FRAMES_PER_MINUTE == 0 {
            compare_clocks(&expected, &actual)?;
            let differences = compare(&expected, &actual.frame(512.0));
            let at = (id, frame / FRAMES_PER_MINUTE, Some(frame));
            fail(differences, &RUN_DIFFERS, at, result)?;
            result.count(RUN_SAMPLES, 1);
        }
    }
    Ok(())
}

fn compare_clocks(expected: &SkyCycle, actual: &Environment) -> Result<(), &'static str> {
    let stock_date = expected.clock().date();
    let date = actual.clock().date();
    if actual.clock().time() != expected.clock().seconds()
        || date.year != stock_date.year as u64
        || date.month != u16::from(stock_date.month)
        || date.day != u16::from(stock_date.day)
    {
        return Err("51d §16 clock or date differs");
    }
    Ok(())
}

fn rgba(Argb(argb): Argb) -> [u8; 4] {
    let [a, r, g, b] = argb.to_be_bytes();
    [r, g, b, a]
}

/// The failures of `compare`, by value: sky or fog, celestial, stars, sun parts, clouds, lights.
type Differs = [&'static str; 6];

const RUN_DIFFERS: Differs = [
    "51d §16 sky or fog colour differs",
    "51d §16 sun direction or moon phase/direction differs",
    "51d §16 star count differs",
    "51d §16 sun colour or size differs",
    "51d §16 cloud colour or texture differs",
    "51d §16 light diffuse or ambient differs",
];
const SET_TIME_DIFFERS: Differs = [
    "MAP-105 sky or fog colour differs after setting the time",
    "MAP-105 sun direction or moon phase/direction differs after setting the time",
    "MAP-105 star count differs after setting the time",
    "MAP-105 sun colour or size differs after setting the time",
    "MAP-105 cloud colour or texture differs after setting the time",
    "MAP-105 light diffuse or ambient differs after setting the time",
];

/// One differing value: its failure (an index into `Differs`), name, index, channel and both numbers.
struct Difference {
    group: usize,
    value: &'static str,
    index: u8,
    channel: u8,
    expected: f64,
    actual: f64,
}

struct Differences(Vec<Difference>);

impl Differences {
    fn push(
        &mut self,
        (group, value, index, channel): (usize, &'static str, usize, usize),
        numbers: [f64; 2],
    ) {
        let [expected, actual] = numbers;
        self.0.push(Difference {
            group,
            value,
            index: index as u8,
            channel: channel as u8,
            expected,
            actual,
        });
    }

    /// MAP-105: colours are equal exactly, channel by channel (r, g, b, a).
    fn colour(
        &mut self,
        (group, value, index): (usize, &'static str, usize),
        expected: Argb,
        actual: Colour,
    ) {
        for (channel, (a, b)) in rgba(expected).into_iter().zip(actual.0).enumerate() {
            if a != b {
                self.push((group, value, index, channel), [a, b].map(f64::from));
            }
        }
    }

    /// MAP-105: a light colour reaches the frame as channel ÷ 255 in `f32`; it must name the reference channel.
    fn light(&mut self, (value, index): (&'static str, usize), expected: Argb, actual: [f32; 3]) {
        for (channel, (a, b)) in rgba(expected).into_iter().zip(actual).enumerate() {
            let b = f64::from(b) * 255.0;
            if b.round() != f64::from(a) {
                self.push((5, value, index, channel), [f64::from(a), b]);
            }
        }
    }

    fn direction(&mut self, value: &'static str, angle: f64, actual: [f32; 3]) {
        let expected = [angle.cos(), angle.sin(), 0.0];
        for (channel, (a, b)) in expected.into_iter().zip(actual.map(f64::from)).enumerate() {
            if (a - b).abs() > 1e-6 {
                self.push((1, value, 0, channel), [a, b]);
            }
        }
    }
}

/// Every value of the frame that differs from the reference evaluator's, in the order of `Differs`.
fn compare(expected: &SkyCycle, frame: &Frame<'_>) -> Vec<Difference> {
    let state = &expected.state;
    let mut differences = Differences(Vec::new());
    differences.colour((0, "sky_colour", 0), state.sky.value(), frame.sky_colour);
    differences.colour((0, "fog_colour", 0), state.fog.value(), frame.fog_colour);
    let [sun, moon] = expected.angles();
    differences.direction("sun_direction", sun, frame.sun_direction);
    differences.direction("moon_direction", moon, frame.moon.direction);
    if frame.moon.phase != u64::from(state.moon_phase) {
        let numbers = [f64::from(state.moon_phase), frame.moon.phase as f64];
        differences.push((1, "moon_phase", 0, 0), numbers);
    }
    if state.stars.count().abs_diff(u32::from(frame.star_count)) > 1 {
        let numbers = [f64::from(state.stars.count()), f64::from(frame.star_count)];
        differences.push((2, "star_count", 0, 0), numbers);
    }
    for (i, part) in frame.sun_parts.iter().enumerate() {
        differences.colour((3, "sun_colour", i), state.sun[i].value(), part.colour);
        let sizes = [state.sun_size[i].value(), f64::from(part.size)];
        if (sizes[0] - sizes[1]).abs() > 1e-6 {
            differences.push((3, "sun_size", i, 0), sizes);
        }
    }
    for (i, cloud) in frame.clouds.iter().enumerate() {
        differences.colour((4, "cloud_colour", i), state.clouds[i].value(), cloud.colour);
        let textures = [state.cloud_textures.current()[i], u32::from(cloud.texture)];
        if textures[0] != textures[1] {
            differences.push((4, "cloud_texture", i, 0), textures.map(f64::from));
        }
    }
    for (i, light) in frame.lights.iter().enumerate() {
        differences.light(("light_diffuse", i), state.diffuse[i].value(), light.diffuse);
        differences.light(("light_ambient", i), state.ambient[i].value(), light.ambient);
    }
    differences.0
}

#[cfg(test)]
mod tests {
    use super::*;

    type StockChange = (u32, u32, u32, u32, f32);

    /// Kind, time of day, two parameters and duration (51d §15). Several ramps are in progress at whole game
    /// minutes, and the two sky changes of the second minute overlap.
    const CHANGES: [StockChange; 16] = [
        (3, 70_000, 0, 0, 0.0),
        (0, 590, 0x7150_3020, 0, 9.0),
        (0, 640, 0x71a0_9360, 0, 10.0),
        (1, 595, 0xdd10_30f0, 0, 4.0),
        (2, 600, 150, 0, 20.0),
        (4, 1_000, 0xfe60_542a, 212, 14.0),
        (5, 1_000, 0xff74_3220, 330, 5.0),
        (6, 1_190, 0xff23_4567, 123, 6.0),
        (7, 1_000, 0xffd0_e0f0, 0, 8.0),
        (8, 1_000, 0xb0d0_e0f0, 0, 8.0),
        (9, 1_000, 5, 4, 20.0),
        (10, 1_785, 0xff1f_2f3f, 0xff90_a0b0, 6.0),
        (11, 1_000, 0xffaf_9f8f, 0xff60_5040, 16.0),
        (12, 1_000, 0xffee_1110, 0xff22_3344, 6.0),
        (10, 43_190, 0xff80_8080, 0xff40_4040, 30.0),
        (1, 86_390, 0xff20_2020, 0, 3.0),
    ];

    /// A stock sky file (51d §15) read back by the stock reader.
    fn stock(changes: &[StockChange]) -> Sky {
        fn string(bytes: &mut Vec<u8>, text: &str) {
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(text.bytes());
        }
        let mut bytes = Vec::new();
        for n in 0..10 {
            string(&mut bytes, &format!("Sample\\Picture{n}.dxt"));
        }
        bytes.extend((changes.len() as u32).to_le_bytes());
        for (index, &(kind, when, param1, param2, duration)) in changes.iter().enumerate() {
            string(&mut bytes, &format!("synthetic {index}"));
            bytes.extend(
                [kind, when, param1, param2]
                    .into_iter()
                    .flat_map(u32::to_le_bytes),
            );
            bytes.extend(duration.to_le_bytes());
        }
        Sky::from_slice(&bytes).unwrap()
    }

    /// The converter's environment for `sky`, written and parsed again by the pinned format.
    fn converted(sky: &Sky) -> Asset {
        let texture_id = |path: &str| {
            let stem = path.rsplit_once('.').map_or(path, |(stem, _)| stem);
            Ok(format!("{}.ktx2", stem.replace('\\', "/").to_lowercase()))
        };
        let written = crate::sky::environment(sky, texture_id)
            .unwrap()
            .to_toml()
            .unwrap();
        environment::parse(
            "misc/sky/sample.csenv",
            written.as_bytes(),
            environment::DEFAULT_DAY_LENGTH,
        )
        .unwrap()
    }

    /// The ko1534 clock (MAP-149): `time.scale` 10 over a day of 86,400 game seconds.
    fn settings() -> Settings {
        let mut settings = Settings::default();
        settings.clock.scale = 10.0;
        settings.clock.day_length = 86_400;
        settings
    }

    fn with(index: usize, edit: impl FnOnce(&mut StockChange)) -> Sky {
        let mut changes = CHANGES;
        edit(&mut changes[index]);
        stock(&changes)
    }

    const ID: &str = "misc/sky/sample.csenv";

    #[test]
    fn map_105_set_time_at_every_game_minute_compares_colours_exactly() {
        let sky = stock(&CHANGES);
        let mut result = Verification::default();
        check_set_time(&sky, (ID, converted(&sky)), settings(), &mut result).unwrap();
        assert_eq!(result.counts[SET_TIME_SAMPLES], 1_440);
        assert!(result.details.is_empty());

        // One step of one channel, which the earlier 1 LSB tolerance accepted.
        let fog = with(15, |change| change.2 += 1);
        assert_eq!(
            check_set_time(&sky, (ID, converted(&fog)), settings(), &mut result),
            Err(SET_TIME_DIFFERS[0])
        );
        // The detail names the asset, the game minute, the value and channel (blue) and both numbers.
        assert_eq!(
            result.details[SET_TIME_DIFFERS[0]],
            [Detail {
                asset: ID.into(),
                minute: 1,
                frame: None,
                value: "fog_colour",
                index: 0,
                channel: 2,
                expected: 32.0,
                actual: 33.0,
            }]
        );
        let ambient = with(14, |change| change.3 -= 0x100);
        assert_eq!(
            check_set_time(&sky, (ID, converted(&ambient)), settings(), &mut result),
            Err(SET_TIME_DIFFERS[5])
        );
        // A ramp that differs only while it runs, 11:59:50 to 12:04:50.
        let ramp = with(14, |change| change.4 = 31.0);
        assert_eq!(
            check_set_time(&sky, (ID, converted(&ramp)), settings(), &mut result),
            Err(SET_TIME_DIFFERS[5])
        );
        let lights = &result.details[SET_TIME_DIFFERS[5]];
        assert!(
            lights.iter().all(|detail| detail.value.starts_with("light_")
                && detail.index == 0
                && detail.frame.is_none())
        );
        // The changed ambient is the day's last, so it differs from 00:00; the ramp only from 12:01.
        assert_eq!(
            lights.iter().map(|detail| detail.minute).collect::<Vec<_>>(),
            [0, 721, 721, 721, 721]
        );
    }

    #[test]
    fn map_105_run_at_30_frames_per_second_compares_colours_exactly_each_game_minute() {
        let sky = stock(&CHANGES);
        let mut result = Verification::default();
        check_run(&sky, (ID, converted(&sky)), settings(), 60, &mut result).unwrap();
        assert_eq!(result.counts[RUN_SAMPLES], 61);

        let cloud = with(8, |change| change.2 ^= 1 << 16);
        assert_eq!(
            check_run(&sky, (ID, converted(&cloud)), settings(), 60, &mut result),
            Err(RUN_DIFFERS[4])
        );
        let size = with(5, |change| change.3 += 1);
        assert_eq!(
            check_run(&sky, (ID, converted(&size)), settings(), 60, &mut result),
            Err(RUN_DIFFERS[3])
        );
        // A run's detail carries the frame of the failed game minute. Each changed entry is its kind's last of
        // the day, so the start at 00:00 already differs: red of cloud layer 0, and the disc's size.
        assert_eq!(
            result.details[RUN_DIFFERS[4]],
            [Detail {
                asset: ID.into(),
                minute: 0,
                frame: Some(0),
                value: "cloud_colour",
                index: 0,
                channel: 0,
                expected: 208.0,
                actual: 209.0,
            }]
        );
        let [detail] = result.details[RUN_DIFFERS[3]].as_slice() else {
            panic!("one sun size detail expected");
        };
        assert_eq!(
            (detail.minute, detail.frame, detail.value, detail.index),
            (0, Some(0), "sun_size", 0)
        );
        assert!((detail.actual - detail.expected).abs() > 1e-6);
    }

    #[test]
    fn map_105_details_are_bounded_and_written_to_the_report() {
        let mut result = Verification::default();
        let detail = |minute| Detail {
            asset: ID.into(),
            minute,
            frame: Some(minute * 180),
            value: "sky_colour",
            index: 0,
            channel: 3,
            expected: 113.0,
            actual: 112.0,
        };
        result.detail(RUN_DIFFERS[0], (0..15).map(detail));
        let mut other = Verification::default();
        other.detail(RUN_DIFFERS[0], (15..40).map(detail));
        let merged = result.merge(other);
        assert_eq!(merged.details[RUN_DIFFERS[0]].len(), 20);
        let report = serde_json::to_value(&merged).unwrap();
        assert_eq!(
            report["details"][RUN_DIFFERS[0]][19],
            serde_json::json!({
                "asset": ID, "minute": 19, "frame": 3_420, "value": "sky_colour", "index": 0, "channel": 3,
                "expected": 113.0, "actual": 112.0,
            })
        );
        assert!(
            serde_json::to_value(Verification::default())
                .unwrap()
                .get("details")
                .is_none()
        );
    }
}
