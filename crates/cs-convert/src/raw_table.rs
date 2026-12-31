//! Stock profile tables (51g §2, KOP-010 and KOP-012).

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, ErrorKind},
};

use cs_formats::table::{
    ColumnDef, ColumnType, InputValue, NoResolver, ScalarType, Schema, SourceOptions, compile,
};
use cs_pack_core::{AssetKind, Role};
use ko_formats::{
    tbl::{Cell, Column, Table},
    text::decode_cp949,
};
use serde::Serialize;

use crate::{
    asset::ValidatedAsset, index::ClientIndex, plugin::FormatResult, report::Report, writer::Package,
};

mod columns;

/// The namespace of the stock profile's raw tables: each is the table `<NAMESPACE>/<name>`.
pub(crate) const NAMESPACE: &str = "ko";
pub(crate) const BASE: &str = "item_org";
pub(crate) const EXTENSIONS: &str = "item_ext";
pub(crate) const CREATION: &str = "newchrvalue";
pub(crate) const SET_PIECES: &str = "ko/set_pieces";
pub(crate) const SET_BONUSES: &str = "ko/set_bonuses";
/// CONV-062: the client version a package converted from another client version than 1534 records.
pub(crate) const CLIENT_VERSION: &str = "ko/client";
/// CONV-070 (51b §5.6): the later client's hand items that load a skeletal plug, for the character studio.
pub(crate) const SKELETAL_PLUGS: &str = "ko/skeletal_plugs";
/// CONV-070 (Q-2317): a later client's skills that can't be used, each with the first column and value of unknown
/// meaning it holds; both skill check rules refuse them.
pub(crate) const LATER_UNUSABLE: &str = "ko/later_unusable";
/// CONV-066 (51e §4): the weapon effects each hand item number's rows name, for the character studio's run only.
pub(crate) const WEAPON_EFFECTS: &str = "ko/weapon_effects";
/// 51g §2.6: the base table's stock name.
const ITEM_BASE_FILE: &str = "data/item_org_us.tbl";
/// 51g §2.6: the base table's icon resource column, from 0.
const ICON_COLUMN: usize = 7;

/// CONV-076 (Q-2621): an item a later base lacks that the quest source gives it, with the quests that name it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct QuestItem {
    pub(crate) item: u32,
    pub(crate) quests: Vec<u32>,
    /// The quest source holds no icon file for it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) icon_missing: bool,
}

/// CONV-076 (Q-2621): each base item row the quest set's exchanges name (`quest_set_items`) that the base's item table
/// lacks and the quest source's holds is taken into the base, row and icon, to be converted as the base's own; the
/// items, with their quests. `Err` names why none is taken: the source's item table is not in the base's layout.
pub(crate) fn take_quest_items(
    index: &mut ClientIndex,
    source: &ClientIndex,
) -> FormatResult<Result<Vec<QuestItem>, String>> {
    let read = |index: &ClientIndex| -> FormatResult<Option<Table>> {
        match index.open(ITEM_BASE_FILE) {
            Ok(input) => Ok(Some(Table::read(input)?)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    };
    let wanted = crate::server::quests::quest_set_items(index)?;
    let (Some(base), Some(mut quest)) = (read(index)?, read(source)?) else {
        return Ok(Ok(Vec::new()));
    };
    if base.columns != quest.columns {
        return Ok(Err(
            "the quest source's item table is not in the base's layout".to_owned()
        ));
    }
    let mut rows = BTreeMap::new();
    let mut files = BTreeMap::new();
    let mut taken = Vec::new();
    for (item, quests) in wanted {
        if base.rows.contains_key(&item) {
            continue;
        }
        let Some(row) = quest.rows.remove(&item) else {
            continue;
        };
        // 51g §2.6: column 8 is the icon resource.
        let file = match row.get(ICON_COLUMN) {
            Some(Cell::U32(resource)) if *resource != 0 => crate::items::icon_file(*resource),
            _ => None,
        };
        rows.insert(item, row);
        if let Some(file) = &file {
            files.entry(file.clone()).or_insert_with(Vec::new).push(item);
        }
        taken.push(QuestItem {
            item,
            quests: quests.into_iter().collect(),
            icon_missing: file.is_none(),
        });
    }
    let icon_files = files.keys().cloned().collect();
    for file in index.take_quest_items(source, rows, &icon_files) {
        let items = files.get(&file).map_or(&[][..], Vec::as_slice);
        for entry in taken.iter_mut().filter(|entry| items.contains(&entry.item)) {
            entry.icon_missing = true;
        }
    }
    Ok(Ok(taken))
}

/// CONV-076 (Q-2621): the quest source's item rows join the base's table after its own rows, each only where the base
/// lacks its key.
fn join_quest_items(base: &mut Table, items: &BTreeMap<u32, Vec<Cell>>) {
    for (key, row) in items {
        if row.len() == base.columns.len() && !base.rows.contains_key(key) {
            base.rows.insert(*key, row.clone());
            base.row_order.push(*key);
        }
    }
}

/// 51b §5.6: a hand item whose base row carries the skeletal-plug flag, or one of its variants that overrides its
/// model (Q-1873): its model number and the `.n3chrplug` that names it, when the client has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SkeletalPlug {
    /// The base row's key.
    pub(crate) item: u32,
    /// The item number: the base row's key, or a variant's number (the base row's key + the variant key mod 1000).
    pub(crate) number: u32,
    pub(crate) model: u32,
    pub(crate) plug: Option<String>,
}

impl SkeletalPlug {
    /// Whether this is a variant overriding the base row's model, not the base row itself.
    pub(crate) fn is_variant(&self) -> bool {
        self.number != self.item
    }
}

/// 51b §5.6: the client file of a skeletal plug, named, as a rigid plug is, by the digits of the item's model number
/// (`item/<digits>.n3chrplug`); a model number of any size gives its digits.
pub(crate) fn skeletal_plug_file(model: u32) -> String {
    format!(
        "item/{}_{:04}_{:02}_{}.n3chrplug",
        model / 10_000_000,
        model / 1000 % 10_000,
        model / 10 % 100,
        model % 10,
    )
}

/// MAP-410: the string id of a set's name.
pub(crate) fn set_name_id(id: u32) -> String {
    format!("ko.set.{id}.name")
}

/// KOP-010: the `ko/` column names of the stock table at `file` (51g §2), in stock column order.
pub(crate) fn column_names(file: &str) -> Option<Vec<String>> {
    let spec = columns::TABLES
        .iter()
        .find(|spec| spec.name != EXTENSIONS && spec.path(0) == file)?;
    Some(
        spec.columns()
            .ok()?
            .into_iter()
            .map(|column| column.name)
            .collect(),
    )
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct Counts {
    pub(crate) files: usize,
    pub(crate) rows: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    unused_columns: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    unused_table: bool,
    duplicate_rows: usize,
    trailing_bytes: usize,
    pub(crate) unresolved: BTreeMap<String, Vec<Unresolved>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    replacement_text: BTreeMap<String, usize>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Unresolved {
    row: u64,
    value: u32,
}

/// KOP-010: a table the converter reads in its typed form must have that form's column types, not only its column
/// count; one that does not is the table's read error, as a wrong count is, and the run goes on without it.
fn typed_read(name: &str, table: &Table) -> io::Result<()> {
    use ko_formats::tables::{
        creation::CreationTable,
        items::{ItemBaseTable, ItemExtensionTable},
    };
    let typed = match name {
        BASE => ItemBaseTable::from_table(table).map(drop),
        EXTENSIONS => ItemExtensionTable::from_table(table).map(drop),
        CREATION => CreationTable::from_table(table).map(drop),
        _ => Ok(()),
    };
    typed.map_err(|error| {
        io::Error::new(
            ErrorKind::InvalidData,
            format!("KOP-010: the {name} columns' types are not the 1534 layout's ({error})"),
        )
    })
}

/// CONV-076 (Q-2357): a later base's own quest table: its name, the table, and the 1534 columns it lacks.
type OwnQuestTable = (&'static str, Vec<(u8, Table)>, Vec<usize>);

#[derive(Default)]
pub(crate) struct Sources {
    tables: BTreeMap<&'static str, Vec<(u8, Table)>>,
    /// CONV-061: per table, the 1534 columns the client's version lacks; null in its `ko/` table.
    absent: BTreeMap<&'static str, Vec<usize>>,
    version: crate::version::ClientVersion,
    /// CONV-070 (51b §5.6): the base table's hand items flagged as skeletal plugs, in a later client's layout.
    skeletal: Vec<SkeletalPlug>,
    /// CONV-076 (Q-2357): a later base's own quest tables, written as `ko/` tables only and given to nothing else,
    /// each with the 1534 columns it lacks.
    own_quests: Vec<OwnQuestTable>,
    /// CONV-076: whether a quest source gives the set, so the base's own copies take `later_` names.
    quests_sourced: bool,
    /// CONV-070: whether the client is read as a later version.
    later: bool,
}

impl Sources {
    pub(crate) fn load(index: &ClientIndex, report: &mut Report) -> Self {
        let mut sources = Self {
            version: index.version(),
            ..Self::default()
        };
        for spec in columns::TABLES {
            // 51g §1.5.1 (Q-1867): a client's extension tables are the `Item_Ext_N` tables it ships (43 in 1534; 2145
            // and later add 43 and 44), with no fixed count.
            let count = if spec.name == EXTENSIONS { u8::MAX } else { 0 };
            for ext in 0..=count {
                let file = spec.path(ext);
                let loaded = index.open(&file).and_then(Table::read).and_then(|table| {
                    if table.columns.len() != spec.column_count() {
                        return Err(io::Error::new(
                            ErrorKind::InvalidData,
                            format!(
                                "KOP-010: expected {} columns for {}, found {}",
                                spec.column_count(),
                                spec.name,
                                table.columns.len(),
                            ),
                        ));
                    }
                    typed_read(spec.name, &table)?;
                    if sources
                        .table(spec.name)
                        .is_some_and(|first| first.columns != table.columns)
                    {
                        return Err(io::Error::new(
                            ErrorKind::InvalidData,
                            "KOP-010: inconsistent extension column types",
                        ));
                    }
                    Ok(table)
                });
                match loaded {
                    Ok(table) => {
                        if let Some(adapted) = index.adapted(&file)
                            && !adapted.absent.is_empty()
                        {
                            sources.absent.insert(spec.name, adapted.absent.clone());
                        }
                        sources.tables.entry(spec.name).or_default().push((ext, table));
                    }
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    // CONV-065 (Q-2163, Q-2216): in a later client, a table in another layout is unknown.
                    Err(error) => {
                        if report.refuse(None, &index.key_of(&file), error.to_string())
                            && report.options.strict
                        {
                            report.stopped_early = true;
                            return sources;
                        }
                    }
                }
            }
        }
        // CONV-076 (Q-2621): the quest source's item rows the base lacks join the base's table, read as its own.
        if let Some(items) = index.quest_items()
            && let Some((_, base)) = sources.tables.get_mut(BASE).and_then(|tables| tables.first_mut())
        {
            join_quest_items(base, items);
        }
        sources.quests_sourced = index.quest_source() == Some(true);
        sources.later = index.later();
        for spec in columns::TABLES {
            let file = spec.path(0);
            let Some(stock) = crate::index::QUEST_SET
                .iter()
                .find(|stock| stock.eq_ignore_ascii_case(&file))
            else {
                continue;
            };
            let Some(opened) = index.own_quest_table(stock) else {
                continue;
            };
            let loaded = opened.and_then(Table::read).and_then(|table| {
                if table.columns.len() != spec.column_count() {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        format!(
                            "KOP-010: expected {} columns for {}, found {}",
                            spec.column_count(),
                            spec.name,
                            table.columns.len(),
                        ),
                    ));
                }
                typed_read(spec.name, &table)?;
                Ok(table)
            });
            match loaded {
                Ok(table) => {
                    sources
                        .own_quests
                        .push((spec.name, vec![(0, table)], index.own_quest_absent(stock)));
                }
                Err(error) => {
                    if report.refuse(None, &index.key_of(stock), error.to_string()) && report.options.strict {
                        report.stopped_early = true;
                        return sources;
                    }
                }
            }
        }
        if !sources.quests_sourced && !sources.own_quests.is_empty() {
            report.warnings.insert(crate::report::Warning {
                file: "data".into(),
                class: crate::report::WarningClass::KnownDefect,
                reason: format!(
                    "CONV-076 (Q-2357): the later client's quest tables ({}) are converted as tables/ko only, and no \
                     ko1534 quest source gives the set; nothing is written from them",
                    sources.own_quests.iter().map(|(name, ..)| *name).collect::<Vec<_>>().join(", ")
                ),
            });
        }
        sources.skeletal = skeletal_plugs(index, sources.table(BASE));
        let variants = skeletal_variants(
            index,
            sources.table(BASE),
            sources.extensions(),
            &sources.skeletal,
        );
        sources.skeletal.extend(variants);
        sources
    }

    #[cfg(test)]
    pub(crate) fn insert_fixture(&mut self, name: &'static str, table: Table) {
        self.tables.entry(name).or_default().push((0, table));
    }

    #[cfg(test)]
    pub(crate) fn insert_fixture_row(&mut self, name: &str, id: u32, row: Vec<Cell>) {
        self.tables.get_mut(name).unwrap()[0].1.rows.insert(id, row);
    }

    /// CONV-070: whether the client is read as a later version.
    pub(crate) fn later(&self) -> bool {
        self.later
    }

    #[cfg(test)]
    pub(crate) fn set_later(&mut self, later: bool) {
        self.later = later;
    }

    pub(crate) fn table(&self, name: &str) -> Option<&Table> {
        Some(&self.tables.get(name)?.first()?.1)
    }

    /// CONV-061: whether the client's version has no counterpart of the table's 1534 column (from 0).
    pub(crate) fn lacks(&self, name: &str, column: usize) -> bool {
        self.absent
            .get(name)
            .is_some_and(|absent| absent.contains(&column))
    }

    /// CONV-070 (51b §5.6): the base table's hand items that load a skeletal plug, then their variants that override
    /// the model (Q-1873); empty but for a later client.
    pub(crate) fn skeletal(&self) -> &[SkeletalPlug] {
        &self.skeletal
    }

    pub(crate) fn extensions(&self) -> &[(u8, Table)] {
        self.tables.get(EXTENSIONS).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn write(&self, report: &mut Report, package: &mut Package) -> FormatResult<()> {
        for spec in columns::TABLES {
            let Some(tables) = self.tables.get(spec.name) else {
                continue;
            };
            let name = format!("{NAMESPACE}/{}", spec.name);
            let absent = self.absent.get(spec.name).map_or(&[][..], Vec::as_slice);
            let (assets, counts) = self.convert(spec, &name, tables, absent)?;
            package.add(assets)?;
            for (ext, _) in tables {
                report.unused_files.remove(&spec.path(*ext));
            }
            report.raw_tables.insert(name, counts);
        }
        // CONV-076 (Q-2357): a later base's own quest tables, under `later_` names where the quest source's take theirs.
        for (table, own, absent) in &self.own_quests {
            let Some(spec) = columns::TABLES.iter().find(|spec| spec.name == *table) else {
                continue;
            };
            let name = if self.quests_sourced {
                format!("{NAMESPACE}/later_{table}")
            } else {
                format!("{NAMESPACE}/{table}")
            };
            let (assets, counts) = self.convert(spec, &name, own, absent)?;
            package.add(assets)?;
            report.unused_files.remove(&spec.path(0));
            report.raw_tables.insert(name, counts);
        }
        self.write_set_pieces(package)?;
        self.write_set_bonuses(package)?;
        self.write_skeletal_plugs(package)?;
        self.write_client_version(package)
    }

    /// CONV-070 (51b §5.6): `ko/skeletal_plugs`, a row per item number that loads a skeletal plug (`id`): each flagged
    /// base row and each of its variants that overrides the model (Q-1873), with its base row's key (`base`), its model
    /// number and the client's `.n3chrplug` for it (empty when the client has none). A variant of key 0 is the base
    /// row's number and takes its row. Written for a later client whose base table has the flag only.
    fn write_skeletal_plugs(&self, package: &mut Package) -> FormatResult<()> {
        let by_number: BTreeMap<u32, &SkeletalPlug> =
            self.skeletal.iter().map(|plug| (plug.number, plug)).collect();
        let rows = by_number
            .values()
            .map(|plug| {
                toml::Value::Table(toml::Table::from_iter([
                    ("id".to_owned(), i64::from(plug.number).into()),
                    ("base".to_owned(), i64::from(plug.item).into()),
                    ("model".to_owned(), i64::from(plug.model).into()),
                    ("plug".to_owned(), plug.plug.clone().unwrap_or_default().into()),
                ]))
            })
            .collect();
        self.write_client_table(
            package,
            SKELETAL_PLUGS,
            vec![
                Definition::scalar("id", "u32", true),
                Definition::scalar("base", "u32", false),
                Definition::scalar("model", "u32", false),
                Definition::scalar("plug", "string", false),
            ],
            rows,
        )
    }

    /// CONV-062: `ko/client`, one row (`id` 1) naming the client version, for a client of another version than 1534.
    fn write_client_version(&self, package: &mut Package) -> FormatResult<()> {
        if self.version == crate::version::ClientVersion::Ko1534 {
            return Ok(());
        }
        let row = toml::Table::from_iter([
            ("id".to_owned(), 1.into()),
            ("client_version".to_owned(), self.version.as_str().into()),
        ]);
        self.write_client_table(
            package,
            CLIENT_VERSION,
            vec![
                Definition::scalar("id", "u32", true),
                Definition::scalar("client_version", "string", false),
            ],
            vec![toml::Value::Table(row)],
        )
    }

    /// KOP-127: index the first base piece at each wear position in stock key order. Rows carry the piece's base
    /// key, whose `items.name` is the line's string id (MAP-410), and whether that name takes `selfname`.
    fn write_set_pieces(&self, package: &mut Package) -> FormatResult<()> {
        let Some(items) = self.table(BASE) else {
            return Ok(());
        };
        let mut seen = BTreeSet::new();
        let mut set_sizes = BTreeMap::<u8, u32>::new();
        let mut rows = Vec::new();
        for (&base, fields) in &items.rows {
            let [_, _, Cell::String(name), ..] = fields.as_slice() else {
                continue;
            };
            let (Some(Cell::U8(wear)), Some(Cell::U8(set))) = (fields.get(12), fields.get(13)) else {
                continue;
            };
            if *set <= 100 || !seen.insert((*set, wear % 100)) {
                continue;
            }
            // The pin supports one key. A set has at most 100 distinct wear positions.
            let ordinal = set_sizes.entry(*set).or_default();
            let id = u32::from(*set) * 100 + *ordinal;
            *ordinal += 1;
            let selfname = name
                .windows(b"<selfname>".len())
                .any(|part| part == b"<selfname>");
            rows.push(toml::Value::Table(toml::Table::from_iter([
                ("id".to_owned(), i64::from(id).into()),
                ("wear".to_owned(), i64::from(wear % 100).into()),
                ("base".to_owned(), i64::from(base).into()),
                ("selfname".to_owned(), selfname.into()),
            ])));
        }
        self.write_client_table(
            package,
            SET_PIECES,
            vec![
                Definition::scalar("id", "u32", true),
                Definition::scalar("wear", "u8", false),
                Definition::scalar("base", "u32", false),
                Definition::scalar("selfname", "bool", false),
            ],
            rows,
        )
    }

    /// MAP-410: `ko/set_bonuses` (client) from the set table: `id` = column 1, `name` = `ko.set.<id>.name`, and
    /// `bonuses` = columns 3 to 16 in source column order.
    fn write_set_bonuses(&self, package: &mut Package) -> FormatResult<()> {
        let Some(sets) = self.table("set_item") else {
            return Ok(());
        };
        let mut rows = Vec::new();
        for (&id, fields) in &sets.rows {
            let bonuses: Vec<toml::Value> = (2..16)
                .map(|column| {
                    let value = match fields.get(column) {
                        Some(Cell::I8(v)) => i64::from(*v),
                        Some(Cell::U8(v)) => i64::from(*v),
                        Some(Cell::I16(v)) => i64::from(*v),
                        Some(Cell::U16(v)) => i64::from(*v),
                        Some(Cell::I32(v)) => i64::from(*v),
                        Some(Cell::U32(v)) => i64::from(*v),
                        _ => 0,
                    };
                    value.clamp(i64::from(i16::MIN), i64::from(i16::MAX)).into()
                })
                .collect();
            rows.push(toml::Value::Table(toml::Table::from_iter([
                ("id".to_owned(), i64::from(id).into()),
                ("name".to_owned(), set_name_id(id).into()),
                ("bonuses".to_owned(), toml::Value::Array(bonuses)),
            ])));
        }
        self.write_client_table(
            package,
            SET_BONUSES,
            vec![
                Definition::scalar("id", "u32", true),
                Definition::scalar("name", "text", false),
                Definition::scalar("bonuses", "array<i16, 14>", false),
            ],
            rows,
        )
    }

    fn write_client_table(
        &self,
        package: &mut Package,
        name: &str,
        columns: Vec<Definition>,
        rows: Vec<toml::Value>,
    ) -> FormatResult<()> {
        package.add(client_table(name, columns, rows)?)
    }

    fn convert(
        &self,
        spec: &columns::Spec,
        name: &str,
        tables: &[(u8, Table)],
        absent: &[usize],
    ) -> FormatResult<(Vec<ValidatedAsset>, Counts)> {
        let Some((_, first)) = tables.first() else {
            return Err(format!("{name}: no source tables").into());
        };
        let columns = spec.columns()?;
        let combined = spec.name == EXTENSIONS;
        let mut definitions = Vec::new();
        if combined {
            definitions.push(Definition::scalar("id", "u64", true));
            definitions.push(Definition::scalar("ext_table", "u8", false));
        }
        let mut counts = Counts {
            files: tables.len(),
            unused_table: spec.unused,
            ..Counts::default()
        };
        for (offset, (col, ty)) in columns.iter().zip(&first.columns).enumerate() {
            let mut definition = Definition::scalar(&col.name, type_name(*ty), offset == 0 && !combined);
            definition.nullable = absent.contains(&offset);
            definitions.push(definition);
            if let Some(reference) = col.reference {
                definitions.push(Definition {
                    name: format!("{}_ref", col.name),
                    ty: "ref",
                    key: false,
                    nullable: true,
                    max_len: None,
                    table: Some(format!("ko/{reference}")),
                    key_type: Some("u32"),
                });
            }
            if spec.unused || col.unused {
                counts.unused_columns.push(col.name.clone());
            }
        }

        let schema_asset = ValidatedAsset::toml(
            &cs_profile::schema_file_id(name),
            AssetKind::Profile,
            Role::Client,
            &Definitions { column: definitions },
        )?;
        let mut rows = Vec::new();
        for (ext, table) in tables {
            counts.duplicate_rows += table.duplicate_rows;
            counts.trailing_bytes += table.trailing_bytes;
            counts.rows += table.rows.len();
            for (&key, fields) in &table.rows {
                // Preserve the entire (extension set, key) pair, even for out-of-range engine keys.
                let id = u64::from(*ext) << 32 | u64::from(key);
                let mut row = toml::Table::new();
                if combined {
                    row.insert("id".into(), i64::try_from(id)?.into());
                    row.insert("ext_table".into(), i64::from(*ext).into());
                }
                for (offset, (col, cell)) in columns.iter().zip(fields).enumerate() {
                    if absent.contains(&offset) {
                        continue;
                    }
                    let value = match cell {
                        Cell::I8(n) => i64::from(*n).into(),
                        Cell::U8(n) => i64::from(*n).into(),
                        Cell::I16(n) => i64::from(*n).into(),
                        Cell::U16(n) => i64::from(*n).into(),
                        Cell::I32(n) => i64::from(*n).into(),
                        Cell::U32(n) => i64::from(*n).into(),
                        Cell::F32(n) => f64::from(*n).into(),
                        Cell::F64(n) => (*n).into(),
                        Cell::I64(n) => (*n).into(),
                        Cell::String(bytes) => decode_text(bytes, &col.name, &mut counts).into(),
                    };
                    row.insert(col.name.clone(), value);
                    if let Some(target) = col.reference
                        && let Some(raw) = reference_id(cell)
                    {
                        // Full item numbers name a base row and a variant. The raw field keeps the full
                        // number even when only the base row resolves.
                        let key = if col.item {
                            raw - raw % ko_formats::tables::items::VARIANT_DIVISOR
                        } else {
                            raw
                        };
                        if self
                            .table(target)
                            .is_some_and(|table| table.rows.contains_key(&key))
                        {
                            row.insert(format!("{}_ref", col.name), i64::from(key).into());
                        } else {
                            counts
                                .unresolved
                                .entry(col.name.clone())
                                .or_default()
                                .push(Unresolved { row: id, value: raw });
                        }
                    }
                }
                rows.push(toml::Value::Table(row));
            }
        }
        let document = toml::Table::from_iter([("row".to_owned(), toml::Value::Array(rows))]);
        let table_asset = ValidatedAsset::toml(
            &format!("tables/{name}.toml"),
            AssetKind::Table,
            Role::Client,
            &document,
        )?;
        let schema = schema_asset.asset();
        let source = table_asset.asset();
        compile(
            schema.id.as_str(),
            &schema.bytes,
            source.id.as_str(),
            &source.bytes,
            &NoResolver,
            &SourceOptions::default(),
        )
        .map_err(|errors| format!("{name}: {errors:?}"))?;
        Ok((vec![schema_asset, table_asset], counts))
    }
}

fn reference_id(cell: &Cell) -> Option<u32> {
    match cell {
        Cell::U32(n) => Some(*n),
        Cell::I32(n) => u32::try_from(*n).ok(),
        _ => None,
    }
    .filter(|n| *n != 0)
}

fn decode_text(bytes: &[u8], column: &str, counts: &mut Counts) -> String {
    match decode_cp949(bytes) {
        Ok(text) => text.into_owned(),
        Err(_) => {
            *counts.replacement_text.entry(column.to_owned()).or_default() += 1;
            // KOP-010 uses CP949 for the raw tables. Preserve valid portions when a stock
            // English cell has isolated Windows-1252 bytes.
            ko_formats::text::decode_cp949_lossy(bytes).into_owned()
        }
    }
}

fn type_name(ty: Column) -> &'static str {
    match ty {
        Column::I8 => "i8",
        Column::U8 => "u8",
        Column::I16 => "i16",
        Column::U16 => "u16",
        Column::I32 => "i32",
        Column::U32 => "u32",
        Column::F32 => "f32",
        Column::F64 => "f64",
        Column::I64 => "i64",
        Column::String => "string",
    }
}

#[derive(Serialize)]
struct Definitions {
    column: Vec<Definition>,
}

/// CONV-070 (Q-2317): `ko/later_unusable`, one row per skill that can't be used: the skill, and the first column
/// (by name) and value of unknown meaning it holds.
pub(crate) fn write_later_unusable(
    package: &mut Package,
    unusable: &BTreeMap<u32, Vec<(&'static str, i64)>>,
) -> FormatResult<()> {
    let rows = unusable
        .iter()
        .filter_map(|(skill, values)| {
            let (column, value) = values.first()?;
            Some(toml::Value::Table(toml::Table::from_iter([
                ("skill".to_owned(), i64::from(*skill).into()),
                ("column".to_owned(), (*column).into()),
                ("value".to_owned(), (*value).into()),
            ])))
        })
        .collect();
    package.add(client_table(
        LATER_UNUSABLE,
        vec![
            Definition::scalar("skill", "u32", true),
            Definition::scalar("column", "string", false),
            Definition::scalar("value", "i32", false),
        ],
        rows,
    )?)
}

/// 51b §5.6: the hand items (wear position 0 to 4, column 13) of the base table `base` whose skeletal-plug flag
/// (`version::SKELETAL_PLUG`, a later column) is not zero, each with the `.n3chrplug` of its model when the client has
/// one. Empty for a client whose base table has no such column.
fn skeletal_plugs(index: &ClientIndex, base: Option<&Table>) -> Vec<SkeletalPlug> {
    let (Some(flags), Some(base)) = (
        index.later_column(ITEM_BASE_FILE, crate::version::SKELETAL_PLUG),
        base,
    ) else {
        return Vec::new();
    };
    flags
        .iter()
        .filter(|(_, flag)| **flag != 0)
        .filter_map(|(key, _)| {
            let row = base.rows.get(key)?;
            let (Some(Cell::U32(model)), Some(Cell::U8(wear))) = (row.get(6), row.get(12)) else {
                return None;
            };
            (*wear <= 4).then(|| {
                let file = skeletal_plug_file(*model);
                SkeletalPlug {
                    item: *key,
                    number: *key,
                    model: *model,
                    plug: index.lookup(&file).map(|found| found.key().to_owned()),
                }
            })
        })
        .collect()
}

/// 51b §5.6 (Q-1873): the variants of the flagged items `flagged` that override the model. The flag is the base row's,
/// so such a variant stays a skeletal plug: of the `.n3chrplug` that names its own model, none meaning nothing drawn
/// (Q-1867). A base row of number B reaches the keys k of its extension table with k ÷ 1000 = B ÷ 10⁹ (51g §1.5.1),
/// each as the number B + k mod 1000. A costume row (column 8 = 8) names no hand model and is not one.
fn skeletal_variants(
    index: &ClientIndex,
    base: Option<&Table>,
    extensions: &[(u8, Table)],
    flagged: &[SkeletalPlug],
) -> Vec<SkeletalPlug> {
    use ko_formats::tables::items::{ItemBaseTable, ItemExtensionTable};

    let Some(Ok(base)) = base
        .filter(|_| !flagged.is_empty())
        .map(ItemBaseTable::from_table)
    else {
        return Vec::new();
    };
    let shipped: BTreeSet<u8> = extensions.iter().map(|(set, _)| *set).collect();
    let mut by_table: BTreeMap<u8, Vec<u32>> = BTreeMap::new();
    for row in base.kept_rows() {
        if flagged.iter().any(|plug| plug.item == row.item_id)
            && let Some(table) = crate::items::base_table(row, &shipped)
        {
            by_table.entry(table).or_default().push(row.item_id);
        }
    }
    let mut variants = Vec::new();
    for (set, table) in extensions {
        let Some(items) = by_table.get(set) else {
            continue;
        };
        let Ok(table) = ItemExtensionTable::from_table(table) else {
            continue;
        };
        for row in table
            .rows
            .iter()
            .filter(|row| row.model_resource != 0 && row.variant_kind != 8)
        {
            for &item in items {
                if row.extension_id / 1000 != item / 1_000_000_000 {
                    continue;
                }
                let file = skeletal_plug_file(row.model_resource);
                variants.push(SkeletalPlug {
                    item,
                    number: item + row.extension_id % 1000,
                    model: row.model_resource,
                    plug: index.lookup(&file).map(|found| found.key().to_owned()),
                });
            }
        }
    }
    variants
}

#[derive(Serialize)]
struct Definition {
    name: String,
    #[serde(rename = "type")]
    ty: &'static str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    key: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    nullable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_len: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    table: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    key_type: Option<&'static str>,
}

impl Definition {
    fn scalar(name: &str, ty: &'static str, key: bool) -> Self {
        Self {
            name: name.to_owned(),
            ty,
            key,
            nullable: false,
            max_len: (ty == "string").then_some(16 * 1024 * 1024),
            table: None,
            key_type: None,
        }
    }
}

/// Serialize pinned engine column definitions when adjoining profile columns (TBL-011).
pub(crate) fn extended_schema(
    name: &str,
    engine: &Schema,
    extra: impl IntoIterator<Item = ColumnDef>,
) -> FormatResult<ValidatedAsset> {
    use toml::Value;
    let columns = engine
        .columns()
        .iter()
        .cloned()
        .chain(extra)
        .map(column_value)
        .collect::<FormatResult<_>>()?;
    let mut document = toml::Table::from_iter([("column".to_owned(), Value::Array(columns))]);
    if engine.key_indices().len() > 1 {
        document.insert(
            "key".into(),
            Value::Array(
                engine
                    .key_indices()
                    .iter()
                    .map(|&index| engine.columns()[index].name.clone().into())
                    .collect(),
            ),
        );
    }
    if !engine.unique_sets().is_empty() {
        document.insert(
            "unique".into(),
            Value::Array(engine.unique_sets().iter().map(|set| names(set)).collect()),
        );
    }
    ValidatedAsset::toml(
        &cs_profile::schema_file_id(name),
        AssetKind::Profile,
        Role::Both,
        &document,
    )
}

fn column_value(def: ColumnDef) -> FormatResult<toml::Value> {
    use toml::Value;
    let mut column = toml::Table::new();
    column.insert("name".into(), def.name.into());
    column.insert("type".into(), def.ty.to_string().into());
    if def.key {
        column.insert("key".into(), true.into());
    }
    if def.nullable {
        column.insert("nullable".into(), true.into());
    }
    if let Some(value) = def.default {
        column.insert("default".into(), default_value(value)?);
    }
    if let ColumnType::List { max_items, .. } = def.ty {
        column.insert("max_items".into(), i64::from(max_items).into());
    }
    match def.ty.item() {
        ScalarType::Int { min, max, .. } => {
            for (name, value) in [("min", min), ("max", max)] {
                if let Some(value) = value {
                    column.insert(name.into(), Value::Integer((*value).try_into()?));
                }
            }
        }
        ScalarType::Float { min, max, .. } => {
            for (name, value) in [("min", min), ("max", max)] {
                if let Some(value) = value {
                    column.insert(name.into(), Value::Float(*value));
                }
            }
        }
        ScalarType::Asset { kinds } => {
            column.insert("kinds".into(), names(kinds));
        }
        ScalarType::Enum { values } | ScalarType::Flags { values } => {
            column.insert("values".into(), names(values));
        }
        ScalarType::Ref { table, key_type } => {
            column.insert("table".into(), table.clone().into());
            column.insert("key_type".into(), key_type.name().into());
        }
        ScalarType::String { max_len } => {
            column.insert("max_len".into(), i64::from(*max_len).into());
        }
        ScalarType::Record(fields) => {
            column.insert(
                "fields".into(),
                Value::Array(
                    fields
                        .iter()
                        .cloned()
                        .map(column_value)
                        .collect::<FormatResult<_>>()?,
                ),
            );
        }
        ScalarType::Bool | ScalarType::Text => {}
    };
    Ok(Value::Table(column))
}

fn names(values: &[String]) -> toml::Value {
    toml::Value::Array(values.iter().cloned().map(toml::Value::String).collect())
}

fn default_value(value: InputValue) -> FormatResult<toml::Value> {
    use toml::Value;
    Ok(match value {
        InputValue::Bool(value) => Value::Boolean(value),
        InputValue::Int(value) => Value::Integer(value.try_into()?),
        InputValue::Float(value) => Value::Float(value),
        InputValue::Str(value) => Value::String(value),
        InputValue::List(values) => Value::Array(
            values
                .into_iter()
                .map(default_value)
                .collect::<FormatResult<_>>()?,
        ),
        InputValue::Null => return Err("schema TOML has no null defaults".into()),
    })
}

pub(crate) fn source_value(value: toml::Value) -> FormatResult<InputValue> {
    use toml::Value;
    Ok(match value {
        Value::Boolean(value) => value.into(),
        Value::Integer(value) => value.into(),
        Value::Float(value) => value.into(),
        Value::String(value) => value.into(),
        Value::Array(values) => InputValue::List(
            values
                .into_iter()
                .map(source_value)
                .collect::<FormatResult<_>>()?,
        ),
        Value::Datetime(_) | Value::Table(_) => return Err("unsupported table cell value".into()),
    })
}

/// CONV-066 (51e §4): `ko/weapon_effects`, for the character studio's run: a row per hand item number (`id`) whose
/// extension row names a weapon effect, with the glow 51e §4 chooses (`glow`, absent when it chooses none: a staff with
/// no fire, ice or lightning damage, Q-1896) and the extension row's effect (`extension`). Its schema and source; none
/// when no row names one.
pub(crate) fn weapon_effects(named: &[crate::glow::NamedEffect]) -> FormatResult<Vec<ValidatedAsset>> {
    let rows = named
        .iter()
        .map(|effect| {
            toml::Value::Table(toml::Table::from_iter(
                [
                    Some(("id".to_owned(), i64::from(effect.item).into())),
                    effect
                        .glow
                        .map(|glow| ("glow".to_owned(), i64::from(glow).into())),
                    Some(("extension".to_owned(), i64::from(effect.extension).into())),
                ]
                .into_iter()
                .flatten(),
            ))
        })
        .collect();
    let mut glow = Definition::scalar("glow", "u32", false);
    glow.nullable = true;
    client_table(
        WEAPON_EFFECTS,
        vec![
            Definition::scalar("id", "u32", true),
            glow,
            Definition::scalar("extension", "u32", false),
        ],
        rows,
    )
}

/// A client table `name` of `columns` with `rows`: its schema and its source, compiled to check them; none when it has
/// no rows.
fn client_table(
    name: &str,
    columns: Vec<Definition>,
    rows: Vec<toml::Value>,
) -> FormatResult<Vec<ValidatedAsset>> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let schema = ValidatedAsset::toml(
        &cs_profile::schema_file_id(name),
        AssetKind::Profile,
        Role::Client,
        &Definitions { column: columns },
    )?;
    let source = ValidatedAsset::toml(
        &format!("tables/{name}.toml"),
        AssetKind::Table,
        Role::Client,
        &toml::Table::from_iter([("row".to_owned(), toml::Value::Array(rows))]),
    )?;
    compile(
        schema.asset().id.as_str(),
        &schema.asset().bytes,
        source.asset().id.as_str(),
        &source.asset().bytes,
        &NoResolver,
        &SourceOptions::default(),
    )
    .map_err(|errors| format!("{name}: {errors:?}"))?;
    Ok(vec![schema, source])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stock table file (51g §1): the obfuscated header of column type codes and row count, then the rows.
    fn tbl(columns: &[Column], rows: &[Vec<Cell>]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend(u32::try_from(columns.len()).unwrap().to_le_bytes());
        for column in columns {
            bytes.extend((*column as u32).to_le_bytes());
        }
        bytes.extend(u32::try_from(rows.len()).unwrap().to_le_bytes());
        for row in rows {
            for cell in row {
                match cell {
                    Cell::U8(n) => bytes.extend(n.to_le_bytes()),
                    Cell::I16(n) => bytes.extend(n.to_le_bytes()),
                    Cell::U32(n) => bytes.extend(n.to_le_bytes()),
                    Cell::I32(n) => bytes.extend(n.to_le_bytes()),
                    Cell::String(text) => {
                        bytes.extend(u32::try_from(text.len()).unwrap().to_le_bytes());
                        bytes.extend(text);
                    }
                    other => panic!("unsupported fixture cell {other:?}"),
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

    fn rows(package: &Package, name: &str) -> Vec<toml::Table> {
        let asset = package
            .asset(&format!("tables/{name}.toml").parse().unwrap())
            .unwrap();
        let table: toml::Table = toml::from_slice(&asset.bytes).unwrap();
        table["row"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row.as_table().unwrap().clone())
            .collect()
    }

    fn columns(package: &Package, name: &str) -> Vec<(String, String)> {
        let asset = package
            .asset(&cs_profile::schema_file_id(name).parse().unwrap())
            .unwrap();
        let schema: toml::Table = toml::from_slice(&asset.bytes).unwrap();
        schema["column"]
            .as_array()
            .unwrap()
            .iter()
            .map(|column| {
                (
                    column["name"].as_str().unwrap().to_owned(),
                    column["type"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    /// KOP-010 and KOP-012: synthetic stock tables through the stock reader become `ko/<name>` profile tables, one
    /// row per stock row, with 51g's column names, types from the stock type codes, cp949 text as UTF-8 and a `ref`
    /// column where 51g documents a reference; the item extension tables combine into `ko/item_ext` keyed by the
    /// extension set and stock key, with an `ext_table` column. Columns 51g marks unread are still converted and the
    /// report lists them.
    #[test]
    fn kop_010_kop_012_stock_tables_become_ko_profile_tables() {
        let client = tempfile::tempdir().unwrap();
        let data = client.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let sound = [Column::U32, Column::String, Column::I32, Column::I32];
        std::fs::write(
            data.join("sound.tbl"),
            tbl(
                &sound,
                &[vec![
                    Cell::U32(7),
                    Cell::String(b"Snd\\a.wav".to_vec()),
                    Cell::I32(1),
                    Cell::I32(2),
                ]],
            ),
        )
        .unwrap();
        let fx = [
            Column::U32,
            Column::String,
            Column::String,
            Column::U32,
            Column::I32,
        ];
        // "가" in cp949 is B0 A1.
        let fx_rows = [
            vec![
                Cell::U32(10),
                Cell::String(vec![0xB0, 0xA1]),
                Cell::String(b"fx/a.fxb".to_vec()),
                Cell::U32(7),
                Cell::I32(3),
            ],
            vec![
                Cell::U32(11),
                Cell::String(b"plain".to_vec()),
                Cell::String(b"fx/b.fxb".to_vec()),
                Cell::U32(99),
                Cell::I32(0),
            ],
        ];
        std::fs::write(data.join("fx.tbl"), tbl(&fx, &fx_rows)).unwrap();
        let extension = columns::TABLES
            .iter()
            .find(|spec| spec.name == EXTENSIONS)
            .unwrap();
        // The stock extension layout's types (51g §2.2), which the typed read checks (KOP-010).
        let ext_columns: Vec<_> = "U32 S U32 S U32 U32 U32 U8 I16 I16 I16 I16 I16 I16 I16 I16 I16 I16 I16 I16 I16 U8 U8 U8 \
                                   U8 U8 U8 U8 U8 U8 I16 I16 I16 I16 I16 I16 I16 I16 I16 I16 I16 I16 I16 U32 U32 I16 I16 \
                                   I16 I16 I16 I16 I16 I16"
            .split_whitespace()
            .map(|code| match code {
                "U32" => Column::U32,
                "S" => Column::String,
                "U8" => Column::U8,
                _ => Column::I16,
            })
            .collect();
        assert_eq!(ext_columns.len(), extension.column_count());
        for (ext, key) in [(0, 5), (3, 5)] {
            let row: Vec<_> = std::iter::once(Cell::U32(key))
                .chain(ext_columns.iter().enumerate().skip(1).map(|(n, column)| {
                    let value = u8::try_from(n).unwrap() + ext;
                    match column {
                        Column::U32 => Cell::U32(value.into()),
                        Column::String => Cell::String(Vec::new()),
                        Column::U8 => Cell::U8(value),
                        _ => Cell::I16(value.into()),
                    }
                }))
                .collect();
            std::fs::write(
                data.join(format!("item_ext_{ext}_us.tbl")),
                tbl(&ext_columns, &[row]),
            )
            .unwrap();
        }

        let index = ClientIndex::build(client.path()).unwrap();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let sources = Sources::load(&index, &mut report);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let mut package = Package::default();
        sources.write(&mut report, &mut package).unwrap();

        assert_eq!(
            columns(&package, "ko/fx"),
            [
                ("effect_id", "u32"),
                ("description", "string"),
                ("bundle", "string"),
                ("sound", "u32"),
                ("sound_ref", "ref"),
                ("area_effect", "i32"),
            ]
            .map(|(name, ty)| (name.to_owned(), ty.to_owned()))
        );
        let fx_rows = rows(&package, "ko/fx");
        assert_eq!(fx_rows.len(), 2);
        assert_eq!(fx_rows[0]["description"].as_str(), Some("가"));
        assert_eq!(fx_rows[0]["sound_ref"].as_integer(), Some(7));
        assert_eq!(fx_rows[0]["area_effect"].as_integer(), Some(3));
        // A reference the target table lacks keeps the raw value and has no `ref`.
        assert_eq!(fx_rows[1]["sound"].as_integer(), Some(99));
        assert!(fx_rows[1].get("sound_ref").is_none());
        assert_eq!(rows(&package, "ko/sound")[0]["file"].as_str(), Some("Snd\\a.wav"));

        // KOP-012: the unread columns are converted above and listed in the report.
        assert_eq!(
            report.raw_tables["ko/fx"].unused_columns,
            ["description", "area_effect"]
        );
        assert_eq!(
            report.raw_tables["ko/sound"].unused_columns,
            ["kind", "instance_count"]
        );
        assert_eq!(report.raw_tables["ko/fx"].unresolved["sound"].len(), 1);

        let ext_schema = columns(&package, "ko/item_ext");
        assert_eq!(ext_schema[0], ("id".to_owned(), "u64".to_owned()));
        assert_eq!(ext_schema[1], ("ext_table".to_owned(), "u8".to_owned()));
        assert_eq!(ext_schema[2].0, "extension_id");
        let ext_rows = rows(&package, "ko/item_ext");
        assert_eq!(
            ext_rows
                .iter()
                .map(|row| (
                    row["id"].as_integer().unwrap(),
                    row["ext_table"].as_integer().unwrap(),
                    row["extension_id"].as_integer().unwrap(),
                    row["damage"].as_integer().unwrap(),
                ))
                .collect::<Vec<_>>(),
            [(5, 0, 5, 8), ((3 << 32) | 5, 3, 5, 11)]
        );
        assert_eq!(report.raw_tables["ko/item_ext"].files, 2);
    }

    /// KOP-010: a base item table with 1534's column count but other column types (a later client's) is the table's
    /// read error, as a wrong count is, and loading goes on without it, where the typed item read would stop the run.
    #[test]
    fn kop_010_a_table_whose_types_differ_is_a_read_error() {
        let client = tempfile::tempdir().unwrap();
        let data = client.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let base = columns::TABLES.iter().find(|spec| spec.name == BASE).unwrap();
        let types = vec![Column::U32; base.column_count()];
        let row: Vec<_> = (0..base.column_count())
            .map(|n| Cell::U32(n.try_into().unwrap()))
            .collect();
        std::fs::write(data.join("item_org_us.tbl"), tbl(&types, &[row])).unwrap();

        let index = ClientIndex::build(client.path()).unwrap();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let sources = Sources::load(&index, &mut report);
        assert!(sources.table(BASE).is_none());
        let errors: Vec<_> = report
            .errors
            .iter()
            .map(|error| (error.file.as_str(), &error.reason))
            .collect();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].0, "data/item_org_us.tbl");
        assert!(
            errors[0]
                .1
                .starts_with("KOP-010: the item_org columns' types are not the 1534 layout's"),
            "{errors:?}"
        );
    }

    /// CONV-076 (Q-2621): an item a quest's exchange names that the base's item table lacks and the quest source's
    /// holds comes from the source, row and icon, listed once with its quests; one the base holds stays the base's, one
    /// neither holds is not taken, and the rows join the base's table after its own.
    #[test]
    fn conv_076_q_2621_items_the_base_lacks_come_from_the_quest_source() {
        let row = |cells: &[(usize, u32)], width: usize| -> Vec<Cell> {
            let mut row: Vec<Cell> = (0..width).map(|_| Cell::U32(0)).collect();
            for &(column, value) in cells {
                row[column - 1] = Cell::U32(value);
            }
            row
        };
        let items = |rows: &[Vec<Cell>]| tbl(&[Column::U32; 9], rows);
        let (held, lacked, missing, icon) = (110_000_000, 379_042_000, 379_043_000, 37_904_200);
        let source = crate::test_support::Client::new();
        source
            .file(
                "Data/Quest_Helper_us.tbl",
                tbl(
                    &[Column::U32; 18],
                    &[
                        row(&[(1, 1), (10, 408), (11, 4), (14, 50)], 18),
                        row(&[(1, 2), (10, 409), (11, 1), (14, 50)], 18),
                    ],
                ),
            )
            .file(
                "Data/Item_Exchange_us.tbl",
                tbl(
                    &[Column::U32; 22],
                    &[row(&[(1, 50), (3, lacked), (5, missing), (13, held)], 22)],
                ),
            )
            .file(
                "Data/Item_Org_us.tbl",
                items(&[row(&[(1, held)], 9), row(&[(1, lacked), (8, icon)], 9)]),
            );
        let icon_file = crate::items::icon_file(icon).unwrap();
        source.file(&icon_file, b"icon");
        let base = crate::test_support::Client::new();
        base.file("Data/Item_Org_us.tbl", items(&[row(&[(1, held), (2, 7)], 9)]));
        let source = source.index();
        let mut index = base.index();
        index.set_quests(Some(&source));
        let taken = take_quest_items(&mut index, &source).unwrap().unwrap();
        assert_eq!(
            taken,
            [QuestItem {
                item: lacked,
                quests: vec![408, 409],
                icon_missing: false,
            }]
        );
        assert!(
            index.lookup(&icon_file).is_some(),
            "the icon is read from the source"
        );
        let joined = index.quest_items().unwrap();
        assert_eq!(joined.keys().copied().collect::<Vec<_>>(), [lacked]);
        let mut table = Table::read(index.open(ITEM_BASE_FILE).unwrap()).unwrap();
        join_quest_items(&mut table, joined);
        assert_eq!(table.row_order, [held, lacked]);
        assert_eq!(table.rows[&held][1], Cell::U32(7), "the base's own row stays");

        // A source whose item table has other columns gives none, and says why.
        let other = crate::test_support::Client::new();
        other.file(
            "Data/Item_Org_us.tbl",
            tbl(&[Column::U32; 3], &[row(&[(1, lacked)], 3)]),
        );
        let other = other.index();
        assert!(take_quest_items(&mut index, &other).unwrap().is_err());
    }
}
