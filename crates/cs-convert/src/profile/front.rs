//! Front-end profile output for MAP-190–205 and KOP-070–079.

mod later_hud;
mod later_login;
mod later_scene;
mod later_select;
pub(crate) mod login;
mod older_scene;
mod scene;

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
};

use crate::index::DataFile;

use cs_formats::layout::{self, registry};
use cs_pack_core::{AssetId, AssetKind, Role, folder::AudioSource};
use cs_profile::engine::front::{FRONT_FILE, LOADING_FILE, MESSAGES_FILE, SCREENS_FILE, SPLASH_FILE};
use ko_formats::{
    server_ini::{MAX_BYTES, version_files},
    tables::{texts::TextTable, uis::UiTable},
};
use serde::Deserialize;
use toml::{Table, Value};

use crate::{
    asset::{Target, ValidatedAsset},
    cli::sound::MappedSound,
    index::{ClientIndex, FileClass, extension},
    plugin::{ConversionContext, FormatResult},
    report::{Deviation, Report, Warning, WarningClass},
    strings::{escape_braces, rewrite_markup, rewrite_placeholders},
    writer::Package,
};

const SERVER_INI: &str = "server.ini";
const TEXTS: &str = "data/texts_us.tbl";
const UI_TABLE: &str = "data/uis_us.tbl";
const LOOKS_TABLE: &str = "tables/looks.toml";
const LOADING_WINDOWS: [&str; 3] = ["loading_karus", "loading_elmorad", "loading_event"];
/// MAP-172 (MAP-190's roots): `front.music` and the splash sound, opened by a fixed name (CONV-012, Q-1567).
pub(crate) const MUSIC: &str = "snd/intro_sound.mp3";
const SPLASH_SOUND: &str = "snd/bless.wav";
pub(crate) const SOUNDS: [&str; 2] = [MUSIC, SPLASH_SOUND];
/// MAP-640 (Q-1555): the event-result swap textures (51h §11.3). They are always converted and kept, with or
/// without a server export; MAP-202 does not list them.
pub(crate) const WAR_LOADING_TEXTURES: [&str; 8] = [
    "ui/main_win01.dxt",
    "ui/main_win02.dxt",
    "ui/main_lose01.dxt",
    "ui/main_lose02.dxt",
    "ui/elmo_wina.dxt",
    "ui/elmo_winb.dxt",
    "ui/karu_wina.dxt",
    "ui/karu_winb.dxt",
];

/// MAP-202: the shipped front-end files the stock flow never shows (51h §12), reported as unused (CONV-012).
/// The warning, symbol and separate create and select layouts are found through the UI table in `Sources::load`.
fn never_shown(key: &str, login_scene: bool, later: bool) -> bool {
    // MAP-172A (Q-2221): with the login scene, `Intro\` is the scene's; its files are converted as the scene refers to
    // them.
    // Q-2237: so is the roar its sound row plays.
    ((key.starts_with("intro/") || key == "snd/bgm_login.mp3") && !login_scene)
        || key.starts_with("knightmovie/")
        // `<n>_light_2`: loaded by the stock client but never applied (MAP-193, 51h §8.5).
        || scene::is_unapplied_light(key, later)
        // The chair and cave shapes, the other `upc_*` files, `*_defaultlight*`, the `.n3scene` files and
        // `char_select.uif`: everything of `ChrSelect\` but the camera paths, lights 0 and 1 and the select rigs.
        // MAP-191B (Q-2331): with the later scene, its own paths and lights, and not the `<n>_*` cameras.
        || (key.starts_with("chrselect/") && !scene::is_scene_input(key, later) && !scene::is_select_rig(key))
        || matches!(
            key,
            "snd/char_select_turn.wav" | "item/upc_ka_pu_hair03.n3cpart"
        )
}

pub(crate) struct Sources {
    pub(crate) enabled: bool,
    pub(crate) omitted: BTreeSet<String>,
    /// MAP-172A (Q-2221): the login scene's roots, when the client has its folder; and MAP-191A's chair shapes.
    login: Vec<String>,
}

impl Sources {
    pub(crate) fn load(index: &ClientIndex, full_client: bool) -> Self {
        let later = later_scene::shipped(index);
        let enabled = full_client
            && index.files().any(|file| {
                let key = file.key();
                key.starts_with("chrselect/")
                    && (scene::is_scene_input(key, later) || scene::is_select_rig(key))
            });
        let mut omitted = BTreeSet::new();
        if enabled {
            // The normal registry pass reports errors in the UI resource table.
            if let Ok(table) = read_source(index, UI_TABLE, UiTable::read) {
                for row in &table.rows {
                    // MAP-198A (Q-2131): when the client ships no 1534 create or select layout (MAP-198's 122 and
                    // 121), its separate older ones (24 and 25) are the windows it draws, and are kept.
                    let ships = |column| row.path(column).and_then(|path| index.lookup(path)).is_some();
                    let older = !ships(121) || !ships(122);
                    for path in [24, 25, 104, 111]
                        .into_iter()
                        .filter(|column| !(older && matches!(column, 24 | 25)))
                        .filter_map(|column| row.path(column))
                    {
                        if let Some(file) = index.lookup(path) {
                            omitted.insert(file.key().to_owned());
                        }
                    }
                }
            }
            omitted.extend(
                index
                    .files()
                    .map(|file| file.key())
                    .filter(|key| never_shown(key, login::present(index), later))
                    .map(str::to_owned),
            );
        }
        let mut login = if enabled { login::roots(index) } else { Vec::new() };
        // MAP-191A (Q-2260): the older scenes' chair shapes, with the meshes and textures they name, are converted.
        if enabled {
            let older = older_scene::inputs(index);
            omitted.retain(|key| !older.contains(key));
            login.extend(older);
        }
        Self {
            enabled,
            omitted,
            login,
        }
    }

    /// CONV-066 (Q-1859): the front end's own inputs for a scoped run: its roots, the select scenes' inputs, the
    /// sounds it names and its windows' layouts; empty when the client has no front end.
    pub(crate) fn inputs(&self, index: &ClientIndex) -> FormatResult<Vec<String>> {
        if !self.enabled {
            return Ok(Vec::new());
        }
        let windows = windows()?;
        let layouts = crate::layout::window_layouts(index, |name| windows.contains(name));
        let later = later_scene::shipped(index);
        let scenes = index
            .files()
            .map(|file| file.key())
            .filter(|key| {
                key.starts_with("chrselect/")
                    && (scene::is_scene_input(key, later) || scene::is_select_rig(key))
            })
            .map(str::to_owned);
        let sounds = SOUNDS
            .into_iter()
            .filter_map(|sound| index.lookup(sound).map(|file| file.key().to_owned()));
        Ok(self.roots().chain(scenes).chain(sounds).chain(layouts).collect())
    }

    pub(crate) fn roots(&self) -> impl Iterator<Item = String> + '_ {
        scene::SELECT_RIGS
            .into_iter()
            .filter(|_| self.enabled)
            .flat_map(|(_, race)| ["n3joint", "n3anim"].map(|suffix| scene::rig_source(race, suffix)))
            .chain(self.login.iter().cloned())
    }
}

/// The front end's windows (MAP-198): its screens, the loading screens (KOP-078) and the splash's window.
/// MAP-198E (Q-2344): a later base's in-game windows drawn with its own layouts where they serve, once every profile
/// file is written.
pub(crate) fn apply_later_hud(
    index: &ClientIndex,
    package: &mut Package,
    report: &mut Report,
) -> FormatResult<()> {
    if report.look.is_none() {
        return Ok(());
    }
    let Some(table) = later_login::later_windows_table(index)? else {
        return Ok(());
    };
    later_hud::apply(index, package, &table, report)
}

pub(crate) fn windows() -> FormatResult<BTreeSet<String>> {
    let screens: Table = toml::from_str(include_str!("front/screens.toml"))?;
    let splash: Table = toml::from_str(include_str!("front/splash.toml"))?;
    let splash = splash.get("window").and_then(Value::as_str).unwrap_or("splash");
    let loading = loading_values()?;
    let variants = loading
        .get("variants")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|variant| variant.get("window").and_then(Value::as_str));
    Ok(screens
        .keys()
        .map(String::as_str)
        .chain(variants)
        .chain(LOADING_WINDOWS)
        .chain(["loading", splash])
        .map(str::to_owned)
        .collect())
}

pub(crate) fn select_character(package: &Package, race: u32) -> FormatResult<Option<AssetId>> {
    let Some((_, name)) = scene::SELECT_RIGS.into_iter().find(|&(id, _)| id == race) else {
        return Ok(None);
    };
    let id = Target::Character.asset_id(&scene::rig_source(name, "n3joint"))?;
    Ok(package.asset(&id).is_some().then_some(id))
}

pub(crate) fn select_scene(package: &Package, nation: u8) -> FormatResult<Option<AssetId>> {
    let name = match nation {
        1 => "ka",
        2 => "el",
        _ => return Ok(None),
    };
    let id = format!("profile/front/scenes/{name}.toml").parse()?;
    Ok(package.asset(&id).is_some().then_some(id))
}

/// MAP-198B (Q-2262): whether the package's create window is drawn as its own screen (`version::OLDER_FORMS`). A
/// package without a window registry has no create window.
pub(crate) fn create_screen(package: &Package) -> FormatResult<bool> {
    if package.asset(&registry::ASSET_ID.parse()?).is_none() {
        return Ok(false);
    }
    let older = older_windows(package)?;
    Ok(older_forms(package, &older, None)?
        .iter()
        .any(|form| form.window == "character_create"))
}

#[derive(Deserialize)]
struct Rows<T> {
    row: Vec<T>,
}

type ZoneRows = Rows<ZoneRow>;

#[derive(Deserialize)]
struct ZoneRow {
    id: u32,
    zone: String,
}

#[derive(Deserialize)]
struct Look {
    id: u32,
    face_pattern: Option<String>,
    hair_pattern: Option<String>,
}

pub(crate) fn write(
    context: &ConversionContext<'_>,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<()> {
    let zones: ZoneRows = toml::from_slice(&required(package, "tables/zones.toml")?.bytes)?;
    let mut assets = Vec::new();
    for ext in ["n3camera", "n3light"] {
        report.source_formats.entry(ext.into()).or_default().found = context
            .index
            .files()
            .filter(|file| file.class() == FileClass::Data && extension(file.key()) == Some(ext))
            .count();
    }
    let scene_written = scene::write(context.index, &zones, package, report, &mut assets)?;
    let login_scene = login::write(context.index, package, report, &mut assets)?;

    let mut values: Table = toml::from_str(include_str!("front/values.toml"))?;
    // MAP-191B (Q-2331): the later scene's four slots.
    if scene_written {
        table_mut(&mut values, "characters")?
            .insert("slots".into(), Value::Integer(later_scene::SLOTS as i64));
    }
    let version = if context.index.lookup(SERVER_INI).is_some() {
        let mut ini = Vec::new();
        context
            .index
            .open_server_version()?
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut ini)?;
        version_value(version_files(&ini)?)
    } else {
        warn(
            report,
            SERVER_INI,
            "MAP-201: missing version file. Used the ko1534 profile version",
        );
        "1.534".to_owned()
    };
    table_mut(&mut values, "loading")?.insert("version_value".into(), Value::String(version));
    version_values(&mut values, context.index.version())?;
    login::set_scene(&mut values, context.index.version(), login_scene)?;
    // MAP-198A (Q-2195): an older select window's values, whatever the version.
    let older_front = if context.index.version() == crate::version::ClientVersion::Ko1534 {
        BTreeSet::new()
    } else {
        older_windows(package)?
    };
    older_values(&mut values, &older_front, &mut report.front_values_waiting)?;
    let forms = older_forms(package, &older_front, Some(&mut *report))?;
    older_form_values(&mut values, &forms, report)?;
    // MAP-198D (Q-2332): a later client's own login and nation windows, over the look's.
    let later_windows = if package.asset(&registry::ASSET_ID.parse()?).is_some() {
        later_login::found(context.index, package)?
    } else {
        None
    };
    if let Some(windows) = &later_windows {
        later_login::apply(package, windows, report)?;
        later_login::values(&mut values)?;
    }
    // MAP-198C (Q-2331): its own select and create windows, when the pinned engine declares what they need.
    let select_found = if package.asset(&registry::ASSET_ID.parse()?).is_some() {
        later_select::found(context.index, package)?
    } else {
        later_select::Found::None
    };
    later_select::apply(package, &select_found, report)?;
    let select_drawn = matches!(select_found, later_select::Found::Drawn(_));
    if select_drawn {
        later_select::values(&mut values)?;
    }
    if let Some(music) = optional_sound(context.index, package, report, MUSIC, AssetKind::Music)? {
        values.insert("music".into(), Value::String(music));
    }
    assets.push(profile_asset(FRONT_FILE, &values)?);
    report.unused_files.remove(SERVER_INI);

    let mut splash: Table = toml::from_str(include_str!("front/splash.toml"))?;
    if let Some(sound) = optional_sound(context.index, package, report, SPLASH_SOUND, AssetKind::Sound)? {
        splash.insert("sound".into(), Value::String(sound));
    }
    // CONV-062 (Q-1840): a client of another version without a splash group has that group left out.
    if context.index.version() != crate::version::ClientVersion::Ko1534 {
        splash_groups_off(&mut splash, package, report, context.index.version())?;
    }
    assets.push(profile_asset(SPLASH_FILE, &splash)?);

    let mut loading = loading_values()?;
    // CONV-062: for a client of another version, a loading variant keeps only the zones the package has, and a
    // variant whose window or zones the client lacks is left out.
    if context.index.version() != crate::version::ClientVersion::Ko1534 {
        let registry = registry::read(&required(package, registry::ASSET_ID)?.bytes)?;
        let zone_ids: BTreeSet<u32> = zones.row.iter().map(|row| row.id).collect();
        if let Some(Value::Array(variants)) = loading.get_mut("variants") {
            variants.retain_mut(|variant| {
                let Some(variant) = variant.as_table_mut() else {
                    return true;
                };
                let window = variant.get("window").and_then(Value::as_str).unwrap_or_default().to_owned();
                let mut kept = registry.get(&window).is_some_and(|entry| entry.layout.is_some());
                if let Some(Value::Array(ids)) = variant.get_mut("zones") {
                    ids.retain(|id| {
                        id.as_integer()
                            .and_then(|id| u32::try_from(id).ok())
                            .is_some_and(|id| zone_ids.contains(&id))
                    });
                    kept &= !ids.is_empty();
                }
                if !kept {
                    report.warnings.insert(Warning {
                        file: LOADING_FILE.to_owned(),
                        class: WarningClass::Absent,
                        reason: format!(
                            "KOP-078: the {} client has no {window} window or none of its zones; the loading variant \
                             is left out (CONV-062)",
                            context.index.version()
                        ),
                    });
                }
                kept
            });
        }
    }
    assets.push(profile_asset(LOADING_FILE, &loading)?);
    let messages: Table = toml::from_str(include_str!("front/messages.toml"))?;
    assets.push(profile_asset(MESSAGES_FILE, &messages)?);

    let mut screens: Table = toml::from_str(include_str!("front/screens.toml"))?;
    if later_windows.is_some() {
        later_login::bindings(&mut screens)?;
    }
    if select_drawn {
        later_select::bindings(&mut screens)?;
    }
    let loading = table_mut(&mut screens, "loading")?.clone();
    for name in LOADING_WINDOWS {
        screens.insert(name.into(), Value::Table(loading.clone()));
    }
    // CONV-062: a client of another version without a screen's window has that screen absent.
    if context.index.version() != crate::version::ClientVersion::Ko1534 {
        let registry = registry::read(&required(package, registry::ASSET_ID)?.bytes)?;
        screens.retain(|window, _| {
            let present = registry.get(window).is_some_and(|entry| entry.layout.is_some());
            if !present {
                report.warnings.insert(Warning {
                    file: SCREENS_FILE.to_owned(),
                    class: WarningClass::Absent,
                    reason: format!(
                        "MAP-198: the {} client has no {window} window; the screen is left out (CONV-062)",
                        context.index.version()
                    ),
                });
            }
            present
        });
        screen_roles_mapped(&mut screens, report, context.index.version())?;
        let older = older_windows(package)?;
        older_roles_mapped(&mut screens, &older, package, report)?;
        older_form_roles(&mut screens, &forms, report)?;
        screen_roles_off(&mut screens, package, report, context.index.version())?;
        older_required(&screens, &older)?;
    }
    let scenes_start = scenes_start(
        assets
            .iter()
            .map(|asset| (asset.asset().id.as_str(), asset.asset().bytes.as_slice())),
    );
    way_in(&screens, &older_front, &values, scenes_start)?;
    // CONV-072 (Q-2300): a base detected as a later version registers no windows of its own; its controls are
    // checked once a look supplies them (`check_look_controls`).
    let windowless_later = package.asset(&registry::ASSET_ID.parse()?).is_none()
        && report
            .versions
            .as_ref()
            .is_some_and(crate::version::VersionReport::later_without_rules);
    if windowless_later {
        report
            .skipped_without_registry
            .insert("MAP-198: the front end's control check");
    } else {
        check_controls(&screens, &splash, package, report)?;
    }
    assets.push(profile_asset(SCREENS_FILE, &screens)?);

    let names: Table = toml::from_str(
        r#"
name_filter = { chat = false, case = "exact", uses = ["character"] }

[name]
chars = "ascii_alnum"
min_bytes = 1
max_bytes = 20
forbidden = " \n~`!@#$%^&*()-+=|\\<>,.?/{[}]\"'"
"#,
    )?;
    assets.push(ValidatedAsset::toml(
        "profile/strings.toml",
        AssetKind::Profile,
        Role::Both,
        &names,
    )?);
    let name_filter = name_filter_table(name_filter_words(context.options()).as_deref())?;
    assets.push(ValidatedAsset::toml(
        "tables/name_filter.toml",
        AssetKind::Table,
        Role::Both,
        &name_filter,
    )?);
    assets.push(profile_asset("profile/anim.toml", &animation()?)?);

    check_looks(package, report, context.index.version())?;
    report_deviations(report);
    package.add(assets)
}

/// CONV-062 (GST-052, Q-1949): each of the version's own front values (`version::front_values`) that the pinned
/// schema declares, put in the front file under its group. The pinned loader refuses an undeclared key, so the others
/// are not written: they wait, with their values (`waiting`), until an engine release declares them.
fn version_values(values: &mut Table, version: crate::version::ClientVersion) -> FormatResult<()> {
    if let Some(slide) = crate::version::create_slide(version) {
        let slide: Table = toml::from_str(slide)?;
        let create = values
            .entry("create")
            .or_insert_with(|| Value::Table(Table::new()))
            .as_table_mut()
            .ok_or("front value group create is not a table")?;
        let current = create
            .entry("slide")
            .or_insert_with(|| Value::Table(Table::new()))
            .as_table_mut()
            .ok_or("front value create.slide is not a table")?;
        current.extend(slide);
    }
    set_front_values(values, crate::version::front_values(version), None)
}

/// MAP-198A (Q-2195): with an older select window, of any nation, the older front values (`select_or_create`),
/// whatever the client's version; with an older login, its world order (GST-050A, Q-2263). Those the pinned schema does
/// not declare wait in `waiting`.
fn older_values(
    values: &mut Table,
    older: &BTreeSet<&'static str>,
    waiting: &mut BTreeMap<String, Value>,
) -> FormatResult<()> {
    if older.contains("character_select") {
        set_front_values(values, crate::version::OLDER_FRONT_VALUES, Some(&mut *waiting))?;
    }
    if older.contains("login") {
        set_front_values(values, crate::version::OLDER_LOGIN_VALUES, Some(waiting))?;
    }
    Ok(())
}

/// Each of the front values `pairs` (key, value) the pinned schema declares, written into `values`; the others go into
/// `waiting` when it is given.
fn set_front_values(
    values: &mut Table,
    pairs: &[(&str, crate::version::FrontValue)],
    mut waiting: Option<&mut BTreeMap<String, Value>>,
) -> FormatResult<()> {
    let schema = cs_profile::engine::profile_schema()?;
    for &(key, value) in pairs {
        if schema.entry(key).is_none() {
            if let Some(waiting) = waiting.as_deref_mut() {
                waiting.insert(key.to_owned(), value.to_value());
            }
            continue;
        }
        let (group, field) = key
            .strip_prefix("front.")
            .and_then(|key| key.split_once('.'))
            .ok_or_else(|| format!("{key} is not a front value"))?;
        values
            .entry(group)
            .or_insert_with(|| Value::Table(Table::new()))
            .as_table_mut()
            .ok_or_else(|| format!("front value group {group} is not a table"))?
            .insert(field.to_owned(), value.to_value());
    }
    Ok(())
}

/// The version's own front values the pinned schema does not declare, each with its value (the report's waiting
/// profile keys).
pub(crate) fn waiting(version: crate::version::ClientVersion) -> FormatResult<BTreeMap<String, Value>> {
    let schema = cs_profile::engine::profile_schema()?;
    Ok(crate::version::front_values(version)
        .iter()
        .filter(|(key, _)| schema.entry(key).is_none())
        .map(|&(key, value)| (key.to_owned(), value.to_value()))
        .collect())
}

/// STR-032: the blocked words: the realm owner's (`--name-filter`), else those found in the server programs
/// (`program_text`), else none (the profile's empty list).
fn name_filter_words(options: &crate::report::RunOptions) -> Option<Vec<String>> {
    options
        .name_filter
        .clone()
        .or_else(|| options.program_texts.name_filter_words())
}

/// STR-032: the blocked-word table, the given words or the profile's empty list.
fn name_filter_table(words: Option<&[String]>) -> FormatResult<Table> {
    let Some(words) = words else {
        return Ok(toml::from_str(include_str!(
            "../../profile-source/tables/name_filter.toml"
        ))?);
    };
    let rows = words
        .iter()
        .map(|word| Value::Table(Table::from_iter([("word".into(), Value::String(word.clone()))])))
        .collect();
    Ok(Table::from_iter([("row".into(), Value::Array(rows))]))
}

fn version_value(value: i32) -> String {
    let sign = if value.is_negative() { "-" } else { "" };
    let magnitude = value.unsigned_abs();
    format!("{sign}{}.{:03}", magnitude / 1000, magnitude % 1000)
}

/// Q-2121 (MAP-172): a front-end sound the client does not ship is left out, with no stand-in: the front end is
/// silent there, and the report warns once. A sound the client ships must convert.
fn optional_sound(
    index: &ClientIndex,
    package: &Package,
    report: &mut Report,
    file: &str,
    kind: AssetKind,
) -> FormatResult<Option<String>> {
    if index.lookup(file).is_none() {
        report.warnings.insert(Warning {
            file: file.to_owned(),
            class: WarningClass::Absent,
            reason: format!("MAP-172 (Q-2121): the client has no {file}; the front end plays nothing there"),
        });
        return Ok(None);
    }
    sound(index, package, file, kind).map(Some)
}

fn sound(index: &ClientIndex, package: &Package, file: &str, kind: AssetKind) -> FormatResult<String> {
    let sound = MappedSound::new(index, file)?;
    let asset = package
        .asset(&sound.id)
        .ok_or_else(|| format!("MAP-172: missing converted {file}"))?;
    if asset.kind != kind {
        return Err(format!("MAP-172: {file} must be converted as {kind}").into());
    }
    // cs-pack encodes the staged WAV to Opus at build time.
    let (_, id) = AudioSource::resolve(&sound.id, false)?.ok_or("expected WAV audio source")?;
    Ok(id.to_string())
}

/// KOP-078's loading variants. MAP-640 writes no war variant (Q-1193): the stock client never shows the lunar
/// loading layout, and its event won/lost pictures follow an event-zone result MAP-198 does not convert. Those
/// pictures are still converted (`WAR_LOADING_TEXTURES`) for a later event spec.
fn loading_values() -> FormatResult<Table> {
    Ok(toml::from_str(include_str!("front/loading.toml"))?)
}

fn table_mut<'a>(root: &'a mut Table, key: &str) -> FormatResult<&'a mut Table> {
    root.get_mut(key)
        .and_then(Value::as_table_mut)
        .ok_or_else(|| format!("missing front-end source table {key}").into())
}

fn required<'a>(package: &'a Package, id: &str) -> FormatResult<&'a crate::asset::Asset> {
    package
        .asset(&id.parse()?)
        .ok_or_else(|| format!("MAP-190: missing converted {id}").into())
}

fn read_source<T, E: std::fmt::Display>(
    index: &ClientIndex,
    path: &str,
    read: impl FnOnce(DataFile) -> Result<T, E>,
) -> FormatResult<T> {
    let input = index.open(path)?;
    read(input).map_err(|error| format!("{path}: {error}").into())
}

/// CONV-072 (Q-2300): the front end's controls checked against the windows a look brought to a base detected as a
/// later version, which registered none of its own when its front end was written.
pub(crate) fn check_look_controls(package: &Package, report: &mut Report) -> FormatResult<()> {
    let read = |id: &str| -> FormatResult<Table> { Ok(toml::from_slice(&required(package, id)?.bytes)?) };
    let (screens, splash) = (read(SCREENS_FILE)?, read(SPLASH_FILE)?);
    check_controls(&screens, &splash, package, report)
}

/// CONV-073 (Q-2104): a front-end look over a base package whose registry holds the look's front-end windows: the
/// look version's front-end entries written for its layouts, as `write` writes them for a client of that version.
/// Its screen roles mapped and turned off, its splash groups left out, and its login values (GST-052, GST-059).
/// Every window stays in the registry, so no screen or loading variant is left out.
pub(crate) fn apply_look(
    package: &mut Package,
    report: &mut Report,
    version: crate::version::ClientVersion,
) -> FormatResult<()> {
    let read = |package: &Package, id: &str| -> FormatResult<Table> {
        Ok(toml::from_slice(&required(package, id)?.bytes)?)
    };
    let mut values = read(package, FRONT_FILE)?;
    version_values(&mut values, version)?;
    // MAP-172A (Q-2221): an older look brings its login scene, when the package holds it.
    let login_scene = package.asset(&login::asset_id().parse()?).is_some();
    login::set_scene(&mut values, version, login_scene)?;
    let older = older_windows(package)?;
    older_values(&mut values, &older, &mut report.front_values_waiting)?;
    let forms = older_forms(package, &older, Some(&mut *report))?;
    older_form_values(&mut values, &forms, report)?;
    package.replace(profile_asset(FRONT_FILE, &values)?)?;
    let mut splash = read(package, SPLASH_FILE)?;
    splash_groups_off(&mut splash, package, report, version)?;
    package.replace(profile_asset(SPLASH_FILE, &splash)?)?;
    let mut screens = read(package, SCREENS_FILE)?;
    screen_roles_mapped(&mut screens, report, version)?;
    older_roles_mapped(&mut screens, &older, package, report)?;
    older_form_roles(&mut screens, &forms, report)?;
    screen_roles_off(&mut screens, package, report, version)?;
    older_required(&screens, &older)?;
    let scenes_start = scenes_start(package.ids().filter_map(|id| {
        let asset = package.asset(id)?;
        Some((asset.id.as_str(), asset.bytes.as_slice()))
    }));
    way_in(&screens, &older, &values, scenes_start)?;
    check_controls(&screens, &splash, package, report)?;
    package.replace(profile_asset(SCREENS_FILE, &screens)?)?;
    Ok(())
}

/// `profile/anim.toml`, the same for every client version: the preview binding, and KOP-110's player lower and upper
/// body joint ranges (ANI-042, Q-2291), without which no player swings, flinches or guards on the upper body while
/// moving, with an upper-body clip holding its end frame as it closes (Q-2293).
fn animation() -> FormatResult<Table> {
    Ok(Table::from_iter([
        (
            "bindings".into(),
            Value::try_from(["player preview - 0 index:0"])?,
        ),
        ("lower_range".into(), Value::try_from([16, 23])?),
        ("upper_range".into(), Value::try_from([1, 15])?),
        ("upper_closing".into(), Value::from("hold")),
    ]))
}

fn profile_asset(id: &str, doc: &Table) -> FormatResult<ValidatedAsset> {
    ValidatedAsset::toml(id, AssetKind::Profile, Role::Client, doc)
}

fn warn(report: &mut Report, file: &str, reason: impl Into<String>) {
    report.warnings.insert(Warning {
        file: file.to_owned(),
        class: WarningClass::KnownDefect,
        reason: reason.into(),
    });
}

fn check_controls(
    screens: &Table,
    splash: &Table,
    package: &Package,
    report: &mut Report,
) -> FormatResult<()> {
    let registry = registry::read(&required(package, registry::ASSET_ID)?.bytes)?;
    for (window, controls) in screens {
        let controls = controls.as_table().ok_or("invalid screen source")?;
        for (id, layout) in layouts(window, &registry, package)? {
            for path in controls.values() {
                let path = path.as_str().ok_or("invalid control path source")?;
                for path in expand_path(window, path) {
                    if !path.is_empty() && layout.root.find_path(path.split('/')).is_none() {
                        warn(
                            report,
                            &id,
                            format!("MAP-200: unresolved {window} control {path}"),
                        );
                    }
                }
            }
        }
    }
    for (id, layout) in layouts("loading", &registry, package)? {
        let [left, top, right, bottom] = layout.root.rect;
        if [right - left, bottom - top] != [1024, 768] {
            warn(
                report,
                &id,
                "MAP-205: common loading root differs from the specified size. Preserved the authored bounds",
            );
        }
    }
    check_splash(splash, &registry, package, report)
}

/// MAP-199: each splash group is a child of the splash window's layout. A splash with no groups, as a client without
/// a splash window gets (MAP-198A, GST-030), has no layout to check.
fn check_splash(
    splash: &Table,
    registry: &registry::WindowRegistry,
    package: &Package,
    report: &mut Report,
) -> FormatResult<()> {
    let groups = splash
        .get("groups")
        .and_then(Value::as_array)
        .ok_or("missing splash groups")?;
    let splash_layouts = if groups.is_empty() {
        Vec::new()
    } else {
        layouts("splash", registry, package)?
    };
    for (id, layout) in splash_layouts {
        for group in groups {
            let name = group
                .get("id")
                .and_then(Value::as_str)
                .ok_or("missing splash group ID")?;
            if layout.root.find_child(name).is_none() {
                warn(report, &id, format!("MAP-199: missing splash group {name}"));
            }
        }
    }
    Ok(())
}

/// CONV-062 (GST-059, Q-1948): for a client of another version, each screen role the version maps onto its own
/// control (`version::screen_roles`) takes that control's path, and is listed in the report's `versions` section. A
/// role the pinned engine's screen catalogue does not declare (its loader refuses an unknown role) is not written: it
/// is listed as waiting, with its path, until an engine release declares it. A screen the package leaves out keeps
/// none.
fn screen_roles_mapped(
    screens: &mut Table,
    report: &mut Report,
    version: crate::version::ClientVersion,
) -> FormatResult<()> {
    for &(window, role, path) in crate::version::screen_roles(version) {
        let Some(controls) = screens.get_mut(window).and_then(Value::as_table_mut) else {
            continue;
        };
        let declared = screen_role_declared(window, role, path)?;
        if declared {
            controls.insert(role.to_owned(), Value::from(path));
        }
        if let Some(versions) = report.versions.as_mut() {
            let listed = if declared {
                &mut versions.screen_roles_mapped
            } else {
                &mut versions.screen_roles_waiting
            };
            listed
                .entry(window.to_owned())
                .or_default()
                .insert(role.to_owned(), path.to_owned());
        }
    }
    Ok(())
}

/// MAP-198A (Q-2129, Q-2131): the front-end windows drawn from their older layouts (`version::OLDER_FRONT_STEMS`).
fn older_windows(package: &Package) -> FormatResult<BTreeSet<&'static str>> {
    let registry = registry::read(&required(package, registry::ASSET_ID)?.bytes)?;
    let mut older = BTreeSet::new();
    for (window, stems) in crate::version::OLDER_FRONT_STEMS {
        let ids: Vec<&str> = match registry.get(window).and_then(|entry| entry.layout.as_ref()) {
            Some(registry::WindowLayout::Shared(id)) => vec![id.as_str()],
            Some(registry::WindowLayout::ByNation(ids)) => ids.values().map(String::as_str).collect(),
            None => continue,
        };
        let is_older = |id: &str| {
            let file = id.rsplit('/').next().unwrap_or(id);
            crate::version::is_older_front_stem(stems, file.strip_suffix(".cslayout").unwrap_or(file))
        };
        if !ids.is_empty() && ids.iter().all(|id| is_older(id)) {
            older.insert(window);
        }
    }
    Ok(older)
}

/// MAP-198A (Q-2129, Q-2132): an older window's roles take its own controls by meaning (`version::OLDER_FRONT_ROLES`),
/// listed in the report's `versions` section as CONV-062's mapped roles are.
fn older_roles_mapped(
    screens: &mut Table,
    older: &BTreeSet<&'static str>,
    package: &Package,
    report: &mut Report,
) -> FormatResult<()> {
    let registry = registry::read(&required(package, registry::ASSET_ID)?.bytes)?;
    for &(window, role, paths) in crate::version::OLDER_FRONT_ROLES {
        if !older.contains(window) {
            continue;
        }
        let Some(controls) = screens.get_mut(window).and_then(Value::as_table_mut) else {
            continue;
        };
        let layouts = layouts(window, &registry, package)?;
        let has = |path: &str| {
            expand_path(window, path).iter().any(|path| {
                layouts
                    .iter()
                    .any(|(_, layout)| layout.root.find_path(path.split('/')).is_some())
            })
        };
        // A role none of whose paths the window has keeps its 1534 path, turned off and reported below.
        let Some(&path) = paths.iter().find(|path| has(path)) else {
            continue;
        };
        controls.insert(role.to_owned(), Value::from(path));
        if let Some(versions) = report.versions.as_mut() {
            versions
                .screen_roles_mapped
                .entry(window.to_owned())
                .or_default()
                .insert(role.to_owned(), path.to_owned());
        }
    }
    Ok(())
}

/// MAP-198B (Q-2258 to Q-2262): the forms of `version::OLDER_FORMS` whose older window's layouts all have the named
/// controls. An older window whose layout lacks them keeps the default form, and is reported when `report` is given.
fn older_forms(
    package: &Package,
    older: &BTreeSet<&'static str>,
    mut report: Option<&mut Report>,
) -> FormatResult<Vec<&'static crate::version::OlderForm>> {
    // No older window, no form: a base detected as a later version has no registry yet (Q-2300).
    if older.is_empty() {
        return Ok(Vec::new());
    }
    let registry = registry::read(&required(package, registry::ASSET_ID)?.bytes)?;
    let mut forms = Vec::new();
    for form in &crate::version::OLDER_FORMS {
        if !older.contains(form.window) {
            continue;
        }
        let layouts = layouts(form.window, &registry, package)?;
        let has = |control: &str| {
            layouts
                .iter()
                .all(|(_, layout)| layout.root.find_path(control.split('/')).is_some())
        };
        if form.controls.iter().all(|control| has(control)) {
            forms.push(form);
        } else if let Some(report) = report.as_deref_mut() {
            warn(
                report,
                SCREENS_FILE,
                format!(
                    "MAP-198B: the older {} window has no {}; it keeps the default form",
                    form.window,
                    form.controls.join(" and ")
                ),
            );
        }
    }
    Ok(forms)
}

/// MAP-198B (Q-2265): whether the pinned engine declares the whole of `form`: every one of its values and of its roles
/// `with_form`. Only then is the form written; otherwise all of it waits.
pub(crate) fn form_complete(form: &crate::version::OlderForm) -> FormatResult<bool> {
    let schema = cs_profile::engine::profile_schema()?;
    if !form.values.iter().all(|(key, _)| schema.entry(key).is_some()) {
        return Ok(false);
    }
    for &(role, path) in form.with_form {
        if !screen_role_declared(form.window, role, path)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// MAP-198B: each whole form's front values, written into `values`; a form the pinned engine does not declare whole has
/// all its values listed as waiting profile keys (`Report::front_values_waiting`), none written.
fn older_form_values(
    values: &mut Table,
    forms: &[&crate::version::OlderForm],
    report: &mut Report,
) -> FormatResult<()> {
    for form in forms {
        if form_complete(form)? {
            set_front_values(values, form.values, None)?;
        } else {
            report.front_values_waiting.extend(
                form.values
                    .iter()
                    .map(|&(key, value)| (key.to_owned(), value.to_value())),
            );
        }
    }
    Ok(())
}

/// MAP-198B: each form's roles take their paths, listed in the report's `versions` section as CONV-062's mapped roles
/// are. A role the pinned engine does not declare is not written, and is listed as waiting with its path; so are all of
/// a form's roles `with_form` unless the form is whole ([`form_complete`]).
fn older_form_roles(
    screens: &mut Table,
    forms: &[&crate::version::OlderForm],
    report: &mut Report,
) -> FormatResult<()> {
    for form in forms {
        let Some(controls) = screens.get_mut(form.window).and_then(Value::as_table_mut) else {
            continue;
        };
        let complete = form_complete(form)?;
        let roles = form.roles.iter().map(|&role| (role, true));
        let with_form = form.with_form.iter().map(|&role| (role, complete));
        for ((role, path), writable) in roles.chain(with_form) {
            let declared = writable && screen_role_declared(form.window, role, path)?;
            if declared {
                controls.insert(role.to_owned(), Value::from(path));
            }
            if let Some(versions) = report.versions.as_mut() {
                let listed = if declared {
                    &mut versions.screen_roles_mapped
                } else {
                    &mut versions.screen_roles_waiting
                };
                listed
                    .entry(form.window.to_owned())
                    .or_default()
                    .insert(role.to_owned(), path.to_owned());
            }
        }
    }
    Ok(())
}

/// MAP-198A (Q-2129): an older screen left without a binding it cannot run without is an error naming it.
fn older_required(screens: &Table, older: &BTreeSet<&'static str>) -> FormatResult<()> {
    // GST-104A: with `select_or_create` a click in the start region starts, so the select window needs no `start`.
    let select_or_create = cs_profile::engine::profile_schema()?
        .entry("front.select.select_or_create")
        .is_some();
    for (window, role) in crate::version::OLDER_FRONT_REQUIRED {
        if !older.contains(window) || (select_or_create && (window, role) == ("character_select", "start")) {
            continue;
        }
        let bound = screens
            .get(window)
            .and_then(|controls| controls.get(role))
            .and_then(Value::as_str)
            .is_some_and(|path| !path.is_empty());
        if !bound {
            return Err(format!("MAP-198A: the older {window} window has no control for {role}").into());
        }
    }
    Ok(())
}

/// TST-041 (Q-2194): the roles a player needs to select or create a character and start (GST-104A), in the 1534-style
/// windows; an older window takes MAP-198A's route instead ([`way_in`]).
pub(crate) const WAY_IN: [(&str, &str); 7] = [
    ("character_select", "start"),
    ("character_select", "create"),
    ("character_select", "class"),
    ("character_select", "level"),
    ("character_create", "class_group"),
    ("character_create", "race_group"),
    ("character_create", "name_group"),
];

/// CONV-062 (Q-2194): a front end that leaves any of the way in's roles unresolved fails the conversion with exit 3,
/// rather than having them turned off.
#[derive(Debug)]
pub(crate) struct NoWayIn(Vec<String>);

impl std::fmt::Display for NoWayIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "TST-041 (Q-2194): the front end leaves no way in: {} unresolved",
            self.0.join(", ")
        )
    }
}

impl std::error::Error for NoWayIn {}

/// Whether `error` is a front end with no way in (exit 3, CONV-062).
pub(crate) fn no_way_in(error: &(dyn std::error::Error + 'static)) -> bool {
    error.downcast_ref::<NoWayIn>().is_some()
}

/// GST-102: whether every select scene among `assets` (id, bytes) has a `start_region`. The login scene (MAP-172A,
/// GST-040A) is not a select scene: it has no slots and no start.
fn scenes_start<'a>(assets: impl Iterator<Item = (&'a str, &'a [u8])>) -> bool {
    let login = login::asset_id();
    assets
        .filter(|(id, _)| id.starts_with("profile/front/scenes/") && *id != login)
        .all(|(_, bytes)| {
            toml::from_slice::<Table>(bytes).is_ok_and(|scene| scene.contains_key("start_region"))
        })
}

/// TST-041's way in (Q-2194, Q-2195). A 1534-style window resolves every role of `WAY_IN`. An older window
/// (MAP-198A) takes its own route: the select window `select_or_create` (`values`) and, where the client has select
/// scenes, their `start_region` (`scenes_start`); the create window `name`, a `class_button.*` and a `race_button.*`.
fn way_in(
    screens: &Table,
    older: &BTreeSet<&'static str>,
    values: &Table,
    scenes_start: bool,
) -> FormatResult<()> {
    let bound = |window: &str, role: &str| {
        screens
            .get(window)
            .and_then(|controls| controls.get(role))
            .and_then(Value::as_str)
            .is_some_and(|path| !path.is_empty())
    };
    let any_bound = |window: &str, prefix: &str| {
        screens
            .get(window)
            .and_then(Value::as_table)
            .is_some_and(|controls| {
                controls.iter().any(|(role, path)| {
                    role.starts_with(prefix) && path.as_str().is_some_and(|path| !path.is_empty())
                })
            })
    };
    let mut missing: Vec<String> = WAY_IN
        .iter()
        .filter(|(window, _)| !older.contains(window))
        .filter(|(window, role)| !bound(window, role))
        .map(|(window, role)| format!("{window}.{role}"))
        .collect();
    if older.contains("character_select") {
        let select_or_create = values
            .get("select")
            .and_then(|select| select.get("select_or_create"))
            .and_then(Value::as_bool)
            == Some(true);
        if !select_or_create {
            missing.push("front.select.select_or_create".into());
        }
        if !scenes_start {
            missing.push("the select scene's start_region".into());
        }
    }
    if older.contains("character_create") {
        if !bound("character_create", "name") {
            missing.push("character_create.name".into());
        }
        for prefix in ["class_button.", "race_button."] {
            if !any_bound("character_create", prefix) {
                missing.push(format!("character_create.{prefix}*"));
            }
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(Box::new(NoWayIn(missing)))
    }
}

/// Whether the pinned engine declares the screen role `role` of `window` (GST-012): a screens file mapping it to
/// `path`, and nothing else, loads through the pinned loader.
fn screen_role_declared(window: &str, role: &str, path: &str) -> FormatResult<bool> {
    let manifest = format!(
        "name = 'screen_roles'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = []",
        cs_profile::PROFILE_API
    );
    let screens = Table::from_iter([(
        window.to_owned(),
        Value::Table(Table::from_iter([(role.to_owned(), Value::from(path))])),
    )]);
    let source = cs_profile::MemorySource::new()
        .with(cs_profile::MANIFEST_ID, manifest.into_bytes())
        .with(SCREENS_FILE, toml::to_string(&screens)?.into_bytes());
    Ok(cs_profile::Profile::load(
        &source,
        &cs_profile::engine::profile_schema()?,
        &cs_profile::engine::engine_tables()?,
    )
    .is_ok())
}

/// CONV-062 (Q-1840): for a client of another version, a screen role whose path no layout of its window has (the
/// 1.298 login screen's introduction and king texts, for example) is mapped to absent (an empty path, GST-012), so the
/// client never looks it up; each role turned off is a warning and listed in the report's `versions` section. A
/// role some of whose numbered paths resolve keeps its path: its family is scanned as before.
fn screen_roles_off(
    screens: &mut Table,
    package: &Package,
    report: &mut Report,
    version: crate::version::ClientVersion,
) -> FormatResult<()> {
    let registry = registry::read(&required(package, registry::ASSET_ID)?.bytes)?;
    for (window, controls) in screens.iter_mut() {
        let Some(controls) = controls.as_table_mut() else {
            continue;
        };
        let layouts = layouts(window, &registry, package)?;
        for (role, path) in controls.iter_mut() {
            let Some(source) = path.as_str().filter(|path| !path.is_empty()) else {
                continue;
            };
            let resolves = expand_path(window, source).iter().any(|path| {
                layouts
                    .iter()
                    .any(|(_, layout)| layout.root.find_path(path.split('/')).is_some())
            });
            if resolves {
                continue;
            }
            report.warnings.insert(Warning {
                file: SCREENS_FILE.to_owned(),
                class: WarningClass::Absent,
                reason: format!(
                    "MAP-200: the {version} {window} window has no control {source}; the role {role} is turned off \
                     (CONV-062)"
                ),
            });
            if let Some(versions) = report.versions.as_mut() {
                versions
                    .screen_roles_off
                    .entry(window.clone())
                    .or_default()
                    .insert(role.clone());
            }
            *path = Value::String(String::new());
        }
    }
    Ok(())
}

/// CONV-062 (Q-1840): for a client of another version, a splash group its splash window lacks is left out of the
/// group list, and the sound fades when the first kept group at or after the one it faded at shows (GST-033).
fn splash_groups_off(
    splash: &mut Table,
    package: &Package,
    report: &mut Report,
    version: crate::version::ClientVersion,
) -> FormatResult<()> {
    let registry = registry::read(&required(package, registry::ASSET_ID)?.bytes)?;
    let window = splash
        .get("window")
        .and_then(Value::as_str)
        .unwrap_or("splash")
        .to_owned();
    let Some(Value::Array(groups)) = splash.get("groups").cloned() else {
        return Ok(());
    };
    // MAP-198A (Q-2129): with no splash window the splash has no groups, which is no splash (GST-030).
    if registry
        .get(&window)
        .and_then(|entry| entry.layout.as_ref())
        .is_none()
    {
        report.warnings.insert(Warning {
            file: SPLASH_FILE.to_owned(),
            class: WarningClass::Absent,
            reason: format!(
                "MAP-198A: the {version} client has no {window} window; the splash has no groups and is not shown \
                 (GST-030)"
            ),
        });
        if let Some(versions) = report.versions.as_mut() {
            versions.splash_groups_off.extend(
                groups
                    .iter()
                    .filter_map(|group| group.get("id").and_then(Value::as_str))
                    .map(str::to_owned),
            );
        }
        splash.remove("sound_fade_group");
        splash.insert("groups".into(), Value::Array(Vec::new()));
        return Ok(());
    }
    let layouts = layouts(&window, &registry, package)?;
    let fade = splash
        .get("sound_fade_group")
        .and_then(Value::as_integer)
        .and_then(|index| usize::try_from(index).ok());
    let mut kept = Vec::new();
    let mut new_fade = None;
    for (index, group) in groups.into_iter().enumerate() {
        let id = group
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let present = layouts
            .iter()
            .any(|(_, layout)| layout.root.find_child(&id).is_some());
        if present {
            if fade.is_some_and(|fade| index >= fade) && new_fade.is_none() {
                new_fade = Some(kept.len());
            }
            kept.push(group);
            continue;
        }
        report.warnings.insert(Warning {
            file: SPLASH_FILE.to_owned(),
            class: WarningClass::Absent,
            reason: format!(
                "MAP-199: the {version} {window} window has no group {id}; it is left out (CONV-062)"
            ),
        });
        if let Some(versions) = report.versions.as_mut() {
            versions.splash_groups_off.insert(id);
        }
    }
    if kept.is_empty() {
        return Ok(());
    }
    match new_fade {
        Some(index) if fade.is_some() => {
            splash.insert("sound_fade_group".into(), Value::Integer(i64::try_from(index)?));
        }
        _ if fade.is_some() => {
            splash.remove("sound_fade_group");
        }
        _ => {}
    }
    splash.insert("groups".into(), Value::Array(kept));
    Ok(())
}

fn layouts(
    window: &str,
    registry: &registry::WindowRegistry,
    package: &Package,
) -> FormatResult<Vec<(String, layout::Layout)>> {
    let layout = registry
        .get(window)
        .and_then(|entry| entry.layout.as_ref())
        .ok_or_else(|| format!("MAP-198: {window} has no converted layout"))?;
    let ids: BTreeSet<_> = match layout {
        registry::WindowLayout::Shared(id) => BTreeSet::from([id]),
        registry::WindowLayout::ByNation(ids) => ids.values().collect(),
    };
    ids.into_iter()
        .map(|id| Ok((id.to_owned(), layout::read(&required(package, id)?.bytes)?)))
        .collect()
}

fn expand_path(window: &str, path: &str) -> Vec<String> {
    if path.contains("{key}") {
        return ["str", "sta", "dex", "int", "map"]
            .map(|key| path.replace("{key}", key))
            .into();
    }
    if path.contains("{k}") {
        // Layout k shows k notices (51h §5.4).
        return (1..=3)
            .flat_map(|k| {
                let path = path.replace("{k}", &k.to_string());
                if path.contains("{nn}") {
                    (1..=k)
                        .map(|n| path.replace("{nn}", &format!("{n:02}")))
                        .collect()
                } else {
                    vec![path]
                }
            })
            .collect();
    }
    if path.contains("{m}") {
        // GST-059: the flat list's rows, each with its 12 gauge steps.
        return (1..=20)
            .flat_map(|n| {
                (1..=12).map(move |m| path.replace("{n}", &n.to_string()).replace("{m}", &m.to_string()))
            })
            .collect();
    }
    if path.contains("{n}") {
        let count = if window == "world_entry" { 12 } else { 20 };
        return (1..=count).map(|n| path.replace("{n}", &n.to_string())).collect();
    }
    vec![path.to_owned()]
}

fn check_looks(
    package: &Package,
    report: &mut Report,
    version: crate::version::ClientVersion,
) -> FormatResult<()> {
    let looks: Rows<Look> = toml::from_slice(&required(package, LOOKS_TABLE)?.bytes)?;
    for race in [1, 2, 3, 4, 5, 11, 12, 13] {
        let Some(look) = looks.row.iter().find(|look| look.id == race) else {
            // CONV-062: a race the client of another version lacks (1.298 has no race 5) is absent.
            if version != crate::version::ClientVersion::Ko1534 {
                report.warnings.insert(Warning {
                    file: LOOKS_TABLE.to_owned(),
                    class: WarningClass::Absent,
                    reason: format!(
                        "MAP-196: the {version} client has no player looks row {race} (CONV-062)"
                    ),
                });
                continue;
            }
            return Err(format!("MAP-196: missing player looks row {race}").into());
        };
        for (slot, count, pattern) in [("face", 4, &look.face_pattern), ("hair", 3, &look.hair_pattern)] {
            if let Some(pattern) = pattern {
                for n in 0..count {
                    let id = pattern.replace("{nn}", &format!("{n:02}"));
                    if package.asset(&id.parse()?).is_none() {
                        warn(
                            report,
                            LOOKS_TABLE,
                            format!("MAP-196: looks row {race} missing {slot} choice {n}"),
                        );
                    }
                }
            } else if slot == "face" || race != 3 {
                warn(
                    report,
                    LOOKS_TABLE,
                    format!("MAP-196: looks row {race} missing {slot} pattern"),
                );
            }
        }
    }
    Ok(())
}

pub(crate) fn text_ids() -> impl Iterator<Item = u32> {
    // 51h cites the class-name range as one entry; KOP-071 additionally binds the individual classes.
    const CITED: &[u32] = &[
        1501, 1502, 1511, 1512, 1513, 1514, 1515, 1516, 1517, 1518, 1601, 1901, 1902, 1904, 1905, 1906, 1907,
        1908, 1910, 1911, 1912, 1913, 1915, 2901, 2903, 2904, 2905, 2906, 2908, 2909, 2910, 2911, 2914, 2915,
        2916, 2918, 3201, 3202, 3203, 3204, 3205, 3206, 3207, 3208, 3209, 3210, 3211, 3212, 3213, 3214, 3215,
        3216, 3217, 3218, 3219, 3220, 4803, 6066, 6120, 6124, 6125, 6524, 6609, 6950, 6951, 6956, 7630, 7631,
        7654, 7675, 7698, 7699, 10420, 10421, 10422, 11413, 11414, 11415, 11720, 12500, 12501, 12502, 12503,
    ];
    // KOP-073 (Q-1719): `logout.countdown` is bound to the stock logout countdown text.
    CITED.iter().copied().chain(1401..=1421).chain([LOGOUT_COUNTDOWN])
}

/// KOP-073 (Q-1719): the stock text `front.logout.countdown` is bound to; its one placeholder is `seconds` (MAP-197).
const LOGOUT_COUNTDOWN: u32 = 7632;

/// KOP-073 (GST-013, Q-1717, Q-1719): the eight message roles `profile/front/messages.toml` leaves unbound, for which
/// the 1534 client has no stock text: the engine shows each as its default string `front.<role>`, written with
/// KOP-073's neutral English fallback and only the role's declared arguments (`front.zone.load_failed` uses none of
/// its `{zone}`). `front.logout.countdown` is bound to its stock text instead (Q-1719).
pub(crate) const FALLBACK_MESSAGES: [(&str, &str); 8] = [
    ("front.zone.load_failed", "The area could not be loaded."),
    ("front.register.ok", "Your account has been created."),
    ("front.register.name_taken", "That account name is already taken."),
    ("front.register.name_invalid", "That account name can't be used."),
    ("front.register.password_weak", "That password is too weak."),
    (
        "front.register.rate_limited",
        "Too many attempts. Please wait and try again.",
    ),
    (
        "front.register.disabled",
        "Account creation is turned off on this realm.",
    ),
    (
        "front.select.delete_prompt",
        "Delete {name}? This can't be undone.",
    ),
];

/// KOP-074: the nation names (51j §11.6) and race names (51m §3.4.4) the profile reads from the user's text table.
pub(crate) const NAME_TEXTS: [(&str, u32); 9] = [
    ("ko.front.nation.1", 11901),
    ("ko.front.nation.2", 11902),
    ("ko.front.race.1", 3605),
    ("ko.front.race.2", 3607),
    ("ko.front.race.3", 3608),
    ("ko.front.race.4", 3606),
    ("ko.front.race.11", 3602),
    ("ko.front.race.12", 3603),
    ("ko.front.race.13", 3604),
];

/// Q-2120: the one report line for a client with no stock text table under any tail.
pub(crate) const NO_TEXT_TABLE: &str = "MAP-197, MAP-499A (Q-2120): the client has no stock text table under any tail; every text it binds is empty";

pub(crate) fn write_texts(
    texts: Option<&TextTable>,
    entries: &mut BTreeMap<String, String>,
    report: &mut Report,
) -> FormatResult<()> {
    entries.extend(toml::from_str::<BTreeMap<String, String>>(include_str!(
        "../../profile-source/strings/en/ko.front.toml"
    ))?);
    // Q-2120: with no stock text table under any tail (1.097), every text the front end binds is written empty, with
    // no placeholder check, and one line names the missing table (MAP-499A's too).
    let Some(texts) = texts else {
        report.warnings.insert(Warning {
            file: TEXTS.to_owned(),
            class: WarningClass::Absent,
            reason: NO_TEXT_TABLE.to_owned(),
        });
        let ids: Vec<u32> = text_ids().collect();
        for id in &ids {
            entries.insert(format!("ko.text.{id}"), String::new());
        }
        report.count_references("front.texts", 0, ids.len());
        return Ok(());
    };
    let mut args = BTreeMap::<u32, &[&str]>::new();
    let messages: Table = toml::from_str(include_str!("front/messages.toml"))?;
    collect_message_ids(&messages, &mut args);
    args.extend([
        (1517, &["code"][..]),
        (2905, &["server", "code"]),
        (2906, &["server", "code"]),
        (LOGOUT_COUNTDOWN, &["seconds"]),
        (12503, &["name"]),
    ]);
    let rows: BTreeMap<_, _> = texts.rows.iter().map(|row| (row.id, &row.text)).collect();
    let mut present = 0;
    let mut missing = 0;
    for id in text_ids() {
        if let Some(text) = rows.get(&id) {
            present += 1;
            if let Some(names) = args.get(&id) {
                let (text, count) = rewrite_placeholders(&rewrite_markup(text), Some(names));
                if count != names.len() {
                    warn(
                        report,
                        TEXTS,
                        format!(
                            "MAP-197: text {id} has {count} placeholders for {} arguments",
                            names.len()
                        ),
                    );
                }
                entries.insert(format!("ko.text.{id}"), text);
            }
        } else {
            missing += 1;
            warn(
                report,
                TEXTS,
                format!("MAP-197: missing text {id}. Emitted an empty string"),
            );
            entries.insert(format!("ko.text.{id}"), String::new());
        }
    }
    report.count_references("front.texts", present, missing);
    for (key, id) in NAME_TEXTS {
        let text = rows.get(&id).map_or_else(
            || {
                report.warnings.insert(Warning {
                    file: TEXTS.into(),
                    class: WarningClass::Absent,
                    reason: format!("text {id} for {key} is absent; written empty (MAP-499A)"),
                });
                String::new()
            },
            |text| escape_braces(&rewrite_markup(text)),
        );
        entries.insert(key.into(), text);
    }
    Ok(())
}

fn collect_message_ids(messages: &Table, args: &mut BTreeMap<u32, &[&str]>) {
    for value in messages.values() {
        match value {
            Value::Table(table) => collect_message_ids(table, args),
            Value::String(id) => {
                if let Some(id) = id.strip_prefix("ko.text.").and_then(|id| id.parse().ok()) {
                    args.insert(id, &[]);
                }
            }
            _ => {}
        }
    }
}

fn report_deviations(report: &mut Report) {
    for (file, reason) in [
        (
            FRONT_FILE,
            "select characters omit wear overlays because character summaries carry no durability",
        ),
        (
            SCREENS_FILE,
            "world list uses the rulers' labels and a shared default introduction",
        ),
        (
            SCREENS_FILE,
            "account-status text is empty because the protocol carries no premium state",
        ),
        (
            SCREENS_FILE,
            "the population gauge uses the four population bands",
        ),
        (FRONT_FILE, "the client connects to one configured login address"),
        (
            MESSAGES_FILE,
            "unknown accounts and wrong passwords use the same refusal text",
        ),
        (
            FRONT_FILE,
            "the server does not remember a nation choice made before the first character",
        ),
        (
            MESSAGES_FILE,
            "options opens the in-client settings and a login timeout shows one message box",
        ),
        (
            LOADING_FILE,
            "select and world loading keep the window responsive and quick loading phases can pass between frames",
        ),
        (
            LOADING_FILE,
            "each loading screen chooses its layout by zone and war winner",
        ),
    ] {
        report.deviations.push(Deviation {
            requirement: "MAP-204".into(),
            reason: reason.into(),
            files: BTreeSet::from([file.into()]),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TST-041 (Q-2194): a front end whose select window leaves `start` unresolved, as 1.298's per-nation select
    /// window did, has no way in and fails the conversion (exit 3); an older window answers to MAP-198A instead.
    #[test]
    fn tst_041_q_2194_a_front_end_without_a_way_in_fails() {
        let bound = |roles: &[(&str, &str)]| {
            Table::from_iter(
                roles
                    .iter()
                    .map(|(role, path)| ((*role).to_owned(), Value::from(*path))),
            )
        };
        let mut screens = Table::from_iter([
            (
                "character_select".to_owned(),
                Value::Table(bound(&[
                    ("start", "btn_start"),
                    ("create", "btn_create"),
                    ("class", "str_job"),
                    ("level", "str_lev"),
                ])),
            ),
            (
                "character_create".to_owned(),
                Value::Table(bound(&[
                    ("class_group", "Group_class"),
                    ("race_group", "Group_race"),
                    ("name_group", "Group_name"),
                ])),
            ),
        ]);
        let none = Table::new();
        way_in(&screens, &BTreeSet::new(), &none, true).unwrap();
        screens["character_select"]
            .as_table_mut()
            .unwrap()
            .insert("start".into(), Value::from(""));
        let error = way_in(&screens, &BTreeSet::new(), &none, true).unwrap_err();
        assert!(no_way_in(&*error));
        assert_eq!(
            error.to_string(),
            "TST-041 (Q-2194): the front end leaves no way in: character_select.start unresolved"
        );
        screens.remove("character_create");
        let error = way_in(&screens, &BTreeSet::new(), &none, true).unwrap_err();
        assert!(error.to_string().ends_with(
            "character_create.class_group, character_create.race_group, character_create.name_group unresolved"
        ));
    }

    /// TST-041 (Q-2195): older windows (MAP-198A) meet the way in by their own route. A 1.264-shaped front end
    /// (older select and create, `select_or_create`, no select scenes) passes; a 1.298-shaped one with older windows
    /// but no `select_or_create` fails, as does one whose scenes lack `start_region` or whose create window lacks a
    /// name or a class or race button.
    #[test]
    fn tst_041_q_2195_older_windows_take_their_own_route() {
        let bound = |roles: &[(&str, &str)]| {
            Value::Table(Table::from_iter(
                roles
                    .iter()
                    .map(|(role, path)| ((*role).to_owned(), Value::from(*path))),
            ))
        };
        let mut screens = Table::from_iter([
            (
                "character_select".to_owned(),
                bound(&[("delete", "bt_delete"), ("start", ""), ("create", "")]),
            ),
            (
                "character_create".to_owned(),
                bound(&[
                    ("name", "edit_name"),
                    ("class_button.warrior", "btn_class_warrior"),
                    ("race_button.0", "btn_race_0"),
                    ("class_group", ""),
                ]),
            ),
        ]);
        let older = BTreeSet::from(["character_select", "character_create"]);
        let mut values = Table::new();
        values.insert("select".into(), Value::Table(Table::new()));
        let error = way_in(&screens, &older, &values, true).unwrap_err();
        assert!(no_way_in(&*error));
        assert_eq!(
            error.to_string(),
            "TST-041 (Q-2194): the front end leaves no way in: front.select.select_or_create unresolved"
        );
        set_front_values(&mut values, crate::version::OLDER_FRONT_VALUES, None).unwrap();
        way_in(&screens, &older, &values, true).unwrap();
        let error = way_in(&screens, &older, &values, false).unwrap_err();
        assert!(error.to_string().contains("the select scene's start_region"));
        screens["character_create"]
            .as_table_mut()
            .unwrap()
            .insert("race_button.0".into(), Value::from(""));
        let error = way_in(&screens, &older, &values, true).unwrap_err();
        assert!(error.to_string().contains("character_create.race_button.*"));
        // MAP-198A: the values follow the older select window, whatever the version.
        let mut values = Table::from_iter([("select".to_owned(), Value::Table(Table::new()))]);
        let mut waiting = BTreeMap::new();
        older_values(&mut values, &BTreeSet::from(["character_create"]), &mut waiting).unwrap();
        assert_eq!(values["select"].get("select_or_create"), None);
        older_values(&mut values, &older, &mut waiting).unwrap();
        assert_eq!(values["select"]["select_or_create"].as_bool(), Some(true));
        // GST-050A (Q-2263): an older login's world order, written once the pinned schema declares it.
        older_values(&mut values, &BTreeSet::from(["login"]), &mut waiting).unwrap();
        let order = Value::String("population".into());
        if cs_profile::engine::profile_schema()
            .unwrap()
            .entry("front.world_list.order")
            .is_some()
        {
            assert_eq!(values["world_list"]["order"], order);
        } else {
            assert_eq!(
                waiting,
                BTreeMap::from([("front.world_list.order".to_owned(), order)])
            );
        }
        assert!(scenes_start(std::iter::empty()));
        assert!(scenes_start(
            [(
                "profile/front/scenes/ka.toml",
                &b"start_region = [0.36, 0.44, 0.64, 0.86]"[..]
            )]
            .into_iter()
        ));
        assert!(!scenes_start(
            [("profile/front/scenes/el.toml", &b"first_slot = 0"[..])].into_iter()
        ));
        // MAP-172A (Q-2221): the login scene has no start and is not a select scene.
        assert!(scenes_start(
            [
                (
                    "profile/front/scenes/ka.toml",
                    &b"start_region = [0.36, 0.44, 0.64, 0.86]"[..]
                ),
                ("profile/front/scenes/login_intro.toml", &b"backdrop = 0"[..]),
            ]
            .into_iter()
        ));
    }

    /// MAP-199: the splash layout's root must have the five splash groups of KOP-075 as direct children; a missing
    /// one is reported. MAP-200: every screen control path is checked against the converted layouts of its window
    /// (both nations' copies) by LAY-030's lookup: direct children, case-insensitive, the later duplicate winning;
    /// unresolved paths, `{n}` paths expanded, are reported. Real layout and registry files read by the pinned
    /// readers.
    #[test]
    fn map_199_200_splash_groups_and_control_paths() {
        use crate::asset::Asset;

        let node = |kind: &str, id: &str, children: &str| {
            format!("{{ kind = \"{kind}\", id = \"{id}\", rect = [0, 0, 10, 10], children = [{children}] }}")
        };
        let layout = |id: &str, children: &[String]| {
            let bytes = format!(
                "format = 1\ndesign_size = [1024, 768]\nroot = {{ kind = \"window\", id = \"root\", rect = [0, 0, \
                 1024, 768], children = [{}] }}\n",
                children.join(", ")
            );
            ValidatedAsset::new(Asset {
                id: id.parse().unwrap(),
                kind: AssetKind::Layout,
                role: Role::Client,
                bytes: bytes.into_bytes(),
            })
            .unwrap()
        };
        let login = [
            node("window", "Group_LogIn", &node("static", "edit_id", "")),
            node("window", "Group_Dup", &node("static", "a", "")),
            node("window", "group_dup", &node("static", "b", "")),
            node(
                "window",
                "Group_ServerList_01",
                &node("static", "server_img_left_1", ""),
            ),
        ];
        let splash_groups: Vec<_> = ["group_k2", "group_mgame", "group_noasystem", "group_presents"]
            .map(|id| node("window", id, ""))
            .into();
        let registry = "[login]\nlayout = { 1 = \"ui/login_ka.cslayout\", 2 = \"ui/login_el.cslayout\" }\n\
                        [loading]\nlayout = \"ui/loading.cslayout\"\n[splash]\nlayout = \"ui/logo.cslayout\"\n";
        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::new(Asset {
                    id: registry::ASSET_ID.parse().unwrap(),
                    kind: AssetKind::Profile,
                    role: Role::Client,
                    bytes: registry.as_bytes().to_vec(),
                })
                .unwrap(),
                layout("ui/login_ka.cslayout", &login),
                layout("ui/login_el.cslayout", &login[..3]),
                layout("ui/loading.cslayout", &[]),
                layout("ui/logo.cslayout", &splash_groups),
            ])
            .unwrap();
        let screens: Table = toml::from_str(
            "[login]\naccount = \"Group_LogIn/Edit_ID\"\nlater = \"Group_Dup/b\"\nearlier = \"Group_Dup/a\"\n\
             mark = \"Group_ServerList_01/server_img_left_{n}\"\nregister = \"\"\n",
        )
        .unwrap();
        let splash: Table = toml::from_str(include_str!("front/splash.toml")).unwrap();
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        check_controls(&screens, &splash, &package, &mut report).unwrap();
        let mut warned: Vec<_> = report
            .warnings
            .iter()
            .map(|warning| format!("{}: {}", warning.file, warning.reason))
            .collect();
        warned.sort();
        let mut expected: Vec<_> = ["ui/login_ka.cslayout", "ui/login_el.cslayout"]
            .into_iter()
            .flat_map(|id| {
                let first = usize::from(id == "ui/login_ka.cslayout") + 1;
                std::iter::once(format!("{id}: MAP-200: unresolved login control Group_Dup/a")).chain(
                    (first..=20).map(move |n| {
                        format!(
                            "{id}: MAP-200: unresolved login control Group_ServerList_01/server_img_left_{n}"
                        )
                    }),
                )
            })
            .chain(["ui/logo.cslayout: MAP-199: missing splash group group_knight".to_owned()])
            .collect();
        expected.sort();
        assert_eq!(warned, expected);
    }

    /// CONV-062 (Q-1840): for a client of another version, a screen role whose path no layout of its window has is
    /// mapped to absent (an empty path) and listed, a family some of whose paths resolve is kept, and a splash group
    /// the splash window lacks is left out with the sound's fade moved to the next kept group.
    #[test]
    fn conv_062_screen_roles_and_splash_groups_the_client_lacks_are_off() {
        use crate::{asset::Asset, version::ClientVersion};

        let node = |kind: &str, id: &str, children: &str| {
            format!("{{ kind = \"{kind}\", id = \"{id}\", rect = [0, 0, 10, 10], children = [{children}] }}")
        };
        let layout = |id: &str, children: &[String]| {
            let bytes = format!(
                "format = 1\ndesign_size = [1024, 768]\nroot = {{ kind = \"window\", id = \"root\", rect = [0, 0, \
                 1024, 768], children = [{}] }}\n",
                children.join(", ")
            );
            ValidatedAsset::new(Asset {
                id: id.parse().unwrap(),
                kind: AssetKind::Layout,
                role: Role::Client,
                bytes: bytes.into_bytes(),
            })
            .unwrap()
        };
        let login = [
            node("window", "Group_LogIn", &node("static", "edit_id", "")),
            node(
                "window",
                "Group_ServerList_01",
                &node("static", "server_img_left_1", ""),
            ),
        ];
        let splash_groups: Vec<_> = ["group_k2", "group_presents", "group_knight"]
            .map(|id| node("window", id, ""))
            .into();
        let registry = "[login]\nlayout = { 1 = \"ui/login_ka.cslayout\", 2 = \"ui/login_el.cslayout\" }\n\
                        [splash]\nlayout = \"ui/logo.cslayout\"\n";
        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::new(Asset {
                    id: registry::ASSET_ID.parse().unwrap(),
                    kind: AssetKind::Profile,
                    role: Role::Client,
                    bytes: registry.as_bytes().to_vec(),
                })
                .unwrap(),
                layout("ui/login_ka.cslayout", &login),
                layout("ui/login_el.cslayout", &login[..1]),
                layout("ui/logo.cslayout", &splash_groups),
            ])
            .unwrap();
        let mut screens: Table = toml::from_str(
            "[login]\naccount = \"Group_LogIn/Edit_ID\"\nintroduction = \"Group_Introduction\"\n\
             \"king.1\" = \"Group_Introduction/group_ka_king/text_ka_king\"\n\
             \"group_mark_left.{n}\" = \"Group_ServerList_01/server_img_left_{n}\"\n\
             \"group_mark_right.{n}\" = \"Group_ServerList_01/server_img_right_{n}\"\nregister = \"\"\n",
        )
        .unwrap();
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        report.versions = Some(crate::version::VersionReport {
            client: ClientVersion::Ko1298,
            client_detected: "ko1298".into(),
            client_detail: None,
            client_says: None,
            server: None,
            server_detected: None,
            columns_absent: BTreeMap::new(),
            columns_derived: BTreeMap::new(),
            hud: None,
            screen_roles_mapped: BTreeMap::new(),
            screen_roles_waiting: BTreeMap::new(),
            screen_roles_off: BTreeMap::new(),
            splash_groups_off: BTreeSet::new(),
            select_scenes_absent: BTreeSet::new(),
            look: None,
            select_rigs_absent: BTreeSet::new(),
            effects_dropped: BTreeSet::new(),
            formats: BTreeMap::new(),
            later: None,
            warnings: Vec::new(),
        });
        screen_roles_off(&mut screens, &package, &mut report, ClientVersion::Ko1298).unwrap();
        let login = screens["login"].as_table().unwrap();
        assert_eq!(login["account"].as_str(), Some("Group_LogIn/Edit_ID"));
        assert_eq!(login["introduction"].as_str(), Some(""));
        assert_eq!(login["king.1"].as_str(), Some(""));
        // A family one of whose paths resolves in one nation's layout keeps its path.
        assert_eq!(
            login["group_mark_left.{n}"].as_str(),
            Some("Group_ServerList_01/server_img_left_{n}")
        );
        assert_eq!(login["group_mark_right.{n}"].as_str(), Some(""));
        let versions = report.versions.as_ref().unwrap();
        let off: Vec<_> = versions.screen_roles_off["login"]
            .iter()
            .map(String::as_str)
            .collect();
        assert_eq!(off, ["group_mark_right.{n}", "introduction", "king.1"]);
        assert!(report.warnings.iter().any(|warning| {
            warning.reason.contains("role introduction is turned off")
                && warning.class == WarningClass::Absent
        }));

        let mut splash: Table = toml::from_str(include_str!("front/splash.toml")).unwrap();
        assert_eq!(splash["sound_fade_group"].as_integer(), Some(2));
        splash_groups_off(&mut splash, &package, &mut report, ClientVersion::Ko1298).unwrap();
        let ids: Vec<_> = splash["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|group| group["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["group_k2", "group_presents", "group_knight"]);
        // The sound faded at group_noasystem (index 2), which is left out; it now fades at group_presents.
        assert_eq!(splash["sound_fade_group"].as_integer(), Some(1));
        let versions = report.versions.as_ref().unwrap();
        let groups: Vec<_> = versions.splash_groups_off.iter().map(String::as_str).collect();
        assert_eq!(groups, ["group_mgame", "group_noasystem"]);
    }

    /// A synthetic 1.298 login layout of both nations (51h, `docs/versions/ko1298.md`): the account panel and the
    /// flat server list, whose 20 row windows `server_{n}` each hold the name text `List_Server` and the load-bar
    /// images `1`–`12`, with the loading and splash layouts `check_controls` reads; and its window registry.
    fn ko1298_login_package() -> Package {
        use crate::asset::Asset;

        let node = |kind: &str, id: &str, children: &str| {
            format!("{{ kind = \"{kind}\", id = \"{id}\", rect = [0, 0, 10, 10], children = [{children}] }}")
        };
        let layout = |id: &str, children: &[String]| {
            let bytes = format!(
                "format = 1\ndesign_size = [1024, 768]\nroot = {{ kind = \"window\", id = \"root\", rect = [0, 0, \
                 1024, 768], children = [{}] }}\n",
                children.join(", ")
            );
            ValidatedAsset::new(Asset {
                id: id.parse().unwrap(),
                kind: AssetKind::Layout,
                role: Role::Client,
                bytes: bytes.into_bytes(),
            })
            .unwrap()
        };
        let rows: Vec<_> = (1..=20)
            .map(|n| {
                let cells: Vec<_> = (1..=12)
                    .map(|m| node("image", &m.to_string(), ""))
                    .chain([node("static", "List_Server", "")])
                    .collect();
                node("window", &format!("server_{n}"), &cells.join(", "))
            })
            .chain([node("button", "Btn_Connect", "")])
            .collect();
        let login = [
            node("window", "Group_LogIn", &node("static", "Edit_ID", "")),
            node("window", "Group_ServerList_01", &rows.join(", ")),
        ];
        let splash: Vec<_> = ["group_k2", "group_presents", "group_knight"]
            .map(|id| node("window", id, ""))
            .into();
        let registry = "[login]\nlayout = { 1 = \"ui/login_ka.cslayout\", 2 = \"ui/login_el.cslayout\" }\n\
                        [loading]\nlayout = \"ui/loading.cslayout\"\n[splash]\nlayout = \"ui/logo.cslayout\"\n";
        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::new(Asset {
                    id: registry::ASSET_ID.parse().unwrap(),
                    kind: AssetKind::Profile,
                    role: Role::Client,
                    bytes: registry.as_bytes().to_vec(),
                })
                .unwrap(),
                layout("ui/login_ka.cslayout", &login),
                layout("ui/login_el.cslayout", &login),
                layout("ui/loading.cslayout", &[]),
                layout("ui/logo.cslayout", &splash),
            ])
            .unwrap();
        package
    }

    /// MAP-198A (Q-2129, Q-2131, Q-2132): windows drawn from their older layouts take their own controls by meaning,
    /// each role the first candidate path the window has (a nested nation window here, as 1.264's); a role with no
    /// counterpart is turned off and reported; an older select window without `start` is the error MAP-198A names.
    /// A window whose layout is not an older one (`co_nation_select`, 1534's) keeps its roles.
    /// MAP-198B (Q-2265): a form is written whole or not at all. One whose value the pinned engine declares but one of
    /// whose form roles it does not gets nothing written: its value and both roles wait.
    #[test]
    fn map_198b_q_2265_a_form_the_engine_declares_only_in_part_waits_whole() {
        use crate::version::{FrontValue, OlderForm};

        static HALF: OlderForm = OlderForm {
            window: "login",
            controls: &[],
            values: &[("front.login.centre_panels", FrontValue::Switch(true))],
            roles: &[],
            with_form: &[("panel", "Group_LogIn"), ("no_such_role", "Text_Rights")],
        };
        assert!(
            cs_profile::engine::profile_schema()
                .unwrap()
                .entry("front.login.centre_panels")
                .is_some()
        );
        assert!(screen_role_declared("login", "panel", "Group_LogIn").unwrap());
        assert!(!form_complete(&HALF).unwrap());
        let version = crate::version::ClientVersion::Ko1264;
        let mut report = version_report(version);
        let mut values = Table::new();
        older_form_values(&mut values, &[&HALF], &mut report).unwrap();
        assert!(values.is_empty());
        assert_eq!(
            report.front_values_waiting,
            BTreeMap::from([("front.login.centre_panels".to_owned(), Value::Boolean(true))])
        );
        let source: Table = toml::from_str(include_str!("front/screens.toml")).unwrap();
        let mut screens = Table::from_iter([("login".to_owned(), source["login"].clone())]);
        older_form_roles(&mut screens, &[&HALF], &mut report).unwrap();
        assert_eq!(screens["login"], source["login"]);
        let waiting = &report.versions.as_ref().unwrap().screen_roles_waiting["login"];
        assert_eq!(waiting["panel"], "Group_LogIn");
        assert_eq!(waiting["no_such_role"], "Text_Rights");
    }

    #[test]
    fn map_198b_q_2258_older_windows_with_the_named_controls_take_the_stock_1264_forms() {
        use crate::asset::Asset;

        let node = |kind: &str, id: &str, children: &str| {
            format!("{{ kind = \"{kind}\", id = \"{id}\", rect = [0, 0, 10, 10], children = [{children}] }}")
        };
        let layout = |id: &str, children: &[String]| {
            let bytes = format!(
                "format = 1\ndesign_size = [1024, 768]\nroot = {{ kind = \"window\", id = \"root\", rect = [0, 0, \
                 1024, 768], children = [{}] }}\n",
                children.join(", ")
            );
            ValidatedAsset::new(Asset {
                id: id.parse().unwrap(),
                kind: AssetKind::Layout,
                role: Role::Client,
                bytes: bytes.into_bytes(),
            })
            .unwrap()
        };
        let login = [
            node("window", "Group_ServerList", &node("static", "List_Server", "")),
            node("window", "Group_LogIn", &node("button", "Btn_Login", "")),
        ];
        let nations = [
            node("window", "nation_karus", &node("button", "btn_karus_next", "")),
            node("window", "nation_elmo", &node("button", "btn_elmo_next", "")),
        ];
        let create: Vec<_> = ["area_character", "text_str", "img_str"]
            .map(|id| node("static", id, ""))
            .into();
        let registry = "[login]\nlayout = \"ui_us/co_login_us.cslayout\"\n\
                        [nation_select]\nlayout = \"ui_us/co_nationselect_us.cslayout\"\n\
                        [character_select]\nlayout = { 1 = \"ui_us/ka_characterselect_us.cslayout\", 2 = \
                        \"ui_us/el_characterselect_us.cslayout\" }\n\
                        [character_create]\nlayout = { 1 = \"ui_us/ka_charactercreate_us.cslayout\", 2 = \
                        \"ui_us/el_charactercreate_us.cslayout\" }\n";
        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::new(Asset {
                    id: registry::ASSET_ID.parse().unwrap(),
                    kind: AssetKind::Profile,
                    role: Role::Client,
                    bytes: registry.as_bytes().to_vec(),
                })
                .unwrap(),
                layout("ui_us/co_login_us.cslayout", &login),
                layout("ui_us/co_nationselect_us.cslayout", &nations),
                // Only one nation's select layout has the information text: the select window keeps its form.
                layout(
                    "ui_us/ka_characterselect_us.cslayout",
                    &[node("static", "text00", "")],
                ),
                layout(
                    "ui_us/el_characterselect_us.cslayout",
                    &[node("static", "text01", "")],
                ),
                layout("ui_us/ka_charactercreate_us.cslayout", &create),
                layout("ui_us/el_charactercreate_us.cslayout", &create),
            ])
            .unwrap();
        let older = older_windows(&package).unwrap();
        assert_eq!(older.len(), 4);
        let version = crate::version::ClientVersion::Ko1264;
        let mut report = version_report(version);
        let forms = older_forms(&package, &older, Some(&mut report)).unwrap();
        let windows: Vec<_> = forms.iter().map(|form| form.window).collect();
        assert_eq!(windows, ["login", "nation_select", "character_create"]);
        assert!(report.warnings.iter().any(|warning| warning.reason
            == "MAP-198B: the older character_select window has no text00; it keeps the default form"));
        assert!(create_screen(&package).unwrap());

        // A whole form's values are written; any other form's all wait (Q-2265).
        let mut values = Table::new();
        older_form_values(&mut values, &forms, &mut report).unwrap();
        for form in &forms {
            let complete = form_complete(form).unwrap();
            for &(key, value) in form.values {
                let (group, field) = key["front.".len()..].split_once('.').unwrap();
                let written = values.get(group).and_then(|group| group.get(field));
                if complete {
                    assert_eq!(written, Some(&value.to_value()), "{key}");
                } else {
                    assert_eq!(written, None, "{key}");
                    assert_eq!(
                        report.front_values_waiting.get(key),
                        Some(&value.to_value()),
                        "{key}"
                    );
                }
            }
        }
        // The select window kept its form, so none of its values is written or waiting.
        assert!(!values.contains_key("select"));
        assert!(
            report
                .front_values_waiting
                .keys()
                .all(|key| !key.starts_with("front.select."))
        );

        let source: Table = toml::from_str(include_str!("front/screens.toml")).unwrap();
        let mut screens: Table = ["login", "nation_select", "character_select", "character_create"]
            .into_iter()
            .map(|window| (window.to_owned(), source[window].clone()))
            .collect();
        older_form_roles(&mut screens, &forms, &mut report).unwrap();
        let versions = report.versions.as_ref().unwrap();
        for form in &forms {
            let complete = form_complete(form).unwrap();
            let roles = form.roles.iter().map(|&role| (role, true));
            let with_form = form.with_form.iter().map(|&role| (role, complete));
            for ((role, path), writable) in roles.chain(with_form) {
                let declared = writable && screen_role_declared(form.window, role, path).unwrap();
                let written = screens[form.window].get(role).and_then(Value::as_str);
                let listed = if declared {
                    &versions.screen_roles_mapped
                } else {
                    &versions.screen_roles_waiting
                };
                assert_eq!(listed[form.window][role], path, "{role}");
                // A waiting role keeps what the 1534 screens give it, if anything.
                let kept = source[form.window].get(role).and_then(Value::as_str);
                assert_eq!(written, if declared { Some(path) } else { kept }, "{role}");
            }
        }
        // The favoured stat label is the create layout's own; the plain one beneath is not bound.
        let create = screens["character_create"].as_table().unwrap();
        assert_eq!(create["stat_favoured.{key}"].as_str(), Some("img_{key}"));
        assert_eq!(create["stat_plain.{key}"].as_str(), Some(""));
        assert_eq!(screens["character_select"], source["character_select"]);
        // Q-2265: the notice patterns take the classic login's paths only with its form.
        let pattern = "notice_title.{k}.{n}";
        let login = forms.iter().find(|form| form.window == "login").unwrap();
        if !form_complete(login).unwrap() {
            assert_eq!(screens["login"].get(pattern), source["login"].get(pattern));
            assert_eq!(
                versions.screen_roles_waiting["login"][pattern],
                "Group_Notice_{k}/text_notice_name"
            );
        } else {
            assert_eq!(
                screens["login"][pattern].as_str(),
                Some("Group_Notice_{k}/text_notice_name")
            );
        }
        assert!(screens["login"].get("notice_title.{k}.1").is_none());
    }

    #[test]
    fn map_198a_older_windows_map_their_roles_by_meaning() {
        use crate::asset::Asset;

        let node = |kind: &str, id: &str, children: &str| {
            format!("{{ kind = \"{kind}\", id = \"{id}\", rect = [0, 0, 10, 10], children = [{children}] }}")
        };
        let layout = |id: &str, children: &[String]| {
            let bytes = format!(
                "format = 1\ndesign_size = [1024, 768]\nroot = {{ kind = \"window\", id = \"root\", rect = [0, 0, \
                 1024, 768], children = [{}] }}\n",
                children.join(", ")
            );
            ValidatedAsset::new(Asset {
                id: id.parse().unwrap(),
                kind: AssetKind::Layout,
                role: Role::Client,
                bytes: bytes.into_bytes(),
            })
            .unwrap()
        };
        let nations = [
            node(
                "window",
                "nation_karus",
                &[
                    node("button", "btn_karus_selection", ""),
                    node("static", "text_karus_notice", ""),
                ]
                .join(", "),
            ),
            node("window", "nation_elmo", &node("button", "btn_elmo_selection", "")),
        ];
        let select: Vec<_> = ["bt_delete", "bt_exit", "bt_left", "bt_right"]
            .map(|id| node("button", id, ""))
            .into_iter()
            .chain([node("static", "text00", "")])
            .collect();
        let registry = "[nation_select]\nlayout = \"ui_us/co_nationselect_us.cslayout\"\n\
                        [character_select]\nlayout = { 1 = \"ui_us/ka_characterselect_us.cslayout\", 2 = \
                        \"ui_us/el_characterselect_us.cslayout\" }\n[login]\nlayout = \"ui_us/co_login_intro_sub_us.cslayout\"\n";
        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::new(Asset {
                    id: registry::ASSET_ID.parse().unwrap(),
                    kind: AssetKind::Profile,
                    role: Role::Client,
                    bytes: registry.as_bytes().to_vec(),
                })
                .unwrap(),
                layout("ui_us/co_nationselect_us.cslayout", &nations),
                layout("ui_us/ka_characterselect_us.cslayout", &select),
                layout("ui_us/el_characterselect_us.cslayout", &select),
                layout("ui_us/co_login_intro_sub_us.cslayout", &[]),
            ])
            .unwrap();
        let older = older_windows(&package).unwrap();
        assert_eq!(older, BTreeSet::from(["character_select", "nation_select"]));

        let source: Table = toml::from_str(include_str!("front/screens.toml")).unwrap();
        let mut screens: Table = ["nation_select", "character_select", "login"]
            .into_iter()
            .map(|window| (window.to_owned(), source[window].clone()))
            .collect();
        let version = crate::version::ClientVersion::Ko1264;
        let mut report = version_report(version);
        older_roles_mapped(&mut screens, &older, &package, &mut report).unwrap();
        let nation = screens["nation_select"].as_table().unwrap();
        assert_eq!(
            nation["nation_button.1"].as_str(),
            Some("nation_karus/btn_karus_selection")
        );
        assert_eq!(
            nation["nation_button.2"].as_str(),
            Some("nation_elmo/btn_elmo_selection")
        );
        assert_eq!(
            nation["nation_text.1"].as_str(),
            Some("nation_karus/text_karus_notice")
        );
        let chosen = screens["character_select"].as_table().unwrap();
        assert_eq!(chosen["delete"].as_str(), Some("bt_delete"));
        assert_eq!(chosen["name"].as_str(), Some("text00"));
        // A login that is not the older window keeps its 1534 paths.
        assert_eq!(screens["login"], source["login"]);
        let mapped = &report.versions.as_ref().unwrap().screen_roles_mapped;
        assert_eq!(
            mapped["nation_select"]["nation_button.1"],
            "nation_karus/btn_karus_selection"
        );

        screen_roles_off(&mut screens, &package, &mut report, version).unwrap();
        let off = &report.versions.as_ref().unwrap().screen_roles_off;
        assert!(off["nation_select"].contains("back"));
        assert!(off["nation_select"].contains("nation_text.2"));
        assert!(off["character_select"].contains("start"));
        assert!(!off["character_select"].contains("delete"));
        // GST-104A (Q-2134): the pinned engine's `select_or_create` makes the select window's `start` optional, so
        // the older select window, which has none, is not an error.
        assert!(
            cs_profile::engine::profile_schema()
                .unwrap()
                .entry("front.select.select_or_create")
                .is_some()
        );
        older_required(&screens, &older).unwrap();

        // With no splash window the splash has no groups and no fade group (GST-030), each group reported.
        let mut splash: Table = toml::from_str(include_str!("front/splash.toml")).unwrap();
        let ids: BTreeSet<String> = splash["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|group| group["id"].as_str().unwrap().to_owned())
            .collect();
        splash_groups_off(&mut splash, &package, &mut report, version).unwrap();
        assert!(splash["groups"].as_array().unwrap().is_empty());
        // The emptied splash needs no splash layout when the controls are checked.
        let registry = registry::read(&required(&package, registry::ASSET_ID).unwrap().bytes).unwrap();
        check_splash(&splash, &registry, &package, &mut report).unwrap();
        assert!(splash.get("sound_fade_group").is_none());
        assert_eq!(report.versions.as_ref().unwrap().splash_groups_off, ids);
        assert!(report.warnings.iter().any(|warning| {
            warning.file == SPLASH_FILE
                && warning
                    .reason
                    .contains("has no splash window; the splash has no groups")
        }));
    }

    /// A report for a client read as `version`, with the `versions` section the pipeline gives it.
    fn version_report(version: crate::version::ClientVersion) -> Report {
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        report.versions = Some(crate::version::VersionReport {
            client: version,
            client_detected: version.to_string(),
            ..Default::default()
        });
        report
    }

    /// The login screen's roles of `profile/ui/screens.toml` as `write` gives them to a client read as `version`, on
    /// the synthetic 1.298 login layout, with the report.
    fn ko1298_login_screens(version: crate::version::ClientVersion) -> (Table, Report) {
        let package = ko1298_login_package();
        let source: Table = toml::from_str(include_str!("front/screens.toml")).unwrap();
        let mut screens = Table::from_iter([("login".to_owned(), source["login"].clone())]);
        let mut report = version_report(version);
        screen_roles_mapped(&mut screens, &mut report, version).unwrap();
        screen_roles_off(&mut screens, &package, &mut report, version).unwrap();
        let splash: Table = toml::from_str(include_str!("front/splash.toml")).unwrap();
        check_controls(&screens, &splash, &package, &mut report).unwrap();
        (screens, report)
    }

    /// CONV-062 (GST-059, Q-1948): the 1.298 login screen's flat server list names each group in its row's text,
    /// `group_name.{n}` = `Group_ServerList_01/server_{n}/List_Server`, which resolves in every row of both nations'
    /// layouts and is listed as mapped. The pinned engine's screen catalogue resolves it through the written file. A
    /// 1534 client keeps the row window's path.
    #[test]
    fn conv_062_the_1298_group_names_are_the_row_texts_q_1948() {
        use crate::version::ClientVersion;
        use cs_profile::engine::front::screen_path;

        let (screens, report) = ko1298_login_screens(ClientVersion::Ko1298);
        let login = screens["login"].as_table().unwrap();
        assert_eq!(
            login["group_name.{n}"].as_str(),
            Some("Group_ServerList_01/server_{n}/List_Server")
        );
        let versions = report.versions.as_ref().unwrap();
        assert_eq!(
            versions.screen_roles_mapped["login"]["group_name.{n}"],
            "Group_ServerList_01/server_{n}/List_Server"
        );
        assert!(!versions.screen_roles_off["login"].contains("group_name.{n}"));
        assert!(
            !report
                .warnings
                .iter()
                .any(|warning| warning.reason.contains("List_Server")),
            "{:?}",
            report.warnings
        );
        let profile = front_profile_with(screens);
        for n in [1, 20] {
            assert_eq!(
                screen_path(&profile, "login", &format!("group_name.{n}")).as_deref(),
                Some(format!("Group_ServerList_01/server_{n}/List_Server").as_str())
            );
        }

        let (screens, report) = ko1298_login_screens(ClientVersion::Ko1534);
        assert_eq!(
            screens["login"]["group_name.{n}"].as_str(),
            Some("Group_ServerList_01/server_{n}")
        );
        assert!(report.versions.unwrap().screen_roles_mapped.is_empty());
    }

    /// CONV-062 (GST-059, Q-1948): the 1.298 row's cumulative load gauge, `group_gauge.{n}.{m}` =
    /// `Group_ServerList_01/server_{n}/{m}`, is written when the pinned engine's screen catalogue declares the role,
    /// and then resolves in every row and step of both nations' layouts; otherwise it is not written (the pinned loader
    /// refuses an unknown role) and is listed as waiting with its path. The check takes a declared role, such as
    /// `group_name.{n}`, as declared.
    #[test]
    fn conv_062_the_1298_load_gauges_wait_for_a_declaring_engine_q_1948() {
        use crate::version::ClientVersion;

        let name = "Group_ServerList_01/server_{n}/List_Server";
        assert!(screen_role_declared("login", "group_name.{n}", name).unwrap());
        assert!(!screen_role_declared("login", "group_label.{n}", name).unwrap());
        let gauge = "Group_ServerList_01/server_{n}/{m}";
        let declared = screen_role_declared("login", "group_gauge.{n}.{m}", gauge).unwrap();
        let (screens, report) = ko1298_login_screens(ClientVersion::Ko1298);
        let versions = report.versions.as_ref().unwrap();
        let written = screens["login"]
            .get("group_gauge.{n}.{m}")
            .and_then(Value::as_str);
        if declared {
            assert_eq!(written, Some(gauge));
            assert_eq!(
                versions.screen_roles_mapped["login"]["group_gauge.{n}.{m}"],
                gauge
            );
            assert!(versions.screen_roles_waiting.is_empty());
            assert!(
                !report
                    .warnings
                    .iter()
                    .any(|warning| warning.reason.contains("MAP-200")
                        && warning.reason.contains("group_gauge")),
                "{:?}",
                report.warnings
            );
        } else {
            assert_eq!(written, None);
            assert_eq!(
                versions.screen_roles_waiting["login"]["group_gauge.{n}.{m}"],
                gauge
            );
            assert!(!versions.screen_roles_mapped["login"].contains_key("group_gauge.{n}.{m}"));
        }
        // The 1534 profile maps no gauge.
        let (screens, report) = ko1298_login_screens(ClientVersion::Ko1534);
        assert!(screens["login"].get("group_gauge.{n}.{m}").is_none());
        assert!(report.versions.unwrap().screen_roles_waiting.is_empty());
    }

    /// CONV-062 (GST-059, Q-1948): the 1.298 load gauges are written and the pinned engine's screen catalogue resolves
    /// them through the written file, row 1 step 1 to row 20 step 12.
    #[test]
    fn conv_062_the_1298_load_gauges_read_back_q_1948() {
        use crate::version::ClientVersion;
        use cs_profile::engine::front::screen_path;

        let (screens, report) = ko1298_login_screens(ClientVersion::Ko1298);
        assert_eq!(
            screens["login"]
                .get("group_gauge.{n}.{m}")
                .and_then(Value::as_str),
            Some("Group_ServerList_01/server_{n}/{m}"),
            "{:?}",
            report.versions.as_ref().unwrap().screen_roles_waiting
        );
        let profile = front_profile_with(screens);
        for (n, m) in [(1, 1), (3, 12), (20, 12)] {
            assert_eq!(
                screen_path(&profile, "login", &format!("group_gauge.{n}.{m}")).as_deref(),
                Some(format!("Group_ServerList_01/server_{n}/{m}").as_str())
            );
        }
    }

    /// CONV-062 (GST-052, Q-1949): the 1.298 front values: `front.login.centre_panels` = true is written into the front
    /// file's `login` table when the pinned schema declares the key, and otherwise not written and reported among the
    /// profile's waiting keys with its value. A 1534 client gets neither.
    #[test]
    fn conv_062_the_1298_front_values_wait_for_a_declaring_engine_q_1949() {
        use crate::version::ClientVersion;

        let schema = cs_profile::engine::profile_schema().unwrap();
        let mut values: Table = toml::from_str(include_str!("front/values.toml")).unwrap();
        version_values(&mut values, ClientVersion::Ko1298).unwrap();
        let mut report = version_report(ClientVersion::Ko1298);
        report.record_profile_rules().unwrap();
        let report = serde_json::to_value(&report).unwrap();
        let waits = waiting(ClientVersion::Ko1298).unwrap();
        // GST-052 (Q-1949), GST-050A (Q-2263), GST-054A (Q-2264).
        for (key, value) in [
            ("front.login.centre_panels", Value::Boolean(true)),
            ("front.world_list.order", Value::String("population".into())),
            ("front.notice.first_last", Value::Boolean(true)),
        ] {
            let (group, field) = key["front.".len()..].split_once('.').unwrap();
            let written = values.get(group).and_then(|group| group.get(field)).cloned();
            let reported = report["profile"]["keys_waiting"][key].clone();
            if schema.entry(key).is_some() {
                assert_eq!(written, Some(value), "{key}");
                assert!(!waits.contains_key(key), "{key}");
                assert!(reported.is_null(), "{key}");
            } else {
                assert_eq!(written, None, "{key}");
                assert_eq!(waits.get(key), Some(&value), "{key}");
                assert_eq!(reported, serde_json::to_value(&value).unwrap(), "{key}");
            }
        }
        let mut values: Table = toml::from_str(include_str!("front/values.toml")).unwrap();
        version_values(&mut values, ClientVersion::Ko1534).unwrap();
        assert!(values["login"].get("centre_panels").is_none());
        assert!(waiting(ClientVersion::Ko1534).unwrap().is_empty());
    }

    /// KOP-110 (ANI-042, Q-2291): the written `profile/anim.toml`, which every client version gets, sets the player
    /// lower body to joints 16 to 23 and the upper body to 1 to 15, and an upper-body clip's closing to `hold`
    /// (Q-2293); the pinned loader takes all three from the file.
    #[test]
    fn kop_110_q_2291_q_2293_anim_profile_writes_the_player_body_ranges() {
        let asset = profile_asset("profile/anim.toml", &animation().unwrap()).unwrap();
        let profile = crate::profile::load_written(
            &["anim"],
            &[("profile/anim.toml".to_owned(), asset.asset().bytes.clone())],
        );
        let range = |key| match profile.get(key) {
            Some(cs_profile::ProfileValue::List(items)) => items
                .iter()
                .map(|item| match item {
                    cs_profile::ProfileValue::Int(value) => *value,
                    other => panic!("{key}: {other:?}"),
                })
                .collect::<Vec<_>>(),
            other => panic!("{key}: {other:?}"),
        };
        for (key, want) in [
            (cs_profile::engine::animation::LOWER, [16, 23]),
            (cs_profile::engine::animation::UPPER, [1, 15]),
        ] {
            assert_eq!(range(key), want, "{key}");
            assert!(crate::profile::is_written(&profile, key), "{key}");
        }
        assert!(crate::profile::is_written(
            &profile,
            cs_profile::engine::animation::BINDINGS
        ));
        let closing = cs_profile::engine::animation::UPPER_CLOSING;
        assert_eq!(profile.str(closing), Some("hold"));
        assert!(crate::profile::is_written(&profile, closing));
    }

    /// GST-100 (Q-2275): every client version draws the select bar twice; the pinned schema declares the key.
    #[test]
    fn gst_100_q_2275_every_version_draws_the_select_bar_twice() {
        use crate::version::ClientVersion;

        assert!(
            cs_profile::engine::profile_schema()
                .unwrap()
                .entry("front.select.draws")
                .is_some()
        );
        for version in [
            ClientVersion::Ko1534,
            ClientVersion::Ko1298,
            ClientVersion::Ko1264,
        ] {
            let mut values: Table = toml::from_str(include_str!("front/values.toml")).unwrap();
            version_values(&mut values, version).unwrap();
            assert_eq!(values["select"]["draws"].as_integer(), Some(2), "{version:?}");
            assert!(
                !waiting(version).unwrap().contains_key("front.select.draws"),
                "{version:?}"
            );
        }
    }

    /// CONV-062 (Q-2263): the 1.298 creation panels come in from the sides opposite to 1534's, class from the left and
    /// race from the right, with the default margins and pacing, and the pinned loader takes the written groups. A 1534
    /// client keeps the profile default (no groups written).
    #[test]
    fn conv_062_the_1298_creation_panels_slide_in_from_the_opposite_sides_q_2263() {
        use crate::version::ClientVersion;

        let mut values: Table = toml::from_str(include_str!("front/values.toml")).unwrap();
        version_values(&mut values, ClientVersion::Ko1298).unwrap();
        let groups = values["create"]["slide"]["groups"].as_array().unwrap();
        let sides: Vec<_> = groups
            .iter()
            .map(|row| {
                (
                    row["group"].as_str().unwrap(),
                    row["from"].as_str().unwrap(),
                    row["margin"].as_integer().unwrap(),
                    row["pace"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            sides,
            [
                ("class_group", "left", 50, "own"),
                ("race_group", "right", 50, "own"),
                ("name_group", "bottom", 30, "with:class_group"),
            ]
        );
        let create = Table::from_iter([("create".to_owned(), values["create"].clone())]);
        let profile = crate::profile::load_written(
            &["front"],
            &[(
                FRONT_FILE.to_owned(),
                toml::to_string(&create).unwrap().into_bytes(),
            )],
        );
        crate::profile::assert_values(&profile, r#""front.create.slide.lead" = "race_group""#);

        let mut values: Table = toml::from_str(include_str!("front/values.toml")).unwrap();
        version_values(&mut values, ClientVersion::Ko1534).unwrap();
        assert!(
            values
                .get("create")
                .and_then(|create| create.get("slide"))
                .is_none()
        );
    }

    /// CONV-062 (GST-052, Q-1949): the 1.298 front file centres the account panel and the server list, and the pinned
    /// loader reads `front.login.centre_panels` back as true from the written file.
    #[test]
    fn gst_052_the_1298_login_panels_are_centred_q_1949() {
        use crate::version::ClientVersion;

        let mut values: Table = toml::from_str(include_str!("front/values.toml")).unwrap();
        version_values(&mut values, ClientVersion::Ko1298).unwrap();
        assert_eq!(values["login"].get("centre_panels"), Some(&Value::Boolean(true)));
        let login = Table::from_iter([("login".to_owned(), values["login"].clone())]);
        let profile = crate::profile::load_written(
            &["front"],
            &[(
                FRONT_FILE.to_owned(),
                toml::to_string(&login).unwrap().into_bytes(),
            )],
        );
        crate::profile::assert_values(&profile, r#""front.login.centre_panels" = true"#);
        assert!(crate::profile::is_written(&profile, "front.login.centre_panels"));
    }

    #[test]
    fn map_197_no_text_table_writes_every_text_empty_q_2120() {
        let mut entries = BTreeMap::new();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        write_texts(None, &mut entries, &mut report).unwrap();
        assert_eq!(
            entries
                .get(&format!("ko.text.{LOGOUT_COUNTDOWN}"))
                .map(String::as_str),
            Some("")
        );
        assert!(text_ids().all(|id| {
            entries
                .get(&format!("ko.text.{id}"))
                .is_some_and(String::is_empty)
        }));
        let reasons: Vec<_> = report
            .warnings
            .iter()
            .map(|warning| warning.reason.as_str())
            .collect();
        assert_eq!(reasons, [NO_TEXT_TABLE]);
    }

    #[test]
    fn map_172_a_front_sound_the_client_lacks_is_left_out_q_2121() {
        let client = crate::test_support::Client::new();
        let index = client.index();
        let package = Package::default();
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        assert_eq!(
            optional_sound(&index, &package, &mut report, MUSIC, AssetKind::Music).unwrap(),
            None
        );
        assert_eq!(
            optional_sound(&index, &package, &mut report, SPLASH_SOUND, AssetKind::Sound).unwrap(),
            None
        );
        let warned: Vec<_> = report
            .warnings
            .iter()
            .map(|warning| warning.file.as_str())
            .collect();
        assert_eq!(warned, [SPLASH_SOUND, MUSIC]);
        assert!(
            report
                .warnings
                .iter()
                .all(|warning| warning.class == WarningClass::Absent)
        );
        // A sound the client ships still has to convert.
        client.file("Snd/Intro_Sound.mp3", b"not converted");
        let index = client.index();
        let error = optional_sound(&index, &package, &mut report, MUSIC, AssetKind::Music).unwrap_err();
        assert!(
            error.to_string().contains("MAP-172: missing converted"),
            "{error}"
        );
    }

    #[test]
    fn map_201_reads_only_the_version_files_value() {
        let version = version_files(
            b"\xef\xbb\xbf[other]\r\nFiles=1234\r\nSite=\xff\r\n[vErSiOn]\r\n fIlEs = +9074 ; comment\r\n",
        )
        .unwrap();
        assert_eq!(version_value(version), "9.074");
        assert_eq!(version_value(-20), "-0.020");
        assert_eq!(version_files(b"[other]\nFiles=1234").unwrap(), 0);
        assert!(version_files(b"[Version]\nFiles=not-a-number").is_err());
        assert!(version_files(&vec![b' '; MAX_BYTES + 1]).is_err());
    }

    // MAP-202: `<n>_light_2` is named, not left to the folder rule. The event-result swap textures are not
    // omitted (MAP-640, Q-1555).
    #[test]
    fn map_202_never_shown_files_are_omitted_and_the_scene_inputs_kept() {
        let client = tempfile::tempdir().unwrap();
        let never = [
            "ChrSelect/ka_light_2.n3light",
            "ChrSelect/el_light_2.n3light",
            "ChrSelect/ka_defaultlight.n3light",
            "ChrSelect/ka_chair.n3shape",
            "ChrSelect/upc_ka_xx.n3chr",
            "ChrSelect/select.n3scene",
            "ChrSelect/char_select.uif",
            "KnightMovie/dungeon.avi",
            "Snd/char_select_turn.wav",
        ];
        let shown = [
            "ChrSelect/ka_light_0.n3light",
            "ChrSelect/el_light_1.n3light",
            "ChrSelect/Data/ka_lording_camera.n3camera",
            "ChrSelect/upc_ka_at.n3joint",
            // MAP-172A (Q-2221): with its character, `Intro\` is the login scene's.
            "Intro/intro.n3chr",
            "Intro/0.n3light",
            // Q-2237: and so is the roar.
            "Snd/bgm_login.MP3",
            "Misc/ka_light_2.n3light",
            "UI/hunter01.dxt",
            "UI/main_win01.dxt",
            "UI/main_lose02.dxt",
            "UI/elmo_wina.dxt",
            "UI/karu_winb.dxt",
        ];
        for path in never.iter().chain(&shown) {
            let path = client.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, []).unwrap();
        }
        let index = ClientIndex::build(client.path()).unwrap();
        let sources = Sources::load(&index, true);
        assert!(sources.enabled);
        for path in never {
            let key = path.to_lowercase();
            assert_eq!(index.lookup(path).map(|file| file.key()), Some(key.as_str()));
            assert!(sources.omitted.contains(&key), "{path}");
        }
        for path in shown {
            assert!(!sources.omitted.contains(&path.to_lowercase()), "{path}");
        }
        assert!(scene::is_unapplied_light("chrselect/ka_light_2.n3light", false));
        assert!(!scene::is_unapplied_light("chrselect/ka_light_1.n3light", false));
        assert!(!scene::is_unapplied_light("chrselect/ka_light_3.n3light", false));
        // MAP-191B (Q-2331): the later scene applies light 2.
        assert!(!scene::is_unapplied_light("chrselect/ka_light_2.n3light", true));
        // A run that is not a full-client run converts no front end and omits nothing.
        let partial = Sources::load(&index, false);
        assert!(!partial.enabled && partial.omitted.is_empty());
        // Without the login scene's character, `Intro\` is never shown.
        let bare = tempfile::tempdir().unwrap();
        for path in [
            "ChrSelect/ka_light_0.n3light",
            "Intro/0.n3light",
            "Snd/bgm_login.MP3",
        ] {
            let path = bare.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, []).unwrap();
        }
        let index = ClientIndex::build(bare.path()).unwrap();
        let bare = Sources::load(&index, true);
        assert!(bare.enabled && bare.omitted.contains("intro/0.n3light"));
        assert!(bare.omitted.contains("snd/bgm_login.mp3"));
    }

    // TST-044 (Q-1193): KOP-078's variants stand alone; no war loading variant is written.
    #[test]
    fn map_640_writes_no_war_loading_variant() {
        let loading = loading_values().unwrap();
        let variants = loading["variants"].as_array().unwrap();
        assert_eq!(variants.len(), 4);
        assert!(variants.iter().all(|variant| variant.get("when").is_none()));
        assert!(
            variants
                .iter()
                .all(|variant| variant["window"].as_str() != Some("loading_moon"))
        );
    }

    /// CONV-072 (Q-2300): a base detected as a later version has no window registry when its front end is written:
    /// with no older window there is no form to read it for, and the controls wait for the look's windows, whose
    /// check still needs a registry.
    #[test]
    fn q_2300_a_windowless_base_writes_its_front_end_for_the_look() {
        let package = Package::default();
        assert!(older_forms(&package, &BTreeSet::new(), None).unwrap().is_empty());
        assert!(older_forms(&package, &BTreeSet::from(["character_create"]), None).is_err());
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        let error = check_look_controls(&package, &mut report)
            .unwrap_err()
            .to_string();
        assert!(error.starts_with("MAP-190: missing converted"), "{error}");
    }

    /// MAP-204 (CONV-030): the ten deliberate front-end deviations are reported, each under MAP-204 with the profile
    /// file that carries it.
    #[test]
    fn map_204_front_end_deviations_are_reported() {
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        report_deviations(&mut report);
        assert_eq!(report.deviations.len(), 10);
        assert!(
            report
                .deviations
                .iter()
                .all(|deviation| deviation.requirement == "MAP-204")
        );
        let files = |file: &str| {
            report
                .deviations
                .iter()
                .filter(|deviation| deviation.files == BTreeSet::from([file.to_owned()]))
                .count()
        };
        assert_eq!(
            [FRONT_FILE, SCREENS_FILE, MESSAGES_FILE, LOADING_FILE].map(files),
            [3, 3, 2, 2]
        );
    }

    /// The front-end files `write` builds from the profile sources (the resolved music, version and splash sound
    /// set to fixed asset IDs), loaded through the pinned loader.
    fn front_profile() -> cs_profile::Profile {
        let mut screens: Table = toml::from_str(include_str!("front/screens.toml")).unwrap();
        let loading = table_mut(&mut screens, "loading").unwrap().clone();
        for name in LOADING_WINDOWS {
            screens.insert(name.into(), Value::Table(loading.clone()));
        }
        front_profile_with(screens)
    }

    /// `front_profile` with `screens` as the written `profile/ui/screens.toml`.
    fn front_profile_with(screens: Table) -> cs_profile::Profile {
        let mut values: Table = toml::from_str(include_str!("front/values.toml")).unwrap();
        table_mut(&mut values, "loading")
            .unwrap()
            .insert("version_value".into(), "1.534".into());
        values.insert("music".into(), "snd/intro_sound.opus".into());
        let mut splash: Table = toml::from_str(include_str!("front/splash.toml")).unwrap();
        splash.insert("sound".into(), "snd/bless.opus".into());
        let messages: Table = toml::from_str(include_str!("front/messages.toml")).unwrap();
        // The windows the front-end files name, as MAP-198 registers them.
        let windows: Table = [
            "splash",
            "login",
            "world_entry",
            "nation_select",
            "nation_confirm",
            "character_select",
            "character_create",
            "rename",
            "message_box",
            "loading",
        ]
        .into_iter()
        .chain(LOADING_WINDOWS)
        .map(|name| (name.to_owned(), Value::Table(Table::new())))
        .collect();
        let files = [
            (registry::ASSET_ID, windows),
            (FRONT_FILE, values),
            (SPLASH_FILE, splash),
            (LOADING_FILE, loading_values().unwrap()),
            (MESSAGES_FILE, messages),
            (SCREENS_FILE, screens),
        ]
        .map(|(file, doc)| (file.to_owned(), toml::to_string(&doc).unwrap().into_bytes()));
        crate::profile::load_written(&["front"], &files)
    }

    /// KOP-072 (GST-012): the control paths of `profile/ui/screens.toml`, resolved by the pinned engine's screen
    /// catalogue, including the numbered families and every loading variant.
    #[test]
    fn kop_072_control_paths() {
        use cs_profile::engine::front::screen_path;
        let profile = front_profile();
        for (window, role, path) in [
            ("login", "panel", "Group_LogIn"),
            ("login", "account", "Group_LogIn/Edit_ID"),
            ("login", "password", "Group_LogIn/Edit_PW"),
            ("login", "submit", "Group_LogIn/btn_ok"),
            ("login", "quit", "Group_LogIn/Btn_Cancel"),
            ("login", "options", "Group_LogIn/Btn_Option"),
            ("login", "homepage", "Group_LogIn/btn_homepage"),
            ("login", "world_list", "Group_ServerList_01"),
            ("login", "connect", "Group_ServerList_01/Btn_Connect"),
            ("login", "group_name.20", "Group_ServerList_01/server_20"),
            (
                "login",
                "group_mark_left.3",
                "Group_ServerList_01/server_img_left_3",
            ),
            (
                "login",
                "group_mark_right.3",
                "Group_ServerList_01/server_img_right_3",
            ),
            ("login", "notice.2", "Group_Notice_2"),
            ("login", "notice_close.2", "Group_Notice_2/btn_ok"),
            ("login", "notice_title.2.5", "Group_Notice_2/text_notice_name_05"),
            ("login", "notice_body.1.12", "Group_Notice_1/text_notice_12"),
            ("login", "introduction", "Group_Introduction"),
            ("login", "king.1", "Group_Introduction/group_ka_king/text_ka_king"),
            ("login", "king.2", "Group_Introduction/group_el_king/text_el_king"),
            ("login", "intro_text.1", "Group_Introduction/text_ka_introduction"),
            ("login", "intro_text.2", "Group_Introduction/text_el_introduction"),
            ("login", "account_status", "Premium"),
            ("world_entry", "name", "server/List_Server"),
            ("world_entry", "gauge.12", "server/12"),
            ("nation_select", "nation_button.1", "btn_karus_selection"),
            ("nation_select", "nation_button.2", "btn_elmo_selection"),
            ("nation_select", "back", "btn_back"),
            ("nation_select", "nation_text.1", "text_karus_notice"),
            ("nation_select", "nation_text.2", "text_elmo_notice"),
            ("nation_confirm", "text", "text_msg"),
            ("nation_confirm", "ok", "btn_ok"),
            ("nation_confirm", "cancel", "btn_cancel"),
            ("character_select", "start", "btn_start"),
            ("character_select", "delete", "btn_delete"),
            ("character_select", "right", "btn_right"),
            ("character_select", "name", "str_id"),
            ("character_select", "level", "str_lev"),
            ("character_select", "class", "str_job"),
            ("character_create", "race_group", "Group_race"),
            ("character_create", "race_button.4", "Group_race/btn_race_ka_pt"),
            ("character_create", "race_button.13", "Group_race/btn_race_el_rf"),
            ("character_create", "description", "Group_race/text_desc"),
            ("character_create", "create", "Group_race/btn_create"),
            ("character_create", "class_button.3", "Group_class/btn_class_mage"),
            ("character_create", "class_disabled.4", "Group_class/img_priest"),
            ("character_create", "stat_value.str", "Group_class/text_str"),
            ("character_create", "stat_favoured.dex", "Group_class/dex_02"),
            ("character_create", "stat_up.int", "Group_class/btn_int_right"),
            ("character_create", "points", "Group_class/text_bonus"),
            ("character_create", "hair_next", "Group_class/btn_hair_right"),
            ("character_create", "name", "Group_name/edit_name"),
            ("rename", "message_text", "box_msg/string_msg"),
            ("rename", "entry_name", "box_edit/edit_id"),
            ("rename", "entry_cancel", "box_edit/btn_cancel_edit"),
            ("message_box", "message", "Text_Message"),
            ("message_box", "title", "Text_Title"),
            ("message_box", "entry", "Edit_Common"),
            ("message_box", "ok", "Btn_OK"),
            ("message_box", "cancel", "Btn_Cancel"),
        ] {
            assert_eq!(
                screen_path(&profile, window, role).as_deref(),
                Some(path),
                "{window} {role}"
            );
        }
        for window in ["loading", "loading_karus", "loading_elmorad", "loading_event"] {
            for (role, path) in [
                ("info", "Text_Info"),
                ("progress", "Progress_Loading"),
                ("version", "Text_Version"),
            ] {
                assert_eq!(
                    screen_path(&profile, window, role).as_deref(),
                    Some(path),
                    "{window} {role}"
                );
            }
        }
        // `register` maps to the empty path: absent.
        assert!(screen_path(&profile, "login", "register").is_none_or(|path| path.is_empty()));
    }

    /// KOP-073 (GST-013): the message roles' texts and titles, read through the pinned engine's message catalogue.
    #[test]
    fn kop_073_message_roles() {
        use cs_profile::engine::front::message_ids;
        let profile = front_profile();
        let text = |id: &str| {
            if id.starts_with("ko.") {
                id.to_owned()
            } else {
                format!("ko.text.{id}")
            }
        };
        for (roles, id, title) in [
            (&["startup.outdated"][..], "4803", None),
            (&["startup.use_launcher"], "ko.front.use_launcher", None),
            (&["startup.invalid_data"], "ko.front.invalid_tables", None),
            (&["login.connecting", "world.connecting"], "6609", None),
            (&["login.connect_failed", "world.connect_failed"], "2905", None),
            (&["login.bad_credentials"], "6120", Some("2909")),
            (&["login.banned", "world.banned"], "6956", Some("2909")),
            (&["login.already_online"], "2915", Some("2909")),
            (&["login.maintenance", "world.maintenance"], "2916", Some("2909")),
            (&["login.full"], "6950", Some("2909")),
            (&["login.rate_limited", "login.refused"], "2908", Some("2909")),
            (&["login.timeout", "connection.lost"], "1601", None),
            (&["login.options"], "6524", None),
            (&["world.full"], "7699", None),
            (&["world.closed"], "6951", None),
            (&["world.login_failed"], "2906", None),
            (&["nation.confirm"], "10420", None),
            (&["select.exit"], "1502", None),
            (&["select.no_free_slot"], "7675", None),
            (&["select.delete_disabled"], "1501", None),
            (&["select.delete_failed.name_mismatch"], "1514", None),
            (&["select.delete_failed.not_found"], "1513", None),
            (
                &[
                    "select.delete_failed.level_too_high",
                    "select.delete_failed.not_allowed",
                ],
                "1517",
                None,
            ),
            (&["select.blocked"], "2914", None),
            (&["create.name_charset"], "7698", None),
            (&["create.name_empty"], "1905", Some("1901")),
            (&["create.race_unset"], "1908", Some("1901")),
            (&["create.class_unset"], "1904", Some("1901")),
            (&["create.points_left"], "1913", Some("1901")),
            (
                &[
                    "create.name_forbidden",
                    "create.name_length",
                    "create.name_blocked",
                    "create.name_invalid",
                ],
                "1906",
                Some("1901"),
            ),
            (&["create.slot_used"], "1911", Some("1901")),
            (&["create.name_taken"], "1912", Some("1901")),
            (&["create.not_allowed"], "1907", Some("1901")),
            (&["create.refused"], "1915", Some("1901")),
            (&["rename.required"], "12503", None),
            (&["rename.too_long"], "12502", None),
            (&["rename.invalid"], "7654", None),
            (&["rename.taken"], "12500", None),
            (&["rename.done"], "12501", None),
            (&["rename.failed"], "ko.front.unknown_result", None),
            (
                &[
                    "disconnect.shutdown",
                    "disconnect.kicked",
                    "disconnect.duplicate_login",
                    "disconnect.other",
                ],
                "6950",
                None,
            ),
            (&["disconnect.protocol_error", "disconnect.timeout"], "1601", None),
            (&["disconnect.version"], "4803", None),
            (&["disconnect.maintenance"], "2916", None),
            (&["disconnect.banned"], "2914", None),
            // Q-1719: the stock logout countdown.
            (&["logout.countdown"], "7632", None),
        ] {
            for role in roles {
                let (loaded, loaded_title) = message_ids(&profile, role).unwrap_or_else(|| panic!("{role}"));
                assert_eq!(loaded, text(id), "{role}");
                assert_eq!(loaded_title.map(str::to_owned), title.map(text), "{role}");
            }
        }
        // Not bound (Q-1717, Q-1719): exactly the eight roles of `FALLBACK_MESSAGES` show the engine's `front.<role>`
        // strings.
        let unbound: BTreeSet<_> = cs_profile::engine::front::MESSAGE_ROLES
            .iter()
            .map(|role| message_ids(&profile, role.name).unwrap().0)
            .filter(|id| id.starts_with("front."))
            .collect();
        assert_eq!(unbound.len(), 8);
        assert_eq!(
            unbound,
            FALLBACK_MESSAGES.iter().map(|(id, _)| (*id).to_owned()).collect()
        );
    }

    /// KOP-073 and MAP-197 (Q-1719): the logout countdown's stock text, read from a synthetic text table through the
    /// stock reader, is written as `ko.text.7632` with its printf placeholder named `seconds`, the one argument the
    /// pinned engine's catalogue declares for `logout.countdown`. Absent from the table, it is written empty and
    /// reported as MAP-197 says.
    #[test]
    fn kop_073_map_197_logout_countdown_takes_seconds_q_1719() {
        use crate::test_support::{tbl, text};
        use ko_formats::tbl::{Cell, Column};

        let role = cs_profile::engine::front::message_role("logout.countdown").unwrap();
        assert_eq!(role.arguments, ["seconds"]);
        let written = |rows: &[(u32, &str)]| {
            let rows: Vec<_> = rows
                .iter()
                .map(|&(id, value)| vec![Cell::U32(id), text(value)])
                .collect();
            let texts = TextTable::from_slice(&tbl(&[Column::U32, Column::String], &rows)).unwrap();
            let mut entries = BTreeMap::new();
            let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
            write_texts(Some(&texts), &mut entries, &mut report).unwrap();
            let warned: Vec<_> = report
                .warnings
                .iter()
                .map(|warning| warning.reason.clone())
                .filter(|reason| reason.contains(" 7632"))
                .collect();
            (entries.remove("ko.text.7632"), warned)
        };
        assert_eq!(
            written(&[(LOGOUT_COUNTDOWN, "Synthetic %d s")]),
            (Some("Synthetic {seconds} s".to_owned()), vec![])
        );
        assert_eq!(
            written(&[(LOGOUT_COUNTDOWN, "Synthetic %d %d")]),
            (
                Some("Synthetic {seconds} ".to_owned()),
                vec!["MAP-197: text 7632 has 2 placeholders for 1 arguments".to_owned()]
            )
        );
        assert_eq!(
            written(&[]),
            (
                Some(String::new()),
                vec!["MAP-197: missing text 7632. Emitted an empty string".to_owned()]
            )
        );
    }

    /// KOP-074 and KOP-078: the profile strings the strings writer adds for the front end. The nation and race names
    /// come from a synthetic text table through the stock reader; a text the table lacks is written empty and
    /// reported. The other front-end texts are the profile's own.
    #[test]
    fn kop_074_kop_078_front_literals() {
        use crate::test_support::{tbl, text};
        use ko_formats::tbl::{Cell, Column};

        let rows: Vec<_> = [(11901, "Synthetic {nation} one"), (11902, "Synthetic nation two")]
            .into_iter()
            .chain([3602, 3603, 3604, 3605, 3606, 3607].map(|id| (id, "Synthetic race")))
            .map(|(id, value)| vec![Cell::U32(id), text(value)])
            .collect();
        let texts = TextTable::from_slice(&tbl(&[Column::U32, Column::String], &rows)).unwrap();
        let mut entries = BTreeMap::new();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        write_texts(Some(&texts), &mut entries, &mut report).unwrap();
        assert_eq!(entries["ko.front.nation.1"], "Synthetic {{nation}} one");
        assert_eq!(entries["ko.front.nation.2"], "Synthetic nation two");
        for race in [1, 2, 4, 11, 12, 13] {
            assert_eq!(
                entries[&format!("ko.front.race.{race}")],
                "Synthetic race",
                "{race}"
            );
        }
        // Race 3 reads text 3608, which the table lacks.
        assert_eq!(entries["ko.front.race.3"], "");
        let absent: Vec<_> = report
            .warnings
            .iter()
            .filter(|warning| warning.class == WarningClass::Absent)
            .map(|warning| warning.reason.as_str())
            .collect();
        assert_eq!(
            absent,
            ["text 3608 for ko.front.race.3 is absent; written empty (MAP-499A)"]
        );
        assert_eq!(entries["ko.front.level"], "{level}");
        assert_eq!(entries["ko.front.loading.zone"], "");
        for (key, text) in [
            ("invalid_tables", "Game data could not be read."),
            ("use_launcher", "Please start the game from the launcher."),
            ("unknown_result", "Unexpected reply."),
            ("version", "Version {version}"),
            ("stat.str", "Strength"),
            ("stat.sta", "Health"),
            ("stat.dex", "Dexterity"),
            ("stat.int", "Intelligence"),
            ("stat.mp", "Magic Power"),
            ("loading.start", "Loading…"),
            ("loading.effects", "Loading effects… {percent}%"),
            ("loading.terrain_alloc", "Preparing terrain…"),
            ("loading.terrain_patches", "Loading terrain… {percent}%"),
            ("loading.grass", "Loading grass… {percent}%"),
            ("loading.terrain_tiles", "Loading terrain textures… {percent}%"),
            ("loading.terrain_lightmap", "Loading terrain lighting… {percent}%"),
            ("loading.water", "Loading water…"),
            ("loading.colour_map", "Loading terrain colours… {percent}%"),
            ("loading.objects", "Loading objects… {percent}%"),
            ("loading.object_effects", "Loading object effects… {percent}%"),
            ("loading.characters", "Loading characters… {percent}%"),
            ("loading.world_data", "Loading world data ({page}/{count})…"),
        ] {
            assert_eq!(entries[&format!("ko.front.{key}")], text, "{key}");
        }
    }

    /// STR-032: without `--name-filter` the blocked-word table is empty; with it, the realm owner's words in order.
    /// Both compile with the pinned `name_filter` schema.
    #[test]
    fn str_032_name_filter_is_empty_or_the_realm_owners_words() {
        use cs_formats::table::{self, NoResolver, SourceOptions};

        let tables = cs_profile::engine::engine_tables().unwrap();
        let schema = tables.get("name_filter").unwrap();
        let words = |list: Option<&[String]>| {
            let source = toml::to_string(&name_filter_table(list).unwrap()).unwrap();
            let compiled = table::compile_with_schema(
                schema,
                "tables/name_filter.toml",
                source.as_bytes(),
                &NoResolver,
                &SourceOptions::default(),
            )
            .unwrap();
            let table = table::Table::from_bytes_expecting(&compiled.bytes, schema).unwrap();
            table
                .rows()
                .map(|row| match row.get("word") {
                    Some(table::Value::Str(word)) => word.to_owned(),
                    other => panic!("{other:?}"),
                })
                .collect::<Vec<_>>()
        };
        assert!(words(None).is_empty());
        let owner = ["Synthetic".to_owned(), "Wörd".to_owned()];
        assert_eq!(words(Some(&owner)), owner);

        // The words found in the server programs (here CP949 bytes among junk) are used without `--name-filter`;
        // the file wins over them.
        use crate::program_text::{Source, scan_files, test_entry};
        let table = [
            test_entry("name_filter.1", Source::Server, "Synthwo", &[]),
            test_entry("name_filter.0", Source::Server, "가나", &[]),
            test_entry("name_filter.2", Source::Server, "Absent", &[]),
        ];
        let program = b"\x01\x02Synthwo\0\xff\xb0\xa1\xb3\xaa\0junk".to_vec();
        let mut options = crate::report::RunOptions {
            program_texts: std::sync::Arc::new(scan_files(&table, vec![(Source::Server, "world", program)])),
            ..Default::default()
        };
        let found = name_filter_words(&options).unwrap();
        assert_eq!(found, ["가나", "Synthwo"]);
        // The compiled table keeps its rows in its own order.
        let mut compiled = words(Some(&found));
        compiled.sort();
        assert_eq!(compiled, ["Synthwo", "가나"]);
        options.name_filter = Some(owner.to_vec());
        assert_eq!(name_filter_words(&options).unwrap(), owner);
        options.name_filter = Some(Vec::new());
        assert_eq!(name_filter_words(&options).unwrap(), Vec::<String>::new());
    }

    /// KOP-075: the splash groups, times (21 s in all), backdrop, sound timing and skip, as loaded.
    #[test]
    fn kop_075_splash() {
        let profile = front_profile();
        let splash = profile.structured_file(SPLASH_FILE).unwrap();
        assert_eq!(splash["window"].as_str(), Some("splash"));
        let groups: Vec<_> = splash["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|group| {
                let time = |key: &str| group[key].as_float().unwrap();
                (
                    group["id"].as_str().unwrap(),
                    [time("fade_in"), time("hold"), time("fade_out")],
                )
            })
            .collect();
        assert_eq!(
            groups,
            [
                ("group_k2", [1.5; 3]),
                ("group_mgame", [1.0; 3]),
                ("group_noasystem", [1.5; 3]),
                ("group_presents", [1.5; 3]),
                ("group_knight", [1.5; 3]),
            ]
        );
        let total: f64 = groups.iter().flat_map(|(_, times)| times).sum();
        assert!((total - 21.0).abs() < 1e-9);
        assert_eq!(splash["backdrop"].as_integer(), Some(0xff00_0000));
        assert_eq!(splash["sound_delay"].as_integer(), Some(1));
        assert_eq!(splash["sound_fade_group"].as_integer(), Some(2));
        assert_eq!(splash["sound_fade"].as_integer(), Some(4));
        assert_eq!(splash["skip"].as_str(), Some("key"));
    }

    /// KOP-077 (51h §9.6): the stock client's create checks, in order.
    #[test]
    fn kop_077_create_checks() {
        let profile = front_profile();
        crate::profile::assert_values(
            &profile,
            r#"
            "front.create.checks" = ["name_charset", "name_empty", "race_unset", "class_unset", "points_left", "name_forbidden"]
            "#,
        );
    }

    /// KOP-078 (51h §11.3): the loading variants by zone and winner, and the phases with their texts and bars.
    #[test]
    fn kop_078_loading_variants_and_phases() {
        let profile = front_profile();
        let loading = profile.structured_file(LOADING_FILE).unwrap();
        let expected: Table = toml::from_str(
            r#"
            variants = [
                { window = "loading_event", zones = [810, 820, 830] },
                { window = "loading", zones = [840, 870] },
                { window = "loading_karus", winner = 1 },
                { window = "loading_elmorad", winner = 2 },
            ]
            "#,
        )
        .unwrap();
        assert_eq!(loading["variants"], expected["variants"]);
        let phases: Vec<_> = loading["phases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|phase| {
                (
                    phase["phase"].as_str().unwrap().to_owned(),
                    phase["text"].as_str().unwrap().to_owned(),
                    phase["bar"].to_string(),
                )
            })
            .collect();
        let expected: Vec<_> = [
            ("start", "0"),
            ("effects", "[0, 100]"),
            ("zone", "0"),
            ("terrain_alloc", "[0, 100]"),
            ("terrain_patches", "[0, 100]"),
            ("grass", "[0, 100]"),
            ("terrain_tiles", "[0, 100]"),
            ("terrain_lightmap", "[0, 100]"),
            ("water", "0"),
            ("colour_map", "[60, 75]"),
            ("objects", "[0, 100]"),
            ("object_effects", "[0, 100]"),
            ("characters", "[0, 100]"),
            ("world_data", "\"count\""),
        ]
        .map(|(phase, bar)| {
            (
                phase.to_owned(),
                format!("ko.front.loading.{phase}"),
                bar.to_owned(),
            )
        })
        .into();
        assert_eq!(phases, expected);
    }
}
