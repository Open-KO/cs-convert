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
