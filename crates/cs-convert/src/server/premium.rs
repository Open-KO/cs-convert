//! KOP-360 and KOP-361: ranking pay and premium accounts.

use std::collections::BTreeMap;

use toml::{Table, Value};

use cs_pack_core::Role;

use super::ServerReport;
use super::tables::write_source;
use crate::{plugin::FormatResult, writer::Package};

/// KOP-361 (specs/4I): the premium kinds 1 to 8, named by texts 1479 to 1486.
const KINDS: std::ops::RangeInclusive<i64> = 1..=8;
const FIRST_NAME_TEXT: i64 = 1478;

/// KOP-361: the strip item's label (the name, a space and text 1490) and text (the name, a space and text 7630, whose
/// days are `{arg1}`); its last-day text is text 7631 with the name as `{arg0}` (Q-2717).
pub(crate) const STRIP_LABEL: &str = "ko.premium.strip_label";
pub(crate) const STRIP_TEXT: &str = "ko.premium.strip_text";
const STRIP_LAST: &str = "ko.text.7631";

/// KOP-360 (Q-2688, low confidence): what places of rankings 3 (national, by the clan members' national points) and
/// 2 (monthly) are paid, the same for each nation. The stock tables are empty; these are a community server's.
/// A band of one ranking's pay: the first and last rank, and the amount.
type Band = (i64, i64, i64);

const PAY: [(i64, [Band; 5]); 2] = [
    (
        3,
        [
            (1, 1, 2_000_000),
            (2, 4, 1_000_000),
            (5, 9, 500_000),
            (10, 25, 300_000),
            (26, 50, 200_000),
        ],
    ),
    (
        2,
        [
            (1, 1, 1_000_000),
            (2, 4, 700_000),
            (5, 9, 500_000),
            (10, 25, 300_000),
            (26, 50, 200_000),
        ],
    ),
];

/// MAP-907: the clerk's replies and dialogue, fixed events of the global set.
const REPLIES: i64 = 4_000_003_000;
const NATIONAL_NONE: i64 = REPLIES + 1;
const NATIONAL_ALREADY: i64 = REPLIES + 2;
const MONTHLY_NONE: i64 = REPLIES + 3;
const MONTHLY_ALREADY: i64 = REPLIES + 4;
const OLDER_PAID: i64 = REPLIES + 5;
const OLDER_REFUSED: i64 = REPLIES + 6;
const CLERK: i64 = REPLIES + 10;
const CLERK_MONTHLY: i64 = REPLIES + 11;
const CLERK_NATIONAL: i64 = REPLIES + 12;

/// MAP-907: the stipend clerks, nation 1's and nation 2's.
const CLERKS: [i64; 2] = [11610, 21610];

/// MAP-907: the reply texts a client has from the 1534 client on; without them (1.264, 1.298) the older replies.
pub(crate) const FIRST_REPLY_TEXT: &str = "ko.quest_talk.4151";

/// MAP-907 (Q-2688): `REQUEST_REWARD` (`national`, ranking 3) and `REQUEST_PERSONAL_RANK_REWARD` (ranking 2) as
/// `ranking_pay`. With the client's replies, `none` and `already` show them and `paid` nothing; `older`, as the 1.264
/// and 1.298 servers answer, `paid` shows 5001 and both refusals 35630.
pub(crate) fn ranking_pay(national: bool, older: bool) -> Table {
    let ranking = if national { 3 } else { 2 };
    let replies: [(&str, i64); 3] = if older {
        [
            ("paid", OLDER_PAID),
            ("none", OLDER_REFUSED),
            ("already", OLDER_REFUSED),
        ]
    } else if national {
        [("none", NATIONAL_NONE), ("already", NATIONAL_ALREADY), ("", 0)]
    } else {
        [("none", MONTHLY_NONE), ("already", MONTHLY_ALREADY), ("", 0)]
    };
    let mut fields = Table::from_iter([
        ("op".into(), "ranking_pay".into()),
        ("ranking".into(), ranking.into()),
    ]);
    for (key, id) in replies.into_iter().filter(|(key, _)| !key.is_empty()) {
        fields.insert(key.into(), id.into());
    }
    fields
}

/// MAP-907: the reply events, each a talk that closes on choice 10, or the older plain talks.
fn replies(older: bool) -> Vec<Value> {
    let event = |id, action| super::room_events::event_value(id, Vec::new(), vec![action], None);
    if older {
        let say = |text: u32| {
            Table::from_iter([
                ("op".into(), "say".into()),
                ("style".into(), "talk".into()),
                ("text".into(), format!("ko.quest_talk.{text}").into()),
            ])
        };
        return vec![event(OLDER_PAID, say(5001)), event(OLDER_REFUSED, say(35630))];
    }
    [
        (NATIONAL_NONE, 4151),
        (NATIONAL_ALREADY, 4152),
        (MONTHLY_NONE, 4153),
        (MONTHLY_ALREADY, 4154),
    ]
    .into_iter()
    .map(|(id, text)| event(id, super::room_events::menu(text, &[(10, None)])))
    .collect()
}

/// MAP-907: the clerk's own dialogue: 4150, with the monthly pay (4155), the national pay (4156) and closing (4154).
fn clerk(older: bool) -> Vec<Value> {
    let event = |id, action| super::room_events::event_value(id, Vec::new(), vec![action], None);
    vec![
        event(
            CLERK,
            super::room_events::menu(
                4150,
                &[
                    (4155, Some(CLERK_MONTHLY)),
                    (4156, Some(CLERK_NATIONAL)),
                    (4154, None),
                ],
            ),
        ),
        event(CLERK_MONTHLY, ranking_pay(false, older)),
        event(CLERK_NATIONAL, ranking_pay(true, older)),
    ]
}

/// Whether an event set of the package holds the action `name`.
fn uses(package: &Package, name: &str) -> FormatResult<bool> {
    fn holds(value: &Value, name: &str) -> bool {
        match value {
            Value::Table(table) => {
                table.get("op").and_then(Value::as_str) == Some(name)
                    || table.values().any(|value| holds(value, name))
            }
            Value::Array(values) => values.iter().any(|value| holds(value, name)),
            _ => false,
        }
    }
    for id in package.ids().filter(|id| id.as_str().starts_with("events/")) {
        let Some(asset) = package.asset(id) else {
            continue;
        };
        let set: Table = toml::from_str(&String::from_utf8_lossy(&asset.bytes))?;
        if holds(&Value::Table(set), name) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// MAP-907: the clerks without a dialogue of their own get the clerk's, where the client has its text 4150; with any
/// `ranking_pay` in the package, the replies join the global set. `older`: the client lacks the 1534 replies.
pub(super) fn write_clerks(
    package: &mut Package,
    older: bool,
    has_menu_text: bool,
    report: &mut ServerReport,
) -> FormatResult<()> {
    let mut rows = crate::profile::skill_tables::package_rows(package, "npc_combat")?;
    let mut bound = 0;
    if has_menu_text {
        for row in rows.iter_mut() {
            if !row
                .get("id")
                .and_then(Value::as_integer)
                .is_some_and(|id| CLERKS.contains(&id))
            {
                continue;
            }
            match row.get("talk").and_then(Value::as_str) {
                Some("event") => continue,
                Some("quests") => {}
                _ => {
                    row.insert("talk".into(), "event".into());
                }
            }
            row.insert("talk_arg".into(), CLERK.into());
            bound += 1;
        }
    }
    let mut events = Vec::new();
    if bound > 0 {
        events.extend(clerk(older));
        package.replace(crate::asset::ValidatedAsset::toml(
            "tables/npc_combat.toml",
            cs_pack_core::AssetKind::Table,
            Role::Server,
            &Table::from_iter([(
                "row".into(),
                Value::Array(rows.into_iter().map(Value::Table).collect()),
            )]),
        )?)?;
    }
    if bound > 0 || uses(package, "ranking_pay")? {
        events.extend(replies(older));
    }
    report.clerks_bound = bound;
    let events = events
        .into_iter()
        .map(|event| event.try_into::<cs_formats::events::Event>())
        .collect::<Result<Vec<_>, _>>()?;
    super::quests::add_events(package, events)
}

/// KOP-361 (Q-2717): the texts whose printf directives the strip item binds: 7630's days as `{arg1}` and 7631's
/// name as `{arg0}`.
pub(crate) fn text_arguments(id: u32) -> Option<(&'static [&'static str], &'static [&'static str])> {
    Some(match id {
        7630 => (&["%d"], &["arg1"]),
        7631 => (&["%s"], &["arg0"]),
        _ => return None,
    })
}

/// KOP-361: the strip item's composed strings. Each is empty when a text it is made of is.
pub(crate) fn strings(entries: &mut BTreeMap<String, String>) {
    for (key, id) in [(STRIP_LABEL, 1490), (STRIP_TEXT, 7630)] {
        let tail = entries.get(&format!("ko.text.{id}")).cloned().unwrap_or_default();
        let text = if tail.is_empty() {
            String::new()
        } else {
            format!("{{arg0}} {tail}")
        };
        entries.insert(key.into(), text);
    }
}

/// KOP-361: the premium kinds, each named by its text.
fn kinds() -> Vec<Table> {
    KINDS
        .map(|id| {
            Table::from_iter([
                ("id".into(), id.into()),
                ("key".into(), format!("kind_{id}").into()),
                ("name".into(), format!("ko.text.{}", FIRST_NAME_TEXT + id).into()),
                ("strip_label".into(), STRIP_LABEL.into()),
                ("strip_text".into(), STRIP_TEXT.into()),
                ("strip_last".into(), STRIP_LAST.into()),
            ])
        })
        .collect()
}

/// KOP-360: the pay of each ranking's places, for any nation.
fn pay() -> Vec<Table> {
    PAY.iter()
        .flat_map(|&(ranking, places)| {
            places.into_iter().map(move |(from, to, amount)| {
                Table::from_iter([
                    ("ranking".into(), ranking.into()),
                    ("nation".into(), 0.into()),
                    ("from".into(), from.into()),
                    ("to".into(), to.into()),
                    ("amount".into(), amount.into()),
                ])
            })
        })
        .collect()
}

/// KOP-360 and KOP-361: `ranking_pay`, `premium_kinds` and `premium.strip_style` 0.
pub(super) fn write(package: &mut Package, report: &mut ServerReport) -> FormatResult<()> {
    write_source("ranking_pay", Role::Server, pay(), package, report)?;
    write_source("premium_kinds", Role::Both, kinds(), package, report)?;
    report
        .values_declared
        .insert("premium.strip_style".into(), Value::Integer(0));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// KOP-360: five place ranges for each of rankings 3 and 2, any nation, in order and without overlap; place 1 of
    /// ranking 3 is paid 2,000,000 and place 50 of ranking 2 200,000.
    #[test]
    fn kop_360_ranking_pay_rows() {
        let rows = pay();
        assert_eq!(rows.len(), 10);
        for ranking in [3, 2] {
            let ranges: Vec<(i64, i64)> = rows
                .iter()
                .filter(|row| row["ranking"].as_integer() == Some(ranking))
                .map(|row| (row["from"].as_integer().unwrap(), row["to"].as_integer().unwrap()))
                .collect();
            assert_eq!(ranges.first().map(|range| range.0), Some(1));
            assert_eq!(ranges.last().map(|range| range.1), Some(50));
            assert!(
                ranges.windows(2).all(|pair| pair[0].1 + 1 == pair[1].0),
                "{ranges:?}"
            );
        }
        assert!(rows.iter().all(|row| row["nation"].as_integer() == Some(0)));
        let paid = |ranking, place| {
            rows.iter()
                .find(|row| {
                    row["ranking"].as_integer() == Some(ranking)
                        && (row["from"].as_integer().unwrap()..=row["to"].as_integer().unwrap())
                            .contains(&place)
                })
                .and_then(|row| row["amount"].as_integer())
        };
        assert_eq!(
            (paid(3, 1), paid(2, 50), paid(2, 51)),
            (Some(2_000_000), Some(200_000), None)
        );
    }

    /// MAP-907: with the client's replies, ranking 3 or 2 with `none` and `already` and no `paid`; with the older
    /// replies, `paid` too and one refusal for both; the events load, and the clerk's menu runs both pays.
    #[test]
    fn map_907_ranking_pay_and_its_replies() {
        let national = ranking_pay(true, false);
        assert_eq!(national["ranking"].as_integer(), Some(3));
        assert_eq!(
            (national["none"].as_integer(), national["already"].as_integer()),
            (Some(NATIONAL_NONE), Some(NATIONAL_ALREADY))
        );
        assert!(national.get("paid").is_none());
        let monthly = ranking_pay(false, true);
        assert_eq!(monthly["ranking"].as_integer(), Some(2));
        assert_eq!(
            [&monthly["paid"], &monthly["none"], &monthly["already"]].map(Value::as_integer),
            [Some(OLDER_PAID), Some(OLDER_REFUSED), Some(OLDER_REFUSED)]
        );
        for older in [false, true] {
            let events: Vec<Value> = replies(older).into_iter().chain(clerk(older)).collect();
            let ids: Vec<i64> = events
                .iter()
                .filter_map(|event| event["id"].as_integer())
                .collect();
            assert_eq!(ids.len(), if older { 5 } else { 7 });
            for event in events {
                event.try_into::<cs_formats::events::Event>().unwrap();
            }
        }
        let menu = &clerk(false)[0]["do"][0];
        let targets: Vec<Option<i64>> = menu["choices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|choice| choice.get("event").and_then(Value::as_integer))
            .collect();
        assert_eq!(targets, [Some(CLERK_MONTHLY), Some(CLERK_NATIONAL), None]);
    }

    /// KOP-361: kinds 1 to 8 named by texts 1479 to 1486, each with the strip item's three texts.
    #[test]
    fn kop_361_premium_kinds() {
        let rows = kinds();
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[0]["name"].as_str(), Some("ko.text.1479"));
        assert_eq!(rows[7]["name"].as_str(), Some("ko.text.1486"));
        assert_eq!(rows[7]["key"].as_str(), Some("kind_8"));
        assert!(
            rows.iter()
                .all(|row| row["strip_last"].as_str() == Some(STRIP_LAST))
        );
    }

    /// KOP-361 (Q-2717): the label and text begin with the name, `{arg0}`, and stay empty without their text.
    #[test]
    fn kop_361_strip_strings() {
        let mut entries = BTreeMap::from([("ko.text.1490".to_owned(), "a".to_owned())]);
        strings(&mut entries);
        assert_eq!(entries[STRIP_LABEL], "{arg0} a");
        assert_eq!(entries[STRIP_TEXT], "");
    }
}
