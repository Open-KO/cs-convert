//! A synthetic client's minimal front end (MAP-190 to MAP-202), every input encoded as the stock client stores it, so
//! that the converter reads it through its real readers and writes the front-end profile. The caller's crate root has
//! the zone fixture as `zone_fixture`.

use std::{fs, path::Path};

use ko_formats::tbl::{Cell, Column};

const LOOK_AT: &[u8] = include_bytes!("../../../ko-formats/fuzz/seed_corpus/n3camera_read/look-at.n3camera");
const SPOT: &[u8] = include_bytes!("../../../ko-formats/fuzz/seed_corpus/n3light_read/spot.n3light");
const MUSIC: &[u8] = include_bytes!("../../../ko-formats/fuzz/seeds/mp3_read/tone-mpeg1.mp3");
const SOUND: &[u8] = include_bytes!("../../../ko-formats/fuzz/seeds/wav_read/pcm16-stereo.wav");

/// The UI table's columns of the front end's windows (MAP-198, 51g §2.4), each with the window's name.
pub const COLUMNS: [(usize, &str); 13] = [
    (27, "message_box"),
    (28, "loading"),
    (54, "loading_elmorad"),
    (55, "loading_karus"),
    (100, "nation_confirm"),
    (119, "login"),
    (120, "world_entry"),
    (121, "character_select"),
    (122, "character_create"),
    (130, "nation_select"),
    (131, "splash"),
    (155, "rename"),
    (179, "loading_event"),
];

/// The UI table's column count in the 1534 layout (51g §2.4).
const UI_COLUMNS: usize = 226;

/// The client path of the layout of front-end window `name`.
pub fn layout_path(name: &str) -> String {
    format!("UI_us/fe_{name}_us.uif")
}

/// The last ID of the synthetic texts table, past every text ID the converter's profiles name.
const TEXTS: i64 = 20_000;

/// The texture every front-end layout draws.
pub const TEXTURE: &str = "UI_us/front.dxt";

/// A text cell.
fn text(value: &str) -> Cell {
    Cell::String(value.as_bytes().to_vec())
}

/// A stock table (51g §1): its column types, row count and rows, then the stock cipher.
fn table(columns: &[Column], rows: &[Vec<Cell>]) -> Vec<u8> {
    let mut bytes = (columns.len() as u32).to_le_bytes().to_vec();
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
                Cell::I32(value) => bytes.extend(value.to_le_bytes()),
                Cell::U32(value) => bytes.extend(value.to_le_bytes()),
                Cell::String(text) => {
                    bytes.extend((text.len() as u32).to_le_bytes());
                    bytes.extend(text);
                }
                other => panic!("no such cell in the front fixture: {other:?}"),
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

/// A row of `columns` whose 1-based cells `numbers` and `texts` give; the others are 0 or empty.
fn row(columns: &[Column], numbers: &[(usize, i64)], texts: &[(usize, &str)]) -> Vec<Cell> {
    columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let at = index + 1;
            if let Some((_, value)) = texts.iter().find(|(named, _)| *named == at) {
                return text(value);
            }
            let value = numbers
                .iter()
                .find(|(named, _)| *named == at)
                .map_or(0, |(_, value)| *value);
            match column {
                Column::I8 => Cell::I8(value as i8),
                Column::U8 => Cell::U8(value as u8),
                Column::I16 => Cell::I16(value as i16),
                Column::I32 => Cell::I32(value as i32),
                Column::U32 => Cell::U32(value as u32),
                Column::String => text(""),
                other => panic!("no such column in the front fixture: {other:?}"),
            }
        })
        .collect()
}

/// The UI resource table: both nation rows name `paths` (one-based column, path).
fn ui_table(paths: &[(usize, String)]) -> Vec<u8> {
    let columns: Vec<Column> = std::iter::once(Column::U32)
        .chain(std::iter::repeat_n(Column::String, UI_COLUMNS - 1))
        .collect();
    let texts: Vec<(usize, &str)> = paths
        .iter()
        .map(|(column, path)| (*column, path.as_str()))
        .collect();
    let rows: Vec<Vec<Cell>> = [1, 2]
        .into_iter()
        .map(|nation| row(&columns, &[(1, nation)], &texts))
        .collect();
    table(&columns, &rows)
}

/// A looks table (51g §2.10) with a row per ID, each a character of the skeleton and clips `rig` (paths without
/// their suffix), its other cells empty or 0 and its opacity 100 percent.
fn looks_table(ids: &[i64], rig: &str) -> Vec<u8> {
    let columns: Vec<Column> = (1..=38)
        .map(|column| match column {
            1 => Column::U32,
            2..=17 => Column::String,
            18..=35 => Column::I32,
            _ => Column::U8,
        })
        .collect();
    let (skeleton, clips) = (format!("{rig}.n3joint"), format!("{rig}.n3anim"));
    let rows: Vec<Vec<Cell>> = ids
        .iter()
        .map(|&id| {
            row(
                &columns,
                &[(1, id), (37, 100), (38, 100)],
                &[(3, &skeleton), (4, &clips)],
            )
        })
        .collect();
    table(&columns, &rows)
}

/// The column types of the stock `Item_Org` table (51g §2.6, 39 columns).
const ITEM_BASE: [Column; 39] = {
    use Column::{I8, I16, I32, String, U8, U32};
    [
        U32, U8, String, String, U32, U8, U32, U32, U32, U32, U8, U8, U8, U8, U8, I16, I16, I16, I16, I16,
        I32, I32, I16, U8, U32, U32, I8, I8, U8, U8, U8, U8, U8, U8, U8, U8, U8, I32, I16,
    ]
};

/// The column types of the stock creation table (51g §2.11, 20 columns).
const CREATION: [Column; 20] = {
    use Column::{I32, String, U32};
    [
        U32, String, I32, I32, I32, I32, I32, I32, U32, U32, U32, U32, U32, U32, U32, U32, U32, U32, U32, U32,
    ]
};

fn string(bytes: &mut Vec<u8>, text: &str) {
    bytes.extend((text.len() as i32).to_le_bytes());
    bytes.extend(text.bytes());
}

/// One layout node record (51f §1.2.1), version 1: its children (each with its type code), then `tail`.
fn node(id: &str, region: [i32; 4], children: &[(i32, Vec<u8>)], tail: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    string(&mut bytes, "");
    bytes.extend((children.len() as i16).to_le_bytes());
    bytes.extend(1_i16.to_le_bytes());
    for (kind, child) in children {
        bytes.extend(kind.to_le_bytes());
        bytes.extend(child);
    }
    string(&mut bytes, id);
    bytes.extend(region.into_iter().flat_map(i32::to_le_bytes));
    // The drag rectangle, the style (no flag) and the role index.
    bytes.extend([0; 16 + 8]);
    for _ in 0..3 {
        string(&mut bytes, "");
    }
    bytes.extend(tail);
    bytes
}

/// The windows' one texture, [`TEXTURE`]: a single opaque red A8R8G8B8 pixel (stored B, G, R, A). It is opaque
/// because the UI blends a picture's alpha by its own alpha: over a transparent clear, a nearly transparent picture
/// leaves no alpha at all, and a capture of the screen then shows nothing drawn.
pub fn picture() -> Vec<u8> {
    let mut bytes = Vec::new();
    string(&mut bytes, "synthetic pixel");
    bytes.extend(b"NTF\x03");
    for word in [1_i32, 1, 21, 0] {
        bytes.extend(word.to_le_bytes());
    }
    bytes.extend([0, 0, 255, 255]);
    bytes
}

/// A window layout `id` covered by one image of the client texture `texture`, so that it draws something.
pub fn pictured_layout(id: &str, texture: &str) -> Vec<u8> {
    let mut image = Vec::new();
    string(&mut image, texture);
    image.extend(
        [0.0_f32, 0.0, 1.0, 1.0, 0.0]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    let picture = node("picture", [0, 0, 64, 48], &[], &image);
    node(id, [0, 0, 64, 48], &[(4, picture)], &[])
}

/// One current-layout joint (51b §2): a two-key position track, then empty rotation, scale and orientation tracks.
fn rig() -> Vec<u8> {
    let mut bytes = Vec::new();
    let floats =
        |bytes: &mut Vec<u8>, values: &[f32]| bytes.extend(values.iter().flat_map(|v| v.to_le_bytes()));
    let integers =
        |bytes: &mut Vec<u8>, values: &[i32]| bytes.extend(values.iter().flat_map(|v| v.to_le_bytes()));
    string(&mut bytes, "root");
    floats(&mut bytes, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
    integers(&mut bytes, &[2, 0]);
    floats(&mut bytes, &[30.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    integers(&mut bytes, &[0, 0, 0, 0]);
    bytes
}

/// A clip table (51b §3) of three one-second clips, as each select rig has (MAP-194).
fn clips() -> Vec<u8> {
    let mut bytes = 3_i32.to_le_bytes().to_vec();
    for name in ["stand", "turn", "pick"] {
        bytes.extend(7_u32.to_le_bytes());
        for value in [0.0_f32, 1.0, 30.0, 0.0, 0.0, 0.0, 0.0, 0.0] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend(0_i32.to_le_bytes());
        bytes.extend([0_u8; 8]);
        string(&mut bytes, name);
    }
    bytes
}

/// The zones table with the select scenes' rows (MAP-191) and the loading variants' (KOP-078), and the zone fixture's
/// files each row needs to convert.
fn zones(root: &Path) {
    use super::zone_fixture as zone;
    use ko_formats::zones::Layout;

    let write = |path: &str, bytes: &[u8]| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    };
    let placement = zone::placement(Layout::Current);
    let shape = {
        let placed = ko_formats::zones::ObjectPlacement::from_slice(&placement).unwrap();
        placement[placed.objects[0].shape_bytes.clone()].to_vec()
    };
    for (file, bytes) in [
        // The select scenes' zones (MAP-191) and those the loading variants name (KOP-078).
        (
            "data/Zones.tbl",
            zone::conversion_table_with_rows(
                &[10000, 10001, 810, 820, 830, 840, 870].map(|id| (id, "sample", "", 12)),
            ),
        ),
        ("data/Sound.tbl", zone::sound_table(&[5, 6, 8, 9])),
        ("fixture/sample.gtd", zone::conversion_terrain()),
        ("fixture/sample.opd", placement.clone()),
        ("fixture/sample.opdext", zone::conversion_extra()),
        ("fixture/sample.opdsub", zone::effects(Layout::Current)),
        ("fixture/flame.fxb", zone::empty_bundle()),
        ("fixture/sample.n3sky", zone::sky()),
        ("fixture/sample.glo", zone::lights()),
        ("fixture/conversion.flag", zone::conversion_flags()),
        ("fixture/minimap.dxt", zone::dxt()),
        ("misc/flag/fabric.dxt", zone::dxt()),
        ("fixture/sample.n3shape", shape),
    ] {
        write(file, &bytes);
    }
    for path in [ko_formats::zones::SNOW_TEXTURE]
        .into_iter()
        .chain(ko_formats::zones::PETAL_TEXTURES)
    {
        write(path, &zone::dxt());
    }
    for i in 0..10 {
        write(&format!("fixture/texture-{i}.tga"), &zone::tga());
    }
}

/// Writes the front end into the client folder `root`: the UI table naming a layout per front-end window (each a
/// window covered by one picture of [`TEXTURE`]), the texts, the zones table with the select scenes' rows and their
/// terrain, the select scenes' camera paths and lights, the select rigs with their three clips, the front end's
/// music and splash sound, and the player looks rows the front-end profile checks.
pub fn write(root: &Path) {
    let write = |path: &str, bytes: &[u8]| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    };
    let paths: Vec<(usize, String)> = COLUMNS
        .iter()
        .map(|&(column, name)| (column, layout_path(name).replace('/', "\\")))
        .collect();
    write("Data/uis_us.tbl", &ui_table(&paths));
    for (_, name) in COLUMNS {
        write(
            &layout_path(name),
            &pictured_layout(name, &TEXTURE.replace('/', "\\")),
        );
    }
    write(TEXTURE, &picture());
    // A text for every ID the profiles the front-end run writes may name (the controls' messages, for one), so that
    // the package's profile loads.
    let texts = [Column::U32, Column::String];
    let rows: Vec<Vec<Cell>> = (0..=TEXTS)
        .map(|id| row(&texts, &[(1, id)], &[(2, "Synthetic")]))
        .collect();
    write("Data/Texts_us.tbl", &table(&texts, &rows));
    // The creation rows (51g §2.11), keyed race × 10,000 + class, give the nations (nation 1 by race 1, nation 2 by
    // race 11); they convert with the item tables, here without items.
    write("Data/Item_Org_us.tbl", &table(&ITEM_BASE, &[]));
    let creation: Vec<Vec<Cell>> = [10_101, 110_201]
        .into_iter()
        .map(|key| row(&CREATION, &[(1, key)], &[(2, "Synthetic race")]))
        .collect();
    write("Data/NewChrValue.tbl", &table(&CREATION, &creation));
    zones(root);
    for nation in ["ka", "el"] {
        for name in [
            "lording",
            "center_left",
            "center_right",
            "left_center",
            "right_center",
            "left_right",
            "right_left",
        ] {
            write(
                &format!("ChrSelect/Data/{nation}_{name}_camera.n3camera"),
                LOOK_AT,
            );
        }
        for slot in 0..2 {
            write(&format!("ChrSelect/{nation}_light_{slot}.n3light"), SPOT);
        }
    }
    for race in ["ka_at", "ka_tu", "ka_wt", "ka_pu", "el_ba", "el_rm", "el_rf"] {
        write(&format!("ChrSelect/upc_{race}.n3joint"), &rig());
        write(&format!("ChrSelect/upc_{race}.n3anim"), &clips());
    }
    write("Snd/intro_sound.mp3", MUSIC);
    write("Snd/bless.wav", SOUND);
    write(
        "Data/upc_DefaultLooks.tbl",
        &looks_table(&[1, 2, 3, 4, 5, 11, 12, 13], "ChrSelect\\upc_ka_at"),
    );
}
