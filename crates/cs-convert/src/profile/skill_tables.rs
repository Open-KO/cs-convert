//! Stock skill tables, MAP-480–499, MAP-503, MAP-507–508.

pub(super) mod catalog;
mod effects;

use std::collections::{BTreeMap, BTreeSet};

use cs_formats::table::{
    ColumnDef, IntType, NoResolver, ScalarType, Schema, SourceOptions, compile_with_schema,
};
use cs_pack_core::{AssetKind, Role};
use ko_formats::{server_export, tbl::Cell};
use toml::{Table, Value};

use crate::{
    asset::ValidatedAsset,
    plugin::{ConversionContext, FormatResult},
    raw_table::Sources,
    report::{Deviation, ErrorStage, FileError, Report, Warning, WarningClass},
    server::ServerData,
    writer::Package,
};

const MAIN: &str = "data/skill_magic_main_us.tbl";

/// MAP-219: the texture converted from `UI\skillicon_AA_B.dxt`, AA = icon mod 100 (two digits), B = icon / 100.
fn icon_asset(icon: i64) -> String {
    format!("ui/skillicon_{:02}_{}.ktx2", icon % 100, icon / 100)
}

/// CONV-012: the skill icons `write` looks up by asset ID (MAP-219, `skill_magic_main` column 33), followed as
/// references from the skills table.
pub(crate) fn icon_references(sources: &Sources) -> impl Iterator<Item = String> + '_ {
    sources
        .table("skill_magic_main")
        .into_iter()
        .flat_map(|table| &table.rows)
        .filter(|&(&id, cells)| {
            !matches!(id, 110826 | 210826)
                && !matches!(number(Some(cells), 6), Some(379090000 | 379093000 | 381001000))
        })
        .map(|(_, cells)| {
            let icon = icon_asset(number(Some(cells), 33).unwrap_or_default());
            icon.replace(".ktx2", ".dxt")
        })
}
/// FXR-105 (Q-2698): the skill column saying where a projectile at an entity flies to.
const PROJECTILE_AIM: &str = "projectile_aim";

/// Whether the pinned engine's skill table declares [`PROJECTILE_AIM`].
fn projectile_aim_declared() -> FormatResult<bool> {
    Ok(cs_profile::engine::engine_tables()?
        .get("skills")
        .is_some_and(|schema| {
            schema
                .columns()
                .iter()
                .any(|column| column.name == PROJECTILE_AIM)
        }))
}

/// FXR-105, MAP-164 (Q-2698): an archery skill's aim (first or second type 2): the middle of the target's box for a
/// straight shot, the target joint for a homing one; none for any other skill, which keeps the default.
fn projectile_aim(first: i64, second: i64, motion: &str) -> Option<&'static str> {
    if first != 2 && second != 2 {
        return None;
    }
    match motion {
        "point" => Some("middle"),
        "homing" => Some("joint"),
        _ => None,
    }
}

pub(crate) fn waiting() -> FormatResult<BTreeMap<&'static str, &'static str>> {
    let engine = cs_profile::engine::engine_tables()?;
    let mut waiting = BTreeMap::new();
    if engine.get("skills").is_some() && !projectile_aim_declared()? {
        waiting.insert("skills.projectile_aim", "FXR-105 (Q-2698)");
    }
    for (table, requirement) in [
        ("skills", "MAP-480–489"),
        ("skill_effects", "MAP-490–498, MAP-508"),
        ("statuses", "MAP-499"),
        ("skill_trees", "MAP-484"),
        ("skill_pages", "MAP-484"),
        ("class_changes", "MAP-503"),
    ] {
        if engine.get(table).is_none() {
            waiting.insert(table, requirement);
        }
    }
    let profile = cs_profile::engine::profile_schema()?;
    for (key, requirement) in [
        ("skills.class_window.ids", "MAP-503"),
        ("skills.npc_cast_action", "MAP-489"),
        ("skills.release", "MAP-489"),
    ] {
        if profile.entry(key).is_none() {
            waiting.insert(key, requirement);
        }
    }
    Ok(waiting)
}

type ExportRow<'a> = (&'a server_export::Table, &'a server_export::Row);

#[derive(Default)]
struct Detail<'a> {
    client: Option<&'a [Cell]>,
    export: Option<ExportRow<'a>>,
}

impl Detail<'_> {
    fn client(&self, column: usize) -> i64 {
        number(self.client, column).unwrap_or_default()
    }

    fn number(&self, field: &str, column: usize, default: i64) -> i64 {
        let field = match self.export {
            Some((table, _)) if table.magic_type3_shifted => match field {
                "DirectType" => "Angle",
                "FirstDamage" => "DirectType",
                "TimeDamage" => "FirstDamage",
                "Duration" => "EndDamage",
                "Attribute" => "TimeDamage",
                _ => field,
            },
            _ => field,
        };
        self.export
            .and_then(|row| export_number(row, field))
            .or_else(|| number(self.client, column))
            .unwrap_or(default)
    }
}

fn export_number((table, row): ExportRow<'_>, field: &str) -> Option<i64> {
    match table.cell(row, field)? {
        server_export::Cell::Integer(value) => Some(i64::from(*value)),
        _ => None,
    }
}

pub(crate) fn guard_monster(row: &[Cell]) -> Option<i64> {
    let monster = number(Some(row), 6)?;
    (monster != 0 && number(Some(row), 7) == Some(3)).then_some(monster)
}

pub(crate) fn guard_template(row: &[Cell]) -> Option<(u32, u16)> {
    let monster = guard_monster(row)?;
    let id = crate::server::companions::guard_id(monster)?;
    Some((monster as u32, id))
}

fn companion_effect(id: u32, detail: &Detail<'_>, guards_enabled: bool) -> Option<Table> {
    let mut row = Table::new();
    match id {
        500117 | 500118 => {
            put(&mut row, "kind", "familiar");
            put(
                &mut row,
                "familiar_action",
                if id == 500117 { "summon" } else { "dismiss" },
            );
        }
        _ if guards_enabled => {
            let (_, guard) = guard_template(detail.client?)?;
            put(&mut row, "kind", "summon");
            put(&mut row, "companion", i64::from(guard));
            put(&mut row, "duration", detail.client(11) as f64);
        }
        _ => return None,
    }
    Some(row)
}

pub(super) fn number(row: Option<&[Cell]>, column: usize) -> Option<i64> {
    Some(match row?.get(column.checked_sub(1)?)? {
        Cell::I8(n) => (*n).into(),
        Cell::U8(n) => (*n).into(),
        Cell::I16(n) => (*n).into(),
        Cell::U16(n) => (*n).into(),
        Cell::I32(n) => (*n).into(),
        Cell::U32(n) => (*n).into(),
        _ => return None,
    })
}

fn put(row: &mut Table, key: &str, value: impl Into<Value>) {
    row.insert(key.into(), value.into());
}

/// CONV-070 (Q-2315): the report's count of a later client's skills that can't be used, by column and value.
fn report_unusable(unusable: &BTreeMap<u32, Vec<(&'static str, i64)>>, report: &mut Report) {
    if unusable.is_empty() {
        return;
    }
    let mut by_column = BTreeMap::<&str, BTreeMap<i64, usize>>::new();
    for &(column, value) in unusable.values().flatten() {
        *by_column.entry(column).or_default().entry(value).or_default() += 1;
    }
    warning(
        report,
        MAIN,
        format!(
            "CONV-070 (Q-2315, Q-2318): {} skills hold a value of unknown meaning, or an area of radius 0, that the \
             server's row does not give; they keep their row, name and icon, and can't be used",
            unusable.len()
        ),
    );
    for (column, values) in by_column {
        let counts: Vec<String> = values
            .iter()
            .map(|(value, count)| format!("{value} ({count})"))
            .collect();
        let what = if column == "radius" {
            "CONV-070 (Q-2318): an area status effect of radius 0, with no server radius".to_owned()
        } else {
            format!("CONV-070 (Q-2315): {column} of unknown meaning")
        };
        warning(
            report,
            MAIN,
            format!("{what}, by value (skills): {}", counts.join(", ")),
        );
    }
}

/// MAP-499 (Q-2450): the damaging and stunning skills whose status does not act on a monster, by status: a hostile
/// effect over time, or one that gives the stun, on a status without `npc_effect`. Stock applies both to monsters.
fn idle_on_monsters(effects: &[Table], statuses: &[Table]) -> BTreeMap<String, BTreeSet<i64>> {
    let idle: BTreeMap<i64, &str> = statuses
        .iter()
        .filter(|row| row.get("npc_effect").and_then(Value::as_bool) == Some(false))
        .filter_map(|row| Some((row.get("id")?.as_integer()?, row.get("key")?.as_str()?)))
        .collect();
    let mut found: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
    for effect in effects {
        let Some(status) = effect.get("status").and_then(Value::as_integer) else {
            continue;
        };
        let harm = effect.get("kind").and_then(Value::as_str) == Some("over_time")
            && effect.get("beneficial").and_then(Value::as_bool) != Some(true);
        if (harm || status == catalog::STUN)
            && let Some(key) = idle.get(&status)
            && let Some(skill) = effect.get("skill").and_then(Value::as_integer)
        {
            found.entry((*key).to_owned()).or_default().insert(skill);
        }
    }
    found
}

/// MAP-499 (Q-2450): a report line for each status of [`idle_on_monsters`], with its skills.
fn report_idle_on_monsters(effects: &[Table], statuses: &[Table], report: &mut Report) {
    for (status, skills) in idle_on_monsters(effects, statuses) {
        let ids: Vec<String> = skills.iter().map(i64::to_string).collect();
        warning(
            report,
            MAIN,
            format!(
                "MAP-499 (Q-2450): status {status} does not act on a monster (`npc_effect` false), though {} \
                 damaging or stunning skills give it: {}",
                skills.len(),
                ids.join(", ")
            ),
        );
    }
}

fn list<T: Into<Value>>(items: impl IntoIterator<Item = T>) -> Value {
    Value::Array(items.into_iter().map(Into::into).collect())
}

/// MAP-483: the known kinds of skill that are hidden for their class code or pet target, each reported as one line
/// with its count; a hidden skill of no known kind keeps a line of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum HiddenKind {
    /// Skills of the pet block (301), or with a pet target.
    Pet,
    /// Classes 113 to 115 and 213 to 215: a later game's classes.
    LaterClass,
    /// Class codes 300 to 364: skills cast from an item.
    Item,
    /// Class codes 400 and above: a later system's skills.
    LaterSystem,
    /// Page-9 skills with a server row, with no commander form in the server data.
    Commander,
    /// Page-9 skills of the client table alone, with no commander form.
    ClientOnlyCommander,
}

impl HiddenKind {
    fn of(id: u32, class: u32, moral: i64) -> Option<Self> {
        Some(match class {
            _ if id / 1000 == 301 || matches!(moral, 33 | 34) => Self::Pet,
            113..=115 | 213..=215 => Self::LaterClass,
            300..=364 => Self::Item,
            400.. => Self::LaterSystem,
            _ => return None,
        })
    }

    fn line(self, count: usize) -> String {
        let what = match self {
            Self::Pet => "pet skills hidden from the skill window",
            Self::LaterClass => {
                "skills of classes 113 to 115 and 213 to 215 hidden: a later game's classes, which the server rules \
                 have no place for"
            }
            Self::Item => {
                "item skills of class codes 300 to 364 hidden from the skill window; their items still cast them"
            }
            Self::LaterSystem => {
                "skills with a class code of 400 or more hidden: a later system, which no server row grants"
            }
            Self::Commander => "commander skills hidden: the server data has no commander form",
            Self::ClientOnlyCommander => {
                "commander skills of the client table alone hidden: no server row, and no commander form"
            }
        };
        format!("MAP-483: {count} {what}")
    }
}

fn warning(report: &mut Report, file: &str, reason: impl Into<String>) {
    report.warnings.insert(Warning {
        file: file.into(),
        class: WarningClass::KnownDefect,
        reason: reason.into(),
    });
}

fn source(rows: Vec<Table>) -> Table {
    Table::from_iter([("row".into(), list(rows))])
}

pub(crate) fn emit(package: &mut Package, name: &str, rows: Vec<Table>) -> FormatResult<()> {
    let asset = ValidatedAsset::toml(
        &format!("tables/{name}.toml"),
        AssetKind::Table,
        Role::Both,
        &source(rows),
    )?;
    if package.asset(&asset.asset().id).is_some() {
        package.replace(asset)
    } else {
        package.add(vec![asset])
    }
}

fn accepted(
    schema: &Schema,
    name: &str,
    row: &Table,
    report: &mut Report,
    origin: &str,
    id: u32,
) -> FormatResult<bool> {
    let file = format!("tables/{name}.toml");
    let bytes = toml::to_string(&source(vec![row.clone()]))?;
    if let Err(error) = compile_with_schema(
        schema,
        &file,
        bytes.as_bytes(),
        &NoResolver,
        &SourceOptions::default(),
    ) {
        for error in error {
            warning(
                report,
                origin,
                format!("SKS-010: skill {id} omitted from {name}: {error}"),
            );
        }
        return Ok(false);
    }
    Ok(true)
}

pub(crate) fn package_rows(package: &Package, table: &str) -> FormatResult<Vec<Table>> {
    let file = format!("tables/{table}.toml").parse()?;
    let Some(asset) = package.asset(&file) else {
        return Ok(Vec::new());
    };
    #[derive(serde::Deserialize)]
    struct Rows {
        #[serde(default)]
        row: Vec<Table>,
    }
    Ok(toml::from_slice::<Rows>(&asset.bytes)?.row)
}

/// CONV-070, 51g §2.35A (Q-2315): whether `value` of the skill column `column` is one a later client added, whose
/// meaning is unknown.
fn later_value_unknown(column: &str, value: i64) -> bool {
    match column {
        "target_kind" => matches!(value, 8 | 35..=39),
        "class_page" => matches!(value, 1130..=1159 | 2130..=2159 | 3000..=3640 | 4106..=9215),
        "first_detail_type" => value == 10,
        "weapon_family" => value == 254,
        "buff_type" => matches!(
            value,
            37 | 39 | 41 | 43..=50 | 52..=54 | 150..=160 | 162..=172 | 179..=183 | 185..=191 | 195
        ),
        _ => false,
    }
}

/// CONV-070 (Q-2315): the values of unknown meaning (51g §2.35A) a later client's skill holds that the server's row
/// does not give, by column: the skill keeps its row, name and icon, and can't be used.
fn later_unknown_values(
    client: Option<&[Cell]>,
    main: Option<ExportRow<'_>>,
    buff: Option<(Option<&[Cell]>, Option<ExportRow<'_>>)>,
) -> Vec<(&'static str, i64)> {
    fn client_only(
        column: &'static str,
        field: Option<&str>,
        cells: Option<&[Cell]>,
        at: usize,
        export: Option<ExportRow<'_>>,
    ) -> Option<(&'static str, i64)> {
        let value = number(cells, at)?;
        let given = field.and_then(|field| export.and_then(|row| export_number(row, field)));
        (given.is_none() && later_value_unknown(column, value)).then_some((column, value))
    }
    [
        client_only("target_kind", Some("Moral"), client, 15, main),
        client_only("class_page", Some("Skill"), client, 17, main),
        client_only("weapon_family", None, client, 20, main),
        client_only("first_detail_type", Some("Type1"), client, 27, main),
        buff.and_then(|(cells, export)| client_only("buff_type", Some("BuffType"), cells, 2, export)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// MAP-487: the item kinds a weapon family selects from. The package holds items only as the compiled
/// `tables/items.cstbl`, never as `tables/items.toml`, so they are read from the compiled table.
fn compiled_item_kinds(package: &Package) -> FormatResult<BTreeSet<i64>> {
    Ok(crate::server::item_table(package, "items")?
        .iter()
        .flat_map(|table| table.rows())
        .filter_map(|row| match row.get("kind")? {
            cs_formats::table::Value::UInt(kind) => i64::try_from(kind).ok(),
            cs_formats::table::Value::Int(kind) => Some(kind),
            _ => None,
        })
        .collect())
}

/// MAP-834: reserve the three stock lists and number extra items in item order.
pub(crate) fn write_form_choices(
    sources: &Sources,
    consume_opener: bool,
    text: &mut BTreeMap<String, String>,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<()> {
    const FILE: &str = "data/disguisering_us.tbl";
    let Some(source) = sources.table("disguisering") else {
        return Ok(());
    };
    let skills: BTreeSet<_> = package_rows(package, "skills")?
        .iter()
        .filter_map(|row| row.get("id")?.as_integer())
        .collect();
    let mut lists = BTreeMap::from([(379_090_000, 1), (379_093_000, 2), (381_001_000, 3)]);
    let unknown: BTreeSet<_> = source
        .rows
        .values()
        .filter_map(|cells| number(Some(cells), 5))
        .filter(|item| !lists.contains_key(item))
        .collect();
    for (item, list) in unknown.into_iter().zip(4..=i64::from(u16::MAX)) {
        warning(
            report,
            FILE,
            format!("MAP-834: unknown opening item {item} assigned list {list}"),
        );
        lists.insert(item, list);
    }
    let mut rows = Vec::new();
    let mut kept_lists = BTreeMap::new();
    for (&id, cells) in &source.rows {
        let [
            Cell::U32(_),
            Cell::String(name),
            Cell::I32(group),
            Cell::U32(skill),
            Cell::U32(item),
            Cell::U8(tag),
            Cell::String(note),
        ] = cells.as_slice()
        else {
            warning(report, FILE, format!("MAP-834 key {id}: unexpected column types"));
            continue;
        };
        if !skills.contains(&i64::from(*skill)) {
            warning(report, FILE, format!("MAP-834 key {id}: missing skill {skill}"));
            continue;
        }
        let Some(&list_id) = lists.get(&i64::from(*item)) else {
            warning(
                report,
                FILE,
                format!("MAP-834 key {id}: no free list number for item {item}"),
            );
            continue;
        };
        if u16::try_from(*group).is_err() || rows.len() == 4096 {
            warning(
                report,
                FILE,
                format!("MAP-834 key {id}: group outside u16 or table exceeds 4096 rows"),
            );
            continue;
        }
        let name_id = format!("ko.form_choice.{id}.name");
        text.insert(
            name_id.clone(),
            ko_formats::text::decode_cp949_lossy(name).into_owned(),
        );
        let mut row = Table::from_iter([
            ("id".into(), id.into()),
            ("list".into(), list_id.into()),
            ("name".into(), name_id.into()),
            ("group".into(), (*group).into()),
            ("skill".into(), (*skill).into()),
            ("tag".into(), (*tag).into()),
        ]);
        // KOP-310 and MAP-851 charge the scroll after the default possession-only opening.
        if *item == 381_001_000 && !consume_opener {
            put(&mut row, "cast_item", *item);
        }
        if !note.is_empty() {
            let note_id = format!("ko.form_choice.{id}.note");
            text.insert(
                note_id.clone(),
                ko_formats::text::decode_cp949_lossy(note).into_owned(),
            );
            put(&mut row, "note", note_id);
        }
        kept_lists.insert(i64::from(*item), list_id);
        rows.push(row);
    }
    emit(package, "form_choices", rows)?;
    let Some(main) = sources.table("skill_magic_main") else {
        return Ok(());
    };
    let mut skills = package_rows(package, "skills")?;
    let mut effects = package_rows(package, "skill_effects")?;
    let mut orders = BTreeMap::new();
    for effect in &effects {
        if let (Some(skill), Some(order)) = (effect["skill"].as_integer(), effect["order"].as_integer()) {
            orders
                .entry(skill)
                .and_modify(|next: &mut i64| *next = (*next).max(order + 1))
                .or_insert(order + 1);
        }
    }
    let mut changed = false;
    for skill in &mut skills {
        let Some(id) = skill.get("id").and_then(Value::as_integer) else {
            continue;
        };
        let Some(item) = u32::try_from(id)
            .ok()
            .and_then(|key| main.rows.get(&key))
            .and_then(|cells| number(Some(cells), 21))
        else {
            continue;
        };
        let Some(&list) = kept_lists.get(&item) else {
            continue;
        };
        let order = orders.get(&id).copied().unwrap_or(0);
        if order > 3 {
            warning(
                report,
                FILE,
                format!("MAP-835: skill {id} has no free effect place for a form choice"),
            );
            continue;
        }
        use_form_choice(skill, item, consume_opener);
        effects.push(form_choice_effect(id, order, list));
        changed = true;
    }
    if changed {
        emit(package, "skills", skills)?;
        emit(package, "skill_effects", effects)?;
    }
    Ok(())
}

fn use_form_choice(skill: &mut Table, item: i64, consume_opener: bool) {
    skill.remove("item");
    skill.remove("item_count");
    put(skill, "require_item", item);
    if consume_opener {
        put(skill, "item", item);
    }
}

fn form_choice_effect(skill: i64, order: i64, list: i64) -> Table {
    Table::from_iter([
        ("skill".into(), skill.into()),
        ("order".into(), order.into()),
        ("kind".into(), "choice".into()),
        ("choice_list".into(), list.into()),
    ])
}

pub(crate) fn write(
    sources: &Sources,
    server: Option<&ServerData>,
    context: &ConversionContext<'_>,
    text: &mut BTreeMap<String, String>,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<()> {
    let stock = sources.table("skill_magic_main");
    let mut export = BTreeMap::<(i64, u32), ExportRow<'_>>::new();
    for kind in [0, 1, 2, 3, 4, 5, 8] {
        let name = if kind == 0 {
            "MAGIC".to_owned()
        } else {
            format!("MAGIC_TYPE{kind}")
        };
        if let Some(table) = server.and_then(|data| data.export.tables.get(name.as_str())) {
            for row in &table.rows {
                if let Some(id) = export_number((table, row), if kind == 0 { "MagicNum" } else { "iNum" })
                    .and_then(|id| u32::try_from(id).ok())
                {
                    export.entry((kind, id)).or_insert((table, row));
                }
            }
        } else if stock.is_some() {
            warning(
                report,
                MAIN,
                format!("MAP-480: {name} absent; using available client columns"),
            );
        }
    }
    if stock.is_none() && export.is_empty() {
        // CONV-070: a later client's skill table has no settled layout, so it does not read. Its clips bind by 51b
        // §8.2's slot indices (§5.6, Q-1873), so the player bindings MAP-352 gives those slots are written, with no
        // skill rows, for the character studio to name its clip slots; the clips past them are listed by index
        // (`clip_<index>`) and bound to nothing until a profile names them.
        let later = report
            .options
            .versions
            .as_ref()
            .is_some_and(|versions| versions.later.is_some());
        if later {
            let form_sit_effect = package_rows(package, "effects")?
                .iter()
                .any(|row| row.get("id").and_then(Value::as_integer) == Some(FORM_SIT_EFFECT));
            write_bindings(BTreeSet::new(), &BTreeSet::new(), form_sit_effect, package)?;
        }
        // CONV-065: the classes are the profile's own catalog, not the skill table's. A client read in later layouts,
        // or detected as a later version whether or not its later layouts read, has forms that name them, so they are
        // written though its skill table does not read (1.705's forms failed to pack without them).
        let later_version = report
            .versions
            .as_ref()
            .is_some_and(crate::version::VersionReport::later_without_rules);
        if (later || later_version) && package.asset(&"tables/classes.toml".parse()?).is_none() {
            emit(package, "classes", catalog::class_rows())?;
        }
        return Ok(());
    }

    let engine = cs_profile::engine::engine_tables()?;
    let Some(skill_schema) = engine.get("skills") else {
        return Ok(());
    };
    let Some(effect_base) = engine.get("skill_effects") else {
        return Ok(());
    };
    let extra = [
        ColumnDef::scalar("ko_hit_kind", ScalarType::int(IntType::U8)).nullable(),
        ColumnDef::scalar("ko_flat", ScalarType::Bool).nullable(),
        // MAP-493 type 10: the magic-attack percent KOP-167 applies to base charisma.
        ColumnDef::scalar("ko_magic_attack", ScalarType::int(IntType::U8)).nullable(),
    ];
    let effect_schema = Schema::with_constraints(
        effect_base
            .columns()
            .iter()
            .cloned()
            .chain(extra.clone())
            .collect(),
        Some(vec!["skill".into(), "order".into()]),
        Vec::new(),
        Vec::new(),
    )?;
    let mut trees = catalog::trees();
    let form_keys: BTreeSet<_> = package_rows(package, "forms")?
        .iter()
        .filter_map(|row| row["id"].as_integer())
        .collect();
    let mut form_trees = BTreeMap::<i64, Vec<u32>>::new();
    if let Some(table) = sources.table("skill_magic_6") {
        for (&id, cells) in &table.rows {
            if !form_keys.contains(&i64::from(id)) {
                continue;
            }
            let tree = match number(Some(cells), 5) {
                Some(30040) => 9001,
                Some(30060 | 30061) => 9002,
                _ if number(Some(cells), 23) == Some(0) => 9003,
                _ => continue,
            };
            form_trees.entry(tree).or_default().push(id);
        }
    }
    for (&id, forms) in &form_trees {
        if forms.len() > 32 {
            warning(
                report,
                MAIN,
                format!("SKS-010: skill tree {id} omitted: more than 32 forms"),
            );
            continue;
        }
        trees.push(Table::from_iter([
            ("id".into(), id.into()),
            ("forms".into(), list(forms.iter().copied())),
            ("label".into(), "ko.text.6035".into()),
        ]));
    }
    let tree_keys: BTreeSet<_> = trees.iter().filter_map(|row| row["id"].as_integer()).collect();
    let effect_keys: BTreeSet<_> = package_rows(package, "effects")?
        .iter()
        .filter_map(|row| row["id"].as_integer())
        .collect();
    let weapon_kinds = compiled_item_kinds(package)?;
    let fx = context.reference::<ko_formats::effects::FxTable>(crate::effects_table::STOCK);
    warning(
        report,
        MAIN,
        "MAP-484: skills.order is limited to u16 by the pin; using ascending per-tree ranks",
    );
    let mut skills = Vec::new();
    let mut effect_rows = Vec::new();
    let mut status_keys =
        BTreeSet::from_iter((1..=9).chain([20, 21, 22, 23, 26, 28, 32, 34, 40, 91, 92, 300, 601, 602, 603]));
    let mut bindings = BTreeSet::new();
    let mut order = BTreeMap::new();
    let mut continuance = BTreeSet::new();
    // CONV-070 (Q-2315): a later client's skills that can't be used, with the values of unknown meaning they hold.
    let later = report
        .options
        .versions
        .as_ref()
        .is_some_and(|versions| versions.later.is_some());
    let mut unusable = BTreeMap::<u32, Vec<(&'static str, i64)>>::new();
    // MAP-483: the hidden skills of each known kind, reported as one line per kind.
    let mut hidden_kinds = BTreeMap::<HiddenKind, usize>::new();
    // CONV-001, MAP-515 (Q-158): `--ko-scroll-resurrection stock` writes no effect row for type-5 kind 4.
    let stock_scroll_resurrection = matches!(
        context.options.ko_scroll_resurrection,
        Some(crate::report::ScrollResurrection::Stock)
    );
    // CONV-001, MAP-537, KOP-300 (Q-197): `--ko-continuance stock` writes the moral-240 skills without their
    // `extend` row and the item without `use_consume`.
    let stock_continuance = matches!(
        context.options.ko_continuance,
        Some(crate::report::Continuance::Stock)
    );
    // FXR-105 (Q-2698): the archery aim, once the pinned engine declares its column.
    let aim_declared = projectile_aim_declared()?;
    for id in stock
        .into_iter()
        .flat_map(|table| table.rows.keys().copied())
        .chain(export.range((0, 0)..=(0, u32::MAX)).map(|(&(_, id), _)| id))
        .collect::<BTreeSet<_>>()
    {
        let familiar = (301000..=399999).contains(&id);
        if matches!(id, 110826 | 210826) {
            continue;
        }
        let client = stock.and_then(|table| table.rows.get(&id)).map(Vec::as_slice);
        if familiar && client.is_none() {
            continue;
        }
        let main = export.get(&(0, id)).copied();
        let origin = main.map_or_else(
            || MAIN.to_owned(),
            |(table, row)| format!("{}:{}", ko_formats::paths::slash(&table.file), row.line),
        );
        if main.is_none() || client.is_none() {
            warning(
                report,
                &origin,
                format!(
                    "MAP-481: {id} present only in {}",
                    if main.is_some() { "MAGIC" } else { MAIN }
                ),
            );
        }
        let c = |column| number(client, column).unwrap_or_default();
        let mut merged = |field, column| {
            let a = number(client, column);
            let b = main.and_then(|row| export_number(row, field));
            if let (Some(a), Some(b)) = (a, b)
                && a != b
            {
                warning(
                    report,
                    &origin,
                    format!("MAP-481: skill {id} {field}: client {a}, export {b}"),
                );
            }
            b.or(a).unwrap_or_default()
        };
        let moral = merged("Moral", 15);
        let class_page = merged("Skill", 17);
        let required = merged("SkillLevel", 16);
        let mp = merged("Msp", 18);
        let hp = merged("HP", 19);
        let item = merged("UseItem", 21);
        let first = merged("Type1", 27);
        let second = merged("Type2", 28);
        let detail = |kind| Detail {
            client: match kind {
                1 => sources.table("skill_magic_1"),
                2 => sources.table("skill_magic_2"),
                3 => sources.table("skill_magic_3"),
                4 => sources.table("skill_magic_4"),
                6 => sources.table("skill_magic_6"),
                7 => sources.table("skill_magic_7"),
                9 => sources.table("skill_magic_9"),
                _ => None,
            }
            .and_then(|table| table.rows.get(&id))
            .map(Vec::as_slice),
            export: export.get(&(kind, id)).copied(),
        };
        let mut row = Table::new();
        put(&mut row, "id", id);
        let localized = |column: usize| {
            client
                .and_then(|cells| cells.get(column - 1))
                .and_then(Cell::string_bytes)
                .filter(|bytes| !bytes.is_empty())
                .map(|bytes| ko_formats::text::decode_cp949_lossy(bytes).into_owned())
        };
        let name = if client.is_some() {
            localized(3)
        } else {
            main.and_then(|(table, row)| match table.cell(row, "EnName")? {
                server_export::Cell::Text(name) if !name.is_empty() => Some(name.clone()),
                _ => None,
            })
        };
        if let Some(name) = name {
            let key = format!("ko.skill.{id}");
            text.insert(key.clone(), name);
            put(&mut row, "name", key);
        }
        if let Some(description) = localized(4) {
            let key = format!("ko.skill_desc.{id}");
            text.insert(key.clone(), description);
            put(&mut row, "description", key);
        }
        if client.is_some() && !matches!(c(6), 379090000 | 379093000 | 381001000) {
            let file = icon_asset(c(33));
            if package.asset(&file.parse()?).is_some() {
                put(&mut row, "icon", file);
            } else {
                warning(report, MAIN, format!("MAP-219: skill {id} has no {file}"));
            }
        }
        let class = u32::try_from(class_page / 10).unwrap_or_default();
        let p = class_page % 10;
        let (classes, page, mut required) = match (catalog::family(class), class, p) {
            (Some((nation, index)), _, 0) => (catalog::classes(nation, index).to_vec(), 0, required),
            (Some(_), _, 5..=8) => (vec![class], p, required),
            (Some(_), _, 9) => (vec![class], 0, 0),
            (_, 0, _) => (vec![], 0, required),
            (_, 100 | 190, _) => ((101..=112).collect(), 0, required),
            (_, 200 | 290, _) => ((201..=212).collect(), 0, required),
            _ => (vec![], 0, required),
        };
        let forms_for_looks = |looks: &[i64]| -> Vec<i64> {
            sources
                .table("skill_magic_6")
                .into_iter()
                .flat_map(|table| &table.rows)
                .filter(|(id, cells)| {
                    form_keys.contains(&i64::from(**id))
                        && looks.contains(&number(Some(cells), 5).unwrap_or_default())
                })
                .map(|(&id, _)| i64::from(id))
                .collect()
        };
        let mut forms = Vec::new();
        if c(16) > 100 && first != 6 && second != 6 {
            required = 0;
            forms = forms_for_looks(&[c(16)]);
        }
        if p == 9 {
            forms = forms_for_looks(&[31501, 31502, 31503, 31504, 31505, 31506, 31507]);
            if forms.is_empty() {
                let kind = if main.is_some() {
                    HiddenKind::Commander
                } else {
                    HiddenKind::ClientOnlyCommander
                };
                *hidden_kinds.entry(kind).or_default() += 1;
            }
        }
        if id >= 300101 && first != 6 && second != 6 {
            forms = sources
                .table("skill_magic_6")
                .into_iter()
                .flat_map(|table| &table.rows)
                .filter(|(id, cells)| {
                    form_keys.contains(&i64::from(**id)) && number(Some(cells), 23) == Some(0)
                })
                .map(|(&id, _)| i64::from(id))
                .collect();
            // MAP-488 (Q-1023): castable untransformed as well as in those forms (SKS-031 step 7).
            put(&mut row, "no_form", true);
        }
        if (111..=149).contains(&c(6)) {
            // A siege-machine skill needs its machine, even at 300101 and above.
            row.remove("no_form");
            forms = if c(6) % 10 == 1 {
                vec![]
            } else {
                forms_for_looks(match c(6) / 10 {
                    11 => &[30010],
                    12 => &[30040],
                    13 => &[30060, 30061],
                    _ => &[30050],
                })
            };
            put(&mut row, "zones", list(machine_zones(id).iter().copied()));
        }
        if first == 2 {
            put(&mut row, "no_form", true);
            forms = forms_for_looks(&[2600, 1631]);
        }
        let hidden_class = (class != 0 && classes.is_empty()) || matches!(moral, 33 | 34);
        if hidden_class {
            match HiddenKind::of(id, class, moral) {
                Some(kind) => *hidden_kinds.entry(kind).or_default() += 1,
                None => warning(
                    report,
                    &origin,
                    format!("MAP-483: skill {id} has unsupported class/page or pet moral"),
                ),
            }
        }
        let mut tree = i64::from(id / 1000) * 10
            + match p {
                5..=8 => p - 4,
                _ => 0,
            };
        let form_tree = match (id / 10000, first, second) {
            (12 | 22, 3, _) => Some(9001),
            (12 | 22, 6, _) => Some(9002),
            (_, a, b) if id >= 300101 && a != 6 && b != 6 => Some(9003),
            _ => None,
        };
        if let Some(form_tree) = form_tree.filter(|id| tree_keys.contains(id)) {
            tree = form_tree;
        }
        let has_tree = !hidden_class && (id < 490000 || tree >= 9001) && tree_keys.contains(&tree);
        if catalog::family(id / 1000).is_some() && id / 1000 != class {
            warning(
                report,
                &origin,
                format!("MAP-484: skill {id} tree owner differs from class {class}"),
            );
        }
        if has_tree && !familiar {
            put(&mut row, "tree", tree);
            let rank = order.entry(tree).or_insert(0);
            put(&mut row, "order", *rank);
            *rank += 1;
        }
        put(&mut row, "classes", list(classes));
        put(&mut row, "page", page);
        put(&mut row, "required", required.clamp(0, 65535));
        let no_commander = p == 9 && forms.is_empty();
        put(&mut row, "forms", list(forms));
        if c(30) != 0 {
            put(&mut row, "quest", c(30));
        }
        let is_continuance = c(15) == 240 || moral == 240;
        // MAP-515: a first type 5 of kind 4 is aimed at and affects the caster, overriding MAP-485, in both modes.
        let scroll_resurrection = first == 5 && detail(5).number("Type", 0, 0) == 4;
        let (aim, affects) = if is_continuance {
            moral_target(240)
        } else if scroll_resurrection {
            ("self", "self")
        } else {
            moral_target(moral)
        };
        put(&mut row, "aim", aim);
        put(&mut row, "affects", affects);
        let archery = detail(2);
        let client_or_export = |column, field| {
            number(client, column)
                .or_else(|| main.and_then(|row| export_number(row, field)))
                .unwrap_or_default()
        };
        let range = client_or_export(29, "Range");
        match range {
            10000 => put(&mut row, "range_mode", "unlimited"),
            0 => {
                put(&mut row, "range_mode", "reach");
                if first == 2 {
                    put(
                        &mut row,
                        "range_scale",
                        archery.number("AddRange", 5, 100) as f64 / 100.0,
                    );
                }
            }
            _ => put(&mut row, "range", range as f64),
        }
        put(
            &mut row,
            "cast_time",
            client_or_export(22, "CastTime") as f64 / 10.0,
        );
        put(
            &mut row,
            "cooldown",
            client_or_export(23, "ReCastTime") as f64 / 10.0,
        );
        if matches!(id, 490112..=490118) {
            put(&mut row, "cooldown_group", 1);
        }
        if c(5) == -1 {
            put(&mut row, "cast_slot", "background");
            put(&mut row, "cancel_on_move", false);
        }
        put(&mut row, "cast_keep", c(26).clamp(0, 100));
        put(&mut row, "mp_cost", mp);
        if hp < 10000 {
            put(&mut row, "hp_cost", hp);
        }
        let arrows = archery.number("NeedArrow", 6, 0);
        if item != 0 && item != 379006000 {
            match first {
                _ if c(28) == 1 => put(&mut row, "require_item", item),
                2 if arrows != 0 => {
                    put(&mut row, "item", item);
                    put(&mut row, "item_count", arrows);
                }
                2 => {}
                3..=5 => put(&mut row, "item", item),
                _ => put(&mut row, "require_item", item),
            }
        }
        if (1..=4).contains(&c(6)) && !row.contains_key("require_item") {
            put(&mut row, "require_item", 379058000 + 1000 * c(6));
        }
        let scrolls = detail(6).client(24);
        if (first == 6 || second == 6) && scrolls > 0 && !row.contains_key("item") {
            put(&mut row, "item", 379091000);
            put(&mut row, "item_count", scrolls);
        }
        if client.is_some() {
            match c(20) {
                0 => put(&mut row, "weapon_any", true),
                f @ (1..=8 | 10..=13) => put(
                    &mut row,
                    "weapon",
                    list(weapon_kinds.iter().copied().filter(|k| k / 10 == f)),
                ),
                21..=24 => warning(
                    report,
                    &origin,
                    format!("MAP-487: skill {id} armour-family requirement omitted"),
                ),
                _ => {}
            }
        }
        if first == 2 || matches!(c(20), 7 | 8 | 10) {
            put(&mut row, "weapon_hand", "left_first");
        }
        let projectiles = if matches!(id, 300200 | 300214..=300216) {
            5
        } else if first == 2 {
            match archery.client(6) {
                0 => 1,
                count => count,
            }
        } else {
            1
        };
        put(&mut row, "projectile_count", projectiles);
        if projectiles > 1 {
            put(&mut row, "projectile_spread", 0.2618);
        }
        let motion = if first == 2 {
            if archery.client(2) == 2 { "homing" } else { "point" }
        } else if c(6) == 113 {
            "arc"
        } else if matches!(c(20), 7 | 8) || arrows > 0 || STRAIGHT_PROJECTILES.contains(&id) {
            "point"
        } else {
            "homing"
        };
        put(&mut row, "projectile_motion", motion);
        if aim_declared && let Some(aim) = projectile_aim(first, second, motion) {
            put(&mut row, PROJECTILE_AIM, aim);
        }
        if c(12) != 0
            && let Some(fx) = fx
            && let Some(bundle) = fx
                .rows
                .iter()
                .find(|row| i64::from(row.id) == c(12))
                .and_then(|row| row.bundle_reference())
            && let Some(bundle) =
                context.reference::<ko_formats::effects::FxBundle>(&crate::index::fold(bundle))
        {
            put(&mut row, "flight_speed", f64::from(bundle.speed));
        }
        if client.is_some() {
            let joint = if c(9) == -1 { -1 } else { c(9) % 1000 };
            let mut joints = vec![joint];
            if c(9) / 1000 != 0 {
                joints.push((c(9) / 1000).abs());
            }
            put(&mut row, "cast_joints", list(joints));
            put(&mut row, "projectile_joint", joint);
            put(&mut row, "release_joint", c(11));
            if c(14) == 255 {
                put(&mut row, "target_ground", true);
                put(&mut row, "shakes", true);
            } else {
                put(&mut row, "target_joint", c(14));
            }
        }
        let mut missing_effect = false;
        // MAP-164 (Q-1105): an instant main cast (column 5 >= 0, column 22 = 0) plays no caster effect.
        let instant_main = client.is_some() && c(5) >= 0 && c(22) == 0;
        for (key, column) in [
            ("cast_effect", 8),
            ("release_effect", 10),
            ("projectile_effect", 12),
            ("target_effect", 13),
        ] {
            if key == "cast_effect" && instant_main {
                continue;
            }
            if c(column) != 0 {
                if effect_keys.contains(&c(column)) {
                    put(&mut row, key, c(column));
                } else if report.full_client {
                    missing_effect = true;
                    warning(
                        report,
                        &origin,
                        format!("MAP-482: skill {id} missing {key} {}", c(column)),
                    );
                }
            }
        }
        let melee = detail(1);
        let animation = if matches!(id, 108575 | 208575) {
            Some((117, None))
        } else if first == 1 && c(22) == 0 && melee.client.is_some() {
            Some((melee.client(10), Some(melee.client(11))))
        } else if client.is_some() && c(5) >= 0 && c(22) > 0 {
            // MAP-489 (Q-1105): an instant cast that is not melee starts no animation.
            Some((c(5), None))
        } else {
            None
        };
        let mut action_binding = None;
        if let Some((clip, two_hand)) = animation {
            let action = if let Some(two_hand) = two_hand {
                format!("ko_melee_{clip}_{two_hand}")
            } else {
                format!("ko_clip_{clip}")
            };
            put(&mut row, "cast_action", action.clone());
            action_binding = Some((action, clip, two_hand, first == 2));
        }
        let mut flags = Vec::new();
        if !has_tree || id >= 490000 || client.is_none() || no_commander {
            flags.push("hidden");
        }
        if number(client, 27).unwrap_or(first) == 0 && !matches!(id, 130013 | 130014) {
            flags.push("fixed");
        }
        if scroll_resurrection {
            flags.push("usable_dead");
        }
        if (if client.is_some() { c(15) } else { moral }) != 7 {
            flags.push("no_battle_music");
        }
        if id <= 500000
            && (first == 4
                || second == 4
                || matches!(number(client, 15).unwrap_or(moral), 1..=4 | 6 | 11 | 14 | 31))
        {
            flags.push("extendable");
        }
        // MAP-482 (Q-1214): the target of a first type 1 is shown struck at the caster's hit event.
        if first == 1 {
            flags.push("melee_strike");
        }
        // MAP-482 (Q-1262): the stock client's lock: while such a skill waits or cools down, no background skill.
        if c(5) == -1 && c(15) == 1 && first == 3 {
            flags.push("locks_background");
        }
        // MAP-482, MAP-525 (SKS-035, Q-1605): the stock client rolled the interruption on arrow and lightning skill
        // hits: a first or second type 2, or a first or second type 3 whose type-3 row has attribute 3.
        if first == 2
            || second == 2
            || ((first == 3 || second == 3) && detail(3).number("Attribute", 7, 0) == 3)
        {
            flags.push("interrupts_casts");
        }
        put(&mut row, "flags", list(flags));

        if familiar {
            familiar_skill(&mut row, id, c);
            action_binding = None;
        }
        if matches!(id, 500117 | 500118) {
            familiar_summon_skill(&mut row, item);
        }

        let mut mapped = Vec::new();
        let mut zero_buff_source = None;
        if is_continuance {
            if !stock_continuance {
                mapped.push((effects::extend(), origin.clone()));
            }
        } else {
            for kind in [first, second] {
                if kind == 0 {
                    continue;
                }
                let detail = detail(kind);
                if detail.client.is_none() && detail.export.is_none() {
                    warning(
                        report,
                        &origin,
                        format!("MAP-507: skill {id} missing type-{kind} detail"),
                    );
                    continue;
                }
                let fields: &[(&str, usize)] = match kind {
                    3 => &[
                        ("Radius", 2),
                        ("DirectType", 3),
                        ("FirstDamage", 4),
                        ("TimeDamage", 5),
                        ("Duration", 6),
                        ("Attribute", 7),
                    ],
                    4 => &[
                        ("BuffType", 2),
                        ("Radius", 3),
                        ("Duration", 4),
                        ("AttackSpeed", 5),
                        ("Speed", 6),
                        ("AC", 7),
                        ("Attack", 9),
                        ("MaxHP", 11),
                        ("Str", 15),
                        ("Sta", 16),
                        ("Dex", 17),
                        ("Intel", 18),
                        ("Cha", 19),
                        ("FireR", 20),
                        ("ColdR", 21),
                        ("LightningR", 22),
                        ("MagicR", 23),
                        ("DiseaseR", 24),
                        ("PoisonR", 25),
                    ],
                    _ => &[],
                };
                if detail.export.is_some() && detail.client.is_some() {
                    for &(field, column) in fields {
                        let client = detail.client(column);
                        let export = detail.number(field, column, 0);
                        if client != export {
                            warning(
                                report,
                                &origin,
                                format!(
                                    "MAP-507: skill {id} type {kind} {field}: client {client}, export {export}"
                                ),
                            );
                        }
                    }
                }
                let file = detail.export.map_or_else(
                    || format!("data/skill_magic_{kind}.tbl"),
                    |(table, row)| format!("{}:{}", ko_formats::paths::slash(&table.file), row.line),
                );
                let effects = if kind == 9 {
                    companion_effect(id, &detail, server.is_some_and(|data| data.familiars_enabled))
                        .map_or_else(|| effects::convert(id, kind, &detail, moral), |row| vec![row])
                } else if matches!(id, 301000 | 301007 | 301008)
                    || kind == 5 && stock_scroll_resurrection && detail.number("Type", 0, 0) == 4
                {
                    Vec::new()
                } else {
                    effects::convert(id, kind, &detail, moral)
                };
                if kind == 4 && effects.is_empty() {
                    zero_buff_source = Some(file);
                } else {
                    mapped.extend(effects.into_iter().map(|row| (row, file.clone())));
                }
            }
        }
        if let Some(file) = zero_buff_source {
            report.deviations.push(Deviation {
                requirement: "MAP-493/MAP-499".into(),
                reason: "buff type 0: no effect (Q-830)".into(),
                files: BTreeSet::from([format!("{file} (skill {id})")]),
            });
        }
        if matches!(id, 108780 | 208780) {
            warning(
                report,
                &origin,
                format!("MAP-492: skill {id} affects everyone under moral 12"),
            );
        }
        let mut kept = Vec::new();
        // CONV-070 (Q-2318): a later client's area-aimed skill whose status effect has radius 0, with no server
        // radius for it, loses that effect and can't be used.
        let server_radius = export
            .get(&(4, id))
            .and_then(|row| export_number(*row, "Radius"))
            .is_some();
        let mut no_radius = false;
        for (mut effect, file) in mapped {
            put(&mut effect, "skill", id);
            put(&mut effect, "order", i64::try_from(kept.len())?);
            if matches!(id, 300138 | 300434 | 300341 | 301012..=301019)
                && effect.get("radius").and_then(Value::as_float) == Some(48.0)
            {
                warning(
                    report,
                    &file,
                    format!("MAP-492: skill {id} uses a 48 m area for the stock whole-region effect"),
                );
            }
            if let Some(reason) = effect_refusal(&effect, &form_keys) {
                warning(
                    report,
                    &file,
                    format!("SKS-010: skill {id} effect omitted: {reason}"),
                );
            } else if context.index.version() != crate::version::ClientVersion::Ko1534
                && untargeted(&row, &effect)
            {
                // CONV-062 (Q-1836): the skill keeps its rules and loses the effect the client gives no target.
                warning(
                    report,
                    &file,
                    format!(
                        "SKS-010: skill {id} effect omitted: the {} data gives its area effect no radius, so it \
                         reaches no target (CONV-062)",
                        context.index.version()
                    ),
                );
                if let Some(versions) = report.versions.as_mut() {
                    versions.effects_dropped.insert(format!("{id} {}", kept.len()));
                }
            } else if later
                && !server_radius
                && effect.get("kind").and_then(Value::as_str) == Some("status")
                && untargeted(&row, &effect)
            {
                warning(
                    report,
                    &file,
                    format!(
                        "CONV-070 (Q-2318): skill {id} effect omitted: its area status effect has radius 0 and no \
                         server radius, so it reaches no target; the skill can't be used"
                    ),
                );
                no_radius = true;
            } else if accepted(&effect_schema, "skill_effects", &effect, report, &file, id)? {
                kept.push(effect);
            }
        }
        if let Some(radius) = kept
            .iter()
            .filter_map(|effect| effect.get("radius")?.as_float())
            .find(|radius| *radius > 0.0)
        {
            put(&mut row, "aim_radius", radius);
        }
        if row
            .get("cast_action")
            .and_then(Value::as_str)
            .is_some_and(|action| !cs_formats::table::ids::is_valid_symbol(action))
            || action_binding.as_ref().is_some_and(|(_, clip, two_hand, _)| {
                u16::try_from(*clip).is_err() || two_hand.is_some_and(|clip| u16::try_from(clip).is_err())
            })
        {
            warning(
                report,
                &origin,
                format!("SKS-010: skill {id} omitted: invalid cast action or clip index"),
            );
            continue;
        }
        if skills.len() == 65_536 {
            warning(
                report,
                &origin,
                format!("SKS-010: skill {id} omitted: skills may contain at most 65536 rows"),
            );
            continue;
        }
        if !missing_effect && accepted(skill_schema, "skills", &row, report, &origin, id)? {
            // MAP-508: the stock variant keeps the skills known, for the 810022000 report below.
            if is_continuance && stock_continuance
                || kept
                    .iter()
                    .any(|effect| effect["kind"].as_str() == Some("extend"))
            {
                continuance.insert(i64::from(id));
            }
            status_keys.extend(kept.iter().filter_map(|row| row.get("status")?.as_integer()));
            bindings.extend(action_binding);
            if later {
                let buff = (first == 4 || second == 4).then(|| {
                    let detail = detail(4);
                    (detail.client, detail.export)
                });
                let mut unknown = later_unknown_values(client, main, buff);
                if no_radius {
                    unknown.push(("radius", 0));
                }
                if !unknown.is_empty() {
                    unusable.insert(id, unknown);
                }
            }
            skills.push(row);
            effect_rows.extend(kept);
        }
    }

    for (kind, count) in hidden_kinds {
        warning(report, MAIN, kind.line(count));
    }
    report_unusable(&unusable, report);
    if later {
        crate::raw_table::write_later_unusable(package, &unusable)?;
    }
    let statuses: Vec<Table> = status_keys.into_iter().filter_map(catalog::status).collect();
    report_idle_on_monsters(&effect_rows, &statuses, report);
    for (name, rows) in [
        ("skills", skills),
        ("skill_effects", effect_rows),
        ("statuses", statuses),
        ("skill_trees", trees),
        ("skill_pages", catalog::pages()),
        ("class_changes", catalog::changes()),
    ] {
        if engine.get(name).is_some() {
            emit(package, name, rows)?;
        }
    }
    package.add(vec![crate::raw_table::extended_schema(
        "skill_effects",
        effect_base,
        extra,
    )?])?;
    if package.asset(&"tables/classes.toml".parse()?).is_none() {
        emit(package, "classes", catalog::class_rows())?;
    }
    let converted_looks: BTreeSet<_> = package_rows(package, "looks")?
        .iter()
        .filter_map(|row| row.get("id")?.as_integer())
        .collect();
    let form_overrides = sources
        .table("skill_magic_6")
        .into_iter()
        .flat_map(|table| &table.rows)
        .filter(|(id, _)| form_keys.contains(&i64::from(**id)))
        .filter(|(_, cells)| number(Some(cells), 23) != Some(3))
        .filter_map(|(_, cells)| number(Some(cells), 5))
        .filter(|look| {
            converted_looks.contains(look) && !matches!(look, 30010 | 30040 | 30050 | 30060 | 30061)
        })
        .collect::<BTreeSet<_>>();
    let form_looks = sources
        .table("skill_magic_6")
        .into_iter()
        .flat_map(|table| &table.rows)
        .filter(|(id, _)| form_keys.contains(&i64::from(**id)))
        .filter_map(|(_, cells)| number(Some(cells), 5))
        .filter(|look| converted_looks.contains(look))
        .collect::<BTreeSet<_>>();
    check_clips(sources, &bindings, report, package)?;
    write_cast_strike(
        sources,
        &bindings,
        &form_looks,
        !form_overrides.is_empty(),
        package,
    )?;
    check_windows(context, report)?;
    // ENT-053 resolves `entities.form_sit_effect` in the effects table.
    let form_sit_effect = package_rows(package, "effects")?
        .iter()
        .any(|row| row.get("id").and_then(Value::as_integer) == Some(FORM_SIT_EFFECT));
    if !form_sit_effect && report.full_client {
        warning(
            report,
            MAIN,
            format!("MAP-353: effect {FORM_SIT_EFFECT} is absent; entities.form_sit_effect is not written"),
        );
    }
    write_bindings(bindings, &form_overrides, form_sit_effect, package)?;
    // MAP-508: the continuance items' `use_consume` is written with the items themselves (`kinds/items.rs`), which
    // are compiled before the skills; 810022000 has no client row and is reported here.
    if continuance.contains(&500107)
        && crate::server::item_table(package, "items")?
            .is_none_or(|items| items.get(810_022_000_u32).is_none())
    {
        warning(
            report,
            "data/item_org_us.tbl",
            "MAP-508: continuance item 810022000 has no converted client row",
        );
    }
    text.insert("ko.extra.frozen".into(), "You are frozen.".into());
    text.insert("ko.extra.petrified".into(), "You are petrified.".into());
    Ok(())
}

// MAP-747 and the KOP-266 melee cooldown.
fn familiar_skill(row: &mut Table, id: u32, c: impl Fn(usize) -> i64) {
    for key in [
        "forms",
        "classes",
        "weapon",
        "weapon_any",
        "require_item",
        "item",
        "item_count",
        "cast_action",
    ] {
        row.remove(key);
    }
    put(row, "caster", "familiar");
    put(row, "page", 0);
    put(row, "required", c(16).clamp(0, 65535));
    put(row, "mp_cost", c(18).max(0));
    put(row, "familiar_auto", c(31) != 0);
    put(
        row,
        "familiar_kinds",
        list(
            std::iter::once(c(17))
                .filter(|value| !matches!(value, 0 | 1000))
                .map(|value| value / 10),
        ),
    );
    if c(21) != 0 {
        put(row, "item", c(21));
    }
    let (aim, affects) = if c(15) == 33 {
        ("target", "owner")
    } else {
        moral_target(c(15))
    };
    put(row, "aim", aim);
    put(row, "affects", affects);
    let flags = if matches!(id, 301000 | 301007 | 301008) {
        vec!["hidden"]
    } else {
        vec![]
    };
    put(row, "flags", list(flags));
    // KOP-266 (Q-1263): each familiar skill keeps its own main column 23 cooldown (MAP-480) and no group; the stock
    // 1.3 s global cooldown after an instant melee skill is never read, so it is not converted.
}

fn familiar_summon_skill(row: &mut Table, item: i64) {
    row.remove("require_item");
    if item != 0 {
        put(row, "item", item);
    }
    put(row, "cooldown", 3.0);
}

/// CONV-062 (Q-1836): a status-modifier effect of a skill aimed at the ground or around the caster that has no
/// area (radius 0) reaches no target: such a skill picks none, and the effect covers no area (TST-041).
fn untargeted(skill: &Table, effect: &Table) -> bool {
    matches!(
        skill.get("aim").and_then(Value::as_str),
        Some("ground" | "around_self")
    ) && effect
        .get("mods")
        .and_then(Value::as_array)
        .is_some_and(|mods| !mods.is_empty())
        && effect
            .get("radius")
            .and_then(Value::as_float)
            .is_none_or(|radius| radius <= 0.0)
}

fn effect_refusal(effect: &Table, form_keys: &BTreeSet<i64>) -> Option<String> {
    let kind = effect.get("kind").and_then(Value::as_str);
    let periodic = kind == Some("over_time")
        && effect
            .get("total")
            .and_then(Value::as_integer)
            .is_some_and(|total| total != 0);
    if effect
        .get("duration")
        .and_then(Value::as_float)
        .is_some_and(|duration| !(duration == -1.0 && !periodic || (0.0..=604800.0).contains(&duration)))
    {
        return Some("invalid duration".into());
    }
    let required: &[&str] = match kind {
        Some("status") => &["status"],
        Some("over_time") if periodic => &["status"],
        Some("transform") => &["form", "status"],
        Some("script") => &["rule"],
        _ => &[],
    };
    if let Some(required) = required.iter().find(|&&column| !effect.contains_key(column)) {
        return Some(format!("missing required {required}"));
    }
    if let Some(form) = effect.get("form").and_then(Value::as_integer)
        && !form_keys.contains(&form)
    {
        return Some(format!("missing form {form}"));
    }
    if let Some(status) = effect.get("status").and_then(Value::as_integer)
        && catalog::status(status).is_none()
    {
        return Some(format!("missing status {status}"));
    }
    if let Some(rule) = effect.get("rule").and_then(Value::as_str)
        && !cs_profile::is_valid_rule_name(rule)
    {
        return Some(format!("invalid rule {rule}"));
    }
    None
}

fn moral_target(moral: i64) -> (&'static str, &'static str) {
    match moral {
        2 => ("friend_or_self", "friends"),
        3 => ("target", "friends_other"),
        4 => ("party_pick", "party"),
        5 => ("target", "npcs"),
        6 => ("around_self", "party"),
        7 => ("target", "enemies"),
        8 => ("target", "everyone"),
        10 => ("ground", "enemies"),
        11 => ("ground", "friends"),
        12 | 16 => ("ground", "everyone"),
        13 => ("around_self", "enemies"),
        14 => ("target_or_self", "clan"),
        15 => ("around_self", "clan"),
        25 => ("target", "dead_friends"),
        240 => ("own_status", "self"),
        _ => ("self", "self"),
    }
}

type CastBinding = (String, i64, Option<i64>, bool);

fn check_windows(context: &ConversionContext<'_>, report: &mut Report) -> FormatResult<()> {
    use ko_formats::{
        tables::uis::UiTable,
        ui::{Control, Layout},
    };
    let Some(table) = context.reference::<UiTable>(crate::layout::UI_TABLE) else {
        return Ok(());
    };
    let settings: Table = toml::from_str(super::rules::SKILL_VALUES_SOURCE)?;
    let skills = &settings["skills"];
    let ids = skills["window"]["ids"].as_table().expect("skill control IDs");
    let class_ids = skills["class_window"]["ids"]
        .as_table()
        .expect("class control IDs");
    // CONV-062: a window of another client version that lacks a control has that feature absent: a warning.
    let other_version = context.index.version() != crate::version::ClientVersion::Ko1534;
    let mut check = |file: &str, requirement: &str, id: &str, found: bool| {
        if found {
            return;
        }
        let file = crate::index::fold(file);
        let reason = format!("MAP-507: {requirement} control {id} does not resolve");
        if other_version {
            report.warnings.insert(crate::report::Warning {
                file,
                class: crate::report::WarningClass::Absent,
                reason: format!("{reason} in the {} window (CONV-062)", context.index.version()),
            });
        } else {
            report.errors.insert(FileError {
                file,
                stage: ErrorStage::Validate,
                reason,
            });
        }
    };
    for row in table.rows.iter().filter(|row| matches!(row.nation, 1 | 2)) {
        let layout = |column| {
            let path = row.path(column)?;
            let layout = context.reference::<Option<Layout>>(path)?.as_ref()?;
            Some((path, &layout.root))
        };
        if let Some((path, root)) = layout(17) {
            for (key, value) in ids {
                if key
                    .strip_prefix("tab_")
                    .and_then(|value| value.parse::<u8>().ok())
                    .is_some_and(|tab| {
                        row.nation == 1 && (13..=24).contains(&tab)
                            || row.nation == 2 && (1..=12).contains(&tab)
                    })
                {
                    continue;
                }
                let id = value.as_str().expect("skill control ID");
                let slot = key.starts_with("slot_") && !key.starts_with("slot_name_");
                check(
                    path,
                    "MAP-501",
                    id,
                    root.preorder().any(|node| {
                        node.id == id && (!slot || matches!(node.control, Control::HotArea { kind: 7 }))
                    }),
                );
            }
        }
        if let Some((path, root)) = layout(18)
            && context.index.version() == crate::version::ClientVersion::Ko1298
        {
            // CONV-062: the 1.298 bar's own controls, mapped onto the 1534 bindings; the unmapped ones warn.
            use crate::version::{KO1298_HOTKEY_NAMES, KO1298_HOTKEY_SLOTS, KO1298_HOTKEY_UNMAPPED};
            let has = |id: &str, kind: fn(&Control) -> bool| {
                root.preorder().any(|node| node.id == id && kind(&node.control))
            };
            for id in ["btn_up", "btn_down"] {
                check(
                    path,
                    "MAP-502",
                    id,
                    has(id, |control| matches!(control, Control::Button { .. })),
                );
            }
            for id in KO1298_HOTKEY_SLOTS {
                check(
                    path,
                    "MAP-502",
                    id,
                    has(id, |control| matches!(control, Control::HotArea { .. })),
                );
            }
            for id in KO1298_HOTKEY_SLOTS.iter().chain(&KO1298_HOTKEY_NAMES) {
                check(
                    path,
                    "MAP-502",
                    id,
                    has(id, |control| matches!(control, Control::Text { .. })),
                );
            }
            for id in KO1298_HOTKEY_UNMAPPED {
                check(path, "MAP-502", id, false);
            }
        } else if let Some((path, root)) = layout(18) {
            for id in ["btn_change", "btn_up", "btn_down"] {
                check(
                    path,
                    "MAP-502",
                    id,
                    root.preorder()
                        .any(|node| node.id == id && matches!(node.control, Control::Button { .. })),
                );
            }
            for (group, slot_start, text_start, count_start, page) in [
                ("Hotkey_Vertical", 0, 10, 0, "strpage0"),
                ("HotKey_Horizontal", 10, 30, 20, "strpage1"),
            ] {
                let node = root.preorder().find(|node| node.id == group);
                check(path, "MAP-502", group, node.is_some());
                let Some(node) = node else { continue };
                for i in 0..8 {
                    let area = (slot_start + i).to_string();
                    let icon = format!("img{}", slot_start + i);
                    check(
                        path,
                        "MAP-502",
                        &area,
                        node.preorder().any(|child| {
                            child.id == area && matches!(child.control, Control::HotArea { .. })
                        }),
                    );
                    check(
                        path,
                        "MAP-502",
                        &icon,
                        node.preorder()
                            .any(|child| child.id == icon && matches!(child.control, Control::Image { .. })),
                    );
                    for id in [(text_start + i).to_string(), (count_start + i).to_string()] {
                        check(
                            path,
                            "MAP-502",
                            &id,
                            node.preorder()
                                .any(|child| child.id == id && matches!(child.control, Control::Text { .. })),
                        );
                    }
                }
                check(
                    path,
                    "MAP-502",
                    page,
                    node.preorder()
                        .any(|child| child.id == page && matches!(child.control, Control::Text { .. })),
                );
            }
        }
        if let Some((path, root)) = layout(39) {
            for id in class_ids.values().filter_map(Value::as_str) {
                check(path, "MAP-503", id, root.preorder().any(|node| node.id == id));
            }
        }
    }
    Ok(())
}

/// MAP-358: the numeric checks on the converted clip tables, reported per character clip file (checks 1 to 4, 6
/// and 7) or looks row (check 5). Check 7 covers the MAP-489 cast bindings of the player looks.
fn check_clips(
    sources: &Sources,
    bindings: &BTreeSet<CastBinding>,
    report: &mut Report,
    package: &Package,
) -> FormatResult<()> {
    use cs_formats::character::{clips, clips::EventKind, descriptor};
    let Some(players) = sources.table("upc_defaultlooks") else {
        return Ok(());
    };
    let mut rows = stock_bindings();
    rows.extend(npc_cast_bindings());
    let effects: BTreeSet<_> = package_rows(package, "effects")?
        .iter()
        .filter_map(|row| row.get("id")?.as_integer())
        .collect();
    let mut looks = package_rows(package, "looks")?;
    looks.sort_by_key(|look| look.get("id").and_then(Value::as_integer));
    let join = |items: &[String]| items.join(", ");
    let mut seen = BTreeSet::new();
    let mut sampled = [0_usize; 2];
    for look in looks {
        let Some(id) = look.get("id").and_then(Value::as_integer) else {
            continue;
        };
        let player = u32::try_from(id)
            .ok()
            .is_some_and(|id| players.rows.contains_key(&id));
        // Check 5: the looks row's death effect exists. `entities.actions` rows (ENT-057) name no effect.
        if let Some(effect) = look.get("death_effect").and_then(Value::as_integer)
            && !effects.contains(&effect)
        {
            warning(
                report,
                "tables/looks.toml",
                format!("MAP-358 check 5: looks row {id} death_effect {effect} is not in the effects table"),
            );
        }
        let Some(character) = look.get("character").and_then(Value::as_str) else {
            continue;
        };
        let Some(asset) = package.asset(&character.parse()?) else {
            continue;
        };
        let character = descriptor::parse(&asset.bytes)?;
        let Some(asset) = package.asset(&character.clips.parse()?) else {
            continue;
        };
        let clips = clips::parse(&asset.bytes)?;
        let file = character.clips.as_str();
        let kind = if player { "player" } else { "npc" };
        let clip = |index: i64| usize::try_from(index).ok().and_then(|index| clips.get(index));
        let has = |clip: &clips::Clip, kind: EventKind| clip.events.iter().any(|event| event.kind == kind);
        let bound: Vec<_> = rows
            .iter()
            .filter(|row| {
                row["kind"]
                    .as_array()
                    .is_some_and(|kinds| kinds.contains(&kind.into()))
            })
            .map(|row| {
                let clips: Vec<_> = row["clips"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_integer)
                    .collect();
                (row["action"].as_str().unwrap_or_default(), clips)
            })
            .collect();
        let slots_of = |actions: &[&str]| -> BTreeSet<i64> {
            bound
                .iter()
                .filter(|(action, _)| actions.contains(action))
                .flat_map(|(_, clips)| clips.iter().copied())
                .collect()
        };

        // Check 6: for the first 20 player looks and 50 NPC looks, the clip each binding row selects at variant 0
        // is the stock slot the row names (`clip_<index>`, MAP-063).
        let limit = if player { 20 } else { 50 };
        if sampled[usize::from(player)] < limit {
            sampled[usize::from(player)] += 1;
            let wrong: BTreeSet<_> = bound
                .iter()
                .filter_map(|(_, clips)| clips.first().copied())
                .filter_map(|index| Some((index, clip(index)?)))
                .filter(|(index, clip)| clip.name != format!("clip_{index}"))
                .map(|(index, clip)| format!("{index} ({})", clip.name))
                .collect();
            if !wrong.is_empty() {
                let wrong: Vec<_> = wrong.into_iter().collect();
                warning(
                    report,
                    file,
                    format!(
                        "MAP-358 check 6: {kind} binding clips that are not the stock slot (MAP-063): {}",
                        join(&wrong)
                    ),
                );
            }
        }
        if !seen.insert((character.clips.clone(), player)) {
            continue;
        }

        // Check 1: the slots MAP-352 binds (players 0-15 and 32-111) or the NPC slots 0-17.
        let slots: Vec<i64> = if player {
            (0..=15).chain(32..=111).collect()
        } else {
            (0..=17).collect()
        };
        let missing: Vec<_> = slots
            .into_iter()
            .filter(|&slot| clip(slot).is_none())
            .map(|slot| {
                let actions: BTreeSet<_> = bound
                    .iter()
                    .filter(|(_, clips)| clips.contains(&slot))
                    .map(|&(action, _)| action)
                    .collect();
                if actions.is_empty() {
                    format!("{slot} (no bound action)")
                } else {
                    format!("{slot} ({})", actions.into_iter().collect::<Vec<_>>().join(", "))
                }
            })
            .collect();
        if !missing.is_empty() {
            warning(
                report,
                file,
                format!(
                    "MAP-358 check 1: {kind} slots absent, with the actions left to the fallback (ENT-056): {}",
                    join(&missing)
                ),
            );
        }

        // Check 2 (Q-1554): every clip bound to `attack` or `attack_moving` (MAP-352, MAP-353), and players' 87,
        // 88, 96, 97, 14 and 15, has a hit-0 event frame inside the clip. NPC slot 5 is bound to neither.
        let mut attacks = slots_of(&["attack", "attack_moving"]);
        if player {
            attacks.extend([87, 88, 96, 97, 14, 15]);
        }
        let silent: Vec<_> = attacks
            .into_iter()
            .filter(|&slot| {
                clip(slot).is_some_and(|clip| {
                    !clip
                        .events
                        .iter()
                        .any(|event| event.kind == EventKind::Hit0 && clip.contains(event.frame))
                })
            })
            .map(|slot| slot.to_string())
            .collect();
        if !silent.is_empty() {
            warning(
                report,
                file,
                format!(
                    "MAP-358 check 2: {kind} attack clips without a hit-0 event inside the clip (they strike at \
                     arrival, ENT-061): {}",
                    join(&silent)
                ),
            );
        }

        // Check 3 (Q-1471): each bound death clip's duration, (end - start) / rate, against `entities.die_max`.
        let mut long = Vec::new();
        for slot in slots_of(&["die"]) {
            let Some(clip) = clip(slot) else { continue };
            let seconds = (f64::from(clip.end) - f64::from(clip.start)) / f64::from(clip.rate);
            if seconds.is_finite() {
                *report
                    .death_clip_seconds
                    .entry(seconds.max(0.0).floor() as u32)
                    .or_default() += 1;
            }
            if seconds > DIE_MAX {
                long.push(format!("{slot} ({seconds:.1} s)"));
            }
        }
        if !long.is_empty() {
            warning(
                report,
                file,
                format!(
                    "MAP-358 check 3: {kind} death clips above {DIE_MAX} s (entities.die_max would cut them): {}",
                    join(&long)
                ),
            );
        }

        // Check 4: walk, run and walk-back carry sound events 0 and 1; the idle clips (0 and, for players, the
        // idle A slots of MAP-352's groups) sound event 0.
        let mut quiet = Vec::new();
        let idles = std::iter::once(0).chain((0..=11).filter(|&g| player && g != 10).map(|g| 32 + 6 * g));
        for (slot, both) in (1..=3)
            .map(|slot| (slot, true))
            .chain(idles.map(|slot| (slot, false)))
        {
            let Some(clip) = clip(slot) else { continue };
            let lacking: Vec<_> = [(EventKind::Sound0, true), (EventKind::Sound1, both)]
                .into_iter()
                .filter(|&(event, wanted)| wanted && !has(clip, event))
                .map(|(event, _)| event.name())
                .collect();
            if !lacking.is_empty() {
                quiet.push(format!("{slot} ({})", lacking.join(", ")));
            }
        }
        if !quiet.is_empty() {
            warning(
                report,
                file,
                format!(
                    "MAP-358 check 4: {kind} clips without their sound events: {}",
                    join(&quiet)
                ),
            );
        }

        // Check 7: every clip the skill rows of MAP-489 bind exists in each player clip table with a hit-0 event.
        if !player {
            continue;
        }
        for (action, main, two_hand, archery) in bindings {
            for index in [Some(*main), *two_hand, archery.then_some(28)]
                .into_iter()
                .flatten()
            {
                let issue = match clip(index) {
                    None => "is absent",
                    Some(clip) if !has(clip, EventKind::Hit0) => "has no hit-0 event",
                    _ => continue,
                };
                warning(report, file, format!("MAP-489: {action} clip {index} {issue}"));
            }
        }
    }
    Ok(())
}

/// MAP-164 (Q-1251): skills whose stock flying effect flies straight (move kind 0) to a fixed point, 51e §5.6.
const STRAIGHT_PROJECTILES: [u32; 5] = [490043, 490077, 490083, 490099, 490100];

/// KOP-098's `fire_at` table (MAP-489, Q-1106).
pub(crate) const CAST_STRIKE: &str = "ko/cast_strike";

/// MAP-489 (Q-1106, Q-1261): `ko/cast_strike` rows (look, clip, fraction, span, blend) for each player looks row and
/// each form look, and each clip a `ko_clip_*` or `ko_melee_*` row binds (28, 4 and 117 included) that the look's clip
/// table has: the fraction of the clip at which the stock client fires the cast (1 without a hit-0 event), the
/// clip's length in seconds at its stored rate, the time the stock spell state lasts, and its blend time in seconds,
/// not below 0, by which the spell state lasts longer and the strike comes later (Q-2390).
fn write_cast_strike(
    sources: &Sources,
    bindings: &BTreeSet<CastBinding>,
    form_looks: &BTreeSet<i64>,
    form_rows: bool,
    package: &mut Package,
) -> FormatResult<()> {
    use cs_formats::{
        character::{clips, descriptor},
        table::FloatType,
    };
    let mut bound = BTreeSet::new();
    for (_, clip, two_hand, archery) in bindings {
        bound.insert(*clip);
        bound.extend(*two_hand);
        if *archery {
            bound.insert(28);
        }
    }
    if form_rows && !bound.is_empty() {
        bound.insert(4);
    }
    let players = sources.table("upc_defaultlooks");
    let mut rows = Vec::new();
    for look in package_rows(package, "looks")? {
        let Some(id) = look.get("id").and_then(Value::as_integer) else {
            continue;
        };
        let player = u32::try_from(id)
            .ok()
            .is_some_and(|id| players.is_some_and(|table| table.rows.contains_key(&id)));
        if !player && !form_looks.contains(&id) {
            continue;
        }
        let Some(asset) = look
            .get("character")
            .and_then(Value::as_str)
            .and_then(|character| character.parse().ok())
            .and_then(|character| package.asset(&character))
        else {
            continue;
        };
        let character = descriptor::parse(&asset.bytes)?;
        let Some(asset) = package.asset(&character.clips.parse()?) else {
            continue;
        };
        let table = clips::parse(&asset.bytes)?;
        for &index in &bound {
            let Some(clip) = usize::try_from(index).ok().and_then(|index| table.get(index)) else {
                continue;
            };
            let hit = clip
                .events
                .iter()
                .find(|event| event.kind == clips::EventKind::Hit0);
            let (start, end) = (f64::from(clip.start), f64::from(clip.end));
            let fraction = match hit {
                Some(hit) if end > start => ((f64::from(hit.frame) - start) / (end - start)).clamp(0.0, 1.0),
                _ => 1.0,
            };
            // A clip that never advances (rate 0) or runs backwards has no span.
            let span = if clip.rate > 0.0 && end > start {
                (end - start) / f64::from(clip.rate)
            } else {
                0.0
            };
            let blend = if clip.blend_time.is_finite() {
                f64::from(clip.blend_time.max(0.0))
            } else {
                0.0
            };
            rows.push(Table::from_iter([
                ("look".into(), id.into()),
                ("clip".into(), index.into()),
                ("fraction".into(), fraction.into()),
                ("span".into(), span.into()),
                ("blend".into(), blend.into()),
            ]));
        }
    }
    let schema = Schema::with_constraints(
        vec![
            ColumnDef::scalar("look", ScalarType::int(IntType::U32)),
            // MAP-489 names a u16 `clip`; key columns are u32 (TBL-005), as in the other `ko/` tables.
            ColumnDef::scalar("clip", ScalarType::int(IntType::U32)),
            ColumnDef::scalar("fraction", ScalarType::float(FloatType::F32)),
            ColumnDef::scalar("span", ScalarType::float(FloatType::F32)),
            ColumnDef::scalar("blend", ScalarType::float(FloatType::F32)),
        ],
        Some(vec!["look".into(), "clip".into()]),
        Vec::new(),
        Vec::new(),
    )?;
    package.add(vec![
        crate::raw_table::extended_schema(CAST_STRIKE, &schema, [])?,
        ValidatedAsset::toml(
            &format!("tables/{CAST_STRIKE}.toml"),
            AssetKind::Table,
            Role::Both,
            &Table::from_iter([(
                "row".into(),
                Value::Array(rows.into_iter().map(Value::Table).collect()),
            )]),
        )?,
    ])
}

fn write_bindings(
    bindings: BTreeSet<CastBinding>,
    form_overrides: &BTreeSet<i64>,
    form_sit_effect: bool,
    package: &mut Package,
) -> FormatResult<()> {
    let file = cs_profile::engine::entities::BINDINGS_FILE;
    let mut rows = stock_bindings();
    let mut general = BTreeSet::new();
    for (action, clip, two_hand, is_archery) in bindings {
        if is_archery {
            rows.push(binding(&action, 28, "crossbow"));
        }
        if general.insert(action.clone()) {
            // MAP-489 (Q-1056): a player in a form without `keep_animations` asks as kind `form`.
            let looks: Vec<_> = form_overrides.iter().copied().collect();
            for group in looks.chunks(64) {
                let mut row = binding(&action, 4, "none");
                put(&mut row, "kind", list(["form"]));
                put(&mut row, "looks", list(group.iter().copied()));
                rows.push(row);
            }
            if let Some(two_hand) = two_hand {
                // MAP-489 (Q-1107): the skill weapon kinds choose b for a two-handed right-hand weapon and a for
                // another melee weapon; a crossbow or no melee weapon plays nothing.
                rows.push(binding(&action, two_hand, "two_handed"));
                rows.push(binding(&action, clip, "one_handed"));
            } else {
                rows.push(binding(&action, clip, "none"));
            }
        }
    }
    rows.extend(npc_cast_bindings());
    // MAP-353 (Q-1056): the war-commander looks, when their form does not keep its animations, breathe in 0 and
    // swing 75.
    let commanders: Vec<_> = form_overrides
        .iter()
        .copied()
        .filter(|look| WAR_COMMANDER_LOOKS.contains(look))
        .collect();
    if !commanders.is_empty() {
        for (action, clip) in [("idle", 0), ("attack", 75)] {
            let mut row = binding(action, clip, "none");
            put(&mut row, "kind", list(["form"]));
            put(&mut row, "looks", list(commanders.iter().copied()));
            rows.push(row);
        }
    }
    let actions = stock_actions()
        .into_iter()
        .chain(general.into_iter().enumerate().map(|(index, action)| {
            // Skill actions are never sent as EntityAction numbers; they are listed only to name them (ENT-054).
            // They take numbers above MAP-356's and MAP-750's (1000 + a stock clip index below 256).
            Table::from_iter([
                ("id".into(), (SKILL_ACTION_BASE + index as i64).into()),
                ("action".into(), action.into()),
                ("kinds".into(), list(["player"])),
            ])
        }));
    let weapons: Vec<_> = WEAPON_KINDS.iter().map(weapon_row).collect();
    let mut values = Table::from_iter([
        ("actions".into(), list(actions)),
        ("weapon_kinds".into(), list(weapons)),
        ("hidden_fade".into(), 2.0.into()),
        ("fade_in".into(), 0.0.into()),
        ("fade_out".into(), 0.0.into()),
        ("load_fade".into(), 0.0.into()),
        // KOP-040 (Q-1471): the stock dying lasts until the death clip ends, with no cap.
        ("die_max".into(), DIE_MAX.into()),
        // KOP-040 (ENT-070, Q-1471, Q-1472): an NPC or monster waits at most 3 s for the killing blow; a player
        // falls as soon as its death arrives.
        ("death_wait".into(), 3.0.into()),
        ("death_wait_kinds".into(), list(["npc", "monster"])),
        (
            "corpse".into(),
            // MAP-374: kept 20 s from the death message, fading over the last 10 s.
            Value::Table(Table::from_iter([
                ("remain".into(), 20.into()),
                ("fade".into(), 10.0.into()),
                // KOP-040 (ENT-073, Q-1469): the stock corpse timer starts at the death message and runs for
                // every dead character, players and the own included.
                ("from_death".into(), true.into()),
                ("players".into(), true.into()),
            ])),
        ),
        // KOP-040 (ENT-076, Q-1482): the stock client lets every other character go at a respawn.
        ("respawn_clears_corpses".into(), true.into()),
        // KOP-040 (ENT-013, Q-1473): the regeneration effect plays on an arriving non-GM player.
        ("arrival_effect".into(), true.into()),
        // KOP-040 (ENT-081, Q-1467): the stock blinking, 0.7 for 0.5 s then 0.35 for 0.5 s.
        ("protected_flicker".into(), 0.7.into()),
        ("flicker_on".into(), 0.5.into()),
        ("flicker_off".into(), 0.5.into()),
        ("flicker_low".into(), 0.5.into()),
        // KOP-040 (ENT-081, Q-1589): the stock client applies the looks row's opacity to the parts only.
        ("plug_looks_opacity".into(), false.into()),
        (
            "shadow".into(),
            // KOP-040 (ENT-114, Q-1380 to Q-1384): the stock character shadow.
            Value::Table(Table::from_iter([
                ("lod_max".into(), 3.into()),
                ("angle_rule".into(), "fold".into()),
                ("fold_keep".into(), list([4.0, 6.1])),
                ("mask_frame".into(), "split".into()),
                ("large_raster".into(), 2.2.into()),
                ("mask_fill".into(), "vertices".into()),
                ("pass".into(), "after_character".into()),
                // KOP-040 (ENT-114, Q-1590): the stock shadow keeps its alpha while the character fades.
                ("fade".into(), false.into()),
            ])),
        ),
    ]);
    values.extend(stock_entity_values());
    if form_sit_effect {
        // MAP-353, KOP §11 (Q-1056): a transformed player sitting shows the transformation effect.
        values.insert("form_sit_effect".into(), FORM_SIT_EFFECT.into());
    }
    let document = Table::from_iter([("binding".into(), list(rows))]);
    package.add(vec![
        ValidatedAsset::toml(
            cs_profile::engine::entities::FILE,
            AssetKind::Profile,
            Role::Client,
            &values,
        )?,
        ValidatedAsset::toml(file, AssetKind::Profile, Role::Client, &document)?,
    ])
}

/// MAP-356 action rows (`entities.actions`).
fn stock_actions() -> Vec<Table> {
    let row = |id: i64, kinds: &[&str], action: &str| {
        Table::from_iter([
            ("id".into(), id.into()),
            ("kinds".into(), list(kinds.iter().copied())),
            ("action".into(), action.into()),
        ])
    };
    let mut rows = Vec::new();
    // Greetings 1-3 and provokes 11-13; the provokes play war cries 108, 107 and 109 (Q-1054).
    for (id, variant) in [(1, 0), (2, 1), (3, 2), (11, 4), (12, 3), (13, 5)] {
        let mut emote = row(id, &["player"], "emote");
        emote.insert("variant".into(), variant.into());
        rows.push(emote);
    }
    let mut cast = row(0, &["npc", "monster"], "cast_start");
    cast.insert("strike".into(), true.into());
    rows.push(cast);
    rows.push(row(20, &["npc"], "talk"));
    // MAP-750's familiar speech number 1000 + 20 plays the familiar model's clip 20 (Q-1195).
    rows.push(row(1020, &["npc", "monster"], PET_CLIP_ACTION));
    rows
}

/// MAP-356 row 1020's added action, bound to clip 20 by MAP-353 (Q-1195).
const PET_CLIP_ACTION: &str = "pet_clip_20";
/// First number of the skill actions (`ko_clip_*`, `ko_melee_*`) that `entities.actions` lists only by name.
const SKILL_ACTION_BASE: i64 = 2000;

/// A weapon kind row: name, right-hand classes, left-hand classes (absent = any, `[]` = empty) and the right-hand
/// item's least weight (ENT-055 `min_weight`, the item's `weight` unit, tenths).
type WeaponRow = (
    &'static str,
    Option<&'static [i32]>,
    Option<&'static [i32]>,
    Option<i64>,
);

/// MAP-354's ordered weapon kinds, the stock hand rules (Q-1051), with the B stances of one-handed swords and axes
/// of weight 5.0 or more and maces of 8.0 or more.
const WEAPON_KINDS: &[WeaponRow] = &[
    ("fist", Some(&[12, 43]), None, None),
    ("dual_heavy", Some(&[21, 31]), Some(&[21, 31]), Some(50)),
    ("dual", Some(&[21, 31]), Some(&[21, 31]), None),
    ("dagger", Some(&[11]), None, None),
    ("sword_1h_heavy", Some(&[21]), None, Some(50)),
    ("sword_1h", Some(&[21]), None, None),
    ("sword_2h", Some(&[22]), None, None),
    ("axe_heavy", Some(&[31]), None, Some(50)),
    ("axe", Some(&[31]), None, None),
    ("blunt_2h", Some(&[32, 42]), None, None),
    ("blunt_heavy", Some(&[41]), None, Some(80)),
    ("blunt", Some(&[41]), None, None),
    ("spear", Some(&[51]), None, None),
    ("polearm", Some(&[52]), None, None),
    ("bow", Some(&[]), Some(&[70]), None),
    ("crossbow", Some(&[71]), Some(&[]), None),
    ("launcher", Some(&[100]), None, None),
    ("longbow", Some(&[]), Some(&[80]), None),
    ("shield", Some(&[]), Some(&[60, 71, 100, 110, 130]), None),
    ("staff", Some(&[110]), None, None),
];

fn weapon_row(&(name, right, left, min_weight): &WeaponRow) -> Table {
    let mut row = Table::from_iter([("name".into(), name.into())]);
    for (hand, kinds) in [("right", right), ("left", left)] {
        if let Some(kinds) = kinds {
            row.insert(hand.into(), list(kinds.iter().copied()));
        }
    }
    if let Some(weight) = min_weight {
        row.insert("min_weight".into(), weight.into());
    }
    row
}

/// MAP-374 (KOP-040, Q-1471): `entities.die_max`, which MAP-358's check 3 compares the death clips with.
const DIE_MAX: f64 = 60.0;
/// MAP-353's kinds: transformed players use the NPC rows too (Q-1056).
const NPC_KINDS: [&str; 3] = ["npc", "monster", "form"];
/// MAP-353: the war-commander looks.
const WAR_COMMANDER_LOOKS: std::ops::RangeInclusive<i64> = 31501..=31507;
/// KOP §11 (Q-1056): the effect a sitting transformed player shows.
const FORM_SIT_EFFECT: i64 = 13042;

/// KOP §11: the entity keys set from the stock client's behaviour (Q-1051 to Q-1055, Q-1072, Q-1214).
fn stock_entity_values() -> Table {
    let death_style = |weapons: &[&str], variant: i64| {
        Value::Table(Table::from_iter([
            ("weapons".into(), list(weapons.iter().copied())),
            ("variant".into(), variant.into()),
            ("push".into(), true.into()),
            // KOP §11 (Q-1472): only NPC and monster victims are knocked down; every player's death plays in place.
            ("victims".into(), list(["npc", "monster"])),
        ]))
    };
    Table::from_iter([
        // KOP §11: the stock client steps toward the reported point at one speed and goes idle on arrival.
        ("catch_up".into(), 1.0.into()),
        ("hold_time".into(), 0.0.into()),
        // KOP §11 (Q-1453): each NPC or monster move sets the drawn speed from the distance to the new point.
        ("npc_pace".into(), "distance".into()),
        // KOP §11 (ENT-034, Q-1560): the stock client turns NPCs and other players toward their drawn direction of
        // travel; the NPC move message carries no heading.
        ("face".into(), "travel".into()),
        // KOP §11 (MAP-353, Q-1454): a monster's swing that arrives while it moves plays on the whole body.
        ("npc_attack_while_moving".into(), "whole".into()),
        ("struck_while_moving".into(), "upper_always".into()),
        ("stance_when".into(), "hostile_target".into()),
        ("idle_judge".into(), "ended".into()),
        // Q-1539: the stock client starts the player's own swing when it sends each attack.
        ("own_swing".into(), "predicted".into()),
        // Q-1246: the stock death effect takes the local player as its source (51e §5.7).
        ("death_effect_source".into(), "viewer".into()),
        (
            "death_styles".into(),
            Value::Array(vec![
                death_style(
                    &[
                        "sword_1h",
                        "sword_1h_heavy",
                        "dual",
                        "dual_heavy",
                        "axe",
                        "axe_heavy",
                        "blunt",
                        "blunt_heavy",
                        "spear",
                    ],
                    1,
                ),
                death_style(&["sword_2h", "blunt_2h", "polearm"], 2),
            ]),
        ),
        (
            "death_push".into(),
            Value::Table(Table::from_iter([
                ("speed".into(), 5.0.into()),
                ("hold".into(), 0.2.into()),
                ("end".into(), 0.4.into()),
                ("base".into(), 0.3.into()),
                ("radius_factor".into(), 0.7.into()),
            ])),
        ),
        ("move_action".into(), "speed".into()),
        ("run_threshold".into(), 3.53.into()),
        ("miss_presentation".into(), "hit".into()),
    ])
}

/// The player binding action of a weapon's stance idle A (51b §8.2), one row per weapon kind: the Character
/// tab's default clip slot is `stance_idle_<weapon>_0` (CONV-066).
pub(crate) const STANCE_IDLE: &str = "stance_idle";

/// MAP-352 (player) and MAP-353 (NPC and monster) bindings from the stock clip slots of 51b §8.2, by index.
fn stock_bindings() -> Vec<Table> {
    // The weapon stance groups g start at 32 + 6g (stance A, attacks + 1 and + 2); 9 is unarmed and 10 the bow
    // group. `longbow` binds as `shield` (MAP-354).
    const GROUPS: [(&str, i64); 11] = [
        ("sword_1h", 0),
        ("dagger", 1),
        ("dual", 2),
        ("sword_2h", 3),
        ("blunt", 4),
        ("blunt_2h", 5),
        ("axe", 6),
        ("spear", 7),
        ("polearm", 8),
        ("shield", 11),
        ("longbow", 11),
    ];
    const HEAVY: [(&str, i64); 4] = [
        ("sword_1h_heavy", 0),
        ("dual_heavy", 2),
        ("blunt_heavy", 4),
        ("axe_heavy", 6),
    ];
    const ARCHERY: [&str; 3] = ["bow", "crossbow", "launcher"];
    const UNARMED: [&str; 2] = ["none", "fist"];
    let row = |action: &str, clips: &[i64], weapon: &str, random: bool, upper: bool| {
        let mut row = binding(action, clips[0], weapon);
        put(&mut row, "clips", list(clips.iter().copied()));
        if random {
            put(&mut row, "choice", "random");
        }
        if upper {
            put(&mut row, "upper", true);
        }
        row
    };
    let mut rows = Vec::new();
    // Q-1051: the stock player stands in clip 0 whatever its hands hold (every weapon kind falls back to the
    // `none` row, ENT-056 step 4); the weapon stance is `stance_idle`.
    rows.push(row("idle", &[0], "none", false, false));
    for (weapon, g) in GROUPS {
        rows.push(row(STANCE_IDLE, &[32 + 6 * g], weapon, false, false));
    }
    // Stance B of the heavy kinds (MAP-354's `min_weight`), in their light kinds' groups.
    for (weapon, g) in HEAVY {
        rows.push(row(STANCE_IDLE, &[35 + 6 * g], weapon, false, false));
    }
    for weapon in UNARMED {
        rows.push(row(STANCE_IDLE, &[86], weapon, false, false));
    }
    for (weapon, clip) in ARCHERY.into_iter().zip([92, 93, 94]) {
        rows.push(row(STANCE_IDLE, &[clip], weapon, false, false));
    }
    rows.push(row(STANCE_IDLE, &[0], "staff", false, false));
    for (action, clip) in [("walk", 1), ("run", 2), ("walk_back", 3), ("guard", 7)] {
        rows.push(row(action, &[clip], "none", false, false));
    }
    // Q-1053: the flinch is an upper-body overlay, which `struck_while_moving = upper_always` shows moving or not.
    rows.push(row("hit", &[4, 5, 6], "none", true, true));
    // Q-1055: `entities.death_styles` selects the variant by the killer's weapon.
    rows.push(row("die", &[8, 9, 10], "none", false, false));
    for (action, clip) in [("sit_down", 11), ("sitting", 12), ("stand_up", 13)] {
        rows.push(row(action, &[clip], "none", false, false));
    }
    for (weapon, g) in GROUPS {
        rows.push(row("attack", &[33 + 6 * g, 34 + 6 * g], weapon, true, false));
    }
    for (weapon, g) in HEAVY {
        rows.push(row("attack", &[36 + 6 * g, 37 + 6 * g], weapon, true, false));
    }
    for weapon in UNARMED {
        rows.push(row("attack", &[87, 88], weapon, true, false));
    }
    // A right-hand staff swings the dagger clip 39.
    rows.push(row("attack", &[39], "staff", false, false));
    // A bow's swings are skill casts (MAP-506); the group keeps 96 and 97.
    for weapon in ARCHERY {
        rows.push(row("attack", &[96, 97], weapon, true, false));
    }
    // An attack while moving plays 14 with a right-hand item and 15 without (Q-1051).
    for &(weapon, ..) in WEAPON_KINDS {
        if !matches!(weapon, "bow" | "longbow" | "shield") {
            rows.push(row("attack_moving", &[14], weapon, false, true));
        }
    }
    for weapon in ["none", "bow", "longbow", "shield"] {
        rows.push(row("attack_moving", &[15], weapon, false, true));
    }
    rows.push(row(
        "emote",
        &[104, 105, 106, 107, 108, 109, 110, 111],
        "none",
        false,
        false,
    ));

    let npc = |action: &str, clips: &[i64], random: bool| {
        let mut row = row(action, clips, "none", random, false);
        put(&mut row, "kind", list(NPC_KINDS));
        row
    };
    // Q-1052: the stock fidget draws breath 9 times in 10 and one of the talk clips otherwise.
    let mut idle = npc("idle", &[0, 12, 13, 14, 15], true);
    put(&mut idle, "weights", list([36, 1, 1, 1, 1]));
    rows.push(idle);
    for (action, clip) in [
        ("walk", 1),
        ("run", 2),
        ("walk_back", 3),
        ("attack", 4),
        ("guard", 9),
    ] {
        rows.push(npc(action, &[clip], false));
    }
    rows.push(npc("hit", &[6, 7, 8], true));
    // Q-1055: variant 0 plain, 1 and 2 the knock-down clip 11.
    rows.push(npc("die", &[10, 11, 11], false));
    rows.push(npc("talk", &[12, 13, 14, 15], true));
    rows.push(npc("shoot", &[17], false));
    rows.push(npc(PET_CLIP_ACTION, &[20], false));
    rows
}

/// MAP-353: the NPC cast rows, written after the skill bindings.
fn npc_cast_bindings() -> Vec<Table> {
    [("cast_start", 16), ("cast_release", 17)]
        .into_iter()
        .map(|(action, clip)| {
            let mut row = binding(action, clip, "none");
            put(&mut row, "kind", list(NPC_KINDS));
            row
        })
        .collect()
}

fn binding(action: &str, clip: i64, weapon: &str) -> Table {
    Table::from_iter([
        ("action".into(), action.into()),
        ("kind".into(), list(["player"])),
        ("clips".into(), list([clip])),
        ("weapon".into(), weapon.into()),
    ])
}

/// MAP-488 (Q-979): the CS zone ids (stock number × 10, MAP-144) a siege-machine skill may be used in.
fn machine_zones(id: u32) -> &'static [i64] {
    if matches!(id, 450005 | 490112..=490118) {
        &[610, 620, 630]
    } else {
        &[300]
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod projectile_aim_tests {
    /// FXR-105, MAP-164 (Q-2698): archery skills aim at the box's middle when straight and at the joint when homing;
    /// every other skill keeps the default.
    #[test]
    fn q_2698_archery_skills_get_their_aim() {
        assert_eq!(super::projectile_aim(2, 0, "point"), Some("middle"));
        assert_eq!(super::projectile_aim(2, 0, "homing"), Some("joint"));
        assert_eq!(super::projectile_aim(1, 2, "point"), Some("middle"));
        assert_eq!(
            super::projectile_aim(3, 0, "point"),
            None,
            "a straight non-archery skill keeps the default"
        );
        assert_eq!(super::projectile_aim(2, 0, "arc"), None);
    }

    /// Until the pinned engine declares the column it waits; a pin that declares it writes it.
    #[test]
    fn q_2698_the_column_waits_for_the_engine() {
        let declared = super::projectile_aim_declared().unwrap();
        let waiting = super::waiting().unwrap();
        assert_eq!(waiting.contains_key("skills.projectile_aim"), !declared);
    }
}
