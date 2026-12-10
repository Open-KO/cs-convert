//! Q-1560 approach reports: two information-only reports over the stock client and the server export, read through
//! the converter's own readers. Ids and numbers only; nothing here changes a conversion. Run by hand:
//! `CS_KO_CLIENT_DIR=… CS_KO_SERVER_DIR=… [CS_APPROACH_REPORTS_OUT=<dir>] cargo test -p cs-convert --lib
//! approach -- --ignored --nocapture`.
//!
//! - MAP-314 and KOP-062 step 8: each weapon's server cadence against the stock client's (51i §4.9).
//! - Q-367 and T-KOP-08 (INP-064's server reach clamp, Q-1231): each monster template's stock box radius against
//!   its converted `body_radius`.

use std::{collections::BTreeMap, fmt::Write as _, fs, path::Path};

use ko_formats::{
    server_export::{ServerExport, Table},
    tables::items::{EXTENSION_TABLES, ItemBaseTable, ItemExtensionTable, VARIANT_DIVISOR},
    tbl,
};

use super::{
    integer,
    templates::{body_radius, model_radius, reach_radius},
};
use crate::{index::ClientIndex, items::category};

/// KOP-062 step 8 as `derive_stats.luau` applies it to `ko/item_combat.delay` (MAP-261 copies `Delay` unchanged):
/// `delay` × 0.01 s when positive, else 1 s, clamped to 0.1–600 s. In ten-thousandths of a second.
fn server_interval(delay: i32) -> i64 {
    let interval = if delay > 0 { i64::from(delay) * 100 } else { 10_000 };
    interval.clamp(1_000, 6_000_000)
}

/// 51i §4.9 (MAP-314): the stock client's nominal interval, (base delay ÷ 100) × (extension percent ÷ 100) s, from
/// `Item_Org` column 17 (MAP-322 `attack_interval`) and the extension row's column 10 (MAP-323 `interval_percent`).
/// In ten-thousandths of a second.
fn client_interval(base: i16, percent: i16) -> i64 {
    i64::from(base) * i64::from(percent)
}

/// Whether a server `Delay` already carries the extension percent: compared only where the percent is not 100.
fn delay_reading(delay: i32, base: i16, percent: i16) -> &'static str {
    let scaled = client_interval(base, percent);
    if i64::from(delay) * 100 == scaled {
        "includes the percent (exact)"
    } else if i64::from(delay) == scaled / 100 || i64::from(delay) == (scaled + 50) / 100 {
        "includes the percent (rounded)"
    } else if delay == i32::from(base) {
        "base delay only"
    } else {
        "neither"
    }
}

fn seconds(ten_thousandths: i64) -> f64 {
    ten_thousandths as f64 / 10_000.0
}

fn open_export() -> Option<(ClientIndex, ServerExport)> {
    let (Some(client), Some(server)) = (
        std::env::var_os("CS_KO_CLIENT_DIR"),
        std::env::var_os("CS_KO_SERVER_DIR"),
    ) else {
        println!("SKIPPED Q-1560 approach report (CS_KO_CLIENT_DIR or CS_KO_SERVER_DIR unset)");
        return None;
    };
    let index = ClientIndex::build(Path::new(&client)).expect("stock client index");
    let export = ServerExport::open(Path::new(&server), None).expect("server export");
    Some((index, export))
}

fn emit(name: &str, text: &str) {
    match std::env::var_os("CS_APPROACH_REPORTS_OUT") {
        Some(dir) => {
            fs::create_dir_all(&dir).unwrap();
            fs::write(Path::new(&dir).join(name), text).unwrap();
            println!("{name} written");
        }
        None => println!("{text}"),
    }
}

fn swing_cadence(index: &ClientIndex, export: &ServerExport) -> String {
    let base =
        ItemBaseTable::read(index.open("data/item_org_us.tbl").expect("Item_Org")).expect("Item_Org rows");
    let bases: BTreeMap<u32, _> = base.kept_rows().map(|row| (row.item_id, row)).collect();
    let mut percents: BTreeMap<u8, BTreeMap<u32, i16>> = BTreeMap::new();
    for set in 0..EXTENSION_TABLES {
        let Ok(file) = index.open(&format!("data/item_ext_{set}_us.tbl")) else {
            continue;
        };
        let rows = ItemExtensionTable::read(file).expect("Item_Ext rows");
        percents.insert(
            set,
            rows.rows
                .iter()
                .map(|row| (row.extension_id, row.attack_interval_percent))
                .collect(),
        );
    }
    let items = &export.tables["ITEM"];
    let (mut total, mut equal, mut unresolved) = (0, 0, 0);
    let mut differing = Vec::new();
    let mut without_pair = Vec::new();
    let mut by_percent: BTreeMap<i16, (usize, usize)> = BTreeMap::new();
    let mut readings: BTreeMap<i16, BTreeMap<&'static str, usize>> = BTreeMap::new();
    for row in &items.rows {
        let Ok(number) = u32::try_from(integer(items, row, "Num")) else {
            continue;
        };
        let Some(base) = bases.get(&(number - number % VARIANT_DIVISOR)) else {
            unresolved += 1;
            continue;
        };
        if category(base) != "weapon" {
            continue;
        }
        total += 1;
        let delay = integer(items, row, "Delay");
        let server = server_interval(delay);
        let percent = base
            .variant_set()
            .and_then(|set| percents.get(&set)?.get(&(number % VARIANT_DIVISOR)).copied());
        let Some(percent) = percent else {
            // 51i §4.9: "or 1 s without the pair of item rows".
            without_pair.push((number, delay, base.attack_interval, server == 10_000));
            continue;
        };
        let client = client_interval(base.attack_interval, percent);
        let counts = by_percent.entry(percent).or_default();
        counts.0 += 1;
        if client == server {
            equal += 1;
        } else {
            counts.1 += 1;
            differing.push((number, delay, server, base.attack_interval, percent, client));
        }
        if percent != 100 && base.attack_interval != 0 {
            *readings
                .entry(percent)
                .or_default()
                .entry(delay_reading(delay, base.attack_interval, percent))
                .or_default() += 1;
        }
    }
    let mut out = String::new();
    let w = &mut out;
    writeln!(w, "# Q-1560 report 1: swing cadence (MAP-314, KOP-062 step 8)").unwrap();
    writeln!(w, "# Server: KOP-062 step 8 \"`attack_interval` = the right-hand item's `delay` x 0.01 s when it has one with `delay` > 0 ..., else 1.0 s\" on ko/item_combat.delay = ITEM.Delay (MAP-261), clamped 0.1-600 s as derive_stats.luau does.").unwrap();
    writeln!(w, "# Client: 51i 4.9 \"The nominal interval T is (right-hand base delay / 100) x (extension interval percent / 100) seconds, or 1 s without the pair of item rows\"; base delay = Item_Org column 17 (MAP-322 attack_interval, read raw, not clamped to 60 s), percent = Item_Ext column 10 (MAP-323 interval_percent).").unwrap();
    writeln!(w, "# Weapon = an ITEM row whose base row's MAP-322 category is `weapon`. Seconds below are exact (ten-thousandths).").unwrap();
    writeln!(w).unwrap();
    writeln!(w, "ITEM rows read: {}", items.rows.len()).unwrap();
    writeln!(
        w,
        "ITEM rows without a client base row (not classified): {unresolved}"
    )
    .unwrap();
    writeln!(w, "weapons total: {total}").unwrap();
    writeln!(w, "weapons with both item rows: {}", total - without_pair.len()).unwrap();
    writeln!(w, "  equal: {equal}").unwrap();
    writeln!(w, "  differing: {}", differing.len()).unwrap();
    writeln!(
        w,
        "weapons without the extension row (stock client 1 s): {}",
        without_pair.len()
    )
    .unwrap();
    writeln!(
        w,
        "  of which the server interval is also 1 s: {}",
        without_pair.iter().filter(|row| row.3).count()
    )
    .unwrap();
    writeln!(w).unwrap();
    writeln!(w, "per extension percent: compared, differing").unwrap();
    for (percent, (compared, differ)) in &by_percent {
        writeln!(w, "  {percent}: {compared}, {differ}").unwrap();
    }
    writeln!(w).unwrap();
    writeln!(
        w,
        "does Delay already include the percent? (rows with percent != 100 and base delay != 0)"
    )
    .unwrap();
    for (percent, counts) in &readings {
        writeln!(w, "  percent {percent}: {counts:?}").unwrap();
    }
    writeln!(w).unwrap();
    writeln!(
        w,
        "differing weapons: item, Delay, server s, client base delay, percent, client s"
    )
    .unwrap();
    for (number, delay, server, base, percent, client) in &differing {
        writeln!(
            w,
            "{number} {delay} {} {base} {percent} {}",
            seconds(*server),
            seconds(*client)
        )
        .unwrap();
    }
    writeln!(w).unwrap();
    writeln!(
        w,
        "weapons without the extension row: item, Delay, client base delay"
    )
    .unwrap();
    for (number, delay, base, _) in &without_pair {
        writeln!(w, "{number} {delay} {base}").unwrap();
    }
    out
}

/// The Q-367 threshold Q-1560 names: the model radius exceeds 2.5 m + `body_radius`.
const LISTED_EXCESS: f64 = 2.5;

fn stop_distance(index: &ClientIndex, export: &ServerExport) -> String {
    let looks =
        tbl::Table::read(index.open("data/npc_looks.tbl").expect("npc looks")).expect("npc looks rows");
    let monsters: &Table = &export.tables["K_MONSTER"];
    let mut skeletons: BTreeMap<u32, Result<f32, &'static str>> = BTreeMap::new();
    let mut rows = Vec::new();
    let mut unmodelled: BTreeMap<&'static str, Vec<(u32, u32)>> = BTreeMap::new();
    for row in &monsters.rows {
        let num = |column| integer(monsters, row, column);
        let (sid, pid, size, bulk) = (num("sSid") as u32, num("sPid") as u32, num("sSize"), num("sBulk"));
        let scale = f64::from(size) / 100.0;
        let body = body_radius(bulk, scale);
        let radius = *skeletons
            .entry(pid)
            .or_insert_with(|| model_radius(index, &looks, pid));
        match radius {
            Ok(radius) => rows.push((sid, pid, size, reach_radius(Some(radius), scale), body)),
            Err(reason) => unmodelled.entry(reason).or_default().push((sid, pid)),
        }
    }
    let excess = |row: &(u32, u32, i32, f64, f64)| row.3 - row.4;
    let over: Vec<_> = rows.iter().filter(|row| excess(row) > LISTED_EXCESS).collect();
    let largest = rows.iter().max_by(|a, b| excess(a).total_cmp(&excess(b)));
    let mut out = String::new();
    let w = &mut out;
    writeln!(
        w,
        "# Q-1560 report 2: stop distance (Q-367, T-KOP-08, INP-064 server reach clamp)"
    )
    .unwrap();
    writeln!(w, "# Model radius: 51b 2 \"the radius is half the box diagonal ... times the character's y scale (a monster's is its size percentage / 100)\", the stock joint box of MAP-236 x sSize / 100 (server::templates::reach_radius, MAP-251 Q-1561).").unwrap();
    writeln!(
        w,
        "# body_radius: MAP-251 \"`sBulk` / 100 x `sSize` / 100\" (server::templates::body_radius)."
    )
    .unwrap();
    writeln!(w, "# Listed: model radius > {LISTED_EXCESS} m + body_radius (the Q-1560 threshold). Distances in metres.").unwrap();
    writeln!(w).unwrap();
    writeln!(w, "K_MONSTER templates (kept rows): {}", monsters.rows.len()).unwrap();
    writeln!(w, "with a stock model: {}", rows.len()).unwrap();
    for (reason, ids) in &unmodelled {
        writeln!(
            w,
            "without a stock model ({reason}; stock radius 1 m): {}",
            ids.len()
        )
        .unwrap();
    }
    writeln!(w, "over the threshold: {}", over.len()).unwrap();
    if let Some(row) = largest {
        writeln!(
            w,
            "largest excess (model radius - body_radius): {:.3} m, template {}",
            excess(row),
            row.0
        )
        .unwrap();
    }
    for threshold in [1.0, 1.5, 2.0] {
        writeln!(
            w,
            "for comparison, model radius > {threshold} m + body_radius: {}",
            rows.iter().filter(|row| excess(row) > threshold).count()
        )
        .unwrap();
    }
    writeln!(
        w,
        "templates with looks 6200 (stock divides by 6, 51i 4.9) over the threshold: {}",
        over.iter().filter(|row| row.1 == 6200).count()
    )
    .unwrap();
    writeln!(w).unwrap();
    writeln!(
        w,
        "over the threshold: template, looks, size %, model radius, body_radius, excess"
    )
    .unwrap();
    for row in &over {
        writeln!(
            w,
            "{} {} {} {:.3} {:.3} {:.3}",
            row.0,
            row.1,
            row.2,
            row.3,
            row.4,
            excess(row)
        )
        .unwrap();
    }
    writeln!(w).unwrap();
    writeln!(w, "without a stock model: reason, template, looks").unwrap();
    for (reason, ids) in &unmodelled {
        for (sid, pid) in ids {
            writeln!(w, "{reason}: {sid} {pid}").unwrap();
        }
    }
    out
}

#[test]
fn q_1560_map_314_kop_062_server_and_client_cadence() {
    assert_eq!(server_interval(120), 12_000);
    assert_eq!(server_interval(0), 10_000);
    assert_eq!(server_interval(-5), 10_000);
    assert_eq!(server_interval(5), 1_000, "0.1 s floor");
    assert_eq!(server_interval(32_000), 3_200_000, "above the client's 60 s");
    assert_eq!(client_interval(120, 90), 10_800);
    assert_eq!(
        client_interval(120, 0),
        0,
        "51g: percent 0 gives an interval of 0"
    );
    assert_eq!(delay_reading(108, 120, 90), "includes the percent (exact)");
    assert_eq!(delay_reading(119, 125, 95), "includes the percent (rounded)");
    assert_eq!(delay_reading(120, 120, 90), "base delay only");
    assert_eq!(delay_reading(100, 120, 90), "neither");
}

#[test]
fn q_1560_map_251_body_radius() {
    assert!((body_radius(150, 1.2) - 1.8).abs() < 1e-12);
}

#[test]
#[ignore = "Q-1560 report: reads the stock client and server export"]
fn q_1560_report_swing_cadence() {
    if let Some((index, export)) = open_export() {
        emit("swing-cadence.txt", &swing_cadence(&index, &export));
    }
}

#[test]
#[ignore = "Q-1560 report: reads the stock client and server export"]
fn q_1560_report_stop_distance() {
    if let Some((index, export)) = open_export() {
        emit("stop-distance.txt", &stop_distance(&index, &export));
    }
}
