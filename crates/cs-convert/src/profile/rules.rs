//! KOP-060 and KOP-120 profile rules and their conversion-time constants.

use cs_pack_core::Role;
use std::{fmt::Write as _, sync::LazyLock};

pub const SKILL_VALUES_SOURCE: &str = include_str!("skills.toml");

pub const ITEM_VALUES_SOURCE: &str = include_str!("item_values.toml");

static ITEM_VALUES: LazyLock<toml::Table> =
    LazyLock::new(|| toml::from_str(ITEM_VALUES_SOURCE).expect("checked-in item profile values"));
static SKILL_VALUES: LazyLock<toml::Table> =
    LazyLock::new(|| toml::from_str(SKILL_VALUES_SOURCE).expect("checked-in skill profile values"));

/// KOP-040, Q-373. Luau bindings and their server table rows.
pub const CONSTANTS: &[(&str, &str, f64)] = &[
    ("SLOT_RIGHT_HAND", "slot.right_hand", 5.0),
    ("SLOT_LEFT_HAND", "slot.left_hand", 7.0),
    ("UNARMED_REACH", "unarmed_reach", 0.0),
    ("WEIGHT_PER_STR", "weight_per_str", 50.0),
    ("MAX_U32", "max_u32", u32::MAX as f64),
    ("MAX_MONEY", "max_money", 9007199254740991.0),
    ("SALE_DIVISOR", "sale_divisor", 6.0),
    ("STORAGE_FEE", "storage_fee", 10000.0),
    ("BATTLE_DAMAGE_BONUS_KARUS", "battle.damage_bonus.1", 0.0),
    ("BATTLE_DAMAGE_BONUS_ELMORAD", "battle.damage_bonus.2", 0.0),
    ("NEUTRAL_TOWN", "neutral_town", 210.0),
    ("PRODUCTION_ATTEMPTS", "production_attempts", 32.0),
    // KOP-129: the three price switches as shared rows, encoded by `constant_value` from the profile values.
    ("SALE_RULE", "ko.sale_rule", 0.0),
    ("PREMIUM", "ko.premium", 1.0),
    ("REPAIR_RULE", "ko.repair_rule", 0.0),
    // KOP-123 (Q-2025): 1 when the engine's `repair_price` is signed. It is signed in the engine change that adds
    // `items.server_durability` (Q-2024), the only source of a durability above the maximum.
    ("SIGNED_REPAIR", SIGNED_REPAIR, 0.0),
    // KOP-180: `ko.party.server_band` (bool, default true) as 1 or 0.
    ("PARTY_SERVER_BAND", "ko.party.server_band", 1.0),
    // KOP-282: `ko.stalls.wide_style` (bool, default false) as 1 or 0 (MAP-806).
    ("STALL_WIDE_STYLE", "ko.stalls.wide_style", 0.0),
    // KOP-310: `ko.disguise.flag` (u8, default 1; Q-218).
    ("DISGUISE_FLAG", "ko.disguise.flag", 1.0),
    // KOP-283: `ko.rental.beginner` (bool, default false) as 1 or 0.
    ("RENTAL_BEGINNER", "ko.rental.beginner", 0.0),
    // KOP-129: `ko.production.unknown` 0 for `redraw` (default), 1 for `discard`; `ko.equip.server_race` (bool,
    // default false) as 1 or 0; `ko.reset_discount` as its mode 0–2 (default 0). `constant_value` encodes the
    // checked-in profile values.
    ("PRODUCTION_UNKNOWN", "ko.production.unknown", 0.0),
    ("SERVER_RACE", "ko.equip.server_race", 0.0),
    ("RESET_DISCOUNT", "ko.reset_discount", 0.0),
    (
        "VARIANT_DIVISOR",
        "variant_divisor",
        ko_formats::tables::items::VARIANT_DIVISOR as f64,
    ),
];

/// KOP-123 (Q-2025): the `ko/constants` row that makes the ko1534 repair quote signed.
pub const SIGNED_REPAIR: &str = "ko.repair_signed";

/// KOP-193: `ko/stat_reset` (role `server`): each race's five start allocations (str, sta, dex, int, cha).
pub const STAT_RESET_TABLE: &str = "ko/stat_reset";
pub const STAT_RESET_ROWS: &[(u8, [u8; 5])] = &[
    (1, [65, 65, 60, 50, 50]),
    (2, [60, 60, 70, 50, 50]),
    (3, [50, 50, 70, 70, 50]),
    (4, [50, 60, 60, 70, 50]),
    (11, [65, 65, 60, 50, 50]),
    (12, [60, 60, 70, 50, 50]),
    (13, [50, 50, 70, 70, 50]),
];

/// KOP-129: a `ko/constants` row's value. Switch rows encode the checked-in profile value: `ko.premium` `all` is 1,
/// `accounts` 2 (KOP-361) and `none` 0;
/// `ko.sale_rule` and `ko.repair_rule` are 0 for `client` and 1 for the alternative; `ko.production.unknown` is 1
/// for `discard`; `ko.equip.server_race` is 1 when true; `ko.reset_discount` is its mode; the stored default
/// otherwise.
pub fn constant_value(name: &str, default: f64) -> f64 {
    let flag = |on: bool| if on { 1.0 } else { 0.0 };
    match (name, ITEM_VALUES.get(name)) {
        ("ko.premium", Some(value)) => match value.as_str() {
            Some("all") => 1.0,
            Some("accounts") => 2.0,
            _ => 0.0,
        },
        ("ko.sale_rule" | "ko.repair_rule", Some(value)) => flag(value.as_str() != Some("client")),
        ("ko.production.unknown", Some(value)) => flag(value.as_str() == Some("discard")),
        ("ko.equip.server_race", Some(value)) => flag(value.as_bool() == Some(true)),
        ("ko.reset_discount", _) => SKILL_VALUES
            .get("ko")
            .and_then(|ko| ko.get("reset_discount"))
            .and_then(toml::Value::as_integer)
            .map_or(default, |mode| mode as f64),
        _ => default,
    }
}

const TRUNC: &str = include_str!("rule_support/conventions.luau");
const LOOKUP: &str = include_str!("rule_support/lookup.luau");
const HANDS: &str = include_str!("rule_support/hands.luau");
const ITEM_DAMAGE: &str = include_str!("rule_support/item_damage.luau");
const SERVER_ZONE: &str = include_str!("rule_support/server_zone.luau");
const STATUS_PERCENT: &str = include_str!("rule_support/status_percent.luau");
const ITEM_SYSTEM: &str = include_str!("rule_support/item_system.luau");
const ITEM_SLOTS: &str = include_str!("rule_support/item_slots.luau");
const ITEM_CHECKS: &str = include_str!("rule_support/item_checks.luau");
const ITEM_MONEY: &str = include_str!("rule_support/item_money.luau");
const RANDOM: &str = include_str!("rule_support/random.luau");

const WORLD_HANDS: &str = include_str!("rule_support/world_hands.luau");
const BASIC_DAMAGE: &str = include_str!("rule_support/basic_damage.luau");
const HIT_GRADE: &str = include_str!("rule_support/hit_grade.luau");
const FLOAT: &str = include_str!("rule_support/float.luau");
const SPELL: &str = include_str!("rule_support/skill_spell.luau");
const STRIKE: &str = include_str!("rule_support/skill_strike.luau");
const CHECKS: &str = include_str!("rule_support/skill_checks.luau");
const PARTY: &str = include_str!("rule_support/party.luau");
const STAT_RESET: &str = include_str!("rule_support/stat_reset.luau");
const WAR: &str = include_str!("rule_support/war.luau");

pub struct Rule {
    pub name: &'static str,
    pub path: &'static str,
    template: &'static str,
    prelude: &'static [&'static str],
}

macro_rules! rule {
    ($name:literal $(, $helper:ident)*) => {
        Rule {
            name: $name,
            path: concat!("profile/rules/", $name, ".luau"),
            template: include_str!(concat!("rules/", $name, ".luau")),
            prelude: &[$($helper),*],
        }
    };
}

pub const RULES: &[Rule] = &[
    rule!(
        "derive_stats",
        TRUNC,
        LOOKUP,
        HANDS,
        WORLD_HANDS,
        ITEM_DAMAGE,
        SERVER_ZONE,
        STATUS_PERCENT
    ),
    rule!("hit_chance", RANDOM, HIT_GRADE),
    rule!("attack_result"),
    rule!(
        "damage",
        TRUNC,
        LOOKUP,
        HANDS,
        STATUS_PERCENT,
        RANDOM,
        SERVER_ZONE,
        WORLD_HANDS,
        BASIC_DAMAGE
    ),
    rule!("regen", TRUNC, LOOKUP, SERVER_ZONE),
    rule!("experience", TRUNC, LOOKUP, SERVER_ZONE),
    rule!("experience_gain", TRUNC, STATUS_PERCENT),
    rule!("npc_strike_allowed", LOOKUP, SERVER_ZONE),
    rule!("level_rewards"),
    rule!("death_penalty", TRUNC, LOOKUP, SERVER_ZONE),
    rule!("respawn_redirect", LOOKUP, SERVER_ZONE),
    rule!("respawn_vitals", LOOKUP, SERVER_ZONE),
    rule!("retarget", TRUNC, RANDOM),
    rule!("npc_action", RANDOM),
    rule!("npc_heal"),
    rule!("warp_allowed", LOOKUP, SERVER_ZONE),
];

pub const ITEM_RULES: &[Rule] = &[
    rule!("can_equip", LOOKUP, HANDS, ITEM_SYSTEM, ITEM_SLOTS, ITEM_CHECKS),
    rule!("item_check_values", LOOKUP, ITEM_SYSTEM, ITEM_CHECKS),
    rule!("can_move", LOOKUP, ITEM_SYSTEM, ITEM_CHECKS),
    rule!("can_use", ITEM_SYSTEM),
    rule!("auto_equip_slot", ITEM_SLOTS),
    rule!("carry_capacity", TRUNC),
    rule!("wear_amount", TRUNC),
    rule!("buy_price", TRUNC, LOOKUP, ITEM_MONEY),
    rule!("shop_tax"),
    rule!("sell_price", TRUNC, LOOKUP, ITEM_MONEY),
    rule!("repair_price", TRUNC, LOOKUP, ITEM_MONEY),
    rule!("storage_open"),
    rule!("trade_allowed"),
    rule!("loot_owner", TRUNC),
    rule!("drop_money", TRUNC, RANDOM),
    rule!("drop_rate"),
    rule!("money_gain", TRUNC),
    rule!("party_money_share"),
    rule!("produce_item", TRUNC, LOOKUP, RANDOM),
    rule!("tooltip_extra", LOOKUP, ITEM_SYSTEM, ITEM_CHECKS),
    rule!("service_outcome", RANDOM),
    rule!("stat_point_cost"),
];

pub const SKILL_RULES: &[Rule] = &[
    rule!("skill_cost", LOOKUP),
    rule!("skill_hit", RANDOM, HIT_GRADE),
    rule!(
        "skill_damage",
        TRUNC,
        LOOKUP,
        HANDS,
        WORLD_HANDS,
        STATUS_PERCENT,
        RANDOM,
        HIT_GRADE,
        FLOAT,
        SPELL,
        SERVER_ZONE,
        BASIC_DAMAGE,
        STRIKE
    ),
    rule!("skill_heal"),
    rule!("skill_flight_speed"),
    rule!(
        "skill_over_time",
        TRUNC,
        LOOKUP,
        HANDS,
        WORLD_HANDS,
        RANDOM,
        HIT_GRADE,
        FLOAT,
        SPELL
    ),
    rule!("status_values", TRUNC),
    rule!("resurrect_vitals", TRUNC),
    rule!("resurrect_experience"),
    rule!("warp_home", TRUNC, LOOKUP, SERVER_ZONE, RANDOM),
    rule!("status_repeat"),
    rule!("skill_points_total"),
    rule!("skill_point_spend"),
    rule!("skill_reset_price", TRUNC, LOOKUP),
    rule!("skill_reset_allowed"),
    rule!("class_change_offer", LOOKUP),
    rule!("skill_timing", LOOKUP, HANDS, WORLD_HANDS),
    rule!("attack_distance", LOOKUP),
    rule!("relation"),
    rule!(
        "skill_check",
        TRUNC,
        LOOKUP,
        SERVER_ZONE,
        HANDS,
        WORLD_HANDS,
        CHECKS
    ),
    rule!("skill_client_check", TRUNC, LOOKUP, HANDS, WORLD_HANDS, CHECKS),
    rule!("skill_tooltip", LOOKUP, CHECKS),
];

/// Spec 53 §16 – §18: the quest, party, clan, mail and war rules ko1534 supplies; the others keep the engine defaults
/// (KOP-218). War 3's rules (KOP-229) are *(later)*.
pub const C6_RULES: &[Rule] = &[
    rule!("party_level_band", TRUNC, PARTY),
    rule!("party_level_ok", TRUNC, PARTY),
    rule!("party_form_clan_only", TRUNC, PARTY),
    rule!("party_allowed", TRUNC, PARTY),
    rule!("stat_reset_price", TRUNC, STAT_RESET),
    rule!("stat_reset_check", TRUNC, LOOKUP, STAT_RESET),
    rule!("stat_reset", TRUNC, LOOKUP, STAT_RESET),
    rule!("clan_tier"),
    rule!("clan_leave_refund", TRUNC),
    rule!("clan_auto_share", TRUNC),
    rule!("mail_capacity"),
    rule!("strike_allowed"),
    rule!("kill_points", TRUNC, LOOKUP, SERVER_ZONE, WAR),
    rule!("kill_money", WAR),
    rule!("npc_points", TRUNC),
    rule!("keeper_reward", TRUNC),
    rule!("war_reward", LOOKUP, SERVER_ZONE),
    rule!("map_voter"),
    rule!("ruler_command_cost"),
    // KOP-216 (NQS-071, Q-1667): the beginner helper's party manner award.
    rule!("party_level_award", TRUNC),
];

/// The familiar, stall, disguise-form, menu and mall rules (KOP-263, KOP-265, KOP-282, KOP-310). The engine's
/// other rules of these systems keep their defaults (KOP-282 `stall_board` and `stall_fee`, KOP-311 `item_gained`, KOP-315 and KOP-317).
pub const C7_RULES: &[Rule] = &[
    rule!("familiar_experience_next"),
    rule!("familiar_loot_wanted", TRUNC),
    rule!("stall_item_allowed"),
    rule!("stall_style"),
    rule!("stall_buy_allowed"),
    rule!("form_choice_allowed"),
    rule!("menu_allowed"),
    rule!("mall_open_allowed"),
];

/// KOP-347, KOP-352 and KOP-353: the event rooms' rewards (ROM-031), for an engine that registers the rule.
pub const ROOM_RULES: &[Rule] = &[rule!("room_event_reward")];

pub fn all() -> impl Iterator<Item = &'static Rule> {
    RULES
        .iter()
        .chain(ITEM_RULES)
        .chain(SKILL_RULES)
        .chain(C6_RULES)
        .chain(C7_RULES)
        .chain(ROOM_RULES)
}

impl Rule {
    pub fn registered(&self) -> bool {
        cs_profile::rules::engine_rule(self.name).is_some()
    }

    pub fn role(&self) -> Role {
        match self.name {
            "relation"
            | "skill_timing"
            | "skill_cost"
            | "skill_reset_price"
            | "buy_price"
            | "sell_price"
            | "repair_price"
            | "item_check_values"
            // KOP-120, ITM-040 (Q-1580): the client evaluates the shared `can_equip` for IWN-012's checks.
            | "can_equip"
            | "can_move"
            | "party_level_band"
            | "party_level_ok"
            | "familiar_experience_next" => Role::Both,
            "skill_client_check" | "skill_tooltip" | "auto_equip_slot" | "tooltip_extra"
            | "attack_distance" => Role::Client,
            _ => Role::Server,
        }
    }

    pub fn render(&self) -> String {
        let mut script = String::new();
        // Q-373: constants are rows of `ko/constants`, read when a rule runs. A chunk must not read tables at load:
        // `cs-pack` checks the chunks (ARCH-055) before the package's tables are compiled.
        let uses = |local: &str| {
            contains_word(self.template, local)
                || self.prelude.iter().any(|helper| contains_word(helper, local))
        };
        if CONSTANTS.iter().any(|&(local, _, _)| uses(local)) {
            script.push_str(
                "local function constant(name)\n    return tables[\"ko/constants\"]:get(name).value\nend\n",
            );
        }
        // KOP-123, KOP-125 and KOP-129: the TOML source also supplies waiting values.
        let values: &[(&str, &str)] = match self.name {
            "sell_price" => &[("PREMIUM_SALE_DIVISOR", "shop.sell_divisor")],
            "service_outcome" => &[("SERVICES_ENABLED", "ko.services.enabled")],
            _ => &[],
        };
        for (local, key) in values {
            writeln!(script, "local {local} = {} -- {key}", ITEM_VALUES[*key]).unwrap();
        }
        let mut body = String::new();
        for helper in self.prelude {
            body.push_str(helper);
            body.push('\n');
        }
        body.push_str(self.template);
        for &(local, key, _) in CONSTANTS {
            body = replace_word(&body, local, &format!("constant(\"{key}\")"));
        }
        script.push_str(&body);
        script
    }
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The byte offsets where `word` occurs as a whole Luau identifier in `text`.
fn word_matches<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    text.match_indices(word).map(|(at, _)| at).filter(move |&at| {
        let bytes = text.as_bytes();
        let end = at + word.len();
        (at == 0 || !is_word_byte(bytes[at - 1])) && (end == bytes.len() || !is_word_byte(bytes[end]))
    })
}

fn contains_word(text: &str, word: &str) -> bool {
    word_matches(text, word).next().is_some()
}

fn replace_word(text: &str, word: &str, with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for at in word_matches(text, word) {
        out.push_str(&text[last..at]);
        out.push_str(with);
        last = at + word.len();
    }
    out.push_str(&text[last..]);
    out
}

#[cfg(test)]
mod clan_tier_tests {
    use cs_script::{HostOptions, ScriptHost, Value};

    /// KOP-202 (Q-2213): `clan_tier` runs in the script host with the engine's signature. Ranking places 1 – 5 with 20
    /// members are royal (13 − place), 20 members accredited (8 − grade), 10 members training (2), and a clan already
    /// of tier 2 or above stays training (a script's `PROMOTE_KNIGHT` is not undone); otherwise plain (1).
    #[test]
    fn kop_202_q_2213_clan_tier_keeps_a_promotion() {
        let signature =
            cs_script::profile::signature(cs_profile::rules::engine_rule("clan_tier").unwrap()).unwrap();
        let mut host = ScriptHost::load(
            &[(
                "profile/rules/clan_tier.luau",
                include_str!("rules/clan_tier.luau"),
            )],
            vec![signature],
            HostOptions::default(),
        )
        .unwrap();
        let mut tier = |members: i64, ranking: i64, grade: i64, tier: i64| {
            // The engine's `clan` record (C6), every field given; only these four decide.
            let clan = Value::record([
                ("id", Value::Int(1)),
                ("nation", Value::Int(1)),
                ("name", Value::str("clan")),
                ("chief", Value::Nil),
                ("grade", Value::Int(grade)),
                ("tier", Value::Int(tier)),
                ("ranking", Value::Int(ranking)),
                ("points", Value::Int(0)),
                ("members", Value::Int(members)),
                ("member_max", Value::Int(50)),
                ("created", Value::Int(0)),
                ("wins", Value::Int(0)),
                ("losses", Value::Int(0)),
                ("alliance", Value::Int(0)),
            ]);
            let result = host.call("clan_tier", &[clan]).unwrap();
            assert_eq!(host.consecutive_failures("clan_tier"), 0);
            result
        };
        assert_eq!(tier(25, 3, 4, 1), Value::Int(10));
        assert_eq!(tier(25, 0, 3, 1), Value::Int(5));
        assert_eq!(tier(12, 0, 5, 1), Value::Int(2));
        assert_eq!(tier(3, 0, 5, 2), Value::Int(2), "a promoted clan stays training");
        assert_eq!(tier(3, 0, 5, 1), Value::Int(1));
    }
}
