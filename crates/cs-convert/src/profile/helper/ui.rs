use cs_formats::layout::{self, LayoutNode, registry};

use super::*;

pub(super) fn write(
    context: &ConversionContext<'_>,
    strings: &mut Strings,
    report: &mut Report,
    package: &mut Package,
    opening: Vec<Table>,
) -> FormatResult<()> {
    let mut helper: Table = toml::from_str(include_str!("helper.toml"))?;
    let hlp = helper
        .get_mut("hlp")
        .and_then(Value::as_table_mut)
        .ok_or("hlp missing")?;
    let map = hlp
        .get_mut("world_map")
        .and_then(Value::as_table_mut)
        .ok_or("world_map missing")?;
    map.insert("open".into(), array(opening));
    let links = [
        "karus",
        "elmorad",
        "moradon",
        "dellos",
        "luna_a",
        "luna_b",
        "luna_c",
        "karus_islant",
        "elmorad_islant",
        "cultivation_b",
        "cultivation_a",
        "luna_d",
        "minac",
    ];
    map.insert(
        "links".into(),
        array(links.into_iter().enumerate().map(|(i, name)| {
            let mut link = record([
                ("area", format!("Group_global/area{:02}", i + 1).into()),
                ("highlight", format!("Group_select/{name}").into()),
            ]);
            if i < 12 {
                link.insert("page".into(), (i as i64 + 1).into());
            }
            link
        })),
    );
    let texture = |source: &str| -> FormatResult<Option<String>> {
        Ok(crate::texture::referenced_asset_id(context, source, None)?
            .filter(|id| package.asset(id).is_some())
            .map(|id| id.to_string()))
    };
    let mut note_kinds = Vec::new();
    for (i, source) in NOTE_IMAGES.into_iter().enumerate() {
        if let Some(image) = texture(source)? {
            note_kinds.push(record([
                ("kind", (i as i64).into()),
                ("image", image.into()),
                ("size", if i == 3 { 34 } else { 32 }.into()),
                ("button", format!("btn_kind_{i}").into()),
            ]));
        } else {
            missing_texture(report, source, "MAP-713");
        }
    }
    map.insert("note_kinds".into(), array(note_kinds));
    if let Some(image) = texture(NPC_IMAGES[0])? {
        let mut mark = record([("image", image.into()), ("size", 34.into())]);
        if let Some(hover) = texture(NPC_IMAGES[1])? {
            mark.insert("hover_image".into(), hover.into());
        } else {
            missing_texture(report, NPC_IMAGES[1], "MAP-711");
        }
        map.insert("npc_mark".into(), mark.into());
    } else {
        missing_texture(report, NPC_IMAGES[0], "MAP-711");
    }
    let mut arrows = Vec::new();
    for source in ARROWS {
        if let Some(id) = texture(source)? {
            arrows.push(id);
        } else {
            missing_texture(report, source, "MAP-711");
        }
    }
    if arrows.len() == 4 {
        map.insert(
            "find_arrow".into(),
            record([
                ("frames", array([0, 1, 2, 3, 2, 1, 0].map(|i| arrows[i].clone()))),
                ("step", 0.1.into()),
                ("size", 34.into()),
            ])
            .into(),
        );
    }
    // MAP-583 (Q-2619): in 1534's numbering, renumbered for the 1.264 client.
    let client = crate::strings::client_texts(context);
    let texts = client.as_ref().map(crate::strings::ClientTexts::table);
    let categories = (0..7).map(|i| {
        ensure_text(texts, strings, report, 7800 + i);
        ensure_text(texts, strings, report, 7900 + i);
        record([
            ("text", text(7800 + i).into()),
            ("tooltip", text(7900 + i).into()),
        ])
    });
    helper.insert(
        "hud".into(),
        record([
            ("cmd", record([("categories", array(categories))]).into()),
            ("notice", record([("line_gap", 5.into())]).into()),
        ])
        .into(),
    );

    let mut boards: Table = toml::from_str(include_str!("boards.toml"))?;
    if tips_effect_declared()? {
        add_tips_effect(&mut boards);
    }
    check_sale_board(&boards, package, report)?;
    let mut sets = Vec::new();
    if let Some(end) = window(package, "end_screen")? {
        let ids = ["img_endingdispaly0", "img_endingdispaly1"];
        if ids.iter().all(|id| end.find_child(id).is_some()) {
            for sources in END_IMAGES {
                let mut set = Table::new();
                for (id, source) in ids.into_iter().zip(sources) {
                    if let Some(asset) = texture(source)? {
                        set.insert(id.into(), asset.into());
                    } else {
                        missing_texture(report, source, "MAP-875");
                    }
                }
                if set.len() == 2 {
                    sets.push(set);
                }
            }
        }
    }
    boards["blc"]["end_screen"]
        .as_table_mut()
        .ok_or("end_screen missing")?
        .insert("sets".into(), array(sets));

    let mut hud: Table = toml::from_str(include_str!("hud.toml"))?;
    if info_follow_left_declared()? {
        add_info_follow_left(&mut hud);
    }
    // MAP-156 (Q-2172): the generated buff bar's icons blink as the v1068 client's, shown and hidden in alternate
    // half periods (HUD-044), where the pinned engine takes `hud.buffs.blink_shape`.
    if package
        .asset(&crate::layout::GENERATED_BUFF_BAR.parse()?)
        .is_some()
    {
        if cs_profile::engine::profile_schema()?
            .entry("hud.buffs.blink_shape")
            .is_some()
        {
            hud["buffs"]
                .as_table_mut()
                .expect("static buffs group")
                .insert("blink_shape".into(), "square".into());
        } else {
            issue(
                report,
                crate::layout::GENERATED_BUFF_BAR,
                WarningClass::Absent,
                "MAP-156: the pinned engine has no hud.buffs.blink_shape; the buffs blink as 1534's (Q-2172)"
                    .to_owned(),
            );
        }
    }
    let marker = "misc/co_targetsymbol.shape.glb";
    if let Some(asset) = package.asset(&marker.parse()?) {
        check_marker_ring(&asset.bytes, marker, report)?;
        hud["target"]
            .as_table_mut()
            .expect("static target group")
            .insert("marker".into(), marker.into());
    }
    let mut alert_sounds = Table::new();
    for (name, path) in [
        ("death", "snd/el_rf_dead_0.wav"),
        ("attacked", "snd/chainarmor1.wav"),
    ] {
        let (_, encoded) = cs_pack_core::folder::AudioSource::resolve(&path.parse()?, false)?
            .expect("static WAV alert sound");
        let id = crate::cli::sound_table::converted_id(package, &encoded)?.unwrap_or(0);
        if id == 0 && report.full_client {
            issue(
                report,
                crate::cli::sound_table::STOCK,
                WarningClass::Absent,
                format!("MAP-216: alert sound {path} unavailable"),
            );
        }
        alert_sounds.insert(name.into(), id.into());
    }
    hud["alerts"]
        .as_table_mut()
        .expect("static alerts group")
        .insert("sounds".into(), Value::Table(alert_sounds));
    let maps = hud["windows"].as_table_mut().ok_or("windows missing")?;
    for (name, count, canonical, stock) in [
        ("help", 6, "grp_list/btn_row_", "help_list/btn_menu0"),
        ("help", 6, "grp_list/txt_row_", "help_list/text_menu0"),
        (
            "world_map",
            12,
            "grp_finder/txt_find_",
            "Group_find_list/findList",
        ),
    ] {
        let ids = maps
            .get_mut(name)
            .and_then(Value::as_table_mut)
            .and_then(|row| row.get_mut("ids"))
            .and_then(Value::as_table_mut)
            .ok_or("ID map missing")?;
        ids.extend((0..count).map(|i| (format!("{canonical}{i}"), format!("{stock}{i}").into())));
    }
    for (name, map) in maps.iter() {
        if let Some(root) = window(package, name)?
            && let Some(ids) = map.get("ids").and_then(Value::as_table)
        {
            for path in ids.values().filter_map(Value::as_str) {
                if root.find_path(path.split('/')).is_none() {
                    issue(
                        report,
                        name,
                        WarningClass::KnownDefect,
                        format!("MAP-701: control {path} unresolved"),
                    );
                }
            }
        }
    }
    hud["cmd"]
        .as_table_mut()
        .ok_or("cmd missing")?
        .insert("list".into(), array(commands(texts, strings, report)?));
    for id in (11900..=11912)
        .chain(11950..=11952)
        .chain(5001..=5032)
        .chain([1450, 1451, 12700, 12701, 12702])
    {
        ensure_text(texts, strings, report, id);
    }
    let journal: Table = toml::from_str(include_str!("journal.toml"))?;
    let effects: BTreeSet<_> = package_rows(package, "effects")?
        .iter()
        .filter_map(|row| row.get("id").and_then(Value::as_integer))
        .collect();
    if !effects.contains(&30011) {
        hud["vitals"]["layers"]
            .as_array_mut()
            .expect("static vital layers")
            .retain(|row| row.get("effect").is_none());
    }
    keep_available_bonus_effects(&mut hud["exp"]["bonus_effects"], &effects, report)?;
    keep_available_bonus_effects(&mut helper["hlp"]["money_bonus"]["effects"], &effects, report)?;
    for (path, doc) in [
        ("profile/ui/helper.toml", helper),
        ("profile/ui/boards.toml", boards),
    ] {
        emit(package, path, AssetKind::Profile, &doc)?;
    }
    // The clan conversion fills the HUD's clan groups (MAP-581 to MAP-596), so the helper's groups are merged.
    package.merge_toml(
        cs_profile::engine::hud::FILE,
        AssetKind::Profile,
        Role::Client,
        &hud,
    )?;
    // The quests conversion fills the other `nqp` groups of this file (MAP-542), so the helper's group is merged.
    package.merge_toml(
        "profile/ui/quests_party.toml",
        AssetKind::Profile,
        Role::Client,
        &journal,
    )?;
    Ok(())
}

fn keep_available_bonus_effects(
    value: &mut Value,
    effects: &BTreeSet<i64>,
    report: &mut Report,
) -> FormatResult<()> {
    let rows = value.as_array_mut().ok_or("bonus effect rows missing")?;
    rows.retain(|row| {
        let id = row
            .get("effect")
            .and_then(Value::as_integer)
            .expect("static bonus effect ID");
        if effects.contains(&id) {
            return true;
        }
        let mapping = if id < 30900 { "MAP-226" } else { "MAP-718" };
        issue(
            report,
            "data/fx.tbl",
            WarningClass::Absent,
            format!("{mapping}: bonus effect {id} unavailable"),
        );
        false
    });
    Ok(())
}

pub(super) fn write_messages(texts: Option<&TextTable>, strings: &mut Strings, report: &mut Report) {
    for (key, id, arg) in [
        ("hud.money.bonus", 6093, Some("times")),
        ("help.list_heading", 10430, None),
        ("ko.mall.confirm_open", 10507, None),
        ("map.send_unavailable", 11373, None),
        ("town.refused", 1916, None),
        ("town.low_hp", 1903, None),
        ("town.result.zone", 1916, None),
        ("town.result.hp", 1903, None),
    ] {
        let value = if let Some(row) = texts.and_then(|table| table.rows.iter().find(|row| row.id == id)) {
            let names = arg.map(|name| [name]);
            crate::strings::rewrite_placeholders(&row.text, names.as_ref().map(|names| names.as_slice())).0
        } else {
            ensure_text(texts, strings, report, id);
            String::new()
        };
        strings.insert(key.into(), value);
    }
}

/// MAP-212: the HUD-199 strings read from text rows, with HUD-199's placeholder names in order (MAP-221).
const HUD_TEXTS: [(&str, u32, &[&str]); 35] = [
    ("hud.vitals.hp_lost_from", 4557, &["name", "amount"]),
    ("hud.vitals.hp_lost", 3009, &["amount"]),
    ("hud.vitals.hp_gained", 3010, &["amount"]),
    ("hud.vitals.mp_used", 3012, &["amount"]),
    ("hud.vitals.mp_gained", 3011, &["amount"]),
    ("hud.vitals.sp_used", 3014, &["amount"]),
    ("hud.vitals.sp_gained", 3013, &["amount"]),
    ("hud.exp.gained", 3007, &["amount"]),
    ("hud.exp.lost", 3008, &["amount"]),
    ("hud.exp.bonus", 6094, &["times"]),
    ("hud.mail.tooltip", 10803, &[]),
    ("hud.buffs.minutes", 4556, &["name", "minutes"]),
    ("hud.buffs.seconds", 4590, &["name", "seconds"]),
    ("hud.buffs.no_continuance", 7623, &[]),
    ("hud.buffs.has_continuance", 7625, &[]),
    ("hud.buffs.extended", 7624, &["name"]),
    ("hud.target.none", 7680, &[]),
    ("hud.target.damaged", 3016, &["name", "amount"]),
    ("hud.target.healed", 3017, &["name", "amount"]),
    ("hud.plate.report", 11528, &[]),
    ("hud.combat.missed", 3015, &["name"]),
    ("hud.combat.logout_cancelled", 7633, &[]),
    ("hud.combat.cast_failed", 4002, &[]),
    ("hud.chat.hidden", 7692, &[]),
    ("hud.chat.whisper_tooltip", 3031, &[]),
    ("hud.chat.whisper_blocked", 7636, &["name"]),
    ("hud.chat.no_such_player", 1101, &["name"]),
    ("hud.cmd.location", 7693, &["x", "z"]),
    ("hud.death.killed_by", 3029, &["name", "id"]),
    ("hud.death.respawn_prompt", 3701, &[]),
    ("hud.death.res_town", 7653, &[]),
    ("hud.death.res_item", 7652, &["item"]),
    ("hud.death.res_refused", 7697, &[]),
    ("hud.notice.tip_heading", 5034, &[]),
    // MAP-225: `{title}` followed by text 2205; the row itself takes no placeholders.
    ("hud.plate.npc_title", 2205, &[]),
];

/// KOP-081: the HUD-199 strings with no stock text row, reproducing what the stock client formats itself.
const HUD_FORMATS: [(&str, &str); 6] = [
    ("hud.vitals.value", "{cur}/{max}"),
    ("hud.exp.value", "{percent:float:2}%"),
    ("hud.coords.text", "{x}, {z}"),
    ("hud.chat.line", "{name} : {text}"),
    ("hud.plate.gm_level", " ({level})"),
    ("hud.plate.gm_npc", "ID({id}) : TYPE({type})"),
];

/// KOP-081 and MAP-212: every HUD-199 string the profile defines, in the `en` catalog (`strings/en/hud`).
/// MAP-211: the converted target marker's second part (child index 1) is the four-vertex ground ring of HUD-060;
/// any other vertex count, or no such part, is reported.
/// HUD-108 (Q-2018): the information box's controls whose left edge also follows the size handle's, as the stock
/// information box's layout step moves them; its rows then start at the handle's left. The chat window's do not.
const INFO_FOLLOW_LEFT: [&str; 5] = [
    "img_background",
    "img_sizeline",
    "base_msgwnd",
    "base_area",
    "text_message",
];

/// HUD-108 (Q-2018): sets `left` on the [`INFO_FOLLOW_LEFT`] rules of `hud.info.follow`.
fn add_info_follow_left(hud: &mut Table) {
    let rules = hud["info"]["follow"]
        .as_array_mut()
        .expect("static information box follow rules");
    for rule in rules.iter_mut().filter_map(Value::as_table_mut) {
        if rule
            .get("control")
            .and_then(Value::as_str)
            .is_some_and(|control| INFO_FOLLOW_LEFT.contains(&control))
        {
            rule.insert("left".into(), true.into());
        }
    }
}

/// Q-2018: whether the pinned engine's follow rules take `left` (a rule carrying it reads under `hud.info.follow`).
fn info_follow_left_declared() -> FormatResult<bool> {
    let schema = cs_profile::engine::profile_schema()?;
    let entry = schema
        .entry("hud.info.follow")
        .ok_or("hud.info.follow is not declared")?;
    let probe: Value = toml::from_str::<Table>(
        "rules = [{ control = \"a\", to = \"b\", edge = \"top\", left = true }]",
    )?["rules"]
        .clone();
    Ok(entry.ty.from_toml(&probe).is_ok())
}

/// BLC-033 (Q-2020): the stock client makes the tip fonts bold for the title and plain for the lines, without its
/// shadow flag, so the stock tips draw with no text effect.
const TIPS_EFFECT: (&str, &str) = ("blc.tips.effect", "none");

fn tips_effect_declared() -> FormatResult<bool> {
    Ok(cs_profile::engine::profile_schema()?
        .entry(TIPS_EFFECT.0)
        .is_some())
}

fn add_tips_effect(boards: &mut Table) {
    boards["blc"]["tips"]
        .as_table_mut()
        .expect("blc.tips table")
        .insert("effect".into(), TIPS_EFFECT.1.into());
}

/// Q-2018 and Q-2020: the held `left` of the information box's follow rules and the tips' effect, while the pinned
/// engine does not take them.
pub(crate) fn waiting() -> FormatResult<BTreeMap<String, Value>> {
    let mut waiting = BTreeMap::new();
    if !info_follow_left_declared()? {
        waiting.insert(
            "hud.info.follow.left".to_owned(),
            Value::String(INFO_FOLLOW_LEFT.join(", ")),
        );
    }
    if !tips_effect_declared()? {
        waiting.insert(TIPS_EFFECT.0.to_owned(), TIPS_EFFECT.1.into());
    }
    Ok(waiting)
}

fn check_marker_ring(shape: &[u8], file: &str, report: &mut Report) -> FormatResult<()> {
    let shape = cs_formats::shape::ShapeAsset::from_slice(shape)?;
    let ring = shape.parts().get(1).map(|part| {
        shape.mesh_asset().meshes()[part.mesh]
            .primitives
            .iter()
            .map(|primitive| primitive.positions.len())
            .sum::<usize>()
    });
    let reason = match ring {
        Some(4) => return Ok(()),
        Some(count) => format!(
            "MAP-211: the target marker's part 1 has {count} vertices, not the four of the ground ring (HUD-060)"
        ),
        None => "MAP-211: the target marker has no part 1 for the ground ring (HUD-060)".into(),
    };
    issue(report, file, WarningClass::KnownDefect, reason);
    Ok(())
}

/// A text row that is absent is written empty and reported (MAP-499A); one whose placeholder count differs from
/// HUD-199's list is reported and written without the extra placeholders (MAP-221).
pub(super) fn write_hud_strings(texts: Option<&TextTable>, strings: &mut Strings, report: &mut Report) {
    for (key, id, names) in HUD_TEXTS {
        let Some(row) = texts.and_then(|table| table.rows.iter().find(|row| row.id == id)) else {
            // MAP-156 (Q-2172): without 1534's buff tooltip texts, a buff's tooltip is its skill's name alone.
            if matches!(key, "hud.buffs.minutes" | "hud.buffs.seconds") {
                strings.insert(key.into(), "{name}".into());
                issue(
                    report,
                    "data/texts_us.tbl",
                    WarningClass::Absent,
                    format!(
                        "MAP-156: text {id} for {key} is absent; the tooltip is the skill's name (Q-2172)"
                    ),
                );
                continue;
            }
            strings.insert(key.into(), String::new());
            issue(
                report,
                "data/texts_us.tbl",
                WarningClass::Absent,
                format!("MAP-499A: text {id} for {key} is absent"),
            );
            continue;
        };
        let text = crate::strings::rewrite_markup(&row.text);
        let (mut value, count) = crate::strings::rewrite_placeholders(&text, Some(names));
        // HUD-199: the failed whisper's partner is optional in these two templates.
        let optional = matches!(key, "hud.chat.whisper_blocked" | "hud.chat.no_such_player");
        if count > names.len() || (count < names.len() && !(optional && count == 0)) {
            issue(
                report,
                "data/texts_us.tbl",
                WarningClass::KnownDefect,
                format!(
                    "MAP-221: text {id} for {key} has {count} placeholders, HUD-199 lists {}",
                    names.len()
                ),
            );
        }
        if key == "hud.plate.npc_title" {
            value = format!("{{title}}{value}");
        }
        strings.insert(key.into(), value);
    }
    for (key, text) in HUD_FORMATS {
        strings.insert(key.into(), text.into());
    }
}

pub(super) fn has_windows(package: &Package) -> FormatResult<bool> {
    let Some(asset) = package.asset(&registry::ASSET_ID.parse()?) else {
        return Ok(false);
    };
    let windows = registry::read(&asset.bytes)?;
    Ok([
        "help",
        "helper",
        "world_map",
        "end_screen",
        "sale_board",
        "sale_board_select",
        "sale_board_edit",
        "sale_board_memo",
    ]
    .iter()
    .any(|name| windows.get(*name).is_some_and(|row| row.layout.is_some())))
}

fn check_sale_board(boards: &Table, package: &Package, report: &mut Report) -> FormatResult<()> {
    let Some(registry) = package.asset(&registry::ASSET_ID.parse()?) else {
        return Ok(());
    };
    let registry = registry::read(&registry.bytes)?;
    for (name, window) in boards["blc"]["windows"].as_table().expect("board windows") {
        let Some(layout) = registry.get(name).and_then(|row| row.layout.as_ref()) else {
            continue;
        };
        let layouts: BTreeSet<_> = [1, 2]
            .into_iter()
            .filter_map(|nation| layout.for_nation(nation))
            .collect();
        let mut controls: Vec<_> = window["ids"]
            .as_table()
            .expect("board control mappings")
            .values()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let unchanged = match name.as_str() {
            "sale_board" => {
                controls.extend((0..69).map(|cell| format!("text_{cell:02}")));
                "string_page btn_whisper btn_refresh btn_page_up btn_page_down btn_exit"
            }
            "sale_board_select" => "btn_buy btn_sell",
            "sale_board_edit" => "edit_price edit_memo btn_ok btn_cancel",
            "sale_board_memo" => "btn_close",
            _ => "",
        };
        controls.extend(unchanged.split_ascii_whitespace().map(str::to_owned));
        for path in layouts {
            if let Some(asset) = package.asset(&path.parse()?) {
                let root = layout::read(&asset.bytes)?.root;
                for control in &controls {
                    if root.find_child(control).is_none() {
                        issue(
                            report,
                            path,
                            WarningClass::KnownDefect,
                            format!("MAP-870: control {control} unresolved"),
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

fn window(package: &Package, name: &str) -> FormatResult<Option<LayoutNode>> {
    let Some(asset) = package.asset(&registry::ASSET_ID.parse()?) else {
        return Ok(None);
    };
    let registry = registry::read(&asset.bytes)?;
    let Some(reference) = registry
        .get(name)
        .and_then(|w| w.layout.as_ref())
        .and_then(|layout| layout.for_nation(1).or_else(|| layout.for_nation(2)))
    else {
        return Ok(None);
    };
    package
        .asset(&reference.parse()?)
        .map(|asset| Ok(layout::read(&asset.bytes)?.root))
        .transpose()
}

fn missing_texture(report: &mut Report, source: &str, mapping: &str) {
    issue(
        report,
        source,
        WarningClass::Absent,
        format!("{mapping}: texture unavailable"),
    );
}

fn text(id: u32) -> String {
    format!("ko.text.{id}")
}

fn commands(
    texts: Option<&TextTable>,
    strings: &mut Strings,
    report: &mut Report,
) -> FormatResult<Vec<Table>> {
    let mut rows = Vec::new();
    let private = [
        // KOP-084 (Q-1395): the stock PM command takes the partner's name from its second word.
        ("whisper_name", ""),
        ("server", "town"),
        ("exit", ""),
        ("emote", "1"),
        ("emote", "2"),
        ("emote", "3"),
        ("emote", "11"),
        ("emote", "12"),
        ("emote", "13"),
        ("none", ""),
        ("server", "recommend"),
        ("wkc.duel", ""),
        ("posture", ""),
        ("gait", ""),
        ("location", ""),
        ("social", "friend_add"),
        ("social", "room_create"),
    ];
    let trade = ["trade", "trade_block", "trade_allow", "stall"].map(|arg| ("server", arg));
    let party = [
        "party_invite",
        "party_leave",
        "board",
        "party_block",
        "party_allow",
    ]
    .map(|arg| ("server", arg));
    let clan = [
        ("social", "clan_invite"),
        ("social", "clan_leave"),
        ("social", "clan_remove"),
        ("server", "command"),
        ("social", "clan_war"),
        ("social", "clan_surrender"),
        ("social", "clan_appoint"),
        ("social", "clan_chat"),
        ("social", "clan_battle"),
        ("social", "clan_notice"),
        ("print", "ko.text.1916"),
    ];
    let knights = [
        ("social", "alliance_invite"),
        ("social", "alliance_remove"),
        ("social", "alliance_leave"),
        ("wkc.report", ""),
    ];
    let guard = [
        "stance:hide",
        "stance:guard",
        "stance:hold",
        "stance:watch",
        "stance:formation",
        "stance:rest",
        "dismiss",
    ]
    .map(|arg| ("companion", arg));
    let king = [("wkc.ruler", ""); 7]
        .into_iter()
        .chain([("wkc.report", "")])
        .collect::<Vec<_>>();
    for (category, (first, actions)) in [
        (8000, private.as_slice()),
        (8200, &trade),
        (8400, &party),
        (8600, &clan),
        (8800, &knights),
        (9200, &guard),
        (9400, &king),
    ]
    .into_iter()
    .enumerate()
    {
        for (i, &(action, arg)) in actions.iter().enumerate() {
            let id = first + i as u32;
            let prompt = match id {
                8000 | 8016 | 8602 | 8603 | 8606 | 8607 | 8609 => "always",
                8803 | 9407 => "unless_player_target",
                _ => "never",
            };
            let mut row = record([
                ("word", text(id).into()),
                ("action", action.into()),
                ("category", (category as i64).into()),
                ("prompt", prompt.into()),
                ("listed", (id != 8009).into()),
            ]);
            if action == "emote" {
                row.insert("arg".into(), arg.parse::<i64>()?.into());
                row.insert("standing_only".into(), true.into());
            } else if !arg.is_empty() {
                row.insert("arg".into(), arg.into());
            }
            if !matches!(id + 100, 8116 | 8709 | 8710) {
                let tooltip = id + 100;
                row.insert("tooltip".into(), text(tooltip).into());
                if let Some(source) = texts.and_then(|table| table.rows.iter().find(|row| row.id == tooltip))
                {
                    let styled = crate::strings::rewrite_markup(&source.text);
                    let translated = crate::strings::rewrite_placeholders(&styled, Some(&["word"])).0;
                    strings.insert(text(tooltip), translated);
                } else {
                    ensure_text(texts, strings, report, tooltip);
                }
            }
            ensure_text(texts, strings, report, id);
            rows.push(row);
        }
    }
    if texts.is_some_and(|table| table.rows.iter().any(|row| row.id == 8903)) {
        issue(
            report,
            "data/texts_us.tbl",
            WarningClass::KnownDefect,
            "MAP-706: literal stock tooltip 8903 preserved",
        );
    }
    let controls: Table = toml::from_str(include_str!("../controls/commands.toml"))?;
    let templates = controls
        .get("gm_templates")
        .and_then(Value::as_array)
        .ok_or("GM templates missing")?;
    for word in (9000..=9021).map(text).chain(["ko.cmd.goto".into()]) {
        let template = templates
            .iter()
            .filter_map(Value::as_table)
            .find(|row| row.get("word").and_then(Value::as_str) == Some(&word));
        let mut row = template
            .cloned()
            .unwrap_or_else(|| record([("word", word.into())]));
        row.insert(
            "action".into(),
            if template.is_some() { "gm_template" } else { "gm" }.into(),
        );
        row.insert("listed".into(), false.into());
        row.entry("gm_level").or_insert(2.into());
        rows.push(row);
    }
    rows.extend(
        controls
            .get("list")
            .and_then(Value::as_array)
            .ok_or("extra commands missing")?
            .iter()
            .filter_map(Value::as_table)
            .cloned(),
    );
    for id in 9000..=9021 {
        ensure_text(texts, strings, report, id);
    }
    // KOP-238 (Q-2526, Q-2527): the report list's typed word, the stock program's own; without it, no row.
    if let Some(word) = report.options.program_texts.text(REPORT_LIST_WORD) {
        strings.insert(REPORT_LIST_WORD.into(), word.to_owned());
        rows.push(record([
            ("word", REPORT_LIST_WORD.into()),
            ("action", "wkc.report_list".into()),
            ("listed", false.into()),
        ]));
    } else {
        issue(
            report,
            "profile/hud.toml",
            WarningClass::Absent,
            "KOP-238: the program gives no report list word, so no command opens the list; a key can (Q-2527)",
        );
    }
    Ok(rows)
}

/// KOP-238: the string id of the report list's typed word, found in the user's program (`program_text`).
const REPORT_LIST_WORD: &str = "ko.cmd.report_list";

#[cfg(test)]
mod tests {
    use super::*;

    /// HUD-044 (Q-2172): the pinned engine takes `hud.buffs.blink_shape`, so the generated buff bar's icons blink
    /// square, as the older clients draw them.
    #[test]
    fn hud_044_q_2172_the_pinned_engine_takes_the_square_blink() {
        assert!(
            cs_profile::engine::profile_schema()
                .unwrap()
                .entry("hud.buffs.blink_shape")
                .is_some()
        );
    }

    /// KOP-238 (Q-2526, Q-2527): the report list's row carries the program's own word, and is left out, with a
    /// warning, where the program gives none.
    #[test]
    fn kop_238_the_report_list_word_from_the_program() {
        use crate::program_text::{Source, scan_files, test_entry};
        let table = [test_entry(
            REPORT_LIST_WORD,
            Source::Client,
            "Synthetic word",
            &[],
        )];
        let found = scan_files(
            &table,
            vec![(Source::Client, "KnightOnLine.exe", b"\0Synthetic word\0".to_vec())],
        );
        let mut strings = Strings::new();
        let mut report = super::super::tests::report();
        report.options.program_texts = std::sync::Arc::new(found);
        let rows = commands(None, &mut strings, &mut report).unwrap();
        let row = rows
            .iter()
            .find(|row| row.get("action").and_then(Value::as_str) == Some("wkc.report_list"))
            .unwrap();
        assert_eq!(row["word"].as_str(), Some(REPORT_LIST_WORD));
        assert_eq!(row["listed"].as_bool(), Some(false));
        assert!(row.get("gm_level").is_none() && row.get("key").is_none());
        assert_eq!(strings[REPORT_LIST_WORD], "Synthetic word");
        assert!(
            !report
                .warnings
                .iter()
                .any(|warning| warning.reason.starts_with("KOP-238"))
        );

        let mut strings = Strings::new();
        let mut report = super::super::tests::report();
        let rows = commands(None, &mut strings, &mut report).unwrap();
        assert!(
            !rows
                .iter()
                .any(|row| row.get("action").and_then(Value::as_str) == Some("wkc.report_list"))
        );
        assert!(!strings.contains_key(REPORT_LIST_WORD));
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.reason.starts_with("KOP-238"))
        );
    }

    #[test]
    fn map_753_guard_words_keep_command_order_and_stock_text_ids() {
        let actions = [
            "stance:hide",
            "stance:guard",
            "stance:hold",
            "stance:watch",
            "stance:formation",
            "stance:rest",
            "dismiss",
        ];
        let mut strings = Strings::new();
        let mut report = super::super::tests::report();
        let rows = commands(None, &mut strings, &mut report).unwrap();
        let guard: Vec<_> = rows
            .iter()
            .filter(|row| row.get("category").and_then(Value::as_integer) == Some(5))
            .collect();
        assert_eq!(guard.len(), actions.len());
        for (index, (row, arg)) in guard.into_iter().zip(actions).enumerate() {
            assert_eq!(row["action"].as_str(), Some("companion"));
            assert_eq!(row["arg"].as_str(), Some(arg));
            assert_eq!(row["word"], text(9200 + index as u32).into());
            assert_eq!(row["tooltip"], text(9300 + index as u32).into());
        }
    }

    /// MAP-211: synthetic `.n3shape` and `.n3pmesh` bytes go through the stock readers and the shape writer; the
    /// check passes a four-vertex part 1 and reports a three-vertex one and a marker without a second part.
    #[test]
    fn map_211_target_marker_ring_has_four_vertices() {
        use ko_formats::{meshes::n3pmesh::ProgressiveMesh, n3shape::Shape};

        fn string(bytes: &mut Vec<u8>, value: &str) {
            bytes.extend((value.len() as i32).to_le_bytes());
            bytes.extend(value.as_bytes());
        }
        fn floats(bytes: &mut Vec<u8>, values: impl IntoIterator<Item = f32>) {
            bytes.extend(values.into_iter().flat_map(f32::to_le_bytes));
        }
        // A fan of `vertices` corners (51a): no collapse records, full detail only.
        let mesh = |vertices: u16| {
            let mut bytes = Vec::new();
            string(&mut bytes, "ring");
            let indices: Vec<u16> = (1..vertices - 1).flat_map(|i| [0, i, i + 1]).collect();
            let (v, i) = (i32::from(vertices), indices.len() as i32);
            bytes.extend([0, 0, v, i, v, i].into_iter().flat_map(i32::to_le_bytes));
            for corner in 0..vertices {
                floats(&mut bytes, [f32::from(corner % 2), 0.0, f32::from(corner / 2)]);
                floats(&mut bytes, [0.0, 1.0, 0.0, 0.0, 0.0]);
            }
            bytes.extend(indices.into_iter().flat_map(u16::to_le_bytes));
            bytes.extend(0_i32.to_le_bytes());
            ProgressiveMesh::from_slice(&bytes).unwrap()
        };
        // A shape (51a) without tracks or collision whose parts name their vertex counts.
        let marker = |parts: &[u16]| {
            let mut bytes = Vec::new();
            string(&mut bytes, "marker");
            floats(&mut bytes, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
            bytes.extend([0_i32; 3].into_iter().flat_map(i32::to_le_bytes));
            string(&mut bytes, "");
            string(&mut bytes, "");
            bytes.extend((parts.len() as i32).to_le_bytes());
            for vertices in parts {
                floats(&mut bytes, [0.0; 3]);
                string(&mut bytes, &format!("misc\\{vertices}.n3pmesh"));
                floats(&mut bytes, [1.0; 17]);
                bytes.extend([4_u32, 0, 2, 0, 5, 6].into_iter().flat_map(u32::to_le_bytes));
                bytes.extend(0_i32.to_le_bytes());
                floats(&mut bytes, [10.0]);
            }
            bytes.extend(17_i32.to_le_bytes());
            let shape = Shape::from_slice(&bytes).unwrap();
            let glb = crate::shape::write_shape(&shape, None, None, |builder, part| {
                let vertices = part
                    .mesh
                    .trim_start_matches("misc\\")
                    .trim_end_matches(".n3pmesh");
                let material = cs_formats::mesh::Material::default();
                crate::mesh::append_progressive(builder, &mesh(vertices.parse()?), &material).map(Some)
            })
            .unwrap();
            let mut report = super::super::tests::report();
            check_marker_ring(&glb, "misc/co_targetsymbol.shape.glb", &mut report).unwrap();
            report
                .warnings
                .into_iter()
                .map(|warning| (warning.file, warning.reason))
                .collect::<Vec<_>>()
        };
        let reported = |reason: &str| vec![("misc/co_targetsymbol.shape.glb".to_owned(), reason.to_owned())];
        assert_eq!(marker(&[3, 4]), []);
        assert_eq!(
            marker(&[4, 3]),
            reported(
                "MAP-211: the target marker's part 1 has 3 vertices, not the four of the ground ring (HUD-060)"
            )
        );
        assert_eq!(
            marker(&[4]),
            reported("MAP-211: the target marker has no part 1 for the ground ring (HUD-060)")
        );
    }

    #[test]
    fn kop_081_map_212_hud_strings() {
        let texts = TextTable {
            rows: vec![
                ko_formats::tables::texts::TextRow {
                    id: 4557,
                    text: "%s hit you for %d {x}".into(),
                },
                ko_formats::tables::texts::TextRow {
                    id: 3009,
                    text: "lost %d of %d".into(),
                },
                ko_formats::tables::texts::TextRow {
                    id: 1101,
                    text: "nobody".into(),
                },
                ko_formats::tables::texts::TextRow {
                    id: 2205,
                    text: " row".into(),
                },
            ],
            duplicate_rows: 0,
            trailing_bytes: 0,
        };
        let mut report = super::super::tests::report();
        let mut strings = Strings::new();
        write_hud_strings(Some(&texts), &mut strings, &mut report);
        assert_eq!(
            strings["hud.vitals.hp_lost_from"],
            "{name} hit you for {amount} {{x}}"
        );
        // MAP-221: the surplus placeholder is dropped and reported.
        assert_eq!(strings["hud.vitals.hp_lost"], "lost {amount} of ");
        assert!(report.warnings.iter().any(|w| w.reason.contains("text 3009")));
        // HUD-199: the partner name is optional in this template.
        assert_eq!(strings["hud.chat.no_such_player"], "nobody");
        assert!(!report.warnings.iter().any(|w| w.reason.contains("text 1101")));
        assert_eq!(strings["hud.plate.npc_title"], "{title} row");
        // MAP-499A: an absent row is written empty and reported.
        assert_eq!(strings["hud.death.killed_by"], "");
        assert!(report.warnings.iter().any(|w| w.reason.contains("text 3029")));
        // MAP-156 (Q-2172): without 1534's buff tooltip texts, the tooltip is the skill's name, reported.
        for (key, id) in [("hud.buffs.minutes", 4556), ("hud.buffs.seconds", 4590)] {
            assert_eq!(strings[key], "{name}");
            assert!(
                report.warnings.iter().any(
                    |w| w.reason.contains(&format!("text {id} for {key}")) && w.reason.contains("Q-2172")
                )
            );
        }
        for (key, text) in [
            ("hud.vitals.value", "{cur}/{max}"),
            ("hud.exp.value", "{percent:float:2}%"),
            ("hud.coords.text", "{x}, {z}"),
            ("hud.chat.line", "{name} : {text}"),
            ("hud.plate.gm_level", " ({level})"),
            ("hud.plate.gm_npc", "ID({id}) : TYPE({type})"),
        ] {
            assert_eq!(strings[key], text);
        }
        assert_eq!(strings.keys().filter(|key| key.starts_with("hud.")).count(), 41);
    }

    /// HUD-108 (Q-2018): the five information box rules get `left`; the other information box rules and every chat
    /// rule do not. Held, the report lists them instead.
    #[test]
    fn q_2018_information_box_follow_left() {
        let mut hud: Table = toml::from_str(include_str!("hud.toml")).unwrap();
        let chat = hud["chat"]["follow"].clone();
        add_info_follow_left(&mut hud);
        assert_eq!(hud["chat"]["follow"], chat);
        let left: Vec<&str> = hud["info"]["follow"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|rule| rule.get("left").and_then(Value::as_bool) == Some(true))
            .map(|rule| rule["control"].as_str().unwrap())
            .collect();
        assert_eq!(left, INFO_FOLLOW_LEFT);
        let declared = info_follow_left_declared().unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        assert_eq!(
            schema
                .entry("hud.info.follow")
                .unwrap()
                .ty
                .from_toml(&hud["info"]["follow"])
                .is_ok(),
            declared
        );
        assert_eq!(waiting().unwrap().contains_key("hud.info.follow.left"), !declared);
    }

    // Q-2020 (BLC-033): the ko1534 tips draw with no text effect. The written boards carry `effect = "none"` in
    // `blc.tips` once the pinned engine declares the key, and the report holds it until then.
    #[test]
    fn q_2020_tips_effect_is_none() {
        let mut boards: Table = toml::from_str(include_str!("boards.toml")).unwrap();
        let before = boards.clone();
        add_tips_effect(&mut boards);
        assert_eq!(boards["blc"]["tips"]["effect"].as_str(), Some("none"));
        let mut tips = boards["blc"]["tips"].as_table().unwrap().clone();
        tips.remove("effect");
        assert_eq!(Value::Table(tips), before["blc"]["tips"]);
        let (_, profile) = super::super::tests::written_hud_profile();
        let declared = tips_effect_declared().unwrap();
        assert_eq!(waiting().unwrap().contains_key("blc.tips.effect"), !declared);
        if declared {
            let effect = crate::profile::toml_value(profile.get("blc.tips.effect").unwrap());
            assert_eq!(effect.as_str(), Some("none"));
        }
    }

    #[test]
    fn map_706_kop_243_command_prompts_and_tooltips() {
        let mut report = super::super::tests::report();
        let mut strings = Strings::new();
        let rows = commands(None, &mut strings, &mut report).unwrap();
        let row = |id| {
            rows.iter()
                .find(|row| row["word"].as_str() == Some(&text(id)))
                .unwrap()
        };
        for (id, action, arg) in [
            (8001, "server", "town"),
            (8010, "server", "recommend"),
            (8602, "social", "clan_remove"),
            // MAP-587: the clan and knights words.
            (8606, "social", "clan_appoint"),
            (8610, "print", "ko.text.1916"),
            (8800, "social", "alliance_invite"),
        ] {
            assert_eq!(row(id)["action"].as_str(), Some(action));
            assert_eq!(row(id)["arg"].as_str(), Some(arg));
        }
        for (category, word) in [8000, 8200, 8400, 8600, 8800, 9200, 9400].into_iter().enumerate() {
            assert_eq!(row(word)["category"].as_integer(), Some(category as i64));
        }
        assert_eq!(row(8009)["listed"].as_bool(), Some(false));
        assert_eq!(row(8016)["prompt"].as_str(), Some("always"));
        assert!(!row(8016).contains_key("tooltip"));
        assert!(!strings.contains_key("ko.text.8116"));
        assert_eq!(row(8803)["prompt"].as_str(), Some("unless_player_target"));
        for id in 9400..=9406 {
            assert_eq!(row(id)["action"].as_str(), Some("wkc.ruler"));
            assert!(!row(id).contains_key("arg"));
            assert_eq!(strings[&text(id)], "");
            assert!(
                report
                    .warnings
                    .iter()
                    .any(|warning| warning.reason == crate::profile::front::NO_TEXT_TABLE)
            );
        }
        assert_eq!(row(9407)["action"], row(8803)["action"]);
        assert!(!row(9000)["listed"].as_bool().unwrap());
        assert_eq!(strings["ko.text.8001"], "");
    }

    #[test]
    fn map_790_stall_chat_is_receive_only() {
        let hud: Table = toml::from_str(include_str!("hud.toml")).unwrap();
        let channels = hud["chat"]["channels"].as_array().unwrap();
        let stall = channels
            .iter()
            .find(|row| row["name"].as_str() == Some("stall"))
            .unwrap();
        assert_eq!(stall["receive"], array(["stall"]));
        assert!(stall.get("send").is_none());
        assert_eq!(stall["colour"].as_integer(), Some(0xffc6c6fb));
        assert_eq!(stall["repeat_block"].as_bool(), Some(false));
    }

    #[test]
    fn map_701_to_707_map_710_to_718_map_875_map_877_kop_333_to_335_profile_values() {
        let hud: Table = toml::from_str(include_str!("hud.toml")).unwrap();
        let helper: Table = toml::from_str(include_str!("helper.toml")).unwrap();
        let journal: Table = toml::from_str(include_str!("journal.toml")).unwrap();
        let boards: Table = toml::from_str(include_str!("boards.toml")).unwrap();
        assert_eq!(
            hud["windows"]["command_list"]["ids"]["btn_close"].as_str(),
            Some("btn_cancel")
        );
        assert_eq!(hud["taskbar"]["buttons"][7]["delay"].as_float(), Some(1.0));
        assert_eq!(
            hud["taskbar"]["buttons"][12]["show_when"],
            array(["helper_ready", "nation:1"])
        );
        assert_eq!(hud["notice"]["tips"].as_array().unwrap().len(), 32);
        assert_eq!(
            helper["hlp"]["subbar"]["buttons"][0]["action"].as_str(),
            Some("window_keep")
        );
        // KOP-242 and MAP-704: the head collapses by the height of `img_powerup_back`.
        let collapse = &helper["hlp"]["subbar"]["collapse"];
        assert_eq!(collapse["hide"], array(["img_powerup_back"]));
        assert_eq!(collapse["shift"], array(["base_head"]));
        assert_eq!(collapse["measure"].as_str(), Some("img_powerup_back"));
        assert_eq!(helper["hlp"]["help"]["page_step"].as_integer(), Some(5));
        assert_eq!(helper["hlp"]["world_map"]["max_notes"].as_integer(), Some(256));
        assert_eq!(helper["hlp"]["town"]["min_hp_percent"].as_integer(), Some(50));
        assert_eq!(helper["hlp"]["events"]["zones"][0]["clear"].as_bool(), Some(true));
        assert_eq!(
            helper["hlp"]["money_bonus"]["effects"][5]["effect"].as_integer(),
            Some(30905)
        );
        assert_eq!(
            journal["nqp"]["helper"]["reopen"]["escape"].as_str(),
            Some("first_keep_talk")
        );
        assert_eq!(
            journal["nqp"]["helper"]["page_view"][1]["min_pitch"].as_integer(),
            Some(23)
        );
        assert_eq!(boards["blc"]["end_screen"]["hold"].as_float(), Some(1.0));
        // TST-044 (Q-1361): MAP-877's level tips name the `banner` role, with sizes in points.
        assert_eq!(boards["blc"]["tips"]["role"].as_str(), Some("banner"));
        assert_eq!(boards["blc"]["tips"]["title_size"].as_float(), Some(28.0));
        assert_eq!(boards["blc"]["tips"]["line_size"].as_float(), Some(18.0));
        assert!(boards["blc"]["tips"].get("font").is_none());
        assert_eq!(boards["blc"]["story"]["caption_fade"].as_float(), Some(0.8));
    }

    // MAP-707, MAP-710, MAP-711 and MAP-718: the helper writer on a client without the mark and arrow textures and
    // without effect 30905: the notice line gap, the world map links, colours and finder, the money bonus colour and
    // the bonus effects that exist; the missing ones are reported. Text 6093 takes `{times}`.
    #[test]
    fn map_707_710_711_718_helper_values() {
        let directory = tempfile::tempdir().unwrap();
        let index = crate::index::ClientIndex::build(directory.path()).unwrap();
        let options = crate::report::RunOptions::default();
        let context = ConversionContext {
            index: &index,
            parsed: &BTreeMap::new(),
            texture_uses: &BTreeMap::new(),
            options: &options,
            package: None,
            unresolved: None,
        };
        let mut package = Package::default();
        crate::profile::skill_tables::emit(
            &mut package,
            "effects",
            (30900..=30904)
                .map(|id| Table::from_iter([("id".into(), Value::Integer(id))]))
                .collect(),
        )
        .unwrap();
        let mut strings = Strings::new();
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        write(&context, &mut strings, &mut report, &mut package, Vec::new()).unwrap();
        let helper: Table = toml::from_slice(
            &package
                .asset(&"profile/ui/helper.toml".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        // MAP-707.
        assert_eq!(helper["hud"]["notice"]["line_gap"].as_integer(), Some(5));
        // MAP-710: areas 1 to 12 open pages 1 to 12; area 13 (minac) opens none.
        let map = &helper["hlp"]["world_map"];
        let links = map["links"].as_array().unwrap();
        assert_eq!(links.len(), 13);
        for (i, link) in links.iter().enumerate() {
            assert_eq!(
                link["area"].as_str(),
                Some(format!("Group_global/area{:02}", i + 1).as_str())
            );
            assert_eq!(
                link.get("page").and_then(Value::as_integer),
                (i < 12).then_some(i as i64 + 1)
            );
        }
        assert_eq!(links[0]["highlight"].as_str(), Some("Group_select/karus"));
        assert_eq!(links[11]["highlight"].as_str(), Some("Group_select/luna_d"));
        assert_eq!(links[12]["highlight"].as_str(), Some("Group_select/minac"));
        // MAP-711: the colours and divisor; without the textures there is no mark or arrow, reported.
        assert_eq!(map["arrow_colour"].as_integer(), Some(0xff00ff00));
        assert_eq!(map["arrow_divisor"].as_integer(), Some(60));
        assert_eq!(map["npc_colour"].as_integer(), Some(0xff8080ff));
        let find = &map["find_colours"];
        assert_eq!(find["npc"].as_integer(), Some(0xffffffff));
        assert_eq!(find["monster"].as_integer(), Some(0xffff00ff));
        assert_eq!(find["chosen"].as_integer(), Some(0xffffff00));
        assert!(map.get("npc_mark").is_none() && map.get("find_arrow").is_none());
        let reasons: Vec<_> = report
            .warnings
            .iter()
            .map(|warning| warning.reason.as_str())
            .collect();
        assert!(reasons.contains(&"MAP-711: texture unavailable"));
        // MAP-718.
        let bonus = &helper["hlp"]["money_bonus"];
        assert_eq!(bonus["colour"].as_integer(), Some(0xffffff00));
        let effects: Vec<_> = bonus["effects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["times"].as_integer().unwrap(),
                    row["effect"].as_integer().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            effects,
            [
                (1000, 30900),
                (500, 30901),
                (100, 30902),
                (50, 30903),
                (10, 30904)
            ]
        );
        assert!(reasons.contains(&"MAP-718: bonus effect 30905 unavailable"));
        let table = ko_formats::tbl::Table {
            columns: vec![ko_formats::tbl::Column::U32, ko_formats::tbl::Column::String],
            rows: BTreeMap::from([(
                6093,
                vec![Cell::U32(6093), Cell::String(b"Synthetic %d".to_vec())],
            )]),
            row_order: Vec::new(),
            duplicate_rows: 0,
            trailing_bytes: 0,
        };
        let texts = TextTable::from_table(&table).unwrap();
        let mut strings = Strings::new();
        write_messages(Some(&texts), &mut strings, &mut report);
        assert_eq!(strings["hud.money.bonus"], "Synthetic {times}");
    }

    // MAP-872 and MAP-896: the board windows' control IDs (canonical to layout) and the story's 0.1 s hold, as the
    // helper writer writes `profile/ui/boards.toml`.
    #[test]
    fn map_872_896_board_ids_and_story_hold() {
        let directory = tempfile::tempdir().unwrap();
        let index = crate::index::ClientIndex::build(directory.path()).unwrap();
        let options = crate::report::RunOptions::default();
        let context = ConversionContext {
            index: &index,
            parsed: &BTreeMap::new(),
            texture_uses: &BTreeMap::new(),
            options: &options,
            package: None,
            unresolved: None,
        };
        let mut package = Package::default();
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        write(
            &context,
            &mut Strings::new(),
            &mut report,
            &mut package,
            Vec::new(),
        )
        .unwrap();
        let boards: Table = toml::from_slice(
            &package
                .asset(&"profile/ui/boards.toml".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let blc = &boards["blc"];
        assert_eq!(blc["story"]["hold"].as_float(), Some(0.1));
        let expected: [(&str, &[(&str, &str)]); 4] = [
            (
                "sale_board",
                &[
                    ("img_title_buy", "img_buy"),
                    ("img_title_sell", "img_sell"),
                    ("img_head_buy", "img_buy gold"),
                    ("img_head_sell", "img_sell gold"),
                    ("btn_register", "btn_add"),
                    ("btn_remove", "btn_delete"),
                    ("btn_trade", "btn_sale"),
                ],
            ),
            ("sale_board_select", &[("btn_close", "btn_cancel")]),
            ("sale_board_edit", &[("edit_title", "edit_name")]),
            (
                "sale_board_memo",
                &[
                    ("text_memo", "Text_Title"),
                    ("btn_prev", "btn_pageup"),
                    ("btn_next", "btn_pagedown"),
                ],
            ),
        ];
        for (window, ids) in expected {
            let written = blc["windows"][window]["ids"].as_table().unwrap();
            let written: Vec<_> = written
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str().unwrap()))
                .collect();
            let mut ids = ids.to_vec();
            ids.sort_unstable();
            assert_eq!(written, ids, "{window}");
        }
    }

    // MAP-870 (LAY-060): each registered board layout is checked against the control IDs BLC-001 expects (MAP-872's
    // map, then the unchanged IDs); a missing one is reported, a present one is not.
    #[test]
    fn map_870_board_layouts_are_checked_against_their_ids() {
        let directory = tempfile::tempdir().unwrap();
        let index = crate::index::ClientIndex::build(directory.path()).unwrap();
        let options = crate::report::RunOptions::default();
        let context = ConversionContext {
            index: &index,
            parsed: &BTreeMap::new(),
            texture_uses: &BTreeMap::new(),
            options: &options,
            package: None,
            unresolved: None,
        };
        let layout = "format = 1\ndesign_size = [1024, 768]\n\n[root]\nkind = \"window\"\nid = \"root\"\nrect = [0, 0, 100, 100]\n\n[[root.children]]\nkind = \"button\"\nid = \"btn_buy\"\nrect = [0, 0, 10, 10]\n\n[[root.children]]\nkind = \"button\"\nid = \"btn_sell\"\nrect = [0, 0, 10, 10]\n";
        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::new(crate::asset::Asset {
                    id: "ui/select.cslayout".parse().unwrap(),
                    kind: AssetKind::Layout,
                    role: Role::Client,
                    bytes: layout.as_bytes().to_vec(),
                })
                .unwrap(),
                ValidatedAsset::new(crate::asset::Asset {
                    id: registry::ASSET_ID.parse().unwrap(),
                    kind: AssetKind::Profile,
                    role: Role::Client,
                    bytes: b"[sale_board_select]\nlayout = \"ui/select.cslayout\"\n".to_vec(),
                })
                .unwrap(),
            ])
            .unwrap();
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        write(
            &context,
            &mut Strings::new(),
            &mut report,
            &mut package,
            Vec::new(),
        )
        .unwrap();
        let reasons: Vec<_> = report
            .warnings
            .iter()
            .map(|warning| warning.reason.as_str())
            .collect();
        assert!(
            reasons.contains(&"MAP-870: control btn_cancel unresolved"),
            "{reasons:?}"
        );
        for present in ["btn_buy", "btn_sell"] {
            assert!(!reasons.contains(&format!("MAP-870: control {present} unresolved").as_str()));
        }
    }
}
