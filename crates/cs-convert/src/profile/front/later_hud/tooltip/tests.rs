use super::*;

/// MAP-410's rows as the profile writes them, with the rows other steps add: the familiar's and seal's `extras`,
/// and the mall's and the stall's, and the mall's guard before every other row.
fn profile_rows() -> Vec<Value> {
    let source: Table = toml::from_str(include_str!("../../../item_values.toml")).unwrap();
    let mut rows: Vec<Value> = source["tooltip.lines"].as_array().unwrap().clone();
    for row in &mut rows {
        let table = row.as_table_mut().unwrap();
        if table["text"].as_str() == Some("{name}") {
            continue;
        }
        let when = table["when"]
            .as_str()
            .unwrap()
            .replace(" | ", &format!(" | {MALL_GUARD}"));
        table.insert("when".into(), Value::String(format!("{MALL_GUARD}{when}")));
    }
    let at = rows
        .iter()
        .position(|row| row.get("part").and_then(Value::as_str) == Some("line6"))
        .unwrap();
    rows.insert(at, toml::from_str::<Value>("extras = true").unwrap());
    for row in [
        "when = \"ctx = mall & state != 0\"\ntext = \"{state}\"",
        "when = \"ctx = mall & mall_price != null\"\ntext = \"items.mall.price\"\ntail = true",
        "when = \"ctx in [stall, stall_board] & stall_price != null\"\ntext = \"ko.stall.price\"\ntail = true",
    ] {
        rows.push(toml::from_str(row).unwrap());
    }
    rows
}

fn key(row: &Value) -> String {
    key_of(row.as_table().unwrap())
}

fn rows_of(rows: &[Value], section: i64) -> Vec<&Value> {
    rows.iter()
        .filter(|row| row.get("section").and_then(Value::as_integer) == Some(section))
        .collect()
}

#[test]
fn map_410a_q_2596_every_row_has_its_header_control_or_section() {
    let rows = profile_rows();
    let out = sectioned_lines(&rows).unwrap();

    // The header: the name, the grade by rarity in the name's colours, the kind, its suffix where unfit.
    assert_eq!(key(&out[0]), "{name}");
    assert_eq!(out[0]["to"].as_str(), Some("name"));
    assert!(out[0].get("style").is_none() && out[0].get("align").is_none());
    let grades: Vec<&Value> = out
        .iter()
        .filter(|row| row.get("to").and_then(Value::as_str) == Some("grade"))
        .collect();
    assert_eq!(grades.len(), 9);
    assert_eq!(grades[0]["when"].as_str(), Some("ctx != mall & rarity = 0"));
    assert_eq!(grades[0]["text"].as_str(), Some("ko.text.2402"));
    assert_eq!(grades[0]["colours"], out[0]["colours"]);
    let kinds: Vec<&Value> = out
        .iter()
        .filter(|row| row.get("to").and_then(Value::as_str) == Some("kind"))
        .collect();
    // 33 kind names, the unknown kind's empty one and the suffix.
    assert_eq!(kinds.len(), 35);
    assert!(kinds[..34].iter().all(|row| row.get("colours").is_none()));
    let suffix = kinds[34];
    assert_eq!(suffix["text"].as_str(), Some("ko.text.3036"));
    assert_eq!(suffix["colours"][0]["colour"].as_integer(), Some(RED));
    let unfit = suffix["when"].as_str().unwrap();
    // Eight races and 37 classes drawn red, and the unknown class: each one alternative.
    assert_eq!(unfit.split(" | ").count(), 46);
    assert!(unfit.contains(
        "ctx != mall & ko_race not in [0, 20, 30] & ko_race < 100 & ko_race = 1 & ko_race != player.race"
    ));
    assert!(unfit.contains("ctx != mall & ko_class = 105 & player.class != 105"));
    // The heading and the durability are the rule's (Q-2598), the durability where its rows showed.
    let heading = &out[1];
    assert_eq!(heading["part"].as_str(), Some("heading"));
    assert_eq!(heading["to"].as_str(), Some("heading"));
    assert_eq!(heading["rule"].as_bool(), Some(true));
    assert_eq!(heading["when"].as_str(), Some("ctx != mall & true"));
    let durability: Vec<&Value> = out
        .iter()
        .filter(|row| row.get("to").and_then(Value::as_str) == Some("durability"))
        .collect();
    assert_eq!(durability.len(), 1);
    assert_eq!(durability[0]["part"].as_str(), Some("durability"));
    assert_eq!(
        durability[0]["when"].as_str(),
        Some("ctx != mall & ctx != view & durability_max != 1 & kind != 255")
    );
    // The header's rows come first, all of them.
    let header = out.iter().take_while(|row| row.get("to").is_some()).count();
    assert_eq!(header, 1 + 1 + 9 + 35 + 1);
    assert!(
        out[header..]
            .iter()
            .all(|row| row.get("to").is_none() && row.get("section").is_some())
    );

    // The rows MAP-410A leaves out or the header stands for.
    for gone in [
        "ko.text.6815",
        "ko.text.6820",
        "ko.text.3605",
        "ko.text.1304",
        "ko.text.1420",
        "ko.tooltip.4536",
        "ko.tooltip.4524",
    ] {
        assert!(out.iter().all(|row| key(row) != gone), "{gone}");
    }
    assert!(
        out.iter()
            .all(|row| !(key(row).is_empty() && row.get("to").is_none()))
    );

    // Each section in MAP-410A's order.
    let keys = |section| rows_of(&out, section).into_iter().map(key).collect::<Vec<_>>();
    assert_eq!(
        keys(1),
        [
            "ko.tooltip.4523",
            "ko.tooltip.15715",
            "ko.tooltip.4552",
            "items.mall.price",
            "ko.stall.price"
        ]
    );
    assert_eq!(
        keys(2),
        [
            "line6",
            "line7",
            "ko.tooltip.4507",
            "line9",
            "line10",
            "ko.tooltip.4526",
            "extras",
            "{state}",
            "line16",
            "line15",
            "line14",
            "line17",
            "line22"
        ]
    );
    assert_eq!(
        keys(3),
        [
            "line11",
            "ko.tooltip.4541",
            "ko.tooltip.4558",
            "line21",
            "line19",
            "line20",
            "ko.tooltip.4324",
            "ko.tooltip.4326",
            "ko.tooltip.4324"
        ]
    );
    assert_eq!(keys(4), ["line25", "line23", "line28", "line24"]);
    assert_eq!(keys(5), ["ko.tooltip.10737"]);
    assert_eq!(
        keys(6),
        [
            "ko.text.4562",
            "ko.text.4563",
            "ko.text.4564",
            "line35",
            "ko.text.4583",
            "ko.text.4561",
            "ko.text.4585",
            "ko.text.4584",
            "ko.text.15117",
            "*{description}*",
            "ko.text.18500"
        ]
    );
    assert_eq!(keys(7), ["ko.text.4580", "ko.text.4581"]);
    assert!(rows_of(&out, 8).is_empty());
    // Every row placed once, but the 51 MAP-410A drops (the set-or-grade word, the durability, the races, the
    // classes, the unknown class and the blank line before the description), and the heading, the nine grades, the
    // suffix, the durability and the worn item's line it adds.
    assert_eq!(out.len(), rows.len() - 51 + 13);

    // Alignment by section; a rule row keeps the rule's.
    for (section, align) in [
        (1, "centre"),
        (2, "left"),
        (3, "left"),
        (5, "left"),
        (6, "centre"),
        (7, "right"),
    ] {
        for row in rows_of(&out, section) {
            let rule = row.get("rule").and_then(Value::as_bool) == Some(true);
            assert_eq!(
                row.get("align").and_then(Value::as_str),
                (!rule).then_some(align),
                "{}",
                key(row)
            );
        }
    }
    // The later red for a requirement not met and a restriction; the grades in their colours; the description wraps.
    let colours = |row: &Value| -> Vec<i64> {
        row.get("colours")
            .and_then(Value::as_array)
            .map(|colours| {
                colours
                    .iter()
                    .map(|entry| entry["colour"].as_integer().unwrap())
                    .collect()
            })
            .unwrap_or_default()
    };
    assert!(out.iter().all(|row| !colours(row).contains(&OLD_RED)));
    // Section 2's own rows are white.
    assert!(rows_of(&out, 2).iter().all(|row| row.get("colours").is_none()));
    let buy = rows_of(&out, 1)[0];
    assert_eq!(colours(buy)[0], RED);
    assert_eq!(colours(rows_of(&out, 7)[0]), [RED]);
    assert_eq!(
        colours(rows_of(&out, 6)[0]),
        [0xFFDC_C77C, 0xFF7F_FF00, 0xFFFF_83A6, 0xFFFF_AD4D]
    );
    let description = rows_of(&out, 6)[9];
    assert_eq!(description["wrap"].as_bool(), Some(true));
    let compared = rows_of(&out, 6)[10];
    assert_eq!(compared["when"].as_str(), Some("ctx != mall & compare_with"));
    assert_eq!(colours(compared), [YELLOW]);
}

#[test]
fn map_410a_a_row_without_a_place_is_an_error() {
    let mut rows = profile_rows();
    rows.push(toml::from_str("when = \"true\"\ntext = \"ko.text.1\"").unwrap());
    let error = sectioned_lines(&rows).unwrap_err();
    assert!(error.contains("`ko.text.1`"), "{error}");
    // A race row with an alternative can't be joined into the kind's suffix.
    let mut rows = profile_rows();
    rows.push(toml::from_str("when = \"a = 1 | b = 2\"\ntext = \"ko.text.3605\"").unwrap());
    assert!(sectioned_lines(&rows).is_err());
}

#[test]
fn map_410a_the_later_file_s_sections_and_sample_texts() {
    assert!(names_with(false).is_empty());
    let names = names_with(true);
    assert_eq!(names.len(), 1 + 6 + 30 + 5 + 2);
    assert!(names.contains(&"base_main/pro_Durabillity".to_owned()));
    assert!(names.contains(&"Base_str/string_29".to_owned()));

    let sections = sections();
    assert_eq!(sections["header"]["heading"].as_str(), Some("str_equip"));
    assert_eq!(sections["header"]["icon"].as_str(), Some("base_main/img_icon"));
    assert_eq!(sections["lines"].as_array().unwrap().len(), 30);
    assert_eq!(sections["bars"][0].as_str(), Some("img_bar_2"));
    assert_eq!(sections["bar_after"].as_array().unwrap().len(), 6);
    assert_eq!(sections["width"]["wide"].as_integer(), Some(400));
    assert_eq!(sections["backs"][1].as_str(), Some("img_back"));
    assert_eq!(sections["compare"]["heading"].as_str(), Some("ko.text.42054"));

    let text = |id: &str| {
        format!(
            "[[root.children]]\nid = \"{id}\"\nkind = \"text\"\nrect = [0, 0, 9, 9]\ntext = \"sample\"\n\
             font = {{ role = \"ui\", size = 9.0 }}\ncolour = 4294967295\n"
        )
    };
    let mut source = String::from(
        "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 300, 800]\n",
    );
    source += &text(HEADING);
    source += "[[root.children]]\nid = \"base_main\"\nkind = \"window\"\nrect = [5, 24, 294, 122]\n";
    for (_, id) in HEADER {
        source += &text(id).replace("[[root.children]]", "[[root.children.children]]");
    }
    source += "[[root.children]]\nid = \"Base_str\"\nkind = \"window\"\nrect = [5, 119, 296, 843]\n";
    for n in 0..30 {
        source += &text(&format!("string_{n}")).replace("[[root.children]]", "[[root.children.children]]");
    }
    let mut root = layout::read(source.as_bytes()).unwrap().root;
    let before = root.clone();
    rewrite_with(&mut root, false).unwrap();
    assert_eq!(root, before);
    rewrite_with(&mut root, true).unwrap();
    let empty = |node: &LayoutNode| matches!(&node.kind, layout::NodeKind::Text(text) if text.text.is_none());
    assert!(empty(&root.children[0]));
    assert!(root.children[1].children.iter().all(empty));
    assert!(root.children[2].children.iter().all(empty));
}

/// The rule's chunk as the profile writes it, with the later part, in the pinned rule host on the client's side.
fn later_host(heading: u32) -> cs_script::ScriptHost {
    use cs_script::{CompiledTables, HostOptions, ScriptHost, Side};
    let rule = crate::profile::rules::ITEM_RULES
        .iter()
        .find(|rule| rule.name == "tooltip_extra")
        .unwrap();
    let chunk = later_rule(&rule.render(), heading).unwrap();
    assert!(!chunk.contains(RULE_EXPORT));
    let signature =
        cs_script::profile::signature(cs_profile::rules::engine_rule("tooltip_extra").unwrap()).unwrap();
    ScriptHost::load(
        &[(RULE, chunk.as_str())],
        vec![signature],
        HostOptions::default()
            .with_side(Side::Client)
            .with_tables(std::sync::Arc::new(CompiledTables::new())),
    )
    .unwrap()
}

fn ctx(kind: &str, worn: bool, area: Option<i64>) -> cs_script::Value {
    use cs_script::{Value, View};
    let pos = area.map_or(Value::Nil, |area| {
        Value::View(View::new([
            ("area".to_owned(), Value::Int(area)),
            ("index".to_owned(), Value::Int(0)),
        ]))
    });
    Value::View(View::new([
        ("kind".to_owned(), Value::enum_name(kind)),
        ("worn".to_owned(), Value::Bool(worn)),
        ("pos".to_owned(), pos),
        (
            "player".to_owned(),
            Value::View(View::new([
                ("name".to_owned(), Value::str("Ann")),
                ("equipment".to_owned(), Value::map::<String>([])),
                ("base_stats".to_owned(), Value::map::<String>([])),
                ("in_party".to_owned(), Value::Bool(false)),
            ])),
        ),
    ]))
}

fn item(durability: i64, maximum: Option<i64>) -> cs_script::Value {
    use cs_script::{Value, View};
    let mut fields = vec![
        ("id".to_owned(), Value::Int(110_410_000)),
        ("durability".to_owned(), Value::Int(durability)),
    ];
    fields.extend(maximum.map(|maximum| ("durability_max".to_owned(), Value::Int(maximum))));
    Value::View(View::new(fields))
}

/// The lines a part returns, as (text, colour, alignment).
fn lines_of(
    host: &mut cs_script::ScriptHost,
    item: cs_script::Value,
    ctx: cs_script::Value,
    part: &str,
) -> Vec<(String, i64, String, Option<cs_script::Value>)> {
    let cs_script::Value::List(lines) = host
        .call("tooltip_extra", &[item, ctx, cs_script::Value::str(part)])
        .unwrap()
    else {
        panic!("tooltip_extra returns lines")
    };
    lines
        .iter()
        .map(|line| {
            (
                line.field("text").unwrap().as_str().unwrap().to_owned(),
                line.field("colour").unwrap().as_int().unwrap(),
                line.field("align").unwrap().as_str().unwrap().to_owned(),
                line.field("args"),
            )
        })
        .collect()
}

/// MAP-410A (Q-2598): the heading by where the item is, in the layout's grey; the durability with its percent,
/// white, red below 25 percent, none without a maximum; the other parts as the rule writes them.
#[test]
fn map_410a_q_2598_the_rule_fills_the_heading_and_the_durability() {
    let grey = 0xFF96_9696;
    let mut host = later_host(grey);
    let heading = |host: &mut cs_script::ScriptHost, kind: &str, worn: bool, area: Option<i64>| {
        lines_of(host, item(1, Some(1)), ctx(kind, worn, area), "heading")
            .into_iter()
            .map(|(text, colour, ..)| (text, colour))
            .collect::<Vec<_>>()
    };
    let grey = i64::from(grey);
    assert_eq!(
        heading(&mut host, "inventory", true, Some(0)),
        [("ko.text.42054".to_owned(), grey)]
    );
    assert_eq!(
        heading(&mut host, "inventory", false, Some(1)),
        [("ko.text.42052".to_owned(), grey)]
    );
    assert_eq!(
        heading(&mut host, "inventory", false, Some(3)),
        [("ko.text.42053".to_owned(), grey)]
    );
    assert_eq!(
        heading(&mut host, "inventory", false, Some(4)),
        [("ko.text.42053".to_owned(), grey)]
    );
    assert_eq!(
        heading(&mut host, "shop_buy", false, None),
        [("ko.text.37115".to_owned(), grey)]
    );
    assert_eq!(
        heading(&mut host, "shop_sell", false, Some(1)),
        [("ko.text.37116".to_owned(), grey)]
    );
    assert!(heading(&mut host, "inventory", false, Some(2)).is_empty());
    assert!(heading(&mut host, "storage", false, Some(7)).is_empty());
    assert!(heading(&mut host, "trade", false, None).is_empty());

    let durability = |host: &mut cs_script::ScriptHost, current: i64, maximum: Option<i64>| {
        lines_of(
            host,
            item(current, maximum),
            ctx("inventory", false, Some(1)),
            "durability",
        )
    };
    let (key, _) = DURABILITY;
    let line = durability(&mut host, 2999, Some(4000));
    assert_eq!(line.len(), 1);
    let (text, colour, _, args) = &line[0];
    assert_eq!((text.as_str(), *colour), (key, WHITE));
    let args = args.as_ref().unwrap();
    let arg = |name: &str| args.field(name).and_then(|value| value.as_real());
    assert_eq!(arg("current"), Some(2999.0));
    assert_eq!(arg("maximum"), Some(4000.0));
    assert_eq!(arg("percent"), Some(74.0));
    assert_eq!(args.field("label").unwrap().as_str(), Some(""));
    assert_eq!(durability(&mut host, 1000, Some(4000))[0].1, WHITE);
    assert_eq!(durability(&mut host, 999, Some(4000))[0].1, RED);
    assert!(durability(&mut host, 10, None).is_empty());
    assert!(durability(&mut host, 10, Some(0)).is_empty());
    // A part the rule finds no row for still gives none.
    assert!(
        lines_of(
            &mut host,
            item(1, Some(1)),
            ctx("inventory", false, Some(1)),
            "line14"
        )
        .is_empty()
    );
}

/// MAP-410A: the table by part gives MAP-410A's alignments and colours for the rule's own.
#[test]
fn map_410a_the_rule_s_table_by_part() {
    let table = later_table(0xFF12_3456).unwrap();
    assert!(table.contains("heading = {colour = 0xFF123456, worn = 42054, shop_buy = 37115, shop_sell = 37116, areas = {[1] = 42052, [3] = 42053, [4] = 42053}}"));
    assert!(table.contains("durability = {text = \"ko.tooltip.durability\", label = 4614, colour = 0xFFFFFFFF, low = 0xFFF15F5F, below = 25}"));
    assert!(table.contains("line14 = {align = \"left\", colours = {[0xFF80FF00] = 0xFF5CD1E5}}"));
    assert!(table.contains("line21 = {align = \"left\", colours = {[0xFFFF3C3C] = 0xFFF15F5F}}"));
    assert!(table.contains(
        "line25 = {align = \"centre\", colours = {[0xFF80FF00] = 0xFF5CD1E5, [0xFF969696] = 0xFF808080}}"
    ));
    assert!(table.contains("line28 = {align = \"centre\", colours = {[0xFF8080FF] = 0xFF1E90FF}}"));
    assert!(table.contains("line35 = {align = \"centre\", rarity = {[4] = 0xFFDCC77C, [5] = 0xFF7FFF00, [11] = 0xFFFF83A6, [12] = 0xFFFFAD4D}}"));
    // Every part the profile's rows name has its entry, and only those.
    let parts: Vec<String> = profile_rows()
        .iter()
        .filter_map(|row| Some(row.get("part")?.as_str()?.to_owned()))
        .collect();
    let named: Vec<&str> = PARTS.iter().map(|(part, ..)| *part).collect();
    assert_eq!(parts.len(), named.len());
    assert!(parts.iter().all(|part| named.contains(&part.as_str())));
    // The rule's chunk ends with the export; anything else is an error.
    assert!(later_rule("local x = 1\n", 0).is_err());
}
