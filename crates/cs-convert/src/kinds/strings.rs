//! Stock text conversion and layout literals (MAP-124, MAP-197, KOP-020–022).

use std::{collections::BTreeMap, fmt::Write as _};

use crate::index::DataFile;

use cs_formats::{
    layout::{self, LayoutNode, NodeKind, TextValue},
    strings::{self, StringId},
};
use cs_pack_core::{AssetKind, BlobHash, Role};
use ko_formats::tables::texts::TextTable;
use serde_json::{Value, json};

use crate::{
    asset::{Target, ValidatedAsset},
    index::ClientIndex,
    plugin::{ConversionContext, Converted, Format, FormatResult, Parsed},
    profile::{controls, settings},
    report::{Report, Warning, WarningClass},
    writer::Package,
};

#[path = "strings/ko1264.rs"]
mod ko1264;
#[path = "strings/older_words.rs"]
mod older_words;

pub struct StringsFormat;
pub(crate) const STOCK: &str = "data/texts_us.tbl";

/// The client's text table in 1534's numbering: as read, or for the 1.264 client renumbered by MAP-583's table
/// (Q-2619), and for the 1.264 and 1.298 clients with the converter's own words where a line is lacking (Q-2622).
pub(crate) enum ClientTexts<'a> {
    Read(&'a TextTable),
    Rewritten {
        table: TextTable,
        /// Q-2619: the moved numbers whose row the client lacks.
        missing: Vec<(u32, u32)>,
        /// Q-2622: the nation rows left as they are, the client's nation text itself lacking.
        unresolved: Vec<u32>,
    },
}

impl ClientTexts<'_> {
    pub(crate) fn table(&self) -> &TextTable {
        match self {
            Self::Read(table) => table,
            Self::Rewritten { table, .. } => table,
        }
    }
}

pub(crate) fn client_texts<'a>(context: &'a ConversionContext<'_>) -> Option<ClientTexts<'a>> {
    let texts = context.reference::<TextTable>(STOCK)?;
    if !older(context.index) {
        return Some(ClientTexts::Read(texts));
    }
    let (mut table, missing) = if ko1264(context.index) {
        ko1264::renumber(texts)
    } else {
        (copy(texts), Vec::new())
    };
    let unresolved = older_words::fill(&mut table, ko1264(context.index));
    Some(ClientTexts::Rewritten {
        table,
        missing,
        unresolved,
    })
}

/// A text table's copy, to be rewritten.
fn copy(texts: &TextTable) -> TextTable {
    TextTable {
        rows: texts
            .rows
            .iter()
            .map(|row| ko_formats::tables::texts::TextRow {
                id: row.id,
                text: row.text.clone(),
            })
            .collect(),
        duplicate_rows: texts.duplicate_rows,
        trailing_bytes: texts.trailing_bytes,
    }
}

/// MAP-583 (Q-2622): whether the run converts the 1.264 or the 1.298 client, whose lacking lines take the converter's
/// own words.
pub(crate) fn older(index: &ClientIndex) -> bool {
    matches!(
        index.version(),
        crate::version::ClientVersion::Ko1264 | crate::version::ClientVersion::Ko1298
    )
}

/// MAP-583 (Q-2622): for the 1.264 and 1.298 clients, each named key `older_words::NAMED` lists whose line is empty or
/// still Korean takes the converter's words, once every string is written.
pub(crate) fn older_named_words(package: &mut Package, report: &mut Report) -> FormatResult<()> {
    let mut by_namespace: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    for &(key, words) in older_words::NAMED {
        let namespace = key.split('.').next().unwrap_or(key);
        by_namespace.entry(namespace).or_default().push((key, words));
    }
    for (namespace, words) in by_namespace {
        let file = format!("strings/{LANGUAGE}/{namespace}.toml");
        let Some(asset) = package.peek(&file) else {
            continue;
        };
        let (kind, role) = (asset.kind, asset.role);
        let table = strings::parse_source(LANGUAGE, namespace, &asset.bytes)?;
        let mut entries: BTreeMap<String, String> = table
            .entries
            .iter()
            .map(|(key, text)| (key.as_str().to_owned(), text.clone()))
            .collect();
        let mut changed = false;
        for (key, text) in words {
            if let Some(value) = entries.get_mut(key)
                && older_words::lacking(value)
            {
                text.clone_into(value);
                changed = true;
            }
        }
        if changed {
            let declared = declarations(&file, &entries, report);
            package.replace(ValidatedAsset::source(
                &file,
                kind,
                role,
                source_document(&entries, &declared)?,
            )?)?;
        }
    }
    Ok(())
}

/// MAP-583 (Q-2619): whether the run converts the 1.264 client, for which the raw-mark check warns.
pub(crate) fn ko1264(index: &ClientIndex) -> bool {
    index.version() == crate::version::ClientVersion::Ko1264
}

pub(crate) const LANGUAGE: &str = "en";
const DATE_TEMPLATE: u32 = 10804; // 51g §2.3 uses a date formatter for this row.
const NAMESPACE: &str = "ko";

impl Format for StringsFormat {
    type Data = TextTable;
    const KIND: &'static str = "strings";
    const EXTENSIONS: &'static [&'static str] = &[];
    const PATHS: &'static [&'static str] = &[STOCK];

    fn roots(&self, index: &ClientIndex) -> Vec<String> {
        index
            .lookup(STOCK)
            .map(|_| STOCK.to_owned())
            .into_iter()
            .collect()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        let data = TextTable::read(file)?;
        let mut known_defects = Vec::new();
        if data.duplicate_rows > 0 {
            known_defects.push(format!("KOP-020: {} duplicate text rows", data.duplicate_rows));
        }
        if data.trailing_bytes > 0 {
            known_defects.push(format!(
                "KOP-020: {} trailing text table bytes",
                data.trailing_bytes
            ));
        }
        Ok(Parsed {
            data,
            references: Vec::new(),
            known_defects,
        })
    }

    fn convert(&self, _: &str, _: &Self::Data, _: &ConversionContext<'_>) -> FormatResult<Converted> {
        // Texts and layout literals share the ko namespace, assembled after the layouts.
        Ok(Converted::default())
    }

    fn inspect(&self, data: &Self::Data) -> FormatResult<Value> {
        Ok(json!({ "rows": data.rows_read(), "columns": 2 }))
    }
}

/// MAP-821: the texts of the user item rental (51v §4).
const RENTAL_TEXTS: std::ops::RangeInclusive<u32> = 10701..=10760;

/// MAP-821 (Q-1549, Q-1551, Q-1553): the rental texts another mapping binds, which stay converted: MAP-412's and
/// MAP-422's 10711, 10747, 10748 and 10760, KOP-217's 10714 and MAP-410's 10737 (also `ko.tooltip.10737`). The
/// test `map_821_bound_rental_texts_are_the_ones_the_sources_name` fails when a source names another.
const RENTAL_TEXTS_BOUND: [u32; 6] = [10711, 10714, 10737, 10747, 10748, 10760];

/// MAP-407, MAP-411, MAP-414, MAP-416 and MAP-423: the item UI strings bound from the text table, by engine ID.
pub(crate) const ITEM_TEXTS: &[(&str, u32)] = &[
    ("items.cannot_equip", 3028),
    ("items.count.amount", 6033),
    ("items.count.quantity", 6034),
    ("items.service.secret_wrong", 15113),
    ("items.repair.title", 6084),
    ("items.repair.max", 4536),
    ("items.repair.current", 4524),
    ("items.repair.price", 6082),
    ("items.repair.cannot", 6085),
    ("items.repair.no_money", 3801),
    ("items.repair.refused", 7615),
    ("items.trade.waiting", 3501),
    ("items.trade.asked", 3502),
    ("items.trade.confirm", 7655),
    ("items.trade.declined", 6311),
    ("items.trade.cancelled", 6072),
    ("items.trade.left", 6072),
    ("items.trade.failed", 6071),
    ("items.trade.busy", 3504),
    ("items.trade.refused_auto", 7604),
    ("items.trade.cannot", 7680),
    // KOP-124 and MAP-423 (Q-1031, Q-1032): refusal texts by window or request, then code.
    ("items.code.storage.not_allowed", 10411),
    ("items.code.storage.not_enough_money", 10412),
    ("items.code.storage.no_space", 10762),
    ("items.code.storage", 1708),
    ("items.code.repair", 7614),
    ("items.code.loot_take.no_space", 2301),
    // MAP-423 (Q-1413): a refused take for weight prints 1708.
    ("items.code.loot_take.too_heavy", 1708),
    ("items.loot.notice", 3413),
    ("items.loot.notice_money", 6067),
    ("items.loot.self", 6069),
    // MAP-423 (Q-1412, Q-1422): the sale question and the refusal of a purchase over the stack limit.
    ("items.shop.sell_confirm", 11500),
    ("items.shop.too_many", 1701),
    // MAP-423: the general refusal codes, the destroy refusal, the durability and expiry lines and the
    // shop's paid and received lines.
    ("items.code.too_heavy", 2601),
    ("items.code.not_enough_money", 1702),
    ("items.code.stack_limit", 1703),
    ("items.code.no_space", 1708),
    // MAP-406 (Q-1579): a server `ItemResult` of `requirements` prints the equip refusal text.
    ("items.code.requirements", 3028),
    ("items.cannot_destroy", 15104),
    ("items.worn_out", 6068),
    ("items.broken", 7685),
    ("items.expired", 7679),
    ("items.shop.bought", 7683),
    ("items.shop.sold", 7682),
    // MAP-423 (IWN-097, Q-1932): the lines for a listed gain or loss of carried money.
    ("items.money.gained", 6088),
    ("items.money.lost", 6089),
];

pub(crate) fn write(
    context: &ConversionContext<'_>,
    items: crate::items::Text,
    emit_front: bool,
    written: settings::Written,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<()> {
    let client = client_texts(context);
    if let Some(ClientTexts::Rewritten {
        missing, unresolved, ..
    }) = &client
    {
        // MAP-583 (Q-2619): a moved number whose row the 1.264 client lacks is left as it was, and reported.
        for (number, from) in missing {
            report.warnings.insert(Warning {
                file: STOCK.into(),
                class: WarningClass::KnownDefect,
                reason: format!(
                    "MAP-583 (Q-2619): ko.text.{number} stays as it was: the client has no row {from}"
                ),
            });
        }
        // MAP-583 (Q-2622): a nation row whose nation text is itself lacking stays as it was, and is reported.
        for number in unresolved {
            report.warnings.insert(Warning {
                file: STOCK.into(),
                class: WarningClass::KnownDefect,
                reason: format!(
                    "MAP-583 (Q-2622): ko.text.{number} stays as it was: the client's nation text it names is empty \
                     or untranslated"
                ),
            });
        }
    }
    let texts = client.as_ref().map(ClientTexts::table);
    let mut entries = BTreeMap::new();
    let later_2613 = later_2613(context);
    let skill_strings = ["skill_check", "skill_client_check"]
        .iter()
        .any(|name| cs_profile::rules::engine_rule(name).is_some());
    if let Some(texts) = texts {
        for row in &texts.rows {
            // MAP-819: the store window's and web pages' texts are not converted (an exception to KOP-020).
            if matches!(row.id, 10500 | 10501 | 10504..=10506) {
                continue;
            }
            // MAP-821 (Q-1553): the user item rental's texts are not converted unless another mapping binds them.
            if RENTAL_TEXTS.contains(&row.id) && !RENTAL_TEXTS_BOUND.contains(&row.id) {
                continue;
            }
            let mut text = rewrite_markup(&row.text);
            if matches!(row.id, 11437 | 11438)
                && text.match_indices('%').count() == 2
                && printf_placeholders(&text).is_empty()
            {
                text = text.replace('%', "%d");
                report.warnings.insert(Warning {
                    file: STOCK.into(),
                    class: WarningClass::KnownDefect,
                    reason: format!("MAP-641: rewrote bare percent placeholders in row {}", row.id),
                });
            }
            // Q-2321: a printf code the reader does not know stays as text, with a warning naming the string (the
            // date template's codes are a date formatter's).
            let unknown = if row.id == DATE_TEMPLATE {
                Vec::new()
            } else {
                unknown_printf_codes(&text)
            };
            if !unknown.is_empty() {
                report.warnings.insert(Warning {
                    file: STOCK.into(),
                    class: WarningClass::KnownDefect,
                    reason: format!(
                        "Q-2321: ko.text.{} holds the printf code(s) {}, which the reader does not know; they stay as \
                         text",
                        row.id,
                        unknown.join(", ")
                    ),
                });
            }
            let text = if row.id == DATE_TEMPLATE {
                escape_braces(&text)
            } else if let Some((expected, names)) = controls::text_arguments(row.id)
                .or_else(|| mail_text_arguments(row.id))
                .or_else(|| crate::server::premium::text_arguments(row.id))
            {
                bound_text(row.id, &text, expected, names, report)
            } else {
                // KOP-175 and SKC-090 name the formatted skill and reset-message arguments.
                let args: Option<&[&str]> = match (skill_strings, row.id) {
                    (true, 4004 | 4402) => Some(&["name"]),
                    // KOP-175 and MAP-500: the skill tooltip lines of 51n §1.5.
                    (true, 4323..=4325) => Some(&["value"]),
                    (true, 4321 | 4327 | 4329) => Some(&["name"]),
                    (true, 6086) => Some(&["price"]),
                    (_, 15700..=15702 | 15724) => Some(&["grade"]),
                    (_, 10311 | 10315) => Some(&["price"]),
                    // MAP-882 (Q-1550): the cloak grade line; WKC-110 fills `{grade}` with CSC-014's line.
                    (_, 15711) => Some(&["grade"]),
                    (_, 15712) => Some(&["points"]),
                    (_, 15713) => Some(&["money"]),
                    (_, 14002..=14005 | 14008 | 14011 | 14019) => Some(&["value"]),
                    (_, 4586) => Some(&["name"]),
                    (_, 4587) => Some(&["level"]),
                    (_, 4588) => Some(&["progress"]),
                    (_, 4589) => Some(&["satiety"]),
                    (_, 14006) => Some(&["target", "value"]),
                    (_, 14007) => Some(&["value", "target"]),
                    (_, 7700) => Some(&["x", "z"]),
                    (_, 7703) => Some(&["hour", "minute", "buyer", "item"]),
                    (_, 7704 | 7705) => Some(&["price"]),
                    (_, 4523) => Some(&["buy_price"]),
                    // MAP-410: the remaining rental time of 51m §3.4.3 line 33 (`ko.tooltip.10737`).
                    (_, 10737) => Some(&["expires_in"]),
                    // MAP-404 (Q-1556): `iwn.weight_text` names `ko.text.2603`, the carried weight and capacity.
                    (_, 2603) => Some(&["weight", "capacity"]),
                    // MAP-414: the repair tooltip lines of 51m §4.7.
                    (_, 4536) => Some(&["durability_max"]),
                    (_, 4524) => Some(&["durability"]),
                    (_, 6082) => Some(&["repair_price"]),
                    // MAP-416: 51m §6.3 and §6.4 fill the player's name, then the other's.
                    (_, 3501 | 3502) => Some(&["self", "other"]),
                    (_, 6072) => Some(&["other"]),
                    // MAP-423 (Q-1413): the loot lines name the receiver and item; the money line the own credit.
                    (_, 3413) => Some(&["receiver", "item"]),
                    (_, 6067) => Some(&["count"]),
                    // MAP-198F (Q-2447): the later alliance window's clan count (CSC-052 `count_text`) and its removal
                    // question (`remove_confirm.message`).
                    (_, 30033) => Some(&["count"]),
                    (_, 8710) => Some(&["clan"]),
                    // MAP-198F (Q-2425): the later clan window's members online (CSC-025 `online_text`) and the hours
                    // and days since a member's last login (`last_text`).
                    (_, 30024 | 30011 | 30010) => Some(&["count"]),
                    // MAP-198F (Q-2432): the ranking board's own place (CSC-090A `own.text`).
                    (_, 43593) => Some(&["place"]),
                    // MAP-423 (Q-1412, Q-1413): the player's own loot line and the sale question name the item.
                    (_, 6069 | 11500) => Some(&["item"]),
                    // MAP-423: the worn-out, broken and expired lines name the item; the shop lines the price.
                    (_, 6068 | 7685 | 7679) => Some(&["item"]),
                    (_, 7683 | 7682) => Some(&["price"]),
                    // MAP-557 (Q-1433): the kick question names the member.
                    (_, 3402) => Some(&["name"]),
                    (_, 7706 | 7707) => Some(&["hour", "minute"]),
                    (_, 7681) => Some(&["name", "item"]),
                    (_, 10350) => Some(&["level"]),
                    (_, 13001 | 13002) => Some(&["objective"]),
                    (_, 11854 | 11855 | 15901) => Some(&["value"]),
                    // WKC-101: the siege applicants window's applicants and chosen challengers (`wkc.siege.applicants_text`,
                    // `chosen_text`) take the count.
                    (_, 10214 | 10215 | 11508) => Some(&["count"]),
                    (_, 6302..=6304 | 10217 | 10236) => Some(&["fee"]),
                    (_, 10228 | 11405 | 11412) => Some(&["amount"]),
                    (_, 11307) => Some(&["text"]),
                    (_, 11314) => Some(&["hour", "hour_before"]),
                    (_, 11506) => Some(&["question"]),
                    (_, 11507) => Some(&["answer"]),
                    (_, 11510) => Some(&["name"]),
                    (_, 10223 | 10225 | 10232 | 10233) => Some(&["rate"]),
                    (_, 10234) => Some(&["fee"]),
                    (_, 11309 | 11310 | 11398) => {
                        Some(&["month", "day", "hour", "minute", "end_hour", "end_minute"])
                    }
                    (_, 11325 | 11378) => Some(&["name"]),
                    (_, 11360) => Some(&["ruler"]),
                    (_, 10231 | 11406 | 11407) => Some(&["amount"]),
                    (_, 11359) => Some(&["rate"]),
                    (_, 11437 | 11438 | 11440) => Some(&["h", "m"]),
                    (_, 11518) => Some(&["name"]),
                    (_, 11519) => Some(&["reporter"]),
                    (_, 11521) => Some(&["date"]),
                    // MAP-649 (Q-2533): the reported player's box names who reported and when.
                    (_, 11517) => Some(&["reporter", "date"]),
                    // MAP-198F (Q-2519): the later report window's votes line counts the yes and the no votes.
                    (_, 30840) => Some(&["yes", "no"]),
                    (_, 6501 | 6506 | 2733) => Some(&["cost"]),
                    (_, 2736) => Some(&["count", "max"]),
                    // MAP-423 (IWN-097, Q-1932): the money lines name the absolute change.
                    (_, 6088 | 6089) => Some(&["amount"]),
                    // KOP-216 (NQS-071, Q-1667): `party_level_award`'s manner-point message takes the amount.
                    (_, 6101) => Some(&["amount"]),
                    (_, 6521 | 10000 | 10953) => Some(&["clan"]),
                    (_, 6900 | 10950..=10952) => Some(&["name"]),
                    (_, 10216) => Some(&[
                        "from_day",
                        "from_hour",
                        "from_minute",
                        "until_day",
                        "until_hour",
                        "until_minute",
                    ]),
                    (_, 15720) => Some(&["clan", "name"]),
                    (_, 15721) => Some(&["value"]),
                    (_, 15703) => Some(&["amount"]),
                    (_, 15722) => Some(&["name"]),
                    (_, 15731) => Some(&["amount", "amount_words"]),
                    (_, 12404 | 12405) => Some(&["yy", "month", "day"]),
                    // MAP-558 (NQP-091, Q-1565): `quests.progress.title` names the quest title and
                    // `quests.guide.too_high` the levels above the player's.
                    (_, 7420) => Some(&["title"]),
                    (_, 10100) => Some(&["levels"]),
                    // MAP-555 (NQP-032, NQP-091, Q-1565): `warp.no_money` names the entry and its price
                    // (51o §2.13: "with the name and gold"), `warp.result.ok` the warp, `.level` the level.
                    (_, 7612) => Some(&["name", "price"]),
                    (_, 6606) => Some(&["name"]),
                    (_, 6610) => Some(&["level"]),
                    // MAP-557 (NQP-091, Q-1565): `party.sign.seeking` names the level band, `party.board.asked`
                    // the seeker's name, level and class (MAP-569).
                    (_, 6123) => Some(&["low", "high"]),
                    // Q-2588: 2613's 3422 has two marks, the name and the class.
                    (_, 3422) if later_2613 => Some(&["name", "class"]),
                    (_, 3422) => Some(&["name", "level", "class"]),
                    // Q-2588: `party.board.ask_sent` and `.ask_busy`, `clans.event.online` and `.offline` name the
                    // character, `fam.commands.mode` the stance.
                    (_, 3424 | 3425 | 2734 | 2735) => Some(&["name"]),
                    (_, 7673) => Some(&["stance"]),
                    // MAP-198B (GST-092A): the select screen's information text, `front.select.info`, names the
                    // character's level, class and name, in that order.
                    (_, 1201) => Some(&["level", "class", "name"]),
                    // MAP-410 (MAP-221, IWN-051, Q-1565): the tooltip rows' directives become the item columns and
                    // prices 51m §3.4.3 and §3.5 fill them with; `TOOLTIP_TEXTS` adds the row formats.
                    (_, 4507) => Some(&["reach"]),
                    (_, 4324 | 4541) => Some(&["level_min"]),
                    (_, 4326 | 4558) => Some(&["level_min", "level_max"]),
                    (_, 4552) => Some(&["sell_price"]),
                    (_, 15715) => Some(&["buy_price"]),
                    // KOP-127 (Q-1041): `tooltip_extra`'s line 11 weight and the `%s` of lines 19 and 20.
                    (_, 4553) => Some(&["value"]),
                    (_, 4545 | 4559) => Some(&["title"]),
                    _ => None,
                };
                // KOP-127: the set-bonus lines of 51m §3.4.5 and the integer lines of `tooltip_extra`'s 51m §3.4.3
                // parts take `args = {value = amount}` as `{value:int}`; line 21 adds the text-4554 suffix as
                // `{reduce}` (Q-1038, Q-1041).
                if SET_BONUS_TEXTS.contains(&row.id) || TOOLTIP_PART_TEXTS.contains(&row.id) {
                    rewrite_placeholders(&text, Some(&["value"]))
                        .0
                        .replace("{value}", "{value:int}")
                } else if TOOLTIP_REQUIREMENT_TEXTS.contains(&row.id) {
                    rewrite_placeholders(&text, Some(&["value", "reduce"]))
                        .0
                        .replace("{value}", "{value:int}")
                } else {
                    // KOP-020 (Q-1219): a directive no binding rewrites stays as text; `printf_rows_line` counts
                    // those rows once, on the finished strings (Q-2636).
                    rewrite_placeholders(&text, args).0
                }
            };
            let text = if row.id == 11439 && !text.is_empty() {
                format!("{{map}}{text}")
            } else if row.id == 2603 {
                // MAP-404 (IWN-008, Q-1556): both numbers with one decimal, whatever directive the stock text uses.
                rename_placeholders(&text, &["weight:float:1", "capacity:float:1"])
            } else if row.id == 10100 {
                // MAP-558 (Q-1565): `{levels:int}`, whatever directive the stock text uses.
                rename_placeholders(&text, &["levels:int"])
            } else if row.id == 14030 {
                text.replace("\\n", "\n")
            } else if row.id == 10216 {
                // MAP-649 (51o §8.14): `{from_time}` and the stock end's 24:00 replace the hour and minute fields, which
                // the stock `%.2d` writes padded (MAP-221, Q-1575) and a plain `%d` bare.
                let mut text = text;
                for pad in [":int:02", ""] {
                    text = text
                        .replace(&format!("{{from_hour{pad}}}:{{from_minute{pad}}}"), "{from_time}")
                        .replace(&format!("{{until_hour{pad}}}:{{until_minute{pad}}}"), "24:00");
                }
                text
            } else {
                text
            };
            entries.insert(format!("ko.text.{}", row.id), text);
        }
    }
    if texts.is_some() {
        place_names(&mut entries, report);
        zone_names(&mut entries, report);
    }
    if let Some(server) = &mut report.server {
        write_c6_texts(texts, &mut entries, |id, reason| {
            server.missing_c6_text(id, reason)
        });
        crate::server::clans::composite_texts(&mut entries);
        // KOP-361: the premium strip item's label and text.
        crate::server::premium::strings(&mut entries);
        // MAP-901 (Q-2679): the event panel's lines, with the event rooms.
        if server.writes(crate::server::room_events::ROOM_EVENTS) {
            crate::server::room_events::panel_strings(&mut entries);
        }
    }
    if report.server.is_some() {
        // KOP-213 (CSC-084): `clans.symbol.confirm` from text 7617, which `write_c6_texts` above reports if absent.
        let clans = crate::server::clans::strings(&entries);
        package.add(vec![namespace("clans", Role::Client, &clans, report)?])?;
    }
    if emit_front {
        crate::profile::front::write_texts(texts, &mut entries, report)?;
    }
    // KOP-175 and MAP-500. The skill rules can reference this profile string once registered.
    if skill_strings {
        entries.insert(
            "ko.extra.unique".into(),
            "This cannot be used on unique monsters.".into(),
        );
    }
    let text_rows = texts.map_or(0, |table| table.rows.len());
    let before_literals = entries.len();
    for (source, parsed) in context.parsed {
        if parsed
            .data
            .downcast_ref::<Option<ko_formats::ui::Layout>>()
            .is_none_or(Option::is_none)
        {
            continue;
        }
        let asset = Target::Layout.asset_id(source)?;
        let Some(asset) = package.asset(&asset) else {
            continue;
        };
        let layout = layout::read(&asset.bytes)?;
        add_literals(&layout.root, &layout_prefix(source), &mut entries)?;
    }
    let literal_rows = entries.len() - before_literals;
    let item_rows = items.ko.keys().filter(|id| id.starts_with("ko.item")).count();
    let mut fixed_strings = BTreeMap::<String, BTreeMap<String, String>>::new();
    for (id, text) in items.ko {
        let prefix = id.split_once('.').map(|(prefix, _)| prefix).unwrap_or("");
        if prefix == NAMESPACE {
            entries.insert(id, text);
        } else {
            fixed_strings
                .entry(prefix.to_owned())
                .or_default()
                .insert(id, text);
        }
    }
    for (prefix, strings) in fixed_strings {
        package.add(vec![namespace(&prefix, Role::Client, &strings, report)?])?;
    }
    // 52 `[[warp]]` (Q-2288): the warps' English names are the client's own texts, now all in `entries`.
    if let Some(server) = &mut report.server {
        let pending = std::mem::take(&mut server.warp_texts);
        // Q-2615: a warp left with a name outside ASCII is reported; it never stops the conversion.
        crate::server::warp_texts::resolve(&mut entries, &pending, |file, reason| {
            server.find(
                ko_formats::server_export::Severity::Warning,
                file,
                0,
                None,
                reason,
            )
        });
    }
    // MAP-583 (Q-2623): a zone text the 1.264 or 1.298 client lacks takes the name of a warp that leads there.
    if older(context.index) {
        let warps = report
            .server
            .as_ref()
            .map(|server| server.warp_destinations.clone())
            .unwrap_or_default();
        for text in older_words::zone_names(&mut entries, &report.zone_names, &warps) {
            report.warnings.insert(Warning {
                file: STOCK.into(),
                class: WarningClass::KnownDefect,
                reason: format!(
                    "MAP-583 (Q-2623): zone text {text} stays as it was: no warp that leads to its zone has a name"
                ),
            });
        }
    }
    if report.server.is_some() {
        // The gatekeeper notices name the nations by texts 11901 and 11902 (51j §11.6); absent, they are empty.
        // KOP-216 (Q-1667): the manner-point message and the graduation box.
        for id in [11901, 11902, 6101, 6102] {
            write_absent_text(id, STOCK, &mut entries, report);
        }
        crate::server::war::keeper_texts(&mut entries);
    }
    if written.defaults {
        // STR-003 identifies a namespace by the first segment of the ID.
        entries.extend(settings::ko_strings(written.setup)?);
        let mut labels = settings::labels()?;
        labels.extend(controls::labels()?);
        package.add(vec![namespace("settings", Role::Client, &labels, report)?])?;
    }
    if written.helper {
        // KOP-143, MAP-453, MAP-456: the in-world options page's titles, nation texts and statistics line.
        for id in [7351, 7352, 7353, 7354, 7437, 7438, 7441] {
            if texts.is_some() {
                write_absent_text(id, "strings/settings", &mut entries, report);
            } else if !entries.contains_key(&format!("ko.text.{id}")) {
                report.settings_unresolved.insert(format!("ko.text.{id}"));
            }
        }
    }
    if package.asset(&"profile/ui/boards.toml".parse()?).is_some() {
        for id in [3503, 4533].into_iter().chain(6302..=6310) {
            write_absent_text(id, STOCK, &mut entries, report);
        }
        package.add(vec![namespace(
            "board",
            Role::Client,
            &sale_board_texts(&entries),
            report,
        )?])?;
    }
    if report.full_client || written.setup {
        entries.extend(controls::command_labels()?);
        if package.asset(&cs_profile::engine::hud::FILE.parse()?).is_some() {
            for id in [7635, 7637, 7638, 7639, 7640, 7641] {
                write_absent_text(id, STOCK, &mut entries, report);
            }
        }
    }
    // The profile requires this namespace when opening either release role (SKC-090). Spec 53 binds
    // `skills.class.offer`, `.too_low` and `.none` to texts 1303, 1302 and 1301 (Q-2299). A text table that lacks one
    // gives the empty text, reported (MAP-499A, Q-960); without a text table (partial client data) each string is its
    // own ID, so no wording stands in either way.
    let mut skill_strings = BTreeMap::new();
    for (key, id) in [("offer", 1303), ("too_low", 1302), ("none", 1301)] {
        let name = format!("skills.class.{key}");
        let text = if texts.is_some() {
            write_absent_text(id, "strings/skills", &mut entries, report);
            entries[&format!("ko.text.{id}")].clone()
        } else {
            name.clone()
        };
        skill_strings.insert(name, text);
    }
    // SKC-052: the own skill-use line ("Using %s", text 4402, `{name}`) is the optional string
    // `skills.messages.using`, not a profile row; without it the client prints nothing (spec 53).
    if texts.is_some() {
        write_absent_text(4402, "strings/skills", &mut entries, report);
        skill_strings.insert("skills.messages.using".into(), entries["ko.text.4402"].clone());
    }
    package.add(vec![namespace("skills", Role::Both, &skill_strings, report)?])?;
    if report.server.is_some() {
        for (name, rows) in crate::profile::npc::messages(&mut entries, later_2613, report) {
            package.add(vec![namespace(name, Role::Client, &rows, report)?])?;
        }
    }
    if report.server.is_some() {
        for id in [14009, 14022, 14023, 14027, 14038] {
            write_absent_text(id, STOCK, &mut entries, report);
        }
        let (familiar, guard) = companion_texts(&mut entries, report);
        package.add(vec![
            namespace("familiars", Role::Both, &familiar, report)?,
            namespace("guards", Role::Both, &guard, report)?,
            namespace(
                "fam",
                Role::Client,
                &BTreeMap::from([("fam.commands.dismiss".into(), entries["ko.text.9206"].clone())]),
                report,
            )?,
        ])?;
    }
    let mut item_strings = items.items;
    // MAP-845 and the C7 aliases bind texts of the user's own client, which the engine's item catalogues (IWN-100,
    // IXC-080) require with or without server data.
    if texts.is_some() || report.server.is_some() {
        c7_texts(&mut entries, &mut item_strings, later_2613, report);
        package.add(vec![namespace(
            "ixc",
            Role::Client,
            &ixc_texts(&entries),
            report,
        )?])?;
    }
    // OPS-030A (Q-1676, Q-1701): the server's own notices. No mapping names a text of the user's client for them
    // and no program text of CONV-014 holds their wording, so OPS-030A's default English stands.
    for (namespace_id, id, text) in SERVER_NOTICES {
        let mut texts = BTreeMap::from([(id.to_owned(), text.to_owned())]);
        // KOP-238 (Q-2555): the report list's page and page count, which the written `wkc.report` names.
        if namespace_id == "report" && crate::server::war::report_pages_declared() {
            texts.extend(
                crate::server::war::REPORT_PAGES.map(|(_, id, text)| (id.to_owned(), text.to_owned())),
            );
        }
        package.add(vec![namespace(namespace_id, Role::Client, &texts, report)?])?;
    }
    // KOP-073 (GST-013, Q-1717): the message roles the profile leaves unbound show the engine's `front.<role>`
    // strings, which the user's client has no text for: KOP-073's neutral fallbacks. The report lists them as the
    // client source's fallbacks, by ID.
    let fallbacks: BTreeMap<String, String> = crate::profile::front::FALLBACK_MESSAGES
        .iter()
        .map(|&(id, text)| (id.to_owned(), text.to_owned()))
        .collect();
    package.add(vec![namespace("front", Role::Client, &fallbacks, report)?])?;
    report
        .program_text
        .entry(crate::program_text::Source::Client)
        .or_default()
        .fallback
        .extend(fallbacks.into_keys());
    if report.items.is_some() {
        // MAP-499A (Q-2188): an absent text the older client draws from its own text for the same element takes it.
        for (id, older, suffix) in OLDER_TEXTS {
            older_text(id, older, suffix, &mut entries, report);
        }
        // MAP-404 (Q-1556): the written `iwn.weight_text` names this text; absent, it is empty (MAP-499A).
        write_absent_text(2603, STOCK, &mut entries, report);
        status_formats(&mut entries, report);
        tooltip_texts(&mut entries, report);
    }
    if let Some(server) = &mut report.server {
        crate::profile::npc::check_heading_titles(&entries, server);
    }
    let emitted_ko = !entries.is_empty() || texts.is_some();
    if emitted_ko {
        package.add(vec![namespace(NAMESPACE, Role::Client, &entries, report)?])?;
    }
    if report.items.is_some()
        || package
            .asset(&cs_profile::engine::items_ui::FILE.parse()?)
            .is_some()
    {
        // MAP-407, MAP-411, MAP-414, MAP-416 and MAP-423: bind item UI strings from the text table.
        for &(key, id) in ITEM_TEXTS {
            let text = entries.get(&format!("ko.text.{id}")).cloned().unwrap_or_default();
            item_strings.insert(key.into(), text);
        }
        // MAP-416 (IWN-081, Q-1621): the line printed on asking to trade is the target's name followed by text 3503,
        // as MAP-874's `board.sale.trade_sent`.
        item_strings.insert("items.trade.asking".into(), composite(&entries, "{other}", 3503));
        // MAP-423: the page label is the page number alone; the layout's fixed "/ 12" label follows it (51m §4.3).
        item_strings.insert("items.shop.page".into(), "{page}".into());
        // MAP-407: the confirmation is `string_Destroy`'s layout text, a child of the inventory's `area_samma`
        // (51m §2.9), and the bag's is `string_Bag`'s under `base_bag` (IWN-022, Q-2606). Absent from the
        // operator's layout, each is empty (MAP-499A).
        item_strings.insert(
            "items.destroy_confirm".into(),
            layout_text(&entries, "area_samma", "string_destroy"),
        );
        item_strings.insert(
            "items.bag_confirm".into(),
            layout_text(&entries, "base_bag", "string_bag"),
        );
    }
    if !item_strings.is_empty() {
        package.add(vec![namespace("items", Role::Client, &item_strings, report)?])?;
    }
    if texts.is_some() {
        report.kinds.entry(StringsFormat::KIND).or_default().converted += 1;
        if let Some(counts) = report.source_formats.get_mut("tbl") {
            counts.converted += 1;
        }
    }
    if emitted_ko {
        report.string_rows = Some(crate::report::StringCounts {
            text_rows,
            literal_rows,
            item_rows,
        });
    }
    Ok(())
}

/// The layout text `name` under `parent` (MAP-407): the English layout's, whose window name ends in `_us`, when a
/// layout has one, also beside a later client's window (Q-2606); else the first. Empty when no layout has it.
fn layout_text(entries: &BTreeMap<String, String>, parent: &str, name: &str) -> String {
    let middle = format!(".{parent}.");
    let end = format!(".{name}");
    let found: Vec<_> = entries
        .iter()
        .filter(|(id, _)| id.starts_with("ko.ui.") && id.ends_with(&end))
        .filter_map(|(id, text)| Some((id.split_once(&middle)?.0, text)))
        .collect();
    found
        .iter()
        .find(|(head, _)| head.ends_with("_us"))
        .or(found.first())
        .map(|(_, text)| (*text).clone())
        .unwrap_or_default()
}

pub(crate) fn printf_placeholders(mut rest: &str) -> Vec<&str> {
    let mut found = Vec::new();
    while let Some((_, after)) = rest.split_once('%') {
        if let Some(next) = after.strip_prefix('%') {
            rest = next;
        } else if let Some((length, _)) = printf_conversion(after) {
            found.push(&after[..length]);
            rest = &after[length..];
        } else {
            rest = after;
        }
    }
    found
}

/// MAP-410: the tooltip lines' texts with the tooltip's field names (51m §3.4.3, §3.5). Each is the converted
/// stock text with its placeholders renamed in order, as `ko.tooltip.<id>`; the stock texts keep their other
/// bindings. Prices use the comma form of 51m §3.4.6, remaining time STR-010's `time`.
const TOOLTIP_TEXTS: [(u32, &[&str]); 11] = [
    (4507, &["reach"]),
    (4536, &["durability_max"]),
    (4524, &["durability"]),
    (4526, &["defence"]),
    (4541, &["level_min"]),
    (4558, &["level_min", "level_max"]),
    (4324, &["level_min"]),
    (4326, &["level_min", "level_max"]),
    (10737, &["expires_in:time"]),
    (4523, &["buy_price:int:grouped"]),
    (4552, &["sell_price:int:grouped"]),
];

/// MAP-410: the stock texts the tooltip rows name directly (6820 has no stock row, 51m §3.4.3).
const TOOLTIP_PLAIN_TEXTS: [u32; 86] = [
    1304, 1305, 1306, 1307, 1308, 1309, 1310, 1311, 1312, 1313, 1314, 1315, 1316, 1401, 1402, 1403, 1404,
    1405, 1406, 1407, 1408, 1409, 1410, 1411, 1412, 1413, 1414, 1415, 1416, 1417, 1418, 1420, 1421, 2501,
    2502, 2503, 2504, 2505, 2506, 2507, 2508, 2509, 2510, 2511, 2512, 2513, 2514, 2515, 2517, 2518, 2519,
    2520, 2521, 2522, 2523, 2524, 2525, 2526, 2527, 2528, 2529, 2530, 2533, 2534, 2535, 2536, 3103, 3602,
    3603, 3604, 3605, 3606, 3607, 3608, 4561, 4562, 4563, 4564, 4580, 4581, 4583, 4584, 4585, 6815, 6820,
    15117,
];

/// MAP-410: every `ko.tooltip.<id>` alias with its names: `TOOLTIP_TEXTS` and the national-point price 15715.
fn tooltip_aliases() -> impl Iterator<Item = (u32, &'static [&'static str])> {
    TOOLTIP_TEXTS.into_iter().chain([(15715, &["buy_price"][..])])
}

fn tooltip_texts(entries: &mut BTreeMap<String, String>, report: &mut Report) {
    for id in TOOLTIP_PLAIN_TEXTS {
        write_absent_text(id, STOCK, entries, report);
    }
    // KOP-127: every text a `tooltip_extra` part names (MAP-499A).
    for id in TOOLTIP_PART_TEXTS
        .into_iter()
        .chain(TOOLTIP_REQUIREMENT_TEXTS)
        .chain(TOOLTIP_PART_OTHER_TEXTS)
    {
        write_absent_text(id, STOCK, entries, report);
    }
    for (id, names) in tooltip_aliases() {
        write_absent_text(id, STOCK, entries, report);
        let text = rename_placeholders(&entries[&format!("ko.text.{id}")], names);
        entries.insert(format!("ko.tooltip.{id}"), text);
    }
}

/// Renames a converted text's placeholders in order. A name with its own format (`name:spec`) replaces the
/// placeholder's; otherwise the placeholder keeps its format. Escaped braces (`{{`, `}}`) are kept.
fn rename_placeholders(text: &str, names: &[&str]) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    let mut index = 0;
    while let Some(start) = rest.find(['{', '}']) {
        output.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if rest[start..].starts_with("{{") || rest[start..].starts_with("}}") {
            output.push_str(&rest[start..start + 2]);
            rest = &rest[start + 2..];
            continue;
        }
        if rest.as_bytes()[start] == b'}' {
            output.push('}');
            rest = after;
            continue;
        }
        let Some(end) = after.find('}') else {
            output.push_str(&rest[start..]);
            return output;
        };
        let placeholder = &after[..end];
        let format = placeholder.find(':').map_or("", |colon| &placeholder[colon..]);
        match names.get(index) {
            Some(name) if name.contains(':') => output.push_str(&format!("{{{name}}}")),
            Some(name) => output.push_str(&format!("{{{name}{format}}}")),
            None => output.push_str(&format!("{{{placeholder}}}")),
        }
        index += 1;
        rest = &after[end + 1..];
    }
    output.push_str(rest);
    output
}

/// KOP-127: the 51m §3.4.5 bonus texts, filled by `tooltip_extra` with an integer `value`.
const SET_BONUS_TEXTS: [u32; 14] = [
    4519, 4522, 4521, 4802, 4518, 4520, 4517, 4548, 4549, 4547, 4550, 4551, 4546, 4526,
];

/// KOP-127 (Q-1038, Q-1041): the other texts of `tooltip_extra`'s 51m §3.4.3 parts with one integer `value`: lines
/// 6, 9 and 10, the defences of line 14, the damages of line 15, lines 22 and 23 and the costume lines of line 24.
/// Lines 16 and 17 use the set-bonus texts.
const TOOLTIP_PART_TEXTS: [u32; 31] = [
    4525, 4534, 4515, 4527, 4528, 4529, 4530, 4531, 4532, 4508, 4509, 4510, 4511, 4512, 4513, 4514, 4555,
    4591, 9600, 9601, 9602, 9603, 9604, 9605, 9606, 9607, 9608, 9609, 9610, 9611, 9612,
];

/// KOP-127 (Q-1041): line 21's requirement texts, `%d %s` as `{value:int} {reduce}`.
const TOOLTIP_REQUIREMENT_TEXTS: [u32; 5] = [4544, 4543, 4538, 4540, 4537];

/// KOP-127: the texts `tooltip_extra` names without arguments (line 7's speeds, line 35's grade 4), and line 11's
/// weight and the title lines 19 and 20, bound above.
const TOOLTIP_PART_OTHER_TEXTS: [u32; 10] = [4502, 4503, 4504, 4505, 4506, 4564, 4582, 4553, 4545, 4559];

/// MAP-604 (CSC-130 to CSC-135, Q-1821): the 1534 profile's mail strings, each `%d` and `%s` in order to the CSC
/// key's placeholder. `notice_subject` and `reply_subject` share 12401, as stock does.
fn mail_text_arguments(id: u32) -> Option<(&'static [&'static str], &'static [&'static str])> {
    Some(match id {
        12400 => (&["%d"], &["days"]),
        12401 => (&["%s"], &["subject"]),
        12402 => (&["%d", "%d"], &["page", "pages"]),
        12403 | 12406 => (&["%s"], &["name"]),
        12407 => (&["%d"], &["amount"]),
        12419 => (&["%d", "%d"], &["count", "max"]),
        _ => return None,
    })
}

fn bound_text(id: u32, text: &str, expected: &[&str], names: &[&str], report: &mut Report) -> String {
    if !printf_placeholders(text)
        .into_iter()
        .eq(expected.iter().map(|placeholder| &placeholder[1..]))
    {
        report.warnings.insert(Warning {
            file: STOCK.into(),
            class: WarningClass::KnownDefect,
            reason: format!("MAP-221: text row {id} has unexpected placeholders"),
        });
        return rewrite_placeholders(text, Some(&[])).0;
    }
    let converted = rewrite_placeholders(text, Some(names)).0;
    if id == 7441 {
        converted.replace("{version:float:3}", "{version}")
    } else {
        converted
    }
}

/// MAP-874 and MAP-416 (Q-1621): `head` followed by text `id`, or empty when the text is (MAP-499A).
fn composite(entries: &BTreeMap<String, String>, head: &str, id: u32) -> String {
    let tail = entries.get(&format!("ko.text.{id}")).map_or("", String::as_str);
    if tail.is_empty() {
        String::new()
    } else {
        format!("{head}{tail}")
    }
}

fn sale_board_texts(entries: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let text = |id| entries.get(&format!("ko.text.{id}")).map_or("", String::as_str);
    let composite = |head, id| composite(entries, head, id);
    [
        ("price", composite("{price} ", 4533)),
        ("page", "{page}".into()),
        ("confirm_register.buy", text(6304).into()),
        ("confirm_register.sell", text(6302).into()),
        ("confirm_trade", text(6303).into()),
        ("trade_sent", composite("{name}", 3503)),
    ]
    .into_iter()
    .map(|(key, value)| (format!("board.sale.{key}"), value))
    .collect()
}

pub(crate) fn namespace(
    namespace: &str,
    role: Role,
    entries: &BTreeMap<String, String>,
    report: &mut Report,
) -> FormatResult<ValidatedAsset> {
    let file = format!("strings/{LANGUAGE}/{namespace}.toml");
    // The game's own wording, where the user's programs hold it, replaces the fallback texts.
    let program_texts = std::sync::Arc::clone(&report.options.program_texts);
    let entries = program_texts.apply(entries);
    check_written(&file, namespace, &entries, report);
    let declared = declarations(&file, &entries, report);
    let source = ValidatedAsset::source(
        &file,
        AssetKind::Strings,
        role,
        source_document(&entries, &declared)?,
    )?;
    let table = strings::parse_source(LANGUAGE, namespace, &source.asset().bytes)?;
    if table.args.len() != declared.len() {
        return Err(format!(
            "STR-005A: {file} carries {} declarations, expected {}",
            table.args.len(),
            declared.len()
        )
        .into());
    }
    Ok(source)
}

/// STR-005A (Q-1722): the converter-written keys that a sender fills from positional `Args` (specs/32, Q-1721), each
/// with its argument names in the order the sender puts its values in. Only keys whose order is known from the spec,
/// the pinned engine or the converter's own profile rows are here. Not here: the engine's own keys (OPS-030A) and the
/// war definitions' notices and `announce` texts (WAR-110), which the engine declares; keys the engine fills by name;
/// dialogue texts, whose values the engine binds as `arg0` to `arg7`; and keys no sender gives arguments.
pub(crate) const DECLARED_ARGS: [(&str, &[&str]); 11] = [
    // NQS-071 (Q-1667): the server sends each `party_level_award` row's message with the amount as its argument; the
    // converter's rule names text 6101 (KOP-216), whose directive MAP-221 names `{amount}`.
    ("ko.text.6101", &["amount"]),
    // ISV-018 and ISV-041 (MAP-423): the expiry and wear notices carry the item as their argument.
    ("items.expired", &["item"]),
    ("items.broken", &["item"]),
    ("items.worn_out", &["item"]),
    // WAR-050 to WAR-052 (WAR-110): an objective's `notice` goes out with the war first, then the objective's clan,
    // the name, the nation and the objective. The fortress keepers' notices (`server::war::keeper`) are each one
    // objective's own, and no war definition names them.
    ("ko.war.keeper.90", OBJECTIVE_NOTICE),
    ("ko.war.keeper.91", OBJECTIVE_NOTICE),
    ("ko.war.keeper.92", OBJECTIVE_NOTICE),
    ("ko.war.keeper.93", OBJECTIVE_NOTICE),
    ("ko.war.keeper.98", OBJECTIVE_NOTICE),
    ("ko.war.keeper.99", OBJECTIVE_NOTICE),
    ("ko.war.keeper.100", OBJECTIVE_NOTICE),
];

/// WAR-050 to WAR-052: the arguments of a war objective's notice, in the order the server sends them.
const OBJECTIVE_NOTICE: &[&str] = &["war", "clan", "name", "nation", "objective"];

/// STR-005A (Q-1722, Q-1723): the declarations a namespace's source writes, by key. A key of `DECLARED_ARGS` is
/// declared when its text uses at least one placeholder and every placeholder it uses is among the declared names;
/// a text that names no placeholder needs none. The text comes from the user's client, so this is checked per key:
/// a text with a placeholder the declaration lacks keeps the plain form, which binds by first appearance, and the
/// report lists the key. Only the default language is written, so only it declares.
fn declarations(
    file: &str,
    entries: &BTreeMap<String, String>,
    report: &mut Report,
) -> BTreeMap<String, &'static [&'static str]> {
    let mut declared = BTreeMap::new();
    for (key, names) in DECLARED_ARGS {
        let Some(text) = entries.get(key) else {
            continue;
        };
        let mut placeholders = strings::format::placeholders(text).peekable();
        if placeholders.peek().is_none() {
            continue;
        }
        if placeholders.all(|placeholder| names.contains(&placeholder)) {
            declared.insert(key.to_owned(), names);
        } else {
            report.warnings.insert(Warning {
                file: file.into(),
                class: WarningClass::KnownDefect,
                reason: format!(
                    "STR-005A: {key} is written without its argument declaration; its text uses a placeholder the \
                     declaration lacks"
                ),
            });
        }
    }
    declared
}

/// A string source (STR-005): each key's text as a plain string, and each declared key as STR-005A's table entry
/// `<id> = { text = "…", args = ["name", …] }`.
fn source_document(
    entries: &BTreeMap<String, String>,
    declared: &BTreeMap<String, &[&str]>,
) -> FormatResult<String> {
    #[derive(serde::Serialize)]
    struct Declared<'a> {
        text: &'a str,
        args: &'a [&'a str],
    }
    let plain: BTreeMap<&str, &str> = entries
        .iter()
        .filter(|(key, _)| !declared.contains_key(*key))
        .map(|(key, text)| (key.as_str(), text.as_str()))
        .collect();
    let mut document = toml::to_string(&plain)?;
    for (key, &args) in declared {
        let Some(text) = entries.get(key) else {
            continue;
        };
        serde::Serialize::serialize(key, toml::ser::ValueSerializer::new(&mut document))?;
        document.push_str(" = ");
        serde::Serialize::serialize(
            &Declared { text, args },
            toml::ser::ValueSerializer::new(&mut document),
        )?;
        document.push('\n');
    }
    Ok(document)
}

/// Q-1565: the stock-free checks of every written string namespace, listed in the report (MAP-499A, KOP-020).
/// - A string written for a layout control (a `ko.ui.` literal or caption alias, or another namespace's caption
///   alias) or for a binding (every key outside the `ko` namespace, which the engine or profile names by ID) is
///   non-empty, unless the spec writes it empty (MAP-557's party results and block toggles, MAP-673's
///   `quests.tracker.full`, Q-1567). The `ko.text.<id>` rows and the table texts in `ko` are data: a stock row can
///   be empty.
/// - No string still carries a printf directive where the engine declares named placeholders for its key (the
///   pinned `cs-profile` string catalogues and NQP-091's arguments) or MAP-410 names them (`ko.tooltip.<id>`).
fn check_written(file: &str, namespace: &str, entries: &BTreeMap<String, String>, report: &mut Report) {
    for (key, text) in entries {
        let bound = namespace != NAMESPACE || key.starts_with("ko.ui.");
        if bound && text.is_empty() && !crate::profile::npc::written_empty_by_spec(key) {
            report.warnings.insert(Warning {
                file: file.into(),
                class: WarningClass::Absent,
                reason: format!("Q-1565: {key} names a layout control or binding but is written empty"),
            });
        }
        if !printf_placeholders(text).is_empty() && declares_placeholders(key) {
            report.warnings.insert(Warning {
                file: file.into(),
                class: WarningClass::KnownDefect,
                reason: format!(
                    "Q-1565: {key} keeps a printf directive where the engine declares named placeholders"
                ),
            });
        }
    }
}

/// Q-1565: whether the pinned engine fills `key` with named arguments: its `cs-profile` string catalogues with at
/// least one placeholder, and the message keys of NQP-091; and MAP-410's tooltip aliases, whose rows the tooltip
/// fills by the names of `TOOLTIP_TEXTS` (IWN-051).
fn declares_placeholders(key: &str) -> bool {
    catalogue_arguments().any(|(id, names)| id == key && !names.is_empty())
        || crate::profile::npc::NQP_ARGUMENT_KEYS
            .iter()
            .any(|&declared| key == declared || declared.ends_with('.') && key.starts_with(declared))
        || key
            .strip_prefix("ko.tooltip.")
            .and_then(|id| id.parse::<u32>().ok())
            .is_some_and(|id| tooltip_aliases().any(|(alias, names)| alias == id && !names.is_empty()))
}

/// The pinned engine's `cs-profile` string catalogues: each key with the placeholders the engine fills it with.
fn catalogue_arguments() -> impl Iterator<Item = (&'static str, &'static [&'static str])> {
    use cs_profile::engine::{
        familiar_profile::FAMILIAR_STRINGS,
        hud::HudString,
        items_ui::{ItemExtraString, ItemString, MerchantString},
        skills_ui::SkillString,
    };
    HudString::ALL
        .iter()
        .map(|string| string.descriptor())
        .chain(ItemString::ALL.iter().map(|string| string.descriptor()))
        .chain(ItemExtraString::ALL.iter().map(|string| string.descriptor()))
        .chain(MerchantString::ALL.iter().map(|string| string.descriptor()))
        .chain(SkillString::ALL.iter().map(|string| string.descriptor()))
        .chain(FAMILIAR_STRINGS.iter().map(|string| string.descriptor))
        .map(|descriptor| (descriptor.id, descriptor.placeholders))
}

/// KOP-022: the string ID prefix of a layout's literals, `ko.ui.` and the layout's stock path without `.uif`, each
/// folder an ID segment (`ui_us/co_quest_viewer_us.uif` → `ko.ui.ui_us.co_quest_viewer_us`). Code that reads a
/// layout's literal back derives its prefix here, not from a written-out string (KOP-183, Q-1565).
pub(crate) fn layout_prefix(source: &str) -> String {
    let mut prefix = String::from("ko.ui");
    for segment in source.strip_suffix(".uif").unwrap_or(source).split('/') {
        prefix.push('.');
        prefix.push_str(&id_segment(segment));
    }
    prefix
}

fn add_literals(node: &LayoutNode, prefix: &str, entries: &mut BTreeMap<String, String>) -> FormatResult<()> {
    if let Some(TextValue::Literal(tooltip)) = &node.tooltip {
        add_literal(format!("{prefix}.__tooltip"), tooltip, entries)?;
    }
    if let NodeKind::Text(text) = &node.kind
        && let Some(TextValue::Literal(literal)) = &text.text
    {
        add_literal(prefix.to_owned(), literal, entries)?;
    }

    let segments: Vec<_> = node.children.iter().map(|child| id_segment(&child.id)).collect();
    let last: BTreeMap<_, _> = segments
        .iter()
        .enumerate()
        .map(|(index, id)| (id.as_str(), index))
        .collect();
    for (index, (child, id)) in node.children.iter().zip(&segments).enumerate() {
        let path = match (id.is_empty(), last.get(id.as_str()) == Some(&index)) {
            (true, _) => format!("{prefix}.__{index}"),
            (false, true) => format!("{prefix}.{id}"),
            (false, false) => format!("{prefix}.{id}.__duplicate_{index}"),
        };
        add_literals(child, &path, entries)?;
    }
    Ok(())
}

fn add_literal(mut id: String, literal: &str, entries: &mut BTreeMap<String, String>) -> FormatResult<()> {
    if id.len() > 128 {
        id = format!("ko.ui.__long.{}", BlobHash::digest(id.as_bytes()));
    }
    let _: StringId = id.parse()?;
    if entries.insert(id, escape_braces(literal)).is_some() {
        return Err("KOP-022: layout string IDs collide".into());
    }
    Ok(())
}

fn id_segment(value: &str) -> String {
    let mut id = String::new();
    for (i, byte) in value.to_lowercase().bytes().enumerate() {
        match byte {
            // Double underscore introduces an escape or a generated path component.
            b'_' if i == 0 || id.ends_with('_') => id.push_str("__5f"),
            b'a'..=b'z' | b'0'..=b'9' | b'_' => id.push(char::from(byte)),
            _ => {
                let _ = write!(id, "__{byte:02x}");
            }
        }
    }
    id
}

pub(crate) fn escape_braces(text: &str) -> String {
    text.replace('{', "{{").replace('}', "}}")
}

/// Lower-case hex only, with the first digit of each component in the low nibble (KOP-021).
pub(crate) fn rewrite_markup(mut text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    while let Some(start) = text.find("<font color=") {
        output.push_str(&text[..start]);
        let tag = &text[start..];
        let rest = &tag["<font color=".len()..];
        let digits = rest.strip_prefix("@#").or_else(|| rest.strip_prefix('#'));
        if let Some((hex, trailer)) = digits.and_then(|digits| digits.split_at_checked(6))
            && hex.is_ascii()
            && !hex.contains(['<', '>'])
            && let Some(tail) = trailer.strip_prefix("@>").or_else(|| trailer.strip_prefix('>'))
        {
            let nibble = |digit| match digit {
                b'0'..=b'9' => digit - b'0',
                b'a'..=b'f' => digit - b'a' + 10,
                _ => 0,
            };
            output.push_str("<font color=#");
            for [low, high] in hex.as_bytes().as_chunks::<2>().0 {
                let _ = write!(output, "{:02x}", (nibble(*high) << 4) | nibble(*low));
            }
            output.push('>');
            text = tail;
        } else {
            output.push('<');
            text = &tag[1..];
        }
    }
    output.push_str(text);
    output
}

/// MAP-197 rewrites a bound text's printf conversions to its argument names. Without an argument list (KOP-020,
/// Q-1219) each conversion stays as literal text for the caller to report.
/// Returns the number of printf conversions seen, including surplus bound arguments.
pub fn rewrite_placeholders(mut text: &str, arguments: Option<&[&str]>) -> (String, usize) {
    let mut output = String::with_capacity(text.len());
    let mut count = 0;
    while let Some(start) = text.find('%') {
        output.push_str(&escape_braces(&text[..start]));
        let after = &text[start + 1..];
        if let Some(rest) = after.strip_prefix('%') {
            output.push('%');
            text = rest;
        } else if let Some((length, format)) = printf_conversion(after) {
            match arguments {
                Some(names) => {
                    // A name with its own format (`name:spec`) is the binding's and wins over the directive's
                    // (STR-010, Q-1570).
                    if let Some(name) = names.get(count) {
                        if name.contains(':') {
                            let _ = write!(output, "{{{name}}}");
                        } else {
                            let _ = write!(output, "{{{name}{format}}}");
                        }
                    }
                }
                None => output.push_str(&text[start..start + 1 + length]),
            }
            count += 1;
            text = &after[length..];
        } else {
            output.push('%');
            text = after;
        }
    }
    output.push_str(&escape_braces(text));
    (output, count)
}

/// Q-2321: the printf size prefixes a conversion may carry, longest first; each is ignored.
const PRINTF_SIZE_PREFIXES: [&str; 4] = ["I64", "ll", "l", "h"];

/// Q-2321: the printf codes in `text` that C would take as a conversion but the reader does not know (no STR-010
/// placeholder), such as `%c` or `%e`.
pub(crate) fn unknown_printf_codes(mut text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    while let Some(start) = text.find('%') {
        let from = &text[start..];
        if let Some(rest) = from.strip_prefix("%%") {
            text = rest;
            continue;
        }
        match (
            printf_conversion(&from[1..]),
            crate::program_text::printf_length(from),
        ) {
            (None, Some(length)) => {
                found.push(&from[..length]);
                text = &from[length..];
            }
            _ => text = &from[1..],
        }
    }
    found
}

/// A printf directive's length after the `%` and the STR-010 format suffix it maps to. `%0Nd` and `%0Nu` (zero
/// flag, width N 1–9, Q-1570) and `%.Nd` and `%.Nu` (precision N 1–9 alone, the same zero padding in printf,
/// Q-1575) become `:int:0N` (MAP-221, STR-010); `%.Nf` becomes `:float:N` (MAP-221). Every other flag, width and
/// precision is dropped, so bare `%2d` (space padding) stays `{name}`.
pub(crate) fn printf_conversion(text: &str) -> Option<(usize, String)> {
    let mut tail = text.trim_start_matches(['-', '+', '#', '0']);
    let flags = &text[..text.len() - tail.len()];
    let after_flags = tail;
    tail = tail.trim_start_matches(|c: char| c.is_ascii_digit());
    let width = &after_flags[..after_flags.len() - tail.len()];
    let mut precision = None;
    if let Some(after_dot) = tail.strip_prefix('.') {
        tail = after_dot.trim_start_matches(|c: char| c.is_ascii_digit());
        let digits = &after_dot[..after_dot.len() - tail.len()];
        let value = if digits.is_empty() {
            0
        } else {
            digits.parse::<u8>().ok()?
        };
        precision = Some((digits, value));
    }
    // Q-2321 (51g §2.3): a size prefix is ignored, so a later client's `%I64d` (a 64-bit integer) reads as `%d`.
    if let Some(prefix) = PRINTF_SIZE_PREFIXES
        .iter()
        .find(|prefix| tail.starts_with(**prefix))
    {
        tail = &tail[prefix.len()..];
    }
    let format = match *tail.as_bytes().first()? {
        b'd' | b'u'
            if precision.is_none()
                && flags == "0"
                && let [digit @ b'1'..=b'9'] = width.as_bytes() =>
        {
            format!(":int:0{}", char::from(*digit))
        }
        // MAP-221 (Q-1575): a precision on an integer is its minimum digit count (51g §2.3).
        b'd' | b'u'
            if flags.is_empty()
                && width.is_empty()
                && let Some((digits, _)) = precision
                && let [digit @ b'1'..=b'9'] = digits.as_bytes() =>
        {
            format!(":int:0{}", char::from(*digit))
        }
        b's' | b'x' | b'd' | b'u' => String::new(),
        b'f' => format!(":float:{}", precision.map_or(6, |(_, value)| value).min(18)),
        _ => return None,
    };
    Some((text.len() - tail.len() + 1, format))
}

fn write_c6_texts(
    texts: Option<&TextTable>,
    entries: &mut BTreeMap<String, String>,
    mut report: impl FnMut(u32, &str),
) {
    // MAP-673 (Q-1567): the quest tracker's 11809 (`quests.tracker.full`) is checked with the clan and war texts.
    let ids: std::collections::BTreeSet<_> = crate::server::clans::text_ids()
        .chain(crate::server::war::text_ids())
        .chain([11809])
        .collect();
    for id in ids {
        let raw = texts.and_then(|table| {
            let index = table.rows.binary_search_by_key(&id, |row| row.id).ok()?;
            Some(table.rows[index].text.trim())
        });
        let reason = match raw {
            None => "MAP-499A: absent",
            Some("") => "MAP-499A: empty",
            Some(text) => {
                // 51o §7.3: the item counts can have a format token before the untranslated counter.
                let words = if matches!(id, 11854 | 11855) {
                    text.strip_prefix("%d").unwrap_or(text)
                } else {
                    text
                };
                // These known untranslated rows can also retain sentence punctuation.
                let known_untranslated = matches!(id, 11424 | 11805..=11809 | 11850..=11855);
                if !words.contains('?')
                    || !words.chars().all(|c| {
                        c == '?'
                            || c.is_whitespace()
                            || (known_untranslated && matches!(c, '.' | ',' | '!' | ';' | ':'))
                            // MAP-673 (Q-1567): 11809's question marks keep the tracked-quest count (51o §3.7.2).
                            || (id == 11809 && c.is_ascii_digit())
                    })
                {
                    continue;
                }
                "MAP-673: untranslated"
            }
        };
        entries.insert(format!("ko.text.{id}"), String::new());
        report(id, reason);
    }
}

/// MAP-499A (Q-960): a `ko.text.<id>` a profile key or binding names, absent from the operator's text table, is
/// written as the empty string and reported once; the converter never authors substitute wording.
/// MAP-136 (Q-1345): a zone's place name `ko.zone.<full id>.place.<type>` is the stock text 51d §7.3 computes with
/// its first `/` as a line break; later ones stay as text. A text the table lacks is empty (MAP-499A).
fn place_names(entries: &mut BTreeMap<String, String>, report: &mut Report) {
    for (id, text) in report.place_names.clone() {
        write_absent_text(text, STOCK, entries, report);
        let name = entries[&format!("ko.text.{text}")].replacen('/', "<br>", 1);
        entries.insert(id, name);
    }
}

/// MAP-549 (Q-1567): each written zone's `ko.zone.<full id>` alias carries the text MAP-213 gives its `name` (the
/// banner text, else the label text), the title the quest headings name. A text the table lacks is empty
/// (MAP-499A).
fn zone_names(entries: &mut BTreeMap<String, String>, report: &mut Report) {
    for (id, text) in report.zone_names.clone() {
        write_absent_text(text, STOCK, entries, report);
        let name = entries[&format!("ko.text.{text}")].clone();
        entries.insert(format!("ko.zone.{id}"), name);
    }
}

/// MAP-499A: once every profile file and table is written, each `ko.text.<id>` a profile key or binding names that
/// `strings/en/ko.toml` lacks (a client whose text table is smaller than 1534's) is written there as the empty string
/// and reported once, as each writer does for its own texts. Without any, the strings file is left as it is. A client
/// with no stock text table (`has_table` false) gets Q-2120's one line naming the missing table instead of one per text.
pub(crate) fn absent_profile_texts(
    package: &mut Package,
    has_table: bool,
    report: &mut Report,
) -> FormatResult<()> {
    const KO: &str = "strings/en/ko.toml";
    let Some(strings) = package.peek(KO) else {
        return Ok(());
    };
    let (kind, role) = (strings.kind, strings.role);
    let held: toml::Table = toml::from_slice(&strings.bytes)?;
    let mut named = std::collections::BTreeSet::new();
    for id in package.ids() {
        let id = id.as_str();
        if !((id.starts_with("profile/") || id.starts_with("tables/")) && id.ends_with(".toml")) {
            continue;
        }
        let asset = package.peek(id).ok_or("a listed asset is missing")?;
        let document: toml::Table = toml::from_slice(&asset.bytes)?;
        texts_named(&toml::Value::Table(document), &mut named);
    }
    let absent: Vec<u32> = named
        .into_iter()
        .filter(|id| !held.contains_key(&format!("ko.text.{id}")))
        .collect();
    if absent.is_empty() {
        return Ok(());
    }
    let mut text = String::from_utf8(strings.bytes.clone())?;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    if !has_table {
        report.warnings.insert(Warning {
            file: STOCK.to_owned(),
            class: WarningClass::Absent,
            reason: crate::profile::front::NO_TEXT_TABLE.to_owned(),
        });
    }
    let mut entries = BTreeMap::new();
    for id in absent {
        if has_table {
            write_absent_text(id, STOCK, &mut entries, report);
        }
        writeln!(text, "\"ko.text.{id}\" = \"\"")?;
    }
    package.replace(ValidatedAsset::source(KO, kind, role, text)?)
}

/// Q-2588: the profile's own `items.stall.busy_browse` for 2613, whose stock row names a buyer no message carries.
const BUSY_BROWSE_2613: &str = "This user is trading with another user.";

/// Q-2588: whether the run converts a 2613 client, whose few texts of its own differ from 1534's.
fn later_2613(context: &ConversionContext<'_>) -> bool {
    use crate::version::LaterLayouts;
    context
        .options
        .versions
        .as_ref()
        .and_then(|versions| versions.later.as_ref())
        .is_some_and(|later| matches!(later.layouts, LaterLayouts::Ko2613))
}

/// MAP-583 (Q-2630): 1.264's rows that only say no translation is needed are drawn by nothing, so a profile, table or
/// layout of the package that names one as `ko.text.<id>` fails the conversion.
pub(crate) fn no_words_named(package: &Package) -> FormatResult<()> {
    const PREFIX: &[u8] = b"ko.text.";
    let mut found = std::collections::BTreeSet::new();
    for id in package.ids() {
        let id = id.as_str();
        // The profile and table files and the layouts; not the strings, nor the binary assets.
        if id.starts_with("strings/") || !(id.ends_with(".toml") || id.ends_with(".cslayout")) {
            continue;
        }
        let bytes = &package.peek(id).ok_or("a listed asset is missing")?.bytes;
        let mut at = 0;
        while let Some(offset) = bytes[at..]
            .windows(PREFIX.len())
            .position(|window| window == PREFIX)
        {
            let start = at + offset + PREFIX.len();
            let digits = bytes[start..]
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            if let Some(row) = std::str::from_utf8(&bytes[start..start + digits])
                .ok()
                .and_then(|digits| digits.parse::<u32>().ok())
                .filter(|&row| older_words::needs_no_words(row))
            {
                found.insert(format!("{id}: ko.text.{row}"));
            }
            at = start;
        }
    }
    if found.is_empty() {
        return Ok(());
    }
    Err(format!(
        "MAP-583 (Q-2630): these name a 1.264 row that only says no translation is needed: {}",
        found.into_iter().collect::<Vec<_>>().join(", ")
    )
    .into())
}

/// MAP-583 (Q-2588, Q-2636): no printed string holds a printf directive of any kind. The strings checked are each key of
/// the strings files that a profile or table file, a compiled table's cell, an event script or a rule script names,
/// and the aliases the engine reads by their own key (every key outside `ko.`, such as `party.*` and `items.*`), except
/// those named only under `info.groups`, which are compared by key and never printed. A layout's own texts (`ko.ui.*`)
/// are its, not a profile key's. The error names each string with the place that names it.
pub(crate) fn raw_marks(package: &Package) -> FormatResult<()> {
    raw_marks_in(package).map(|_| ())
}

/// MAP-583 (Q-2588, Q-2619): `raw_marks` for the 1.264 client, where a raw mark left is reported, not refused, so
/// that another edition's texts never keep a user from converting.
pub(crate) fn raw_marks_reported(package: &Package, report: &mut Report) -> FormatResult<()> {
    if let Err(error) = raw_marks_in(package) {
        report.warnings.insert(Warning {
            file: STOCK.into(),
            class: WarningClass::KnownDefect,
            reason: format!("{error} (Q-2619: reported for the 1.264 client)"),
        });
    }
    Ok(())
}

/// Every string of the package's strings files, by key.
fn package_strings(package: &Package) -> FormatResult<BTreeMap<String, String>> {
    let mut strings = BTreeMap::new();
    for id in package.ids() {
        let id = id.as_str();
        if id.starts_with("strings/") && id.ends_with(".toml") {
            let asset = package.peek(id).ok_or("a listed asset is missing")?;
            let table: toml::Table = toml::from_slice(&asset.bytes)?;
            for (key, value) in table {
                if let Some(text) = value.as_str() {
                    strings.insert(key, text.to_owned());
                }
            }
        }
    }
    Ok(strings)
}

fn raw_marks_in(package: &Package) -> FormatResult<()> {
    use std::collections::BTreeSet;

    let strings = package_strings(package)?;
    // Each named key, with the first asset that names it.
    let mut named = BTreeMap::<String, String>::new();
    let mut groups = BTreeSet::new();
    for id in package.ids() {
        let id = id.as_str();
        let mut found = BTreeSet::new();
        let toml_file = id.starts_with("profile/") || id.starts_with("tables/");
        if toml_file && id.ends_with(".toml") {
            let asset = package.peek(id).ok_or("a listed asset is missing")?;
            let mut document: toml::Table = toml::from_slice(&asset.bytes)?;
            if let Some(info) = document.get_mut("info").and_then(toml::Value::as_table_mut)
                && let Some(listed) = info.remove("groups")
            {
                keys_named(&listed, &strings, &mut groups);
            }
            keys_named(&toml::Value::Table(document), &strings, &mut found);
        } else if id.ends_with(".csevt") {
            // Q-2636: an event script's texts.
            let asset = package.peek(id).ok_or("a listed asset is missing")?;
            let document: toml::Table = toml::from_slice(&asset.bytes)?;
            keys_named(&toml::Value::Table(document), &strings, &mut found);
        } else if id.ends_with(".luau") {
            // Q-2636: a rule script's string literals.
            let asset = package.peek(id).ok_or("a listed asset is missing")?;
            let source = std::str::from_utf8(&asset.bytes).map_err(|error| error.to_string())?;
            found.extend(
                source
                    .split('"')
                    .skip(1)
                    .step_by(2)
                    .filter(|literal| strings.contains_key(*literal))
                    .map(str::to_owned),
            );
        } else if id.ends_with(".cstbl") {
            // Q-2636: a compiled table's string and text cells.
            let asset = package.peek(id).ok_or("a listed asset is missing")?;
            let table = cs_formats::table::Table::from_bytes(&asset.bytes)?;
            let columns = table.schema().columns().len();
            for row in table.rows() {
                for value in (0..columns).filter_map(|column| row.value(column)) {
                    cell_keys(&value, &strings, &mut found);
                }
            }
        }
        for key in found {
            named.entry(key).or_insert_with(|| id.to_owned());
        }
    }
    let raw: Vec<String> = strings
        .iter()
        .filter(|(key, _)| named.contains_key(*key) || (!key.starts_with("ko.") && !groups.contains(*key)))
        .filter(|(_, text)| has_raw_mark(text))
        .map(|(key, _)| match named.get(key) {
            Some(place) => format!("{key} (named by {place})"),
            None => format!("{key} (read by its own key)"),
        })
        .collect();
    if raw.is_empty() {
        return Ok(());
    }
    Err(format!(
        "MAP-583 (Q-2588, Q-2636): these printed strings still hold a printf directive: {}",
        raw.join(", ")
    )
    .into())
}

/// MAP-552 (Q-2637): no event opens a talk or menu whose text is empty and none of whose choices has a label with
/// text; each one found fails the conversion with its events file and event.
pub(crate) fn empty_talk(package: &Package) -> FormatResult<()> {
    let strings = package_strings(package)?;
    let shown = |key: Option<&toml::Value>| {
        key.and_then(toml::Value::as_str)
            .and_then(|key| strings.get(key))
            .is_some_and(|text| !text.trim().is_empty())
    };
    let mut found = Vec::new();
    for id in package.ids() {
        let id = id.as_str();
        if !id.ends_with(".csevt") {
            continue;
        }
        let asset = package.peek(id).ok_or("a listed asset is missing")?;
        let document: toml::Table = toml::from_slice(&asset.bytes)?;
        let events = document
            .get("event")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten();
        for event in events {
            let operations = event
                .get("do")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten();
            for operation in operations {
                if !matches!(
                    operation.get("op").and_then(toml::Value::as_str),
                    Some("menu" | "say")
                ) {
                    continue;
                }
                let labelled = operation
                    .get("choices")
                    .and_then(toml::Value::as_array)
                    .into_iter()
                    .flatten()
                    .any(|choice| shown(choice.get("label")));
                if !shown(operation.get("text")) && !labelled {
                    let event = event
                        .get("id")
                        .and_then(toml::Value::as_integer)
                        .unwrap_or_default();
                    found.push(format!("{id} event {event}"));
                }
            }
        }
    }
    if found.is_empty() {
        return Ok(());
    }
    Err(format!(
        "MAP-552 (Q-2637): these open a talk or menu with no text and no labelled choice: {}",
        found.join(", ")
    )
    .into())
}

/// The keys of `strings` that a compiled table's cell holds, in lists too.
fn cell_keys(
    value: &cs_formats::table::Value<'_>,
    strings: &BTreeMap<String, String>,
    found: &mut std::collections::BTreeSet<String>,
) {
    use cs_formats::table::Value;
    match value {
        Value::Str(text) | Value::Text(text) if strings.contains_key(*text) => {
            found.insert((*text).to_owned());
        }
        Value::List(items) => items.iter().for_each(|item| cell_keys(item, strings, found)),
        _ => {}
    }
}

/// KOP-020 (Q-1219, Q-2636): the stock texts that keep a printf directive no binding rewrites, counted once on the
/// strings as the package holds them, after every rewrite: one line, since MAP-583's check over the whole package
/// shows that nothing prints one.
pub(crate) fn printf_rows_line(package: &Package, report: &mut Report) -> FormatResult<()> {
    let count = package_strings(package)?
        .iter()
        .filter(|(key, text)| key.starts_with("ko.text.") && has_raw_mark(text))
        .count();
    if count > 0 {
        report.warnings.insert(Warning {
            file: STOCK.into(),
            class: WarningClass::KnownDefect,
            reason: format!(
                "KOP-020 (Q-2636): {count} texts keep a printf directive no binding rewrites; nothing prints them"
            ),
        });
    }
    Ok(())
}

/// The string values in `value`, at any depth, that are keys of `strings`.
fn keys_named(
    value: &toml::Value,
    strings: &BTreeMap<String, String>,
    named: &mut std::collections::BTreeSet<String>,
) {
    match value {
        toml::Value::String(text) if strings.contains_key(text) => {
            named.insert(text.clone());
        }
        toml::Value::Array(items) => items.iter().for_each(|item| keys_named(item, strings, named)),
        toml::Value::Table(table) => table.values().for_each(|item| keys_named(item, strings, named)),
        _ => {}
    }
}

/// Whether `text` holds a printf directive of any kind (Q-2636): `%`, flags, width, precision, a length modifier and a
/// conversion letter. `%%` is a literal percent sign, and a `%` followed by a space is a literal one too ("% increase").
fn has_raw_mark(text: &str) -> bool {
    const LENGTHS: [&str; 11] = ["I64", "I32", "hh", "ll", "h", "l", "L", "j", "z", "t", "I"];
    const CONVERSIONS: &str = "diouxXeEfFgGaAcspn";
    let number = |text: &str| {
        text.trim_start_matches(|c: char| c.is_ascii_digit() || c == '*')
            .to_owned()
    };
    let mut rest = text;
    while let Some(at) = rest.find('%') {
        let after = &rest[at + 1..];
        if let Some(next) = after.strip_prefix('%') {
            rest = next;
            continue;
        }
        let mut tail = number(after.trim_start_matches(['-', '+', '#', '0']));
        if let Some(precision) = tail.strip_prefix('.') {
            tail = number(precision);
        }
        let tail = LENGTHS
            .iter()
            .find_map(|length| tail.strip_prefix(length))
            .unwrap_or(&tail);
        if tail.starts_with(|c: char| CONVERSIONS.contains(c)) {
            return true;
        }
        rest = after;
    }
    false
}

/// Each `ko.text.<id>` string value in `value`, at any depth.
fn texts_named(value: &toml::Value, named: &mut std::collections::BTreeSet<u32>) {
    match value {
        toml::Value::String(text) => {
            if let Some(id) = text.strip_prefix("ko.text.").and_then(|id| id.parse().ok()) {
                named.insert(id);
            }
        }
        toml::Value::Array(items) => items.iter().for_each(|item| texts_named(item, named)),
        toml::Value::Table(table) => table.values().for_each(|item| texts_named(item, named)),
        _ => {}
    }
}

/// MAP-499A (Q-2188): the absent texts the v1068 client draws from its own text for the same element, each with that
/// text and what follows it: the inventory weight line (2603), which it builds from 6605 and the two values, and the
/// tooltip's unique grade line (4585), the same grade text in its grade rows 4560 – 4564.
const OLDER_TEXTS: [(u32, u32, &str); 2] = [
    (2603, 6605, "{weight:float:1}/{capacity:float:1}"),
    (4585, 4561, ""),
];

/// MAP-499A (Q-2188): text `id`, when the client's table lacks it and holds `older`, as `older` followed by `suffix`,
/// reported.
fn older_text(
    id: u32,
    older: u32,
    suffix: &str,
    entries: &mut BTreeMap<String, String>,
    report: &mut Report,
) {
    let key = format!("ko.text.{id}");
    if entries.contains_key(&key) {
        return;
    }
    let Some(text) = entries.get(&format!("ko.text.{older}")) else {
        return;
    };
    entries.insert(key, format!("{text}{suffix}"));
    report.warnings.insert(crate::report::Warning {
        file: STOCK.into(),
        class: crate::report::WarningClass::Absent,
        reason: format!(
            "text {id} is absent; it takes text {older}, the client's own text for it (MAP-499A, Q-2188)"
        ),
    });
}

fn write_absent_text(id: u32, file: &str, entries: &mut BTreeMap<String, String>, report: &mut Report) {
    let key = format!("ko.text.{id}");
    if entries.contains_key(&key) {
        return;
    }
    entries.insert(key, String::new());
    report.warnings.insert(crate::report::Warning {
        file: file.into(),
        class: crate::report::WarningClass::Absent,
        reason: format!("text {id} is absent; written empty (MAP-499A)"),
    });
}

/// MAP-408: the character page's line formats. They are the placeholders and punctuation MAP-408 gives, not stock
/// wording; the stock texts they sit beside (nation 3101–3103, title tooltips 15800–15805) are bound as
/// `ko.text.<id>`.
pub(crate) const STATUS_STATS: [&str; 5] = ["str", "sta", "dex", "cha", "int"];
pub(crate) const STATUS_RESISTANCES: [&str; 6] = [
    "res_fire",
    "res_cold",
    "res_lightning",
    "res_magic",
    "res_curse",
    "res_poison",
];

fn status_formats(entries: &mut BTreeMap<String, String>, report: &mut Report) {
    for id in [3101, 3102, 3103, 15800, 15801, 15802, 15803, 15804, 15805] {
        write_absent_text(id, STOCK, entries, report);
    }
    let mut formats = vec![
        ("ko.status.name".to_owned(), "{name}".to_owned()),
        ("ko.status.class".to_owned(), "{class}".to_owned()),
        ("ko.status.level".to_owned(), "{level}".to_owned()),
        (
            "ko.status.experience".to_owned(),
            "{experience} / {experience_next}".to_owned(),
        ),
        (
            "ko.status.national_points".to_owned(),
            "{stat.national_points} / {stat.national_points_month}".to_owned(),
        ),
        ("ko.status.attack".to_owned(), "{stat.attack}".to_owned()),
        ("ko.status.defence".to_owned(), "{stat.defence}".to_owned()),
        ("ko.status.manner".to_owned(), "{stat.manner}".to_owned()),
        (
            "ko.status.stat_points".to_owned(),
            "{stat.free_stat_points}".to_owned(), // MAP-408 (Q-1330)
        ),
        // MAP-408 (Q-2057): the 1.298 page's lines; the weight has no spaces, as the 1.298 client draws it.
        ("ko.status.hp".to_owned(), "{hp} / {hp_max}".to_owned()),
        ("ko.status.mp".to_owned(), "{mp} / {mp_max}".to_owned()),
        ("ko.status.weight".to_owned(), "{weight}/{capacity}".to_owned()),
    ];
    for stat in STATUS_STATS {
        formats.push((
            format!("ko.status.{stat}.raised"),
            format!("{{stat.{stat}.base}}(+{{stat.{stat}.bonus}})"),
        ));
        formats.push((
            format!("ko.status.{stat}.lowered"),
            format!("{{stat.{stat}.base}}({{stat.{stat}.bonus}})"),
        ));
        formats.push((format!("ko.status.{stat}.plain"), format!("{{stat.{stat}.base}}")));
    }
    for stat in STATUS_RESISTANCES {
        formats.push((format!("ko.status.{stat}"), format!("{{stat.{stat}}}")));
    }
    entries.extend(formats);
}

// MAP-786, MAP-845, KOP-285 and KOP-319.
fn c7_texts(
    entries: &mut BTreeMap<String, String>,
    items: &mut BTreeMap<String, String>,
    later_2613: bool,
    report: &mut Report,
) {
    for (namespace, aliases) in [
        (
            "ko",
            &[
                ("ko.stall.room", 16006),
                ("ko.mall.confirm_open", 10507),
                ("ko.mall.no_space", 10208),
                ("ko.mall.unavailable", 10209),
                ("ko.mall.in_shop", 10503),
                ("ko.mall.in_trade", 10502),
                ("ko.rental.unavailable", 10747),
                ("ko.rental.level_max", 10711),
            ][..],
        ),
        (
            "items",
            &[
                ("items.trade.block.on", 7600),
                ("items.trade.block.off", 7602),
                ("items.stall.cannot", 7701),
                ("items.stall.confirm_price", 7704),
                ("items.stall.confirm_buy", 7705),
                ("items.stall.quit_confirm", 7660),
                ("items.stall.opened", 7706),
                ("items.stall.closed", 7707),
                ("items.stall.advert_location", 7700),
                ("items.stall.sold", 7703),
                ("items.stall.busy_browse", 7702),
                ("items.stall.sealed", 15102),
                ("items.form.too_low", 10351),
                ("items.form.in_form", 10353),
            ][..],
        ),
    ] {
        for &(key, id) in aliases {
            write_absent_text(id, STOCK, entries, report);
            let mut value = entries[&format!("ko.text.{id}")].clone();
            if matches!(id, 7704 | 7705) {
                value = value.replace("{price}", "{price:int:grouped}");
            }
            // Q-2588: 2613's row names the other buyer, whom no message carries: the profile's own line there.
            if later_2613 && key == "items.stall.busy_browse" {
                value = BUSY_BROWSE_2613.to_owned();
            }
            if namespace == "ko" {
                entries.insert(key.into(), value);
            } else {
                items.insert(key.into(), value);
            }
        }
    }
    for id in [
        1511, 1513, 7045, 7681, 10350, 10352, 14030, 14031, 14032, 14033, 14034, 14035, 14036, 15118, 15119,
        15121,
    ] {
        write_absent_text(id, STOCK, entries, report);
    }
    for (key, layout) in [
        ("items.stall.count_prompt", "co_tradecount"),
        ("items.stall.price_prompt", "co_tradeprice"),
    ] {
        let value = entries
            .iter()
            .filter_map(|(id, text)| {
                if !id.starts_with("ko.ui.") || !id.contains(layout) {
                    return None;
                }
                if id.ends_with(".text_title") {
                    return Some((usize::MAX, text));
                }
                let (_, index) = id.rsplit_once(".text_title.__duplicate_")?;
                Some((index.parse::<usize>().ok()?, text))
            })
            .min_by_key(|(index, _)| *index);
        if value.is_none() {
            report.warnings.insert(Warning {
                file: layout.into(),
                class: WarningClass::Absent,
                reason: format!("MAP-499A: {key} layout caption absent; written empty"),
            });
        }
        items.insert(
            key.into(),
            value.map_or_else(String::new, |(_, text)| text.clone()),
        );
    }
    for (id, old, new) in [
        (4586, "{name}", "{sealed_name}"),
        (4587, "{level}", "{sealed_level}"),
        (4588, "{progress:float:0}", "{sealed_progress}"),
        (14028, "", "{sealed_race}"),
        (14029, "", "{sealed_class}"),
    ] {
        write_absent_text(id, STOCK, entries, report);
        let value = &entries[&format!("ko.text.{id}")];
        let template = if value.is_empty() {
            String::new()
        } else if old.is_empty() {
            format!("{value}{new}")
        } else {
            value.replace(old, new)
        };
        entries.insert(format!("ko.seal.tooltip.{id}"), template);
    }
    // Q-2600: a stall's price is written as the shop's, with thousands separators.
    write_absent_text(4523, STOCK, entries, report);
    let stall_price = rename_placeholders(&entries["ko.text.4523"], &["stall_price:int:grouped"]);
    entries.insert("ko.stall.price".into(), stall_price);
    let greeting = entries
        .iter()
        .find(|(id, _)| id.starts_with("ko.ui.") && id.contains("co_fortune") && id.ends_with(".str_2_1"));
    let caption = if let Some((_, caption)) = greeting {
        caption.as_str()
    } else {
        report.warnings.insert(Warning {
            file: "ui_us/co_fortune_us.uif".into(),
            class: WarningClass::Absent,
            reason: "MAP-499A: fortune greeting layout caption absent; written empty".into(),
        });
        ""
    };
    entries.insert(
        "ko.fortune.greeting".into(),
        format!("<font color=#ffff00>{{name}}</font>{caption}"),
    );
    entries.extend([
        ("ko.seal.empty".into(), "(empty)".into()),
        ("ko.preview.page".into(), "{page}/{pages}".into()),
        ("ko.seal.slot".into(), "{name}, level {level} {class}".into()),
        ("ko.seal.money".into(), "{money:int:grouped}".into()),
    ]);
    items.extend(
        [
            ("items.mall.balance", "Mall points: {balance:int:grouped}"),
            ("items.mall.price", "Price : {mall_price:int:grouped} mall points"),
            (
                "items.mall.confirm",
                "Buy {item} ({count}) for {price:int:grouped} mall points? You have {balance:int:grouped}.",
            ),
            ("items.mall.bought", "Bought {item}."),
            ("items.mall.limit", "You cannot buy this offer any more."),
            ("items.mall.no_points", "You do not have enough mall points."),
            ("items.mall.to_storage", "The item was delivered to your storage."),
            ("items.fortune.used", "You have already drawn your fortune today."),
            ("items.seal.leader", "A clan leader cannot be sealed."),
            (
                "items.seal.office",
                "A character holding an office cannot be sealed.",
            ),
            (
                "items.seal.level",
                "That character's level is too low to be sealed.",
            ),
            ("items.seal.nation", "That character cannot join this account."),
        ]
        .map(|(key, value)| (key.into(), value.into())),
    );
}

/// OPS-030A: the string IDs the server sends in its own notices, which `cs-pack release` requires in every published
/// package set (namespace, ID, text), with OPS-030A's default English. Their placeholders are the arguments the
/// server sends: SRV-003's `{seconds}`, GM-011's `{name}` and `{reporter}`.
pub(crate) const SERVER_NOTICES: [(&str, &str, &str); 2] = [
    (
        "server",
        "server.shutdown_countdown",
        "The server restarts in {seconds} seconds.",
    ),
    ("report", "report.new", "{reporter} reported {name}."),
];

/// MAP-845 (IXC-080): the item extras' fixed string IDs, which the engine's catalogue requires whatever the profile
/// binds: each takes the text MAP-845 names, the one the written profile binds (`server/c7/item_extras_ui.toml`).
/// `c7_texts` has written every text it reads.
pub(crate) const IXC_TEXTS: [(&str, &str); 14] = [
    ("ixc.form.group", "ko.text.10350"),
    ("ixc.form.too_low", "ko.text.10351"),
    ("ixc.form.confirm_text", "ko.text.10352"),
    ("ixc.form.in_form", "ko.text.10353"),
    ("ixc.seal.confirm_seal_text", "ko.text.14035"),
    ("ixc.seal.confirm_unseal_text", "ko.text.14036"),
    ("ixc.seal.slot", "ko.seal.slot"),
    ("ixc.seal.text.code_missing", "ko.text.1511"),
    ("ixc.seal.text.no_slot", "ko.text.1513"),
    ("ixc.seal.text.sealed", "ko.text.14031"),
    ("ixc.seal.text.seal_failed", "ko.text.14032"),
    ("ixc.seal.text.released", "ko.text.14033"),
    ("ixc.seal.text.release_failed", "ko.text.14034"),
    ("ixc.seal.text.info_failed", "ko.text.7045"),
];

fn ixc_texts(entries: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    IXC_TEXTS
        .iter()
        .map(|&(id, source)| (id.to_owned(), entries[source].clone()))
        .collect()
}

/// MAP-751 (Q-2601): the familiar tooltip's texts whose argument the tooltip gives as a written text.
const FAMILIAR_TOOLTIP_ALIASES: [(u32, &str); 2] = [(4588, "progress"), (4589, "satiety")];

/// `text` with each `{name:format}` placeholder as `{name}`.
fn plain_placeholder(text: &str, name: &str) -> String {
    let open = format!("{{{name}:");
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(&open) {
        let Some(end) = rest[at..].find('}') else {
            break;
        };
        output.push_str(&rest[..at]);
        output.push('{');
        output.push_str(name);
        output.push('}');
        rest = &rest[at + end + 1..];
    }
    output.push_str(rest);
    output
}

// MAP-751 and KOP-268. String namespaces follow the public detail IDs.
fn companion_texts(
    entries: &mut BTreeMap<String, String>,
    report: &mut Report,
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    for id in (14000..=14039)
        .chain(7671..=7676)
        .chain(9200..=9206)
        .chain(9300..=9306)
        .chain(4586..=4589)
    {
        write_absent_text(id, STOCK, entries, report);
    }
    // MAP-751 (Q-2601): the familiar's tooltip gives its progress and satiety as texts already written by their
    // formats, so its rows name copies of 4588 and 4589 whose arguments are plain.
    for (id, name) in FAMILIAR_TOOLTIP_ALIASES {
        let text = plain_placeholder(&entries[&format!("ko.text.{id}")], name);
        entries.insert(format!("ko.fam.tooltip.{id}"), text);
    }
    let no_pet = "No pet is equipped.";
    entries.insert("ko.extra.no_pet".into(), no_pet.into());
    let mut familiar = BTreeMap::from([("familiars.none_worn".into(), no_pet.into())]);
    for (key, id) in [
        ("name_invalid", 14013),
        ("name_taken", 14016),
        ("limit", 14015),
        ("cannot_hatch", 14014),
        ("loot_too_far", 14039),
        ("none", 14017),
        ("not_familiar_skill", 14018),
    ] {
        familiar.insert(
            format!("familiars.{key}"),
            entries[&format!("ko.text.{id}")].clone(),
        );
    }
    (
        familiar,
        BTreeMap::from([("guards.limit".into(), entries["ko.text.7672"].clone())]),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn map_410_tooltip_aliases_rename_placeholders_in_order() {
        use super::rename_placeholders;
        assert_eq!(rename_placeholders("A : {value}", &["defence"]), "A : {defence}");
        assert_eq!(
            rename_placeholders("R : {arg1:float:2}", &["reach"]),
            "R : {reach:float:2}"
        );
        assert_eq!(
            rename_placeholders("{{x}} {arg1} ~ {arg2}", &["level_min", "level_max"]),
            "{{x}} {level_min} ~ {level_max}"
        );
        assert_eq!(
            rename_placeholders("P : {buy_price}", &["buy_price:int:grouped"]),
            "P : {buy_price:int:grouped}"
        );
    }

    use super::*;

    // MAP-407 (Q-2606): the bag's and the destroy panel's questions are the English layout's texts, before a later
    // client's window and its other-language twin; alone, the other layout's; absent, empty.
    #[test]
    fn map_407_q_2606_the_bag_question_is_the_english_layout_s_text() {
        let entries = BTreeMap::from([
            (
                "ko.ui.ui.co_inventory.base_bag.string_bag".into(),
                "Synthetic other".into(),
            ),
            (
                "ko.ui.ui.co_inventory_us.base_bag.string_bag".into(),
                "Synthetic bag".into(),
            ),
            (
                "ko.ui.ui.re_inventory.base_bag.string_bag".into(),
                "Synthetic later".into(),
            ),
            (
                "ko.ui.ui.co_inventory.area_samma.string_destroy".into(),
                "Synthetic destroy".into(),
            ),
            (
                "ko.ui.ui.co_inventory.base_bag.string_bags".into(),
                "Synthetic longer".into(),
            ),
        ]);
        assert_eq!(layout_text(&entries, "base_bag", "string_bag"), "Synthetic bag");
        assert_eq!(
            layout_text(&entries, "area_samma", "string_destroy"),
            "Synthetic destroy"
        );
        assert_eq!(layout_text(&entries, "base_bag", "string_destroy"), "");
        assert_eq!(layout_text(&BTreeMap::new(), "base_bag", "string_bag"), "");
    }

    // TST-044 (Q-1330): MAP-408's bonus-point text shows the pool level_rewards fills.
    #[test]
    fn map_408_bonus_points_show_the_free_stat_pool() {
        let mut entries = BTreeMap::new();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        status_formats(&mut entries, &mut report);
        assert_eq!(entries["ko.status.stat_points"], "{stat.free_stat_points}");
    }

    #[test]
    fn map_874_sale_board_composites_and_fees() {
        let rows = BTreeMap::from([
            ("ko.text.4533".into(), "Tokens".into()),
            ("ko.text.3503".into(), " received the request".into()),
            (
                "ko.text.6304".into(),
                rewrite_placeholders("Pay %d?", Some(&["fee"])).0,
            ),
        ]);
        let board = sale_board_texts(&rows);
        assert_eq!(board["board.sale.price"], "{price} Tokens");
        assert_eq!(board["board.sale.trade_sent"], "{name} received the request");
        assert_eq!(board["board.sale.confirm_register.buy"], "Pay {fee}?");
        assert!(board["board.sale.confirm_register.sell"].is_empty());
    }

    #[test]
    fn map_786_and_845_c7_aliases_keep_operator_text_and_report_absence() {
        let mut entries = BTreeMap::from([("ko.text.7704".into(), "Sample {price}".into())]);
        let mut items = BTreeMap::new();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        c7_texts(&mut entries, &mut items, false, &mut report);
        assert_eq!(items["items.stall.confirm_price"], "Sample {price:int:grouped}");
        assert_eq!(items["items.form.too_low"], "");
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.reason.contains("10351"))
        );
    }

    /// Writes a synthetic stock text table (51g §1) through the registered reader and the strings writer.
    fn write_texts(rows: &[(u32, &str)], package: Package) -> Package {
        convert_texts(rows, &[], false, package).0
    }

    /// The text table of `rows` and the synthetic `layouts` (client path, `.uif` bytes) through their real readers,
    /// the layouts through the layout writer, then the strings writer; with `server`, as a server conversion does.
    fn convert_texts(
        rows: &[(u32, &str)],
        layouts: &[(&str, Vec<u8>)],
        server: bool,
        package: Package,
    ) -> (Package, Report) {
        convert_texts_with(rows, layouts, server, Default::default(), package)
    }

    /// As [`convert_texts`], with what the settings writer wrote (KOP-140).
    fn convert_texts_with(
        rows: &[(u32, &str)],
        layouts: &[(&str, Vec<u8>)],
        server: bool,
        settings: settings::Written,
        package: Package,
    ) -> (Package, Report) {
        convert_texts_as(rows, layouts, server, settings, false, package)
    }

    /// As [`convert_texts_with`]; with `items`, as a run that converted the item table.
    fn convert_texts_as(
        rows: &[(u32, &str)],
        layouts: &[(&str, Vec<u8>)],
        server: bool,
        settings: settings::Written,
        items: bool,
        mut package: Package,
    ) -> (Package, Report) {
        use crate::{layout::LayoutFormat, plugin::RegisteredFormat};

        // 51g §1: column count, column types (u32, string), row count, rows; then the table obfuscation.
        let mut bytes: Vec<_> = [2_u32, 6, 7, rows.len() as u32]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        // A row's text is stored in the table's code page (Windows-1252), or as UTF-8 when that cannot hold it.
        for (id, text) in rows {
            let text = ko_formats::text::encode_windows1252(text)
                .unwrap_or(std::borrow::Cow::Borrowed(text.as_bytes()));
            bytes.extend(id.to_le_bytes());
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(text.iter());
        }
        let mut key = 0x0816_u16;
        for byte in &mut bytes {
            *byte ^= (key >> 8) as u8;
            key = key
                .wrapping_add(u16::from(*byte))
                .wrapping_mul(0x6081)
                .wrapping_add(0x1608);
        }
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("data")).unwrap();
        let path = directory.path().join(STOCK);
        std::fs::write(&path, bytes).unwrap();
        for (source, layout) in layouts {
            let path = directory.path().join(source);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, layout).unwrap();
        }
        let index = ClientIndex::build(directory.path()).unwrap();
        let mut parsed = BTreeMap::from([(
            STOCK.to_owned(),
            RegisteredFormat::read(&StringsFormat, STOCK, std::fs::File::open(path).unwrap().into()).unwrap(),
        )]);
        for (source, _) in layouts {
            let file = DataFile::from(std::fs::File::open(directory.path().join(source)).unwrap());
            let layout = RegisteredFormat::read(&LayoutFormat, source, file).unwrap();
            parsed.insert((*source).to_owned(), layout);
        }
        let context = ConversionContext {
            index: &index,
            parsed: &parsed,
            texture_uses: &BTreeMap::new(),
            options: &Default::default(),
            package: None,
            unresolved: None,
        };
        for (source, _) in layouts {
            let (converted, _) =
                RegisteredFormat::convert(&LayoutFormat, source, &parsed[*source], &context).unwrap();
            let assets = converted
                .assets
                .into_iter()
                .map(|asset| ValidatedAsset::new(asset).unwrap());
            package.add(assets.collect()).unwrap();
        }
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        if items {
            report.items = Some(Default::default());
        }
        if server {
            use crate::server::{NpcHostility, ServerData};
            use ko_formats::server_export::ServerExport;
            let data = ServerData::new(
                Default::default(),
                ServerExport {
                    manifest: Default::default(),
                    tables: Default::default(),
                    maps: Vec::new(),
                    quests: Vec::new(),
                    unknown_files: Vec::new(),
                    accepted_not_read: Default::default(),
                    backup: None,
                    findings: Vec::new(),
                },
                NpcHostility::Literal,
            );
            report.server = Some(data.report());
        }
        write(
            &context,
            Default::default(),
            false,
            settings,
            &mut report,
            &mut package,
        )
        .unwrap();
        (package, report)
    }

    // KOP-140 (CONV-062): with the settings defaults but no helper window, the `settings` namespace and the
    // `ko.settings.*` messages are written; the setup window's labels and the helper's stock texts are not. With the
    // helper and the setup window, both are.
    #[test]
    fn kop_140_settings_strings_without_the_helper_window() {
        let read = |package: &Package, id: &str| {
            let asset = package.asset(&id.parse().unwrap()).unwrap();
            let namespace = id.trim_start_matches("strings/en/").trim_end_matches(".toml");
            cs_formats::strings::parse_source("en", namespace, &asset.bytes).unwrap()
        };
        let defaults_only = settings::Written {
            defaults: true,
            helper: false,
            setup: false,
        };
        let (package, report) = convert_texts_with(&[], &[], false, defaults_only, Package::default());
        let labels = read(&package, "strings/en/settings.toml");
        assert!(labels.entries.contains_key("settings.label.video.window_mode"));
        assert!(labels.entries.keys().all(|key| key.0.starts_with("settings.")));
        let ko = read(&package, "strings/en/ko.toml");
        let messages: toml::Table =
            toml::from_str(include_str!("../profile/settings/messages.toml")).unwrap();
        for id in messages.keys() {
            assert!(ko.entries.contains_key(id.as_str()), "{id}");
        }
        assert!(!ko.entries.keys().any(|key| key.0.starts_with("ko.setup.")));
        assert!(!ko.entries.contains_key("ko.text.7351"));
        assert!(
            !report
                .warnings
                .iter()
                .any(|warning| warning.reason.contains("text 7351"))
        );

        let all = settings::Written {
            defaults: true,
            helper: true,
            setup: true,
        };
        let (package, report) = convert_texts_with(&[], &[], false, all, Package::default());
        let ko = read(&package, "strings/en/ko.toml");
        assert!(ko.entries.contains_key("ko.setup.title"));
        assert!(ko.entries.contains_key("ko.text.7351"));
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.reason.contains("text 7351"))
        );

        // Without the settings file, neither namespace has settings strings.
        let (package, _) = convert_texts(&[], &[], false, Package::default());
        assert!(
            package
                .asset(&"strings/en/settings.toml".parse().unwrap())
                .is_none()
        );
        let ko = read(&package, "strings/en/ko.toml");
        assert!(!ko.entries.keys().any(|key| key.0.starts_with("ko.settings.")));
    }

    /// A synthetic `.uif` (51f): a window whose `group_bottom` holds a button per `(id, caption)`, each with an
    /// unnamed text child carrying the caption; no caption, no text child.
    fn viewer_uif(buttons: &[(&str, Option<&str>)]) -> Vec<u8> {
        fn string(bytes: &mut Vec<u8>, text: &str) {
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(text.bytes());
        }
        // A node of version 0: name, children (type, node), ID, region, drag rectangle, style, role index, tooltip,
        // open and close sounds, then the control's own fields.
        fn node(id: &str, children: &[(i32, Vec<u8>)], control: &[u8]) -> Vec<u8> {
            let mut bytes = Vec::new();
            string(&mut bytes, id);
            bytes.extend((children.len() as i16).to_le_bytes());
            bytes.extend(0_i16.to_le_bytes());
            for (kind, child) in children {
                bytes.extend(kind.to_le_bytes());
                bytes.extend(child);
            }
            string(&mut bytes, id);
            bytes.extend([0, 0, 64, 16].into_iter().flat_map(i32::to_le_bytes));
            bytes.extend([0; 24]);
            for _ in 0..3 {
                string(&mut bytes, "");
            }
            bytes.extend(control);
            bytes
        }
        let buttons = buttons
            .iter()
            .map(|(id, caption)| {
                let text = caption.map(|caption| {
                    // No font, a colour, then the text.
                    let mut control = vec![0; 8];
                    string(&mut control, caption);
                    (6, node("", &[], &control))
                });
                // The click rectangle, hover and click sounds.
                let mut control = vec![0; 16];
                string(&mut control, "");
                string(&mut control, "");
                (1, node(id, &Vec::from_iter(text), &control))
            })
            .collect::<Vec<_>>();
        node("base", &[(0, node("group_bottom", &buttons, &[]))], &[])
    }

    // TST-044 (Q-1565): KOP-183's quest choice labels through the real layout reader and the strings writer. The
    // viewer layout's literals are written under the prefix its own path gives (`ko.ui.ui_us.co_quest_viewer_us.`),
    // and the labels take the buttons' captions; a caption the layout lacks fails the conversion (an error), and the
    // empty label is listed by the written-string check. A client without the layout at all reports both labels absent.
    #[test]
    fn kop_183_quest_viewer_labels_are_the_layout_captions_q_1565() {
        let source = crate::profile::npc::QUEST_VIEWER;
        let viewer = viewer_uif(&[
            ("btn_accept", Some("Synthetic yes")),
            ("btn_giveup", Some("Synthetic drop")),
            ("btn_close", Some("Synthetic no")),
        ]);
        let (package, report) = convert_texts(&[], &[(source, viewer)], true, Package::default());
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        assert_eq!(table.get("ko.ui.quest_viewer.btn_accept"), Some("Synthetic yes"));
        assert_eq!(table.get("ko.ui.quest_viewer.btn_close"), Some("Synthetic no"));
        let literal = layout_prefix(source) + ".group_bottom.btn_accept.__0";
        assert_eq!(table.get(&literal), Some("Synthetic yes"));
        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.reason.contains("quest_viewer")),
            "{:?}",
            report.warnings
        );

        let viewer = viewer_uif(&[("btn_accept", Some("Synthetic yes")), ("btn_close", None)]);
        let (package, report) = convert_texts(&[], &[(source, viewer)], true, Package::default());
        let errors: Vec<_> = report
            .errors
            .iter()
            .map(|error| (error.file.as_str(), error.stage))
            .collect();
        assert_eq!(errors, [(source, crate::report::ErrorStage::Convert)]);
        assert!(
            report
                .errors
                .first()
                .unwrap()
                .reason
                .contains("ko.ui.quest_viewer.btn_close")
        );
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        assert_eq!(table.get("ko.ui.quest_viewer.btn_accept"), Some("Synthetic yes"));
        assert_eq!(table.get("ko.ui.quest_viewer.btn_close"), Some(""));
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.file == "strings/en/ko.toml"
                    && warning.reason.contains("ko.ui.quest_viewer.btn_close"))
        );

        // A client with no viewer layout at all: the labels are written empty and reported absent, not an error.
        let (package, report) = convert_texts(&[], &[], true, Package::default());
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        for control in ["btn_accept", "btn_close"] {
            let id = format!("ko.ui.quest_viewer.{control}");
            assert_eq!(table.get(&id), Some(""));
            assert!(
                report
                    .warnings
                    .iter()
                    .any(|warning| warning.file == source && warning.reason.contains(&id)),
                "{:?}",
                report.warnings
            );
        }
    }

    // TST-044 (Q-1565): MAP-558's quest texts take NQP-091's placeholders (`{title}`, `{levels:int}`) whatever
    // directive the stock text uses, and no written quest string keeps a directive. A directive left on a declared
    // key is listed (here a synthetic `%d` in 7447, which `quests.journal.count` copies after its `{count:int}`).
    #[test]
    fn map_558_quest_texts_take_the_declared_placeholders_q_1565() {
        for (title, guide) in [
            ("Synthetic << %s >>", "Synthetic +%d levels"),
            ("<%d>", "Synthetic %u"),
        ] {
            let rows = [(7420, title), (10100, guide), (7447, "Synthetic %d")];
            let (package, report) = convert_texts(&rows, &[], true, Package::default());
            let asset = package.asset(&"strings/en/quests.toml".parse().unwrap()).unwrap();
            let quests = strings::parse_source(LANGUAGE, "quests", &asset.bytes).unwrap();
            let expected_title = title.replace("%s", "{title}").replace("%d", "{title}");
            assert_eq!(quests.get("quests.progress.title"), Some(expected_title.as_str()));
            let expected_guide = guide.replace("%d", "{levels:int}").replace("%u", "{levels:int}");
            assert_eq!(quests.get("quests.guide.too_high"), Some(expected_guide.as_str()));
            for (id, text) in &quests.entries {
                if id.as_str() != "quests.journal.count" {
                    assert!(printf_placeholders(text).is_empty(), "{text}");
                }
            }
            assert_eq!(
                directives_listed(&report),
                [("strings/en/quests.toml", "quests.journal.count")]
            );
        }
    }

    /// The written strings the Q-1565 check lists as keeping a printf directive, by file and key.
    fn directives_listed(report: &Report) -> Vec<(&str, &str)> {
        report
            .warnings
            .iter()
            .filter(|warning| warning.reason.contains("keeps a printf directive where"))
            .map(|warning| (warning.file.as_str(), warning.reason.split(' ').nth(1).unwrap()))
            .collect()
    }

    // TST-044 (Q-1565): MAP-557's texts 6123 and 3422 and MAP-555's 7612, 6606 and 6610 take NQP-091's
    // placeholders in the strings writer, in the order 51o §2.13 and §4 fill them, so the party and warp strings
    // copied from them keep no directive and the written-string check lists none of them.
    #[test]
    fn map_555_557_party_and_warp_texts_take_the_declared_placeholders_q_1565() {
        let rows = [
            (6123, "Synthetic %d ~ %d"),
            (3422, "Synthetic %s %d, %s?"),
            (7612, "Synthetic %s %d"),
            (6606, "Synthetic %s."),
            (6610, "Synthetic %u"),
        ];
        let (package, report) = convert_texts(&rows, &[], true, Package::default());
        let read = |namespace: &str| {
            let file = format!("strings/en/{namespace}.toml");
            let asset = package.asset(&file.parse().unwrap()).unwrap();
            strings::parse_source(LANGUAGE, namespace, &asset.bytes).unwrap()
        };
        let party = read("party");
        assert_eq!(party.get("party.sign.seeking"), Some("Synthetic {low} ~ {high}"));
        assert_eq!(
            party.get("party.board.asked"),
            Some("Synthetic {name} {level}, {class}?")
        );
        let warp = read("warp");
        assert_eq!(warp.get("warp.no_money"), Some("Synthetic {name} {price}"));
        assert_eq!(warp.get("warp.result.ok"), Some("Synthetic {name}."));
        assert_eq!(warp.get("warp.result.level"), Some("Synthetic {level}"));
        for text in party.entries.values().chain(warp.entries.values()) {
            assert!(printf_placeholders(text).is_empty(), "{text}");
        }
        assert_eq!(directives_listed(&report), Vec::<(&str, &str)>::new());
        for id in [6123, 3422, 7612, 6606, 6610] {
            assert!(
                report
                    .warnings
                    .iter()
                    .all(|warning| !warning.reason.contains(&format!("text {id} keeps"))),
                "{id}"
            );
        }
    }

    // TST-044 (Q-1565): MAP-410's tooltip aliases take their rows' names in place of the stock directives (51m
    // §3.4.3 lines 8, 18, 26 and 27, §3.5's prices; `%.2f` keeps two decimals by MAP-221), and the written-string
    // check covers the aliases: quiet for these, listing an alias that keeps a directive.
    #[test]
    fn map_410_tooltip_aliases_take_the_row_placeholders_q_1565() {
        let rows = [
            (4507, "Synthetic %.2f"),
            (4541, "Synthetic %d"),
            (4558, "Synthetic %d ~ %d"),
            (4324, "Synthetic %d"),
            (4326, "Synthetic %d ~ %d"),
            (4552, "Synthetic %s"),
            (15715, "Synthetic %d"),
        ];
        let package = write_texts(&rows, Package::default());
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        let mut entries: BTreeMap<String, String> = table
            .entries
            .iter()
            .map(|(id, text)| (id.to_string(), text.to_string()))
            .collect();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        tooltip_texts(&mut entries, &mut report);
        for (id, expected) in [
            (4507, "Synthetic {reach:float:2}"),
            (4541, "Synthetic {level_min}"),
            (4558, "Synthetic {level_min} ~ {level_max}"),
            (4324, "Synthetic {level_min}"),
            (4326, "Synthetic {level_min} ~ {level_max}"),
            (4552, "Synthetic {sell_price:int:grouped}"),
            (15715, "Synthetic {buy_price}"),
        ] {
            assert_eq!(entries[&format!("ko.tooltip.{id}")], expected, "{id}");
        }
        let file = "strings/en/ko.toml";
        check_written(file, NAMESPACE, &entries, &mut report);
        assert_eq!(directives_listed(&report), Vec::<(&str, &str)>::new());
        entries.insert("ko.tooltip.4507".into(), "Synthetic %.2f".into());
        check_written(file, NAMESPACE, &entries, &mut report);
        assert_eq!(directives_listed(&report), [(file, "ko.tooltip.4507")]);
    }

    /// MAP-404 (IWN-008, Q-1556): `iwn.weight_text` names `ko.text.2603` itself (no other mapping binds text 2603, so
    /// no tooltip-style alias is needed). Its two directives, whether the reader sees 51m's `%.1f` or a plain `%s`,
    /// become the weight and capacity with one decimal; nothing else in the text changes.
    #[test]
    fn map_404_text_2603_names_weight_and_capacity_q_1556() {
        for (stock, expected) in [
            (
                "Synthetic : %.1f/%.1f",
                "Synthetic : {weight:float:1}/{capacity:float:1}",
            ),
            (
                "Synthetic %s / %s {x}",
                "Synthetic {weight:float:1} / {capacity:float:1} {{x}}",
            ),
        ] {
            let package = write_texts(&[(2603, stock)], Package::default());
            let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
            let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
            assert_eq!(table.get("ko.text.2603"), Some(expected), "{stock}");
        }
    }

    /// MAP-499A (Q-2188): a client without texts 2603 and 4585 (1.298) takes its own texts for the same elements: the
    /// weight line is 6605 followed by the weight and capacity, the unique grade line 4561, each reported. A client
    /// with them keeps them, and one without 6605 or 4561 writes them empty as before.
    #[test]
    fn map_499a_q_2188_older_clients_take_their_own_weight_and_grade_texts() {
        let text = |package: &Package, id: u32| {
            let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
            let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
            table.entries[&format!("ko.text.{id}").parse::<StringId>().unwrap()].clone()
        };
        let reasons = |report: &Report| {
            report
                .warnings
                .iter()
                .filter(|warning| warning.reason.contains("Q-2188"))
                .count()
        };
        let older = [(6605, "Synthetic : "), (4561, "Synthetic grade")];
        let (package, report) =
            convert_texts_as(&older, &[], false, Default::default(), true, Package::default());
        assert_eq!(
            text(&package, 2603),
            "Synthetic : {weight:float:1}/{capacity:float:1}"
        );
        assert_eq!(text(&package, 4585), "Synthetic grade");
        assert_eq!(text(&package, 4561), "Synthetic grade");
        assert_eq!(reasons(&report), 2);

        let stock = [
            (6605, "Synthetic : "),
            (4561, "Synthetic grade"),
            (2603, "Synthetic %.1f/%.1f"),
            (4585, "Synthetic unique"),
        ];
        let (package, report) =
            convert_texts_as(&stock, &[], false, Default::default(), true, Package::default());
        assert_eq!(
            text(&package, 2603),
            "Synthetic {weight:float:1}/{capacity:float:1}"
        );
        assert_eq!(text(&package, 4585), "Synthetic unique");
        assert_eq!(reasons(&report), 0);

        let (package, report) = convert_texts_as(
            &[(1, "Synthetic")],
            &[],
            false,
            Default::default(),
            true,
            Package::default(),
        );
        assert_eq!(text(&package, 2603), "");
        assert_eq!(text(&package, 4585), "");
        assert_eq!(reasons(&report), 0);
    }

    /// MAP-882 (Q-1549): the cloak price texts name their arguments. WKC-110 fills `{money}` with the price already
    /// grouped by `wkc.number.group` (WKC-002), so 15713's `%s` becomes the plain `{money}`: a number format on it
    /// would not apply to the engine's text argument.
    #[test]
    fn map_882_cloak_price_texts_name_their_arguments_q_1549() {
        let package = write_texts(
            &[(15712, "Synthetic %d points"), (15713, "Synthetic %s coins")],
            Package::default(),
        );
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        let text = |id: u32| table.entries[&format!("ko.text.{id}").parse::<StringId>().unwrap()].as_str();
        assert_eq!(text(15713), "Synthetic {money} coins");
        assert_eq!(text(15712), "Synthetic {points} points");
    }

    /// MAP-882 (Q-1550): text 15711's `%s` becomes `{grade}`, and the cloak profile binds `wkc.cloak.grade` to it
    /// with the argument the engine declares for the key.
    #[test]
    fn map_882_cloak_grade_text_binds_wkc_cloak_grade_q_1550() {
        let mut package = write_texts(&[(15711, "Synthetic %s grade")], Package::default());
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        let id: StringId = "ko.text.15711".parse().unwrap();
        assert_eq!(table.entries[&id].as_str(), "Synthetic {grade} grade");
        crate::server::war::write_cloak_ui(&mut package).unwrap();
        let wkc = package.asset(&"profile/wkc.toml".parse().unwrap()).unwrap();
        let written: toml::Table = toml::from_slice(&wkc.bytes).unwrap();
        let grade = &written["wkc"]["cloak"]["grade"];
        assert_eq!(grade.as_str(), Some("ko.text.15711"));
        let schema = cs_profile::engine::profile_schema().unwrap();
        schema
            .entry("wkc.cloak.grade")
            .unwrap()
            .ty
            .from_toml(grade)
            .unwrap();
    }

    // MAP-819: texts 10500, 10501 and 10504 to 10506 are not converted; their neighbours are (KOP-020).
    #[test]
    fn map_819_store_and_web_page_texts_are_not_emitted() {
        let texts = [10499_u32, 10500, 10501, 10502, 10504, 10505, 10506, 10507]
            .map(|id| (id, format!("Synthetic {id}")));
        let rows: Vec<_> = texts.iter().map(|(id, text)| (*id, text.as_str())).collect();
        let package = write_texts(&rows, Package::default());
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        let has = |id: u32| {
            table
                .entries
                .contains_key(&format!("ko.text.{id}").parse::<StringId>().unwrap())
        };
        for id in [10500, 10501, 10504, 10505, 10506] {
            assert!(!has(id), "{id}");
        }
        for id in [10499, 10502, 10507] {
            assert!(has(id), "{id}");
        }
    }

    // MAP-821 (Q-1553): texts 10701 to 10760 are not converted, except those another mapping binds; their
    // neighbours are (KOP-020). The kept 10737 still gives MAP-410's `ko.tooltip.10737` its stock text
    // (not reported absent), its `%s` (51m §3.4.3 line 33) named `{expires_in:time}`.
    #[test]
    fn map_821_unbound_rental_texts_are_not_emitted_q_1553() {
        let texts: Vec<_> = (10700_u32..=10762)
            .map(|id| {
                let directive = if id == 10737 { " %s" } else { "" };
                (id, format!("Synthetic {id}{directive}"))
            })
            .collect();
        let rows: Vec<_> = texts.iter().map(|(id, text)| (*id, text.as_str())).collect();
        let package = write_texts(&rows, Package::default());
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        for id in 10700_u32..=10762 {
            let kept =
                !(10701..=10760).contains(&id) || matches!(id, 10711 | 10714 | 10737 | 10747 | 10748 | 10760);
            assert_eq!(table.get(&format!("ko.text.{id}")).is_some(), kept, "{id}");
        }
        let mut entries: BTreeMap<String, String> = table
            .entries
            .iter()
            .map(|(id, text)| (id.to_string(), text.to_string()))
            .collect();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        tooltip_texts(&mut entries, &mut report);
        assert_eq!(entries["ko.text.10737"], "Synthetic 10737 {expires_in}");
        assert_eq!(entries["ko.tooltip.10737"], "Synthetic 10737 {expires_in:time}");
        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.reason.contains("10737"))
        );
    }

    // MAP-821 (Q-1553): `RENTAL_TEXTS_BOUND` is exactly the set of rental text ids the converter's sources name
    // (`ko.text.<id>`, `ko.tooltip.<id>`, `Stock(<id>)`, the alias and tooltip tables), so a binding added in the
    // range without its id there fails here. Test code and the two constants themselves are not read.
    #[test]
    fn map_821_bound_rental_texts_are_the_ones_the_sources_name() {
        fn visit(directory: &std::path::Path, named: &mut std::collections::BTreeSet<u32>) {
            for entry in std::fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    visit(&path, named);
                    continue;
                }
                let name = path.file_name().unwrap().to_str().unwrap();
                let source = matches!(
                    path.extension().and_then(|extension| extension.to_str()),
                    Some("rs" | "toml" | "luau")
                );
                if !source || name == "tests.rs" {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                let code = text.split("#[cfg(test)]").next().unwrap();
                for line in code.lines().filter(|line| !line.contains("RENTAL_TEXTS")) {
                    for token in line.split(|character: char| !character.is_ascii_digit()) {
                        if let Ok(id) = token.parse::<u32>()
                            && token.len() == 5
                            && RENTAL_TEXTS.contains(&id)
                        {
                            named.insert(id);
                        }
                    }
                }
            }
        }
        let mut named = std::collections::BTreeSet::new();
        visit(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut named,
        );
        assert_eq!(named.into_iter().collect::<Vec<_>>(), RENTAL_TEXTS_BOUND);
    }

    /// MAP-499A: once the profiles are written, a `ko.text.<id>` a profile file names (at any depth) that the strings
    /// lack is written empty and reported once; a package that lacks none keeps its strings file as it was.
    #[test]
    fn map_499a_texts_the_profiles_name_and_the_client_lacks_are_written_empty() {
        let package_with = |strings: &str| {
            let profile: toml::Table = toml::from_str(
                "[controls]\nattack = { text = \"ko.text.3002\" }\nlist = [\"ko.text.5\", \"ko.text.3002\", \"other\"]\n",
            )
            .unwrap();
            let mut package = Package::default();
            package
                .add(vec![
                    ValidatedAsset::toml(
                        "profile/controls/messages.toml",
                        AssetKind::Profile,
                        Role::Client,
                        &profile,
                    )
                    .unwrap(),
                    ValidatedAsset::source(
                        "strings/en/ko.toml",
                        AssetKind::Strings,
                        Role::Client,
                        strings.into(),
                    )
                    .unwrap(),
                ])
                .unwrap();
            package
        };
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let mut package = package_with("\"ko.text.5\" = \"Five\"\n");
        absent_profile_texts(&mut package, true, &mut report).unwrap();
        let written: toml::Table =
            toml::from_slice(&package.peek("strings/en/ko.toml").unwrap().bytes).unwrap();
        assert_eq!(written["ko.text.5"].as_str(), Some("Five"));
        assert_eq!(written["ko.text.3002"].as_str(), Some(""));
        let reasons: Vec<_> = report
            .warnings
            .iter()
            .map(|warning| warning.reason.as_str())
            .collect();
        assert_eq!(reasons, ["text 3002 is absent; written empty (MAP-499A)"]);

        let full = "\"ko.text.5\" = \"Five\"\n\"ko.text.3002\" = \"Two\"\n";
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let mut package = package_with(full);
        absent_profile_texts(&mut package, true, &mut report).unwrap();
        assert_eq!(package.peek("strings/en/ko.toml").unwrap().bytes, full.as_bytes());
        assert!(report.warnings.is_empty());

        // Q-2120: with no stock text table, the absent text is written empty under the one line naming the table.
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let mut package = package_with("\"ko.text.5\" = \"\"\n");
        absent_profile_texts(&mut package, false, &mut report).unwrap();
        let written: toml::Table =
            toml::from_slice(&package.peek("strings/en/ko.toml").unwrap().bytes).unwrap();
        assert_eq!(written["ko.text.3002"].as_str(), Some(""));
        let reasons: Vec<_> = report
            .warnings
            .iter()
            .map(|warning| warning.reason.as_str())
            .collect();
        assert_eq!(reasons, [crate::profile::front::NO_TEXT_TABLE]);
    }

    /// MAP-499A: a profile table's text column (the creation tables' class names, GST-110) that the strings lack is
    /// written empty too, so the table's string check finds it defined.
    #[test]
    fn map_499a_a_profile_tables_absent_text_is_written_empty() {
        let table: toml::Table =
            toml::from_str("row = [{ id = 101, name = \"ko.text.1420\", help = \"ko.text.3217\" }]").unwrap();
        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::toml("tables/classes.toml", AssetKind::Table, Role::Both, &table).unwrap(),
                ValidatedAsset::source(
                    "strings/en/ko.toml",
                    AssetKind::Strings,
                    Role::Client,
                    "\"ko.text.3217\" = \"Help\"\n".into(),
                )
                .unwrap(),
            ])
            .unwrap();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        absent_profile_texts(&mut package, true, &mut report).unwrap();
        let written: toml::Table =
            toml::from_slice(&package.peek("strings/en/ko.toml").unwrap().bytes).unwrap();
        assert_eq!(written["ko.text.3217"].as_str(), Some("Help"));
        assert_eq!(written["ko.text.1420"].as_str(), Some(""));
        let reasons: Vec<_> = report
            .warnings
            .iter()
            .map(|warning| warning.reason.as_str())
            .collect();
        assert_eq!(reasons, ["text 1420 is absent; written empty (MAP-499A)"]);
    }

    // IWN-022, IWN-100 (Q-2606): with the item UI profile in the package, every item string the engine requires is
    // written: each one not marked optional, and `items.bag_confirm` while the written profile switches
    // `iwn.inventory.bag_confirm` on.
    #[test]
    fn q_2606_every_required_item_string_is_written() {
        use cs_profile::engine::items_ui::ItemString;

        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::toml(
                    cs_profile::engine::items_ui::FILE,
                    AssetKind::Profile,
                    Role::Client,
                    &toml::Table::new(),
                )
                .unwrap(),
            ])
            .unwrap();
        let package = write_texts(&[(3028, "Synthetic equip")], package);
        let asset = package.asset(&"strings/en/items.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, "items", &asset.bytes).unwrap();
        let values: toml::Table = toml::from_str(include_str!("../profile/item_values.toml")).unwrap();
        let bag_confirm = values
            .values()
            .filter_map(toml::Value::as_table)
            .chain([&values])
            .find_map(|table| table.get("iwn.inventory.bag_confirm"))
            .and_then(toml::Value::as_bool);
        assert_eq!(bag_confirm, Some(true));
        let required: Vec<_> = ItemString::ALL
            .iter()
            .filter(|id| !id.descriptor().optional || **id == ItemString::BagConfirm)
            .map(|id| id.descriptor().id)
            .collect();
        assert!(required.contains(&"items.bag_confirm"));
        let missing: Vec<_> = required.iter().filter(|id| table.get(id).is_none()).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    // MAP-423 (Q-1412, Q-1413, Q-1422): with the item UI profile in the package, the written `items` strings bind
    // every row of MAP-423's table to its text with the row's arguments, and every argument is one the engine
    // declares for the string (IWN-100).
    #[test]
    fn map_423_item_strings_q_1412_q_1413_q_1422() {
        use cs_profile::engine::items_ui::ItemString;

        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::toml(
                    cs_profile::engine::items_ui::FILE,
                    AssetKind::Profile,
                    Role::Client,
                    &toml::Table::new(),
                )
                .unwrap(),
            ])
            .unwrap();
        let package = write_texts(
            &[
                (1701, "Synthetic limit"),
                (1702, "Synthetic money"),
                (1703, "Synthetic stack"),
                (1708, "Synthetic space"),
                (2601, "Synthetic weight"),
                (3028, "Synthetic equip"),
                (15104, "Synthetic destroy"),
                (6068, "Synthetic worn %s"),
                (7685, "Synthetic broken %s"),
                (7679, "Synthetic expired %s"),
                (6033, "Synthetic amount"),
                (6034, "Synthetic quantity"),
                (7683, "Synthetic paid %d"),
                (7682, "Synthetic received %d"),
                (11500, "Synthetic ask %s"),
                (6084, "Synthetic repair"),
                (4536, "Synthetic max %d"),
                (4524, "Synthetic current %d"),
                (6082, "Synthetic price %d"),
                (6085, "Synthetic cannot"),
                (3801, "Synthetic no money"),
                (7615, "Synthetic refused"),
                (3413, "Synthetic loot %s %s"),
                (6067, "Synthetic coins %d"),
                (6069, "Synthetic own %s"),
            ],
            package,
        );
        let asset = package.asset(&"strings/en/items.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, "items", &asset.bytes).unwrap();
        for (id, expected) in [
            ("items.code.too_heavy", "Synthetic weight"),
            ("items.code.not_enough_money", "Synthetic money"),
            ("items.code.stack_limit", "Synthetic stack"),
            ("items.code.no_space", "Synthetic space"),
            ("items.code.requirements", "Synthetic equip"),
            ("items.cannot_equip", "Synthetic equip"),
            ("items.cannot_destroy", "Synthetic destroy"),
            ("items.worn_out", "Synthetic worn {item}"),
            ("items.broken", "Synthetic broken {item}"),
            ("items.expired", "Synthetic expired {item}"),
            ("items.count.amount", "Synthetic amount"),
            ("items.count.quantity", "Synthetic quantity"),
            ("items.shop.page", "{page}"),
            ("items.shop.bought", "Synthetic paid {price}"),
            ("items.shop.sold", "Synthetic received {price}"),
            ("items.shop.sell_confirm", "Synthetic ask {item}"),
            ("items.shop.too_many", "Synthetic limit"),
            ("items.repair.title", "Synthetic repair"),
            ("items.repair.max", "Synthetic max {durability_max}"),
            ("items.repair.current", "Synthetic current {durability}"),
            ("items.repair.price", "Synthetic price {repair_price}"),
            ("items.repair.cannot", "Synthetic cannot"),
            ("items.repair.no_money", "Synthetic no money"),
            ("items.repair.refused", "Synthetic refused"),
            ("items.loot.notice", "Synthetic loot {receiver} {item}"),
            ("items.loot.notice_money", "Synthetic coins {count}"),
            ("items.loot.self", "Synthetic own {item}"),
        ] {
            assert_eq!(table.get(id), Some(expected), "{id}");
            let descriptor = ItemString::ALL
                .iter()
                .map(|string| string.descriptor())
                .find(|descriptor| descriptor.id == id)
                .unwrap_or_else(|| panic!("{id} is not declared"));
            // The pinned engine declares `{item}` on the three condition notices too (IWN-100).
            let declared = descriptor.placeholders;
            let mut rest = expected;
            while let Some(start) = rest.find('{') {
                let end = start + rest[start..].find('}').unwrap();
                let name = &rest[start + 1..end];
                assert!(
                    declared.contains(&name),
                    "{id} uses an undeclared argument {name:?}"
                );
                rest = &rest[end..];
            }
        }
    }

    /// The item UI profile file alone, which makes the strings writer bind the item UI strings.
    fn items_ui_package() -> Package {
        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::toml(
                    cs_profile::engine::items_ui::FILE,
                    AssetKind::Profile,
                    Role::Client,
                    &toml::Table::new(),
                )
                .unwrap(),
            ])
            .unwrap();
        package
    }

    /// The money lines and the texts they come from (MAP-423, IWN-097).
    const MONEY_LINES: [(&str, u32); 2] = [("items.money.gained", 6088), ("items.money.lost", 6089)];

    // MAP-423 (IWN-097, Q-1932): with the item UI profile in the package, texts 6088 and 6089 become the money lines
    // `items.money.gained` and `.lost`, their `%d` written as `{amount}`, and the texts themselves carry the same
    // argument, with no directive left unbound. Synthetic texts through the stock reader and the strings writer.
    #[test]
    fn map_423_money_line_strings_q_1932() {
        let (package, report) = convert_texts(
            &[(6088, "Synthetic gained %d"), (6089, "Synthetic lost %d")],
            &[],
            false,
            items_ui_package(),
        );
        let asset = package.asset(&"strings/en/items.toml".parse().unwrap()).unwrap();
        let items = strings::parse_source(LANGUAGE, "items", &asset.bytes).unwrap();
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let texts = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        for ((id, text), expected) in MONEY_LINES
            .iter()
            .zip(["Synthetic gained {amount}", "Synthetic lost {amount}"])
        {
            assert_eq!(items.get(id), Some(expected), "{id}");
            assert_eq!(texts.get(&format!("ko.text.{text}")), Some(expected), "{text}");
            assert!(
                report
                    .warnings
                    .iter()
                    .all(|warning| !warning.reason.starts_with(&format!("KOP-020: text {text} "))),
                "{:?}",
                report.warnings
            );
        }
    }

    // MAP-423 (IWN-097, IWN-100): the engine declares both money lines with the `{amount}` the converter writes.
    // Held: the pinned engine declares neither, so this fails until the engine release that declares them.
    #[test]
    fn map_423_money_line_strings_are_declared_iwn_097() {
        use cs_profile::engine::items_ui::ItemString;

        for (id, _) in MONEY_LINES {
            let descriptor = ItemString::ALL
                .iter()
                .map(|string| string.descriptor())
                .find(|descriptor| descriptor.id == id)
                .unwrap_or_else(|| panic!("{id} is not declared"));
            assert_eq!(descriptor.placeholders, ["amount"], "{id}");
        }
    }

    /// The written source of a strings asset as TOML, and its table compiled by the pinned engine's string compiler
    /// (the one `cs-pack` runs) and read back.
    fn compiled(source: &[u8], namespace: &str) -> (toml::Table, Vec<u8>) {
        let document: toml::Table = toml::from_slice(source).unwrap();
        let table = strings::parse_source(LANGUAGE, namespace, source).unwrap();
        (document, strings::write(&table).unwrap())
    }

    /// STR-005A (Q-1722, Q-1723): the keys a sender fills from positional `Args` are written as table entries
    /// `{ text, args }` with the names in the sender's order, and the compiled `.csstr` carries them in its `ARGS`
    /// section; every other key stays a plain string. Only the default language is written, so only it declares, and
    /// no key is declared with an empty list. Synthetic texts through the stock reader and the strings writer.
    #[test]
    fn str_005a_positional_keys_declare_their_arguments_q_1722() {
        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::toml(
                    cs_profile::engine::items_ui::FILE,
                    AssetKind::Profile,
                    Role::Client,
                    &toml::Table::new(),
                )
                .unwrap(),
            ])
            .unwrap();
        let (package, report) = convert_texts(
            &[
                (6101, "Synthetic manner %d"),
                (6068, "Synthetic worn %s"),
                (7685, "Synthetic broken %s"),
                (7679, "Synthetic expired %s"),
                (6069, "Synthetic own %s"),
                (2601, "Synthetic weight"),
            ],
            &[],
            true,
            package,
        );
        let mut declared = BTreeMap::new();
        for id in package.ids() {
            let asset = package.asset(id).unwrap();
            let id = id.as_str();
            let Some(namespace) = id
                .strip_prefix("strings/")
                .and_then(|path| path.strip_suffix(".toml"))
                .and_then(|path| path.strip_prefix(&format!("{LANGUAGE}/")))
            else {
                assert!(
                    !id.starts_with("strings/"),
                    "{id}: only the default language is written"
                );
                continue;
            };
            let source = std::str::from_utf8(&asset.bytes).unwrap();
            assert!(!source.contains("args = []"), "{id}");
            let (document, bytes) = compiled(&asset.bytes, namespace);
            let table = strings::read(
                bytes.as_slice(),
                &strings::asset_path(LANGUAGE, namespace).unwrap(),
            )
            .unwrap();
            for (key, value) in &document {
                match value {
                    toml::Value::String(_) => assert_eq!(table.args(key), None, "{key}"),
                    toml::Value::Table(entry) => {
                        let names: Vec<_> = entry["args"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|name| name.as_str().unwrap())
                            .collect();
                        assert!((1..=strings::MAX_ARGS).contains(&names.len()), "{key}");
                        assert_eq!(entry.len(), 2, "{key}");
                        assert_eq!(table.args(key), Some(names.clone()), "{key}");
                        assert_eq!(table.get(key), entry["text"].as_str(), "{key}");
                        declared.insert(key.clone(), names.join(","));
                    }
                    other => panic!("{id}: {key} is {other:?}"),
                }
            }
        }
        assert_eq!(
            declared,
            BTreeMap::from([
                ("ko.text.6101".to_owned(), "amount".to_owned()),
                ("items.expired".to_owned(), "item".to_owned()),
                ("items.broken".to_owned(), "item".to_owned()),
                ("items.worn_out".to_owned(), "item".to_owned()),
            ])
        );
        let items = package.asset(&"strings/en/items.toml".parse().unwrap()).unwrap();
        let (document, _) = compiled(&items.bytes, "items");
        assert_eq!(
            document["items.expired"]["text"].as_str(),
            Some("Synthetic expired {item}")
        );
        // The plain keys beside them keep the plain form, placeholders or not.
        assert_eq!(document["items.loot.self"].as_str(), Some("Synthetic own {item}"));
        assert_eq!(
            document["items.code.too_heavy"].as_str(),
            Some("Synthetic weight")
        );
        assert!(
            !report
                .warnings
                .iter()
                .any(|warning| warning.reason.starts_with("STR-005A"))
        );
    }

    /// STR-005A: a declared key's text comes from the user's client, so each is checked when written. A text with a
    /// placeholder its declaration lacks is written plain (it binds by first appearance) and reported by key; a text
    /// with no placeholder needs no declaration; a text that leaves a declared name out keeps the declaration, which
    /// still puts the values it uses in the sender's place. A namespace with no declaration writes the same plain source
    /// as before, and its compiled table has no `ARGS` section.
    #[test]
    fn str_005a_declarations_follow_the_texts_placeholders() {
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let entries = BTreeMap::from([
            (
                "items.broken".to_owned(),
                "Synthetic {item} by {other}".to_owned(),
            ),
            ("items.expired".to_owned(), "Synthetic {item} gone".to_owned()),
            ("items.worn_out".to_owned(), "Synthetic worn".to_owned()),
            ("items.shop.page".to_owned(), "{page}".to_owned()),
        ]);
        let asset = namespace("items", Role::Client, &entries, &mut report).unwrap();
        let (document, bytes) = compiled(&asset.asset().bytes, "items");
        assert!(document["items.broken"].is_str());
        assert!(document["items.worn_out"].is_str());
        assert!(document["items.shop.page"].is_str());
        assert_eq!(document["items.expired"]["args"].as_array().unwrap().len(), 1);
        let table = strings::read(bytes.as_slice(), "strings/en/items.csstr").unwrap();
        assert_eq!(table.args("items.expired"), Some(vec!["item"]));
        assert_eq!(table.args("items.broken"), None);
        assert_eq!(table.get("items.broken"), Some("Synthetic {item} by {other}"));
        let dropped: Vec<_> = report
            .warnings
            .iter()
            .filter(|warning| warning.reason.starts_with("STR-005A"))
            .map(|warning| (warning.file.as_str(), &warning.class))
            .collect();
        assert_eq!(dropped, [("strings/en/items.toml", &WarningClass::KnownDefect)]);
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.reason.starts_with("STR-005A: items.broken "))
        );

        // WAR-050 to WAR-052: a fortress keeper's notice declares the objective notice's five arguments in order.
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let entries = BTreeMap::from([
            (
                "ko.war.keeper.90".to_owned(),
                "*** Synthetic {name} of {clan} ***".to_owned(),
            ),
            ("ko.war.keeper.100".to_owned(), "Synthetic {clan}".to_owned()),
            ("ko.war.opened".to_owned(), "Synthetic {war}".to_owned()),
        ]);
        let asset = namespace("ko", Role::Client, &entries, &mut report).unwrap();
        let (document, bytes) = compiled(&asset.asset().bytes, "ko");
        let table = strings::read(bytes.as_slice(), "strings/en/ko.csstr").unwrap();
        for key in ["ko.war.keeper.90", "ko.war.keeper.100"] {
            assert_eq!(
                table.args(key),
                Some(vec!["war", "clan", "name", "nation", "objective"]),
                "{key}"
            );
        }
        // A war definition's notice is the engine's to declare.
        assert!(document["ko.war.opened"].is_str());
        assert!(report.warnings.is_empty());

        // A declared name the text leaves out keeps the declaration.
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let entries = BTreeMap::from([(
            "ko.text.6101".to_owned(),
            "Synthetic {amount} and {amount:int}".to_owned(),
        )]);
        let asset = namespace("ko", Role::Client, &entries, &mut report).unwrap();
        let (_, bytes) = compiled(&asset.asset().bytes, "ko");
        let table = strings::read(bytes.as_slice(), "strings/en/ko.csstr").unwrap();
        assert_eq!(table.args("ko.text.6101"), Some(vec!["amount"]));
        assert!(report.warnings.is_empty());

        // Without a declaration the source is the plain document and the compiled table has no `ARGS`.
        let entries = BTreeMap::from([
            ("ko.text.1".to_owned(), "Synthetic {name}".to_owned()),
            ("ko.text.2".to_owned(), "Synthetic two".to_owned()),
        ]);
        let asset = namespace("ko", Role::Client, &entries, &mut report).unwrap();
        assert_eq!(
            asset.asset().bytes,
            toml::to_string(&entries).unwrap().into_bytes()
        );
        let (_, bytes) = compiled(&asset.asset().bytes, "ko");
        assert!(!bytes.windows(4).any(|window| window == b"ARGS"));
    }

    /// STR-005A (Q-1722): the declared keys name 1 to 8 distinct placeholder names each, and none is the engine's own
    /// (OPS-030A), which the engine declares.
    #[test]
    fn str_005a_declared_args_are_valid_declarations() {
        for (key, names) in DECLARED_ARGS {
            let _: StringId = key.parse().unwrap();
            assert!((1..=strings::MAX_ARGS).contains(&names.len()), "{key}");
            for (i, name) in names.iter().enumerate() {
                assert!(strings::format::is_placeholder_name(name), "{key}: {name}");
                assert!(!names[..i].contains(name), "{key}: {name}");
            }
            assert!(!SERVER_NOTICES.iter().any(|&(_, id, _)| id == key), "{key}");
        }
    }

    #[test]
    fn map_751_copies_operator_rows_and_reports_missing_text_once() {
        let mut entries = BTreeMap::from([("ko.text.7672".into(), "Operator guard message".into())]);
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let (familiar, guards) = companion_texts(&mut entries, &mut report);
        assert_eq!(guards["guards.limit"], "Operator guard message");
        assert_eq!(familiar["familiars.none"], "");
        assert_eq!(entries["ko.text.14017"], "");
        assert!(!familiar.contains_key("familiars.not_food"));
        let before = report.warnings.len();
        companion_texts(&mut entries, &mut report);
        assert_eq!(report.warnings.len(), before);
    }

    #[test]
    fn map_641_map_673_c6_text_inventory_and_unusable_rows() {
        use ko_formats::tables::texts::TextRow;

        let texts = TextTable {
            rows: [
                (11423, "Synthetic translation?"),
                (11424, " ? ??. "),
                (11805, ""),
                (11806, " \t "),
                (11808, "???"),
                (11809, "?? 4???."),
                (11854, "%d ?"),
                (11855, "%d objects"),
            ]
            .map(|(id, text)| TextRow {
                id,
                text: text.into(),
            })
            .into(),
            duplicate_rows: 0,
            trailing_bytes: 0,
        };
        let mut entries = texts
            .rows
            .iter()
            .map(|row| (format!("ko.text.{}", row.id), row.text.clone()))
            .collect();
        let mut warnings = BTreeMap::new();
        write_c6_texts(Some(&texts), &mut entries, |id, reason| {
            assert!(warnings.insert(id, reason.to_owned()).is_none());
        });
        for (id, reason) in [
            (10200, "MAP-499A: absent"),
            (11424, "MAP-673: untranslated"),
            (11805, "MAP-499A: empty"),
            (11806, "MAP-499A: empty"),
            (11808, "MAP-673: untranslated"),
            (11809, "MAP-673: untranslated"),
            (11854, "MAP-673: untranslated"),
        ] {
            assert_eq!(entries[&format!("ko.text.{id}")], "");
            assert_eq!(warnings[&id], reason);
        }
        for id in [
            1101, 1479, 1486, 1490, 1492, 4533, 7203, 7302, 8000, 8607, 9007, 11357, 15013,
        ] {
            assert_eq!(warnings[&id], "MAP-499A: absent");
        }
        assert_eq!(entries["ko.text.11423"], "Synthetic translation?");
        assert_eq!(entries["ko.text.11855"], "%d objects");
        assert!(!warnings.contains_key(&11423));
        assert!(!warnings.contains_key(&11855));
    }

    // TST-044 (Q-1567): MAP-673 blanks 11809, so `quests.tracker.full` is written empty and the report lists the row
    // with its neighbours; the Q-1565 written-string check takes the blank as intended. A translation is kept.
    #[test]
    fn map_673_quest_tracker_full_11809_is_blanked_and_reported_q_1567() {
        for (row, expected) in [("?? 4???.", ""), ("Synthetic 4 quests.", "Synthetic 4 quests.")] {
            let (package, report) = convert_texts(&[(11809, row)], &[], true, Package::default());
            let asset = package.asset(&"strings/en/quests.toml".parse().unwrap()).unwrap();
            let quests = strings::parse_source(LANGUAGE, "quests", &asset.bytes).unwrap();
            assert_eq!(quests.get("quests.tracker.full"), Some(expected));
            let server = serde_json::to_value(report.server.as_ref().unwrap()).unwrap();
            let listed = server["c6_findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|finding| finding["reason"] == "MAP-673: untranslated ko.text.11809; written empty");
            assert_eq!(listed, expected.is_empty(), "{row}");
            assert!(
                report
                    .warnings
                    .iter()
                    .all(|warning| !warning.reason.contains("quests.tracker.full")),
                "{:?}",
                report.warnings
            );
        }
    }

    // MAP-649 (Q-2533): the reported player's box names who reported and when, in the stock order.
    #[test]
    fn q2533_the_reported_box_names_reporter_and_date() {
        let (package, report) =
            convert_texts(&[(11517, "Synthetic %s at %s")], &[], true, Package::default());
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        assert_eq!(table.get("ko.text.11517"), Some("Synthetic {reporter} at {date}"));
        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.reason.contains("11517"))
        );
    }

    // MAP-198F (Q-2519): the later report window's votes line names the yes votes, then the no votes, so no `%`
    // is left in it.
    #[test]
    fn q2519_the_report_votes_line_names_yes_and_no() {
        let (package, report) = convert_texts(&[(30840, "Yes %d / No %d")], &[], true, Package::default());
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        assert_eq!(table.get("ko.text.30840"), Some("Yes {yes} / No {no}"));
        // `wkc.siege.chosen_text` takes the count like the applicants' line.
        let (package, _) = convert_texts(&[(10215, "Chosen %d")], &[], true, Package::default());
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        assert_eq!(table.get("ko.text.10215"), Some("Chosen {count}"));
        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.reason.contains("30840"))
        );
    }

    // KOP-213 (CSC-084, CSC-180): a server conversion writes `clans.symbol.confirm` from text 7617 into the clans
    // string namespace. An absent 7617 is written empty and reported with the other missing server texts (MAP-499A); a printf directive
    // is kept as text and reported once for the row (KOP-020, Q-1219), since the key takes no arguments.
    #[test]
    fn kop_213_symbol_confirm_is_text_7617() {
        for (rows, expected) in [
            (
                &[(7617, "Synthetic symbol confirm")][..],
                "Synthetic symbol confirm",
            ),
            (&[(7617, "Synthetic %s")][..], "Synthetic %s"),
            (&[(7616, "Synthetic neighbour")][..], ""),
        ] {
            let (package, report) = convert_texts(rows, &[], true, Package::default());
            let asset = package.asset(&"strings/en/clans.toml".parse().unwrap()).unwrap();
            let clans = strings::parse_source(LANGUAGE, "clans", &asset.bytes).unwrap();
            assert_eq!(clans.get("clans.symbol.confirm"), Some(expected), "{rows:?}");
            assert_eq!(clans.entries.len(), 1);
            let server = serde_json::to_value(report.server.as_ref().unwrap()).unwrap();
            let absent = server["c6_findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|finding| finding["reason"] == "MAP-499A: absent ko.text.7617; written empty");
            assert_eq!(absent, expected.is_empty(), "{rows:?}");
        }
        let (package, _) = convert_texts(&[(7617, "Synthetic")], &[], false, Package::default());
        assert!(package.asset(&"strings/en/clans.toml".parse().unwrap()).is_none());
    }

    #[test]
    fn t_kop_03_colour_digits_are_lowercase_and_low_nibble_first() {
        let converted =
            rewrite_markup("<p><font color=@#12aBCf@><b>色</b></font><br><font color=#0f3cE1>test</font>");
        assert_eq!(
            converted,
            "<p><font color=#210af0><b>色</b></font><br><font color=#f0c310>test</font>"
        );
        let spans = strings::markup::parse(&converted);
        assert_eq!(spans[0].style.colour, Some([0x21, 0x0a, 0xf0]));
        assert!(spans[0].style.bold);
        assert_eq!(spans[1].text, "\n");
        assert_eq!(spans[1].style.colour, None);
        assert_eq!(
            rewrite_markup("x <font color=#bad> y <other>"),
            "x <font color=#bad> y <other>"
        );
    }

    /// The `namespace` strings a server conversion of the text `rows` writes.
    fn server_strings(rows: &[(u32, &str)], namespace: &str) -> BTreeMap<String, String> {
        let (package, _) = convert_texts(rows, &[], true, Package::default());
        let asset = package
            .asset(&format!("strings/en/{namespace}.toml").parse().unwrap())
            .unwrap();
        let table = strings::parse_source(LANGUAGE, namespace, &asset.bytes).unwrap();
        table
            .entries
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect()
    }

    /// KOP-285 and KOP-319: the English profile strings the spec lists, as the server conversion writes them.
    #[test]
    fn kop_285_kop_319_profile_strings() {
        let items = server_strings(&[], "items");
        let ko = server_strings(&[], "ko");
        for (key, text) in [
            ("items.mall.balance", "Mall points: {balance:int:grouped}"),
            ("items.mall.price", "Price : {mall_price:int:grouped} mall points"),
            (
                "items.mall.confirm",
                "Buy {item} ({count}) for {price:int:grouped} mall points? You have {balance:int:grouped}.",
            ),
            ("items.mall.bought", "Bought {item}."),
            ("items.mall.limit", "You cannot buy this offer any more."),
            ("items.mall.no_points", "You do not have enough mall points."),
            ("items.mall.to_storage", "The item was delivered to your storage."),
            ("items.fortune.used", "You have already drawn your fortune today."),
            ("items.seal.leader", "A clan leader cannot be sealed."),
            (
                "items.seal.office",
                "A character holding an office cannot be sealed.",
            ),
            (
                "items.seal.level",
                "That character's level is too low to be sealed.",
            ),
            ("items.seal.nation", "That character cannot join this account."),
        ] {
            assert_eq!(items.get(key).map(String::as_str), Some(text), "{key}");
        }
        for (key, text) in [
            ("ko.seal.empty", "(empty)"),
            ("ko.preview.page", "{page}/{pages}"),
        ] {
            assert_eq!(ko.get(key).map(String::as_str), Some(text), "{key}");
        }
    }

    /// KOP-287 (51v §2.4, §2.5, §2.8; MAP-786): the stall open and close lines take the local hour and minute, the
    /// sale line the time, buyer and item, and the buy confirmation the unit price.
    #[test]
    fn kop_287_stall_message_arguments() {
        let items = server_strings(
            &[
                (7706, "Synthetic open %d:%02d"),
                (7707, "Synthetic close %d:%02d"),
                (7703, "Synthetic %d:%02d %s %s"),
                (7705, "Synthetic buy %d"),
            ],
            "items",
        );
        for (key, text) in [
            // Q-1570: the stock `%02d` keeps its zero padding.
            ("items.stall.opened", "Synthetic open {hour}:{minute:int:02}"),
            ("items.stall.closed", "Synthetic close {hour}:{minute:int:02}"),
            (
                "items.stall.sold",
                "Synthetic {hour}:{minute:int:02} {buyer} {item}",
            ),
            ("items.stall.confirm_buy", "Synthetic buy {price:int:grouped}"),
        ] {
            assert_eq!(items.get(key).map(String::as_str), Some(text), "{key}");
        }
    }

    #[test]
    fn map_197_rewrites_generic_and_bound_placeholders() {
        assert_eq!(
            rewrite_placeholders("é %s %03d %u %08x %.2f %2.f %% {%Z}", None),
            ("é %s %03d %u %08x %.2f %2.f % {{%Z}}".into(), 6),
        );
        assert_eq!(
            rewrite_placeholders("%s (%d) %u", Some(&["place", "code"])),
            ("{place} ({code}) ".into(), 3),
        );
    }

    /// Q-2321: a printf size prefix (`I64`, `ll`, `l`, `h`) is ignored, so `%I64d` reads as `%d`.
    #[test]
    fn q_2321_printf_size_prefixes_are_ignored() {
        assert_eq!(
            rewrite_placeholders(
                "%I64d %lld %ld %hd %lu %I64u %.2I64d %05ld",
                Some(&["a", "b", "c", "d", "e", "f", "g", "h"])
            ),
            ("{a} {b} {c} {d} {e} {f} {g:int:02} {h:int:05}".into(), 8),
        );
        assert_eq!(
            printf_placeholders("Earned %I64d Experience Points"),
            vec!["I64d"]
        );
        // A prefix alone, or one before no conversion the reader knows, is no placeholder.
        assert_eq!(
            rewrite_placeholders("%I64 %l %hc", Some(&[])),
            ("%I64 %l %hc".into(), 0)
        );
        assert_eq!(
            unknown_printf_codes("%I64d %c %5.2e %% %Y 100% sure %hc"),
            vec!["%c", "%5.2e", "%hc"]
        );
    }

    /// Q-2321: through the text table, a later client's `%I64d` is its binding's placeholder, and a code the reader
    /// does not know stays as text with a warning naming the string.
    #[test]
    fn q_2321_a_64_bit_code_binds_and_an_unknown_code_is_reported() {
        let (package, report) = convert_texts(
            &[
                (14008, "Earned %I64d Experience Points"),
                (14011, "Lost %I64d"),
                (9001, "Synthetic %c"),
            ],
            &[],
            false,
            Package::default(),
        );
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let ko = strings::parse_source(LANGUAGE, "ko", &asset.bytes).unwrap();
        assert_eq!(ko.get("ko.text.14008"), Some("Earned {value} Experience Points"));
        assert_eq!(ko.get("ko.text.14011"), Some("Lost {value}"));
        let unknown: Vec<_> = report
            .warnings
            .iter()
            .filter(|warning| warning.reason.starts_with("Q-2321"))
            .map(|warning| warning.reason.as_str())
            .collect();
        assert_eq!(unknown.len(), 1, "{unknown:?}");
        assert!(
            unknown[0].contains("ko.text.9001") && unknown[0].contains("%c"),
            "{unknown:?}"
        );
    }

    /// MAP-198B (GST-092A): text 1201, the select screen's information text, names its fields level, class and name.
    #[test]
    fn map_198b_the_select_information_text_names_its_fields() {
        let (package, _) = convert_texts(
            &[(1201, "Synthetic %d / %s / %s")],
            &[],
            false,
            Package::default(),
        );
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let ko = strings::parse_source(LANGUAGE, "ko", &asset.bytes).unwrap();
        assert_eq!(
            ko.get("ko.text.1201"),
            Some("Synthetic {level} / {class} / {name}")
        );
    }

    /// MAP-325 (Q-2285): a text table's cp949 punctuation pairs are written as their signs, read through the stock
    /// table; a text holding cp949 letters keeps its Windows-1252 reading.
    #[test]
    fn map_325_q_2285_text_table_punctuation_is_written_as_its_signs() {
        let (package, _) = convert_texts(
            &[
                (9001, "Synthetic didn\u{a1}\u{af}t\u{a1}\u{a6}"),
                (9002, "\u{a2}\u{ba} Synthetic"),
                (9003, "\u{b0}\u{a1}\u{a1}\u{af}"),
            ],
            &[],
            false,
            Package::default(),
        );
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let ko = strings::parse_source(LANGUAGE, "ko", &asset.bytes).unwrap();
        assert_eq!(ko.get("ko.text.9001"), Some("Synthetic didn\u{2019}t\u{2026}"));
        assert_eq!(ko.get("ko.text.9002"), Some("\u{25b6} Synthetic"));
        assert_eq!(ko.get("ko.text.9003"), Some("\u{b0}\u{a1}\u{a1}\u{af}"));
    }

    // MAP-233 (KOP-096): each message role's text is `ko.text.<id>` with MAP-221's rewrite and the role's INP-162
    // argument names in order; the confirmation text 10431 has none.
    #[test]
    fn map_233_message_role_texts_take_their_argument_names() {
        let rows = [
            (3002, "Synthetic %s strike"),
            (7632, "Synthetic %d s"),
            (10431, "Synthetic confirm"),
        ];
        let (package, _) = convert_texts(&rows, &[], false, Package::default());
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let ko = strings::parse_source(LANGUAGE, "ko", &asset.bytes).unwrap();
        assert_eq!(ko.get("ko.text.3002"), Some("Synthetic {name} strike"));
        assert_eq!(ko.get("ko.text.7632"), Some("Synthetic {seconds} s"));
        assert_eq!(ko.get("ko.text.10431"), Some("Synthetic confirm"));
        let messages: toml::Table =
            toml::from_str(include_str!("../profile/controls/messages.toml")).unwrap();
        for (role, text, args) in [
            ("attack_start", "ko.text.3002", Some(vec!["name"])),
            ("exit_countdown", "ko.text.7632", Some(vec!["seconds"])),
            ("attack_stop", "ko.text.3003", None),
        ] {
            assert_eq!(messages[role]["text"].as_str(), Some(text), "{role}");
            assert_eq!(
                messages[role].get("args").map(|args| args
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|arg| arg.as_str().unwrap())
                    .collect::<Vec<_>>()),
                args,
                "{role}"
            );
        }
        let controls: toml::Table =
            toml::from_str(include_str!("../profile/controls/controls.toml")).unwrap();
        assert_eq!(
            controls["interact"]["confirm"][0]["text"].as_str(),
            Some("ko.text.10431")
        );
    }

    /// KOP-073 (GST-013, Q-1717, Q-1719): the strings writer gives each unbound message role's `front.<role>` string
    /// KOP-073's neutral fallback, read back through the real reader, whose placeholders are only the role's declared
    /// arguments (the engine's catalogue and formatter). The report lists each as a fallback of the client source, by
    /// ID and never by text. `profile::front`'s KOP-073 test checks these are exactly the eight unbound roles; the
    /// logout countdown, bound to its stock text (Q-1719), is neither written nor listed.
    #[test]
    fn kop_073_unbound_front_roles_take_the_fallbacks_q_1717() {
        use strings::format::{Formatter, Value};

        let fallbacks: Vec<_> = crate::profile::front::FALLBACK_MESSAGES
            .iter()
            .map(|(id, _)| (*id).to_owned())
            .collect();
        let (package, report) = convert_texts(&[], &[], false, Package::default());
        let asset = package.asset(&"strings/en/front.toml".parse().unwrap()).unwrap();
        let front = strings::parse_source(LANGUAGE, "front", &asset.bytes).unwrap();
        assert_eq!(front.entries.len(), fallbacks.len());
        let en = Formatter::new(LANGUAGE);
        for (id, text) in crate::profile::front::FALLBACK_MESSAGES {
            assert_eq!(front.get(id), Some(text), "{id}");
            let role = cs_profile::engine::front::message_role(id.strip_prefix("front.").unwrap()).unwrap();
            let mut asked = Vec::new();
            let shown = en.format(text, |name| {
                asked.push(name.to_owned());
                role.arguments.contains(&name).then_some(Value::Text("ARG"))
            });
            assert!(
                asked.iter().all(|name| role.arguments.contains(&name.as_str())),
                "{id}: {asked:?}"
            );
            assert!(!shown.contains('{') && !shown.contains('['), "{id}: {shown}");
        }
        // Q-1719: the logout countdown is bound to its stock text, so it has no fallback.
        assert_eq!(front.entries.len(), 8);
        assert_eq!(front.get("front.logout.countdown"), None);
        assert_eq!(
            front.get("front.select.delete_prompt"),
            Some("Delete {name}? This can't be undone.")
        );
        let json = serde_json::to_value(&report).unwrap();
        let listed: Vec<_> = json["program_text"]["client"]["fallback"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_str().unwrap().to_owned())
            .collect();
        for id in &fallbacks {
            assert!(listed.contains(id), "{id}: {listed:?}");
        }
        assert!(
            !listed.iter().any(|id| id == "front.logout.countdown"),
            "{listed:?}"
        );
        let json = json.to_string();
        for (_, text) in crate::profile::front::FALLBACK_MESSAGES {
            assert!(!json.contains(text), "{text}");
        }
    }

    // MAP-414 (51m §4.7) and MAP-416 (51m §6): with the item UI profile in the package, the repair failure and the
    // trade strings bind their stock texts through the text table reader and the strings writer.
    #[test]
    fn map_414_416_repair_failure_and_trade_strings() {
        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::toml(
                    cs_profile::engine::items_ui::FILE,
                    AssetKind::Profile,
                    Role::Client,
                    &toml::Table::new(),
                )
                .unwrap(),
            ])
            .unwrap();
        let texts = [3501_u32, 3502, 3504, 6071, 6072, 6311, 7604, 7614, 7655, 7680]
            .map(|id| (id, format!("Synthetic {id}")));
        let rows: Vec<_> = texts.iter().map(|(id, text)| (*id, text.as_str())).collect();
        let package = write_texts(&rows, package);
        let asset = package.asset(&"strings/en/items.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, "items", &asset.bytes).unwrap();
        for (id, text) in [
            ("items.code.repair", 7614),
            ("items.trade.waiting", 3501),
            ("items.trade.asked", 3502),
            ("items.trade.confirm", 7655),
            ("items.trade.declined", 6311),
            ("items.trade.cancelled", 6072),
            ("items.trade.left", 6072),
            ("items.trade.failed", 6071),
            ("items.trade.busy", 3504),
            ("items.trade.refused_auto", 7604),
            ("items.trade.cannot", 7680),
        ] {
            assert_eq!(table.get(id), Some(format!("Synthetic {text}").as_str()), "{id}");
        }
    }

    // MAP-416 (IWN-081, Q-1621): with the item UI profile in the package, `items.trade.asking` is "{other}" followed
    // by text 3503, as MAP-874's `board.sale.trade_sent`, read back through the pinned strings reader; `{other}` is
    // an argument the pinned engine declares for it. Without text 3503 it is empty (MAP-499A).
    #[test]
    fn map_416_trade_asking_line_q_1621() {
        use cs_profile::engine::items_ui::ItemString;

        let items_ui = || {
            let mut package = Package::default();
            package
                .add(vec![
                    ValidatedAsset::toml(
                        cs_profile::engine::items_ui::FILE,
                        AssetKind::Profile,
                        Role::Client,
                        &toml::Table::new(),
                    )
                    .unwrap(),
                ])
                .unwrap();
            package
        };
        let asking = |package: &Package| {
            let asset = package.asset(&"strings/en/items.toml".parse().unwrap()).unwrap();
            let table = strings::parse_source(LANGUAGE, "items", &asset.bytes).unwrap();
            table.get("items.trade.asking").map(str::to_owned)
        };
        let package = write_texts(&[(3503, " synthetic 3503"), (3501, "Synthetic 3501")], items_ui());
        assert_eq!(asking(&package).as_deref(), Some("{other} synthetic 3503"));
        let descriptor = ItemString::ALL
            .iter()
            .map(|string| string.descriptor())
            .find(|descriptor| descriptor.id == "items.trade.asking")
            .expect("the pin declares items.trade.asking");
        assert!(descriptor.placeholders.contains(&"other"));
        let package = write_texts(&[(3501, "Synthetic 3501")], items_ui());
        assert_eq!(asking(&package).as_deref(), Some(""));
    }

    // MAP-844 (51m line 5′), MAP-845, MAP-846 and MAP-865 (KOP-319): the seal tooltip rows take their stock texts
    // with the sealed character's placeholders, the fortune greeting is the coloured name followed by the layout's
    // caption, and the seal, preview and empty-slot strings are the converter's.
    #[test]
    fn map_844_845_846_865_item_extras_strings() {
        let mut entries: BTreeMap<String, String> = [
            (4586, "Synthetic {name}"),
            (4587, "Level : {level}"),
            (4588, "Progress : {progress:float:0}%"),
            (14028, "Race : "),
            (14029, "Class : "),
            (10351, "Too low"),
            (10353, "In form"),
        ]
        .into_iter()
        .map(|(id, text)| (format!("ko.text.{id}"), text.to_owned()))
        .collect();
        entries.insert("ko.ui.ui_us.co_fortune_us.str_2_1".into(), "!".into());
        let mut items = BTreeMap::new();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        c7_texts(&mut entries, &mut items, false, &mut report);
        for (key, expected) in [
            ("ko.seal.tooltip.4586", "Synthetic {sealed_name}"),
            ("ko.seal.tooltip.4587", "Level : {sealed_level}"),
            ("ko.seal.tooltip.4588", "Progress : {sealed_progress}%"),
            ("ko.seal.tooltip.14028", "Race : {sealed_race}"),
            ("ko.seal.tooltip.14029", "Class : {sealed_class}"),
            ("ko.fortune.greeting", "<font color=#ffff00>{name}</font>!"),
            ("ko.seal.slot", "{name}, level {level} {class}"),
            ("ko.seal.money", "{money:int:grouped}"),
            ("ko.seal.empty", "(empty)"),
            ("ko.preview.page", "{page}/{pages}"),
        ] {
            assert_eq!(entries[key], expected, "{key}");
        }
        assert_eq!(items["items.form.too_low"], "Too low");
        assert_eq!(items["items.form.in_form"], "In form");
        // The texts the item extras profile names are written, reported when the stock table lacks them.
        for id in [
            1511, 1513, 7045, 10350, 10352, 14030, 14031, 14032, 14033, 14034, 14035, 14036,
        ] {
            assert!(entries.contains_key(&format!("ko.text.{id}")), "{id}");
        }
        // MAP-845: the item extras' fixed string IDs take the texts the profile binds, 14031 for a sealed character.
        let ixc = ixc_texts(&entries);
        assert_eq!(ixc.len(), IXC_TEXTS.len());
        assert_eq!(ixc["ixc.seal.text.sealed"], entries["ko.text.14031"]);
        assert_eq!(ixc["ixc.form.too_low"], "Too low");
        assert_eq!(ixc["ixc.seal.slot"], "{name}, level {level} {class}");
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.reason.contains("14030"))
        );
    }

    // MAP-500 (KOP-175, SKC-090): skill texts become `ko.text.<id>` with their placeholders named, and the fixed
    // native-language messages are English converter strings (frozen and petrified: the skill tables' test).
    #[test]
    fn map_500_skill_texts_and_fixed_messages() {
        let package = write_texts(
            &[
                (4004, "Synthetic %s"),
                (4321, "Synthetic %s"),
                (4323, "Synthetic %d"),
                (6086, "Synthetic %d"),
                (4402, "Synthetic %s"),
            ],
            Package::default(),
        );
        // SKC-052: the own skill-use line is the optional string `skills.messages.using`, from text 4402.
        let skills = package.asset(&"strings/en/skills.toml".parse().unwrap()).unwrap();
        let skills = strings::parse_source(LANGUAGE, "skills", &skills.bytes).unwrap();
        assert_eq!(
            skills.entries[&"skills.messages.using".parse::<StringId>().unwrap()].as_str(),
            "Synthetic {name}"
        );
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        let text = |id: &str| {
            table.entries[&id.parse::<StringId>().unwrap()]
                .as_str()
                .to_owned()
        };
        assert_eq!(text("ko.text.4004"), "Synthetic {name}");
        assert_eq!(text("ko.text.4321"), "Synthetic {name}");
        assert_eq!(text("ko.text.4323"), "Synthetic {value}");
        assert_eq!(text("ko.text.6086"), "Synthetic {price}");
        assert_eq!(text("ko.extra.unique"), "This cannot be used on unique monsters.");
        let mut entries = BTreeMap::new();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let (familiar, _) = companion_texts(&mut entries, &mut report);
        assert_eq!(entries["ko.extra.no_pet"], "No pet is equipped.");
        assert_eq!(familiar["familiars.none_worn"], "No pet is equipped.");
    }

    /// MAP-751 (Q-2601): the familiar tooltip's rows as the profile names them, from stock-form texts through the
    /// strings writer, formatted with the arguments the client gives: the name, the level, and the progress and
    /// satiety as texts their formats already wrote. None keeps a placeholder.
    #[test]
    fn map_751_q_2601_the_familiar_tooltip_rows_take_the_client_s_arguments() {
        use cs_formats::strings::format::{Formatter, Value as Argument};
        let rows = [
            (4586, "Synthetic %s"),
            (4587, "Synthetic %d"),
            (4588, "Synthetic %2.f%%"),
            (4589, "Synthetic %2.f%%"),
        ];
        let (package, _) = convert_texts(&rows, &[], true, Package::default());
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        let entries: BTreeMap<String, String> = table
            .entries
            .iter()
            .map(|(id, text)| (id.to_string(), text.to_string()))
            .collect();
        let profile: toml::Table = toml::from_str(include_str!("../server/c7/companions_ui.toml")).unwrap();
        let formatter = Formatter::new(LANGUAGE);
        let rows = profile["fam"]["tooltip"]["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 4);
        for (row, shown) in rows.iter().zip(["Ann", "3", "42", "87"]) {
            let id = row["text"].as_str().unwrap();
            let text = formatter.format(&entries[id], |name| match name {
                "name" => Some(Argument::Text("Ann")),
                "level" => Some(Argument::UInt(3)),
                "progress" => Some(Argument::Text("42")),
                "satiety" => Some(Argument::Text("87")),
                _ => None,
            });
            assert!(!text.contains('{') && text.contains(shown), "{id}: {text}");
        }
        // The texts themselves keep the number formats their other users take.
        assert!(entries["ko.text.4588"].contains("{progress:"));
        assert!(entries["ko.text.4589"].contains("{satiety:"));
        assert_eq!(
            plain_placeholder("a {x:float:0} b {x} {y:int}", "x"),
            "a {x} b {x} {y:int}"
        );
    }

    /// Every string of a package's `strings/en`, by its full key.
    fn package_strings(package: &std::path::Path) -> BTreeMap<String, String> {
        fn walk(prefix: &str, table: &toml::Table, out: &mut BTreeMap<String, String>) {
            for (key, value) in table {
                let key = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                match value {
                    toml::Value::Table(inner) => walk(&key, inner, out),
                    toml::Value::String(text) => {
                        out.insert(key, text.clone());
                    }
                    _ => {}
                }
            }
        }
        let mut out = BTreeMap::new();
        let folder = package.join("strings").join(LANGUAGE);
        let mut files: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        files.sort();
        for file in files
            .iter()
            .filter(|file| file.extension().is_some_and(|ext| ext == "toml"))
        {
            let table: toml::Table = toml::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
            walk("", &table, &mut out);
        }
        out
    }

    /// Q-2601 (STR-010, STR-005A): what is wrong with `text`, the text of `key`, given the argument `names` the engine
    /// declares for it: malformed, a placeholder it doesn't declare, a brace left once each is given, or a format one
    /// of the name's declared kinds can't fill (Q-2628). A key no engine catalogue lists (a tooltip alias) declares no
    /// kinds, so only its names are checked.
    fn declared_text_findings(key: &str, text: &str, names: &[&str]) -> Vec<String> {
        use cs_formats::strings::{
            format::{Formatter, Value as Argument, placeholders, validate},
            kinds::unfilled_formats,
        };
        if validate(text).is_err() {
            return vec![format!("{key} malformed")];
        }
        let mut findings: Vec<String> = placeholders(text)
            .filter(|placeholder| !names.contains(placeholder))
            .map(|placeholder| format!("{key} undeclared {placeholder}"))
            .collect();
        let time = |name: &str| text.contains(&format!("{{{name}:time}}"));
        let shown = Formatter::new(LANGUAGE).format(text, |placeholder| {
            names.contains(&placeholder).then(|| {
                if time(placeholder) {
                    Argument::Time(std::time::Duration::from_secs(61))
                } else {
                    Argument::Shown { text: "1", number: 1 }
                }
            })
        });
        let doubled = text.matches("{{").count() + text.matches("}}").count();
        if shown.matches(['{', '}']).count() > doubled {
            findings.push(format!("{key} brace-left"));
        }
        if let Some(string) = cs_profile::engine::string_catalogues::engine_string(key) {
            for unfilled in unfilled_formats(text, |name| string.kinds_of(name)) {
                findings.push(format!(
                    "{key} {{{}:{}}} is given {}",
                    unfilled.name, unfilled.format, unfilled.kind
                ));
            }
        }
        findings
    }

    /// Q-2601 (Q-2628): a format the declared kind can't fill is found, as are the other faults; a text that takes
    /// its arguments is not.
    #[test]
    fn q_2628_a_format_the_declared_kind_cannot_fill_is_found() {
        let string = cs_profile::engine::string_catalogues::catalogues()
            .into_iter()
            .flat_map(|catalogue| catalogue.strings)
            .find(|string| {
                string.kinds.len() == string.placeholders.len()
                    && string
                        .kinds
                        .first()
                        .is_some_and(|kinds| *kinds == [cs_formats::strings::ArgKind::Text])
            })
            .expect("a catalogue string whose first name is text");
        let name = string.placeholders[0];
        let names = string.placeholders;
        let all = |first: &str| {
            std::iter::once(first.to_owned())
                .chain(names[1..].iter().map(|other| format!("{{{other}}}")))
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert!(declared_text_findings(string.id, &all(&format!("{{{name}}}")), names).is_empty());
        let findings = declared_text_findings(string.id, &all(&format!("{{{name}:int:grouped}}")), names);
        assert_eq!(
            findings,
            [format!("{} {{{name}:int:grouped}} is given text", string.id)]
        );
        let findings = declared_text_findings(string.id, &all("{other_name}"), names);
        assert!(
            findings
                .iter()
                .any(|finding| finding.ends_with("undeclared other_name")),
            "{findings:?}"
        );
        assert_eq!(
            declared_text_findings(string.id, "{", names),
            [format!("{} malformed", string.id)]
        );
    }

    /// Q-2601 (STR-010), over converted packages (`CS_TEXT_PACKAGES`, a folder whose subfolders are packages with
    /// `strings/en`): every text a string catalogue of the pinned engine names, and every tooltip alias (MAP-410),
    /// is well formed, uses only the placeholders the engine fills it with, leaves no brace once each of them is
    /// given, and (Q-2628) has no format a kind the engine declares for the name can't fill.
    #[test]
    fn q_2601_every_declared_text_takes_the_client_s_arguments() {
        let Some(root) = std::env::var_os("CS_TEXT_PACKAGES") else {
            eprintln!("SKIPPED: CS_TEXT_PACKAGES is not set");
            return;
        };
        // A tooltip alias writes some names with their format (`expires_in:time`); the name is what precedes it.
        let bare = |names: &[&'static str]| -> Vec<&'static str> {
            names
                .iter()
                .map(|name| name.split(':').next().unwrap_or(name))
                .collect()
        };
        let declared: Vec<(String, Vec<&str>)> = catalogue_arguments()
            .map(|(id, names)| (id.to_owned(), bare(names)))
            .chain(tooltip_aliases().map(|(id, names)| (format!("ko.tooltip.{id}"), bare(names))))
            .collect();
        let mut packages: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.join("strings").join(LANGUAGE).is_dir())
            .collect();
        packages.sort();
        assert!(
            !packages.is_empty(),
            "no package in {}",
            std::path::Path::new(&root).display()
        );
        let (mut checked, mut findings) = (0, Vec::new());
        for package in &packages {
            let name = package.file_name().unwrap().to_string_lossy();
            let entries = package_strings(package);
            for (key, names) in &declared {
                let Some(text) = entries.get(key) else {
                    continue;
                };
                checked += 1;
                findings.extend(
                    declared_text_findings(key, text, names)
                        .into_iter()
                        .map(|finding| format!("{name} {finding}")),
                );
            }
        }
        eprintln!(
            "declared texts checked over {} package(s): {checked}",
            packages.len()
        );
        assert!(
            findings.is_empty(),
            "{} finding(s): {findings:#?}",
            findings.len()
        );
    }

    /// Q-2600: a stall's price is written as the shop's, with thousands separators.
    #[test]
    fn q_2600_a_stall_s_price_is_grouped() {
        let package = write_texts(&[(4523, "Synthetic %d")], Package::default());
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        let price = table
            .entries
            .iter()
            .find(|(id, _)| id.to_string() == "ko.stall.price")
            .map(|(_, text)| text.to_string());
        assert_eq!(price.as_deref(), Some("Synthetic {stall_price:int:grouped}"));
    }

    // MAP-456 (MAP-221, SET-063): the frame and version line's `%.1f` and `%.3f` become `{fps:float:1}` and
    // `{version}`; a row with other placeholders is reported and written without them.
    #[test]
    fn map_456_frame_and_version_line() {
        let read = |row: &str| {
            let (package, report) = convert_texts(&[(7441, row)], &[], false, Package::default());
            let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
            let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
            let text = table.entries[&"ko.text.7441".parse::<StringId>().unwrap()]
                .as_str()
                .to_owned();
            let reported = report
                .warnings
                .iter()
                .any(|warning| warning.reason == "MAP-221: text row 7441 has unexpected placeholders");
            (text, reported)
        };
        assert_eq!(
            read("Synthetic %.1f / %.3f"),
            ("Synthetic {fps:float:1} / {version}".to_owned(), false)
        );
        let (text, reported) = read("Synthetic %d / %.3f");
        assert!(reported);
        assert!(!text.contains('{') && !text.contains('%'), "{text}");
    }

    // MAP-592 (CSC-132, Q-1575): the letter dates' `%.2d` fields become `{yy}`, `{month}` and `{day}`, padded to two
    // digits (`int:02`).
    #[test]
    fn map_592_letter_date_texts() {
        let package = write_texts(
            &[
                (12404, "Synthetic 20%.2d-%.2d-%.2d"),
                (12405, "Synthetic %.2d/%.2d/%.2d"),
            ],
            Package::default(),
        );
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        let text = |id: &str| {
            table.entries[&id.parse::<StringId>().unwrap()]
                .as_str()
                .to_owned()
        };
        assert_eq!(
            text("ko.text.12404"),
            "Synthetic 20{yy:int:02}-{month:int:02}-{day:int:02}"
        );
        assert_eq!(
            text("ko.text.12405"),
            "Synthetic {yy:int:02}/{month:int:02}/{day:int:02}"
        );
    }

    // MAP-604 (CSC-130 to CSC-135, Q-1821): the mail strings' `%d` and `%s` take the CSC names in order, and a
    // count that doesn't match is reported as MAP-221's.
    #[test]
    fn map_604_mail_strings_name_their_placeholders() {
        let (package, report) = convert_texts(
            &[
                (12400, "Synthetic %d"),
                (12401, "Synthetic: %s"),
                (12402, "%d of %d"),
                (12403, "From %s"),
                (12406, "%s"),
                (12407, "Cost %d"),
                (12419, "Synthetic %d/%d"),
            ],
            &[],
            true,
            Package::default(),
        );
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        let text = |id: &str| table.get(id).unwrap().to_owned();
        assert_eq!(text("ko.text.12400"), "Synthetic {days}");
        assert_eq!(text("ko.text.12401"), "Synthetic: {subject}");
        assert_eq!(text("ko.text.12402"), "{page} of {pages}");
        assert_eq!(text("ko.text.12403"), "From {name}");
        assert_eq!(text("ko.text.12406"), "{name}");
        assert_eq!(text("ko.text.12407"), "Cost {amount}");
        assert_eq!(text("ko.text.12419"), "Synthetic {count}/{max}");
        assert!(report.warnings.iter().all(|w| !w.reason.starts_with("MAP-221")));

        for (id, row) in [(12402, "Page %d"), (12407, "Cost %s")] {
            let (package, report) = convert_texts(&[(id, row)], &[], true, Package::default());
            let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
            let table = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
            let text = table.get(&format!("ko.text.{id}")).unwrap();
            assert!(!text.contains('%') && !text.contains('{'), "{text}");
            let reason = format!("MAP-221: text row {id} has unexpected placeholders");
            assert!(report.warnings.iter().any(|w| w.reason == reason), "{id}");
        }
    }

    /// Q-2588: the board's asking lines and the clan's online lines name the character, the familiar's mode line the
    /// stance, and their aliases carry the names too.
    #[test]
    fn q_2588_the_raw_marks_take_their_names() {
        let (package, _) = convert_texts(
            &[
                (3424, "Asked %s"),
                (3425, "%s is busy"),
                (2734, "%s online"),
                (2735, "%s offline"),
                (7673, "Mode: %s"),
            ],
            &[],
            true,
            Package::default(),
        );
        let file = |name: &str| {
            let asset = package
                .asset(&format!("strings/en/{name}.toml").parse().unwrap())
                .unwrap();
            strings::parse_source(LANGUAGE, name, &asset.bytes).unwrap()
        };
        let ko = file("ko");
        for (id, text) in [
            (3424, "Asked {name}"),
            (3425, "{name} is busy"),
            (2734, "{name} online"),
            (2735, "{name} offline"),
            (7673, "Mode: {stance}"),
        ] {
            assert_eq!(ko.get(&format!("ko.text.{id}")), Some(text), "{id}");
        }
        let party = file("party");
        assert_eq!(party.get("party.board.ask_sent"), Some("Asked {name}"));
        assert_eq!(party.get("party.board.ask_busy"), Some("{name} is busy"));
    }

    /// MAP-583 (Q-2588, Q-2636): a printf directive of any kind, with flags, width, precision and length, is a mark;
    /// `%%` and a `%` before a space are literal signs.
    #[test]
    fn map_583_q_2588_raw_marks() {
        for text in [
            "%s", "a %d b", "%u", "%-5s", "%02d", "100%%%s", "%x", "%.2f", "%I64d", "%lu", "%c", "%*d",
        ] {
            assert!(has_raw_mark(text), "{text}");
        }
        for text in ["", "100%", "50% increase", "100%% done", "{name}", "5 %", "%%d"] {
            assert!(!has_raw_mark(text), "{text}");
        }
    }

    /// MAP-583 (Q-2588): the package-wide check fails on a printed string with a raw mark, whether a profile names it
    /// or it is an alias, and lets through one named only under `info.groups` and an unnamed stock text.
    #[test]
    fn map_583_q_2588_no_printed_string_keeps_a_raw_mark() {
        let package = |strings: &str, profile: &str| {
            let mut package = Package::default();
            package
                .add(vec![
                    ValidatedAsset::source(
                        "strings/en/ko.toml",
                        AssetKind::Strings,
                        Role::Client,
                        strings.into(),
                    )
                    .unwrap(),
                    ValidatedAsset::source(
                        "profile/info.toml",
                        AssetKind::Profile,
                        Role::Client,
                        profile.into(),
                    )
                    .unwrap(),
                ])
                .unwrap();
            package
        };
        let groups = "[info]\ngroups = [\"ko.text.1\"]\n";
        assert!(
            raw_marks(&package(
                "\"ko.text.1\" = \"%s\"\n\"ko.text.2\" = \"%d\"\n",
                groups
            ))
            .is_ok()
        );
        let named = "[info]\ngroups = []\nline = \"ko.text.2\"\n";
        let error = raw_marks(&package("\"ko.text.2\" = \"%d\"\n", named)).unwrap_err();
        assert!(error.to_string().contains("ko.text.2"), "{error}");
        let alias = raw_marks(&package("\"party.board.ask_sent\" = \"%s\"\n", groups)).unwrap_err();
        assert!(alias.to_string().contains("party.board.ask_sent"), "{alias}");
        assert!(raw_marks(&package("\"party.board.ask_sent\" = \"{name}\"\n", groups)).is_ok());
    }

    /// MAP-583 (Q-2636): a string an event script or a rule script names is checked too, and the error names the place;
    /// KOP-020's line counts the finished stock texts that keep a directive, once.
    #[test]
    fn map_583_q_2636_events_and_scripts_are_checked_and_kop_020_counts_once() {
        let package = |strings: &str, events: &str, script: &str| {
            let mut package = Package::default();
            package
                .add(vec![
                    ValidatedAsset::source(
                        "strings/en/ko.toml",
                        AssetKind::Strings,
                        Role::Client,
                        strings.into(),
                    )
                    .unwrap(),
                    ValidatedAsset::source("events/1.csevt", AssetKind::Events, Role::Client, events.into())
                        .unwrap(),
                    ValidatedAsset::source(
                        "profile/rules/talk.luau",
                        AssetKind::Script,
                        Role::Client,
                        script.into(),
                    )
                    .unwrap(),
                ])
                .unwrap();
            package
        };
        let strings = "\"ko.quest_talk.1\" = \"%d\"\n\"ko.text.2\" = \"%.1f\"\n\"ko.text.3\" = \"plain\"\n";
        let talk = "[[event]]\nid = 1\n[[event.do]]\nop = \"menu\"\ntext = \"ko.quest_talk.1\"\n";
        let error = raw_marks(&package(strings, talk, "")).unwrap_err().to_string();
        assert!(
            error.contains("ko.quest_talk.1 (named by events/1.csevt)"),
            "{error}"
        );
        assert!(!error.contains("ko.text.2"), "{error}");
        let script = "local line = \"ko.text.2\"\n";
        let error = raw_marks(&package(strings, "", script)).unwrap_err().to_string();
        assert!(
            error.contains("ko.text.2 (named by profile/rules/talk.luau)"),
            "{error}"
        );
        assert!(!error.contains("ko.quest_talk.1"), "{error}");
        assert!(raw_marks(&package(strings, "", "local line = \"ko.text.3\"\n")).is_ok());
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        printf_rows_line(&package(strings, "", ""), &mut report).unwrap();
        let lines: Vec<_> = report
            .warnings
            .iter()
            .map(|warning| warning.reason.as_str())
            .collect();
        assert_eq!(
            lines,
            ["KOP-020 (Q-2636): 1 texts keep a printf directive no binding rewrites; nothing prints them"]
        );
    }

    /// MAP-552 (Q-2637): an event opening a talk or menu with an empty text and no labelled choice fails the
    /// conversion; a text, or one choice with a label, lets it through.
    #[test]
    fn map_552_q_2637_no_event_opens_an_empty_talk() {
        let package = |events: &str| {
            let mut package = Package::default();
            let strings = "\"ko.quest_talk.1\" = \"\"\n\"ko.quest_talk.2\" = \"Hello\"\n\"ko.quest_menu.1\" = \"\"\n\
                           \"ko.quest_menu.2\" = \"Yes\"\n";
            package
                .add(vec![
                    ValidatedAsset::source(
                        "strings/en/ko.toml",
                        AssetKind::Strings,
                        Role::Client,
                        strings.into(),
                    )
                    .unwrap(),
                    ValidatedAsset::source("events/7.csevt", AssetKind::Events, Role::Client, events.into())
                        .unwrap(),
                ])
                .unwrap();
            package
        };
        let event = |operation: &str| format!("format = 1\n[[event]]\nid = 9\n[[event.do]]\n{operation}\n");
        let empty =
            event("op = \"menu\"\ntext = \"ko.quest_talk.1\"\nchoices = [{ label = \"ko.quest_menu.1\" }]");
        let error = empty_talk(&package(&empty)).unwrap_err().to_string();
        assert!(error.contains("events/7.csevt event 9"), "{error}");
        assert!(empty_talk(&package(&event("op = \"say\"\ntext = \"ko.quest_talk.3\""))).is_err());
        for fine in [
            "op = \"menu\"\ntext = \"ko.quest_talk.1\"\nchoices = [{ label = \"ko.quest_menu.2\" }]",
            "op = \"say\"\ntext = \"ko.quest_talk.2\"",
            "op = \"run\"\nevent = 3",
        ] {
            assert!(empty_talk(&package(&event(fine))).is_ok(), "{fine}");
        }
    }

    /// MAP-583 (Q-2630): a profile naming a 1.264 row that only says no translation is needed fails; the strings file
    /// that holds it, and a profile naming another row, pass.
    #[test]
    fn map_583_q_2630_nothing_names_a_row_that_needs_no_words() {
        let package = |profile: &str| {
            let mut package = Package::default();
            package
                .add(vec![
                    ValidatedAsset::source(
                        "strings/en/ko.toml",
                        AssetKind::Strings,
                        Role::Client,
                        "\"ko.text.11100\" = \"x\"\n".into(),
                    )
                    .unwrap(),
                    ValidatedAsset::source(
                        "profile/info.toml",
                        AssetKind::Profile,
                        Role::Client,
                        profile.into(),
                    )
                    .unwrap(),
                ])
                .unwrap();
            package
        };
        assert!(no_words_named(&package("[info]\nline = \"ko.text.111000\"\n")).is_ok());
        assert!(no_words_named(&package("[info]\nline = \"ko.text.11300\"\n")).is_ok());
        let error = no_words_named(&package("[info]\nline = \"ko.text.11100\"\n")).unwrap_err();
        assert!(
            error.to_string().contains("profile/info.toml: ko.text.11100"),
            "{error}"
        );
    }

    // MAP-569 (Q11): the party board's automatic-entry refusal prints text 15410.
    #[test]
    fn map_569_board_auto_entry_prints_15410() {
        let (package, _) = convert_texts(
            &[(15410, "Synthetic"), (15411, "Other")],
            &[],
            true,
            Package::default(),
        );
        let asset = package.asset(&"strings/en/party.toml".parse().unwrap()).unwrap();
        let party = strings::parse_source(LANGUAGE, "party", &asset.bytes).unwrap();
        assert_eq!(party.get("party.board.no_auto"), Some("Synthetic"));
    }

    // STR-010 `int:0N` (Q-1570, MAP-197, KOP-020): `%0Nd` and `%0Nu` keep their zero padding as `:int:0N`; other
    // widths and flags keep today's bare names (`%.Nd` is Q-1575's, below), and a binding's own format wins.
    #[test]
    fn str_010_q_1570_zero_padded_directives_become_padded_ints() {
        let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];
        assert_eq!(
            rewrite_placeholders("%02d:%02d", Some(&names)),
            ("{a:int:02}:{b:int:02}".into(), 2)
        );
        assert_eq!(
            rewrite_placeholders("%d %u %01u %09d", Some(&names)).0,
            "{a} {b} {c:int:01} {d:int:09}"
        );
        assert_eq!(
            rewrite_placeholders("%2d %-2d %-02d %+02d %010d %0d %02x %02s %002d", Some(&names)).0,
            "{a} {b} {c} {d} {e} {f} {g} {h} {i}"
        );
        assert_eq!(
            rewrite_placeholders("%02d %05u", Some(&["t:time", "p:int:grouped"])).0,
            "{t:time} {p:int:grouped}"
        );
        assert_eq!(printf_placeholders("%02d:%02d"), ["02d", "02d"]);

        // Through the stock table reader, the strings writer (as a server conversion, which writes MAP-786's stall
        // aliases) and the pinned compiled-table writer and reader.
        let rows = [
            (7706, "Synthetic %02d:%02d"),
            (7707, "Synthetic %d:%d"),
            // MAP-404 and MAP-558 give these rows their own formats, which win over the directive's.
            (2603, "Synthetic %02d/%02d"),
            (10100, "Synthetic %03d"),
        ];
        let (package, _) = convert_texts(&rows, &[], true, Package::default());
        let compiled = |namespace: &str| {
            let file = format!("strings/en/{namespace}.toml");
            let asset = package.asset(&file.parse().unwrap()).unwrap();
            let source = strings::parse_source(LANGUAGE, namespace, &asset.bytes).unwrap();
            strings::write(&source).unwrap()
        };
        let ko = compiled(NAMESPACE);
        let ko = strings::read(&ko, &strings::asset_path(LANGUAGE, NAMESPACE).unwrap()).unwrap();
        assert_eq!(
            ko.get("ko.text.7706"),
            Some("Synthetic {hour:int:02}:{minute:int:02}")
        );
        assert_eq!(ko.get("ko.text.7707"), Some("Synthetic {hour}:{minute}"));
        assert_eq!(
            ko.get("ko.text.2603"),
            Some("Synthetic {weight:float:1}/{capacity:float:1}")
        );
        assert_eq!(ko.get("ko.text.10100"), Some("Synthetic {levels:int}"));
        let items = compiled("items");
        let items = strings::read(&items, &strings::asset_path(LANGUAGE, "items").unwrap()).unwrap();
        assert_eq!(
            items.get("items.stall.opened"),
            Some("Synthetic {hour:int:02}:{minute:int:02}")
        );

        // The pinned formatter draws 9:05 as `09:05`; `%d` stays unpadded.
        use strings::format::{Formatter, Value};
        let en = Formatter::new(LANGUAGE);
        let clock = |name: &str| Some(Value::UInt(if name == "hour" { 9 } else { 5 }));
        assert_eq!(
            en.format(ko.get("ko.text.7706").unwrap(), clock),
            "Synthetic 09:05"
        );
        assert_eq!(en.format(ko.get("ko.text.7707").unwrap(), clock), "Synthetic 9:5");
        assert_eq!(en.format("{m:int:02}", |_| Some(Value::UInt(5))), "05");
    }

    // MAP-221 (Q-1575, 51g §2.3): `%.Nd` and `%.Nu` (precision N 1–9 alone) are printf's zero padding and become
    // `:int:0N`; MAP-592's mail dates and MAP-649's siege dates (the stock `%.2d` rows) come out padded, and every
    // other precision form keeps its meaning.
    #[test]
    fn map_221_map_592_q_1575_precision_pads_integers() {
        let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];
        assert_eq!(
            rewrite_placeholders("%.2d-%.2d", Some(&names)),
            ("{a:int:02}-{b:int:02}".into(), 2)
        );
        assert_eq!(
            rewrite_placeholders("%.1u %.9d %.2u", Some(&names)).0,
            "{a:int:01} {b:int:09} {c:int:02}"
        );
        // Floats keep MAP-221's `float:N`; zero, two-digit and flagged or widened precisions, and precisions on
        // other kinds, keep today's bare names.
        assert_eq!(
            rewrite_placeholders("%.2f %.1f %.3f %2.f %.f %f", Some(&names)).0,
            "{a:float:2} {b:float:1} {c:float:3} {d:float:0} {e:float:0} {f:float:6}"
        );
        assert_eq!(
            rewrite_placeholders("%.0d %.02d %.10d %5.2d %0.2d %-.2d %.2x %.2s %.d", Some(&names)).0,
            "{a} {b} {c} {d} {e} {f} {g} {h} {i}"
        );
        // A binding's own format still wins.
        assert_eq!(
            rewrite_placeholders("%.2d %.2d", Some(&["t:time", "p:int:grouped"])).0,
            "{t:time} {p:int:grouped}"
        );
        assert_eq!(printf_placeholders("%.2d:%.2f"), [".2d", ".2f"]);

        // Through the stock table reader, the strings writer (as a server conversion) and the pinned compiled-table
        // writer and reader.
        let rows = [
            (12404, "Synthetic received 20%.2d-%.2d-%.2d"),
            (12405, "Synthetic picked up 20%.2d-%.2d-%.2d"),
            (10216, "[Synthetic %s %.2d:%.2d ~ %s %.2d:%.2d]"),
            (7441, "Synthetic %.1f / %.3f"),
        ];
        let (package, _) = convert_texts(&rows, &[], true, Package::default());
        let asset = format!("strings/en/{NAMESPACE}.toml");
        let asset = package.asset(&asset.parse().unwrap()).unwrap();
        let source = strings::parse_source(LANGUAGE, NAMESPACE, &asset.bytes).unwrap();
        let ko = strings::write(&source).unwrap();
        let ko = strings::read(&ko, &strings::asset_path(LANGUAGE, NAMESPACE).unwrap()).unwrap();
        // `mail.date_text` and `mail.history_date_text` name these rows (MAP-592, `kop_210_letter_values`).
        assert_eq!(
            ko.get("ko.text.12404"),
            Some("Synthetic received 20{yy:int:02}-{month:int:02}-{day:int:02}")
        );
        assert_eq!(
            ko.get("ko.text.12405"),
            Some("Synthetic picked up 20{yy:int:02}-{month:int:02}-{day:int:02}")
        );
        // MAP-649: `wkc.siege.dates` keeps `{from_time}` and the stock 24:00 in place of the padded fields.
        assert_eq!(
            ko.get("ko.text.10216"),
            Some("[Synthetic {from_day} {from_time} ~ {until_day} 24:00]")
        );
        // SET-063's frame line keeps its one-decimal `fps` (its version is MAP-221's plain `{version}`).
        assert_eq!(
            ko.get("ko.text.7441"),
            Some("Synthetic {fps:float:1} / {version}")
        );

        // The pinned formatter draws 3 as `03`, and a letter's yymmdd 060309 as 2006-03-09.
        use strings::format::{Formatter, Value};
        let en = Formatter::new(LANGUAGE);
        assert_eq!(
            en.format("{a:int:02}-{b:int:02}", |name| Some(Value::UInt(
                if name == "a" { 3 } else { 12 }
            ))),
            "03-12"
        );
        let date = |name: &str| {
            Some(Value::UInt(match name {
                "yy" => 6,
                "month" => 3,
                _ => 9,
            }))
        };
        assert_eq!(
            en.format(ko.get("ko.text.12404").unwrap(), date),
            "Synthetic received 2006-03-09"
        );
    }
}
