use toml::Table;

use super::{list, put};

pub(super) fn family(class: u32) -> Option<(u32, u32)> {
    let nation = class / 100;
    let index = match class % 100 {
        base @ 1..=4 => base - 1,
        specialty @ 5..=12 => (specialty - 5) / 2,
        _ => return None,
    };
    matches!(nation, 1 | 2).then_some((nation, index))
}

pub(in crate::profile) fn classes(nation: u32, index: u32) -> [u32; 3] {
    let base = nation * 100;
    [base + index + 1, base + index * 2 + 5, base + index * 2 + 6]
}

pub(super) fn class_rows() -> Vec<Table> {
    let base = [1420, 1418, 1421, 1417];
    [
        ([1409, 1411, 1412, 1414, 1416, 1413, 1415, 1410], 1),
        ([1402, 1407, 1408, 1401, 1406, 1405, 1403, 1404], 2),
    ]
    .into_iter()
    .flat_map(|(specialties, nation)| {
        base.into_iter()
            .chain(specialties)
            .enumerate()
            .map(move |(index, text)| {
                let id = nation * 100 + index as u32 + 1;
                Table::from_iter([
                    ("id".into(), id.into()),
                    ("name".into(), format!("ko.text.{text}").into()),
                ])
            })
    })
    .collect()
}

pub(super) fn trees() -> Vec<Table> {
    let mut rows = Vec::new();
    for class in (101..=112).chain(201..=212) {
        let (nation, index) = family(class).expect("player class");
        for k in 0..=4 {
            if (k > 0 && class % 100 <= 4) || (k == 4 && class % 2 == 1) {
                continue;
            }
            let text = if k == 0 { 6035 } else { 6035 + index * 8 + k };
            rows.push(Table::from_iter([
                ("id".into(), (class * 10 + k).into()),
                ("classes".into(), list([class])),
                ("page".into(), (if k == 0 { 0 } else { k + 4 }).into()),
                (
                    "button".into(),
                    (match k {
                        0 => 0,
                        4 => 25,
                        _ => (nation - 1) * 12 + index * 3 + k,
                    })
                    .into(),
                ),
                ("label".into(), format!("ko.text.{text}").into()),
                ("description".into(), format!("ko.text.{text}").into()),
            ]));
        }
    }
    rows
}

pub(super) fn pages() -> Vec<Table> {
    (5..=8)
        .map(|page| {
            let classes = (105..=112).chain(205..=212).filter(|c| page != 8 || c % 2 == 0);
            Table::from_iter([
                ("id".into(), page.into()),
                ("key".into(), format!("ko_page_{page}").into()),
                ("classes".into(), list(classes)),
            ])
        })
        .collect()
}

pub(super) fn changes() -> Vec<Table> {
    (1..=2)
        .flat_map(|nation| {
            (0..4).flat_map(move |family| {
                let [base, specialty, master] = classes(nation, family);
                [(base, specialty, 10, true), (specialty, master, 0, false)].map(
                    |(from, to, level, offered)| {
                        Table::from_iter([
                            ("from".into(), from.into()),
                            ("to".into(), to.into()),
                            ("level".into(), level.into()),
                            ("offered".into(), offered.into()),
                        ])
                    },
                )
            })
        })
        .collect()
}

/// MAP-499: the stun's status.
pub(super) const STUN: i64 = 603;

pub(super) fn status(id: i64) -> Option<Table> {
    let key = match id {
        3 => "ko_giant".into(),
        20 => "ko_tint_grey".into(),
        21 => "ko_tint_black".into(),
        22 => "ko_freeze".into(),
        23 => "ko_no_cooldown".into(),
        26 => "ko_no_stealth".into(),
        28 | 40 => format!("ko_speed_{id}"),
        32 => "ko_disarm".into(),
        34 => "ko_petrify".into(),
        1..=55 => format!("ko_buff_{id}"),
        91 => "ko_stealth".into(),
        92 => "ko_detect".into(),
        93 => "ko_summon".into(),
        100..=199 => format!("ko_heal_over_time_{}", id - 100),
        200..=299 => format!("ko_harm_over_time_{}", id - 200),
        300 => "ko_form".into(),
        601 => "ko_dwarf".into(),
        602 => "ko_revived".into(),
        603 => "ko_stun".into(),
        _ => return None,
    };
    let mut row = Table::from_iter([
        ("id".into(), id.into()),
        ("key".into(), key.into()),
        // MAP-499 (Q-2450): on a monster the stock server applies the hostile speed buff (type 6), the harm over time
        // and the stun; the heals over time and the other buff types change nothing there.
        ("npc_effect".into(), matches!(id, 6 | 200..=299 | STUN).into()),
        ("ends_on".into(), list(["death", "zone_change"])),
        ("repeat_friendly".into(), "refuse".into()),
        (
            "layer".into(),
            // MAP-499 (Q-1439): the stock server sends kind 3 for a hostile speed buff (buff type 6).
            (match id {
                200..=299 => 1,
                6 => 3,
                1..=55 | 601 => 2,
                _ => 0,
            })
            .into(),
        ),
    ]);
    match id {
        3 | 601 => {
            put(&mut row, "slot", 3);
            put(&mut row, "scale", if id == 3 { 2.0 } else { 0.5 });
            put(&mut row, "scale_rate", if id == 3 { 1.0 } else { 0.5 });
        }
        20 | 21 => {
            put(
                &mut row,
                "tint",
                if id == 20 { 0xb4c8c8c8_i64 } else { 0xb4000000_i64 },
            );
            put(&mut row, "tint_fade", 90.0);
            put(&mut row, "hide_others", true);
        }
        22 | 34 => put(
            &mut row,
            "start_message",
            if id == 22 {
                "ko.extra.frozen"
            } else {
                "ko.extra.petrified"
            },
        ),
        32 => put(&mut row, "hide_hands", true),
        // MAP-499 row 91 (MAP-519, MAP-520; Q-1607): stealth also ends when a player it may be attacked by strikes
        // it or hits it with a type 1–3 skill.
        91 => put(
            &mut row,
            "ends_on",
            list(["death", "zone_change", "attack", "cast", "struck"]),
        ),
        92 => put(&mut row, "detect_range", 30.0),
        100..=299 => {
            put(&mut row, "slot", id / 100 * 100);
            put(&mut row, "max_instances", 20);
            if id >= 200 {
                put(&mut row, "repeat", "separate");
                put(&mut row, "repeat_friendly", "separate");
            }
        }
        300 => put(&mut row, "repeat_friendly", "replace"),
        602 => {
            put(&mut row, "flicker", 0.7);
            put(&mut row, "cancellable", "never");
        }
        _ => {}
    }
    let state = match id {
        20 | 21 => Some("blind"),
        22 | 34 | 603 => Some("stunned"),
        23 => Some("no_cooldown"),
        26 => Some("blocks_stealth"),
        32 => Some("disarmed"),
        91 => Some("stealth"),
        92 => Some("detect"),
        _ => None,
    };
    if let Some(state) = state {
        put(&mut row, "states", list([state]));
    }
    put(&mut row, "visible", matches!(id, 3 | 22 | 32 | 34 | 601..=603));
    put(&mut row, "shown", !matches!(id, 602 | 603));
    Some(row)
}
