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
            }
        }
    }
    let mut key = 0x0816_u16;
    for byte in &mut bytes {
        *byte ^= (key >> 8) as u8;
        key = key
            .wrapping_add(u16::from(*byte))
            .wrapping_mul(0x6081)
            .wrapping_add(0x1608);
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

/// `RunOptions` converting every file of the client, referenced or not.
pub(crate) fn all() -> RunOptions {
    RunOptions {
        all: true,
        ..RunOptions::default()
    }
}
