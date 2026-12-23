//! CONV-066 to CONV-068 on synthetic clients: looks files, the character data and its model, a look dressed with the
//! engine's shared dresser (ENG-165) with its items converted on demand, the Character tab driven headless through
//! the window's frames (its dressed subject, clip controls and "what was used"), and `cs-convert character`'s errors.
//! Every stock file is built here through the stock layouts (51b, 51g) and read back through the real readers.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use cs_tool_shell::{Context, HeadlessPlatform, Theme};
use cs_ui::{
    draw::UiDrawList,
    input::{CursorPosition, MouseButtonState, UiInput},
};
use cs_viewer::{
    ClipStatus, Subject, ViewportError,
    dressing::{
        ChosenEffect, ChosenPart, ChosenPlug, ChosenVisual, DressingResult, EmptyReason, EmptySlot, Hand,
        Origin, SlotName, UnloadableGlow,
    },
};
use cs_world::effects::glow::WeaponVisuals;
use ko_formats::tbl::{Cell, Column};

use super::*;
use crate::{
    studio::{
        Cancel, SourceKind, Studio, Workspace,
        tests::fingerprinted_client,
        window::{
            Action, CHARACTER_TAB, CharacterAction, StudioWindow,
            character::{ClipTarget, DataState, DressState},
        },
    },
    test_support::{
        ITEM_BASE, ITEM_EXTENSION, character_fixture as fixture, fx_bundle, fx_table, n3, tbl, text,
    },
};

/// The synthetic item numbers.
const GREATSWORD: u32 = 210_001_000;
const TUNIC: u32 = 206_001_000;
const ROBE: u32 = 206_002_000;
const ELMORAD_SWORD: u32 = 310_001_000;
const CAPE: u32 = 207_001_000;
/// The two-handed sword's stance idle A as the converter binds it (51b §8.2: clip 50).
const STANCE: &str = "stance_idle_sword_2h_0";
/// The equipment slots of the converter's profile (ITM-030).
const RIGHT_HAND: u8 = 5;
const UPPER: u8 = 4;

/// A stock table row of `columns`: the given 1-based numeric and text cells, the others 0 or empty.
fn row(columns: &[Column], numbers: &[(usize, i64)], texts: &[(usize, &str)]) -> Vec<Cell> {
    columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let number = index + 1;
            if let Some((_, value)) = texts.iter().find(|(at, _)| *at == number) {
                return text(value);
            }
            let value = numbers
                .iter()
                .find(|(at, _)| *at == number)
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
}

fn write(root: &Path, path: &str, bytes: impl AsRef<[u8]>) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// A client a scan settles as ko1534 (CONV-052), with the character data CONV-066 reads (51g §2.6, §2.7, §2.10,
/// §2.11): a player looks row for each race (bodies 1 to 4 and 11 to 13, as the races table names them) on one
/// skeleton with an animation table of 51 clips (51b §3, so
/// the two-handed sword's stance idle A, clip 50, is there) and an upper part; creation rows for race 1 class 101
/// and race 11 class 201; five base items: a two-handed sword of kind 22 for race 1's warriors with variants +0 to +3
/// and its plug present, a body item for anyone whose part is present for body 1, a robe for rogues whose part is
/// absent, a sword for race 11 and a cape for the cloak slot. The parts and the plug are the stock character fixtures
/// (51b). It has no front end.
pub(crate) fn character_client(root: &Path) {
    character_client_with(root, &[]);
}

/// The synthetic client of [`character_client`] with the base rows `extra` too (number, numeric cells).
fn character_client_with(root: &Path, extra: &[(u32, Vec<(usize, i64)>)]) {
    fingerprinted_client(root);
    // Base rows: 1 number, 2 extension table (255: none), 3 name, 7 model resource, 11 kind, 13 wear position, 14 race,
    // 15 class requirement (1 the warriors, 2 the rogues).
    let items = [
        (
            GREATSWORD,
            "Synthetic greatsword",
            vec![(2, 0), (7, 50_860_000), (11, 22), (13, 3), (14, 1), (15, 1)],
        ),
        (
            TUNIC,
            "Synthetic tunic",
            vec![(2, 255), (7, 20_100_100), (11, 210), (13, 5)],
        ),
        (
            ROBE,
            "Synthetic robe",
            vec![(2, 255), (7, 20_100_200), (11, 210), (13, 5), (15, 2)],
        ),
        (
            ELMORAD_SWORD,
            "Synthetic other sword",
            vec![(2, 255), (11, 21), (13, 1), (14, 11)],
        ),
        // Wear position 13: the client's cloak slot.
        (CAPE, "Synthetic cape", vec![(2, 255), (11, 210), (13, 13)]),
    ];
    let rows: Vec<Vec<Cell>> = items
        .iter()
        .map(|(id, name, cells)| (*id, *name, cells))
        .chain(extra.iter().map(|(id, cells)| (*id, "Synthetic weapon", cells)))
        .map(|(id, name, cells)| {
            let mut numbers = cells.clone();
            numbers.push((1, i64::from(id)));
            row(&ITEM_BASE, &numbers, &[(3, name)])
        })
        .collect();
    write(root, "data/item_org_us.tbl", tbl(&ITEM_BASE, &rows));
    // Extension table 0: variants 0 to 3, of attribute 0 (upgrades 0 to 3, MAP-323).
    let variants: Vec<Vec<Cell>> = (0..4).map(|id| row(&ITEM_EXTENSION, &[(1, id)], &[])).collect();
    write(root, "data/item_ext_0_us.tbl", tbl(&ITEM_EXTENSION, &variants));
    // Player looks rows for every race (51g §2.10): a label, the skeleton, the animation table and the upper part.
    let mut looks_columns = [Column::U32; 38];
    for (index, column) in looks_columns.iter_mut().enumerate().skip(1) {
        *column = match index {
            1..=16 => Column::String,
            17..=34 => Column::I32,
            _ => Column::U8,
        };
    }
    let looks: Vec<Vec<Cell>> = [1, 2, 3, 4, 11, 12, 13]
        .map(|id| {
            row(
                &looks_columns,
                &[(1, id), (36, 0), (37, 100), (38, 100)],
                &[
                    (2, "synthetic player"),
                    (3, "Demo\\Rig.N3Joint"),
                    (4, "Demo\\Moves.N3Anim"),
                    (5, "Demo\\Torso.N3CPart"),
                ],
            )
        })
        .into();
    write(root, "data/upc_defaultlooks.tbl", tbl(&looks_columns, &looks));
    // A root with two children, as the part fixtures' skins weigh three joints.
    let mut rig = Vec::new();
    for (name, children) in [(b"root".as_slice(), 2), (b"first", 0), (b"second", 0)] {
        n3::joint(
            &mut rig,
            name,
            [[0.0; 3], [1.0; 3]],
            [0.0, 0.0, 0.0, 1.0],
            std::array::from_fn(|_| n3::empty()),
            children,
        );
    }
    write(root, "demo/rig.n3joint", rig);
    let mut moves = 51_i32.to_le_bytes().to_vec();
    for clip in 0..51 {
        n3::clip(
            &mut moves,
            [0.0, 4.0, 30.0, 0.0, 0.0, 0.0, 0.0, 0.25],
            0,
            [0.0; 2],
            format!("move {clip}").as_bytes(),
        );
    }
    write(root, "demo/moves.n3anim", moves);
    write(root, "demo/torso.n3cpart", fixture::part());
    write(root, "demo/body.n3cskins", fixture::skins());
    write(root, "demo/base.dxt", fixture::dxt());
    write(root, "demo/alternate.dxt", fixture::dxt());
    write(root, "demo/blade.n3pmesh", fixture::progressive());
    // Creation rows (51g §2.11): key race × 10,000 + class, the race's name.
    let creation_columns = {
        use Column::{I32, String, U32};
        [
            U32, String, I32, I32, I32, I32, I32, I32, U32, U32, U32, U32, U32, U32, U32, U32, U32, U32, U32,
            U32,
        ]
    };
    let creation: Vec<Vec<Cell>> = [(10_101, "Synthetic race one"), (110_201, "Synthetic race eleven")]
        .map(|(key, name)| row(&creation_columns, &[(1, key)], &[(2, name)]))
        .into();
    write(root, "data/newchrvalue.tbl", tbl(&creation_columns, &creation));
    // The texts table: the warrior class's name (text 1420).
    let texts = [Column::U32, Column::String];
    write(
        root,
        "data/texts_us.tbl",
        tbl(&texts, &[row(&texts, &[(1, 1420)], &[(2, "Synthetic warrior")])]),
    );
    // The two-handed sword's plug and the tunic's part for body 1; nothing for the robe.
    write(
        root,
        "item/5_0860_00_0.n3cplug",
        fixture::plug("Demo\\Blade.N3PMesh", false),
    );
    write(root, "item/2_0101_10_0.n3cpart", fixture::part());
}

/// The synthetic client's character data, converted into `out`.
fn model_of(client: &Path, out: &Path) -> CharacterModel {
    let registry = crate::stock_registry().unwrap();
    let tables = convert_tables(&registry, client, None, out, Default::default());
    let package = tables.package.unwrap_or_else(|| panic!("{:?}", tables.report));
    CharacterModel::read(&package).unwrap()
}

fn look_of(client: &Path) -> Look {
    let mut look = Look::new(client.to_owned(), 1, 101);
    look.face = 2;
    look.hair = 1;
    look.equip = vec![
        Equip {
            slot: "upper".into(),
            item: TUNIC,
        },
        Equip {
            slot: "right_hand".into(),
            item: GREATSWORD + 3,
        },
    ];
    look.clips = vec!["idle_none_0".into()];
    look
}

/// CONV-067: a look saves to TOML with its fields always in one order and loads back the same; the same look saves
/// to the same bytes.
#[test]
fn conv_067_a_look_round_trips() {
    let temp = tempfile::tempdir().unwrap();
    let look = look_of(Path::new("/clients/synthetic"));
    let text = look.to_toml().unwrap();
    assert_eq!(
        text,
        "format = 1\nsource = \"/clients/synthetic\"\nrace = 1\nclass = 101\nface = 2\nhair = 1\nclips = [\"idle_none_0\"]\n\n\
         [[equip]]\nslot = \"upper\"\nitem = 206001000\n\n[[equip]]\nslot = \"right_hand\"\nitem = 210001003\n"
    );
    assert_eq!(Look::parse(&text).unwrap(), look);
    let path = temp.path().join("looks/one.toml");
    look.save(&path).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    assert_eq!(Look::load(&path).unwrap(), look);
    // Face, hair, clips and equipment may be left out.
    let bare = Look::parse("format = 1\nsource = \"c\"\nrace = 1\nclass = 101\n").unwrap();
    assert_eq!(bare, Look::new(PathBuf::from("c"), 1, 101));
    // A look is never saved inside its source.
    let source = temp.path().join("client");
    fs::create_dir_all(&source).unwrap();
    let inside = Look::new(source.clone(), 1, 101).save(&source.join("look.toml"));
    assert!(matches!(inside, Err(LookError::Read(why)) if why.contains("inside its source")));
}

/// CONV-067: a look is read strictly; each refusal names what is wrong.
#[test]
fn conv_067_a_look_is_read_strictly() {
    let base = "source = \"c\"\nrace = 1\nclass = 101\n";
    let parse = |text: &str| Look::parse(text).unwrap_err();
    assert_eq!(
        parse(&format!("format = 2\n{base}")),
        LookError::Format("2".into())
    );
    assert_eq!(parse(base), LookError::Format("missing".into()));
    assert!(Look::parse(&format!("format = 1\n{base}")).is_ok());
    let unknown = parse(&format!("format = 1\n{base}colour = 3\n"));
    assert!(
        matches!(&unknown, LookError::Field(why) if why.contains("colour")),
        "{unknown}"
    );
    let missing = parse("format = 1\nsource = \"c\"\nrace = 1\n");
    assert!(
        matches!(&missing, LookError::Field(why) if why.contains("class")),
        "{missing}"
    );
    let equip = |slots: &[(&str, u32)]| {
        let mut text = format!("format = 1\n{base}");
        for (slot, item) in slots {
            text += &format!("[[equip]]\nslot = \"{slot}\"\nitem = {item}\n");
        }
        text
    };
    let slot = parse(&equip(&[("tail", 1000)]));
    assert_eq!(slot, LookError::UnknownSlot("tail".into()));
    assert!(slot.to_string().contains("right_hand"), "{slot}");
    assert_eq!(
        parse(&equip(&[("upper", 1000), ("upper", 2000)])),
        LookError::DuplicateSlot("upper".into())
    );
    assert_eq!(parse(&equip(&[("upper", 0)])), LookError::NoItem("upper".into()));
    assert!(matches!(
        parse(&format!("format = 1\n{base}clips = [\"a\", \"a\"]\n")),
        LookError::Clip(_)
    ));
    assert!(matches!(parse("format = 1\nrace = "), LookError::Read(_)));
}

/// CONV-066: the synthetic client's model. The races and classes for players come from the creation rows, names from
/// the converted texts; a slot lists its items with the may-wear filter by default and every item with the switch;
/// the search takes names and numbers; an item with variants lists +0 to the highest the tables hold, named by the
/// converted upgraded-name format; an item whose part or plug the client lacks is noted.
#[test]
fn conv_066_the_model_lists_items_by_slot_with_may_wear_and_variants() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    character_client(&client);
    let model = model_of(&client, &temp.path().join("out"));

    // The body: races 1 and 11 of nations 1 and 2, the classes their lines allow, the create screen's numbers.
    assert_eq!(
        model.races.iter().map(|race| race.id).collect::<Vec<_>>(),
        [1, 2, 3, 4, 11, 12, 13]
    );
    assert_eq!(model.race(1).unwrap().name, "Synthetic race one");
    assert_eq!(model.class(101).unwrap().name, "Synthetic warrior");
    let classes: Vec<u16> = model.classes_of(1).iter().map(|class| class.id).collect();
    assert_eq!(classes, [101, 105, 106]);
    assert!(model.classes_of(2).is_empty());
    assert!(model.allowed(11, 201) && !model.allowed(1, 201));
    assert_eq!(
        (
            model.race(1).unwrap().face_count,
            model.race(1).unwrap().hair_count
        ),
        (4, 3)
    );
    assert_eq!(model.looks_of(1, 101), Some(1));
    assert_eq!(model.body_of(1, 101), 1);
    assert_eq!(model.body_of(11, 201), 11);
    assert_eq!(model.slot("right_hand").unwrap().id, RIGHT_HAND);

    let warrior = ItemFilter {
        body: Some((1, 101)),
        ..ItemFilter::default()
    };
    let ids = |items: Vec<&Item>| items.iter().map(|item| item.id).collect::<Vec<_>>();
    assert_eq!(ids(model.items_for(RIGHT_HAND, &warrior)), [GREATSWORD]);
    let all = ItemFilter {
        all: true,
        ..warrior.clone()
    };
    assert_eq!(
        ids(model.items_for(RIGHT_HAND, &all)),
        [GREATSWORD, ELMORAD_SWORD]
    );
    let elmorad = ItemFilter {
        body: Some((11, 201)),
        ..ItemFilter::default()
    };
    assert_eq!(ids(model.items_for(RIGHT_HAND, &elmorad)), [ELMORAD_SWORD]);
    assert_eq!(ids(model.items_for(UPPER, &warrior)), [TUNIC]);
    assert_eq!(ids(model.items_for(UPPER, &all)), [TUNIC, ROBE]);
    // The search, by part of the name in any case or of the number.
    let search = |text: &str| ItemFilter {
        search: text.into(),
        ..all.clone()
    };
    assert_eq!(ids(model.items_for(RIGHT_HAND, &search("GREATsw"))), [GREATSWORD]);
    assert_eq!(
        ids(model.items_for(RIGHT_HAND, &search("310001"))),
        [ELMORAD_SWORD]
    );
    assert!(model.items_for(RIGHT_HAND, &search("tunic")).is_empty());
    // The two-handed sword blocks the left hand (ITM-010).
    let sword = model.base_of(GREATSWORD + 2).unwrap();
    assert_eq!(
        (sword.id, sword.kind, sword.blocks.as_slice()),
        (GREATSWORD, 22, &[7][..])
    );

    // Variants +0 to +3, named by the converted format; the plug is there for every body.
    let variants = model.variants_of(sword, 1);
    assert_eq!(
        variants
            .iter()
            .map(|choice| (choice.number, choice.upgrade, choice.has_model))
            .collect::<Vec<_>>(),
        (0..4)
            .map(|v| (GREATSWORD + v, u8::try_from(v).unwrap(), true))
            .collect::<Vec<_>>()
    );
    assert_eq!(variants[0].name, "Synthetic greatsword");
    assert_eq!(variants[3].name, "Synthetic greatsword(+3)");
    assert!(model.variants_of(model.base_of(TUNIC).unwrap(), 1).is_empty());
    // An item without variants knows its base number only; a missing variant shows its base (ITM-002, the profile's
    // `missing_variant = "base"`).
    assert!(!model.known(TUNIC + 1) && model.known(GREATSWORD + 3));
    assert!(model.known(GREATSWORD + 4));
    assert_eq!(model.name_of(GREATSWORD + 4).unwrap(), "Synthetic greatsword");

    // Models: the plug for any body, the part for body 1 only, none for the robe.
    assert!(model.has_model(GREATSWORD, 11));
    assert!(model.has_model(TUNIC, 1) && !model.has_model(TUNIC, 11));
    assert!(!model.has_model(ROBE, 1));
    let look = model.item_look(TUNIC, 1).unwrap();
    assert!(look.part.is_some() && look.plug.is_none());

    // A look is checked against the data.
    let ok = look_of(&client);
    model.check(&ok).unwrap();
    let refused = |change: &dyn Fn(&mut Look)| {
        let mut look = ok.clone();
        change(&mut look);
        model.check(&look).unwrap_err().to_string()
    };
    assert!(refused(&|look| look.race = 9).contains("race 9"));
    assert!(refused(&|look| look.class = 201).contains("may not be class 201"));
    assert!(refused(&|look| look.face = 4).contains("face 4"));
    assert!(refused(&|look| look.hair = 3).contains("hair 3"));
    assert!(refused(&|look| look.equip[0].item = GREATSWORD).contains("not worn in the slot"));
    assert!(refused(&|look| look.equip[1].item = 999_000_000).contains("no such item"));
}

/// CONV-066: the data converts once per source and is kept in the workspace under its scan's key; the same scan reads
/// it back without converting, and a changed source converts again and drops the older data.
#[test]
fn conv_066_the_character_data_is_kept_until_the_source_changes() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    character_client(&client);
    let mut studio = Studio::open(Workspace::open(&temp.path().join("workspace")).unwrap());
    let registry = crate::stock_registry().unwrap();
    let id = studio.add_source(SourceKind::Client, &client).unwrap();
    studio.scan(&registry, &mut |_| {}, &Cancel::default()).unwrap();
    let source = studio.source(&id).unwrap().clone();
    let scan = studio.scan_of(&id).unwrap().clone();
    let first = load_or_convert(
        &registry,
        studio.workspace(),
        &source,
        &scan,
        None,
        Default::default(),
    )
    .unwrap();
    assert!(!first.reused);
    assert_eq!(first.model.items().len(), 5);
    // Q-1859: a client without the front-end profile is a warning, not an error.
    assert_eq!(first.code, 0, "{:?}", first.report);
    assert_eq!(first.warnings, [NO_FRONT_END]);
    assert!(first.model.items().iter().all(|item| !item.server_only));
    assert!(first.package.starts_with(character_dir(studio.workspace())));
    let again = load_or_convert(
        &registry,
        studio.workspace(),
        &source,
        &scan,
        None,
        Default::default(),
    )
    .unwrap();
    assert!(again.reused);
    assert_eq!(again.key, first.key);
    assert_eq!(again.model.items().len(), 5);
    assert_eq!(again.warnings, [NO_FRONT_END]);

    // A changed table: a new key; the older data is removed.
    write(&client, "data/item_ext_0_us.tbl", tbl(&ITEM_EXTENSION, &[]));
    studio.scan(&registry, &mut |_| {}, &Cancel::default()).unwrap();
    let scan = studio.scan_of(&id).unwrap().clone();
    let changed = load_or_convert(
        &registry,
        studio.workspace(),
        &source,
        &scan,
        None,
        Default::default(),
    )
    .unwrap();
    assert_ne!(changed.key, first.key);
    assert!(!changed.reused);
    assert!(!first.package.exists());
    let sword = changed.model.base_of(GREATSWORD).unwrap();
    assert!(changed.model.variants_of(sword, 1).len() <= 1);
}

/// Frames drawn without a display.
struct Headless {
    context: Context,
    platform: HeadlessPlatform,
}

impl Headless {
    fn frame(&mut self, window: &mut StudioWindow, input: &UiInput) {
        window.tabs.selected = CHARACTER_TAB;
        let mut list = UiDrawList::default();
        self.context
            .frame(&mut list, input, [1280.0, 800.0], 1.0, &mut self.platform, |ui| {
                cs_tool_shell::ToolApp::frame(window, ui);
            });
    }

    /// A press on the left button at (x, y), then its release.
    fn click(&mut self, window: &mut StudioWindow, x: f32, y: f32) {
        let at = Some(CursorPosition {
            x: f64::from(x),
            y: f64::from(y),
        });
        for left in [
            MouseButtonState {
                press: true,
                held: true,
                ..MouseButtonState::default()
            },
            MouseButtonState {
                release: true,
                ..MouseButtonState::default()
            },
        ] {
            let input = UiInput {
                cursor: at,
                left,
                ..UiInput::default()
            };
            self.frame(window, &input);
        }
    }

    /// Clicks row `row` of a grid whose header was drawn at `header`.
    fn click_row(&mut self, window: &mut StudioWindow, header: cs_tool_shell::Rect, row: usize) {
        let height = header.h;
        self.click(
            window,
            header.x + 20.0,
            header.y + header.h + height * (row as f32 + 0.5),
        );
    }
}

/// CONV-066, CONV-067, CONV-050: the Character tab, driven headless through the window's frames. Opening the tab
/// converts the chosen client's character data on the tab's worker; the race button moves to the next race; a click
/// on an item and on a variant wears them; the choices become ENG-165's dressed subject, dressed on the dressing
/// worker with the items' assets converted on demand, whose result "what was used" lists; the look saves, and loads
/// back into a fresh choice. Export without a file named is refused. No frame waits on a worker.
#[test]
fn conv_066_the_character_tab_through_the_windows_frames() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    character_client(&client);
    let workspace = Workspace::open(&temp.path().join("workspace")).unwrap();
    let mut window = StudioWindow::new(
        Studio::open(workspace),
        Arc::new(crate::stock_registry().unwrap()),
    );
    window.apply(Action::AddSource(SourceKind::Client, client.clone()));
    window.wait_for_work();
    window.wait_for_scan();
    let id = window.studio().sources()[0].id.clone();
    let mut headless = Headless {
        context: Context::new(Theme::neutral()).unwrap(),
        platform: HeadlessPlatform::default(),
    };
    // Before a client is chosen the tab says so.
    headless.frame(&mut window, &UiInput::default());
    assert!(matches!(window.character.data, DataState::None));
    assert_eq!(window.character.used.items, ["Nothing is dressed yet."]);
    assert!(window.character.subject.is_none());
    window.apply(Action::ChooseClient(id.clone()));
    headless.frame(&mut window, &UiInput::default());
    assert!(window.character_busy());
    window.wait_for_character();
    let data = window.character.ready().expect("the character data").clone();
    assert_eq!(data.source.id, id);
    // CONV-066: the data worker opened it for dressing too, so the first dressing need not.
    assert!(data.dressing.is_some());
    // The first nation's first race, with its default class.
    assert_eq!(
        (window.character.race, window.character.class),
        (Some(1), Some(101))
    );
    headless.frame(&mut window, &UiInput::default());

    // Slot right_hand: the may-wear list holds the greatsword alone; a click on it wears it.
    window.character.slot = Some("right_hand".into());
    window.character.refresh();
    headless.frame(&mut window, &UiInput::default());
    assert_eq!(window.character.item_rows.numbers, [GREATSWORD]);
    let header = window.character.items.header;
    headless.click_row(&mut window, header, 0);
    assert_eq!(window.character.equipment.get("right_hand"), Some(&GREATSWORD));
    // Its variants: a click on the last wears +3. The base's upgrade is none, shown as no number (ITM-020).
    assert_eq!(window.character.variant_rows.choices.len(), 4);
    let upgrades: Vec<String> = (0..4)
        .map(|row| cs_tool_shell::RowSource::cell(&mut window.character.variant_rows, row, 0))
        .collect();
    assert_eq!(upgrades, ["", "+1", "+2", "+3"]);
    headless.frame(&mut window, &UiInput::default());
    let header = window.character.variants.header;
    headless.click_row(&mut window, header, 3);
    assert_eq!(
        window.character.equipment.get("right_hand"),
        Some(&(GREATSWORD + 3))
    );
    // The switch shows every item of the slot.
    window.character.show_all.checked = true;
    window.character.refresh();
    assert_eq!(window.character.item_rows.numbers, [GREATSWORD, ELMORAD_SWORD]);
    window.character.show_all.checked = false;
    window.character.refresh();

    // Face and hair through the tab's actions; the hair clamps to what create offers.
    window.apply(Action::Character(CharacterAction::Face(3)));
    window.apply(Action::Character(CharacterAction::Hair(9)));
    assert_eq!((window.character.face, window.character.hair), (3, 2));
    // ENG-165: the choices become the viewport's dressed subject: the body's looks row, the face and hair numbers,
    // the sword at +3 in the right hand (slot 5) and, by default, the two-handed sword's stance idle A.
    window.wait_for_character();
    headless.frame(&mut window, &UiInput::default());
    assert!(
        matches!(window.character.dress, DressState::Ready),
        "{:?}",
        window.character.dress
    );
    let Some(Subject::Dressed(dressing)) = window.character.subject.clone() else {
        panic!("no dressed subject: {:?}", window.character.subject);
    };
    assert_eq!(dressing.looks, 1);
    assert_eq!((dressing.face, dressing.hair), (Some(3), Some(2)));
    assert_eq!(dressing.equipment, [(RIGHT_HAND, GREATSWORD + 3)]);
    assert_eq!(dressing.clip.as_deref(), Some(STANCE));
    // What was used: the sword's plug, converted on demand, with its client file and its item.
    let used = &window.character.used.items;
    assert!(
        used.iter().any(|line| line.starts_with("Plug ")
            && line.contains("item/5_0860_00_0.csplug from item/5_0860_00_0.n3cplug")
            && line.contains("item 210001003 in right_hand")),
        "{used:#?}"
    );
    assert!(
        used.iter()
            .any(|line| line.starts_with("Part ") && line.contains("from demo/torso.n3cpart")),
        "{used:#?}"
    );
    // The clip slots come with the dressing; the stance is marked and selected.
    let stance = window
        .character
        .clip_list
        .items
        .iter()
        .position(|line| line.starts_with(STANCE))
        .unwrap();
    assert!(window.character.clip_list.items[stance].ends_with("(the weapon's stance)"));
    assert_eq!(window.character.clip_list.grid.selected, Some(stance));
    // A wardrobe change sends the new subject: another face only.
    window.apply(Action::Character(CharacterAction::Face(1)));
    window.wait_for_character();
    let Some(Subject::Dressed(changed)) = window.character.subject.clone() else {
        panic!("no dressed subject");
    };
    assert_eq!(changed.face, Some(1));
    assert_eq!(changed.equipment, dressing.equipment);
    window.apply(Action::Character(CharacterAction::Face(3)));
    window.wait_for_character();
    // Export needs the file to write.
    window.apply(Action::Character(CharacterAction::Export));
    assert!(
        window.status.text().contains("choose the .glb"),
        "{}",
        window.status.text()
    );

    // Save the look, then change the body and load it back.
    let path = temp.path().join("looks/warrior.toml");
    window.apply(Action::Character(CharacterAction::SaveLook(path.clone())));
    window.wait_for_character();
    assert!(
        window.status.text().starts_with("Saved the look"),
        "{}",
        window.status.text()
    );
    let saved = Look::load(&path).unwrap();
    assert_eq!(saved.source, data.source.path);
    assert_eq!((saved.race, saved.class, saved.face, saved.hair), (1, 101, 3, 2));
    assert_eq!(
        saved.equip,
        [Equip {
            slot: "right_hand".into(),
            item: GREATSWORD + 3
        }]
    );
    // The race button moves to the nation's next race; hair resets (GST-117).
    let race_button = race_button_centre(&window);
    headless.click(&mut window, race_button.0, race_button.1);
    assert_eq!(window.character.race, Some(2), "{}", window.status.text());
    assert_eq!(window.character.hair, 0);
    window.apply(Action::Character(CharacterAction::Equip {
        slot: "right_hand".into(),
        item: None,
    }));
    window.apply(Action::Character(CharacterAction::LoadLook(path)));
    window.wait_for_character();
    assert!(
        window.status.text().starts_with("Loaded the look"),
        "{}",
        window.status.text()
    );
    assert_eq!(window.character.look().unwrap(), saved);
    headless.frame(&mut window, &UiInput::default());
    assert!(window.frame_times().frames > 5);
}

/// Where the race button was drawn last.
fn race_button_centre(window: &StudioWindow) -> (f32, f32) {
    let rect = window.character.race_rect;
    (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0)
}

/// CONV-068: `cs-convert character` reads the look, converts its source's character data, checks the look against it
/// and dresses it with the engine's shared dresser, then writes ENG-166's `.glb`: exit 0. A Blender program that does
/// not start keeps the `.glb` and is exit 1. A missing or bad look, a look the source cannot dress, a clip slot the
/// body lacks, a wrong `--out` and an `--out` inside the client folder are exit 2.
#[test]
fn conv_068_the_character_command_writes_the_glb() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    character_client(&client);
    let registry = crate::stock_registry().unwrap();
    let run = |args: &[&str]| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = crate::cli::run(
            &registry,
            ["cs-convert", "character"].iter().chain(args),
            &mut out,
            &mut err,
        );
        (code, String::from_utf8(err).unwrap())
    };
    let look = temp.path().join("look.toml");
    look_of(&client).save(&look).unwrap();
    let glb = temp.path().join("out/warrior.glb");
    let (look_arg, glb_arg) = (look.to_str().unwrap(), glb.to_str().unwrap());

    let (code, err) = run(&[look_arg, "--out", glb_arg, "--blender", "/nowhere/blender"]);
    assert_eq!(code, 1, "{err}");
    assert!(
        err.contains("the .blend was not saved (the .glb is kept)"),
        "{err}"
    );
    let first = fs::read(&glb).unwrap();
    assert_eq!(&first[..4], b"glTF");
    assert!(!glb.with_extension("blend").exists());
    fs::remove_file(&glb).unwrap();
    let (code, err) = run(&[look_arg, "--out", glb_arg]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(fs::read(&glb).unwrap(), first);
    // Never inside the client folder.
    let inside = client.join("export/warrior.glb");
    let (code, err) = run(&[look_arg, "--out", inside.to_str().unwrap()]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("never written inside the client folder"), "{err}");
    assert!(!inside.exists());

    let (code, err) = run(&[look_arg, "--out", "warrior.gltf"]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains(".glb"), "{err}");
    let (code, err) = run(&[temp.path().join("none.toml").to_str().unwrap(), "--out", glb_arg]);
    assert_eq!(code, 2, "{err}");
    fs::write(&look, "format = 9\n").unwrap();
    let (code, err) = run(&[look_arg, "--out", glb_arg]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("format 9"), "{err}");
    let mut wrong = look_of(&client);
    wrong.race = 11;
    wrong.save(&look).unwrap();
    let (code, err) = run(&[look_arg, "--out", glb_arg]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("may not be class 101"), "{err}");
    // A clip slot the body lacks.
    let mut clips = look_of(&client);
    clips.clips = vec!["dance_none_0".into()];
    clips.save(&look).unwrap();
    let (code, err) = run(&[look_arg, "--out", glb_arg]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("no clip slot dance_none_0"), "{err}");
    let mut elsewhere = look_of(&temp.path().join("missing"));
    elsewhere.equip.clear();
    elsewhere.save(&look).unwrap();
    let (code, err) = run(&[look_arg, "--out", glb_arg]);
    assert_eq!(code, 2, "{err}");
    let (code, err) = run(&[look_arg]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("--out"), "{err}");
}

/// CONV-066, ENG-165: a look dressed with the engine's shared dresser. The character data has the bodies but no item
/// file; the first dressing converts the part and the plug its items name into a new folder beside the data, which
/// holds the data's package too, and dresses again with it. A dressing that needs nothing new converts nothing and
/// opens nothing. The clip defaults to the weapon's stance (51b §8.2), and to the rest pose where the body has none.
#[test]
fn conv_066_a_look_dresses_with_its_items_converted_on_demand() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    character_client(&client);
    let mut studio = Studio::open(Workspace::open(&temp.path().join("workspace")).unwrap());
    let registry = crate::stock_registry().unwrap();
    let id = studio.add_source(SourceKind::Client, &client).unwrap();
    studio.scan(&registry, &mut |_| {}, &Cancel::default()).unwrap();
    let source = studio.source(&id).unwrap().clone();
    let scan = studio.scan_of(&id).unwrap().clone();
    let data = load_or_convert(
        &registry,
        studio.workspace(),
        &source,
        &scan,
        None,
        Default::default(),
    )
    .unwrap();
    assert!(!data.package.join("item/5_0860_00_0.csplug").exists());
    let mut dresser = Dresser::of(&data);
    let mut dressing = dressing_of(&data.model, &look_of(&client)).unwrap();
    assert_eq!(dressing.looks, 1);
    assert_eq!(dressing.equipment, [(UPPER, TUNIC), (RIGHT_HAND, GREATSWORD + 3)]);

    let first = dresser
        .dress(&registry, &dressing, true, Default::default())
        .unwrap();
    assert!(first.config.is_some());
    assert_eq!(
        first.converted,
        ["item/2_0101_10_0.n3cpart", "item/5_0860_00_0.n3cplug"]
    );
    assert!(first.package.starts_with(dress_dir(&data)));
    assert!(first.package.join("item/5_0860_00_0.csplug").is_file());
    assert!(first.package.join("looks/1.cschr").is_file());
    let plug = first
        .result
        .plugs
        .iter()
        .find(|plug| {
            plug.origin
                == Origin::Item {
                    slot: RIGHT_HAND,
                    item: GREATSWORD + 3,
                }
        })
        .unwrap_or_else(|| panic!("{:#?}", first.result));
    assert!(plug.in_package);
    assert_eq!(first.sources[plug.asset.as_str()], "item/5_0860_00_0.n3cplug");
    let part = first
        .result
        .parts
        .iter()
        .find(|part| {
            part.origin
                == Origin::Item {
                    slot: UPPER,
                    item: TUNIC,
                }
        })
        .unwrap_or_else(|| panic!("{:#?}", first.result));
    assert!(part.in_package);
    assert_eq!(first.sources[part.asset.as_str()], "item/2_0101_10_0.n3cpart");
    assert_eq!(first.stance.as_deref(), Some(STANCE));
    assert_eq!(first.dressing.clip.as_deref(), Some(STANCE));
    assert!(first.clip_slots.iter().any(|slot| slot.name == "idle_none_0"));

    // Another face with the same items: nothing converted, the same package.
    dressing.face = Some(1);
    let again = dresser
        .dress(&registry, &dressing, false, Default::default())
        .unwrap();
    assert!(again.converted.is_empty() && again.config.is_none());
    assert_eq!(again.package, first.package);
    assert_eq!(again.dressing.clip, None);
    // Bare hands: the unarmed stance's clip is not in this body's table, so the rest pose.
    dressing.equipment.clear();
    let bare = dresser
        .dress(&registry, &dressing, true, Default::default())
        .unwrap();
    assert!(bare.converted.is_empty());
    assert_eq!((bare.stance, bare.dressing.clip), (None, None));
}

/// CONV-066: dressing speed. The character data opens for dressing once: its dressing view leaves out the stock
/// profile's raw tables, which nothing that dresses reads. A dressing that converts files converts the items' own files
/// alone (no tables, profile or unused list), compiles them alone and adds them to the package it holds: the profile and
/// tables stay the ones opened first (nothing compiles again), and the viewport takes the new package in place
/// (`replaces`). The bound is generous: a converting dressing of the synthetic client takes well under a second.
#[test]
fn conv_066_a_converting_dressing_adds_to_the_package_it_holds() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    character_client(&client);
    let registry = crate::stock_registry().unwrap();
    let tables = convert_tables(
        &registry,
        &client,
        None,
        &temp.path().join("data"),
        Default::default(),
    );
    let data = tables.package.unwrap();
    let raw = dress::raw_tables();
    assert!(data.join(&raw).is_dir(), "the data holds the raw tables whole");
    let model = CharacterModel::read(&data).unwrap();
    let mut dresser = Dresser::new(data.clone(), client.clone(), temp.path().join("dress"));
    let mut dressing = dressing_of(&model, &look_of(&client)).unwrap();
    dressing.equipment = vec![(UPPER, TUNIC)];
    let first = dresser
        .dress(&registry, &dressing, true, Default::default())
        .unwrap();
    assert_eq!(first.converted, ["item/2_0101_10_0.n3cpart"]);
    assert!(first.config.is_some() && !first.replaces);
    assert!(
        !first.package.join(&raw).exists(),
        "the dressing view leaves the raw tables out"
    );
    assert!(first.package.join("tables/items.cstbl").is_file());

    dressing.equipment.push((RIGHT_HAND, GREATSWORD + 3));
    let started = std::time::Instant::now();
    let second = dresser
        .dress(&registry, &dressing, true, Default::default())
        .unwrap();
    let took = started.elapsed();
    assert_eq!(second.converted, ["item/5_0860_00_0.n3cplug"]);
    let config = second.config.as_ref().expect("the package changed");
    assert!(second.replaces, "the viewport takes the package in place");
    assert!(
        Arc::ptr_eq(&first.export.profile, &second.export.profile),
        "the profile is not loaded again"
    );
    let (Some(before), Some(after)) = (&first.export.tables, &second.export.tables) else {
        panic!("no dressing tables");
    };
    assert!(Arc::ptr_eq(before, after), "the tables are not opened again");
    let plug: cs_pack_core::AssetId = "item/5_0860_00_0.csplug".parse().unwrap();
    assert!(first.export.resolver.get(&plug).is_none());
    assert!(second.export.resolver.get(&plug).is_some());
    assert!(Arc::ptr_eq(&config.package.resolver, &second.export.resolver));
    assert!(second.package.join("item/5_0860_00_0.csplug").is_file());
    assert_eq!(second.package, first.package);
    // Only the dressing view stays in the dresser's folder.
    assert_eq!(fs::read_dir(temp.path().join("dress")).unwrap().count(), 1);
    assert!(took < std::time::Duration::from_secs(10), "{took:?}");

    // The items' own conversion: their files, no tables, profile or unused list.
    let out = temp.path().join("items");
    let scope = crate::pipeline::Scope {
        entries: ["item/5_0860_00_0.n3cplug".to_owned()].into(),
        files_only: true,
        ..Default::default()
    };
    let args = ["cs-convert", "convert", "--client"]
        .map(std::ffi::OsString::from)
        .into_iter()
        .chain([
            client.into_os_string(),
            "--out".into(),
            out.clone().into_os_string(),
        ]);
    crate::cli::convert_scoped(&registry, args, Some(scope), Default::default()).unwrap();
    let package = out.join(crate::writer::PACKAGE_NAME);
    assert!(package.join("item/5_0860_00_0.csplug").is_file());
    for folder in ["tables", "profile", "strings"] {
        assert!(!package.join(folder).exists(), "{folder}");
    }
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap();
    assert_eq!(report["unused_files"].as_array().map(Vec::len), Some(0));
}

/// A stand-in for the viewport, recording the clip controls it is driven with.
#[derive(Default)]
struct Recorder {
    calls: Vec<String>,
    result: Option<DressingResult>,
}

impl ClipTarget for Recorder {
    fn clip_slots(&self) -> Vec<String> {
        vec!["idle_none_0".into(), STANCE.into()]
    }

    fn select_clip(&mut self, slot: Option<&str>) -> Result<(), ViewportError> {
        self.calls.push(format!("select {slot:?}"));
        Ok(())
    }

    fn set_playing(&mut self, playing: bool) -> Result<(), ViewportError> {
        self.calls.push(format!("playing {playing}"));
        Ok(())
    }

    fn seek(&mut self, seconds: f32) -> Result<(), ViewportError> {
        self.calls.push(format!("seek {seconds:.1}"));
        Ok(())
    }

    fn set_speed(&mut self, speed: f32) -> Result<f32, ViewportError> {
        self.calls.push(format!("speed {speed}"));
        Ok(speed)
    }

    fn set_looping(&mut self, looping: bool) -> Result<(), ViewportError> {
        self.calls.push(format!("looping {looping}"));
        Err(ViewportError::Unsupported("a test's refusal".into()))
    }

    fn clip_status(&self) -> Option<ClipStatus> {
        Some(ClipStatus {
            slot: Some(STANCE.into()),
            length: Some(2.0),
            time: Some(0.5),
            playing: true,
            speed: 1.0,
            looping: true,
        })
    }

    fn dressing(&self) -> Option<DressingResult> {
        self.result.clone()
    }
}

/// A window with the synthetic client chosen, its character data there and the Character tab drawn once.
fn dressed_window(root: &Path) -> (StudioWindow, Headless) {
    dressed_window_of(root, character_client)
}

/// [`dressed_window`] with the client `fixture` writes.
fn dressed_window_of(root: &Path, fixture: fn(&Path)) -> (StudioWindow, Headless) {
    let client = root.join("client");
    fixture(&client);
    let workspace = Workspace::open(&root.join("workspace")).unwrap();
    let mut window = StudioWindow::new(
        Studio::open(workspace),
        Arc::new(crate::stock_registry().unwrap()),
    );
    window.apply(Action::AddSource(SourceKind::Client, client));
    window.wait_for_work();
    window.wait_for_scan();
    let id = window.studio().sources()[0].id.clone();
    window.apply(Action::ChooseClient(id));
    let mut headless = Headless {
        context: Context::new(Theme::neutral()).unwrap(),
        platform: HeadlessPlatform::default(),
    };
    headless.frame(&mut window, &UiInput::default());
    window.wait_for_character();
    headless.frame(&mut window, &UiInput::default());
    window.wait_for_character();
    headless.frame(&mut window, &UiInput::default());
    (window, headless)
}

/// ENG-165, CONV-066: the clip controls, used through the window's frames, become the viewport's clip calls in
/// order: a clip slot clicked in the list, pause, faster, loop and a press on the time bar (once the viewport says
/// how long the clip is), then the rest pose. A refused control is said on the status line. The headless frames have
/// no viewport, so a stand-in takes the calls.
#[test]
fn eng_165_the_clip_controls_drive_the_viewport() {
    let temp = tempfile::tempdir().unwrap();
    let (mut window, mut headless) = dressed_window(temp.path());
    assert!(window.character.subject.is_some(), "{:?}", window.character.dress);
    // The dressing's own controls first: playing, speed 1, looping, as the tab had them.
    let mut recorder = Recorder::default();
    assert_eq!(
        window.character.drive(&mut recorder).as_deref(),
        Some("The clip control did not apply: a test's refusal")
    );
    assert_eq!(recorder.calls, ["playing true", "speed 1", "looping true"]);
    headless.frame(&mut window, &UiInput::default());
    // The recorder's two slots are listed now (bare hands: no stance is marked); a click on the first shows it.
    assert_eq!(window.character.clip_list.items, ["idle_none_0", STANCE]);
    let header = window.character.clip_list.grid.header;
    headless.click_row(&mut window, header, 0);
    assert!(window.character.clip_chosen);
    let centre = |rect: cs_tool_shell::Rect| (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    let [_, pause, rest, looping, _, faster] = window.character.clip_rects;
    for rect in [pause, faster, looping] {
        let (x, y) = centre(rect);
        headless.click(&mut window, x, y);
    }
    // The time bar: a press at three quarters of a 2 s clip.
    let bar = window.character.time_rect;
    headless.click(&mut window, bar.x + bar.w * 0.75, bar.y + bar.h / 2.0);
    let (x, y) = centre(rest);
    headless.click(&mut window, x, y);
    let mut recorder = Recorder::default();
    window.character.drive(&mut recorder);
    assert_eq!(
        recorder.calls,
        [
            "select Some(\"idle_none_0\")",
            "playing false",
            "speed 2",
            "looping false",
            "seek 1.5",
            "select None"
        ]
    );
    assert_eq!((window.character.playing, window.character.speed), (false, 2.0));
    // A refused control goes to the status line through the preview side's status action.
    window.apply(Action::PreviewStatus(
        cs_tool_shell::StatusLevel::Error,
        "shown".into(),
    ));
    assert_eq!(window.status.text(), "shown");
}

/// ENG-165, CONV-066: "what was used" renders the dressing's result: each part, plug, effect and visual with its asset
/// ID, its client file where the dressing knows it and where it came from, then each empty slot and why. The headless
/// frames have no viewport, so the result is a constructed one, taken as the viewport would give it.
#[test]
fn eng_165_what_was_used_lists_the_dressing_result() {
    let temp = tempfile::tempdir().unwrap();
    let (mut window, mut headless) = dressed_window(temp.path());
    // The tunic and the sword worn, so the dressing knows their client files.
    for (slot, item) in [("upper", TUNIC), ("right_hand", GREATSWORD + 3)] {
        window.apply(Action::Character(CharacterAction::Equip {
            slot: slot.into(),
            item: Some(item),
        }));
    }
    window.wait_for_character();
    let asset = |id: &str| id.parse::<cs_pack_core::AssetId>().unwrap();
    // Q-1862: the back slot's role is not drawn, as in the client; the reason says so in the operator's words.
    let (back_slot, back_key) = {
        let model = &window.character.ready().unwrap().model;
        let back = model.slots.iter().find(|slot| slot.is_back()).unwrap();
        (back.id, back.key.clone())
    };
    let result = DressingResult {
        looks: 1,
        character: Some(asset("looks/1.cschr")),
        parts: vec![
            ChosenPart {
                slot: "upper".into(),
                asset: asset("item/2_0101_10_0.part.glb"),
                origin: Origin::Item {
                    slot: UPPER,
                    item: TUNIC,
                },
                in_package: true,
            },
            ChosenPart {
                slot: "lower".into(),
                asset: asset("demo/legs.part.glb"),
                origin: Origin::Character,
                in_package: false,
            },
        ],
        plugs: vec![ChosenPlug {
            slot: "right".into(),
            asset: asset("item/5_0860_00_0.csplug"),
            origin: Origin::Item {
                slot: RIGHT_HAND,
                item: GREATSWORD + 3,
            },
            joint: Some(7),
            in_package: true,
            skeletal: None,
        }],
        effects: vec![ChosenEffect {
            asset: asset("demo/glow.csfxplug"),
            gated: true,
            origin: Origin::Looks,
        }],
        visuals: vec![ChosenVisual {
            hand: Hand::Right,
            plug: Some(asset("item/5_0860_00_0.csplug")),
            origin: Origin::Item {
                slot: RIGHT_HAND,
                item: GREATSWORD + 3,
            },
            glow_effect: Some(9),
            trail_colour: Some([1, 2, 3, 4]),
            hit_effect: None,
        }],
        unloadable_glows: vec![UnloadableGlow {
            hand: Hand::Right,
            glow_effect: 9,
            asset: "fx/glow/9.csglow".into(),
            reason: "is not in the package".into(),
        }],
        empty: vec![
            EmptySlot {
                slot: SlotName::Equipment(RIGHT_HAND - 2),
                reason: EmptyReason::NoLook {
                    item: ROBE,
                    model: 20_100_200,
                    body: 1,
                },
            },
            EmptySlot {
                slot: SlotName::Part("hair".into()),
                reason: EmptyReason::Appearance { number: 2 },
            },
            EmptySlot {
                slot: SlotName::Equipment(back_slot),
                reason: EmptyReason::NotDrawn { item: 910_001_000 },
            },
        ],
    };
    window.character.drive(&mut Recorder {
        result: Some(result),
        ..Recorder::default()
    });
    headless.frame(&mut window, &UiInput::default());
    let slot3 = window
        .character
        .ready()
        .unwrap()
        .model
        .slots
        .iter()
        .find(|slot| slot.id == RIGHT_HAND - 2)
        .unwrap()
        .key
        .clone();
    assert_eq!(
        window.character.used.items,
        [
            "Character: looks/1.cschr (looks row 1)".to_owned(),
            "Part upper: item/2_0101_10_0.part.glb from item/2_0101_10_0.n3cpart, item 206001000 in upper".to_owned(),
            "Part lower: demo/legs.part.glb, the character's own; not in the package, so the slot's default part is drawn"
                .to_owned(),
            "Plug right: item/5_0860_00_0.csplug from item/5_0860_00_0.n3cplug, item 210001003 in right_hand, on joint 7"
                .to_owned(),
            "Effect: demo/glow.csfxplug, the looks row's, while the weapon's effects are on".to_owned(),
            "Visual of the right hand: glow effect 9, trail colour 1 2 3 4 on item/5_0860_00_0.csplug, item 210001003 in \
             right_hand"
                .to_owned(),
            "Glow effect 9 of the right hand not drawn: fx/glow/9.csglow is not in the package".to_owned(),
            format!("Empty {slot3}: item 206002000: no item look for model 20100200 on body 1"),
            "Empty part hair: the appearance number 2 leaves it empty".to_owned(),
            format!(
                "Empty {back_key}: the client draws no worn cloak; only clan cloaks show (item 910001000)"
            ),
        ]
    );
    // The column widened to show the lines whole (it was 360 logical pixels), until the operator resizes it.
    let width = window.character.used.grid.widths()["What was used"];
    assert!(width > 600.0, "{width}");
}

/// Q-1859 in the tab: the client's cloak slot is listed as the back slot and offers the cape; a loaded look whose
/// clips name a slot the body lacks is invalid, which the status line says once the look is dressed.
#[test]
fn conv_066_the_back_slot_and_a_looks_clips_in_the_tab() {
    let temp = tempfile::tempdir().unwrap();
    let (mut window, mut headless) = dressed_window(temp.path());
    let cloak = window
        .character
        .slot_rows
        .keys
        .iter()
        .position(|key| key == "cloak")
        .unwrap();
    assert_eq!(window.character.slot_rows.cells[cloak][0], "back (cloak)");
    window.character.slot = Some("cloak".into());
    window.character.refresh();
    assert_eq!(window.character.item_rows.numbers, [CAPE]);
    headless.frame(&mut window, &UiInput::default());

    let mut look = look_of(&temp.path().join("client"));
    look.equip.clear();
    look.clips = vec!["idle_none_0".into(), "dance_none_0".into()];
    let path = temp.path().join("looks/dancer.toml");
    look.save(&path).unwrap();
    window.apply(Action::Character(CharacterAction::LoadLook(path)));
    window.wait_for_character();
    assert!(
        window.status.text().contains("invalid") && window.status.text().contains("dance_none_0"),
        "{}",
        window.status.text()
    );
    assert!(!window.status.text().contains("idle_none_0"));
    assert_eq!(
        window.character.unknown_clips().as_deref(),
        Some("The look is invalid: it names clip slots this body lacks: dance_none_0.")
    );
}

/// CONV-068 (Q-1859): a dressing the source cannot dress (a looks row the package lacks) is told apart from a failed
/// one, so that `cs-convert character` exits 2 for it.
#[test]
fn conv_068_a_dressing_without_its_looks_row_is_undressable() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    character_client(&client);
    let registry = crate::stock_registry().unwrap();
    let tables = convert_tables(
        &registry,
        &client,
        None,
        &temp.path().join("data"),
        Default::default(),
    );
    let mut dresser = Dresser::new(tables.package.unwrap(), client, temp.path().join("dress"));
    let error = dresser
        .dress(&registry, &cs_viewer::Dressing::new(99), true, Default::default())
        .err()
        .unwrap();
    assert!(matches!(error, DressError::Undressable(_)), "{error:?}");
}

/// CONV-068: the tab's export and `cs-convert character` with the look the tab saves write the same bytes; the clips
/// are those ticked, else the clip shown (the weapon's stance), and "all clips" exports every slot the body has.
#[test]
fn conv_068_the_tab_and_the_command_export_the_same_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let (mut window, _headless) = dressed_window(temp.path());
    for (slot, item) in [("upper", TUNIC), ("right_hand", GREATSWORD + 3)] {
        window.apply(Action::Character(CharacterAction::Equip {
            slot: slot.into(),
            item: Some(item),
        }));
    }
    window.wait_for_character();
    // The clip shown is exported until a clip is ticked; "all clips" lists every slot.
    assert_eq!(window.character.export_clips(), [STANCE]);
    window.apply(Action::Character(CharacterAction::TickClip("idle_none_0".into())));
    assert_eq!(window.character.export_clips(), ["idle_none_0"]);
    window.character.all_clips.checked = true;
    assert_eq!(window.character.export_clips(), window.character.clip_slots());
    window.character.all_clips.checked = false;
    window.apply(Action::Character(CharacterAction::TickClip("idle_none_0".into())));
    window.apply(Action::Character(CharacterAction::TickClip(STANCE.into())));
    window.apply(Action::Character(CharacterAction::TickClip("idle_none_0".into())));
    assert_eq!(window.character.export_clips(), [STANCE, "idle_none_0"]);

    let tab_glb = temp.path().join("exports/tab.glb");
    window
        .character
        .export_path
        .set_text(tab_glb.display().to_string());
    window.apply(Action::Character(CharacterAction::Export));
    assert!(window.character.exporting());
    window.wait_for_character();
    assert!(
        window.status.text().starts_with("Exported "),
        "{}",
        window.status.text()
    );
    let tab_bytes = fs::read(&tab_glb).unwrap();

    let look = temp.path().join("looks/exported.toml");
    window.character.look().unwrap().save(&look).unwrap();
    let cli_glb = temp.path().join("exports/command.glb");
    let registry = crate::stock_registry().unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crate::cli::run(
        &registry,
        [
            "cs-convert",
            "character",
            look.to_str().unwrap(),
            "--out",
            cli_glb.to_str().unwrap(),
        ],
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    assert_eq!(fs::read(&cli_glb).unwrap(), tab_bytes);
    // The animations are the two clips, in order.
    let json = glb_json(&tab_bytes);
    let names: Vec<&str> = json["animations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|animation| animation["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, [STANCE, "idle_none_0"]);

    // Inside the client folder: refused, nothing written.
    let inside = temp.path().join("client/tab.glb");
    window
        .character
        .export_path
        .set_text(inside.display().to_string());
    window.apply(Action::Character(CharacterAction::Export));
    window.wait_for_character();
    assert!(
        window
            .status
            .text()
            .contains("never written inside the client folder"),
        "{}",
        window.status.text()
    );
    assert!(!inside.exists());
}

/// The JSON chunk of a glTF binary.
fn glb_json(bytes: &[u8]) -> serde_json::Value {
    assert_eq!(&bytes[..4], b"glTF");
    let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(&bytes[16..20], b"JSON");
    serde_json::from_slice(&bytes[20..20 + length]).unwrap()
}

/// CONV-068: an export request's failures: a clip slot the body lacks is an invalid look (exit 2), and a cancelled
/// export writes nothing.
#[test]
fn conv_068_an_export_of_an_unknown_clip_is_invalid() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    character_client(&client);
    let registry = crate::stock_registry().unwrap();
    let model = model_of(&client, &temp.path().join("model"));
    let tables = convert_tables(
        &registry,
        &client,
        None,
        &temp.path().join("data"),
        Default::default(),
    );
    let mut dresser = Dresser::new(tables.package.unwrap(), client.clone(), temp.path().join("dress"));
    let dressing = dressing_of(&model, &look_of(&client)).unwrap();
    let dressed = dresser
        .dress(&registry, &dressing, true, Default::default())
        .unwrap();
    let out = temp.path().join("out.glb");
    let unknown = export::request(&dressed.dressing, vec!["dance_none_0".into()]);
    let failure =
        export::write_glb(dressed.export.clone(), unknown, &out, &AtomicBool::new(false)).unwrap_err();
    assert_eq!(failure.code(), 2, "{failure}");
    assert!(failure.to_string().contains("dance_none_0"));
    let request = export::request(&dressed.dressing, Vec::new());
    let cancelled =
        export::write_glb(dressed.export.clone(), request, &out, &AtomicBool::new(true)).unwrap_err();
    assert_eq!(cancelled, ExportFailure::Cancelled);
    assert!(!out.exists());
}

/// A stand-in for Blender: a shell script that records its arguments and its environment's user folders, then does
/// what `body` says.
#[cfg(unix)]
fn fake_blender(dir: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("fake-blender");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"{args}\"\nprintf '%s\\n' \"$BLENDER_USER_SCRIPTS\" > \"{env}\"\n\
         for last; do :; done\n{body}\n",
        args = dir.join("args").display(),
        env = dir.join("env").display(),
    );
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// CONV-068: the `.blend` run, with a stand-in Blender (none is installed, downloaded or run): the command line is
/// `-b --factory-startup --offline-mode`, failing with the script, our script with the `.glb` and `.blend` after
/// `--`, the user's script folders replaced by an empty one; a run that saves the `.blend` gives its path; a failing
/// run keeps the `.glb` and gives its last lines; a run past the time limit, or cancelled, is stopped.
#[cfg(unix)]
#[test]
fn conv_068_the_blend_run_with_a_stand_in_blender() {
    use super::blend::{SCRIPT, arguments, find_blender, run_blender};
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir().unwrap();
    let glb = temp.path().join("out/warrior.glb");
    fs::create_dir_all(glb.parent().unwrap()).unwrap();
    fs::write(&glb, b"glTF").unwrap();
    let never = AtomicBool::new(false);

    // Saves the .blend (the last argument) and copies the script it was given.
    let saves = fake_blender(
        temp.path(),
        &format!(
            "cp \"$7\" \"{}\"\necho saved > \"$last\"\necho Blender quit",
            temp.path().join("script").display()
        ),
    );
    let blend = run_blender(&saves, &glb, Duration::from_secs(30), &never).unwrap();
    assert_eq!(blend, glb.with_extension("blend"));
    assert_eq!(fs::read_to_string(&blend).unwrap(), "saved\n");
    let args = fs::read_to_string(temp.path().join("args")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert_eq!(
        args[..6],
        [
            "-b",
            "--factory-startup",
            "--offline-mode",
            "--python-exit-code",
            "1",
            "--python"
        ]
    );
    assert_eq!(args[7..], ["--", glb.to_str().unwrap(), blend.to_str().unwrap()]);
    assert_eq!(fs::read_to_string(temp.path().join("script")).unwrap(), SCRIPT);
    let user = fs::read_to_string(temp.path().join("env")).unwrap();
    assert!(user.trim().ends_with("user"), "{user}");
    assert_eq!(
        arguments(Path::new("s.py"), Path::new("a.glb"), Path::new("a.blend")).len(),
        10
    );

    // Fails with output: the .glb is kept, the last lines come back, no .blend.
    let fails = fake_blender(
        temp.path(),
        "echo reading the file\necho Error: no importer >&2\nexit 3",
    );
    let failure = run_blender(&fails, &glb, Duration::from_secs(30), &never).unwrap_err();
    assert!(failure.why.contains("Blender failed"), "{failure}");
    assert_eq!(failure.last_lines, ["reading the file", "Error: no importer"]);
    assert!(glb.is_file() && !glb.with_extension("blend").exists());

    // Past the limit, and cancelled: stopped.
    let sleeps = fake_blender(temp.path(), "sleep 30");
    let started = Instant::now();
    let failure = run_blender(&sleeps, &glb, Duration::from_millis(300), &never).unwrap_err();
    assert!(failure.why.contains("stopped after"), "{failure}");
    assert!(started.elapsed() < Duration::from_secs(10));
    let failure = run_blender(&sleeps, &glb, Duration::from_secs(60), &AtomicBool::new(true)).unwrap_err();
    assert!(failure.why.contains("cancelled"), "{failure}");

    // Finding it: the one given, else the setting, else `blender` on the search path.
    let bin = temp.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("blender"), "").unwrap();
    let path_var = std::env::join_paths([temp.path().join("none"), bin.clone()]).unwrap();
    assert_eq!(
        find_blender(
            Some(Path::new("/given")),
            Some(Path::new("/set")),
            Some(&path_var)
        ),
        Some(PathBuf::from("/given"))
    );
    assert_eq!(
        find_blender(None, Some(Path::new("/set")), Some(&path_var)),
        Some(PathBuf::from("/set"))
    );
    assert_eq!(
        find_blender(None, None, Some(&path_var)),
        Some(bin.join("blender"))
    );
    assert_eq!(
        find_blender(None, None, Some(temp.path().join("none").as_os_str())),
        None
    );
}

/// CONV-068 in the tab: Export with the `.blend` and a stand-in Blender that fails keeps the `.glb` and says why
/// on the status line; the Blender path is kept as the workspace's setting of the same name.
#[cfg(unix)]
#[test]
fn conv_068_the_tabs_blend_failure_keeps_the_glb() {
    let temp = tempfile::tempdir().unwrap();
    let (mut window, _headless) = dressed_window(temp.path());
    let fake = temp.path().join("fake");
    fs::create_dir_all(&fake).unwrap();
    let blender = fake_blender(&fake, "echo the importer failed\nexit 1");
    let glb = temp.path().join("exports/warrior.glb");
    window.character.export_path.set_text(glb.display().to_string());
    window.character.with_blend.checked = true;
    window.character.blender.set_text(blender.display().to_string());
    window.apply(Action::Character(CharacterAction::Export));
    window.wait_for_character();
    let status = window.status.text().to_owned();
    assert!(
        status.contains("the .blend was not saved") && status.contains("the importer failed"),
        "{status}"
    );
    assert!(glb.is_file() && !glb.with_extension("blend").exists());
    // The setting is saved off the window's thread.
    let settings = window.studio().workspace().dir().to_owned();
    let started = std::time::Instant::now();
    while crate::studio::Settings::read(&settings).blender.is_none() && started.elapsed().as_secs() < 10 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(crate::studio::Settings::read(&settings).blender, Some(blender));
}

/// CONV-068: the `.blend` script's logic, without Blender: `blend_harness.py` runs it under plain Python with a
/// stand-in `bpy`. Blending follows the `cs_blend` note alone, never a material's name: `add` is additive (weighted
/// by alpha for a `src_alpha` source in `cs_blend_factors`), `alpha` alpha-blended (a tinted Transparent BSDF for a
/// multiplying pair of factors); `none`, no note or an unknown value (logged on one line) leaves the material as
/// imported; a flipbook (`cs_texture_frames`, `cs_texture_sequence`, Q-1865) becomes an image sequence of numbered
/// PNGs beside the `.blend`, looping, held or ping-ponging at the scene's frame rate; the `fx:` empties stay empties.
/// Skips, saying so, without `python3`.
#[test]
fn conv_068_the_blend_script_keys_blending_off_its_note() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/studio/character");
    let output = match std::process::Command::new("python3")
        .arg("-I")
        .arg(folder.join("blend_harness.py"))
        .arg(folder.join("blend.py"))
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            use std::io::Write as _;
            let _ = writeln!(
                std::io::stdout().lock(),
                "SKIPPED the .blend script's harness (python3: {error})"
            );
            return;
        }
    };
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && text.contains("harness ok"),
        "{text}{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// CONV-070's synthetic item numbers: a sword on extension table 44, the same model from 10⁹ on, a skeletal-plug
/// hand item whose `.n3chrplug` is absent and one whose file is there (51b §5.6).
const LATER_SWORD: u32 = 210_001_000;
const HIGH_SWORD: u32 = 1_210_001_000;
const SKELETAL_MISSING: u32 = 230_001_000;
const SKELETAL_PRESENT: u32 = 230_002_000;
/// Q-1873: a skeletal-plug hand item without its `.n3chrplug`, on extension table 43, whose variant 5 overrides its
/// model with one whose file is there and whose variant 6 with one whose file is not.
const SKELETAL_VARIED: u32 = 230_003_000;
/// CONV-070: the later client's framed clip table's clip count, past 51b §8.2's slots.
const LATER_CLIPS: usize = 200;

/// CONV-070: a client in the 2145 layouts (51g §1.5's container, 2145's columns), with the character data the
/// studio reads: base items of which two name extension table 44 (one numbered from 10⁹) and two carry the
/// skeletal-plug flag (2145's column 40), table 44 with a plain row, a reverse +30 row (attribute 11, grade 1130) and
/// a reverse +7 row of key 1503 (attribute 12), looks rows on one skeleton whose clip table is framed (51b §5.6),
/// creation rows and texts. Every table is written in the later layout from the 1534 column it aligns with.
fn later_character_client(root: &Path) {
    use ko_formats::tbl::Fill;

    use crate::version::LaterLayouts;

    crate::test_support::write_program(root);
    // A later row of `file` from cells numbered by 1534's columns (from 1), plus the later layout's own columns.
    let later = |file: &str, numbers: &[(usize, i64)], texts: &[(usize, &str)], own: &[(usize, i64)]| {
        let table = LaterLayouts::Ko2145
            .tables()
            .iter()
            .find(|table| table.files().iter().any(|path| path == file))
            .unwrap();
        let adaptation = table.adaptation().unwrap();
        let from = |number: usize| match adaptation.fill[number - 1] {
            Fill::Column(from) | Fill::Convert(from) => Some(from + 1),
            Fill::Times(..) => unreachable!("later layouts keep their keys"),
            Fill::Zero => None,
        };
        let mut later_numbers: Vec<(usize, i64)> = numbers
            .iter()
            .filter_map(|&(number, value)| Some((from(number)?, value)))
            .collect();
        later_numbers.extend(own);
        let later_texts: Vec<(usize, &str)> = texts
            .iter()
            .filter_map(|&(number, value)| Some((from(number)?, value)))
            .collect();
        (
            adaptation.source.clone(),
            row(&adaptation.source, &later_numbers, &later_texts),
        )
    };
    let write_later = |file: &str, rows: Vec<(Vec<Column>, Vec<Cell>)>| {
        let columns = rows[0].0.clone();
        let cells: Vec<Vec<Cell>> = rows.into_iter().map(|(_, cells)| cells).collect();
        write(root, file, crate::test_support::later_tbl(&columns, &cells));
    };
    // Base rows, 1534's columns: 1 number, 2 extension table, 3 name, 7 model, 11 kind, 13 wear position, 14 race,
    // 15 class requirement; the later column 40 is the skeletal-plug flag.
    let base = "data/item_org_us.tbl";
    let hand = |id: u32, table: i64, name: &str, model: i64, flag: i64| {
        later(
            base,
            &[
                (1, i64::from(id)),
                (2, table),
                (7, model),
                (11, 22),
                (13, 3),
                (14, 1),
                (15, 1),
            ],
            &[(3, name)],
            &[(40, flag)],
        )
    };
    write_later(
        base,
        vec![
            hand(LATER_SWORD, 44, "Synthetic later sword", 50_860_000, 0),
            hand(HIGH_SWORD, 44, "Synthetic high sword", 50_860_000, 0),
            hand(SKELETAL_MISSING, 255, "Synthetic spear", 30_100_000, 1),
            hand(SKELETAL_PRESENT, 255, "Synthetic other spear", 30_200_000, 1),
            hand(SKELETAL_VARIED, 43, "Synthetic third spear", 30_100_000, 1),
            later(
                base,
                &[
                    (1, i64::from(TUNIC)),
                    (2, 255),
                    (7, 20_100_100),
                    (11, 210),
                    (13, 5),
                ],
                &[(3, "Synthetic tunic")],
                &[],
            ),
        ],
    );
    // Extension table 44, 1534's columns: 1 key, 8 attribute, 44 grade.
    let extension = "data/item_ext_44_us.tbl";
    write_later(
        extension,
        vec![
            later(extension, &[(1, 0)], &[], &[]),
            later(extension, &[(1, 3), (8, 11), (44, 1130)], &[], &[]),
            later(extension, &[(1, 1503), (8, 12), (44, 7)], &[], &[]),
        ],
    );
    // Extension table 43, 1534's columns: 1 key, 6 model.
    let extension = "data/item_ext_43_us.tbl";
    write_later(
        extension,
        vec![
            later(extension, &[(1, 0)], &[], &[]),
            later(extension, &[(1, 5), (6, 30_300_000)], &[], &[]),
            later(extension, &[(1, 6), (6, 30_400_000)], &[], &[]),
        ],
    );
    let looks = "data/upc_defaultlooks.tbl";
    write_later(
        looks,
        [1, 2, 3, 4, 11, 12, 13]
            .map(|id| {
                later(
                    looks,
                    &[(1, id), (36, 0), (37, 100), (38, 100)],
                    &[
                        (3, "Demo\\Rig.N3Joint"),
                        (4, "Demo\\Moves.N3Anim"),
                        (5, "Demo\\Torso.N3CPart"),
                    ],
                    &[],
                )
            })
            .into(),
    );
    let creation = "data/newchrvalue.tbl";
    write_later(
        creation,
        [(10_101, "Synthetic race one"), (110_201, "Synthetic race eleven")]
            .map(|(key, name)| later(creation, &[(1, key)], &[(2, name)], &[]))
            .into(),
    );
    let texts = [Column::U32, Column::String];
    write(
        root,
        "data/texts_us.tbl",
        crate::test_support::later_tbl(&texts, &[row(&texts, &[(1, 1420)], &[(2, "Synthetic warrior")])]),
    );
    let mut rig = Vec::new();
    for (name, children) in [(b"root".as_slice(), 2), (b"first", 0), (b"second", 0)] {
        n3::joint(
            &mut rig,
            name,
            [[0.0; 3], [1.0; 3]],
            [0.0, 0.0, 0.0, 1.0],
            std::array::from_fn(|_| n3::empty()),
            children,
        );
    }
    write(root, "demo/rig.n3joint", rig);
    // 51b §5.6: a later clip table, framed, of more clips than §8.2's slots, so the two-handed sword's stance idle A
    // (clip 50) is there and the clips past §8.2's slots are too (Q-1873).
    let clips: Vec<ko_formats::n3anim::Clip> = (0..LATER_CLIPS)
        .map(|clip| ko_formats::n3anim::Clip {
            unused: 0,
            start: 0.0,
            end: 4.0,
            rate: 30.0,
            trail: [0.0; 2],
            sound: [0.0; 2],
            blend_time: 0.25,
            blend_flags: 0,
            hit: [0.0; 2],
            name: format!("move {clip}"),
        })
        .collect();
    write(
        root,
        "demo/moves.n3anim",
        ko_formats::later_clips::write_framed(&clips),
    );
    write(root, "demo/torso.n3cpart", fixture::part());
    write(root, "demo/body.n3cskins", fixture::skins());
    write(root, "demo/base.dxt", fixture::dxt());
    write(root, "demo/alternate.dxt", fixture::dxt());
    write(root, "demo/blade.n3pmesh", fixture::progressive());
    write(
        root,
        "item/5_0860_00_0.n3cplug",
        fixture::plug("Demo\\Blade.N3PMesh", false),
    );
    write(root, "item/2_0101_10_0.n3cpart", fixture::part());
    // The second skeletal plug's file (51b §5.6), on joint 1, and its inner character on the same skeleton and the
    // framed clip table, followed by its copy of a plug record.
    write(
        root,
        "item/3_0200_00_0.n3chrplug",
        fixture::skeletal_plug("Item\\Inner.N3Chr", 1),
    );
    // Q-1873: the file of the model variant 5 of the third spear overrides its own with.
    write(
        root,
        "item/3_0300_00_0.n3chrplug",
        fixture::skeletal_plug("Item\\Inner.N3Chr", 2),
    );
    write(
        root,
        "item/inner.n3chr",
        fixture::inner_character("Demo\\Rig.N3Joint", "Demo\\Torso.N3CPart", "Demo\\Moves.N3Anim"),
    );
}

/// The tab's window on `client`, its character data ready (as [`dressed_window`]).
fn window_on(root: &Path, client: &Path) -> (StudioWindow, Headless) {
    let workspace = Workspace::open(&root.join("workspace")).unwrap();
    let mut window = StudioWindow::new(
        Studio::open(workspace),
        Arc::new(crate::stock_registry().unwrap()),
    );
    window.apply(Action::AddSource(SourceKind::Client, client.to_owned()));
    window.wait_for_work();
    window.wait_for_scan();
    let id = window.studio().sources()[0].id.clone();
    window.apply(Action::ChooseClient(id));
    let mut headless = Headless {
        context: Context::new(Theme::neutral()).unwrap(),
        platform: HeadlessPlatform::default(),
    };
    for _ in 0..2 {
        headless.frame(&mut window, &UiInput::default());
        window.wait_for_character();
    }
    headless.frame(&mut window, &UiInput::default());
    (window, headless)
}

/// CONV-070 on a synthetic 2145 client: the studio's data run reads the tables in their later layouts (the report
/// names them); 51g §1.5.1: the extension tables are those shipped (44 here), a reverse row is a property of the row
/// and its grade is its grade column mod 100 (the picker lists +30 and +7 reverse), and an item number from 10⁹ on
/// reaches the key N ÷ 10⁹ × 1000 + N mod 1000; the sword at reverse +30 glows steady 2x (51b §8.1); the framed clip
/// table (51b §5.6) gives the stance idle; a skeletal-plug item without its `.n3chrplug` leaves its slot empty with
/// why, the missing file named in the used list; one with its file dresses as a skeletal plug (CHR-035) carrying the
/// inner character on the plug's joint, with §5.6's clip map, and the package that holds it records plug 4 where it
/// recorded plug 3 before.
/// CONV-070: a later client whose skill table and creation data do not read still gets the profile's catalog of
/// classes, which the forms and other tables name (1.705's pack refused its forms for want of them).
#[test]
fn conv_070_a_later_client_without_creation_data_keeps_the_classes() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    later_character_client(&client);
    fs::remove_file(client.join("data/newchrvalue.tbl")).unwrap();
    let registry = crate::stock_registry().unwrap();
    let out = temp.path().join("out");
    let tables = convert_tables(&registry, &client, None, &out, Default::default());
    let package = tables.package.unwrap_or_else(|| panic!("{:?}", tables.report));
    assert!(
        !package.join("tables/races.toml").exists(),
        "no creation data, no races"
    );
    let classes = fs::read_to_string(package.join("tables/classes.toml")).unwrap();
    assert_eq!(classes.matches("[[row]]").count(), 24, "{classes}");
}

#[test]
fn conv_070_a_later_client_in_the_character_studio() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    later_character_client(&client);
    let registry = crate::stock_registry().unwrap();
    let out = temp.path().join("out");
    let tables = convert_tables(&registry, &client, None, &out, Default::default());
    let package = tables.package.unwrap_or_else(|| panic!("{:?}", tables.report));
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap();
    assert_eq!(
        report["versions"]["later"]["layouts"], "Ko2145",
        "{}",
        report["versions"]
    );
    assert!(report["versions"]["later"]["tables"]["data/item_org_us.tbl"].is_object());
    let model = CharacterModel::read(&package).unwrap();

    let sword = model.base_of(LATER_SWORD).unwrap();
    let choices = |base: &Item| -> Vec<(u32, Option<u8>)> {
        model
            .variants_of(base, 1)
            .iter()
            .map(|choice| (choice.number, choice.reverse))
            .collect()
    };
    assert_eq!(choices(sword), [(LATER_SWORD, None), (LATER_SWORD + 3, Some(30))]);
    let high = model.base_of(HIGH_SWORD + 503).unwrap();
    assert_eq!(high.id, HIGH_SWORD);
    // The base itself, then key 1503 at reverse +7 (key 503, which 210001503 would reach, is not in the table).
    assert_eq!(choices(high), [(HIGH_SWORD, None), (HIGH_SWORD + 503, Some(7))]);
    assert!(model.known(HIGH_SWORD + 503));

    // 51b §5.6: the three flagged items are skeletal plugs; the second has its file.
    assert_eq!(model.skeletal_counts(), (3, 1));
    let missing = model.skeletal_plug(SKELETAL_MISSING).unwrap();
    assert_eq!((missing.model, missing.plug.as_deref()), (30_100_000, None));
    assert_eq!(missing.file(), "item/3_0100_00_0.n3chrplug");
    let present = model.skeletal_plug(SKELETAL_PRESENT).unwrap();
    assert_eq!(present.plug.as_deref(), Some("item/3_0200_00_0.n3chrplug"));
    assert_eq!(present.reason(SKELETAL_PRESENT), None);
    assert!(model.skeletal_plug(LATER_SWORD).is_none());

    // The window: the sword at reverse +30 glows, the stance idle comes from the framed clip table; the skeletal-plug
    // item in the right hand leaves it empty and the used list says why, naming the missing file.
    let (mut window, mut headless) = window_on(temp.path(), &client);
    for (slot, item) in [("upper", TUNIC), ("right_hand", LATER_SWORD + 3)] {
        window.apply(Action::Character(CharacterAction::Equip {
            slot: slot.into(),
            item: Some(item),
        }));
    }
    window.wait_for_character();
    headless.frame(&mut window, &UiInput::default());
    let used = window.character.used.items.clone();
    assert!(
        used.iter()
            .any(|line| line == "Glow of the right plug: steady 2x (51b §8.1), item 210001003"),
        "{used:#?}"
    );
    assert_eq!(
        window.character.view.as_ref().unwrap().stance.as_deref(),
        Some(STANCE)
    );
    window.apply(Action::Character(CharacterAction::Equip {
        slot: "right_hand".into(),
        item: Some(SKELETAL_MISSING),
    }));
    window.wait_for_character();
    headless.frame(&mut window, &UiInput::default());
    let used = window.character.used.items.clone();
    let reason = missing.reason(SKELETAL_MISSING).unwrap();
    assert!(reason.contains("item/3_0100_00_0.n3chrplug"), "{reason}");
    assert!(used.contains(&format!("Empty right_hand: {reason}")), "{used:#?}");
    assert!(
        !used.iter().any(|line| line.starts_with("Plug right:")),
        "{used:#?}"
    );
    // PKG-051 (Q-1868): the format each plug is recorded at in the package the dressing holds.
    let plug_format = |view: &crate::studio::window::character::DressView, id: &str| {
        view.export
            .resolver
            .get(&id.parse().unwrap())
            .unwrap()
            .entry()
            .format
    };
    let rigid = "item/5_0860_00_0.csplug";
    assert_eq!(plug_format(window.character.view.as_ref().unwrap(), rigid), 3);

    // CHR-035: the plug with its file dresses, carrying its character.
    window.apply(Action::Character(CharacterAction::Equip {
        slot: "right_hand".into(),
        item: Some(SKELETAL_PRESENT),
    }));
    window.wait_for_character();
    headless.frame(&mut window, &UiInput::default());
    let view = window.character.view.as_ref().unwrap();
    let skeletal = "item/3_0200_00_0.skeletal.csplug";
    let plug = view
        .result
        .plugs
        .iter()
        .find(|plug| plug.asset.as_str() == skeletal)
        .unwrap_or_else(|| panic!("{:#?}", view.result));
    assert!(plug.in_package);
    let carried = plug.skeletal.as_ref().unwrap();
    assert_eq!(carried.character.as_str(), "item/inner.cschr");
    assert_eq!(carried.clip_map, crate::skeletal_plug::clip_map());
    let descriptor =
        cs_formats::character::plug::parse(&view.export.resolver.read(&skeletal.parse().unwrap()).unwrap())
            .unwrap();
    assert_eq!(descriptor.joint, cs_formats::character::plug::JointRef::Index(1));
    assert_eq!(descriptor.trail.as_ref().unwrap().steps, 30);
    assert!(descriptor.effect_mesh.is_some() && descriptor.mesh.is_none());
    assert!(
        view.export
            .resolver
            .get(&"item/inner.cschr".parse().unwrap())
            .is_some()
    );
    let used = window.character.used.items.clone();
    assert!(
        used.iter().any(|line| line
            .starts_with(&format!("Plug right: {skeletal} from item/3_0200_00_0.n3chrplug"))
            && line.contains("carrying item/inner.cschr (8 clip map rows)")),
        "{used:#?}"
    );
    // PKG-051 (Q-1868): the items compiled with a skeletal plug record plug 4; the rigid plug compiled before stays 3.
    assert_eq!(plug_format(view, skeletal), 4);
    assert_eq!(plug_format(view, rigid), 3);
}

/// Q-1873 (51b §5.6, "Variants"): the skeletal flag is the base row's, so a variant that overrides a skeletal-plug
/// item's model stays a skeletal plug, of the `.n3chrplug` that names the overridden model: variant 5 of an item whose
/// own model has no file dresses as the skeletal plug of its model's file; variant 6, whose model has no file, draws
/// nothing and names that file (Q-1867), in the used list and the data run's missing plugs. Q-1873 also: the later
/// clip table's clips bind by §8.2's slot indices, and those past them are listed by index (`clip_<index>`) and bound
/// to nothing.
#[test]
fn conv_070_q_1873_a_variant_overriding_a_skeletal_items_model_stays_skeletal() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    later_character_client(&client);
    let registry = crate::stock_registry().unwrap();
    let out = temp.path().join("out");
    let tables = convert_tables(&registry, &client, None, &out, Default::default());
    let package = tables.package.unwrap_or_else(|| panic!("{:?}", tables.report));
    let report = fs::read_to_string(out.join("report.json")).unwrap();
    assert!(report.contains("item/3_0400_00_0.n3chrplug"), "{report}");
    assert!(!report.contains("item/3_0300_00_0.n3cplug"), "{report}");
    let model = CharacterModel::read(&package).unwrap();

    let base = model.skeletal_plug(SKELETAL_VARIED).unwrap();
    assert_eq!((base.model, base.plug.as_deref()), (30_100_000, None));
    let present = model.skeletal_plug(SKELETAL_VARIED + 5).unwrap();
    assert_eq!(present.item, SKELETAL_VARIED);
    assert_eq!(
        (present.model, present.plug.as_deref()),
        (30_300_000, Some("item/3_0300_00_0.n3chrplug"))
    );
    assert_eq!(present.reason(SKELETAL_VARIED + 5), None);
    let missing = model.skeletal_plug(SKELETAL_VARIED + 6).unwrap();
    assert_eq!((missing.model, missing.plug.as_deref()), (30_400_000, None));
    assert_eq!(missing.file(), "item/3_0400_00_0.n3chrplug");
    assert_eq!(model.skeletal_counts(), (3, 1));

    // Variant 5 dresses as the skeletal plug of its model's file, carrying its character.
    let (mut window, mut headless) = window_on(temp.path(), &client);
    window.apply(Action::Character(CharacterAction::Equip {
        slot: "right_hand".into(),
        item: Some(SKELETAL_VARIED + 5),
    }));
    window.wait_for_character();
    headless.frame(&mut window, &UiInput::default());
    let view = window.character.view.as_ref().unwrap();
    let plug = view
        .result
        .plugs
        .iter()
        .find(|plug| plug.asset.as_str() == "item/3_0300_00_0.skeletal.csplug")
        .unwrap_or_else(|| panic!("{:#?}", view.result));
    assert!(plug.in_package);
    assert_eq!(
        plug.skeletal.as_ref().unwrap().character.as_str(),
        "item/inner.cschr"
    );
    assert!(view.skeletal.is_empty());

    // Variant 6 draws nothing, naming its model's file.
    window.apply(Action::Character(CharacterAction::Equip {
        slot: "right_hand".into(),
        item: Some(SKELETAL_VARIED + 6),
    }));
    window.wait_for_character();
    headless.frame(&mut window, &UiInput::default());
    let used = window.character.used.items.clone();
    let reason = missing.reason(SKELETAL_VARIED + 6).unwrap();
    assert!(reason.contains("item/3_0400_00_0.n3chrplug"), "{reason}");
    assert!(used.contains(&format!("Empty right_hand: {reason}")), "{used:#?}");
    assert!(
        !used.iter().any(|line| line.starts_with("Plug right:")),
        "{used:#?}"
    );

    // Q-1873 (51b §5.6): §8.2's slots bound; the clips past them listed by index, bound to nothing.
    let mut studio = Studio::open(Workspace::open(&temp.path().join("bindings")).unwrap());
    let id = studio.add_source(SourceKind::Client, &client).unwrap();
    studio.scan(&registry, &mut |_| {}, &Cancel::default()).unwrap();
    let source = studio.source(&id).unwrap().clone();
    let scan = studio.scan_of(&id).unwrap().clone();
    let data = load_or_convert(
        &registry,
        studio.workspace(),
        &source,
        &scan,
        None,
        Default::default(),
    )
    .unwrap();
    let (race, class) = data
        .model
        .races
        .iter()
        .flat_map(|race| {
            data.model
                .classes_of(race.id)
                .into_iter()
                .map(move |class| (race.id, class.id))
        })
        .find(|&(race, class)| data.model.looks_of(race, class).is_some())
        .unwrap();
    let dressing = dressing_of(&data.model, &Look::new(client.clone(), race, class)).unwrap();
    let dressed = Dresser::of(&data)
        .dress(&registry, &dressing, true, Default::default())
        .unwrap();
    let bound = dressed
        .clip_slots
        .iter()
        .filter(|slot| slot.binding.is_some())
        .map(|slot| slot.clip)
        .max()
        .unwrap();
    let past: Vec<(usize, &str, bool)> = dressed
        .clip_slots
        .iter()
        .filter(|slot| slot.clip > bound)
        .map(|slot| (slot.clip, slot.name.as_str(), slot.binding.is_some()))
        .collect();
    let expected: Vec<(usize, String, bool)> = (bound + 1..LATER_CLIPS)
        .map(|index| (index, format!("clip_{index}"), false))
        .collect();
    assert!(!expected.is_empty(), "no clip past §8.2's slots ({bound})");
    assert_eq!(
        past,
        expected
            .iter()
            .map(|(index, name, bound)| (*index, name.as_str(), *bound))
            .collect::<Vec<_>>()
    );
}

/// The weapon-effect items (51e §4): an extension row names glow 801; the next base row's element effect names glow
/// 811 over its extension row's 801; the last's extension row names effect 821, whose bundle the client lacks.
const GLOW_SWORD: u32 = 210_002_000;
const ELEMENT_SWORD: u32 = 210_003_000;
const DARK_SWORD: u32 = 210_004_000;
/// The plug the three share (model 50,870,000), with an effect mesh (51b §5.4).
const GLOW_PLUG: &str = "item/5_0870_00_0.n3cplug";

/// The synthetic client with weapon effects (51e §4, §5.1): the three swords above, their extension tables 1 to 3 (each
/// row 1, column 5 the effect), the effect table naming a billboard bundle for 801 and 811, a particle tail bundle for
/// 802, 812 and 822, and for 821 a bundle the client lacks.
fn effect_client(root: &Path) {
    effect_client_with(root, &[]);
}

/// A hand item's base row of the effect client: extension table `table`, item kind `kind`, element effect `element`.
fn hand_item(table: i64, kind: i64, element: i64) -> Vec<(usize, i64)> {
    vec![
        (2, table),
        (7, 50_870_000),
        (11, kind),
        (13, 3),
        (14, 1),
        (15, 1),
        (26, element),
    ]
}

/// The client of [`effect_client`] with the base rows `extra` too (number, numeric cells).
fn effect_client_with(root: &Path, extra: &[(u32, Vec<(usize, i64)>)]) {
    let mut bases = vec![
        (GLOW_SWORD, hand_item(1, 22, 0)),
        (ELEMENT_SWORD, hand_item(2, 22, 811_000)),
        (DARK_SWORD, hand_item(3, 22, 0)),
    ];
    bases.extend(extra.iter().cloned());
    character_client_with(root, &bases);
    for (table, effect) in [(1, 801), (2, 801), (3, 821)] {
        let variants = [row(&ITEM_EXTENSION, &[(1, 1), (5, effect)], &[])];
        write(
            root,
            &format!("data/item_ext_{table}_us.tbl"),
            tbl(&ITEM_EXTENSION, &variants),
        );
    }
    write(
        root,
        "data/fx.tbl",
        fx_table(&[
            (801, "FX\\Glow_Skin.FXB"),
            (802, "fx/glow_tail.fxb"),
            (811, "fx/element_skin.fxb"),
            (812, "fx/glow_tail.fxb"),
            (821, "fx/missing.fxb"),
            (822, "fx/glow_tail.fxb"),
        ]),
    );
    write(root, "fx/glow_skin.fxb", fx_bundle(2, 0, 7));
    write(root, "fx/element_skin.fxb", fx_bundle(2, 0, 7));
    write(root, "fx/glow_tail.fxb", fx_bundle(1, 3, 5));
    write(root, GLOW_PLUG, fixture::plug("Demo\\Blade.N3PMesh", true));
}

/// The synthetic effect client's character data and a dresser of it, in `temp`.
fn effect_dresser(temp: &Path) -> (crate::plugin::Registry, CharacterModel, Dresser, PathBuf, PathBuf) {
    let client = temp.join("client");
    effect_client(&client);
    let registry = crate::stock_registry().unwrap();
    let tables = convert_tables(&registry, &client, None, &temp.join("data"), Default::default());
    let data = tables.package.unwrap_or_else(|| panic!("{:?}", tables.report));
    let model = CharacterModel::read(&data).unwrap();
    let dresser = Dresser::new(data.clone(), client.clone(), temp.join("dress"));
    (registry, model, dresser, client, data)
}

/// The look of the synthetic client with `item` in the right hand alone.
fn wielding(model: &CharacterModel, client: &Path, item: u32) -> cs_viewer::dressing::Dressing {
    let mut dressing = dressing_of(model, &look_of(client)).unwrap();
    dressing.equipment = vec![(RIGHT_HAND, item)];
    dressing
}

/// CONV-069 C2 (51e §4, §5.1, MAP-162): the character data holds the effect table, every bundle the client has named but
/// none converted, and preloads none; a weapon whose extension row names glow 801 gets it: the dressing converts the
/// glow's main and tail bundles with the plug, writes the glow descriptor, draws it on the plug's effect mesh and says
/// which files it came from. The export carries the glow as emissive meshes with `cs_blend` and the tail's parts as
/// `fx:` nodes on the plug (ENG-166).
#[test]
fn conv_069_an_extension_rows_effect_dresses_and_exports() {
    let temp = tempfile::tempdir().unwrap();
    let (registry, model, mut dresser, client, data) = effect_dresser(temp.path());
    let effects: toml::Table =
        toml::from_str(&fs::read_to_string(data.join("tables/effects.toml")).unwrap()).unwrap();
    let rows = effects["row"].as_array().unwrap();
    let row = |id: i64| {
        rows.iter()
            .find(|row| row["id"].as_integer() == Some(id))
            .unwrap()
    };
    assert_eq!(row(801)["effect"].as_str(), Some("fx/glow/801.csglow"));
    assert_eq!(row(811)["effect"].as_str(), Some("fx/glow/811.csglow"));
    assert_eq!(row(802)["effect"].as_str(), Some("fx/glow_tail.cseffect"));
    assert!(row(821).get("effect").is_none(), "the client lacks its bundle");
    assert!(rows.iter().all(|row| row["preload"].as_bool() == Some(false)));
    assert!(
        !data.join("fx").exists(),
        "no bundle or glow converted with the data"
    );

    let dressing = wielding(&model, &client, GLOW_SWORD + 1);
    let dressed = dresser
        .dress(&registry, &dressing, true, Default::default())
        .unwrap();
    assert_eq!(
        dressed.converted,
        ["fx/glow_skin.fxb", "fx/glow_tail.fxb", GLOW_PLUG],
        "{:#?}",
        dressed.report
    );
    assert!(dressed.package.join("fx/glow/801.csglow").is_file());
    let visual = &dressed.result.visuals[0];
    assert_eq!(visual.glow_effect, Some(801));
    assert_eq!(
        dressed.effects,
        [WeaponEffect {
            hand: Hand::Right,
            item: (RIGHT_HAND, GLOW_SWORD + 1),
            effect: 801,
            named_by: "extension",
            drawn: Some(801),
            glow: Some("fx/glow/801.csglow".into()),
            bundles: vec![
                EffectBundle {
                    row: 801,
                    role: "main",
                    asset: Some("fx/glow_skin.cseffect".into()),
                    file: Some("fx/glow_skin.fxb".into()),
                    missing: None,
                },
                EffectBundle {
                    row: 802,
                    role: "tail",
                    asset: Some("fx/glow_tail.cseffect".into()),
                    file: Some("fx/glow_tail.fxb".into()),
                    missing: None,
                },
            ],
            nothing: None,
        }]
    );

    // ENG-166: the glow's layers are emissive meshes with `cs_blend`, its tail's part an `fx:` node on the plug.
    let out = temp.path().join("exports/glow.glb");
    export::write_glb(
        dressed.export.clone(),
        export::request(&dressed.dressing, Vec::new()),
        &out,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    let json = glb_json(&fs::read(&out).unwrap());
    let list = |key: &str| json[key].as_array().cloned().unwrap_or_default();
    let (nodes, meshes, materials) = (list("nodes"), list("meshes"), list("materials"));
    let named = |prefix: &str| -> Vec<&serde_json::Value> {
        nodes
            .iter()
            .filter(|node| node["name"].as_str().is_some_and(|name| name.starts_with(prefix)))
            .collect()
    };
    let glowing: Vec<_> = named("glow:right:")
        .into_iter()
        .filter_map(|node| node["mesh"].as_u64())
        .flat_map(|mesh| {
            meshes[mesh as usize]["primitives"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .filter_map(|primitive| primitive["material"].as_u64())
        .map(|material| &materials[material as usize])
        .collect();
    assert!(!glowing.is_empty(), "{:#}", json["nodes"]);
    for material in &glowing {
        assert!(material["extras"]["cs_blend"].is_string(), "{material:#}");
        assert!(material["emissiveFactor"].is_array(), "{material:#}");
    }
    let tails = named("fx:fx/glow_tail.cseffect:");
    assert!(!tails.is_empty(), "{:#}", json["nodes"]);
    let plug = nodes
        .iter()
        .position(|node| {
            node["name"]
                .as_str()
                .is_some_and(|name| name.starts_with("plug:"))
        })
        .unwrap();
    let children: Vec<String> = nodes[plug]["children"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|child| {
            nodes[child.as_u64().unwrap() as usize]["name"]
                .as_str()
                .map(str::to_owned)
        })
        .collect();
    assert!(
        children.iter().any(|name| name.starts_with("glow:right:")),
        "{children:?}"
    );
    assert!(
        children
            .iter()
            .any(|name| name.starts_with("fx:fx/glow_tail.cseffect:")),
        "{children:?}"
    );
}

/// CONV-069 C2, MAP-162 (51e §4, FXR-086, Q-1883): a base row whose element effect names glow 811 over its extension
/// row's 801, the extension row naming no base item. 51e §4 chooses 811, and so does the profile's `weapon_visuals`
/// rule over the converted columns, so the dressing draws glow 811 on the hand, not the item's own `glow_effect` 801
/// (MAP-324) that the dresser would fall back to if the rule gave no result (ARCH-052).
#[test]
fn conv_069_an_item_rows_effect_is_named() {
    let temp = tempfile::tempdir().unwrap();
    let (registry, model, mut dresser, client, _) = effect_dresser(temp.path());
    let dressing = wielding(&model, &client, ELEMENT_SWORD + 1);
    let dressed = dresser
        .dress(&registry, &dressing, true, Default::default())
        .unwrap();
    let [effect] = dressed.effects.as_slice() else {
        panic!("{:#?}", dressed.effects);
    };
    assert_eq!(
        (effect.effect, effect.named_by, effect.drawn),
        (811, "item", Some(811))
    );
    assert_eq!(effect.glow.as_deref(), Some("fx/glow/811.csglow"));
    assert_eq!(effect.nothing, None);
    assert_eq!(
        effect
            .bundles
            .iter()
            .map(|bundle| (bundle.row, bundle.role))
            .collect::<Vec<_>>(),
        [(811, "main"), (812, "tail")]
    );
}

/// The staff (item kind 110) and the sword whose extension row names its base item, of [`visuals_client`].
const STAFF: u32 = 210_005_000;
const OWNED_SWORD: u32 = 210_006_000;

/// The effect client with a staff whose element effect names glow 900, on extension table 4, and a sword whose
/// element effect names glow 811, on extension table 5. Extension rows: 1 the effect (column 5), 3 the base item, 8
/// the magic kind, 22 to 25 the fire, ice, lightning and poison damage. The staff's row 5 names effect 801 with no fire,
/// ice or lightning damage, only poison.
fn visuals_client(root: &Path) {
    effect_client_with(
        root,
        &[
            (STAFF, hand_item(4, 110, 900_000)),
            (OWNED_SWORD, hand_item(5, 22, 811_000)),
        ],
    );
    for (table, rows) in [
        (
            4,
            vec![
                vec![(1, 1), (5, 801), (22, 10), (23, 10), (24, 3)],
                vec![(1, 2), (5, 801), (22, 5), (23, 70), (24, 9)],
                vec![(1, 3), (5, 801), (8, 4), (22, 1), (23, 2), (24, 3)],
                vec![(1, 4), (22, 64)],
                vec![(1, 5), (5, 801), (25, 70)],
            ],
        ),
        (
            5,
            vec![vec![(1, 1), (3, i64::from(OWNED_SWORD)), (5, 801), (25, 64)]],
        ),
    ] {
        let rows: Vec<Vec<Cell>> = rows
            .iter()
            .map(|cells| row(&ITEM_EXTENSION, cells, &[]))
            .collect();
        write(
            root,
            &format!("data/item_ext_{table}_us.tbl"),
            tbl(&ITEM_EXTENSION, &rows),
        );
    }
}

/// The synthetic visuals client's character data, its model and its dressing view, in `temp`.
fn visuals_data(temp: &Path) -> (PathBuf, CharacterModel, DressBase) {
    let client = temp.join("client");
    visuals_client(&client);
    let registry = crate::stock_registry().unwrap();
    let tables = convert_tables(&registry, &client, None, &temp.join("data"), Default::default());
    let data = tables.package.unwrap_or_else(|| panic!("{:?}", tables.report));
    let model = CharacterModel::read(&data).unwrap();
    let base = DressBase::open(&data, &temp.join("dress")).unwrap();
    (data, model, base)
}

/// MAP-162 (51e §4, FXR-086, Q-1883): the profile's `weapon_visuals` rule, run by the converter over every item number
/// of the converted tables through the engine's item views and script host, fails on none and gives 51e §4's visuals
/// from the converted columns: a staff's glow by its strongest of fire, ice and lightning (a tie going to the earlier:
/// fire tied with ice gives fire) and no glow when all three are 0 (Q-1896), a sword's element glow only when its
/// extension row names no base item, else the extension's effect; the trail by element, counting from 64, or from 1 for
/// magic kind 4; the hit effect two rows past the extension's effect. Its glow is 51e §4's choice (`ko/weapon_effects`)
/// for every hand item whose extension effect's row names a glow: the staff without a glow has a row without one, which
/// the item list reads as no glow, and the dressing lists no weapon effect for it unless it gives the hand a glow.
#[test]
fn map_162_the_weapon_visuals_rule_reads_the_converted_columns_q_1883() {
    use std::num::NonZeroU32;

    let temp = tempfile::tempdir().unwrap();
    let (data, model, base) = visuals_data(temp.path());
    let numbers = model.item_numbers();
    assert!(
        numbers.contains(&GREATSWORD) && numbers.contains(&(STAFF + 4)),
        "{numbers:?}"
    );
    let run = base.weapon_visuals_run(numbers.iter().copied());
    assert!(run.scripted);
    assert_eq!(run.items, numbers.len());
    assert_eq!(
        (run.failed.as_slice(), run.not_run.as_slice()),
        (&[][..], &[][..])
    );

    const WHITE: [u8; 4] = [255, 255, 255, 255];
    const FIRE: [u8; 4] = [255, 255, 0, 255];
    const ICE: [u8; 4] = [180, 200, 255, 255];
    const POISON: [u8; 4] = [255, 0, 255, 255];
    let visuals = |glow: u32, trail: [u8; 4], hit: u32| WeaponVisuals {
        glow_effect: NonZeroU32::new(glow),
        trail_colour: Some(trail),
        hit_effect: NonZeroU32::new(hit),
    };
    for (item, expected) in [
        (GLOW_SWORD + 1, visuals(801, WHITE, 803)),
        (ELEMENT_SWORD + 1, visuals(811, WHITE, 803)),
        // Effect 821's bundle is missing, so the item has no `glow_effect` (MAP-324) and the rule no X.
        (DARK_SWORD + 1, visuals(0, WHITE, 0)),
        (STAFF + 1, visuals(900, WHITE, 803)),
        (STAFF + 2, visuals(910, ICE, 803)),
        (STAFF + 3, visuals(920, FIRE, 803)),
        (STAFF + 4, visuals(0, FIRE, 0)),
        // Q-1896: no fire, ice or lightning damage, so no glow; the poison trail and the hit effect stay.
        (STAFF + 5, visuals(0, POISON, 803)),
        (OWNED_SWORD + 1, visuals(801, POISON, 803)),
        (GREATSWORD + 1, visuals(0, WHITE, 0)),
    ] {
        assert_eq!(run.visuals.get(&item), Some(&expected), "item {item}");
    }

    let table = |name: &str| -> Vec<toml::Value> {
        let text = fs::read_to_string(data.join(format!("tables/{name}.toml"))).unwrap();
        let mut doc: toml::Table = toml::from_str(&text).unwrap();
        doc.remove("row").unwrap().as_array().unwrap().clone()
    };
    let glow_rows: BTreeSet<i64> = table("effects")
        .iter()
        .filter(|row| row.get("effect").is_some())
        .filter_map(|row| row["id"].as_integer())
        .collect();
    let named = table(crate::raw_table::WEAPON_EFFECTS);
    let compared: Vec<u32> = named
        .iter()
        .filter(|row| glow_rows.contains(&row["extension"].as_integer().unwrap()))
        .map(|row| {
            let item = u32::try_from(row["id"].as_integer().unwrap()).unwrap();
            let chosen = row.get("glow").map(|glow| {
                NonZeroU32::try_from(u32::try_from(glow.as_integer().unwrap()).unwrap()).unwrap()
            });
            let drawn = run.visuals.get(&item).and_then(|visuals| visuals.glow_effect);
            assert_eq!(drawn, chosen, "item {item}");
            item
        })
        .collect();
    // Glow sword, element sword, staff rows 1 to 3 and 5, owned sword: the dark sword's effect 821 names no converted
    // row, and the staff's row 4 names no effect.
    assert_eq!(
        compared,
        [
            GLOW_SWORD + 1,
            ELEMENT_SWORD + 1,
            STAFF + 1,
            STAFF + 2,
            STAFF + 3,
            STAFF + 5,
            OWNED_SWORD + 1
        ],
        "{named:?}"
    );
    let staff_row = named
        .iter()
        .find(|row| row["id"].as_integer() == Some(i64::from(STAFF + 5)))
        .unwrap();
    assert_eq!(
        (staff_row.get("glow"), staff_row["extension"].as_integer()),
        (None, Some(801))
    );
    let staff = model.base_of(STAFF + 1).unwrap();
    let effects: std::collections::BTreeMap<u32, Option<u32>> = model
        .variants_of(staff, 1)
        .iter()
        .map(|choice| (choice.number, choice.effect))
        .collect();
    assert_eq!(
        effects.into_iter().collect::<Vec<_>>(),
        [
            (STAFF, None),
            (STAFF + 1, Some(900)),
            (STAFF + 2, Some(910)),
            (STAFF + 3, Some(920)),
            (STAFF + 4, None),
            (STAFF + 5, None)
        ]
    );

    // The dressing: no glow on the hand and no weapon effect listed; a glow the dressing gave (801, converted for the
    // glow sword first) would be listed as not 51e §4's.
    let registry = crate::stock_registry().unwrap();
    let client = temp.path().join("client");
    let mut dresser = Dresser::new(data.clone(), client.clone(), temp.path().join("dresser"));
    dresser
        .dress(
            &registry,
            &wielding(&model, &client, GLOW_SWORD + 1),
            true,
            Default::default(),
        )
        .unwrap();
    let dressed = dresser
        .dress(
            &registry,
            &wielding(&model, &client, STAFF + 5),
            true,
            Default::default(),
        )
        .unwrap();
    assert_eq!(dressed.result.visuals[0].glow_effect, None);
    assert_eq!(dressed.effects, []);
    let mut result = dressed.result.clone();
    result.visuals[0].glow_effect = Some(801);
    let listed = super::effects::EffectData::read(&data).unwrap().weapon_effects(
        &result,
        &dressed.export.resolver,
        |_| None,
        |_| true,
    );
    let [effect] = listed.as_slice() else {
        panic!("{listed:#?}");
    };
    assert_eq!(
        (effect.effect, effect.named_by, effect.drawn),
        (801, "extension", Some(801))
    );
    assert!(
        effect
            .nothing
            .as_deref()
            .is_some_and(|why| why.contains("51e §4 chooses no glow")),
        "{effect:#?}"
    );
}

/// MAP-162 (ARCH-052, T-CONV-14): the converter's run of the `weapon_visuals` rule lists each item the rule fails on,
/// and the items left once the engine's host disables a rule that fails too often in a row.
#[test]
fn map_162_the_rule_run_lists_the_items_it_fails_on() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    visuals_client(&client);
    let registry = crate::stock_registry().unwrap();
    let tables = convert_tables(
        &registry,
        &client,
        None,
        &temp.path().join("data"),
        Default::default(),
    );
    let data = tables.package.unwrap_or_else(|| panic!("{:?}", tables.report));
    let model = CharacterModel::read(&data).unwrap();
    let rule = data.join("profile/rules/weapon_visuals.luau");
    assert!(rule.is_file());
    for (name, script) in [
        (
            "one",
            format!(
                "return {{weapon_visuals = function(item)\n    if item.id == {} then error('synthetic') end\n    \
                 return {{}}\nend}}\n",
                STAFF + 2
            ),
        ),
        (
            "all",
            "return {weapon_visuals = function(item) return item.missing + 1 end}\n".to_owned(),
        ),
    ] {
        fs::write(&rule, script).unwrap();
        let base = DressBase::open(&data, &temp.path().join(name)).unwrap();
        let run = base.weapon_visuals_run(model.item_numbers());
        assert!(run.scripted && run.items > 10, "{name}: {}", run.items);
        if name == "one" {
            assert_eq!(run.failed, [STAFF + 2]);
            assert!(run.not_run.is_empty());
        } else {
            assert!(!run.failed.is_empty() && !run.not_run.is_empty(), "{run:?}");
            assert_eq!(run.failed.len() + run.not_run.len(), run.items);
        }
    }
}

/// FXR-085 (Q-1877): whether a hand's glow draws is the dressing's own finding. A glow the dressing lists in
/// `unloadable_glows` (here its plug's effect mesh, as the engine lists one that holds no mesh) is said to draw nothing,
/// with the asset and why, though its descriptor and bundles are in the package; one it does not list draws.
#[test]
fn fxr_085_a_glow_the_dressing_cannot_load_is_listed_q_1877() {
    let temp = tempfile::tempdir().unwrap();
    let (registry, model, mut dresser, client, data) = effect_dresser(temp.path());
    let dressing = wielding(&model, &client, GLOW_SWORD + 1);
    let dressed = dresser
        .dress(&registry, &dressing, true, Default::default())
        .unwrap();
    assert_eq!(dressed.result.unloadable_glows, []);
    assert_eq!(dressed.effects[0].nothing, None);
    let effects = super::effects::EffectData::read(&data).unwrap();
    let mut result = dressed.result.clone();
    result.unloadable_glows.push(UnloadableGlow {
        hand: Hand::Right,
        glow_effect: 801,
        asset: "item/5_0870_00_0.effect.glb".into(),
        reason: "the effect mesh holds no mesh".into(),
    });
    let listed = effects.weapon_effects(&result, &dressed.export.resolver, |_| None, |_| true);
    let [effect] = listed.as_slice() else {
        panic!("{listed:#?}");
    };
    assert_eq!(
        (effect.drawn, effect.glow.as_deref()),
        (Some(801), Some("fx/glow/801.csglow"))
    );
    assert_eq!(
        effect.nothing.as_deref(),
        Some(
            "glow 801 cannot load (item/5_0870_00_0.effect.glb: the effect mesh holds no mesh), so the plug draws \
             without it"
        )
    );
}

/// CONV-069 C2: a weapon whose extension row names effect 821, whose bundle the client lacks: the dressing draws nothing
/// for it, converts nothing for it and still dresses, and "What was used" lists the effect and the missing file.
#[test]
fn conv_069_a_missing_effect_file_is_listed() {
    let temp = tempfile::tempdir().unwrap();
    let (registry, model, mut dresser, client, _) = effect_dresser(temp.path());
    let dressing = wielding(&model, &client, DARK_SWORD + 1);
    let dressed = dresser
        .dress(&registry, &dressing, true, Default::default())
        .unwrap();
    assert_eq!(dressed.converted, [GLOW_PLUG]);
    assert_eq!(dressed.result.visuals[0].glow_effect, None);
    let [effect] = dressed.effects.as_slice() else {
        panic!("{:#?}", dressed.effects);
    };
    assert_eq!(
        (effect.effect, effect.drawn, effect.glow.as_deref()),
        (821, None, None)
    );
    assert_eq!(effect.bundles.len(), 1);
    assert_eq!(
        (
            effect.bundles[0].asset.as_deref(),
            effect.bundles[0].file.as_deref()
        ),
        (None, None)
    );
    let why = effect.nothing.as_deref().unwrap_or_default();
    assert!(
        why.contains("fx/missing.fxb") && why.contains("nothing is drawn"),
        "{why}"
    );

    // The tab's list, through the window.
    let (mut window, _headless) = dressed_window_of(&temp.path().join("tab"), effect_client);
    window.apply(Action::Character(CharacterAction::Equip {
        slot: "right_hand".into(),
        item: Some(DARK_SWORD + 1),
    }));
    window.wait_for_character();
    let lines = window.character.used_lines();
    assert!(
        lines.iter().any(|line| line.starts_with(
            "Weapon effect 821 of the right hand (item 210004001, its extension \
             row): no glow, main 821 (none)"
        ) && line.contains("fx/missing.fxb")),
        "{lines:#?}"
    );
}
