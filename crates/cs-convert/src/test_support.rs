//! TST-007 fixtures (Q-1545): synthetic stock files in a temporary client folder, encoded as the stock client stores
//! them, so that unit tests read them back through the real readers and convert them in process.

use std::{collections::BTreeMap, fs, path::Path};

use ko_formats::tbl::{Cell, Column};

use crate::{
    index::ClientIndex,
    plugin::{ConversionContext, ErasedParsed, RegisteredFormat, Registry, TextureUse},
    report::{Report, RunOptions},
    writer::Package,
};

/// A stock table file (51g §1): column count and types, row count and rows, with the stock XOR cipher applied.
pub(crate) fn tbl(columns: &[Column], rows: &[Vec<Cell>]) -> Vec<u8> {
    ko_formats::tbl::obfuscate(table_fields(columns, rows))
}

/// A table in the later container (51g §1.5): its five leading bytes, then the layout of `tbl`, framed by the
/// container's synthetic-fixture encoder.
pub(crate) fn later_tbl(columns: &[Column], rows: &[Vec<Cell>]) -> Vec<u8> {
    let mut plain = vec![0; ko_formats::later::TABLE_HEADER];
    plain.extend(table_fields(columns, rows));
    ko_formats::later::wrap_table(&plain)
}

/// A table's 51g §1.3 layout, before any container.
fn table_fields(columns: &[Column], rows: &[Vec<Cell>]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend((columns.len() as u32).to_le_bytes());
    for column in columns {
        bytes.extend((*column as u32).to_le_bytes());
    }
    bytes.extend((rows.len() as u32).to_le_bytes());
    for row in rows {
        assert_eq!(row.len(), columns.len(), "row width");
        for cell in row {
            match cell {
                Cell::I8(value) => bytes.extend(value.to_le_bytes()),
                Cell::U8(value) => bytes.extend(value.to_le_bytes()),
                Cell::I16(value) => bytes.extend(value.to_le_bytes()),
                Cell::U16(value) => bytes.extend(value.to_le_bytes()),
                Cell::I32(value) => bytes.extend(value.to_le_bytes()),
                Cell::U32(value) => bytes.extend(value.to_le_bytes()),
                Cell::String(value) => {
                    bytes.extend((value.len() as u32).to_le_bytes());
                    bytes.extend(value);
                }
                Cell::F32(value) => bytes.extend(value.to_le_bytes()),
                Cell::F64(value) => bytes.extend(value.to_le_bytes()),
                Cell::I64(value) => bytes.extend(value.to_le_bytes()),
            }
        }
    }
    bytes
}

/// The column types of the stock `Item_Org` table (51g §2.6, 39 columns).
pub(crate) const ITEM_BASE: [Column; 39] = {
    use Column::{I8, I16, I32, String, U8, U32};
    [
        U32, U8, String, String, U32, U8, U32, U32, U32, U32, U8, U8, U8, U8, U8, I16, I16, I16, I16, I16,
        I32, I32, I16, U8, U32, U32, I8, I8, U8, U8, U8, U8, U8, U8, U8, U8, U8, I32, I16,
    ]
};

/// The column types of a stock `Item_Ext` table (51g §2.7, 53 columns).
pub(crate) const ITEM_EXTENSION: [Column; 53] = {
    use Column::{I16, String, U8, U32};
    [
        U32, String, U32, String, U32, U32, U32, U8, I16, I16, I16, I16, I16, I16, I16, I16, I16, I16, I16,
        I16, I16, U8, U8, U8, U8, U8, U8, U8, U8, U8, I16, I16, I16, I16, I16, I16, I16, I16, I16, I16, I16,
        I16, I16, U32, U32, I16, I16, I16, I16, I16, I16, I16, I16,
    ]
};

/// A stock bundle (51e §1) of one part of `kind` (1 particle, 2 billboard) with type version `version`, common
/// version 2 and the given source blend factor; render flags 0x1fc7 include the unknown bit 0x800.
pub(crate) fn fx_bundle(kind: u8, version: u8, blend: u32) -> Vec<u8> {
    let floats =
        |bytes: &mut Vec<u8>, values: &[f32]| bytes.extend(values.iter().flat_map(|v| v.to_le_bytes()));
    let mut bytes = 0_i32.to_le_bytes().to_vec();
    floats(&mut bytes, &[12.0, 3.0]);
    bytes.push(1);
    bytes.extend(u32::from(kind).to_le_bytes());
    floats(&mut bytes, &[0.25]);
    bytes.extend([version, 2]);
    floats(&mut bytes, &[11.0]);
    bytes.push(kind);
    floats(&mut bytes, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
    bytes.push(1);
    floats(&mut bytes, &[10.0, 11.0, 12.0]);
    bytes.extend(u32::from(kind == 2).to_le_bytes());
    floats(&mut bytes, &[16.0]);
    let mut texture = [0; 260];
    texture[..8].copy_from_slice(b"fx/frame");
    bytes.extend(texture);
    bytes.extend(blend.to_le_bytes());
    bytes.extend(9_u32.to_le_bytes());
    floats(&mut bytes, &[0.5, 0.75]);
    bytes.extend(0x1fc7_u32.to_le_bytes());
    match kind {
        1 => {
            bytes.extend(8_u32.to_le_bytes());
            floats(&mut bytes, &[0.5, 1.0, 2.0]);
            floats(&mut bytes, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 0.25]);
            bytes.extend([0; 8]);
            floats(&mut bytes, &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
            bytes.push(1);
            bytes.extend(1_u32.to_le_bytes());
            bytes.extend(0x8012_3456_u32.to_le_bytes());
            bytes.push(0);
        }
        _ => {
            bytes.extend(1_u32.to_le_bytes());
            floats(&mut bytes, &[2.0, 3.0]);
            bytes.push(1);
            floats(&mut bytes, &[0.5]);
        }
    }
    bytes.extend(99_u32.to_le_bytes());
    bytes.extend([0; 6 * 4]);
    bytes
}

/// A stock effect table (51e §5.1, `fx.tbl`) of rows (number, bundle file).
pub(crate) fn fx_table(rows: &[(u32, &str)]) -> Vec<u8> {
    let columns = [
        Column::U32,
        Column::String,
        Column::String,
        Column::I32,
        Column::U8,
    ];
    let rows: Vec<Vec<Cell>> = rows
        .iter()
        .map(|&(id, bundle)| {
            vec![
                Cell::U32(id),
                text("synthetic effect"),
                text(bundle),
                Cell::I32(0),
                Cell::U8(0),
            ]
        })
        .collect();
    tbl(&columns, &rows)
}

/// A stock table of `columns` whose rows set the given 1-based numeric cells; the others are 0 or empty.
pub(crate) fn sparse_tbl(columns: &[Column], rows: &[&[(usize, i64)]]) -> Vec<u8> {
    let rows: Vec<Vec<Cell>> = rows
        .iter()
        .map(|cells| {
            columns
                .iter()
                .enumerate()
                .map(|(index, column)| {
                    let value = cells
                        .iter()
                        .find(|(named, _)| *named == index + 1)
                        .map_or(0, |(_, value)| *value);
                    match column {
                        Column::I8 => Cell::I8(i8::try_from(value).unwrap()),
                        Column::U8 => Cell::U8(u8::try_from(value).unwrap()),
                        Column::I16 => Cell::I16(i16::try_from(value).unwrap()),
                        Column::U16 => Cell::U16(u16::try_from(value).unwrap()),
                        Column::I32 => Cell::I32(i32::try_from(value).unwrap()),
                        Column::U32 => Cell::U32(u32::try_from(value).unwrap()),
                        Column::String => text(""),
                        Column::F32 => Cell::F32(value as f32),
                        Column::F64 => Cell::F64(value as f64),
                        Column::I64 => Cell::I64(value),
                    }
                })
                .collect()
        })
        .collect();
    tbl(columns, &rows)
}

/// A string cell.
pub(crate) fn text(value: &str) -> Cell {
    Cell::String(value.as_bytes().to_vec())
}

/// `--client` takes the client folder only: the one that holds `KnightOnLine.exe`. Writes a synthetic program there
/// (a short made-up marker, not a real program) for a client folder given to `cli::run`.
pub(crate) fn write_program(client: &Path) {
    fs::create_dir_all(client).unwrap();
    fs::write(client.join("KnightOnLine.exe"), b"synthetic test program\0").unwrap();
}

/// A temporary stock client folder.
pub(crate) struct Client(tempfile::TempDir);

impl Client {
    pub(crate) fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    pub(crate) fn root(&self) -> &Path {
        self.0.path()
    }

    /// Writes `bytes` at the client-relative `path`, creating its folders.
    pub(crate) fn file(&self, path: &str, bytes: impl AsRef<[u8]>) -> &Self {
        let path = self.root().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
        self
    }

    pub(crate) fn index(&self) -> ClientIndex {
        ClientIndex::build(self.root()).unwrap()
    }
}

/// Parsed client files by index key, as a conversion run holds them.
#[derive(Default)]
pub(crate) struct Parsed(pub(crate) BTreeMap<String, ErasedParsed>);

impl Parsed {
    /// Reads `path` through `format`'s registered reader.
    pub(crate) fn read(
        &mut self,
        index: &ClientIndex,
        format: &dyn RegisteredFormat,
        path: &str,
    ) -> &mut Self {
        let key = index.lookup(path).unwrap().key().to_owned();
        let parsed = format.read(&key, index.open(path).unwrap()).unwrap();
        self.0.insert(key, parsed);
        self
    }

    /// Calls `run` with a conversion context over the earlier reads, as a run builds it.
    pub(crate) fn with_context<R>(
        &self,
        index: &ClientIndex,
        texture_uses: &BTreeMap<&str, TextureUse>,
        package: Option<&Package>,
        run: impl FnOnce(&ConversionContext<'_>) -> R,
    ) -> R {
        let options = RunOptions::default();
        run(&ConversionContext {
            index,
            parsed: &self.0,
            texture_uses,
            options: &options,
            package,
            unresolved: None,
        })
    }

    /// Converts the parsed `path` with `format`, as a run does, with the earlier reads and the given texture uses.
    pub(crate) fn convert(
        &self,
        index: &ClientIndex,
        format: &dyn RegisteredFormat,
        path: &str,
        texture_uses: &BTreeMap<&str, TextureUse>,
    ) -> crate::plugin::FormatResult<(crate::plugin::Converted, Vec<String>)> {
        let key = index.lookup(path).unwrap().key();
        self.with_context(index, texture_uses, None, |context| {
            format.convert(key, &self.0[key], context)
        })
    }
}

/// Every stock format the `cs-convert` binary registers, covering a full client.
pub(crate) fn registry() -> Registry {
    let mut registry = Registry::default();
    registry.cover_all_by_default();
    crate::mesh::register(&mut registry).unwrap();
    crate::terrain::register(&mut registry).unwrap();
    crate::effect::register(&mut registry).unwrap();
    crate::cli::audio::register_audio(&mut registry).unwrap();
    registry.register(crate::texture::TextureFormat).unwrap();
    registry.register(crate::skeleton::SkeletonFormat).unwrap();
    registry.register(crate::animation::AnimationFormat).unwrap();
    registry.register(crate::character::CharacterFormat).unwrap();
    registry.register(crate::looks::LooksFormat).unwrap();
    registry.register(crate::part::PartFormat).unwrap();
    registry.register(crate::plug::PlugFormat).unwrap();
    registry
        .register(crate::skeletal_plug::SkeletalPlugFormat)
        .unwrap();
    registry.register(crate::skin::CollisionSkinFormat).unwrap();
    registry.register(crate::skin::SkinSetFormat).unwrap();
    registry.register(crate::sky::SkyFormat).unwrap();
    crate::layout::register(&mut registry).unwrap();
    registry.register(crate::strings::StringsFormat).unwrap();
    registry.register(crate::collision::CollisionFormat).unwrap();
    registry
        .register(crate::shape::ShapeFormat::with_part_meshes(
            crate::shape::ProgressivePartMeshes,
        ))
        .unwrap();
    registry
}

/// A default conversion run of the whole client, in process, on one thread.
pub(crate) fn convert(client: &Client) -> (Package, Report) {
    convert_with(client, RunOptions::default())
}

/// A conversion run of the whole client with `options`, in process, on one thread.
pub(crate) fn convert_with(client: &Client, options: RunOptions) -> (Package, Report) {
    crate::pipeline::run(
        &client.index(),
        &registry(),
        std::num::NonZeroUsize::new(1),
        options,
        None,
    )
    .unwrap()
}

/// Stock character file pieces (51b): a length-prefixed string, a key track, a joint record and a clip record.
pub(crate) mod n3 {
    pub(crate) fn floats(bytes: &mut Vec<u8>, values: &[f32]) {
        bytes.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    }

    pub(crate) fn string(bytes: &mut Vec<u8>, text: &[u8]) {
        bytes.extend((text.len() as i32).to_le_bytes());
        bytes.extend(text);
    }

    /// A key track (51b §2.2): count, then (when not empty) the quaternion flag, the rate and the keys.
    pub(crate) fn track<const N: usize>(rate: f32, keys: &[[f32; N]]) -> Vec<u8> {
        let mut bytes = (keys.len() as i32).to_le_bytes().to_vec();
        if !keys.is_empty() {
            bytes.extend(u32::from(N == 4).to_le_bytes());
            floats(&mut bytes, &[rate]);
            for key in keys {
                floats(&mut bytes, key);
            }
        }
        bytes
    }

    pub(crate) fn empty() -> Vec<u8> {
        track::<3>(0.0, &[])
    }

    /// A joint record (51b §2): name, rest position, rotation and scale, the tracks, then the child count.
    pub(crate) fn joint(
        bytes: &mut Vec<u8>,
        name: &[u8],
        [position, scale]: [[f32; 3]; 2],
        rotation: [f32; 4],
        tracks: [Vec<u8>; 4],
        children: i32,
    ) {
        string(bytes, name);
        floats(bytes, &position);
        floats(bytes, &rotation);
        floats(bytes, &scale);
        for track in tracks {
            bytes.extend(track);
        }
        bytes.extend(children.to_le_bytes());
    }

    /// A clip record (51b §3): an ignored word; start, end, rate, trail start and end, sound frames, blend time;
    /// the blend flags; the hit frames; the name.
    pub(crate) fn clip(bytes: &mut Vec<u8>, values: [f32; 8], flags: i32, hit: [f32; 2], name: &[u8]) {
        bytes.extend(7_u32.to_le_bytes());
        floats(bytes, &values);
        bytes.extend(flags.to_le_bytes());
        floats(bytes, &hit);
        string(bytes, name);
    }
}

/// The synthetic stock character files the binary's character tests use.
#[allow(dead_code)]
#[path = "../tests/character_fixture/mod.rs"]
pub(crate) mod character_fixture;

/// The synthetic stock zone files, where the front fixture finds them.
pub(crate) use crate::zone::zone_fixture;

/// The synthetic stock front end the studio's front-end previews use.
#[path = "../tests/front_fixture/mod.rs"]
pub(crate) mod front_fixture;

/// `RunOptions` converting every file of the client, referenced or not.
pub(crate) fn all() -> RunOptions {
    RunOptions {
        all: true,
        ..RunOptions::default()
    }
}

/// CONV-016: a pack's index form, for [`pack`].
#[derive(Clone, Copy)]
pub(crate) enum PackForm {
    A,
    B,
}

/// CONV-016: a synthetic pack of `folder` under `root`: `<folder>/<folder>.hdr` in `form`, indexing `entries` (name
/// below the folder, bytes), and `<folder>/<folder>.src` holding their bytes one after another.
pub(crate) fn pack(root: &Path, folder: &str, form: PackForm, entries: &[(&str, &[u8])]) {
    let mut index = match form {
        PackForm::A => (entries.len() as u32).to_le_bytes().to_vec(),
        PackForm::B => [200_000_u32.to_le_bytes(), 0x0102_0304_u32.to_le_bytes()].concat(),
    };
    let mut src = Vec::new();
    for (name, bytes) in entries {
        match form {
            PackForm::A => index.extend((name.len() as u32).to_le_bytes()),
            PackForm::B => index.extend((name.len() as u16).to_le_bytes()),
        }
        index.extend(name.as_bytes());
        index.extend((src.len() as u32).to_le_bytes());
        index.extend((bytes.len() as u32).to_le_bytes());
        src.extend(*bytes);
    }
    let dir = root.join(folder);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{folder}.hdr")), index).unwrap();
    fs::write(dir.join(format!("{folder}.src")), src).unwrap();
}

/// A layout file (51f §1.2) of node version 3: a root window over `[0, 0, 100, 100]` holding a frame bar (type 17)
/// and a Flash movie (type 18) whose region is inverted.
pub(crate) fn version_3_layout() -> Vec<u8> {
    fn string(bytes: &mut Vec<u8>, text: &str) {
        bytes.extend((text.len() as i32).to_le_bytes());
        bytes.extend(text.bytes());
    }
    fn node(id: &str, region: [i32; 4], children: &[(i32, Vec<u8>)], tail: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        string(&mut bytes, "");
        bytes.extend((children.len() as i16).to_le_bytes());
        bytes.extend(3_i16.to_le_bytes());
        for (kind, child) in children {
            bytes.extend(kind.to_le_bytes());
            bytes.extend(child);
        }
        string(&mut bytes, id);
        bytes.extend(region.into_iter().flat_map(i32::to_le_bytes));
        bytes.extend([0; 24]);
        for _ in 0..3 {
            string(&mut bytes, "");
        }
        bytes.extend(0_i16.to_le_bytes());
        bytes.push(0);
        bytes.extend(tail);
        bytes
    }
    let mut flash = 0_u32.to_le_bytes().to_vec();
    string(&mut flash, "ui\\movie.swf");
    flash.extend([0.0_f32, 0.0, 1.0, 1.0].into_iter().flat_map(f32::to_le_bytes));
    node(
        "base",
        [0, 0, 100, 100],
        &[
            (17, node("frame", [10, 10, 90, 20], &[], &[])),
            (18, node("movie", [60, 40, 20, 30], &[], &flash)),
        ],
        &[],
    )
}

/// A texture (51a §1.2) of version 7 (51a §1.11): a 4 × 4 DXT1 header and 8 bytes standing for encrypted pixels.
pub(crate) fn version_7_texture() -> Vec<u8> {
    let mut bytes = 0_i32.to_le_bytes().to_vec();
    bytes.extend(b"NTF\x07");
    bytes.extend(4_i32.to_le_bytes());
    bytes.extend(4_i32.to_le_bytes());
    bytes.extend(b"DXT1");
    bytes.extend(0_i32.to_le_bytes());
    bytes.extend([0x5a; 8 + 8]);
    bytes
}

/// A file in the later table container (51g §1.5): its magic, the plain length big-endian, then whole 8-byte blocks
/// of arbitrary bytes.
pub(crate) fn later_container_table() -> Vec<u8> {
    let mut bytes = ko_formats::tbl::LATER_MAGIC.to_vec();
    bytes.extend(12_u32.to_be_bytes());
    bytes.extend([0x3c; 16]);
    bytes
}
