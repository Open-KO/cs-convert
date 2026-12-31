//! MAP-583 (Q-2622): the lines the 1.264 and 1.298 clients lack or left untranslated. Before 1534 some rows of the
//! English text table are empty, absent or still Korean; in these two clients a line the package uses whose row is one
//! of these is written in the converter's own words, and a row the client has in English stays. Every other client's
//! rows stay.
use std::collections::BTreeMap;

use ko_formats::tables::texts::{TextRow, TextTable};

/// Each text row written in the converter's own words, with whether it is written whatever the row holds (it holds
/// another line in these two clients, or one with other marks). Marks are as in 1534's row and bound the same way.
pub(super) const ROWS: &[(u32, &str, bool)] = &[
    (2533, "Can't be sent by mail", false),
    (2901, "Logging in failed. Please contact customer service.", true),
    (2902, "Logging in failed. Please try again.", true),
    (2903, "This account does not exist.", true),
    (2904, "This account does not exist.", true),
    (
        2907,
        "This account is blocked. Please contact customer service.",
        true,
    ),
    // One line, as 1534's row: the client wraps it.
    (
        2915,
        "This account is already logged in. Do you want to end the other connection?",
        false,
    ),
    // 1.298 only: 1.264 has its own line for a miss, row 3016, which the moved run gives it.
    (3015, "%s: missed.", false),
    (4580, "Can't be traded, sold or stored", false),
    (4581, "Can't be traded or sold", false),
    (6716, "The reading failed.", false),
    (7672, "You can't call any more guards.", false),
    (7675, "You can't create any more characters.", false),
    (7694, "Do you want to leave the clan?", false),
    (7695, "Do you want to disband the clan?", false),
    // The four marks in 1534's order: hour, minute, buyer, item.
    (7703, "Sold at %d:%d to %s: %s", true),
    (8012, "Sit", false),
    (8013, "Walk", false),
    (8014, "Position", false),
    (8112, "Sit down or stand up. (C)", false),
    (8113, "Walk or run.", false),
    (8114, "Shows where your character stands: /%s", false),
    (8803, "Report", true),
    (9407, "Report", true),
    (12815, "Report", false),
    (
        8903,
        "Report a player: click on the character, then type /%s",
        true,
    ),
    (
        9507,
        "Report a player to the game masters: click on the character, then type /%s",
        true,
    ),
    (11307, "Order of the King: %s", false),
    (12426, "You can't use the mail while dead.", false),
    (12700, "Gate", false),
    (12801, "Invite to party", false),
    (12813, "Remove from party", false),
];

/// The rows written for 1.298 only.
const NOT_1264: &[u32] = &[3015];

/// The first and the second nation's names: the client's own texts (51j §11.6), which the rows below name.
const NATIONS: [u32; 2] = [11901, 11902];

/// Each row whose words name a nation, with the nation (0 or 1 of `NATIONS`) and the words around its name: the
/// nation's name is the client's own text.
pub(super) const NATION_ROWS: &[(u32, usize, &str, &str)] = &[
    (11624, 0, "War zone ", ""),
    (11625, 1, "War zone ", ""),
    (12701, 0, "Gate of ", ""),
    (12702, 1, "Gate of ", ""),
    (
        3214,
        0,
        "A ",
        " woman who becomes a priest. She heals her allies, or weakens the enemy with curses.",
    ),
];

/// Each named key written in the converter's own words where its line is empty or untranslated.
pub(super) const NAMED: &[(&str, &str)] = &[
    ("hud.buffs.seconds", "{name}: {seconds} seconds left"),
    ("hud.chat.hidden", "The chat window is closed."),
    ("hud.cmd.location", "Position {x}, {z}"),
    (
        "hud.death.res_refused",
        "A scroll can't revive you: you lost no experience.",
    ),
    ("hud.exp.bonus", "Experience bonus: {times} times."),
    ("hud.money.bonus", "Coin bonus: {times} times."),
    ("hud.mail.tooltip", "Click to open your mail."),
    ("hud.plate.npc_title", "{title}"),
    ("hud.plate.report", "[Reported]"),
    ("hud.target.none", "Nobody is selected."),
    ("party.no_target", "Nobody is selected."),
    ("items.bag_confirm", "A bag can't be taken off again. Put it on?"),
    ("items.cannot_destroy", "A sealed item can't be destroyed."),
    (
        "items.code.storage.no_space",
        "The storage already holds this item. Please contact customer service.",
    ),
    ("items.service.secret_wrong", "The number is wrong."),
    ("items.shop.bought", "{price} coins spent."),
    ("items.shop.sold", "{price} coins earned."),
    ("items.shop.sell_confirm", "Sell {item}?"),
    ("items.stall.opened", "Stall opened at {hour}:{minute}."),
    ("items.stall.closed", "Stall closed at {hour}:{minute}."),
    ("items.stall.sealed", "A sealed item can't be traded."),
    ("items.trade.cannot", "Choose somebody to trade with."),
    ("items.broken", "{item} is worn out and has broken."),
    ("items.expired", "The time of {item} is over, and it is gone."),
    ("ko.mall.unavailable", "The store is closed on this server."),
    ("ko.social.room_joined", "{name}: entered the room."),
    ("ko.social.room_left", "{name}: left the room."),
    (
        "ko.stall.room",
        "You can't have a chat room and a stall at the same time.",
    ),
    ("ko.tooltip.15715", "Contribution needed: {buy_price}"),
    ("ko.ui.quest_viewer.btn_accept", "Accept"),
    ("ko.ui.quest_viewer.btn_close", "Close"),
    ("map.send_unavailable", "Not available yet."),
    (
        "party.board.no_auto",
        "No open party suits you now. Please try again later.",
    ),
    ("party.locked", "You can't leave the party here."),
    ("quests.help.faq_title", "Questions"),
    ("quests.help.none", "Nothing was found."),
    ("quests.journal.count", "{count:int}"),
    ("quests.progress.items_done", "All items collected."),
    ("quests.progress.kills_done", "All monsters defeated."),
    ("quests.progress.title", "{title}"),
    (
        "quests.result.money_limit",
        "You can't take the reward: you would carry too many coins.",
    ),
    (
        "quests.result.no_space",
        "You can't take the reward: your bag is full.",
    ),
    (
        "quests.result.too_heavy",
        "You can't take the reward: it is too heavy for you.",
    ),
    ("quests.suffix_active", "[Active]"),
    ("quests.suffix_ready", "[Reward waiting]"),
    ("reset.result.ok", "The points are free again."),
    (
        "reset.result.class",
        "You need your first job change before this.",
    ),
    ("town.refused", "You can't do that here."),
    ("town.result.zone", "You can't do that here."),
    (
        "warp.result.cooldown",
        "You traded a moment ago. Please wait two minutes before you travel.",
    ),
    ("warp.result.full", "The arena is full. Please try again later."),
];

/// Q-2623: the plain word for a zone text no warp names: 11900, and the arenas 11604 to 11608 and 11612.
fn zone_word(text: u32) -> Option<&'static str> {
    match text {
        11900 => Some("Field"),
        11604..=11608 | 11612 => Some("Arena"),
        _ => None,
    }
}

/// MAP-583 (Q-2623): each zone text (`zones`: zone ID to its label's text row) that the client lacks takes the name
/// (Q-2615) of the first warp, by zone then warp number (`warps`: zone, number, destination, name ID), that leads to a
/// zone with that label, trimmed; else `zone_word`'s; else it stays, and is returned to be reported. `ko.text.<n>` and
/// every `ko.zone.<id>` with that label get it.
pub(super) fn zone_names(
    entries: &mut BTreeMap<String, String>,
    zones: &BTreeMap<u32, u32>,
    warps: &[(u16, u32, u16, String)],
) -> Vec<u32> {
    let mut labels: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (&zone, &text) in zones {
        labels.entry(text).or_default().push(zone);
    }
    let mut unresolved = Vec::new();
    for (text, ids) in labels {
        let key = format!("ko.text.{text}");
        if entries.get(&key).is_some_and(|held| !lacking(held)) {
            continue;
        }
        let from_warp = warps
            .iter()
            .filter(|(_, _, to, _)| ids.contains(&u32::from(*to)))
            .filter_map(|(_, _, _, name)| entries.get(name))
            .map(|name| name.trim())
            .find(|name| !name.is_empty() && name.is_ascii() && !lacking(name))
            .map(str::to_owned);
        let Some(name) = from_warp.or_else(|| zone_word(text).map(str::to_owned)) else {
            unresolved.push(text);
            continue;
        };
        for id in ids {
            entries.insert(format!("ko.zone.{id}"), name.clone());
        }
        entries.insert(key, name);
    }
    unresolved
}

/// Whether a line is one the client lacks or left untranslated: empty, or still Korean.
pub(super) fn lacking(text: &str) -> bool {
    text.trim().is_empty() || crate::items::untranslated(text)
}

/// Writes `ROWS` and `NATION_ROWS` into a 1.264 or 1.298 text table (already in 1534's numbering): each row the table
/// lacks, holds empty or still in Korean, or that is written whatever it holds. A nation row whose nation text is
/// itself lacking stays as it is, and is returned to be reported.
pub(super) fn fill(texts: &mut TextTable, ko1264: bool) -> Vec<u32> {
    let mut read: BTreeMap<u32, usize> = BTreeMap::new();
    for (at, row) in texts.rows.iter().enumerate() {
        read.entry(row.id).or_insert(at);
    }
    let held = |texts: &TextTable, id: u32| read.get(&id).map(|&at| texts.rows[at].text.clone());
    let mut written: BTreeMap<u32, String> = BTreeMap::new();
    for &(id, words, always) in ROWS {
        if ko1264 && NOT_1264.contains(&id) {
            continue;
        }
        if always || held(texts, id).is_none_or(|text| lacking(&text)) {
            written.insert(id, words.to_owned());
        }
    }
    let mut unresolved = Vec::new();
    for &(id, nation, before, after) in NATION_ROWS {
        if !held(texts, id).is_none_or(|text| lacking(&text)) {
            continue;
        }
        match held(texts, NATIONS[nation]).filter(|name| !lacking(name)) {
            Some(name) => {
                written.insert(id, format!("{before}{}{after}", name.trim()));
            }
            None => unresolved.push(id),
        }
    }
    for (id, text) in written {
        match read.get(&id) {
            Some(&at) => texts.rows[at].text = text,
            None => texts.rows.push(TextRow { id, text }),
        }
    }
    unresolved
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[(u32, &str)]) -> TextTable {
        TextTable {
            rows: rows
                .iter()
                .map(|(id, text)| TextRow {
                    id: *id,
                    text: (*text).to_owned(),
                })
                .collect(),
            duplicate_rows: 0,
            trailing_bytes: 0,
        }
    }

    fn text(table: &TextTable, id: u32) -> Option<&str> {
        table
            .rows
            .iter()
            .find(|row| row.id == id)
            .map(|row| row.text.as_str())
    }

    /// MAP-583 (Q-2622): an empty, absent or Korean row takes the converter's words, an English one stays unless it is
    /// written whatever it holds, and a nation row names the client's own nation text, or stays where that is lacking.
    #[test]
    fn map_583_q_2622_own_words_for_lacking_rows() {
        // A Korean letter in cp949 (B0 A1), read as Windows-1252, is the pair below.
        let korean = "\u{b0}\u{a1}";
        let mut texts = table(&[
            (2533, ""),
            (4580, korean),
            (4581, "Already English"),
            (3015, "Another line %d"),
            (11901, "First"),
            (11902, korean),
            (11624, ""),
            (12702, ""),
        ]);
        let unresolved = fill(&mut texts, false);
        assert_eq!(text(&texts, 2533), Some("Can't be sent by mail"));
        assert_eq!(text(&texts, 4580), Some("Can't be traded, sold or stored"));
        assert_eq!(text(&texts, 4581), Some("Already English"));
        assert_eq!(
            text(&texts, 3015),
            Some("Another line %d"),
            "English, so it stays"
        );
        let mut login = table(&[(2915, korean), (7672, korean), (7675, "Already English")]);
        fill(&mut login, true);
        assert_eq!(
            text(&login, 2915),
            Some("This account is already logged in. Do you want to end the other connection?")
        );
        assert_eq!(text(&login, 7672), Some("You can't call any more guards."));
        assert_eq!(
            text(&login, 7675),
            Some("Already English"),
            "English, so it stays"
        );
        let mut missed = table(&[(3015, "")]);
        fill(&mut missed, true);
        assert_eq!(text(&missed, 3015), Some(""), "1.264 keeps its own, moved line");
        let mut stall = table(&[(7703, "Another line")]);
        fill(&mut stall, true);
        assert_eq!(
            text(&stall, 7703),
            Some("Sold at %d:%d to %s: %s"),
            "written whatever it holds"
        );
        assert_eq!(
            text(&texts, 6716),
            Some("The reading failed."),
            "absent, so added"
        );
        assert_eq!(text(&texts, 11624), Some("War zone First"));
        assert_eq!(
            text(&texts, 12702),
            Some(""),
            "the second nation's text is Korean"
        );
        assert_eq!(
            text(&texts, 3214),
            Some(
                "A First woman who becomes a priest. She heals her allies, or weakens the enemy with curses."
            )
        );
        assert_eq!(unresolved, [11625, 12702]);
        assert!(lacking(korean) && lacking(" ") && !lacking("Report"));
        let keys: std::collections::BTreeSet<&str> = NAMED.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys.len(), NAMED.len(), "each key once");
    }

    /// MAP-583 (Q-2623): a lacking zone text takes the first named warp's name that leads to a zone with its label, by
    /// zone then number; one no warp names takes the plain word, else stays; an English one stays.
    #[test]
    fn map_583_q_2623_zone_names_from_the_warps() {
        let korean = "\u{b0}\u{a1}";
        let mut entries = BTreeMap::from([
            ("ko.text.11600".to_owned(), korean.to_owned()),
            ("ko.text.11604".to_owned(), String::new()),
            ("ko.text.11700".to_owned(), korean.to_owned()),
            ("ko.text.11800".to_owned(), "English Zone".to_owned()),
            ("ko.warp.1.5.name".to_owned(), korean.to_owned()),
            ("ko.warp.1.7.name".to_owned(), " Synthetic Vale ".to_owned()),
            ("ko.warp.2.1.name".to_owned(), "Later Vale".to_owned()),
        ]);
        let zones = BTreeMap::from([(30, 11600), (31, 11600), (40, 11604), (50, 11700), (60, 11800)]);
        let warps = [
            (1, 5, 30, "ko.warp.1.5.name".to_owned()),
            (1, 7, 31, "ko.warp.1.7.name".to_owned()),
            (2, 1, 30, "ko.warp.2.1.name".to_owned()),
        ];
        let unresolved = zone_names(&mut entries, &zones, &warps);
        assert_eq!(entries["ko.text.11600"], "Synthetic Vale");
        assert_eq!(entries["ko.zone.30"], "Synthetic Vale");
        assert_eq!(entries["ko.zone.31"], "Synthetic Vale");
        assert_eq!(entries["ko.text.11604"], "Arena");
        assert_eq!(entries["ko.zone.40"], "Arena");
        assert_eq!(entries["ko.text.11800"], "English Zone");
        assert!(!entries.contains_key("ko.zone.60"));
        assert_eq!(unresolved, [11700]);
    }

    #[test]
    fn map_583_q_2622_each_named_key_once() {
        let keys: std::collections::BTreeSet<&str> = NAMED.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys.len(), NAMED.len(), "each key once");
    }
}
