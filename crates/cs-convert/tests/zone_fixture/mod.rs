#![allow(dead_code)]

use ko_formats::{
    tbl::Column,
    zones::{Layout, ZONE_COLUMNS},
};

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Bytes {
    fn words(&mut self, values: &[i32]) {
        self.0.extend(values.iter().flat_map(|n| n.to_le_bytes()));
    }

    fn float(&mut self, values: &[f32]) {
        self.0.extend(values.iter().flat_map(|n| n.to_le_bytes()));
    }

    fn zeros(&mut self, count: usize) {
        self.0.resize(self.0.len() + count, 0);
    }

    fn string(&mut self, text: &str) {
        self.words(&[text.len() as i32]);
        self.0.extend(text.bytes());
    }

    fn encipher(bytes: &mut [u8], mut key: u16, multiplier: u16, addend: u16) {
        for byte in bytes {
            *byte ^= (key >> 8) as u8;
            key = key
                .wrapping_add(u16::from(*byte))
                .wrapping_mul(multiplier)
                .wrapping_add(addend);
        }
    }

    fn check(&mut self, kind: usize) {
        let offset = self.0.len() + 4;
        self.string("sample");
        let (key, multiplier, addend) = [
            (0x0816, 0x6081, 0x1608),
            (0x1608, 0x0816, 0x6081),
            (0x6081, 0x1608, 0x0816),
        ][kind];
        Self::encipher(&mut self.0[offset..], key, multiplier, addend);
    }

    /// A check name whose length is stored XOR `mask`.
    fn masked_check(&mut self, kind: usize, mask: u32) {
        let length = self.0.len();
        self.check(kind);
        let stored = u32::from_le_bytes(self.0[length..length + 4].try_into().unwrap()) ^ mask;
        self.0[length..length + 4].copy_from_slice(&stored.to_le_bytes());
    }

    fn transform(&mut self, animated: bool) {
        self.string("synthetic transform");
        self.float(&[1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0]);
        if animated {
            self.words(&[1, 0]);
            self.float(&[30.0, 1.0, 2.0, 3.0]);
            self.words(&[0, 0]);
        } else {
            self.words(&[0, 0, 0]);
        }
    }

    /// An object whose shape has no part and no collision or climb mesh: it draws and blocks nothing.
    fn empty_object(&mut self, event_id: i32) {
        self.words(&[0x1000]);
        self.transform(false);
        self.words(&[0, 0, 0]);
        self.words(&[0, event_id, 5, 23, 1]);
    }

    fn object(&mut self, event_id: i32, event_kind: i32) {
        self.words(&[0x1000]);
        self.transform(event_kind != 5);
        self.words(&[0, 0, 1]);
        self.float(&[0.0, 0.0, 0.0]);
        self.string("fixture/part.n3pmesh");
        self.zeros(92);
        self.words(&[1]);
        self.float(&[2.0]);
        self.string("fixture/texture.dxt");
        self.words(&[0, event_id, event_kind, 23, 1]);
    }

    fn grid(&mut self, extra: bool) {
        self.grid_listing(extra, &[0, 1]);
    }

    /// The grid with its one cell listing the given objects.
    fn grid_listing(&mut self, extra: bool, listed: &[u16]) {
        self.grid_typed(extra, if extra { 2 } else { 1 }, listed);
    }

    /// The grid with its one cell of `cell_type` listing the given objects.
    fn grid_typed(&mut self, extra: bool, cell_type: i32, listed: &[u16]) {
        self.float(&[16.0, 16.0]);
        self.words(&[1]);
        self.float(&[0.0, 2.0, 0.0, 0.0, 2.0, 4.0, 4.0, 2.0, 0.0]);
        self.words(&[cell_type]);
        if extra {
            self.zeros(2);
        } else {
            self.words(&[listed.len() as i32]);
            self.0
                .extend(listed.iter().flat_map(|object| object.to_le_bytes()));
        }
        self.words(&[1, 0, 1, 2]);
        self.zeros(15 * 4);
    }
}

pub fn table() -> Vec<u8> {
    let mut f = Bytes::default();
    f.words(&[ZONE_COLUMNS.len() as i32]);
    for column in ZONE_COLUMNS {
        f.words(&[column as i32]);
    }
    f.words(&[1]);
    for (i, column) in ZONE_COLUMNS.into_iter().enumerate() {
        match column {
            Column::I32 | Column::U32 => f.words(&[i as i32 + 2]),
            Column::F32 => f.float(&[1.25]),
            Column::String => f.string(&format!("column {i} ")),
            _ => unreachable!(),
        }
    }
    Bytes::encipher(&mut f.0, 0x0816, 0x6081, 0x1608);
    f.0
}

pub fn placement(layout: Layout) -> Vec<u8> {
    placement_with_event_kind(layout, 1)
}

pub fn placement_with_event_kind(layout: Layout, event_kind: i32) -> Vec<u8> {
    placement_listing(layout, event_kind, &[0, 1])
}

/// The masking constant of 51c §2.8 and 51d §3.3 (Q-2297).
pub const LATER_COUNT_MASK: u32 = 0x1F4F_4D90;

/// A placement whose grid lists only the given objects of its two: an object no cell lists has no home cell.
pub fn placement_listing(layout: Layout, event_kind: i32, listed: &[u16]) -> Vec<u8> {
    placement_masked(layout, event_kind, listed, 0)
}

/// 51d §3.3 (Q-2297): a later client's version 1 placement, its object count and its last check name's length
/// stored XOR the constant.
pub fn later_placement() -> Vec<u8> {
    placement_masked(Layout::Current, 1, &[0, 1], LATER_COUNT_MASK)
}

/// 51d §3.5 (Q-2303): a 26xx client's placement, its one cell of type 4 and its second object a shape that draws and
/// blocks nothing.
pub fn later_cell_placement() -> Vec<u8> {
    later_cells(false)
}

/// [`later_cell_placement`] with the object that draws nothing first, so the other is the zone's object 0.
pub fn later_cell_placement_empty_first() -> Vec<u8> {
    later_cells(true)
}

fn later_cells(empty_first: bool) -> Vec<u8> {
    let mut f = Bytes::default();
    f.check(0);
    f.words(&[0]);
    f.grid_typed(false, 4, &[0, 1]);
    f.words(&[2]);
    if empty_first {
        f.empty_object(16);
        f.check(1);
        f.object(15, 1);
    } else {
        f.object(15, 1);
        f.check(1);
        f.empty_object(16);
    }
    f.check(2);
    f.0
}

fn placement_masked(layout: Layout, event_kind: i32, listed: &[u16], mask: u32) -> Vec<u8> {
    let mut f = Bytes::default();
    if layout == Layout::Current {
        f.check(0);
        f.words(&[i32::from(mask != 0)]);
    } else {
        f.words(&[1]);
        f.string("sample");
    }
    f.grid_listing(false, listed);
    f.words(&[(2 ^ mask).cast_signed()]);
    f.object(15, event_kind);
    if layout == Layout::Current {
        f.check(1);
    }
    f.object(16, 1);
    if layout == Layout::Current {
        f.masked_check(2, mask);
    }
    f.0
}

pub fn extra(layout: Layout) -> Vec<u8> {
    extra_masked(layout, 0)
}

/// 51d §4 (Q-2297): a later client's version 2 extra collision, its last check name's length stored XOR the
/// constant.
pub fn later_extra() -> Vec<u8> {
    extra_masked(Layout::Current, LATER_COUNT_MASK)
}

fn extra_masked(layout: Layout, mask: u32) -> Vec<u8> {
    let mut f = Bytes::default();
    if layout == Layout::Current {
        f.check(0);
        f.0.extend(if mask == 0 { 1_i16 } else { 2 }.to_le_bytes());
    } else {
        f.0.extend(1_i16.to_le_bytes());
        f.string("sample");
    }
    f.zeros(2);
    f.grid(true);
    if layout == Layout::Current {
        f.check(1);
    }
    f.words(&[1]);
    if layout == Layout::Current {
        f.masked_check(2, mask);
    }
    f.0
}

pub fn effects(layout: Layout) -> Vec<u8> {
    let mut f = Bytes::default();
    if layout == Layout::Current {
        f.words(&[0]);
    }
    f.words(&[2, 0]);
    f.string("fixture/flame.fxb");
    f.float(&[1.0, 3.0, 2.0, 0.0, 0.5, 0.5, 0.5, 0.5]);
    f.0
}

pub fn empty_bundle() -> Vec<u8> {
    vec![0; 4 + 8 + 1 + 8 * 4]
}

/// A current (version 3) effect bundle (51e §1.2) of one billboard part (type 2, type version 0, common version 2)
/// that draws one frame, `<texture_base>0000.dxt`, for a second, then 25 empty slots and the trailer.
pub fn billboard_bundle(texture_base: &str) -> Vec<u8> {
    let mut f = Bytes::default();
    f.words(&[3]); // bundle_version
    f.float(&[2.0, 0.0]); // life, speed
    f.0.push(0); // depends_on_target_size
    f.words(&[2]); // slot type: billboard
    f.float(&[0.0]); // start time
    f.0.extend([0, 2]); // type version, common version
    f.float(&[1.0]); // part life
    f.0.push(2); // part type
    f.zeros(9 * 4); // velocity, acceleration, spin
    f.0.push(0); // on ground
    f.zeros(3 * 4); // offset
    f.words(&[1]); // texture count
    f.float(&[10.0]); // frames per second
    let mut name = [0; 260];
    name[..texture_base.len()].copy_from_slice(texture_base.as_bytes());
    f.0.extend(name);
    f.words(&[5, 2]); // source and destination blend: source alpha, one
    f.float(&[0.0, 0.0]); // fade out, fade in
    f.words(&[0xc7]); // render flags
    f.words(&[1]); // board count
    f.float(&[1.0, 1.0]); // width, height
    f.0.push(1); // loop frames
    f.float(&[0.0]); // camera pull
    f.zeros(25 * 4); // empty slots
    f.0.extend([0, 0]); // static flag, quake flag
    f.float(&[0.0]); // quake delay
    f.0
}

pub fn sound_table(ids: &[i32]) -> Vec<u8> {
    let mut f = Bytes::default();
    f.words(&[4, 6, 7, 5, 5, ids.len() as i32]);
    for &id in ids {
        f.words(&[id, 0, 2, 0]); // Silent row with no file path.
    }
    Bytes::encipher(&mut f.0, 0x0816, 0x6081, 0x1608);
    f.0
}

pub fn effect_table(id: i32, bundle: &str) -> Vec<u8> {
    let mut f = Bytes::default();
    f.words(&[5, 6, 7, 7, 5, 2, 1, id]);
    f.string("synthetic effect");
    f.string(bundle);
    f.words(&[0]);
    f.0.push(0);
    Bytes::encipher(&mut f.0, 0x0816, 0x6081, 0x1608);
    f.0
}

pub fn effect_plug(bundle: &str) -> Vec<u8> {
    let mut f = Bytes::default();
    f.words(&[0, 1, 0]);
    f.string(bundle);
    f.words(&[0]);
    f.float(&[0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0]);
    f.words(&[-1]);
    f.0
}

pub fn event_cells() -> Vec<u8> {
    let mut f = Bytes::default();
    f.words(&[1, 6, 8, 2, 3]);
    f.0.extend(5_i16.to_le_bytes());
    f.0
}

pub fn event_areas(layout: Layout) -> Vec<u8> {
    let mut f = Bytes::default();
    if layout == Layout::Current {
        f.0.push(0);
    }
    f.words(&[1]);
    f.0.extend(b"sample");
    f.zeros(74);
    f.0.extend(6_i16.to_le_bytes());
    if layout == Layout::Legacy {
        f.0.push(1);
    }
    f.words(&[6, 3, 2, 8]);
    f.0
}

pub fn area_sounds(version: i32) -> Vec<u8> {
    let mut f = Bytes::default();
    f.words(&[version, 1]);
    f.zeros(256);
    f.words(&[7]);
    f.0.extend(b"sample.wav");
    f.zeros(4 * 256 - 10);
    f.float(&[0.5, 0.0, 1.0, 2.0]);
    f.0.extend(b"missing.wav");
    f.zeros(4 * 256 - 11 + 16);
    if version == 2 {
        f.0.extend(b"song.wav");
        f.zeros(248);
    }
    f.words(&[3, 1, 7, 6, 8, 2, 3, 1, 7, 2, 8, 6, 3, 1, 8, 2, 8, 6, 3]);
    f.0
}

pub fn lights() -> Vec<u8> {
    let mut f = Bytes::default();
    f.words(&[1, 1]);
    f.transform(true);
    f.words(&[2]);
    f.float(&[0.5; 12]);
    f.float(&[3.0, 2.0, 1.0, 0.0, 1.0, 0.0]);
    f.float(&[8.0, 2.0, 0.0, 1.0, 0.25, 0.2, 0.4]);
    f.words(&[1, 5]);
    f.0
}

pub fn monsters() -> Vec<u8> {
    let mut f = Bytes::default();
    f.words(&[1, 2, 14, -1]);
    f.0
}

pub fn flags() -> Vec<u8> {
    let mut f = Bytes::default();
    f.words(&[1, 1]);
    f.0.extend(b"cloth");
    f.zeros(75);
    f.transform(false);
    f.string("Q:\\test\\fabric.dxt");
    f.words(&[3]);
    f.0
}

pub fn sky() -> Vec<u8> {
    let mut f = Bytes::default();
    for i in 0..10 {
        f.string(&format!("fixture/texture-{i}.tga"));
    }
    f.words(&[2]);
    for (kind, when, value) in [(6, 1670, 32), (5, 1480, 34)] {
        f.string("sample change");
        f.words(&[kind, when, -1, value]);
        f.float(&[1.5]);
    }
    f.0
}

pub const BIRD_LIST: &[u8] = b"count = 1\r\nfixture/sample.brd\r\n";
pub const BIRD: &[u8] =
    b"ResourceName = fixture/sample.n3shape\r\nPivot = 1 2 3\r\nRadius = 4\r\nRadiusY = 5\r\nSpeed = 6\r\n";

pub fn tga() -> Vec<u8> {
    let mut f = Bytes::default();
    f.zeros(18);
    f.0[2] = 2;
    f.0[12] = 1;
    f.0[14] = 1;
    f.0[16] = 32;
    f.0[17] = 8;
    f.0.extend([1, 2, 3, 4]);
    f.zeros(8);
    f.0.extend(b"TRUEVISION-XFILE.\0");
    f.0
}

pub fn bmp() -> Vec<u8> {
    let mut f = Bytes::default();
    f.0.extend(b"BM");
    f.words(&[64, 0, 58, 40, 1, 1]);
    f.0.extend([1, 0, 8, 0]);
    f.words(&[0, 4, 0, 0, 1, 0]);
    f.0.extend([4, 3, 2, 0]);
    f.zeros(6); // One padded scanline and two trailing bytes.
    f.0
}

pub fn dxt() -> Vec<u8> {
    let mut f = Bytes::default();
    f.string("synthetic pixel");
    f.0.extend(b"NTF\x03");
    f.words(&[1, 1, 21, 0]);
    f.0.extend([1, 2, 3, 4]);
    f.0
}

pub fn conversion_table() -> Vec<u8> {
    conversion_table_with_ids(30, (120, 24), 310)
}

pub fn conversion_table_with_ids(second: i32, (fifth, fifth_sun_hour): (i32, i32), last: i32) -> Vec<u8> {
    conversion_table_with_rows(&[
        (0, "unused", "", 0),
        (10, "sample", "", 1),
        (second, "SaMpLe", "", 23),
        (110, "sample", "fixture/sample.glo ", 0),
        (fifth, "sample", "", fifth_sun_hour),
        (last, "sample", "", -1),
    ])
}

/// A zones table of the given rows (ID, check name, light file, fixed sun hour), each naming the fixture's zone files.
pub fn conversion_table_with_rows(rows: &[(i32, &str, &str, i32)]) -> Vec<u8> {
    let mut f = Bytes::default();
    f.words(&[ZONE_COLUMNS.len() as i32]);
    for column in ZONE_COLUMNS {
        f.words(&[column as i32]);
    }
    f.words(&[rows.len() as i32]);
    for &(id, check, light, sun_hour) in rows {
        f.words(&[id]);
        for field in [
            "fixture/sample.gtd",
            check,
            "",
            "",
            "fixture/sample.opd",
            "fixture/sample.opdext",
            "fixture/minimap.dxt",
            "fixture/sample.n3sky",
        ] {
            f.string(field);
        }
        f.words(&[1, sun_hour]);
        f.string(light);
        f.string(" fixture/sample.gev");
        f.words(&[0]);
        f.string("fixture/sample.ens");
        f.float(&[0.0]);
        f.string("fixture/conversion.flag");
        f.words(&[9, 8, if id == 110 { 5 } else { 7 }, 6]);
        f.string("fixture/sample.opdsub");
        f.words(&[1]);
        f.string("fixture/sample.evtsub");
        f.string("");
    }
    Bytes::encipher(&mut f.0, 0x0816, 0x6081, 0x1608);
    f.0
}

pub fn conversion_terrain() -> Vec<u8> {
    const SIDE: i32 = 33;
    let mut f = Bytes::default();
    f.check(0);
    f.words(&[0, SIDE]);
    for _ in 0..SIDE * SIDE {
        f.words(&[0, (1023 << 11) | (1023 << 21)]); // Flat ground with no tile layers.
    }
    f.zeros(4 * 4 * 8 + SIDE as usize * SIDE as usize + 260);
    f.words(&[0, 0]);
    f.check(1);
    f.words(&[-1]);
    f.check(2);
    f.words(&[-1]);
    f.0
}

/// `conversion_terrain` as the 1.097 client ships it: 51c §2.6's old layout's version 1 body without its header.
pub fn headerless_terrain() -> Vec<u8> {
    const SIDE: i32 = 33;
    let mut f = Bytes::default();
    f.words(&[SIDE]);
    for _ in 0..SIDE * SIDE {
        f.words(&[0, (1023 << 11) | (1023 << 21)]);
    }
    f.zeros(4 * 4 * 8 + SIDE as usize * SIDE as usize + 260);
    f.zeros(16);
    f.0
}

pub fn conversion_flags() -> Vec<u8> {
    let mut f = Bytes::default();
    f.words(&[1, 3]);
    for (id, cloth) in [(b'1', 0), (b'2', 1), (b'3', 2)] {
        f.0.push(id);
        f.zeros(79);
        f.string("");
        f.float(&[2.0, 4.0, 6.0, 0.0, 0.6, 0.0, 0.8, 2.0, 1.0, 1.0]);
        f.words(&[0, 0, 0]);
        f.string("fabric.dxt");
        f.words(&[cloth]);
    }
    f.0
}

pub fn conversion_extra() -> Vec<u8> {
    conversion_extra_typed(2)
}

/// [`conversion_extra`] with its one cell of `cell_type`, which the conversion takes over the placement's.
pub fn conversion_extra_typed(cell_type: i32) -> Vec<u8> {
    let mut f = Bytes::default();
    f.check(0);
    f.0.extend(1_i16.to_le_bytes());
    f.zeros(2);
    f.float(&[16.0, 16.0]);
    f.words(&[1]);
    f.float(&[2.0, -1.0, 0.0, 2.0, -1.0, 4.0, 2.0, 3.0, 0.0]);
    f.words(&[cell_type]);
    f.zeros(2);
    f.words(&[1, 0, 1, 2]);
    f.zeros(15 * 4);
    f.check(1);
    f.words(&[1]);
    f.check(2);
    f.0
}
