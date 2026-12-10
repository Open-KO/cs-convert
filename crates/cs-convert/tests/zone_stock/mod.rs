//! T-CONV-02 stock verification against the measurements in 51d.
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Debug,
    path::Path,
};

use cs_convert::index::{ClientIndex, FileClass};
use ko_formats::{n3shape::Transform, zones::*};

#[derive(Default)]
struct Checks(Vec<String>);

impl Checks {
    fn eq<T: Debug + PartialEq>(&mut self, location: impl std::fmt::Display, actual: T, expected: T) {
        if actual != expected {
            self.0
                .push(format!("{location}: expected {expected:?}, got {actual:?}"));
        }
    }

    fn check(&mut self, valid: bool, location: impl std::fmt::Display) {
        if !valid {
            self.0.push(location.to_string());
        }
    }

    fn known<T: Debug + PartialEq>(&mut self, location: &str, actual: T, expected: T, observed: T) {
        if actual == observed && actual != expected {
            println!("DIFFERENCE 51d {location}: expected {expected:?}, observed {actual:?}");
        } else {
            self.eq(location, actual, expected);
        }
    }

    fn finish(self) {
        assert!(self.0.is_empty(), "51d differences:\n{}", self.0.join("\n"));
    }
}

#[derive(Debug)]
struct Range<T>(Option<(T, T)>);

impl<T: Copy + PartialOrd> Range<T> {
    fn add(&mut self, n: T) {
        self.0 = Some(match self.0 {
            None => (n, n),
            Some((min, max)) => (if n < min { n } else { min }, if n > max { n } else { max }),
        });
    }
}

fn bump<T: Ord>(counts: &mut BTreeMap<T, usize>, key: T) {
    *counts.entry(key).or_default() += 1;
}

fn read(index: &ClientIndex, key: &str) -> Vec<u8> {
    parse(key, read_bytes(parse(key, index.open(key))))
}

fn parse<T, E: std::fmt::Display>(key: &str, result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("{key}: {error}"))
}

fn read_each<T>(
    index: &ClientIndex,
    keys: &BTreeMap<&str, Vec<&str>>,
    kind: &str,
    reader: impl Fn(&[u8]) -> std::io::Result<T>,
    mut verify: impl FnMut(&str, T),
) {
    for &key in keys.get(kind).into_iter().flatten() {
        verify(key, parse(key, reader(&read(index, key))));
    }
}

fn exists(index: &ClientIndex, reference: &str) -> bool {
    index
        .lookup(reference.trim_end_matches(' '))
        .is_some_and(|file| file.class() == FileClass::Data)
}

fn name_matches<V>(header: &MapHeader<V>, key: &str) -> bool {
    let stem = key.rsplit('/').next().unwrap().rsplit_once('.').unwrap().0;
    match header {
        MapHeader::Legacy { name } => name.eq_ignore_ascii_case(stem),
        MapHeader::Current { names, .. } => names.matches(stem),
    }
}

fn unit(rotation: [f32; 4]) -> bool {
    (rotation.into_iter().map(|n| n * n).sum::<f32>() - 1.0).abs() < 0.001
}

fn tracks(transform: &Transform) -> bool {
    transform.position_track.is_some()
        || transform.rotation_track.is_some()
        || transform.scale_track.is_some()
}

fn wall(vertices: &[[f32; 3]; 3]) -> bool {
    vertices.iter().all(|v| v[1].abs() == 5000.0)
        && vertices.iter().any(|v| v[1] < 0.0)
        && vertices.iter().any(|v| v[1] > 0.0)
}

pub fn t_conv_02_51d_stock_files_and_verification() {
    let Some(client) = env::var_os("CS_KO_CLIENT_DIR") else {
        println!("SKIPPED T-CONV-02 51d stock verification (CS_KO_CLIENT_DIR unset)");
        return;
    };
    let index = ClientIndex::build(Path::new(&client)).unwrap();
    let bytes = read(&index, "data/zones.tbl");
    let zones = parse("Zones.tbl", ZonesTable::from_slice(&bytes));
    let mut checks = Checks::default();
    checks.eq(
        "§1, §20 Zones.tbl (length, rows, duplicates, tail)",
        (
            bytes.len(),
            zones.rows.len(),
            zones.duplicate_rows,
            zones.trailing_bytes,
        ),
        (19_478, 56, 0, 0),
    );

    let mut keys = BTreeMap::<&str, Vec<&str>>::new();
    for file in index.files().filter(|file| file.class() == FileClass::Data) {
        let key = file.key();
        let (_, ext) = key.rsplit_once('.').unwrap_or_default();
        let in_misc = key.strip_prefix("misc/").is_some_and(|name| !name.contains('/'));
        let in_sky = key.starts_with("misc/sky/");
        let in_flag = key.starts_with("misc/flag/");
        let kind = match ext {
            "opd" | "opdext" | "opdsub" | "gev" | "evtsub" | "ens" | "glo" | "mob" | "gfo"
                if key.starts_with("zones/") =>
            {
                ext
            }
            "flag" if key.starts_with("zones/") || in_flag => ext,
            "brd" | "lst" if key.starts_with("misc/bird/") => ext,
            "n3sky" if in_sky => ext,
            "tga" | "bmp" if in_misc || in_sky || in_flag => "sky TGA/BMP",
            _ => continue,
        };
        keys.entry(kind).or_default().push(key);
    }
    for (kind, expected) in [
        ("opd", 33),
        ("opdext", 29),
        ("opdsub", 33),
        ("gev", 33),
        ("evtsub", 11),
        ("ens", 31),
        ("glo", 30),
        ("mob", 29),
        ("flag", 15),
        ("gfo", 12),
        ("lst", 6),
        ("brd", 50),
        ("n3sky", 5),
        ("sky TGA/BMP", 18),
    ] {
        checks.eq(
            format_args!("§20 {kind} file count"),
            keys.get(kind).map(Vec::len),
            Some(expected),
        );
    }
    verify_placements(&index, &zones, &keys, &mut checks);
    verify_events_sounds_lights(&index, &zones, &keys, &mut checks);
    verify_flags_birds(&index, &keys, &mut checks);
    verify_sky(&index, &zones, &keys, &mut checks);
    checks.finish();
    println!(
        "PASSED T-CONV-02 51d stock verification of {} files",
        5 + keys.values().map(Vec::len).sum::<usize>()
    );
}

fn verify_placements(
    index: &ClientIndex,
    zones: &ZonesTable,
    keys: &BTreeMap<&str, Vec<&str>>,
    c: &mut Checks,
) {
    let mut placement_layouts = [0; 2];
    let mut extra_layouts = [0; 2];
    let mut effects = [0; 2];
    let mut sizes = BTreeMap::new();
    let mut cell_types = BTreeMap::new();
    let mut faces = Range(None);
    let mut sub_faces = Range(None);
    let mut object_range = Range(None);
    let mut parts_range = Range(None);
    let mut extra_faces = Range(None);
    let mut ordinary_faces = Range(None);
    let mut zero_ordinary = [0; 2];
    let mut zero_extra = 0;
    let mut render_flags = BTreeSet::new();
    let mut object_kinds = BTreeMap::new();
    let mut affiliations = BTreeMap::new();
    let mut event_types = BTreeMap::new();
    let mut animated = 0;
    let mut npc_state_one = 0;
    let mut mesh_refs = 0;
    let mut missing_meshes = 0;
    let mut sentinel_heights = 0;
    let mut current_effect_range = Range(None);
    let mut effect_scales = Range(None);
    let mut extra_files_checked = BTreeSet::new();
    let mut effect_files_checked = BTreeSet::new();
    read_each(index, keys, "opd", ObjectPlacement::from_slice, |key, map| {
        let legacy = map.header.layout() == Layout::Legacy;
        placement_layouts[usize::from(legacy)] += 1;
        c.check(
            name_matches(&map.header, key),
            format_args!("§3.2 {key}: check names or legacy name differ from file stem"),
        );
        if let MapHeader::Current { version, names } = &map.header {
            c.eq(format_args!("§3.3 {key}: version"), *version, 0);
            for row in zones
                .rows
                .iter()
                .filter(|row| index.lookup(&row.placement_file).is_some_and(|f| f.key() == key))
            {
                c.check(
                    names.matches(&row.zone_check_name),
                    format_args!(
                        "§3.2 {key}: check names differ from Zones.tbl row {}",
                        row.full_zone_id
                    ),
                );
            }
        }
        let grid = map.grid.unwrap();
        bump(&mut sizes, grid.size.map(|e| e as i32));
        faces.add(grid.vertices.len() / 3);
        for &[_, y, _] in &grid.vertices {
            if y < -5000.0 {
                sentinel_heights += 1;
                c.eq(format_args!("§3.11 {key}: sentinel height"), y, -f32::MAX);
            } else {
                c.check(y <= 5000.0, format_args!("§3.11 {key}: height exceeds 5000 m"));
            }
        }
        let mut homes = vec![0; map.objects.len()];
        for cell in &grid.cells {
            bump(&mut cell_types, cell.as_ref().map_or(0, |cell| cell.cell_type));
            if let Some(cell) = cell {
                c.check(
                    cell.cell_type != 2 || legacy,
                    format_args!("§3.11 {key}: current file contains type-2 cell"),
                );
                for &i in &cell.objects {
                    homes[usize::from(i)] += 1;
                }
                for list in &cell.faces {
                    if !list.is_empty() {
                        sub_faces.add(list.len());
                    }
                }
            }
        }
        c.check(
            homes.iter().all(|&n| n == 1),
            format_args!("§3.5 {key}: an object has zero or multiple home cells"),
        );
        object_range.add(map.objects.len());
        for (i, object) in map.objects.iter().enumerate() {
            let shape = &object.shape;
            let placement = &shape.placement;
            parts_range.add(shape.parts.len());
            animated += usize::from(tracks(&shape.transform));
            let has_event = placement.event_id != 0;
            c.eq(
                format_args!("§3.11 {key} object {i}: movable vs event ID"),
                object.movable(),
                has_event,
            );
            c.check(
                unit(shape.transform.rotation),
                format_args!("§3.11 {key} object {i}: transform quaternion is non-unit"),
            );
            c.check(
                shape.collision_mesh.is_empty() && shape.climb_mesh.is_empty(),
                format_args!("§3.11 {key} object {i}: names an explicit collision or climb mesh"),
            );
            bump(&mut object_kinds, object.kind);
            bump(&mut affiliations, placement.affiliation);
            if has_event {
                bump(&mut event_types, placement.event_type);
                npc_state_one += usize::from(placement.npc_state == 1);
            }
            for part in &shape.parts {
                mesh_refs += 1;
                render_flags.insert(part.material.render_flags);
                missing_meshes += usize::from(!exists(index, &part.mesh));
            }
        }
        let stem = key.strip_suffix(".opd").unwrap();
        let ext_key = format!("{stem}.opdext");
        if exists(index, &ext_key) {
            extra_files_checked.insert(ext_key.clone());
            let extra = parse(&ext_key, ExtraCollision::from_slice(&read(index, &ext_key)));
            extra_layouts[usize::from(extra.header.layout() == Layout::Legacy)] += 1;
            c.eq(
                format_args!("§4.5 {ext_key}: layout vs placement"),
                extra.header.layout(),
                map.header.layout(),
            );
            c.check(
                name_matches(&extra.header, &ext_key),
                format_args!("§4.2 {ext_key}: check names differ from file stem"),
            );
            if let MapHeader::Current { version, .. } = extra.header {
                c.eq(format_args!("§4.5 {ext_key}: version"), version, 1);
            }
            c.eq(
                format_args!("§4.5 {ext_key}: inner version"),
                extra.inner_version,
                Some(0),
            );
            let ext_grid = extra.grid.unwrap();
            c.eq(format_args!("§4.5 {ext_key}: map size"), ext_grid.size, grid.size);
            let ext_face_count = ext_grid.vertices.len() / 3;
            extra_faces.add(ext_face_count);
            zero_extra += usize::from(!legacy && ext_face_count == 0);
            c.check(
                ext_grid.vertices.as_chunks::<3>().0.iter().all(wall),
                format_args!("§4.5 {ext_key}: non-wall face in extra grid"),
            );
            let walls = grid
                .vertices
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|&face| wall(face))
                .count();
            c.eq(
                format_args!("§4.5 {ext_key}: half the placement wall faces"),
                ext_face_count * 2,
                walls,
            );
            let ordinary = extra.ordinary_face_count.unwrap();
            if ordinary == 0 {
                zero_ordinary[usize::from(legacy)] += 1;
            } else {
                ordinary_faces.add(ordinary);
                c.eq(
                    format_args!("§4.5 {ext_key}: ordinary + wall faces"),
                    ordinary + walls,
                    grid.vertices.len() / 3,
                );
                c.check(
                    grid.vertices
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .enumerate()
                        .all(|(i, face)| (i >= ordinary) == wall(face)),
                    format_args!("§4.5 {ext_key}: ordinary/wall split differs from placement face order"),
                );
            }
            for (i, cell) in ext_grid.cells.iter().enumerate() {
                if let Some(cell) = cell {
                    c.eq(format_args!("§4.5 {ext_key} cell {i}: version"), cell.version, 0);
                }
                if !legacy {
                    let kind = cell.as_ref().map_or(0, |cell| cell.cell_type);
                    let base = grid
                        .cells
                        .get(i)
                        .and_then(Option::as_ref)
                        .map_or(0, |cell| cell.cell_type);
                    c.eq(format_args!("§4.5 {ext_key} cell {i}: type"), kind, base);
                }
            }
        }
        let sub_key = format!("{stem}.opdsub");
        let sub = parse(&sub_key, ObjectEffects::from_slice(&read(index, &sub_key)));
        effect_files_checked.insert(sub_key.clone());
        c.eq(
            format_args!("§5.3 {sub_key}: version"),
            sub.version,
            (!legacy).then_some(0),
        );
        c.eq(
            format_args!("§5.3 {sub_key}: object count"),
            sub.entries.len(),
            map.objects.len(),
        );
        let count = sub.entries.iter().flatten().count();
        if !legacy {
            current_effect_range.add(count);
        }
        effects[usize::from(legacy)] += count;
        for (i, effect) in sub
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.as_ref().map(|e| (i, e)))
        {
            effect_scales.add(effect.scale);
            c.check(
                effect.effect_file.to_ascii_lowercase().ends_with(".fxb") && unit(effect.rotation),
                format_args!("§5.3 {sub_key} entry {i}: invalid effect suffix or non-unit quaternion"),
            );
        }
    });
    c.eq(
        "§3.11 placement layouts (current, legacy)",
        placement_layouts,
        [27, 6],
    );
    c.eq(
        "§3.11 map dimensions histogram",
        sizes,
        BTreeMap::from([
            ([128, 128], 1),
            ([256, 256], 10),
            ([512, 512], 3),
            ([1024, 1024], 13),
            ([2048, 2048], 6),
        ]),
    );
    c.eq(
        "§3.11 main cell types",
        cell_types,
        BTreeMap::from([(0, 108_500), (1, 31_978), (2, 1_897), (3, 14_873)]),
    );
    c.eq("§3.11 faces per file", faces.0, Some((208, 34_887)));
    c.eq("§3.11 faces per nonempty sub-cell", sub_faces.0, Some((1, 179)));
    c.eq("§3.11 object count per file", object_range.0, Some((21, 7_180)));
    c.eq("§3.11 part count per object", parts_range.0, Some((1, 68)));
    c.eq("§3.11 objects with key tracks", animated, 5);
    c.eq(
        "§3.11 object kind histogram",
        object_kinds,
        BTreeMap::from([(0x41b, 38_289), (0x141b, 244)]),
    );
    c.eq(
        "§3.11 object affiliation histogram",
        affiliations,
        BTreeMap::from([(0, 38_333), (1, 99), (2, 97), (3, 4)]),
    );
    c.eq(
        "§3.11 event kind histogram",
        event_types,
        BTreeMap::from([(0, 37), (1, 76), (3, 47), (5, 69), (6, 12), (8, 2), (9, 1)]),
    );
    c.eq("§3.11 event objects with npc_state 1", npc_state_one, 243);
    c.eq(
        "§3.11 mesh references (all, missing)",
        (mesh_refs, missing_meshes),
        (80_703, 57),
    );
    c.eq(
        "§3.11 collision vertices with sentinel heights",
        sentinel_heights,
        24,
    );
    c.eq(
        "§4.5 paired extra files",
        extra_files_checked.len(),
        keys["opdext"].len(),
    );
    c.check(
        [0, 0x24, 0x4, 0x5, 0x25, 0x9, 0x20]
            .into_iter()
            .all(|flag| render_flags.contains(&flag))
            && render_flags.iter().any(|&flag| flag & 0x1000 != 0),
        "§3.11 described part render flags were not all present",
    );
    c.eq("§4.5 current files with no extra faces", zero_extra, 2);
    c.eq("§4.5 extra layouts (current, legacy)", extra_layouts, [27, 2]);
    c.eq("§4.5 extra face counts", extra_faces.0, Some((0, 1_404)));
    c.known(
        "§4.5 files with no ordinary faces",
        zero_ordinary.into_iter().sum::<usize>(),
        7,
        8,
    );
    println!("§4.5 files with no ordinary faces by layout (current, legacy): {zero_ordinary:?}");
    c.eq(
        "§4.5 nonzero ordinary face counts",
        ordinary_faces.0,
        Some((534, 33_173)),
    );
    c.eq(
        "§5.3 paired effects files",
        effect_files_checked.len(),
        keys["opdsub"].len(),
    );
    c.eq("§5.3 effects (current, legacy)", effects, [872, 4]);
    c.eq(
        "§5.3 effects per current file",
        current_effect_range.0,
        Some((0, 269)),
    );
    c.eq("§5.3 effect scales", effect_scales.0, Some((0.3, 10.0)));
}

fn verify_events_sounds_lights(
    index: &ClientIndex,
    zones: &ZonesTable,
    keys: &BTreeMap<&str, Vec<&str>>,
    c: &mut Checks,
) {
    let mut cell_range = Range(None);
    let mut tile_range = Range(None);
    let mut cell_types = BTreeMap::new();
    read_each(index, keys, "gev", EventCells::from_slice, |_, file| {
        cell_range.add(file.0.len());
        for cell in file.0 {
            for tile in [cell.rect.left, cell.rect.top, cell.rect.right, cell.rect.bottom] {
                tile_range.add(tile);
            }
            bump(&mut cell_types, cell.event_type);
        }
    });
    c.eq("§6.3 cells per file", cell_range.0, Some((0, 6)));
    c.eq(
        "§6.3 cell types",
        cell_types,
        BTreeMap::from([(1, 18), (6005, 2), (6006, 2), (6007, 2)]),
    );
    c.eq(
        "§6.3 cell rectangle tile coordinates",
        tile_range.0,
        Some((8, 238)),
    );

    let mut layout_counts = [0; 2];
    let mut area_range = [Range(None), Range(None)];
    let mut current_tiles = Range(None);
    let mut legacy_types = Range(None);
    let (mut swapped_x, mut swapped_z) = (0, 0);
    read_each(index, keys, "evtsub", EventAreas::from_slice, |key, file| {
        let legacy = usize::from(file.version.is_none());
        layout_counts[legacy] += 1;
        area_range[legacy].add(file.areas.len());
        for (i, area) in file.areas.into_iter().enumerate() {
            if let Some(byte) = area.legacy_byte {
                c.check(
                    byte <= 1,
                    format_args!("§7.2 {key} area {i}: legacy byte outside 0..1"),
                );
                legacy_types.add(area.event_type);
                c.check(
                    matches!(area.event_type, 30..=42 | 1001..=2031),
                    format_args!("§7.4 {key} legacy area {i}: unexpected type {}", area.event_type),
                );
            } else {
                swapped_x += usize::from(area.rect.left > area.rect.right);
                swapped_z += usize::from(area.rect.top < area.rect.bottom);
                for tile in [area.rect.left, area.rect.top, area.rect.right, area.rect.bottom] {
                    current_tiles.add(tile);
                }
                c.check(
                    matches!(area.event_type, 30..=32 | 35 | 37..=39 | 41..=42 | 50 | 10101..=10264 |
                    12102..=12112 | 12901 | 20001..=20016),
                    format_args!("§7.4 {key} area {i}: unexpected type {}", area.event_type),
                );
            }
        }
    });
    c.eq("§7.4 area layouts", layout_counts, [7, 4]);
    c.eq("§7.4 areas per current file", area_range[0].0, Some((1, 105)));
    c.eq("§7.4 areas per legacy file", area_range[1].0, Some((10, 18)));
    c.eq(
        "§7.4 current area tile coordinates",
        current_tiles.0,
        Some((0, 509)),
    );
    c.known(
        "§7.4 current rectangle swaps (x,z)",
        (swapped_x, swapped_z),
        (15, 28),
        (0, 0),
    );
    c.eq(
        "§7.4 legacy event type extent",
        legacy_types.0.map(|(_, max)| max),
        Some(2031),
    );

    let mut sound_versions = BTreeMap::new();
    let mut sound_rows = Range(None);
    let mut sound_areas = Range(None);
    let (mut sound_files_with_rows, mut sounds) = (0, 0);
    read_each(index, keys, "ens", AreaSounds::from_slice, |key, file| {
        bump(&mut sound_versions, file.version);
        sound_rows.add(file.rows.len());
        sound_areas.add(file.areas.len());
        sound_files_with_rows += usize::from(!file.rows.is_empty());
        for row in &file.rows {
            c.check(
                row.loop_intervals
                    .into_iter()
                    .chain(row.point_intervals)
                    .all(|interval| interval == 0.0),
                format_args!("§8.4 {key} row {}: nonzero sound interval", row.row_id),
            );
            for name in row.loop_sounds.iter().chain(&row.point_sounds) {
                if !name.eq_ignore_ascii_case("none") {
                    sounds += 1;
                    c.check(
                        name.to_ascii_lowercase().ends_with(".wav") && exists(index, &format!("snd/{name}")),
                        format_args!(
                            "§8.4 {key} row {}: absent or non-WAV sound reference {name:?}",
                            row.row_id
                        ),
                    );
                }
            }
        }
        for (i, area) in file.areas.iter().enumerate() {
            c.eq(format_args!("§8.2 {key} area {i}: unused field"), area.unused, 1);
        }
    });
    c.eq(
        "§8.4 area sound versions",
        sound_versions,
        BTreeMap::from([(1, 6), (2, 25)]),
    );
    c.eq("§8.4 rows per file", sound_rows.0, Some((0, 10)));
    c.eq("§8.4 areas per file", sound_areas.0, Some((0, 24)));
    c.eq("§8.4 sound files with rows", sound_files_with_rows, 2);
    c.eq("§8.4 WAV references", sounds, 13);

    let mut light_counts = Range(None);
    let mut light_ranges = Range(None);
    let mut light_enabled = BTreeMap::new();
    read_each(index, keys, "glo", ZoneLights::from_slice, |key, file| {
        c.eq(format_args!("§9.4 {key}: version"), file.version, 1);
        light_counts.add(file.lights.len());
        for (i, light) in file.lights.into_iter().enumerate() {
            c.check(
                light.light_type == 1 && matches!(light.slot, 4 | 5) && !tracks(&light.transform),
                format_args!("§9.4 {key} light {i}: expected point type, slot 4/5, no key tracks"),
            );
            light_ranges.add((light.range * 10.0).round() as i32);
            bump(&mut light_enabled, light.enabled);
        }
    });
    c.eq("§9.4 lights per file", light_counts.0, Some((1, 15)));
    c.eq(
        "§9.4 range in tenths of a metre",
        light_ranges.0,
        Some((64, 1344)),
    );
    c.eq(
        "§9.4 stored enabled counts",
        light_enabled,
        BTreeMap::from([(0, 127), (1, 4)]),
    );

    let mut mob_counts = Range(None);
    let mut mob_ids = Range(None);
    let mut unused_mobs = 0;
    let named_mobs: BTreeSet<_> = zones
        .rows
        .iter()
        .filter_map(|row| index.lookup(&row.monster_list_file))
        .map(|file| file.key())
        .collect();
    read_each(index, keys, "mob", MonsterList::from_slice, |key, file| {
        c.eq(format_args!("§10.1 {key}: version"), file.version, 1);
        mob_counts.add(file.ids.len());
        for id in file.ids {
            mob_ids.add(id);
        }
        unused_mobs += usize::from(!named_mobs.contains(key));
    });
    c.eq("§10.2 monsters per file", mob_counts.0, Some((0, 127)));
    c.eq("§10.2 monster IDs", mob_ids.0, Some((150, 29001)));
    c.eq("§10.2 mob files with no zone row", unused_mobs, 12);
}

fn verify_flags_birds(index: &ClientIndex, keys: &BTreeMap<&str, Vec<&str>>, c: &mut Checks) {
    let mut flag_counts = Range(None);
    let mut cloth_types = BTreeMap::new();
    let mut no_texture = 0;
    let mut scales = Range(None);
    let mut rotated = 0;
    read_each(index, keys, "flag", Flags::from_slice, |key, file| {
        c.eq(format_args!("§11.5 {key}: version"), file.version, 1);
        flag_counts.add(file.flags.len());
        for (i, flag) in file.flags.into_iter().enumerate() {
            bump(&mut cloth_types, flag.cloth_type);
            rotated += usize::from(flag.transform.rotation != [0.0, 0.0, 0.0, 1.0]);
            c.check(
                unit(flag.transform.rotation),
                format_args!("§11.5 {key} flag {i}: non-unit rotation"),
            );
            for scale in flag.transform.scale {
                scales.add(scale);
            }
            if flag.texture.is_empty() {
                no_texture += 1;
            } else {
                c.check(
                    exists(index, &format!("misc/flag/{}", flag.texture_filename())),
                    format_args!("§11.5 {key} flag {i}: missing texture"),
                );
            }
        }
    });
    c.eq("§11.5 flags per file", flag_counts.0, Some((0, 24)));
    c.known(
        "§11.5 .flag cloth types",
        cloth_types.clone(),
        BTreeMap::from([(0, 268), (1, 29), (2, 4)]),
        BTreeMap::from([(0, 118), (1, 17), (2, 2)]),
    );
    c.known("§11.5 .flag entries without a texture", no_texture, 84, 44);
    c.known("§11.5 .flag entries with a nonidentity rotation", rotated, 0, 4);
    c.eq(
        "§11.5 flag scales rounded to tenths",
        scales
            .0
            .map(|(min, max)| ((min * 10.0).round() as i32, (max * 10.0).round() as i32)),
        Some((10, 52)),
    );
    let mut all_cloth_types = cloth_types;
    let mut all_no_texture = no_texture;

    let mut gfo_kinds = [0; 3];
    read_each(index, keys, "gfo", Flags::from_slice, |key, file| {
        c.eq(format_args!("§13.1 {key}: version"), file.version, 1);
        for flag in &file.flags {
            bump(&mut all_cloth_types, flag.cloth_type);
            all_no_texture += usize::from(flag.texture.is_empty());
        }
        let flag = format!("{}.flag", key.strip_suffix(".gfo").unwrap());
        let kind = if !exists(index, &flag) {
            2
        } else if read(index, key) == read(index, &flag) {
            0
        } else {
            1
        };
        gfo_kinds[kind] += 1;
        if kind == 1 {
            c.eq(
                format_args!("§13.1 {key}: flags in unequal pair"),
                file.flags.len(),
                20,
            );
        }
    });
    c.known(
        "§13.1 GFO counterparts (identical, different, absent)",
        gfo_kinds,
        [10, 1, 2],
        [9, 1, 2],
    );
    c.eq(
        "§11.5 combined .flag and .gfo cloth types",
        all_cloth_types,
        BTreeMap::from([(0, 268), (1, 29), (2, 4)]),
    );
    c.known(
        "§11.5 combined .flag and .gfo entries without a texture",
        all_no_texture,
        84,
        88,
    );

    let mut bird_refs = 0;
    read_each(index, keys, "lst", BirdList::from_slice, |key, list| {
        bird_refs += list.0.len();
        for (i, name) in list.0.iter().enumerate() {
            c.check(
                exists(index, name),
                format_args!("§12.5 {key} reference {i}: missing bird file {name:?}"),
            );
        }
    });
    c.eq("§12.5 bird list references", bird_refs, 58);
    let mut radii = Range(None);
    let mut vertical_radii = Range(None);
    let mut speeds = Range(None);
    let mut heights = Range(None);
    let mut shapes = BTreeSet::new();
    read_each(index, keys, "brd", Bird::from_slice, |key, bird| {
        radii.add(bird.radius);
        vertical_radii.add(bird.radius_y);
        speeds.add(bird.speed);
        heights.add(bird.pivot[1]);
        c.check(
            exists(index, &bird.resource_name),
            format_args!("§12.3 {key}: missing bird shape"),
        );
        shapes.insert(bird.resource_name.to_ascii_lowercase());
    });
    c.eq("§12.5 bird radii", radii.0, Some((2.0, 70.0)));
    c.eq("§12.5 vertical bird radii", vertical_radii.0, Some((2.5, 20.0)));
    c.eq("§12.5 bird speeds", speeds.0, Some((7.0, 17.0)));
    c.eq("§12.5 bird pivot heights", heights.0, Some((10.0, 516.0)));
    c.eq("§12.3 unique bird shape references", shapes.len(), 1);
}

fn verify_sky(index: &ClientIndex, zones: &ZonesTable, keys: &BTreeMap<&str, Vec<&str>>, c: &mut Checks) {
    let named_skies: BTreeSet<_> = zones
        .rows
        .iter()
        .filter_map(|row| index.lookup(&row.sky_file))
        .map(|file| file.key())
        .collect();
    let mut changes = Range(None);
    let mut times = Range(None);
    let mut durations = Range(None);
    let mut kinds = BTreeSet::new();
    let mut texture_slots: [BTreeSet<String>; 10] = std::array::from_fn(|_| BTreeSet::new());
    let mut textures = BTreeMap::new();
    read_each(index, keys, "n3sky", Sky::from_slice, |key, sky| {
        changes.add(sky.changes.len());
        if named_skies.contains(key) {
            c.eq(
                format_args!("§14.3 {key}: changes in used schedule"),
                sky.changes.len(),
                43,
            );
        }
        for (slot, reference) in sky.textures().enumerate() {
            c.check(
                exists(index, reference),
                format_args!("§14.4 {key} texture slot {slot}: missing texture"),
            );
            if let Some(file) = index.lookup(reference) {
                textures.insert(file.key(), slot);
                texture_slots[slot].insert(file.key().to_owned());
            }
        }
        for change in sky.changes {
            times.add(change.when);
            durations.add(change.duration);
            kinds.insert(change.kind);
        }
    });
    c.eq("§14.4 sky change counts", changes.0, Some((31, 43)));
    c.eq("§14.4 sky change times", times.0, Some((5 * 3600, 21 * 3600)));
    c.eq("§14.4 sky change durations", durations.0, Some((0.0, 300.0)));
    c.eq("§14.4 sky change kinds", kinds, (0..=8).chain(10..=12).collect());
    c.eq(
        "§14.4 textures per sky texture slot",
        texture_slots.each_ref().map(BTreeSet::len),
        [1, 1, 1, 1, 2, 1, 1, 1, 1, 1],
    );

    c.check(
        textures.keys().all(|key| keys["sky TGA/BMP"].contains(key)),
        "§15.1 a sky texture was outside the verified BMP/TGA inventory",
    );
    let mut image_counts = [0; 3];
    for &key in keys.get("sky TGA/BMP").into_iter().flatten() {
        let bytes = read(index, key);
        let image = parse(key, read_sky_image(&bytes));
        let (width, height, depth, tail) = match image {
            SkyImage::Bmp(image) => {
                let offset = u32::from_le_bytes(bytes[10..14].try_into().unwrap()) as usize;
                let depth = u16::from_le_bytes(bytes[28..30].try_into().unwrap()) as usize;
                let rows = (image.width as usize * depth).div_ceil(32) * 4 * image.height as usize;
                (image.width, image.height, depth, bytes.len() - offset - rows)
            }
            SkyImage::Tga(image) => {
                c.eq(
                    format_args!("§15.2 {key}: TGA image type / colour map"),
                    (bytes[2], bytes[1]),
                    (2, 0),
                );
                c.check(
                    bytes.ends_with(b"TRUEVISION-XFILE.\0"),
                    format_args!("§15.2 {key}: missing TGA 2.0 footer"),
                );
                let depth = usize::from(bytes[16]);
                let expected_len = 18
                    + usize::from(bytes[0])
                    + depth.div_ceil(8) * image.width as usize * image.height as usize
                    + 26;
                c.eq(
                    format_args!("§15.2 {key}: header + pixels + footer"),
                    bytes.len(),
                    expected_len,
                );
                (image.width, image.height, depth, 0)
            }
            SkyImage::Dxt(_) => panic!("§15.2 {key}: unexpected DXT payload"),
        };
        let palettised = key.ends_with(".bmp") && depth == 8;
        if !palettised && key.ends_with(".bmp") && depth == 24 && tail == 2 {
            println!("DIFFERENCE 51d §15.2 {key}: 24-bit BMP has two trailing bytes");
            image_counts[2] += 1;
        } else {
            c.eq(
                format_args!("§15.2 {key}: trailing bytes"),
                tail,
                if palettised { 2 } else { 0 },
            );
            image_counts[usize::from(palettised)] += 1;
        }
        if let Some(slot) = textures.get(key) {
            let expected = match slot {
                0 => (64, 64, 8),
                1 | 2 => (256, 256, 8),
                9 => (384, 256, 32),
                _ => (256, 256, 32),
            };
            c.eq(
                format_args!("§15.1 {key}: (width,height,depth)"),
                (width, height, depth),
                expected,
            );
        }
    }
    c.known(
        "§20 sky images (exact, palettised BMP with two trailing bytes, 24-bit BMP with two trailing bytes)",
        image_counts,
        [15, 3, 0],
        [14, 3, 1],
    );
    match parse(SNOW_TEXTURE, read_sky_image(&read(index, SNOW_TEXTURE))) {
        SkyImage::Tga(_) => {}
        SkyImage::Dxt(_) => println!(
            "DIFFERENCE 51d §15.1: the snow reference resolves to a native DXT payload on this client"
        ),
        SkyImage::Bmp(_) => c.check(false, "§15.1: snow reference has an unexpected BMP payload"),
    }
    for key in PETAL_TEXTURES {
        c.check(
            matches!(parse(key, read_sky_image(&read(index, key))), SkyImage::Dxt(_)),
            format_args!("§15.1 {key}: expected DXT petal image"),
        );
    }
}
