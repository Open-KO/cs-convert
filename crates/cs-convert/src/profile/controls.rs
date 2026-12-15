//! KOP-090–097 input profile and MAP-232–234 forms and references.

use std::collections::{BTreeMap, BTreeSet};

use cs_formats::layout::registry;
use cs_pack_core::{AssetKind, Role};
use cs_profile::engine::controls::{BINDINGS_FILE, CONTROLS_FILE, MESSAGES_FILE};
use ko_formats::{
    effects::FxTable,
    tbl::{Cell, Table as StockTable},
};
use serde::Serialize;
use toml::{Table, Value};

use crate::{
    asset::ValidatedAsset,
    effects_table,
    index::fold,
    plugin::{ConversionContext, FormatResult},
    raw_table::Sources,
    report::{Report, Warning, WarningClass},
    writer::Package,
};

const FORMS_SOURCE: &str = "data/skill_magic_6.tbl";
pub(crate) const FORMS: &str = "tables/forms.toml";

pub(crate) fn write(
    sources: &Sources,
    context: &ConversionContext<'_>,
    effects: Option<&BTreeSet<u32>>,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<()> {
    let looks = package
        .asset(&"tables/looks.toml".parse()?)
        .map(|asset| table_ids(&asset.bytes))
        .transpose()?;
    if let Some(table) = sources.table("skill_magic_6") {
        write_forms(table, looks.as_ref(), report, package)?;
    }
    if package.asset(&registry::ASSET_ID.parse()?).is_none() {
        return Ok(());
    }
    let mut doc: Table = toml::from_str(include_str!("controls/controls.toml"))?;
    if !report.full_client && looks.is_none() {
        // UI-only packages do not carry the looks table these overrides refer to.
        let movement = group_mut(&mut doc, "move")?;
        movement.remove("npc_always_collide");
        movement.remove("npc_never_collide");
    }
    // CONV-062: a client of another version lacks some NPC looks the 1534 lists name (the 1.298 client has no look
    // 30200); a list keeps only the looks the package has, and each left out is a warning. A scoped run (CONV-056,
    // CONV-066) converts only the looks rows its entries reach, so its lists keep only those too, silently.
    let other_version = context.index.version() != crate::version::ClientVersion::Ko1534;
    let scoped = report.options.scope.is_some();
    if (other_version || scoped)
        && let Some(looks) = &looks
    {
        let movement = group_mut(&mut doc, "move")?;
        for key in ["npc_always_collide", "npc_never_collide"] {
            let Some(Value::Array(ids)) = movement.get_mut(key) else {
                continue;
            };
            ids.retain(|id| {
                let present = id.as_integer().is_some_and(|id| looks.contains(&id));
                if !present && other_version {
                    report.warnings.insert(crate::report::Warning {
                        file: "profile/controls/controls.toml".into(),
                        class: crate::report::WarningClass::Absent,
                        reason: format!(
                            "move.{key}: the {} client has no looks row {id}; it is left out (CONV-062)",
                            context.index.version()
                        ),
                    });
                }
                present
            });
        }
    }
    for (group, key, id, expected) in [
        ("controls", "move_marker", 30001, "fx/target_pointer.fxb"),
        ("aim", "circle_effect", 30002, "fx/zone_pointer.fxb"),
    ] {
        if effects.is_some_and(|ids| ids.contains(&id))
            && context
                .reference::<FxTable>(effects_table::STOCK)
                .is_some_and(|fx| {
                    fx.rows
                        .iter()
                        .any(|row| row.id == id && fold(&row.bundle) == expected)
                })
        {
            group_mut(&mut doc, group)?.insert(key.into(), id.into());
        } else if report.full_client {
            warn(
                report,
                effects_table::STOCK,
                format!("MAP-234: {group}.{key} has no matching converted effect row"),
            );
        }
    }
    if let Some(zones) = package.asset(&"tables/zones.toml".parse()?) {
        let ids = table_ids(&zones.bytes)?;
        let platform: Vec<_> = ids.iter().copied().filter(|id| id / 10 == 30).collect();
        let indoor: Vec<_> = sources
            .table("zones")
            .into_iter()
            .flat_map(|table| &table.rows)
            .filter(|(_, cells)| {
                cells
                    .get(1)
                    .and_then(Cell::string_bytes)
                    .is_some_and(|path| fold(&String::from_utf8_lossy(path)).starts_with("n3indoor/"))
            })
            .map(|(id, _)| i64::from(*id))
            .filter(|id| ids.contains(id))
            .collect();
        let movement = group_mut(&mut doc, "move")?;
        movement.insert("platform_zones".into(), Value::try_from(platform)?);
        movement.insert(
            "indoor".into(),
            Value::try_from(BTreeMap::from([("zones", indoor)]))?,
        );
    }

    let bindings: Table = toml::from_str(include_str!("controls/bindings.toml"))?;
    let messages: Table = toml::from_str(include_str!("controls/messages.toml"))?;
    package.add(vec![
        ValidatedAsset::toml(CONTROLS_FILE, AssetKind::Profile, Role::Client, &doc)?,
        ValidatedAsset::toml(BINDINGS_FILE, AssetKind::Profile, Role::Client, &bindings)?,
        ValidatedAsset::toml(MESSAGES_FILE, AssetKind::Profile, Role::Client, &messages)?,
    ])
}

fn table_ids(bytes: &[u8]) -> FormatResult<BTreeSet<i64>> {
    let doc: Table = toml::from_slice(bytes)?;
    Ok(doc
        .get("row")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| row.get("id").and_then(Value::as_integer))
        .collect())
}

fn group_mut<'a>(doc: &'a mut Table, group: &str) -> FormatResult<&'a mut Table> {
    doc.entry(group.to_owned())
        .or_insert_with(|| Value::Table(Table::new()))
        .as_table_mut()
        .ok_or_else(|| format!("expected controls group {group}").into())
}

pub(crate) fn labels() -> FormatResult<BTreeMap<String, String>> {
    let labels: BTreeMap<String, String> = toml::from_str(include_str!("controls/labels.toml"))?;
    Ok(labels
        .into_iter()
        .map(|(id, label)| (id.replace(':', "."), label))
        .collect())
}

pub(crate) fn command_labels() -> FormatResult<BTreeMap<String, String>> {
    Ok(toml::from_str(include_str!("controls/command-labels.toml"))?)
}

#[derive(Serialize)]
struct Form {
    id: u32,
    // TBL-020 uses an absent TOML cell to encode null in the compiled table.
    #[serde(skip_serializing_if = "Option::is_none")]
    look: Option<u32>,
    speed: u32,
    #[serde(flatten)]
    skill: Table,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    siege: Option<Siege>,
}

#[derive(Serialize)]
struct Siege {
    camera_max: u32,
    turn_probe: f64,
    platform: bool,
    move_locked: bool,
    turn_locked: bool,
    disabled: Vec<&'static str>,
}

fn write_forms(
    table: &StockTable,
    looks: Option<&BTreeSet<i64>>,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<()> {
    let mut forms = Vec::with_capacity(table.rows.len());
    for (&id, cells) in &table.rows {
        let (Some(Cell::I32(look)), Some(Cell::I32(speed))) = (cells.get(4), cells.get(8)) else {
            return Err("MAP-232: transformation look and speed must be signed integers".into());
        };
        let converted_look = u32::try_from(*look)
            .ok()
            .filter(|look| looks.is_some_and(|looks| looks.contains(&i64::from(*look))));
        if converted_look.is_none() {
            warn(
                report,
                FORMS_SOURCE,
                format!("MAP-232: form {id} uses null because look {look} has no converted row"),
            );
        }
        let clamped = (*speed).clamp(0, 50);
        if *speed != clamped {
            warn(
                report,
                FORMS_SOURCE,
                format!("MAP-232: form {id} speed clamped to the engine range"),
            );
        }
        let siege = match *look {
            30010 | 30040 | 30050 | 30060 | 30061 => {
                let locked = *look == 30061;
                let mut disabled = vec!["toggle_run", "auto_attack", "target_nearest_enemy"];
                if locked {
                    disabled.push("auto_run");
                }
                Some(Siege {
                    camera_max: if *look >= 30060 { 30 } else { 20 },
                    turn_probe: if *look == 30060 { 0.5 } else { 1.0 },
                    platform: true,
                    move_locked: locked,
                    turn_locked: locked,
                    disabled,
                })
            }
            _ => None,
        };
        let mut skill = Table::new();
        if siege.is_some() {
            skill.insert("siege".into(), true.into());
        }
        if cells.len() >= 29 {
            use super::skill_tables::{catalog, number};
            let n = |column| number(Some(cells), column).unwrap_or_default();
            let scale = n(4) as f64 / 100.0;
            if !(0.1..=10.0).contains(&scale) || !(0..=255).contains(&n(29)) {
                warn(
                    report,
                    FORMS_SOURCE,
                    format!("SKS-010: form {id} omitted: scale or nation out of range"),
                );
                continue;
            }
            let grow_from = if matches!(look, 30060 | 30061) { 0.2 } else { 0.4 };
            skill.extend([
                ("scale".into(), scale.into()),
                ("grow_from".into(), grow_from.into()),
                ("grow_rate".into(), (scale - grow_from).abs().into()),
                (
                    "skill_mode".into(),
                    if n(23) == 0 { "listed" } else { "all" }.into(),
                ),
                ("keep_animations".into(), (n(23) == 3).into()),
                ("uninterruptible".into(), (n(25) != 0).into()),
                (
                    "clears_statuses".into(),
                    (n(21) == 2 && !matches!(id, 120021 | 120022 | 220021 | 220022)).into(),
                ),
                ("nation".into(), n(29).into()),
            ]);
            for (name, column) in [("right_hand", 27), ("left_hand", 28)] {
                if n(column) != 0 {
                    skill.insert(name.into(), n(column).into());
                }
            }
            if n(24) != 0 {
                let classes: Vec<Value> = [1000, 100, 10, 1]
                    .into_iter()
                    .enumerate()
                    .filter(|&(_, divisor)| n(22) / divisor % 10 == 1)
                    .flat_map(|(family, _)| {
                        (1..=2).flat_map(move |nation| catalog::classes(nation, family as u32))
                    })
                    .map(Value::from)
                    .collect();
                skill.insert("classes".into(), classes.into());
            }
        }
        forms.push(Form {
            id,
            look: converted_look,
            speed: u32::try_from(clamped)?,
            skill,
            siege,
        });
    }
    package.add(vec![ValidatedAsset::toml(
        FORMS,
        AssetKind::Table,
        Role::Both,
        &BTreeMap::from([("row", forms)]),
    )?])
}

fn warn(report: &mut Report, file: &str, reason: String) {
    report.warnings.insert(Warning {
        file: file.into(),
        class: WarningClass::KnownDefect,
        reason,
    });
}

// Stock row placeholders required by MAP-233 and MAP-456.
pub(crate) fn text_arguments(id: u32) -> Option<(&'static [&'static str], &'static [&'static str])> {
    Some(match id {
        3002 => (&["%s"], &["name"]),
        7632 => (&["%d"], &["seconds"]),
        7441 => (&["%.1f", "%.3f"], &["fps", "version"]),
        3001 | 3003 | 6116 | 1914 | 7634 | 7633 | 10431 => (&[], &[]),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_formats::table::{NoResolver, SourceOptions, compile_with_schema};
    use ko_formats::tbl::Column;

    // KOP-096 (Q-1292): the auto-attack texts print in the stock colours.
    // KOP-040 (INP-085, Q-1541): the stock chase waits for the swing interval.
    #[test]
    fn q_1541_chase_waits_for_the_swing() {
        let doc: Table = toml::from_str(include_str!("controls/controls.toml")).unwrap();
        assert_eq!(doc["controls"]["chase_after_swing"].as_bool(), Some(true));
    }

    // KOP-040 (INP-063, Q-1290): the stock swing test, accepted by the engine's declaration.
    #[test]
    fn kop_040_attack_facing_dot_q_1290() {
        let doc: Table = toml::from_str(include_str!("controls/controls.toml")).unwrap();
        let value = &doc["controls"]["attack_facing_dot"];
        assert_eq!(value.as_float(), Some(0.7));
        let schema = cs_profile::engine::profile_schema().unwrap();
        let entry = schema.entry("controls.attack_facing_dot").unwrap();
        entry.ty.from_toml(value).unwrap();
    }

    #[test]
    fn kop_096_attack_message_colours() {
        let messages: Table = toml::from_str(include_str!("controls/messages.toml")).unwrap();
        for (role, colour) in [
            ("attack_start", 0xff00ffff_u32),
            ("attack_stop", 0xff00ffff),
            ("attack_unreachable", 0xffffff00),
        ] {
            assert_eq!(
                messages[role]["colour"].as_integer(),
                Some(i64::from(colour)),
                "{role}"
            );
        }
    }

    #[test]
    fn t_kop_11_map_232_forms_compile_with_engine_schema() {
        let table = StockTable {
            columns: vec![Column::I32; 9],
            rows: [30010, 30040, 30050, 30060, 30061, 12, 13]
                .into_iter()
                .enumerate()
                .map(|(i, look)| {
                    let id = i as u32 + 42;
                    let mut row = (0..9).map(|_| Cell::I32(0)).collect::<Vec<_>>();
                    row[0] = Cell::U32(id);
                    row[4] = Cell::I32(look);
                    row[8] = Cell::I32(if look == 30010 { 70 } else { 0 });
                    (id, row)
                })
                .collect(),
            row_order: Vec::new(),
            duplicate_rows: 0,
            trailing_bytes: 0,
        };
        let mut package = Package::default();
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        let looks = BTreeSet::from([30010, 30040, 30050, 30060, 30061, 12]);
        write_forms(&table, Some(&looks), &mut report, &mut package).unwrap();
        let source = package.asset(&FORMS.parse().unwrap()).unwrap();
        let schemas = cs_profile::engine::engine_tables().unwrap();
        let schema = schemas.get("forms").unwrap();
        let compiled = compile_with_schema(
            schema,
            FORMS,
            &source.bytes,
            &NoResolver,
            &SourceOptions::default(),
        )
        .unwrap();
        assert_eq!(compiled.rows, 7);
        let compiled = cs_formats::table::Table::from_bytes(&compiled.bytes).unwrap();
        assert!(matches!(
            compiled.value_by_name(6, "look"),
            Some(cs_formats::table::Value::Null)
        ));
        assert_eq!(report.warnings.len(), 2);
        assert!(report.warnings.iter().any(|warning| {
            warning.file == FORMS_SOURCE
                && warning.reason == "MAP-232: form 48 uses null because look 13 has no converted row"
        }));
        let doc: Table = toml::from_slice(&source.bytes).unwrap();
        let rows = doc["row"].as_array().unwrap();
        for row in &rows[..5] {
            assert_eq!(row["siege"].as_bool(), Some(true));
        }
        for row in &rows[5..] {
            assert!(row.get("siege").is_none());
        }
        assert_eq!(rows[0]["speed"], Value::from(50));
        assert_eq!(rows[0]["camera_max"], Value::from(20));
        assert_eq!(rows[0]["platform"], Value::from(true));
        assert_eq!(rows[3]["camera_max"], Value::from(30));
        assert_eq!(rows[3]["turn_probe"], Value::from(0.5));
        assert_eq!(rows[4]["move_locked"], Value::from(true));
        assert_eq!(rows[4]["turn_locked"], Value::from(true));
        assert!(
            rows[4]["disabled"]
                .as_array()
                .unwrap()
                .contains(&Value::from("auto_run"))
        );
        assert!(rows[5].get("platform").is_none());
    }

    /// MAP-234 (KOP-040): the move marker and aim circle name the `fx.tbl` rows of their bundles, the platform zones
    /// are the zone rows of zone 30 and the indoor zones those whose terrain is under `N3Indoor\`; the NPC types
    /// are the server export's. A stock table and a zone table go through the stock readers.
    #[test]
    fn map_234_marker_effects_platform_and_indoor_zones() {
        use crate::test_support::{Client, Parsed, tbl, text};
        use ko_formats::{tbl::Column as C, zones::ZONE_COLUMNS};

        let zones = |rows: &[(u32, &str)]| {
            let rows: Vec<Vec<Cell>> = rows
                .iter()
                .map(|&(id, terrain)| {
                    ZONE_COLUMNS
                        .iter()
                        .enumerate()
                        .map(|(index, column)| match (index, column) {
                            (0, _) => Cell::U32(id),
                            (1, _) => text(terrain),
                            (_, C::String) => text(" "),
                            (_, C::F32) => Cell::F32(1.0),
                            (_, C::I32) => Cell::I32(0),
                            (_, C::U32) => Cell::U32(0),
                            (_, other) => panic!("zone column {other:?}"),
                        })
                        .collect()
                })
                .collect();
            tbl(&ZONE_COLUMNS, &rows)
        };
        let fx = |rows: &[(u32, &str)]| {
            let rows: Vec<_> = rows
                .iter()
                .map(|&(id, bundle)| vec![Cell::U32(id), text(""), text(bundle), Cell::I32(0), Cell::U8(0)])
                .collect();
            tbl(&[C::U32, C::String, C::String, C::I32, C::U8], &rows)
        };
        let run = |marker: &str| {
            let client = Client::new();
            client.file(
                "data/zones.tbl",
                zones(&[
                    (101, "zone\\a.gtd"),
                    (301, "zone\\b.gtd"),
                    (302, "zone\\c.gtd"),
                    (2000, "N3Indoor\\inside.gtd"),
                    (2010, "N3Indoor\\dropped.gtd"),
                ]),
            );
            client.file(
                effects_table::STOCK,
                fx(&[(30001, marker), (30002, "FX\\Zone_Pointer.fxb")]),
            );
            let index = client.index();
            let mut parsed = Parsed::default();
            parsed.read(&index, &effects_table::TableFormat, effects_table::STOCK);
            let options = Default::default();
            let texture_uses = BTreeMap::new();
            let context = ConversionContext {
                index: &index,
                parsed: &parsed.0,
                texture_uses: &texture_uses,
                options: &options,
                package: None,
                unresolved: None,
            };
            let mut report = Report::new(Default::default(), Default::default(), Default::default());
            report.full_client = true;
            let sources = Sources::load(&index, &mut report);
            let mut package = Package::default();
            let ids = [101, 301, 302, 2000].map(|id| Table::from_iter([("id".into(), Value::from(id))]));
            package
                .add(vec![
                    ValidatedAsset::toml(
                        "tables/zones.toml",
                        AssetKind::Table,
                        Role::Both,
                        &Table::from_iter([("row".into(), Value::try_from(ids).unwrap())]),
                    )
                    .unwrap(),
                    ValidatedAsset::toml(
                        registry::ASSET_ID,
                        AssetKind::Profile,
                        Role::Client,
                        &Table::new(),
                    )
                    .unwrap(),
                ])
                .unwrap();
            let effects = BTreeSet::from([30001, 30002]);
            write(&sources, &context, Some(&effects), &mut report, &mut package).unwrap();
            let doc: Table =
                toml::from_slice(&package.asset(&CONTROLS_FILE.parse().unwrap()).unwrap().bytes).unwrap();
            (doc, report)
        };
        let (doc, report) = run("fx\\Target_Pointer.fxb");
        assert_eq!(doc["controls"]["move_marker"].as_integer(), Some(30001));
        assert_eq!(doc["aim"]["circle_effect"].as_integer(), Some(30002));
        assert_eq!(doc["move"]["platform_zones"], Value::from(vec![301, 302]));
        assert_eq!(doc["move"]["indoor"]["zones"], Value::from(vec![2000]));
        assert_eq!(doc["targeting"]["nearest_npc_exclude"], Value::from(vec![14, 15]));
        assert_eq!(doc["interact"]["confirm"][0]["types"], Value::from(vec![53]));
        assert!(
            !report
                .warnings
                .iter()
                .any(|warning| warning.reason.starts_with("MAP-234"))
        );
        // A row naming another bundle leaves the key at none and is reported.
        let (doc, report) = run("fx\\other.fxb");
        assert!(doc["controls"].get("move_marker").is_none());
        assert_eq!(doc["aim"]["circle_effect"].as_integer(), Some(30002));
        assert!(report.warnings.iter().any(|warning| {
            warning.reason == "MAP-234: controls.move_marker has no matching converted effect row"
        }));
    }

    // MAP-533 (51n §1.4) and MAP-532: a form's `grow_rate` is |scale - grow_from| (the stock client finishes every
    // change in 1 s; the size statuses' `scale_rate` is `map_480_to_527_synthetic_skill_rows`'); a form whose type-6
    // column 23 is 0 lists its skills. Synthetic `skill_magic_6` rows (51g §2.12) go through the forms writer and the engine's table schema.
    #[test]
    fn map_532_533_form_skill_lists_and_growth_rates() {
        // (id, look, scale column 4 in hundredths, column 23).
        let forms = [(42_u32, 12, 150, 0), (43, 30060, 100, 1), (44, 13, 40, 3)];
        let table = StockTable {
            columns: vec![Column::I32; 29],
            rows: forms
                .into_iter()
                .map(|(id, look, scale, column_23)| {
                    let mut row = (0..29).map(|_| Cell::I32(0)).collect::<Vec<_>>();
                    row[0] = Cell::U32(id);
                    row[3] = Cell::I32(scale);
                    row[4] = Cell::I32(look);
                    row[22] = Cell::I32(column_23);
                    (id, row)
                })
                .collect(),
            row_order: Vec::new(),
            duplicate_rows: 0,
            trailing_bytes: 0,
        };
        let mut package = Package::default();
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        let looks = BTreeSet::from([12, 13, 30060]);
        write_forms(&table, Some(&looks), &mut report, &mut package).unwrap();
        let source = package.asset(&FORMS.parse().unwrap()).unwrap();
        let schemas = cs_profile::engine::engine_tables().unwrap();
        compile_with_schema(
            schemas.get("forms").unwrap(),
            FORMS,
            &source.bytes,
            &NoResolver,
            &SourceOptions::default(),
        )
        .unwrap();
        let doc: Table = toml::from_slice(&source.bytes).unwrap();
        let rows = doc["row"].as_array().unwrap();
        let close = |value: &Value, expected: f64| (value.as_float().unwrap() - expected).abs() < 1e-9;
        // Look 12: from 0.4 to 1.5; the ladder look 30060: from 0.2 to 1.0; look 13: from 0.4 down to 0.4.
        for (row, (scale, from, rate, mode)) in rows.iter().zip([
            (1.5, 0.4, 1.1, "listed"),
            (1.0, 0.2, 0.8, "all"),
            (0.4, 0.4, 0.0, "all"),
        ]) {
            assert!(close(&row["scale"], scale), "{row:?}");
            assert!(close(&row["grow_from"], from), "{row:?}");
            assert!(close(&row["grow_rate"], rate), "{row:?}");
            assert_eq!(row["skill_mode"].as_str(), Some(mode), "{row:?}");
        }
    }

    // MAP-461 (KOP-091): the converted `screenshot` binding is NumpadSubtract.
    #[test]
    fn map_461_screenshot_binding() {
        let bindings: Table = toml::from_str(include_str!("controls/bindings.toml")).unwrap();
        let rows: Vec<_> = bindings["bind"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["action"].as_str() == Some("screenshot"))
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["keys"], Value::from(vec!["NumpadSubtract"]));
    }

    // MAP-588 and MAP-589: the sub task bar's mail and chat-room buttons, L for the mail window and left Alt holding
    // the zone 710 ladder.
    #[test]
    fn map_588_589_mail_room_and_ladder_controls() {
        let helper: Table = toml::from_str(include_str!("helper/helper.toml")).unwrap();
        let buttons = helper["hlp"]["subbar"]["buttons"].as_array().unwrap();
        let button = |control: &str| {
            let row = buttons
                .iter()
                .find(|row| row["control"].as_str() == Some(control))
                .unwrap();
            (row["action"].as_str().unwrap(), row["arg"].as_str().unwrap())
        };
        assert_eq!(button("btn_mail"), ("window_open", "mail"));
        assert_eq!(button("btn_chat_creat"), ("social", "room_create"));
        let bindings: Table = toml::from_str(include_str!("controls/bindings.toml")).unwrap();
        let keys = |action: &str| {
            bindings["bind"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["action"].as_str() == Some(action))
                .map(|row| row["keys"].clone())
        };
        assert_eq!(keys("window:mail"), Some(Value::from(vec!["KeyL"])));
        assert_eq!(keys("ranking.ladder"), Some(Value::from(vec!["AltLeft"])));
    }

    // MAP-754 (amends KOP-091): P toggles the familiar window; left Alt with 1 to 0 uses familiar bar slots 1 to 10.
    #[test]
    fn map_754_familiar_keys() {
        let bindings: Table = toml::from_str(include_str!("controls/bindings.toml")).unwrap();
        let keys = |action: &str| {
            bindings["bind"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["action"].as_str() == Some(action))
                .map(|row| row["keys"].clone())
                .unwrap_or_else(|| panic!("{action}"))
        };
        assert_eq!(keys("window:familiar"), Value::from(vec!["KeyP"]));
        for slot in 1..=10 {
            let digit = slot % 10;
            assert_eq!(
                keys(&format!("familiar_bar:{slot}")),
                Value::from(vec![format!("AltLeft+Digit{digit}")]),
                "{slot}"
            );
        }
    }

    /// The written controls profile's bindings, by action, as chord strings in file order.
    fn bindings() -> BTreeMap<String, (Vec<String>, Vec<String>)> {
        let (_, profile) = crate::profile::helper::tests::written_hud_profile();
        profile
            .front_data()
            .bindings
            .as_ref()
            .expect("bindings file loaded")
            .iter()
            .map(|binding| {
                (
                    binding.action.clone(),
                    (
                        binding.keys.iter().map(ToString::to_string).collect(),
                        binding
                            .unless
                            .iter()
                            .map(|modifier| format!("{modifier:?}"))
                            .collect(),
                    ),
                )
            })
            .collect()
    }

    /// KOP-091, KOP-087 and KOP-271 (51i §2.3): the bindings file, read back through the pinned loader, binds each
    /// listed action to the stock keys; F1 to F8 yield to Alt and 9 and 0 to the left Alt. KOP-146 and KOP-147: the
    /// file replaces the engine defaults, so the statistics overlay is unbound and screenshots are NumpadSubtract;
    /// F12 (video recording, KOP-099) is bound to nothing.
    #[test]
    fn kop_091_kop_087_kop_146_kop_147_kop_271_bindings() {
        let bindings = bindings();
        let keys = |action: &str| -> Vec<String> {
            bindings
                .get(action)
                .unwrap_or_else(|| panic!("{action} is not bound"))
                .0
                .clone()
        };
        for (action, expected) in [
            ("move_forward", &["KeyW", "ArrowUp"][..]),
            ("move_back", &["KeyS", "ArrowDown"]),
            ("turn_left", &["KeyA", "ArrowLeft"]),
            ("turn_right", &["KeyD", "ArrowRight"]),
            ("auto_run", &["KeyE"]),
            ("toggle_run", &["KeyT"]),
            ("sit", &["KeyC"]),
            ("auto_attack", &["KeyR"]),
            ("target_nearest_enemy", &["KeyZ"]),
            ("target_nearest_party", &["KeyX"]),
            ("target_nearest_npc", &["KeyB"]),
            ("target_next_party", &["Tab"]),
            ("hotkey_page_prev", &["PageUp"]),
            ("hotkey_page_next", &["PageDown"]),
            ("next_view", &["F9"]),
            ("pitch_down", &["Home"]),
            ("pitch_up", &["End"]),
            ("hide_all", &["ShiftLeft+KeyC"]),
            ("chat_insert_target", &["F11"]),
            ("screenshot", &["NumpadSubtract"]),
            ("escape", &["Escape"]),
            ("gm_turbo", &["KeyQ"]),
            ("gm_cursor", &["ShiftLeft+KeyG"]),
            ("hud.chat_focus", &["Enter", "NumpadEnter"]),
            ("hud.chat_view", &["Digit9"]),
            ("hud.info_view", &["Digit0"]),
            ("hud.minimap", &["KeyN"]),
            ("hud.names", &["KeyO"]),
            ("hud.world_map", &["KeyM"]),
            ("window:inventory", &["KeyI"]),
            ("window:status", &["KeyU"]),
            ("window:skills", &["KeyK"]),
            ("window:command_list", &["KeyH"]),
            ("window:mail", &["KeyL"]),
            ("window:helper", &["F10"]),
            ("window:familiar", &["KeyP"]),
            ("wkc.war_map", &["Comma"]),
        ] {
            assert_eq!(keys(action), expected, "{action}");
        }
        for n in 1..=8 {
            assert_eq!(keys(&format!("hotkey:{n}")), [format!("Digit{n}")]);
            assert_eq!(keys(&format!("hotkey_page:{n}")), [format!("F{n}")]);
            assert_eq!(bindings[&format!("hotkey_page:{n}")].1, ["Alt"]);
        }
        for n in 1..=10 {
            assert_eq!(
                keys(&format!("familiar_bar:{n}")),
                [format!("AltLeft+Digit{}", n % 10)]
            );
        }
        for action in ["hud.chat_view", "hud.info_view"] {
            assert_eq!(bindings[action].1, ["AltLeft"], "{action}");
        }
        for action in ["stats_overlay", "stats_page"] {
            assert!(!bindings.contains_key(action), "{action}");
        }
        assert!(
            bindings
                .values()
                .all(|(keys, _)| keys.iter().all(|key| !key.ends_with("F12"))),
        );
    }

    /// KOP-096: the control message roles' texts and colours, through the pinned loader (white where unlisted).
    #[test]
    fn kop_096_control_message_roles() {
        let (_, profile) = crate::profile::helper::tests::written_hud_profile();
        for (role, text, colour, arguments) in [
            ("attack_start", "ko.text.3002", 0xff00_ffff_u32, &["name"][..]),
            ("attack_stop", "ko.text.3003", 0xff00_ffff, &[]),
            ("attack_unreachable", "ko.text.3001", 0xffff_ff00, &[]),
            ("too_far_npc", "ko.text.6116", 0xffff_8080, &[]),
            ("too_far_object", "ko.text.1914", 0xffff_8080, &[]),
            ("exit_in_battle", "ko.text.7634", 0xffff_0000, &[]),
            ("exit_countdown", "ko.text.7632", 0xffff_0000, &["seconds"]),
            ("exit_cancelled", "ko.text.7633", 0xffff_ffff, &[]),
        ] {
            let message = cs_profile::engine::controls::message(&profile, role).unwrap();
            assert_eq!(
                (message.text.as_str(), message.colour, message.arguments),
                (text, colour, arguments),
                "{role}"
            );
        }
    }
}
