//! NQP-032A (Q-2488, MAP-198F `warp_list`): `warp_looks`, a warp destination's picture and level range, from the
//! look's own warp table. A package warp's English name is matched with the table's by name, outer spaces and case
//! not counting; the few names the two spell differently are kept here as hashes only, so no place name is written
//! into the converter.

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};
use toml::{Table, Value};

use crate::{asset::ValidatedAsset, index::ClientIndex, plugin::FormatResult, writer::Package};

/// The look's warp table: id, name, low level, high level, picture, text.
pub(super) const WARP_TABLE: &str = "data/warpinfo.tbl";
/// The table the engine reads (NQP-032A).
pub(super) const WARP_LOOKS_FILE: &str = "tables/warp_looks.toml";
/// Q-2488: the warp list's levels line, which the 26xx program words (`program_text`), and the strings file it goes in.
pub(super) const LEVELS: &str = "warp.levels";
/// Q-2521: the levels line's wording, as MAP-198F gives it, for a 26xx program whose text a byte scan cannot read.
pub(super) const LEVELS_TEXT: &str = "lv{low}  ~  lv{high}";
pub(super) const WARP_STRINGS: &str = "strings/en/warp.toml";
/// Where the package's warp names and notices are.
const STRINGS: &str = "strings/en/ko.toml";
/// The zones' server files, whose `[[warp]]` rows carry the name, the notice and the destination.
const ZONE_SUFFIX: &str = ".cszsrv";

/// The names the package spells otherwise than the look's table, as the SHA-256 of the name trimmed and in lower
/// case: the package's, the table's, and the destination zones the pair holds for (none: all).
const SPELLINGS: [(&str, &str, &[u16]); 4] = [
    (
        "753925da67ba3c1efe50cd676be7370f89defec1e785b405d374f0e13708d2fc",
        "65e87c932f82ad283b835372c16ada8f56ea85bd07e3695aa2a2c7d50de7d30f",
        &[],
    ),
    (
        "fe7e8d61b1813fdc147fbc66d803f93450ca902603e652b66510bc34ccf0fba8",
        "84884c51c5eac4c6c436611536d0461c0aa792d31f404cce3c00900747eed95e",
        &[],
    ),
    (
        "aa663fd900c73555bfdb3976caf7c97e0e869079f75f3d6572fba7412f885b20",
        "e790d56dd33686f47f51a324f56d5c54e6ae48de88df3d882218bc6f8bed4f2b",
        &[],
    ),
    // Only for a warp into nation 2's lands.
    (
        "54988b7bee52243fbff08fe2b4bb5ecb9098d319fdccd7f265fbdd831f607c38",
        "62e3816d6f6c1cb6d1a6ede7371818949d3492e234d39b5da1a2bcc4102b8ef9",
        NATION_LANDS[1].1,
    ),
];

/// Where rows of one name differ by picture, the destination decides: each nation's lands and the stem prefix of
/// its pictures.
const NATION_LANDS: [(&str, &[u16]); 2] = [("ka_", &[10, 110]), ("el_", &[20, 120])];

/// One row of the look's warp table.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Look {
    pub(super) name: String,
    pub(super) levels: Option<[u16; 2]>,
    pub(super) picture: String,
}

/// One warp of the package.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Warp {
    pub(super) zone: String,
    pub(super) id: i64,
    pub(super) name_id: String,
    pub(super) to_zone: u16,
}

fn digest(text: &str) -> String {
    Sha256::digest(text.trim().to_ascii_lowercase().as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The look's warp table's rows, in id order: those with a name and a picture.
pub(super) fn looks(table: &ko_formats::tbl::Table) -> Vec<Look> {
    use ko_formats::tbl::Cell;
    let level = |cell: &Cell| match cell {
        Cell::I16(value) => u16::try_from(*value).ok(),
        Cell::U16(value) => Some(*value),
        Cell::U8(value) => Some(u16::from(*value)),
        Cell::U32(value) => u16::try_from(*value).ok(),
        Cell::I32(value) => u16::try_from(*value).ok(),
        _ => None,
    };
    let text = |cell: &Cell| {
        cell.string_bytes()
            .filter(|bytes| bytes.is_ascii())
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
    };
    table
        .rows
        .values()
        .filter(|row| row.len() >= 5)
        .filter_map(|row| {
            let levels = level(&row[2]).zip(level(&row[3])).map(|(low, high)| [low, high]);
            Some(Look {
                name: text(&row[1]).filter(|name| !name.trim().is_empty())?,
                levels,
                picture: text(&row[4]).filter(|picture| !picture.trim().is_empty())?,
            })
        })
        .collect()
}

/// The package's warps that have a name, in zone and id order.
pub(super) fn warps(package: &Package) -> FormatResult<Vec<Warp>> {
    let files: Vec<String> = package
        .ids()
        .map(|id| id.as_str().to_owned())
        .filter(|id| id.starts_with("zones/") && id.ends_with(ZONE_SUFFIX))
        .collect();
    let mut warps = Vec::new();
    for file in files {
        let asset = package.peek(&file).ok_or("a listed asset is missing")?;
        let zone = file.trim_start_matches("zones/").trim_end_matches(ZONE_SUFFIX);
        warps.extend(warps_in(zone, &toml::from_slice(&asset.bytes)?));
    }
    Ok(warps)
}

/// A zone server file's `[[warp]]` rows that have a name.
fn warps_in(zone: &str, doc: &Table) -> Vec<Warp> {
    doc.get("warp")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|warp| {
            Some(Warp {
                zone: zone.to_owned(),
                id: warp.get("id").and_then(Value::as_integer)?,
                name_id: warp.get("name").and_then(Value::as_str)?.to_owned(),
                to_zone: warp
                    .get("to_zone")
                    .and_then(Value::as_integer)
                    .and_then(|zone| u16::try_from(zone).ok())?,
            })
        })
        .collect()
}

/// The first level a notice names: "Level N", in any case.
pub(super) fn notice_level(notice: &str) -> Option<u16> {
    let lower = notice.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(at) = rest.find("level") {
        let after = rest[at + "level".len()..].trim_start();
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(level) = digits.parse() {
            return Some(level);
        }
        rest = &rest[at + "level".len()..];
    }
    None
}

/// The look's row for a warp's English name: the rows of its name (or the table's spelling of it), and among rows that
/// differ by picture the one of the destination's nation, else the first.
pub(super) fn look_for<'a>(looks: &'a [Look], name: &str, to_zone: u16) -> Option<&'a Look> {
    let mut wanted = digest(name);
    if let Some((_, table, _)) = SPELLINGS
        .iter()
        .find(|(package, _, zones)| *package == wanted && (zones.is_empty() || zones.contains(&to_zone)))
    {
        wanted = (*table).to_owned();
    }
    let rows: Vec<&Look> = looks.iter().filter(|look| digest(&look.name) == wanted).collect();
    let nation = NATION_LANDS
        .iter()
        .find(|(_, zones)| zones.contains(&to_zone))
        .map(|(prefix, _)| *prefix);
    nation
        .and_then(|prefix| {
            rows.iter()
                .find(|look| stem(&look.picture).starts_with(prefix))
                .copied()
        })
        .or_else(|| rows.first().copied())
}

fn stem(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase()
}

/// What [`prepare`] made: the rows, and the warps without one, as `zone/warp`.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Made {
    pub(super) rows: usize,
    pub(super) unmatched: Vec<String>,
}

/// The rows of `warp_looks` for `warps`, whose names and notices `strings` holds.
pub(super) fn rows(
    looks: &[Look],
    warps: &[Warp],
    strings: &Table,
    picture_of: impl Fn(&str) -> Option<String>,
) -> (Vec<Value>, Vec<String>) {
    let mut rows = BTreeMap::new();
    let mut unmatched = Vec::new();
    for warp in warps {
        let text = |id: &str| strings.get(id).and_then(Value::as_str).unwrap_or("");
        let Some(look) = look_for(looks, text(&warp.name_id), warp.to_zone) else {
            unmatched.push(format!("{}/{}", warp.zone, warp.id));
            continue;
        };
        let notice_id = warp
            .name_id
            .strip_suffix(".name")
            .map(|stem| format!("{stem}.notice"));
        let mut row = Table::from_iter([("name".to_owned(), Value::String(warp.name_id.clone()))]);
        if let Some(picture) = picture_of(&look.picture) {
            row.insert("picture".into(), Value::String(picture));
        }
        if let Some([low, high]) = look.levels {
            let low = notice_id
                .as_deref()
                .map(text)
                .and_then(notice_level)
                .unwrap_or(low);
            row.insert(
                "levels".into(),
                Value::Array(vec![i64::from(low).into(), i64::from(high).into()]),
            );
        }
        rows.insert(warp.name_id.clone(), Value::Table(row));
    }
    (rows.into_values().collect(), unmatched)
}

/// MAP-198F (Q-2488): writes `warp_looks` from the look's warp table, unless the package has it already or the client
/// has no such table. A picture is the converted file, where the package has it.
pub(super) fn prepare(index: &ClientIndex, package: &mut Package) -> FormatResult<Option<Made>> {
    if package.peek(WARP_LOOKS_FILE).is_some() || index.lookup(WARP_TABLE).is_none() {
        return Ok(None);
    }
    let table = ko_formats::tbl::Table::read(index.open(WARP_TABLE)?)?;
    let looks = looks(&table);
    let warps = warps(package)?;
    let strings: Table = match package.peek(STRINGS) {
        Some(asset) => toml::from_slice(&asset.bytes)?,
        None => Table::new(),
    };
    let picture_of = |path: &str| {
        crate::asset::with_extension(path, "ktx2")
            .ok()
            .map(|id| id.as_str().to_owned())
            .filter(|id| package.peek(id).is_some())
    };
    let (rows, unmatched) = rows(&looks, &warps, &strings, picture_of);
    let made = Made {
        rows: rows.len(),
        unmatched,
    };
    package.add(vec![ValidatedAsset::toml(
        WARP_LOOKS_FILE,
        cs_pack_core::AssetKind::Table,
        cs_pack_core::Role::Client,
        &Table::from_iter([("row".to_owned(), Value::Array(rows))]),
    )?])?;
    Ok(Some(made))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(name: &str, levels: [u16; 2], picture: &str) -> Look {
        Look {
            name: name.into(),
            levels: Some(levels),
            picture: picture.into(),
        }
    }

    fn warp(zone: &str, id: i64, to_zone: u16) -> Warp {
        Warp {
            zone: zone.into(),
            id,
            name_id: format!("ko.warp.{zone}.{id}.name"),
            to_zone,
        }
    }

    /// Q-2488: the match is by name without outer spaces or case; rows that differ by picture go by the destination's
    /// nation; a notice's "Level N" is the low level; a name the table doesn't know is listed.
    #[test]
    fn q2488_warp_looks_rows() {
        let looks = [
            look("Gate Field", [35, 83], "npcimg\\ka_gate.dxt"),
            look("Gate Field", [35, 83], "npcimg\\el_gate.dxt"),
            look("Stone Hill", [70, 83], "npcimg\\hill.dxt"),
        ];
        let warps = [
            warp("1", 1, 110),
            warp("1", 2, 120),
            warp("2", 3, 300),
            warp("2", 4, 300),
        ];
        let strings: Table = toml::from_str(
            "'ko.warp.1.1.name' = ' gate field '\n'ko.warp.1.2.name' = 'GATE FIELD'\n\
             'ko.warp.2.3.name' = 'Stone Hill'\n'ko.warp.2.3.notice' = 'From level 60 on.'\n\
             'ko.warp.2.4.name' = 'Nowhere'\n",
        )
        .unwrap();
        let (rows, unmatched) = rows(&looks, &warps, &strings, |path| Some(stem(path)));
        assert_eq!(unmatched, ["2/4"]);
        let pictures: Vec<&str> = rows.iter().filter_map(|row| row["picture"].as_str()).collect();
        assert_eq!(pictures, ["ka_gate.dxt", "el_gate.dxt", "hill.dxt"]);
        let levels: Vec<Vec<i64>> = rows
            .iter()
            .map(|row| {
                row["levels"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(Value::as_integer)
                    .collect()
            })
            .collect();
        assert_eq!(levels, [vec![35, 83], vec![35, 83], vec![60, 83]]);
        let (rows, _) = rows_without_pictures(&looks, &warps, &strings);
        assert!(rows.iter().all(|row| row.get("picture").is_none()));
    }

    fn rows_without_pictures(looks: &[Look], warps: &[Warp], strings: &Table) -> (Vec<Value>, Vec<String>) {
        rows(looks, warps, strings, |_| None)
    }

    /// Q-2488: the warps are a zone server file's `[[warp]]` rows; those without a name are not counted.
    #[test]
    fn q2488_package_warps() {
        let doc: Table = toml::from_str(
            "format = 1\n[[warp]]\nid = 5\nname = 'ko.warp.7.5.name'\nto_zone = 110\n[[warp]]\nid = 6\nto_zone = 1\n",
        )
        .unwrap();
        assert_eq!(warps_in("7", &doc), [warp("7", 5, 110)]);
        assert!(warps(&Package::default()).unwrap().is_empty());
    }

    /// Q-2488: a spelling pair holds only for its destinations, and the hashes are of trimmed, lower-case names.
    #[test]
    fn q2488_spellings_by_hash() {
        assert_eq!(digest(" AbC "), digest("abc"));
        for (package, table, _) in SPELLINGS {
            assert_eq!((package.len(), table.len()), (64, 64));
            assert_ne!(package, table);
        }
        assert_eq!(SPELLINGS[3].2, [20, 120]);
        assert_eq!(notice_level("Levels: none, then LEVEL 45 and level 50"), Some(45));
        assert_eq!(notice_level("no levels here"), None);
        // Q-2521: the levels line names both of the engine's placeholders.
        assert!(LEVELS_TEXT.contains("{low}") && LEVELS_TEXT.contains("{high}"));
    }
}
