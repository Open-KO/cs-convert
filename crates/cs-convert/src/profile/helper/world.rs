use super::*;

pub(super) fn pages(package: &Package) -> FormatResult<(Vec<Table>, Vec<Table>)> {
    // MAP-708 uses the exact stock check name, already recorded by MAP-213.
    let free_zone = package_rows(package, "zones")?.iter().any(|row| {
        row.get("id").and_then(Value::as_integer) == Some(710)
            && row.get("ko_free_for_all").and_then(Value::as_bool) == Some(true)
    });
    let mut opening = [
        (10, [10114, 10133], 13),
        (20, [10214, 10234], 14),
        (210, [12102, 12104], 15),
    ]
    .map(|(zone, areas, page)| {
        record([
            ("zones", array([zone])),
            ("areas", array(areas)),
            ("page", page.into()),
        ])
    })
    .to_vec();
    let mut pages = vec![record([
        ("id", 0.into()),
        ("kind", "world".into()),
        ("title", "ko.text.11900".into()),
        ("group", "Group_global".into()),
        ("npc_marks", false.into()),
    ])];
    let old = if free_zone { vec![720, 710] } else { vec![720] };
    let new = if free_zone { vec![] } else { vec![710] };
    for (index, (stem, zones, minimap, size)) in [
        ("karubase", vec![10, 30], vec![10, 30], 2048.0),
        ("elmobase", vec![20, 40], vec![20, 40], 2048.0),
        ("moradon", vec![210], vec![210], 1024.0),
        ("dellos", vec![300], vec![300], 1024.0),
        ("luna_A", vec![610], vec![610], 1024.0),
        ("luna_B", vec![620], vec![620], 1024.0),
        ("luna_C", vec![630], vec![630], 1024.0),
        ("islant", vec![110], vec![110], 1024.0),
        ("islant", vec![120], vec![120], 1024.0),
        ("cultivation_old", old, vec![720], 1024.0),
        ("cultivation_new", new, vec![710], 2048.0),
        ("luna_D", vec![640], vec![640], 1024.0),
    ]
    .into_iter()
    .enumerate()
    {
        let id = index as i64 + 1;
        let group = if id == 11 {
            "Group_cultivation_new_new".to_owned()
        } else {
            format!("Group_{stem}")
        };
        // HLP-060 and HUD-002: `area` is a control path from the window root, so it names its page group.
        let area = format!("{group}/area_{stem}");
        for &zone in &zones {
            opening.push(record([("page", id.into()), ("zones", array([zone]))]));
        }
        pages.push(record([
            ("id", id.into()),
            ("kind", "zone".into()),
            ("title", format!("ko.text.{}", 11900 + id).into()),
            ("group", group.into()),
            ("area", area.into()),
            ("world", array([0.0, -size, size, 0.0])),
            ("uniform", false.into()),
            ("zones", array(zones)),
            ("minimap_zones", array(minimap)),
            ("list_order", id.into()),
            ("npc_marks", false.into()),
        ]));
    }
    for (index, (stem, zone, bounds)) in [
        ("karusvillage", 10, [104.0, -1908.0, 684.0, -1488.0]),
        ("elmovillage", 20, [1348.0, -588.0, 1960.0, -124.0]),
        ("moradonvillage", 210, [662.0, -782.0, 950.0, -484.0]),
    ]
    .into_iter()
    .enumerate()
    {
        let id = index as i64 + 13;
        pages.push(record([
            ("id", id.into()),
            ("kind", "close_up".into()),
            ("title", format!("ko.text.{}", 11950 + index).into()),
            ("group", format!("Group_{stem}").into()),
            ("area", format!("Group_{stem}/area_{stem}").into()),
            ("world", array(bounds)),
            ("uniform", true.into()),
            ("zones", array([zone])),
            ("list_order", id.into()),
            ("npc_marks", true.into()),
        ]));
    }
    Ok((pages, opening))
}

pub(super) fn finds(raw: &Sources, strings: &mut Strings, report: &mut Report) -> Vec<Table> {
    let mut result = Vec::new();
    let mut clone_id = 0;
    for (id, row) in rows(raw, "npcmopmap_info") {
        // 51g §2.15 and 51t §6.7.2 count the unused prototype column.
        let [
            _,
            _,
            Cell::U32(code),
            Cell::I32(x),
            Cell::I32(z),
            Cell::String(_),
            Cell::U8(kind),
        ] = row
        else {
            issue(
                report,
                "data/npcmopmap_info_us.tbl",
                WarningClass::KnownDefect,
                format!("MAP-712: malformed finder row {id}"),
            );
            continue;
        };
        let page = code / 10;
        if !(1..=12).contains(&page) {
            issue(
                report,
                "data/npcmopmap_info_us.tbl",
                WarningClass::KnownDefect,
                format!("MAP-712: finder row {id} names an unknown zone page"),
            );
            continue;
        }
        let mut find = record([
            ("id", i64::from(id).into()),
            ("page", i64::from(page).into()),
            ("x", f64::from(*x).into()),
            ("z", (-f64::from(*z)).into()),
            ("name", stock_text(row, 6, format!("ko.find.{id}"), strings)),
            ("kind", if *kind == 0 { "npc" } else { "monster" }.into()),
        ]);
        result.push(find.clone());
        if code % 10 == 1 && page <= 3 {
            // Only one key is declared. Allocate the first unused source ID for each extra row.
            while raw
                .table("npcmopmap_info")
                .is_some_and(|table| table.rows.contains_key(&clone_id))
            {
                clone_id += 1;
            }
            find.insert("id".into(), i64::from(clone_id).into());
            find.insert("page".into(), i64::from(page + 12).into());
            result.push(find);
            clone_id += 1;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    // TST-044 (HLP-060, HUD-002, MAP-708): each page's `area` is a control path from the window root, through the
    // page's own group.
    #[test]
    fn map_708_page_areas_are_paths_through_their_groups() {
        let (pages, _) = pages(&Package::default()).unwrap();
        assert_eq!(pages.len(), 16);
        for page in &pages[1..] {
            let group = page["group"].as_str().unwrap();
            let area = page["area"].as_str().unwrap();
            let (parent, leaf) = area.split_once('/').expect("area names its group");
            assert_eq!(parent, group, "page {}", page["id"]);
            assert!(leaf.starts_with("area_"), "page {}", page["id"]);
        }
        let area = |id: i64| {
            pages
                .iter()
                .find(|page| page["id"].as_integer() == Some(id))
                .unwrap()["area"]
                .clone()
        };
        assert_eq!(area(5).as_str(), Some("Group_luna_A/area_luna_A"));
        assert_eq!(
            area(11).as_str(),
            Some("Group_cultivation_new_new/area_cultivation_new")
        );
        assert_eq!(
            area(15).as_str(),
            Some("Group_moradonvillage/area_moradonvillage")
        );
    }
}
