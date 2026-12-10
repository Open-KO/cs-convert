//! MAP-490–498 and MAP-508.

use toml::{Table, Value};

use super::{Detail, number, put};

pub(super) fn convert(id: u32, kind: i64, detail: &Detail<'_>, moral: i64) -> Vec<Table> {
    let n = |name, column, default| detail.number(name, column, default);
    let c = |column| detail.client(column);
    let mut row = Table::new();
    let mut revived = false;
    let effect = match kind {
        1 | 2 => {
            let hit_kind = if kind == 1 {
                n("Type", 2, 0)
            } else {
                n("HitType", 0, 0)
            };
            let amount = n("AddDamage", if kind == 1 { 0 } else { 4 }, 0);
            put(&mut row, "amount", amount);
            put(
                &mut row,
                "percent",
                if kind == 1 { n("Hit", 4, 100) } else { amount },
            );
            put(&mut row, "hit_percent", n("HitRate", 3, 100));
            put(
                &mut row,
                "hit_mode",
                if hit_kind == 0 { "relative" } else { "absolute" },
            );
            if kind == 2 {
                put(&mut row, "ko_hit_kind", hit_kind);
            }
            "strike"
        }
        3 => {
            let damage_kind = n("DirectType", 3, 0);
            let amount = n("FirstDamage", 4, 0);
            let total = n("TimeDamage", 5, 0);
            let duration = n("Duration", 6, 0);
            let helpful = amount > 0 || (amount == 0 && total > 0);
            put(&mut row, "amount", amount);
            put(&mut row, "element", n("Attribute", 7, 0));
            put(&mut row, "beneficial", helpful);
            put(&mut row, "radius", area_radius(n("Radius", 2, 0), id));
            put(
                &mut row,
                "ko_flat",
                id >= 400000 || (duration > 0 && damage_kind != 1),
            );
            if duration != 0 {
                put(&mut row, "duration", duration as f64);
                put(&mut row, "total", total);
                put(&mut row, "status", if helpful { 100 } else { 200 } + damage_kind);
                "over_time"
            } else {
                match damage_kind {
                    1 => "spell",
                    2 | 3 => {
                        put(&mut row, "stat", "mp");
                        "spell"
                    }
                    4 => "wear",
                    _ => return vec![],
                }
            }
        }
        4 => {
            let buff = n("BuffType", 2, 0);
            if buff == 0 {
                return vec![];
            }
            put(&mut row, "status", if id == 490035 { 601 } else { buff });
            put(&mut row, "duration", n("Duration", 4, 0) as f64);
            put(&mut row, "radius", area_radius(n("Radius", 3, 0), id));
            let colour = |field, column, default| {
                number(detail.client, column).unwrap_or_else(|| n(field, 0, default))
            };
            let helpful = match buff {
                1 => colour("MaxHP", 11, 0) > 0 || c(12) > 100 || c(13) > 0 || c(14) > 100,
                2 => colour("AC", 7, 0) > 0 || c(8) > 100,
                4 => colour("Attack", 9, 100) > 100,
                6 => colour("Speed", 6, 100) > 100,
                7 => ["Str", "Sta", "Dex", "Intel", "Cha"]
                    .into_iter()
                    .enumerate()
                    .any(|(index, field)| colour(field, 15 + index, 0) > 0),
                8 => ["FireR", "ColdR", "LightningR", "MagicR", "DiseaseR", "PoisonR"]
                    .into_iter()
                    .enumerate()
                    .any(|(index, field)| colour(field, 20 + index, 0) > 0),
                3 | 11..=19 | 23 | 25 | 27..=31 | 33 | 35 | 36 | 38 | 91..=93 => true,
                _ => false,
            };
            put(&mut row, "beneficial", helpful);
            let mut mods = Vec::new();
            let mut modifier = |value: &str, add: i64, percent: i64| {
                mods.push(Value::Table(Table::from_iter([
                    ("value".into(), value.into()),
                    ("add".into(), add.into()),
                    ("percent".into(), percent.into()),
                ])));
            };
            match buff {
                1 => modifier("hp_max", n("MaxHP", 11, 0), 100),
                2 => modifier("defence", n("AC", 7, 0), 100),
                // MAP-493: the separate neutral value KOP-162 scales during derivation.
                4 => modifier("ko_attack_percent", 0, n("Attack", 9, 100)),
                7 => {
                    for (index, (stat, field)) in [
                        ("base.str", "Str"),
                        ("base.sta", "Sta"),
                        ("base.dex", "Dex"),
                        ("base.int", "Intel"),
                        ("base.cha", "Cha"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        modifier(stat, n(field, 15 + index, 0), 100);
                    }
                }
                8 => {
                    for (index, (stat, field)) in [
                        ("res_fire", "FireR"),
                        ("res_cold", "ColdR"),
                        ("res_lightning", "LightningR"),
                        ("res_magic", "MagicR"),
                        ("res_curse", "DiseaseR"),
                        ("res_poison", "PoisonR"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        modifier(stat, n(field, 20 + index, 0), 100);
                    }
                }
                9 => {
                    modifier("accuracy", 0, n("HitRate", 0, 100));
                    modifier("evasion", 0, n("AvoidRate", 0, 100));
                }
                _ => {}
            }
            // MAP-493: type 5 is the attack-speed buff; type 6 carries no attack_speed (Q-1116, Q-1133).
            if buff == 5 && n("AttackSpeed", 5, 100) != 100 {
                modifier("attack_speed", 0, n("AttackSpeed", 5, 100));
            }
            if matches!(buff, 6 | 28 | 40) {
                modifier("move_speed", 0, n("Speed", 6, 100));
            }
            // MAP-493 (Q-1133): while a slow holds, its percent alone is the move factor (SKS-057 `override`).
            if matches!(buff, 28 | 40)
                && let Some(Value::Table(slow)) = mods.last_mut()
            {
                slow.insert("override".into(), true.into());
            }
            put(&mut row, "mods", mods);
            if buff == 10 {
                // MAP-493: `MagicAttack`, else client type-4 column 10, else 100; KOP-167 computes the mod.
                put(
                    &mut row,
                    "ko_magic_attack",
                    n("MagicAttack", 10, 100).clamp(0, 255),
                );
            }
            "status"
        }
        5 => match n("Type", 0, 0) {
            1 => {
                put(&mut row, "cure_over_time", "only");
                "cure"
            }
            2 => {
                put(&mut row, "cure_over_time", "none");
                put(
                    &mut row,
                    "cure_statuses",
                    [1, 2, 4, 5, 6, 7, 8, 9].map(Value::from).to_vec(),
                );
                "cure"
            }
            mode @ (3 | 4) => {
                // MAP-494, MAP-536 (Q-1475): the stock server sets the maximum hp and empties mp at once.
                put(&mut row, "hp_percent", 100);
                put(&mut row, "mp_percent", 0);
                put(&mut row, "experience_percent", n("ExpRecover", 0, 0));
                put(&mut row, "min_level", 6);
                let stones = n("NeedStone", 0, 0);
                if mode == 3 && stones != 0 {
                    put(&mut row, "target_item", 379006000);
                    put(&mut row, "target_item_count", stones);
                }
                if mode == 4 {
                    put(&mut row, "affects", "self");
                }
                revived = true;
                "resurrect"
            }
            5 => {
                put(&mut row, "cure_side", "beneficial");
                put(&mut row, "cure_statuses", vec![Value::from(1)]);
                put(&mut row, "cure_max", 1);
                "cure"
            }
            _ => return vec![],
        },
        6 => {
            put(&mut row, "form", id);
            put(&mut row, "status", 300);
            put(&mut row, "duration", if c(6) == 0 { -1.0 } else { c(6) as f64 });
            "transform"
        }
        7 => {
            put(&mut row, "radius", c(2) as f64);
            "taunt"
        }
        8 => {
            let warp = match n("WarpType", 0, 0) {
                1 => "home",
                11 => "resurrect",
                12 => "to_caster",
                13 => "to_caster_any_zone",
                20 => "jump",
                _ => return vec![],
            };
            put(&mut row, "radius", n("Radius", 0, 0) as f64);
            if warp == "resurrect" {
                "resurrect"
            } else {
                put(&mut row, "warp", warp);
                "warp"
            }
        }
        9 if c(11) != 0
            && (1..=3).contains(&c(7))
            && !(c(7) == 3 && c(6) != 0)
            && !matches!(id, 500117 | 500118) =>
        {
            put(&mut row, "status", 90 + c(7));
            put(&mut row, "duration", c(11) as f64);
            "status"
        }
        _ => return vec![],
    };
    if matches!(moral, 6 | 13 | 15) && row.contains_key("radius") {
        put(&mut row, "center", "caster");
    }
    put(&mut row, "kind", effect);
    let mut rows = vec![row];
    if revived {
        rows.push(Table::from_iter([
            ("kind".into(), "status".into()),
            ("status".into(), 602.into()),
            // MAP-494 (Q-1475): the blinking lasts as long as the protection, 15 s.
            ("duration".into(), 15.0.into()),
        ]));
    }
    rows
}

pub(super) fn extend() -> Table {
    Table::from_iter([("kind".into(), "extend".into()), ("percent".into(), 100.into())])
}

fn area_radius(radius: i64, id: u32) -> f64 {
    if radius == 0 && matches!(id, 300138 | 300434 | 300341 | 301012..=301019) {
        48.0
    } else {
        radius as f64
    }
}
