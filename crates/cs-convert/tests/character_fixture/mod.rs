use std::{fs, path::Path};

pub const ORIENTATION: [[f32; 4]; 4] = [
    [0.0, 0.0, -1.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [1.0, 0.0, 0.0, 0.0],
    [17.0, 18.0, 19.0, 1.0],
];
pub const OFFSET: [f32; 3] = [1.0, -2.0, 3.0];
pub const SCALE: [f32; 3] = [2.0, 3.0, 4.0];

pub fn write(root: &Path, path: &str, bytes: impl AsRef<[u8]>) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn integers(bytes: &mut Vec<u8>, values: impl IntoIterator<Item = i32>) {
    bytes.extend(values.into_iter().flat_map(i32::to_le_bytes));
}

fn floats(bytes: &mut Vec<u8>, values: impl IntoIterator<Item = f32>) {
    bytes.extend(values.into_iter().flat_map(f32::to_le_bytes));
}

fn string(bytes: &mut Vec<u8>, text: &str) {
    integers(bytes, [text.len() as i32]);
    bytes.extend(text.as_bytes());
}

fn material(bytes: &mut Vec<u8>, flags: i32) {
    floats(bytes, [1.0, 1.0, 1.0, 0.8]);
    floats(bytes, [0.5; 4]);
    floats(bytes, [0.0; 4]);
    floats(bytes, [0.2; 4]);
    floats(bytes, [0.0]);
    integers(bytes, [4, 0, 2, flags, 5, 6]);
}

pub fn character(animation: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    string(&mut bytes, "demo");
    floats(&mut bytes, [0.0; 3]);
    floats(&mut bytes, [0.0, 0.0, 0.0, 1.0]);
    floats(&mut bytes, [1.0; 3]);
    integers(&mut bytes, [0, 0, 0, 0, 0]);
    string(&mut bytes, "Demo\\Rig.N3Joint");
    integers(&mut bytes, [3]);
    for part in ["Demo\\Body.N3CPart", "", "Demo\\Nose.N3CPart"] {
        string(&mut bytes, part);
    }
    integers(&mut bytes, [2]);
    string(&mut bytes, "");
    string(&mut bytes, "Demo\\Grip.N3CPlug");
    string(&mut bytes, animation);
    integers(&mut bytes, [1, 2, 1, 2]);
    string(&mut bytes, "");
    string(&mut bytes, "Demo\\Hull.N3CSkin");
    bytes
}

pub fn character_with_unread_tail() -> Vec<u8> {
    let mut bytes = character("");
    bytes.truncate(bytes.len() - (8 + "Demo\\Hull.N3CSkin".len()));
    integers(&mut bytes, [-1; 4]);
    bytes
}

pub fn part() -> Vec<u8> {
    let mut bytes = Vec::new();
    string(&mut bytes, "body");
    integers(&mut bytes, [1]);
    material(&mut bytes, 0x805);
    string(&mut bytes, "Demo\\Base.DXT");
    string(&mut bytes, "Demo\\Alternate.DXT");
    string(&mut bytes, "Demo\\Body.N3CSkins");
    bytes
}

fn empty_skin(bytes: &mut Vec<u8>) {
    string(bytes, "");
    integers(bytes, [0, 0, 0]);
}

pub fn skin(with_uvs: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    string(&mut bytes, "skin");
    integers(&mut bytes, [2, 3, if with_uvs { 4 } else { 0 }]);
    for (i, normal) in [[0.0, 0.0, 2.0], [f32::NAN, 0.0, 0.0], [0.0, 1.0, 0.0]]
        .into_iter()
        .enumerate()
    {
        floats(&mut bytes, [i as f32, 3.0, 7.0].into_iter().chain(normal));
    }
    bytes.extend([0u16, 1, 2, 2, 1, 0].into_iter().flat_map(u16::to_le_bytes));
    if with_uvs {
        floats(&mut bytes, [0.0, 0.0, 0.25, 0.0, 0.0, 0.5, 1.5, 0.5]);
        bytes.extend([0u16, 1, 2, 2, 1, 3].into_iter().flat_map(u16::to_le_bytes));
    }
    floats(&mut bytes, [4.0, 5.0, 6.0]);
    integers(&mut bytes, [5, 15, 16, 1, 2, 1, 2, 0]);
    floats(&mut bytes, [0.28, 0.25, 0.0, 0.07, 0.2]);
    floats(&mut bytes, [9.0, 8.0, 7.0]);
    integers(&mut bytes, [0, 15, 16]);
    floats(&mut bytes, [6.0, 7.0, 8.0]);
    integers(&mut bytes, [1, 15, 16, 2]);
    bytes
}

pub fn skins() -> Vec<u8> {
    let mut bytes = Vec::new();
    string(&mut bytes, "body lods");
    bytes.extend(skin(true));
    empty_skin(&mut bytes);
    empty_skin(&mut bytes);
    bytes.extend(skin(false));
    bytes
}

pub fn plug(mesh: &str, with_trail: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    string(&mut bytes, "grip");
    integers(&mut bytes, [-1, 2]);
    floats(&mut bytes, OFFSET);
    floats(&mut bytes, ORIENTATION.into_iter().flatten());
    floats(&mut bytes, SCALE);
    material(&mut bytes, 4);
    string(&mut bytes, mesh);
    string(&mut bytes, if with_trail { "Demo\\Base.DXT" } else { "" });
    if with_trail {
        integers(&mut bytes, [3]);
        bytes.extend(0xAB_12_34_56_u32.to_le_bytes());
        floats(&mut bytes, [1.25, 0.25]);
        integers(&mut bytes, [1]);
        bytes.extend(progressive());
    }
    bytes
}

/// A later client's skeletal plug (51b §5.6) on `joint`, carrying the character `character`: a trail of 30 steps, an
/// embedded effect mesh and one texture block.
pub fn skeletal_plug(character: &str, joint: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    string(&mut bytes, "bow");
    integers(&mut bytes, [0, joint as i32]);
    floats(&mut bytes, OFFSET);
    floats(&mut bytes, ORIENTATION.into_iter().flatten());
    floats(&mut bytes, SCALE);
    material(&mut bytes, 4);
    string(&mut bytes, "");
    string(&mut bytes, "");
    integers(&mut bytes, [30]);
    bytes.extend(0xFF_80_40_20_u32.to_le_bytes());
    floats(&mut bytes, [0.25, 1.5]);
    integers(&mut bytes, [1]);
    bytes.extend(progressive());
    string(&mut bytes, character);
    integers(&mut bytes, [1, 0]);
    for name in ["", "", "", "", ""] {
        string(&mut bytes, name);
    }
    bytes
}

/// A skeletal plug's inner character (51b §5.6): `character`'s fields through the split ranges, on `skeleton` with the
/// part `part` and the clip table `animation`, then a copy of a plug record, which only the split ranges' end tells
/// apart.
pub fn inner_character(skeleton: &str, part: &str, animation: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    string(&mut bytes, "inner");
    floats(&mut bytes, [0.0; 3]);
    floats(&mut bytes, [0.0, 0.0, 0.0, 1.0]);
    floats(&mut bytes, [1.0; 3]);
    integers(&mut bytes, [0, 0, 0, 0, 0]);
    string(&mut bytes, skeleton);
    integers(&mut bytes, [1]);
    string(&mut bytes, part);
    integers(&mut bytes, [0]);
    string(&mut bytes, animation);
    integers(&mut bytes, [-1; 4]);
    bytes.extend(plug("", false));
    bytes
}

pub fn progressive() -> Vec<u8> {
    let mut bytes = Vec::new();
    string(&mut bytes, "effect");
    integers(&mut bytes, [0, 0, 3, 3, 3, 3]);
    for i in 0..3 {
        floats(&mut bytes, [i as f32, 1.0, 2.0, 0.0, 1.0, 0.0, 0.5, 0.5]);
    }
    bytes.extend([0u16, 1, 2].into_iter().flat_map(u16::to_le_bytes));
    integers(&mut bytes, [0]);
    bytes
}

pub fn grid() -> Vec<u8> {
    let mut bytes = Vec::new();
    integers(&mut bytes, [45]);
    for row in 0..9 {
        for column in 0..5 {
            floats(
                &mut bytes,
                [column as f32, row as f32, 4.0, 0.0, 0.0, 1.0, 0.5, 0.5],
            );
        }
    }
    integers(&mut bytes, [192]);
    for row in 0..8_u16 {
        for column in 0..4_u16 {
            let index = row * 5 + column;
            bytes.extend(
                [index, index + 1, index + 6, index, index + 6, index + 5]
                    .into_iter()
                    .flat_map(u16::to_le_bytes),
            );
        }
    }
    bytes
}

pub fn dxt() -> Vec<u8> {
    let mut bytes = Vec::new();
    string(&mut bytes, "demo");
    bytes.extend(b"NTF\x03");
    integers(&mut bytes, [4, 4]);
    bytes.extend(b"DXT1");
    integers(&mut bytes, [0]);
    bytes.extend([0, 248, 0, 0, 0, 0, 0, 0]);
    bytes.extend([0; 8]);
    bytes
}
