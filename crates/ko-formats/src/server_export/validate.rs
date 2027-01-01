use std::collections::{BTreeMap, BTreeSet};

use super::{Cell, Finding, LEVEL_TABLE_EDITED, Row, Severity, Table, finding};

/// SVD-112 (Q-1836, Q-2652): the warning for a `K_NPCPOS` row of ActType 4 or 104, from any source.
pub const STATIONARY_ACT_TYPE: &str =
    "move type 4 has no movement in the stock server; the spawn is placed as stationary";

/// SVD-112 (Q-2652): the warning for a `K_NPCPOS` row of move type 2 or 3 without a valid path.
pub const STATIONARY_WITHOUT_PATH: &str =
    "move type requires a path of 8 × DotCnt ASCII digits; without one the spawn is placed as stationary";

/// SVD-112 (Q-2652): a zero a structure that never acts has, with the value it takes.
const ZERO_DEFAULTS: [(&str, i32); 4] = [
    ("sSize", 100),
    ("sBulk", 1),
    ("sAttackDelay", 1000),
    ("sStandtime", 1000),
];

fn integer(table: &Table, row: &Row, column: &str) -> i32 {
    match table.cell(row, column) {
        Some(Cell::Integer(value)) => *value,
        _ => unreachable!("integer schema column {column}"),
    }
}

fn text<'a>(table: &Table, row: &'a Row, column: &str) -> &'a str {
    match table.cell(row, column) {
        Some(Cell::Text(value)) => value,
        _ => unreachable!("text schema column {column}"),
    }
}

pub(super) fn domains(
    name: &str,
    table: &Table,
    row: &mut Row,
    maps: &super::MapNames<'_>,
    findings: &mut Vec<Finding>,
) -> bool {
    let mut keep = true;
    let line = row.line;
    let mut check = |column: &str, valid: bool, severity, reason: &str| {
        if !valid {
            finding(findings, severity, &table.file, line, Some(column), reason);
            keep &= severity != Severity::Error;
        }
    };
    let num = |column| integer(table, row, column);
    use Severity::{Error, Warning};
    match name {
        "K_MONSTER" | "K_NPC" => {
            for column in ["sSid", "iHpPoint"] {
                check(column, num(column) >= 1, Error, "must be at least 1");
            }
            // SVD-112 (Q-2652): a 0, as a structure that never acts (a monument, a gate) has, is a warning and takes a
            // default; below 0 is an error.
            let mut defaults = Vec::new();
            for (column, default) in ZERO_DEFAULTS {
                let value = num(column);
                check(
                    column,
                    value >= 0,
                    Error,
                    "must be at least 1 (0 takes a default)",
                );
                if value == 0 {
                    check(column, false, Warning, &format!("0 takes {default} (SVD-112)"));
                    defaults.push((column, default));
                }
            }
            // The unsigned storage types already enforce nonnegative speeds and ranges.
            check(
                "byActType",
                (0..=7).contains(&num("byActType")),
                Warning,
                "unknown act type is aggressive",
            );
            for (column, default) in defaults {
                let index = table
                    .columns
                    .iter()
                    .position(|candidate| candidate.name == column)
                    .expect("template column");
                row.cells[index] = Cell::Integer(default);
            }
        }
        "K_NPCPOS" => {
            let act = num("ActType");
            // SVD-112 (Q-1836, Q-2652): from any source, ActType 4 and 104 place a stationary spawn: the stock
            // server takes them as move type 4, for which it has no movement.
            let stationary = matches!(act, 4 | 104);
            let valid_act = matches!(act, 0..=3 | 100..=103) || stationary;
            check("ActType", valid_act, Error, "must be 0–3 or 100–103");
            check("ActType", !stationary, Warning, STATIONARY_ACT_TYPE);
            check("RegenType", num("RegenType") <= 2, Error, "must be 0–2");
            check("NumNPC", num("NumNPC") >= 1, Error, "must be at least 1");
            check("RegTime", num("RegTime") >= 0, Error, "must be nonnegative");
            if valid_act {
                let path = text(table, row, "path");
                let absent = matches!(path, "" | "NULL" | "<NULL>");
                let valid = !absent
                    && path.len() == 8 * num("DotCnt") as usize
                    && path.bytes().all(|byte| byte.is_ascii_digit());
                if matches!(act % 100, 2 | 3) {
                    // SVD-112 (Q-2652): without a valid path the spawn stands, where the stock server drops the row.
                    check("path", valid, Warning, STATIONARY_WITHOUT_PATH);
                } else if !absent && !valid {
                    check("path", false, Warning, "invalid path ignored");
                    let index = table
                        .columns
                        .iter()
                        .position(|column| column.name == "path")
                        .expect("path column");
                    row.cells[index] = Cell::Text(String::new());
                }
            }
        }
        "ZONE_INFO" => {
            check(
                "ZoneNo",
                (1..=65535).contains(&num("ZoneNo")),
                Error,
                "must be 1–65535",
            );
            // SVD-145 (Q-1995): with `--server-maps`, a map the other source supplies counts as named.
            let source = maps.find(num("ZoneNo"), line, text(table, row, "strZoneName"));
            // SVD-147 (Q-2648): a row whose map is found nowhere is kept; the conversion keeps its zone without a
            // server map where its client zone is converted, and leaves it out otherwise.
            check(
                "strZoneName",
                source != super::MapSource::None,
                Warning,
                super::NO_SERVER_MAP,
            );
        }
        "EVENT" => {
            let kind = num("Type");
            if kind != 1 {
                let reason = if kind == 3 {
                    super::TRAP_EVENT_SKIPPED
                } else {
                    "unsupported event type; row skipped"
                };
                check("Type", false, Warning, reason);
                return false;
            }
            for column in ["Exec1", "Exec2", "Exec3"] {
                check(
                    column,
                    text(table, row, column).parse::<i32>().is_ok(),
                    Error,
                    "must be a decimal integer",
                );
            }
        }
        "LEVEL_UP" => {
            check("level", num("level") >= 1, Error, "must be at least 1");
            check("Exp", num("Exp") >= 1, Error, "must be at least 1");
        }
        "COEFFICIENT" => {
            for (column, value) in table.columns.iter().zip(&row.cells) {
                if let Cell::Real(value) = value {
                    check(&column.name, *value >= 0.0, Error, "must be nonnegative");
                }
            }
        }
        "ITEM" => check("Num", num("Num") >= 1, Error, "must be at least 1"),
        _ => {}
    }
    keep
}

fn ids(table: &Table, column: &str) -> BTreeSet<i32> {
    table.rows.iter().map(|row| integer(table, row, column)).collect()
}

/// Keeps the rows `keep` accepts; the others join `rejected_rows`, which stay in `line` order.
fn retain_rows(table: &mut Table, mut keep: impl FnMut(&Table, &Row) -> bool) {
    let (rows, rejected): (Vec<_>, Vec<_>) = std::mem::take(&mut table.rows)
        .into_iter()
        .partition(|row| keep(table, row));
    table.rows = rows;
    if !rejected.is_empty() {
        table.rejected_rows.extend(rejected);
        table.rejected_rows.sort_by_key(|row| row.line);
    }
}

pub(super) fn references(tables: &mut BTreeMap<&str, Table>, findings: &mut Vec<Finding>) {
    use Severity::{Error, Warning};
    let item_ids = ids(&tables["ITEM"], "Num");
    let drop_ids = tables
        .get("K_MONSTER_ITEM")
        .map_or_else(BTreeSet::new, |table| ids(table, "sIndex"));
    let mut used_drops = BTreeSet::new();
    for name in ["K_MONSTER", "K_NPC"] {
        retain_rows(tables.get_mut(name).expect("required table"), |table, row| {
            let keep = true;
            // SVD-113 (Q-896): a missing weapon is a warning; the template and its weapon number are kept, since the
            // number only selects the look, which SVD-114 checks against the client's tables.
            for column in ["iWeapon1", "iWeapon2"] {
                let id = integer(table, row, column);
                if id != 0 && !item_ids.contains(&id) {
                    finding(
                        findings,
                        Warning,
                        &table.file,
                        row.line,
                        Some(column),
                        "weapon is absent from ITEM; template and weapon number kept",
                    );
                }
            }
            let id = integer(table, row, "sItem");
            if id != 0 {
                used_drops.insert(id);
                if !drop_ids.contains(&id) {
                    finding(
                        findings,
                        Warning,
                        &table.file,
                        row.line,
                        Some("sItem"),
                        "drop row is absent from K_MONSTER_ITEM",
                    );
                }
            }
            keep
        });
    }
    if let Some(table) = tables.get("K_MONSTER_ITEM") {
        for row in &table.rows {
            if !used_drops.contains(&integer(table, row, "sIndex")) {
                finding(
                    findings,
                    Warning,
                    &table.file,
                    row.line,
                    Some("sIndex"),
                    "drop row is unused by templates",
                );
            }
        }
    }
    let monsters = ids(&tables["K_MONSTER"], "sSid");
    let npcs = ids(&tables["K_NPC"], "sSid");
    let zones = ids(&tables["ZONE_INFO"], "ZoneNo");
    retain_rows(
        tables.get_mut("K_NPCPOS").expect("required table"),
        |table, row| {
            let (templates, reason) = if integer(table, row, "ActType") < 100 {
                (&monsters, "template is absent from K_MONSTER")
            } else {
                (&npcs, "template is absent from K_NPC")
            };
            let template_present = templates.contains(&integer(table, row, "NpcID"));
            let zone_present = zones.contains(&integer(table, row, "ZoneID"));
            if !template_present {
                finding(findings, Error, &table.file, row.line, Some("NpcID"), reason);
            }
            if !zone_present {
                finding(
                    findings,
                    Error,
                    &table.file,
                    row.line,
                    Some("ZoneID"),
                    "zone is absent from ZONE_INFO",
                );
            }
            template_present && zone_present
        },
    );
    retain_rows(tables.get_mut("EVENT").expect("required table"), |table, row| {
        let source = zones.contains(&integer(table, row, "ZoneNum"));
        let destination = text(table, row, "Exec1")
            .parse()
            .expect("validated event destination");
        // MAP-144 can use zone 71 for destination 201. The converter checks availability.
        let target = zones.contains(&destination) || (destination == 201 && zones.contains(&71));
        if !source {
            finding(
                findings,
                Warning,
                &table.file,
                row.line,
                Some("ZoneNum"),
                "event zone is absent from ZONE_INFO; row skipped",
            );
        }
        if !target {
            finding(
                findings,
                Warning,
                &table.file,
                row.line,
                Some("Exec1"),
                "destination is absent from ZONE_INFO; row skipped",
            );
        }
        source && target
    });

    let home = &tables["HOME"];
    let nations = ids(home, "Nation");
    for nation in [1, 2] {
        if !nations.contains(&nation) {
            finding(
                findings,
                Error,
                &home.file,
                1,
                Some("Nation"),
                format!("missing nation {nation}"),
            );
        }
    }
    let levels = tables.get_mut("LEVEL_UP").expect("required table");
    let present = ids(levels, "level");
    let gap = (1..)
        .find(|level| !present.contains(level))
        .expect("levels are bounded");
    retain_rows(levels, |table, row| {
        if integer(table, row, "level") < gap {
            return true;
        }
        finding(
            findings,
            Error,
            &table.file,
            row.line,
            Some("level"),
            format!("missing preceding level {gap}"),
        );
        false
    });
    // SVD-112 (Q-1127): one warning for the rows whose `Exp` is 1 or does not rise; such a table was probably
    // edited by its operator, and every kill may then raise a level.
    let mut rows: Vec<_> = levels
        .rows
        .iter()
        .map(|row| {
            (
                integer(levels, row, "level"),
                integer(levels, row, "Exp"),
                row.line,
            )
        })
        .collect();
    rows.sort_unstable();
    let mut flat = Vec::new();
    let mut previous = None;
    for &(level, exp, line) in &rows {
        if exp == 1 || previous.is_some_and(|before| exp <= before) {
            flat.push((level, line));
        }
        previous = Some(exp);
    }
    if let Some(&(_, line)) = flat.first() {
        let listed: Vec<_> = flat.iter().map(|(level, _)| level.to_string()).collect();
        finding(
            findings,
            Warning,
            &levels.file,
            line,
            Some("Exp"),
            format!(
                "{} level row(s) ask 1 experience or no more than the level before (levels {}); {LEVEL_TABLE_EDITED}",
                flat.len(),
                listed.join(", ")
            ),
        );
    }
}
