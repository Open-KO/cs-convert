//! MAP-552 "Exchange events" (Q-2074): the stock server's scripted item exchanges (`RUN_EXCHANGE n`, 51r §3.4) as
//! events of `events/global.csevt`, from the server export's `ITEM_EXCHANGE` rows (SVD-103).

use std::collections::{BTreeMap, BTreeSet};

use cs_formats::events::{Event, EventSet, GLOBAL_ID};
use ko_formats::server_export::{Cell, Table as ExportTable};
use toml::{Table as Fields, Value};

use crate::{asset::ValidatedAsset, plugin::FormatResult};

/// The first exchange event id: no stock event id reaches this range.
const BASE: u32 = 1 << 31;

/// The id of row `n`'s exchange event, X(n); its draw chain takes X(n) + 1 … + 5.
pub(super) fn exchange_event(n: i32) -> Option<u32> {
    let n = u32::try_from(n).ok()?;
    BASE.checked_add(n.checked_mul(8)?)
}

/// The row an exchange event id names, when it is X(n).
fn row_of(event: u32) -> Option<i32> {
    let offset = event.checked_sub(BASE)?;
    (offset % 8 == 0).then(|| i32::try_from(offset / 8).ok())?
}

/// One `ITEM_EXCHANGE` row as 51r §3.4 reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Exchange {
    pub flag: i32,
    /// The five input places: (item, count).
    pub inputs: [(i32, i32); 5],
    /// The five output places: (item, count, or weight for flag 101).
    pub outputs: [(i32, i32); 5],
}

impl Exchange {
    /// Row `n` of the export's `ITEM_EXCHANGE` table, when it has one.
    /// Every row of the export's exchange table, by number.
    pub(super) fn all(table: Option<&ExportTable>) -> BTreeMap<i32, Self> {
        table
            .map(|table| {
                table
                    .rows
                    .iter()
                    .filter_map(|row| match table.cell(row, "nIndex") {
                        Some(Cell::Integer(n)) => Some((*n, Self::read(table, row))),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn row(table: &ExportTable, n: i32) -> Option<Self> {
        table
            .rows
            .iter()
            .find(|row| matches!(table.cell(row, "nIndex"), Some(Cell::Integer(index)) if *index == n))
            .map(|row| Self::read(table, row))
    }

    fn read(table: &ExportTable, row: &ko_formats::server_export::Row) -> Self {
        let int = |column: &str| match table.cell(row, column) {
            Some(Cell::Integer(value)) => *value,
            _ => 0,
        };
        let places = |side: &str| {
            [1, 2, 3, 4, 5].map(|i| {
                (
                    int(&format!("n{side}ItemNum{i}")),
                    int(&format!("n{side}ItemCount{i}")),
                )
            })
        };
        Self {
            flag: int("bRandomFlag"),
            inputs: places("Origin"),
            outputs: places("Exchange"),
        }
    }
}

fn op<const N: usize>(name: &str, fields: [(&str, Value); N]) -> Fields {
    let mut output = Fields::from_iter(fields.map(|(key, value)| (key.into(), value)));
    output.insert("op".into(), name.into());
    output
}

/// 51r §3.4: for flags 1 – 100, how many of the draws 0 … flag × 1,000 select each output place (1 – 5), and the
/// number of draws. A draw is narrowed to signed 16 bits and divided by 1,000 toward zero; buckets 0 – 3 select places
/// 1 – 4, buckets 4 and 5 place 5, and other buckets nothing.
pub(super) fn draw_counts(flag: i32) -> ([i64; 5], i64) {
    let mut counts = [0; 5];
    let last = flag * 1000;
    for draw in 0..=last {
        #[allow(clippy::cast_possible_truncation)]
        let bucket = (draw as i16) / 1000;
        let place = match bucket {
            0..=3 => usize::try_from(bucket).expect("bucket checked"),
            4 | 5 => 4,
            _ => continue,
        };
        counts[place] += 1;
    }
    (counts, i64::from(last) + 1)
}

/// 51g: the item numbers that stand for gold, experience and national points, not for items.
const GOLD: i32 = 900_000_000;
const EXPERIENCE: i32 = 900_001_000;
const NATIONAL_POINTS: i32 = 900_002_000;

/// Q-2674: the item numbers that stand for other payments (ladder points, random, hunt, job change, skill and others),
/// which an exchange leaves out.
const OTHER_PAYMENTS: std::ops::RangeInclusive<i32> = 900_003_000..=900_009_000;

/// Whether `item` stands for gold, experience or national points.
fn paid_as_such(item: i32) -> bool {
    [GOLD, EXPERIENCE, NATIONAL_POINTS].contains(&item)
}

/// The action that gives `count` of `item`: gold, experience and national points as those, anything else as an item.
fn give(item: i32, count: i32) -> Fields {
    match item {
        GOLD => op("give_money", [("amount", count.into())]),
        EXPERIENCE => op("give_experience", [("amount", count.into())]),
        NATIONAL_POINTS => op("national_points", [("amount", count.into())]),
        _ => op(
            "give_item",
            [
                ("item", item.into()),
                ("count", count.into()),
                ("on_fail", "continue".into()),
            ],
        ),
    }
}

/// MAP-552 (Q-2074): row `n`'s exchange event X(n) and its draw chain, with a reason for each difference reported.
/// Gold is taken and checked as money, and gold, experience and national points are given as those (51g, Q-2674); an
/// output that stands for another payment is left out, reported.
pub(super) fn events(n: i32, row: &Exchange) -> (Vec<Event>, Vec<String>) {
    let id = exchange_event(n).expect("row checked");
    let mut reasons = Vec::new();
    let mut conditions = Vec::new();
    let mut actions = Vec::new();
    for (item, count) in row.inputs.into_iter().filter(|&(item, _)| item > 0) {
        let count = count.max(1);
        if item == GOLD {
            conditions.push(op("money", [("min", count.into())]));
            actions.push(op("take_money", [("amount", count.into())]));
            continue;
        }
        if paid_as_such(item) {
            reasons.push(format!(
                "exchange {n}: takes {item}, which stands for experience or national points, as an item"
            ));
        }
        conditions.push(op(
            "item",
            [
                ("item", item.into()),
                ("min", count.into()),
                ("areas", "bag".into()),
            ],
        ));
        actions.push(op("take_item", [("item", item.into()), ("count", count.into())]));
    }
    // 51r §3.4 (Q-2079): the outputs fit the bag together, its existing stacks counted, and one place is empty when the
    // output counts sum to at least 9,001.
    for &(item, _) in row
        .outputs
        .iter()
        .filter(|(item, _)| OTHER_PAYMENTS.contains(item))
    {
        reasons.push(format!(
            "exchange {n}: output {item} stands for no item and is left out"
        ));
    }
    let outputs = row.outputs.map(|(item, count)| {
        if OTHER_PAYMENTS.contains(&item) {
            (0, 0)
        } else {
            (item, count)
        }
    });
    let listed: Vec<_> = outputs
        .iter()
        .filter(|&&(item, _)| item > 0 && !paid_as_such(item))
        .collect();
    if !listed.is_empty() {
        let items: Vec<Value> = listed
            .iter()
            .map(|&&(item, count)| {
                Value::Table(Fields::from_iter([
                    ("item".to_owned(), item.into()),
                    ("count".to_owned(), count.max(1).into()),
                ]))
            })
            .collect();
        conditions.push(op("fits", [("items", items.into())]));
    }
    let sum: i64 = listed.iter().map(|&&(_, count)| i64::from(count)).sum();
    if sum >= 9001 {
        conditions.push(op("free_places", [("min", 1.into())]));
    }
    let mut chain = Vec::new();
    match row.flag {
        0 => actions.extend(
            outputs
                .iter()
                .filter(|&&(item, count)| item > 0 && count > 0)
                .map(|&(item, count)| give(item, count)),
        ),
        1..=101 => {
            let (counts, draws) = if row.flag == 101 {
                let weights = row.outputs.map(|(_, weight)| i64::from(weight));
                if weights.iter().any(|&weight| weight < 0) {
                    reasons.push(format!("exchange {n}: a negative weight draws nothing"));
                }
                let weights = weights.map(|weight| weight.max(0));
                let total: i64 = weights.iter().sum();
                if total > 10_000 {
                    reasons.push(format!(
                        "exchange {n}: weights total {total}, over 10,000: the inputs are taken and nothing is given"
                    ));
                } else if total < 10_000 {
                    reasons.push(format!(
                        "exchange {n}: weights total {total}, under 10,000: the rest of the draws give nothing"
                    ));
                }
                (if total > 10_000 { [0; 5] } else { weights }, 10_000)
            } else {
                draw_counts(row.flag)
            };
            let mut left = draws;
            for (place, (&(item, count), &share)) in outputs.iter().zip(&counts).enumerate() {
                if share == 0 || item <= 0 || (row.flag != 101 && count <= 0) {
                    continue;
                }
                let mut gives = vec![give(item, if row.flag == 101 { 1 } else { count })];
                if row.flag == 101 {
                    gives.push(op(
                        "set_var",
                        [
                            ("name", "session.ko.itemchange".into()),
                            ("value", i64::try_from(place + 1).expect("five").into()),
                        ],
                    ));
                }
                chain.push((share, left, gives));
                left -= share;
            }
        }
        flag => reasons.push(format!("exchange {n}: flag {flag} gives no reward")),
    }
    let mut events = Vec::new();
    let length = u32::try_from(chain.len()).expect("five");
    if length > 0 {
        actions.push(op("run", [("event", (id + 1).into())]));
    }
    events.push(Event {
        id,
        conditions,
        actions,
        otherwise: None,
    });
    for (index, (share, left, gives)) in (1..).zip(chain) {
        events.push(Event {
            id: id + index,
            conditions: vec![op(
                "random",
                [
                    ("from", 0.into()),
                    ("to", (left - 1).into()),
                    ("lt", share.into()),
                ],
            )],
            actions: gives,
            otherwise: (index < length).then_some(id + index + 1),
        });
    }
    (events, reasons)
}

/// MAP-552 (Q-2074): every exchange event the package's event sets run (`run` of X(n), from `RUN_EXCHANGE n`) is
/// added to `events/global.csevt` from `ITEM_EXCHANGE` row n; a `run` of a row the export lacks is dropped. Returns
/// each difference as (set, reason), for the report.
pub(super) fn write(
    table: Option<&ExportTable>,
    package: &mut crate::writer::Package,
) -> FormatResult<Vec<(String, String)>> {
    let rows: BTreeMap<i32, Exchange> = table
        .map(|table| {
            table
                .rows
                .iter()
                .filter_map(|row| match table.cell(row, "nIndex") {
                    Some(Cell::Integer(n)) => Some((*n, Exchange::read(table, row))),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let sets: Vec<_> = package
        .ids()
        .filter(|id| id.as_str().starts_with("events/"))
        .cloned()
        .collect();
    let mut changes = Vec::new();
    let mut named = BTreeSet::new();
    let mut rewritten = Vec::new();
    for id in sets {
        let Some(source) = package.asset(&id) else {
            continue;
        };
        let mut set = EventSet::from_slice(&source.bytes)?;
        let mut dropped = false;
        for event in &mut set.events {
            event.actions.retain(|action| {
                let Some(n) = (action.get("op").and_then(Value::as_str) == Some("run"))
                    .then(|| action.get("event").and_then(Value::as_integer))
                    .flatten()
                    .and_then(|event| u32::try_from(event).ok())
                    .and_then(row_of)
                else {
                    return true;
                };
                if rows.contains_key(&n) {
                    named.insert(n);
                    return true;
                }
                changes.push((
                    id.to_string(),
                    format!(
                        "MAP-552 (Q-2074): event {}: RUN_EXCHANGE {n} has no ITEM_EXCHANGE row; the action is dropped",
                        event.id
                    ),
                ));
                dropped = true;
                false
            });
        }
        if dropped {
            rewritten.push(ValidatedAsset::new(super::events::asset(
                id.as_str(),
                set.events,
            )?)?);
        }
    }
    for asset in rewritten {
        package.replace(asset)?;
    }
    if named.is_empty() {
        return Ok(changes);
    }
    let global: cs_pack_core::AssetId = GLOBAL_ID.parse()?;
    let mut events = match package.asset(&global) {
        Some(source) => EventSet::from_slice(&source.bytes)?.events,
        None => Vec::new(),
    };
    for n in named {
        let (exchange, reasons) = self::events(n, &rows[&n]);
        events.extend(exchange);
        changes.extend(
            reasons
                .into_iter()
                .map(|reason| (GLOBAL_ID.to_owned(), format!("MAP-552 (Q-2074): {reason}"))),
        );
    }
    let asset = ValidatedAsset::new(super::events::asset(GLOBAL_ID, events)?)?;
    if package.asset(&global).is_some() {
        package.replace(asset)?;
    } else {
        package.add(vec![asset])?;
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(flag: i32, outputs: [(i32, i32); 5]) -> Exchange {
        Exchange {
            flag,
            inputs: [(379_001_000, 3), (379_002_000, 0), (0, 5), (0, 0), (0, 0)],
            outputs,
        }
    }

    fn validated(events: Vec<Event>) -> EventSet {
        EventSet::from_slice(&super::super::events::asset(GLOBAL_ID, events).unwrap().bytes).unwrap()
    }

    /// 51r §3.4: flag 1 draws 0 … 1,000: 1,000 select place 1 and the last, 1,000, place 2. Above 32,767 a draw wraps
    /// below 0 in 16 bits: flag 40's draws 32,768 … 40,000 become −32,768 … −25,536 and select nothing; flag 100's
    /// 64,537 … 65,535 become −999 … −1, which divide to 0 and select place 1, and 65,536 … 66,535 wrap to 0 … 999.
    #[test]
    fn q_2074_draw_counts_narrow_to_16_bits() {
        assert_eq!(draw_counts(1), ([1000, 1, 0, 0, 0], 1001));
        assert_eq!(draw_counts(5), ([1000, 1000, 1000, 1000, 1001], 5001));
        assert_eq!(draw_counts(40), ([1000, 1000, 1000, 1000, 2000], 40_001));
        assert_eq!(draw_counts(100).0[0], 1000 + 999 + 1000);
    }

    /// 51g: gold is checked and taken as money, and gold, experience and national points are given as those, at
    /// counts past 16 bits; only the items must fit the bag. A flag-10 row draws its experience the same way.
    #[test]
    fn map_552_gold_experience_and_national_points_are_paid_as_such() {
        let row = Exchange {
            flag: 0,
            inputs: [(GOLD, 500_000), (379_001_000, 3), (0, 0), (0, 0), (0, 0)],
            outputs: [
                (EXPERIENCE, 1_500_000),
                (GOLD, 20_000),
                (NATIONAL_POINTS, 500),
                (389_001_000, 2),
                (0, 0),
            ],
        };
        let (paid, reasons) = events(98, &row);
        assert!(reasons.is_empty(), "{reasons:?}");
        let ops = |list: &[Fields]| -> Vec<String> {
            list.iter()
                .map(|fields| {
                    let mut fields = fields.clone();
                    let name = fields.remove("op").unwrap();
                    format!("{} {}", name.as_str().unwrap(), Value::Table(fields))
                })
                .collect()
        };
        assert_eq!(
            ops(&paid[0].conditions),
            [
                "money { min = 500000 }",
                r#"item { areas = "bag", item = 379001000, min = 3 }"#,
                "fits { items = [{ count = 2, item = 389001000 }] }",
            ]
        );
        assert_eq!(
            ops(&paid[0].actions),
            [
                "take_money { amount = 500000 }",
                "take_item { count = 3, item = 379001000 }",
                "give_experience { amount = 1500000 }",
                "give_money { amount = 20000 }",
                "national_points { amount = 500 }",
                r#"give_item { count = 2, item = 389001000, on_fail = "continue" }"#,
            ]
        );
        validated(paid);

        let drawn = Exchange {
            flag: 10,
            inputs: [(379_001_000, 1), (0, 0), (0, 0), (0, 0), (0, 0)],
            outputs: [(EXPERIENCE, 40_000_000), (0, 0), (0, 0), (0, 0), (0, 0)],
        };
        let (chain, _) = events(7, &drawn);
        assert!(
            !chain[0]
                .conditions
                .iter()
                .any(|fields| fields["op"].as_str() == Some("fits"))
        );
        assert_eq!(ops(&chain[1].actions), ["give_experience { amount = 40000000 }"]);
        validated(chain);

        // Q-2674: an output standing for another payment is left out, and reported.
        let other = Exchange {
            flag: 0,
            inputs: [(379_001_000, 1), (0, 0), (0, 0), (0, 0), (0, 0)],
            outputs: [(900_005_000, 10), (389_001_000, 1), (0, 0), (0, 0), (0, 0)],
        };
        let (given, reasons) = events(9, &other);
        assert_eq!(
            reasons,
            ["exchange 9: output 900005000 stands for no item and is left out"]
        );
        assert_eq!(
            ops(&given[0].actions),
            [
                "take_item { count = 1, item = 379001000 }",
                r#"give_item { count = 1, item = 389001000, on_fail = "continue" }"#,
            ]
        );
    }

    /// Q-2074, Q-2079: a flag-0 row checks and takes its inputs (count at least 1) and gives every output; the
    /// outputs must fit the bag together.
    #[test]
    fn q_2074_a_flag_0_exchange_gives_every_output() {
        let (events, reasons) = events(
            3,
            &row(0, [(389_001_000, 2), (0, 9), (389_002_000, 1), (0, 0), (0, 0)]),
        );
        assert!(reasons.is_empty());
        let set = validated(events);
        assert_eq!(set.events.len(), 1);
        let event = &set.events[0];
        assert_eq!(event.id, BASE + 24);
        assert_eq!(
            event.conditions,
            [
                op(
                    "item",
                    [
                        ("item", 379_001_000.into()),
                        ("min", 3.into()),
                        ("areas", "bag".into())
                    ]
                ),
                op(
                    "item",
                    [
                        ("item", 379_002_000.into()),
                        ("min", 1.into()),
                        ("areas", "bag".into())
                    ]
                ),
                op(
                    "fits",
                    [(
                        "items",
                        vec![fits_item(389_001_000, 2), fits_item(389_002_000, 1)].into()
                    )]
                ),
            ]
        );
        let ops: Vec<_> = event
            .actions
            .iter()
            .map(|action| action["op"].as_str().unwrap())
            .collect();
        assert_eq!(ops, ["take_item", "take_item", "give_item", "give_item"]);
        assert_eq!(event.actions[1]["count"].as_integer(), Some(1));
        assert_eq!(event.actions[3]["item"].as_integer(), Some(389_002_000));
    }

    /// Q-2074: a flag-101 row draws one output by weight out of 10,000, gives one and records its place; places
    /// without a weight are skipped, so later events draw from what is left. Weights under 10,000 are reported.
    #[test]
    fn q_2074_a_flag_101_exchange_is_a_weighted_draw_chain() {
        let (events, reasons) = events(
            7,
            &row(
                101,
                [
                    (389_001_000, 6000),
                    (389_002_000, 0),
                    (389_003_000, 3000),
                    (0, 500),
                    (0, 0),
                ],
            ),
        );
        assert_eq!(
            reasons,
            ["exchange 7: weights total 9500, under 10,000: the rest of the draws give nothing"]
        );
        let set = validated(events);
        let x = BASE + 56;
        assert_eq!(
            set.events.iter().map(|event| event.id).collect::<Vec<_>>(),
            [x, x + 1, x + 2]
        );
        assert_eq!(
            set.events[0].actions.last().unwrap()["event"].as_integer(),
            Some(i64::from(x + 1))
        );
        // Three outputs listed, sum under 9,001: they fit together, with no empty place required; a weight of 0
        // counts as 1.
        assert_eq!(set.events[0].conditions.len(), 3);
        assert_eq!(
            set.events[0].conditions[2],
            op(
                "fits",
                [(
                    "items",
                    vec![
                        fits_item(389_001_000, 6000),
                        fits_item(389_002_000, 1),
                        fits_item(389_003_000, 3000)
                    ]
                    .into()
                )]
            )
        );
        let first = &set.events[1];
        assert_eq!(
            first.conditions,
            [op(
                "random",
                [("from", 0.into()), ("to", 9999.into()), ("lt", 6000.into())]
            )]
        );
        assert_eq!(first.actions[0]["count"].as_integer(), Some(1));
        assert_eq!(
            first.actions[1],
            op(
                "set_var",
                [("name", "session.ko.itemchange".into()), ("value", 1.into())]
            )
        );
        assert_eq!(first.otherwise, Some(x + 2));
        let second = &set.events[2];
        assert_eq!(
            second.conditions,
            [op(
                "random",
                [("from", 0.into()), ("to", 3999.into()), ("lt", 3000.into())]
            )]
        );
        assert_eq!(second.actions[1]["value"].as_integer(), Some(3));
        assert_eq!(second.otherwise, None);
    }

    /// Q-2074: flag 101 over 10,000 takes the inputs and gives nothing; a flag above 101 likewise; both reported.
    /// A sum of output counts of at least 9,001 needs one place.
    #[test]
    fn q_2074_exchanges_that_give_nothing_are_reported() {
        let (events, reasons) = events(
            1,
            &row(
                101,
                [(389_001_000, 9000), (389_002_000, 2000), (0, 0), (0, 0), (0, 0)],
            ),
        );
        assert_eq!(
            reasons,
            ["exchange 1: weights total 11000, over 10,000: the inputs are taken and nothing is given"]
        );
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].conditions[2]["op"].as_str(), Some("fits"));
        assert_eq!(events[0].conditions[3], op("free_places", [("min", 1.into())]));
        assert!(
            events[0]
                .actions
                .iter()
                .all(|action| action["op"].as_str() == Some("take_item"))
        );
        let (events, reasons) = events_for(2, 102);
        assert_eq!(reasons, ["exchange 2: flag 102 gives no reward"]);
        assert_eq!(events.len(), 1);
    }

    fn fits_item(item: i32, count: i32) -> Value {
        Value::Table(Fields::from_iter([
            ("item".to_owned(), item.into()),
            ("count".to_owned(), count.into()),
        ]))
    }

    fn events_for(n: i32, flag: i32) -> (Vec<Event>, Vec<String>) {
        events(n, &row(flag, [(389_001_000, 1), (0, 0), (0, 0), (0, 0), (0, 0)]))
    }

    /// Q-2074: a flag of 1 – 100 draws by 51r §3.4's buckets: flag 1 gives place 1 on 1,000 of 1,001 draws and place
    /// 2 on the last.
    #[test]
    fn q_2074_a_flag_1_exchange_draws_by_buckets() {
        let (events, reasons) = events(
            4,
            &row(1, [(389_001_000, 2), (389_002_000, 5), (0, 0), (0, 0), (0, 0)]),
        );
        assert!(reasons.is_empty());
        let set = validated(events);
        assert_eq!(set.events.len(), 3);
        assert_eq!(
            set.events[1].conditions,
            [op(
                "random",
                [("from", 0.into()), ("to", 1000.into()), ("lt", 1000.into())]
            )]
        );
        assert_eq!(
            set.events[1].actions,
            [op(
                "give_item",
                [
                    ("item", 389_001_000.into()),
                    ("count", 2.into()),
                    ("on_fail", "continue".into())
                ]
            )]
        );
        assert_eq!(
            set.events[2].conditions,
            [op(
                "random",
                [("from", 0.into()), ("to", 0.into()), ("lt", 1.into())]
            )]
        );
    }

    #[test]
    fn q_2074_exchange_ids() {
        assert_eq!(exchange_event(0), Some(BASE));
        assert_eq!(exchange_event(-1), None);
        assert_eq!(row_of(BASE + 16), Some(2));
        assert_eq!(row_of(BASE + 17), None);
        assert_eq!(row_of(100), None);
    }
}
