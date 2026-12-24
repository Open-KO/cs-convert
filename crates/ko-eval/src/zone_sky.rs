//! Clock, day-night schedule and interpolation (51d §16).

use std::f64::consts::{FRAC_PI_2, PI, TAU};

const DAY: f64 = 86_400.0;
const SCALE: f64 = 10.0;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Date {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl Date {
    fn days(self, days: u64) -> Self {
        let day = u64::from(self.day) + days;
        let month = u64::from(self.month) + day / 31;
        Self {
            year: self.year.saturating_add((month / 13) as i32),
            month: (month % 13) as u8,
            day: (day % 31) as u8,
        }
    }

    fn moon_phase(self) -> u32 {
        u32::from(self.month) * 30 + u32::from(self.day)
    }

    /// The phase set at the `days`th midnight after `self`: the day is incremented and the
    /// phase taken before the day and month wrap (ENV-002, Q-258), so a month change gives
    /// month × 30 + 31 with the old month.
    fn rollover_phase(self, days: u64) -> u32 {
        self.days(days - 1).moon_phase() + 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    date: Date,
    seconds: f64,
    /// T₀ and t₀ of 51d §16.1, and the real time of the last frame.
    reference_seconds: f64,
    reference_now: f64,
    now: f64,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            date: Date::default(),
            seconds: 36_000.0,
            reference_seconds: 36_000.0,
            reference_now: 0.0,
            now: 0.0,
        }
    }
}

impl Clock {
    pub fn date(&self) -> Date {
        self.date
    }
    pub fn seconds(&self) -> f64 {
        self.seconds
    }

    pub fn set(&mut self, date: Date, seconds: f64) -> bool {
        if date.month > 12 || date.day > 30 || !(0.0..DAY).contains(&seconds) {
            return false;
        }
        self.date = date;
        self.rebase(seconds);
        true
    }

    fn rebase(&mut self, seconds: f64) {
        self.seconds = seconds;
        self.reference_seconds = seconds;
        self.reference_now = self.now;
    }

    /// Advance the reference time, returning the number of midnights crossed.
    pub fn advance(&mut self, elapsed: f64) -> Option<u32> {
        let time = self.seconds + elapsed * SCALE;
        let days = (time / DAY).floor();
        if !elapsed.is_finite() || elapsed < 0.0 || days > f64::from(u32::MAX) {
            return None;
        }
        let days = days as u32;
        self.now += elapsed;
        self.rebase(time.rem_euclid(DAY));
        self.date = self.date.days(u64::from(days));
        Some(days)
    }

    /// Move to the real time `now` (51d §16.1): game time = T₀ + (now − t₀) × 10, with the reference
    /// rebased at midnight. Returns the real seconds since the last frame and the midnights crossed.
    pub fn advance_to(&mut self, now: f64) -> Option<(f64, u32)> {
        let elapsed = now - self.now;
        let time = self.reference_seconds + (now - self.reference_now) * SCALE;
        let days = (time / DAY).floor();
        if !elapsed.is_finite() || elapsed < 0.0 || !(0.0..=f64::from(u32::MAX)).contains(&days) {
            return None;
        }
        let days = days as u32;
        self.now = now;
        self.seconds = time.rem_euclid(DAY);
        if days > 0 {
            self.rebase(self.seconds);
            self.date = self.date.days(u64::from(days));
        }
        Some((elapsed, days))
    }
}

/// Interpolate an ARGB value with a truncating delta per channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Argb(pub u32);

pub trait Interpolated: Copy + PartialEq {
    fn between(previous: Self, target: Self, progress: f64) -> Self;
}

impl Interpolated for f64 {
    fn between(previous: Self, target: Self, progress: f64) -> Self {
        previous + (target - previous) * progress
    }
}

impl Interpolated for Argb {
    fn between(previous: Self, target: Self, progress: f64) -> Self {
        let mut colour = 0;
        for shift in [0, 8, 16, 24] {
            let old = ((previous.0 >> shift) & 255) as i32;
            let new = ((target.0 >> shift) & 255) as i32;
            let channel = (old + (f64::from(new - old) * progress) as i32) & 255;
            colour |= (channel as u32) << shift;
        }
        Self(colour)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interpolator<T> {
    value: T,
    previous: T,
    target: T,
    progress: f64,
    rate: f64,
    elapsed: f64,
}

impl<T: Interpolated> Interpolator<T> {
    pub fn new(value: T) -> Self {
        Self {
            value,
            previous: value,
            target: value,
            progress: 1.0,
            rate: 0.0,
            elapsed: 0.0,
        }
    }

    pub fn value(&self) -> T {
        self.value
    }

    pub fn start(&mut self, target: T, duration: f64) {
        if target == self.value || !duration.is_finite() || duration <= 0.0 {
            *self = Self::new(target);
        } else {
            self.previous = self.value;
            self.target = target;
            self.rate = duration.recip();
            self.set_progress(0.0);
        }
    }

    pub fn set_progress(&mut self, progress: f64) {
        if !(0.0..=1.0).contains(&progress) || self.rate == 0.0 {
            return;
        }
        if progress == 1.0 {
            *self = Self::new(self.target);
        } else {
            self.progress = progress;
            self.value = T::between(self.previous, self.target, progress);
            self.elapsed = 0.0;
        }
    }

    pub fn advance(&mut self, dt: f64) {
        if self.rate == 0.0 || dt < 0.0 || !dt.is_finite() {
            return;
        }
        self.elapsed += dt;
        if self.elapsed > 0.1 {
            self.set_progress((self.progress + self.rate * self.elapsed).min(1.0));
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stars {
    count: u32,
    target: u32,
    seconds_per_star: f64,
    elapsed: f64,
}

impl Stars {
    pub fn count(&self) -> u32 {
        self.count
    }

    pub fn start(&mut self, target: u32, seconds: f64) {
        self.target = target.min(200);
        self.elapsed = 0.0;
        if seconds <= 0.0 || !seconds.is_finite() || self.target == self.count {
            self.count = self.target;
            self.seconds_per_star = 0.0;
        } else {
            self.seconds_per_star = seconds / f64::from(self.count.abs_diff(self.target));
        }
    }

    pub fn advance(&mut self, dt: f64) {
        if self.count == self.target || dt < 0.0 || !dt.is_finite() {
            return;
        }
        self.elapsed += dt;
        let steps = ((self.elapsed / self.seconds_per_star) as u32).min(self.count.abs_diff(self.target));
        self.elapsed -= f64::from(steps) * self.seconds_per_star;
        if self.target >= self.count {
            self.count += steps;
        } else {
            self.count -= steps;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudTextures {
    current: [u32; 2],
    target: [u32; 2],
    uv_sets: [usize; 2],
    layer: usize,
    next_layer: Option<usize>,
    duration: f64,
    elapsed: f64,
}

impl Default for CloudTextures {
    fn default() -> Self {
        Self {
            current: [0, 1],
            target: [0, 1],
            uv_sets: [0, 1],
            layer: 0,
            next_layer: None,
            duration: 0.0,
            elapsed: 0.0,
        }
    }
}

impl CloudTextures {
    pub fn current(&self) -> [u32; 2] {
        self.current
    }
    pub fn uv_sets(&self) -> [usize; 2] {
        self.uv_sets
    }
    /// Layer index, incoming texture index, and incoming alpha fraction.
    pub fn incoming(&self) -> Option<(usize, u32, f64)> {
        (self.duration > 0.0).then(|| (self.layer, self.target[self.layer], self.elapsed / self.duration))
    }

    pub fn start(&mut self, textures: [u32; 2], duration: f64) {
        if textures.iter().any(|&index| index > 5) {
            return;
        }
        self.target = textures;
        self.elapsed = 0.0;
        self.next_layer = None;
        let changed = std::array::from_fn::<_, 2, _>(|i| self.current[i] != textures[i]);
        if changed == [false, false] || duration <= 0.0 || !duration.is_finite() {
            self.duration = 0.0;
            self.current = textures;
        } else {
            self.layer = usize::from(!changed[0]);
            self.duration = duration;
            if changed == [true, true] {
                self.next_layer = Some(1);
                self.duration *= 0.5;
            }
        }
    }

    pub fn advance(&mut self, dt: f64) {
        if self.duration == 0.0 || dt < 0.0 || !dt.is_finite() {
            return;
        }
        self.elapsed += dt;
        while self.elapsed >= self.duration {
            self.current[self.layer] = self.target[self.layer];
            self.elapsed -= self.duration;
            let Some(next) = self.next_layer.take() else {
                self.duration = 0.0;
                break;
            };
            self.layer = next;
            self.uv_sets.swap(0, 1);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    pub kind: u32,
    pub when: u32,
    pub param1: u32,
    pub param2: u32,
    pub duration: f64,
}

#[derive(Debug, PartialEq)]
pub struct SkyState {
    pub sky: Interpolator<Argb>,
    pub fog: Interpolator<Argb>,
    pub sun: [Interpolator<Argb>; 3],
    pub sun_size: [Interpolator<f64>; 3],
    pub clouds: [Interpolator<Argb>; 2],
    pub cloud_textures: CloudTextures,
    pub diffuse: [Interpolator<Argb>; 3],
    pub ambient: [Interpolator<Argb>; 3],
    pub stars: Stars,
    pub moon_phase: u32,
}

impl Default for SkyState {
    fn default() -> Self {
        let white = Interpolator::new(Argb(0xffff_ffff));
        Self {
            sky: Interpolator::new(Argb(0xff08_1021)),
            fog: Interpolator::new(Argb(0xff10_2942)),
            sun: [white; 3],
            sun_size: [0.1, 0.25, 0.13].map(Interpolator::new),
            clouds: [white; 2],
            cloud_textures: CloudTextures::default(),
            diffuse: [white; 3],
            ambient: [white; 3],
            stars: Stars::default(),
            moon_phase: 10,
        }
    }
}

impl SkyState {
    fn advance(&mut self, dt: f64) {
        for colour in [&mut self.sky, &mut self.fog]
            .into_iter()
            .chain(&mut self.sun)
            .chain(&mut self.clouds)
            .chain(&mut self.diffuse)
            .chain(&mut self.ambient)
        {
            colour.advance(dt);
        }
        for size in &mut self.sun_size {
            size.advance(dt);
        }
        self.stars.advance(dt);
        self.cloud_textures.advance(dt);
    }

    fn apply(&mut self, change: Change, age: f64, immediate: bool) {
        let duration = if immediate { 0.0 } else { change.duration };
        let remaining = duration - age;
        fn begin<T: Interpolated>(target: &mut Interpolator<T>, value: T, duration: f64, age: f64) {
            target.start(value, duration);
            if duration > 0.0 {
                target.set_progress(age / duration);
            }
        }
        let colour = Argb(change.param1);
        match change.kind {
            0 => begin(&mut self.sky, colour, duration, age),
            1 => begin(&mut self.fog, colour, duration, age),
            2 => self.stars.start(change.param1, remaining),
            3 => self.moon_phase = self.moon_phase.wrapping_add(1),
            4..=6 => {
                let part = (change.kind - 4) as usize;
                begin(&mut self.sun[part], colour, duration, age);
                begin(
                    &mut self.sun_size[part],
                    f64::from(change.param2) / 1000.0,
                    duration,
                    age,
                );
            }
            7..=8 => begin(
                &mut self.clouds[(change.kind - 7) as usize],
                colour,
                duration,
                age,
            ),
            9 => self
                .cloud_textures
                .start([change.param1, change.param2], remaining),
            10..=12 => {
                let light = (change.kind - 10) as usize;
                begin(&mut self.diffuse[light], colour, duration, age);
                begin(&mut self.ambient[light], Argb(change.param2), duration, age);
            }
            _ => {}
        }
    }
}

pub struct SkyCycle {
    clock: Clock,
    changes: Vec<Change>,
    fixed_hour: Option<u8>,
    pub state: SkyState,
}

impl SkyCycle {
    pub fn new(mut changes: Vec<Change>, fixed_hour: Option<u8>) -> Self {
        changes.retain(|change| {
            change.kind <= 12 && f64::from(change.when) < DAY && change.duration.is_finite()
        });
        changes.sort_by_key(|change| change.when);
        let mut cycle = Self {
            clock: Clock::default(),
            changes,
            fixed_hour: fixed_hour.filter(|h| (1..=23).contains(h)),
            state: SkyState::default(),
        };
        let initial = cycle
            .fixed_hour
            .map_or(cycle.clock.seconds, |hour| f64::from(hour) * 3600.0);
        cycle.set_time(cycle.clock.date, initial);
        cycle
    }

    pub fn clock(&self) -> Clock {
        self.clock
    }

    /// Sun and moon angles, in radians.
    pub fn angles(&self) -> [f64; 2] {
        let seconds = self
            .fixed_hour
            .map_or(self.clock.seconds, |hour| f64::from(hour) * 3600.0);
        let sun = (seconds / DAY * TAU + 3.0 * FRAC_PI_2).rem_euclid(TAU);
        // MAP-180: the moon sits half a turn from the sun.
        [sun, (sun + PI).rem_euclid(TAU)]
    }

    /// Apply the five signed fields of a server time message.
    pub fn set_server_time(&mut self, [year, month, day, hour, minute]: [i16; 5]) -> bool {
        if !(0..=12).contains(&month)
            || !(0..=30).contains(&day)
            || !(0..=23).contains(&hour)
            || !(0..=59).contains(&minute)
        {
            return false;
        }
        let date = Date {
            year: i32::from(year),
            month: month as u8,
            day: day as u8,
        };
        self.set_time(date, f64::from(hour) * 3600.0 + f64::from(minute) * 60.0)
    }

    pub fn set_time(&mut self, date: Date, seconds: f64) -> bool {
        if !self.clock.set(date, seconds) {
            return false;
        }
        let split = self
            .changes
            .partition_point(|change| f64::from(change.when) <= seconds);
        for kind in (0..=12).filter(|&kind| kind != 3) {
            let (earlier, later) = self.changes.split_at(split);
            let mut ring = earlier
                .iter()
                .rev()
                .chain(later.iter().rev())
                .copied()
                .filter(|change| change.kind == kind);
            let Some(latest) = ring.next() else { continue };
            let age = (seconds - f64::from(latest.when)).rem_euclid(DAY) / SCALE;
            if age >= latest.duration {
                self.state.apply(latest, 0.0, true);
            } else {
                self.state.apply(ring.next().unwrap_or(latest), 0.0, true);
                self.state.apply(latest, age, false);
            }
        }
        true
    }

    pub fn advance(&mut self, dt: f64, weather: u8) -> bool {
        let before = self.clock;
        let Some(days) = self.clock.advance(dt) else {
            return false;
        };
        self.run(before, dt, days, weather);
        true
    }

    /// One frame at the real time `now`, with the clock of 51d §16.1 (`Clock::advance_to`).
    pub fn advance_to(&mut self, now: f64, weather: u8) -> bool {
        let before = self.clock;
        let Some((dt, days)) = self.clock.advance_to(now) else {
            return false;
        };
        self.run(before, dt, days, weather);
        true
    }

    fn run(&mut self, before: Clock, dt: f64, days: u32, weather: u8) {
        self.state.advance(dt);
        if self.changes.is_empty() {
            if days > 0 {
                self.state.moon_phase = before.date.rollover_phase(u64::from(days));
            }
            return;
        }
        for day in 0..=days {
            if day != 0 {
                self.state.moon_phase = before.date.rollover_phase(u64::from(day));
            }
            let start = if day == 0 { before.seconds } else { -1.0 };
            let end = if day == days { self.clock.seconds } else { DAY };
            let first = self
                .changes
                .partition_point(|change| f64::from(change.when) <= start);
            let last = self
                .changes
                .partition_point(|change| f64::from(change.when) <= end);
            for &change in &self.changes[first..last] {
                if weather != 1 && matches!(change.kind, 0 | 1 | 4..=9) {
                    continue;
                }
                let age = (f64::from(days - day) * DAY + self.clock.seconds - f64::from(change.when)) / SCALE;
                self.state.apply(change, age, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn a_clock_takes_dates_and_times_in_range() {
        let mut clock = Clock::default();
        let date = Date {
            year: 2026,
            month: 12,
            day: 30,
        };
        assert!(clock.set(date, 86_399.0));
        assert_eq!((clock.date(), clock.seconds()), (date, 86_399.0));
        for (date, seconds) in [
            (Date { month: 13, ..date }, 100.0),
            (Date { day: 31, ..date }, 100.0),
            (date, 86_400.0),
            (date, -1.0),
            (date, f64::NAN),
        ] {
            assert!(!clock.set(date, seconds), "{date:?} {seconds}");
        }
        assert_eq!((clock.date(), clock.seconds()), (date, 86_399.0));
    }

    /// 51d 16.1: game time runs ten times real time; a step that is negative, not finite or too long is refused.
    #[test]
    fn a_clock_advances_ten_game_seconds_a_second() {
        let mut clock = Clock::default();
        assert_eq!(clock.advance(2.0), Some(0));
        assert_eq!(clock.now, 2.0);
        assert_eq!(clock.advance(3.0), Some(0));
        assert_eq!((clock.now, clock.seconds()), (5.0, 36_050.0));
        assert_eq!(clock.advance(0.0), Some(0));
        for elapsed in [-0.5, f64::NAN, f64::INFINITY, 1e15] {
            assert_eq!(clock.advance(elapsed), None, "{elapsed}");
        }
        assert_eq!((clock.now, clock.seconds()), (5.0, 36_050.0));
        assert_eq!(clock.advance(5_040.0), Some(1));
        assert_eq!(clock.seconds(), 36_050.0 + 50_400.0 - DAY);
        assert_eq!(
            clock.date(),
            Date {
                year: 0,
                month: 0,
                day: 1
            }
        );
    }

    /// The reference is rebased only at midnight; a frame with no time passing is a frame.
    /// The most midnights one call can report is u32::MAX.
    #[test]
    fn a_clock_counts_up_to_the_largest_day_count() {
        let mut clock = Clock::default();
        assert!(clock.set(Date::default(), 0.0));
        let elapsed = f64::from(u32::MAX) * DAY / SCALE;
        let mut copy = clock;
        assert_eq!(copy.advance(elapsed), Some(u32::MAX));
        assert_eq!(clock.advance(elapsed + DAY / SCALE), None);
    }

    #[test]
    fn a_clock_follows_real_time_from_its_reference() {
        let mut clock = Clock::default();
        assert_eq!(clock.advance_to(5.0), Some((5.0, 0)));
        assert_eq!((clock.reference_seconds, clock.reference_now), (36_000.0, 0.0));
        assert_eq!(clock.advance_to(5.0), Some((0.0, 0)));
        assert_eq!(clock.advance_to(4.0), None);
        assert_eq!(clock.advance_to(f64::NAN), None);
        assert_eq!(clock.seconds(), 36_050.0);
        assert_eq!(clock.advance_to(5_045.0), Some((5_040.0, 1)));
        assert_eq!(
            (clock.reference_seconds, clock.reference_now),
            (clock.seconds(), 5_045.0)
        );
    }

    /// 51d 16.5: p moves only once the accumulator exceeds 0.1 s.
    #[test]
    fn an_interpolator_steps_past_each_tenth_of_a_second() {
        let mut size = Interpolator::new(0.0);
        size.start(10.0, 1.0);
        assert_eq!(size.value(), 0.0);
        size.advance(0.1);
        assert_eq!(size.value(), 0.0);
        size.advance(0.05);
        assert!(near(size.value(), 1.5), "{}", size.value());
        size.advance(0.08);
        assert!(near(size.value(), 1.5));
        for dt in [-1.0, f64::NAN, f64::INFINITY] {
            size.advance(dt);
            assert!(near(size.value(), 1.5));
        }
        // A refused frame leaves the time already counted: 0.08 + 0.05 crosses the next tenth.
        size.advance(0.05);
        assert!(near(size.value(), 2.8), "{}", size.value());
        size.advance(5.0);
        assert_eq!(size.value(), 10.0);
        assert_eq!(size, Interpolator::new(10.0));
        size.advance(1.0);
        assert_eq!(size.value(), 10.0);
    }

    #[test]
    fn an_interpolator_jumps_without_a_change_or_a_duration() {
        for duration in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let mut size = Interpolator::new(1.0);
            size.start(4.0, duration);
            assert_eq!(size, Interpolator::new(4.0), "{duration}");
        }
        let mut size = Interpolator::new(1.0);
        size.start(1.0, 5.0);
        assert_eq!(size, Interpolator::new(1.0));
        size.set_progress(0.5);
        assert_eq!(size.value(), 1.0);
    }

    /// 51d 16.5: one star every time / |target - count| seconds, count at most 200, time 0 jumping.
    #[test]
    fn stars_come_and_go_one_at_a_time() {
        let mut stars = Stars::default();
        stars.start(10, 5.0);
        stars.advance(1.2);
        assert_eq!(stars.count(), 2);
        assert!(near(stars.elapsed, 0.2));
        stars.advance(0.35);
        assert_eq!(stars.count(), 3);
        assert!((stars.elapsed - 0.05).abs() < 1e-9);
        for dt in [-1.0, f64::NAN, f64::INFINITY] {
            stars.advance(dt);
            assert_eq!(stars.count(), 3);
        }
        stars.advance(0.46);
        assert_eq!(stars.count(), 4);
        stars.advance(100.0);
        assert_eq!(stars.count(), 10);
        stars.start(1, 18.0);
        stars.advance(2.5);
        assert_eq!(stars.count(), 9);
        stars.advance(1.5);
        assert_eq!(stars.count(), 8);
        stars.advance(100.0);
        assert_eq!(stars.count(), 1);
        stars.advance(100.0);
        assert_eq!(stars.count(), 1);
        for seconds in [0.0, -2.0, f64::NAN, f64::INFINITY] {
            let mut stars = Stars::default();
            stars.start(500, seconds);
            assert_eq!(stars.count(), 200, "{seconds}");
        }
        let mut same = Stars::default();
        same.start(0, 5.0);
        assert_eq!(same.seconds_per_star, 0.0);
    }

    /// Texture indices up to 5; nothing to change, or no time, switches at once.
    #[test]
    fn cloud_textures_take_indices_up_to_five() {
        let mut clouds = CloudTextures::default();
        clouds.start([6, 1], 4.0);
        assert_eq!((clouds.current(), clouds.incoming()), ([0, 1], None));
        clouds.start([5, 1], 4.0);
        assert_eq!(clouds.incoming(), Some((0, 5, 0.0)));
        clouds.advance(1.0);
        assert_eq!(clouds.incoming(), Some((0, 5, 0.25)));
        for dt in [-1.0, f64::NAN, f64::INFINITY] {
            clouds.advance(dt);
            assert_eq!(clouds.incoming(), Some((0, 5, 0.25)));
        }
        clouds.advance(3.0);
        assert_eq!((clouds.current(), clouds.incoming()), ([5, 1], None));
        for duration in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let mut clouds = CloudTextures::default();
            clouds.start([2, 3], duration);
            assert_eq!(
                (clouds.current(), clouds.incoming()),
                ([2, 3], None),
                "{duration}"
            );
        }
        let mut clouds = CloudTextures::default();
        clouds.start([0, 1], 4.0);
        assert_eq!(clouds.incoming(), None);
    }

    fn change(kind: u32, when: u32, param1: u32, param2: u32, duration: f64) -> Change {
        Change {
            kind,
            when,
            param1,
            param2,
            duration,
        }
    }

    /// 51d 16.2: each kind starts its own value, with the time left for stars and clouds' textures.
    #[test]
    fn each_kind_of_change_starts_its_value() {
        let mut state = SkyState::default();
        state.apply(change(1, 0, 0xff00_0000, 0, 10.0), 4.0, false);
        assert_eq!(
            state.fog.value(),
            Argb::between(Argb(0xff10_2942), Argb(0xff00_0000), 0.4)
        );
        state.apply(change(2, 0, 30, 0, 10.0), 4.0, false);
        assert!(near(state.stars.seconds_per_star, 6.0 / 30.0));
        state.apply(change(8, 0, 0x8000_0000, 0, 10.0), 5.0, false);
        assert_eq!(
            state.clouds[1].value(),
            Argb::between(Argb(0xffff_ffff), Argb(0x8000_0000), 0.5)
        );
        assert_eq!(state.clouds[0].value(), Argb(0xffff_ffff));
        state.apply(change(7, 0, 0, 0, 10.0), 0.0, true);
        assert_eq!(state.clouds[0].value(), Argb(0));
        state.apply(change(9, 0, 2, 3, 10.0), 6.0, false);
        assert_eq!(state.cloud_textures.incoming(), Some((0, 2, 0.0)));
        assert!(near(state.cloud_textures.duration, 2.0));
        state.apply(change(3, 0, 0, 0, 0.0), 0.0, false);
        assert_eq!(state.moon_phase, 11);
        // Every interpolator moves on with the frame.
        state.advance(0.5);
        assert_eq!(
            state.fog.value(),
            Argb::between(Argb(0xff10_2942), Argb(0xff00_0000), 0.45)
        );
        assert_eq!(
            state.clouds[1].value(),
            Argb::between(Argb(0xffff_ffff), Argb(0x8000_0000), 0.55)
        );
        assert_eq!(state.stars.count(), 2);
        assert_eq!(state.cloud_textures.incoming(), Some((0, 2, 0.25)));
        state.apply(change(4, 0, 0, 500, 10.0), 0.0, false);
        state.advance(0.5);
        assert!(near(state.sun_size[0].value(), 0.1 + (0.5 - 0.1) * 0.05));
    }

    /// 51d 16.4: the sun at T / 86400 × 360 + 270 degrees, the moon opposite; a fixed hour holds both.
    #[test]
    fn the_sun_and_moon_turn_with_the_day() {
        let mut cycle = SkyCycle::new(Vec::new(), None);
        for (seconds, sun) in [
            (21_600.0, 0.0),
            (43_200.0, FRAC_PI_2),
            (64_800.0, PI),
            (0.0, 3.0 * FRAC_PI_2),
        ] {
            assert!(cycle.set_time(Date::default(), seconds));
            let [s, m] = cycle.angles();
            assert!(
                near(s, sun) && near(m, (sun + PI).rem_euclid(TAU)),
                "{seconds}: {s} {m}"
            );
        }
        let held = SkyCycle::new(Vec::new(), Some(12));
        assert!(near(held.angles()[0], FRAC_PI_2) && near(held.angles()[1], 3.0 * FRAC_PI_2));
    }

    #[test]
    fn a_server_time_must_be_in_range() {
        let mut cycle = SkyCycle::new(Vec::new(), None);
        assert!(cycle.set_server_time([2026, 12, 30, 23, 59]));
        assert_eq!(cycle.clock().seconds(), 23.0 * 3600.0 + 59.0 * 60.0);
        assert_eq!(
            cycle.clock().date(),
            Date {
                year: 2026,
                month: 12,
                day: 30
            }
        );
        for fields in [
            [2026, 13, 1, 1, 1],
            [2026, -1, 1, 1, 1],
            [2026, 1, 31, 1, 1],
            [2026, 1, -1, 1, 1],
            [2026, 1, 1, 24, 1],
            [2026, 1, 1, -1, 1],
            [2026, 1, 1, 1, 60],
            [2026, 1, 1, 1, -1],
        ] {
            assert!(!cycle.set_server_time(fields), "{fields:?}");
        }
        assert!(cycle.set_server_time([0, 0, 0, 0, 0]));
    }

    /// A frame across midnight: the change before midnight and the one after each start at their own age.
    #[test]
    fn a_frame_across_midnight_applies_both_days_changes() {
        let (x, y, z, w) = (
            Argb(0xff00_00ff),
            Argb(0xff00_ff00),
            Argb(0x80ff_0000),
            Argb(0x4000_0000),
        );
        let changes = vec![
            change(0, 3_600, x.0, 0, 1_000.0),
            change(0, 50_000, y.0, 0, 100.0),
            change(7, 40_000, w.0, 0, 10.0),
            change(7, 85_000, z.0, 0, 1_000.0),
        ];
        for weather in [1, 2] {
            let mut cycle = SkyCycle::new(changes.clone(), None);
            assert!(cycle.set_time(Date::default(), 82_800.0));
            assert_eq!((cycle.state.sky.value(), cycle.state.clouds[0].value()), (y, w));
            // 23:00 to 02:00 is 10 800 game seconds, 1080 real ones.
            assert!(cycle.advance(1_080.0, weather));
            assert_eq!(cycle.clock().seconds(), 7_200.0);
            assert_eq!(cycle.state.moon_phase, 1);
            if weather == 1 {
                // 02:00 - 01:00 is 360 real seconds into 1000; 24:00 + 02:00 - 23:36:40 is 860.
                assert_eq!(cycle.state.sky.value(), Argb::between(y, x, 0.36));
                assert_eq!(cycle.state.clouds[0].value(), Argb::between(w, z, 0.86));
            } else {
                assert_eq!((cycle.state.sky.value(), cycle.state.clouds[0].value()), (y, w));
            }
        }
        assert!(!SkyCycle::new(changes, None).advance(-1.0, 1));
    }

    /// Without a schedule the moon phase still rolls over at midnight, and only then.
    #[test]
    fn the_moon_phase_rolls_over_without_a_schedule() {
        let mut cycle = SkyCycle::new(Vec::new(), None);
        assert!(cycle.advance(100.0, 1));
        assert_eq!(cycle.state.moon_phase, 10);
        assert!(cycle.advance(5_000.0, 1));
        assert_eq!(cycle.state.moon_phase, 1);
    }
}
