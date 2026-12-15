//! CONV-056 (Q-1854) on real clients: a character preview converts through the studio's preview path, headless, and
//! its clip table is what the character names. Each test skips, saying so, without its client folder:
//! `CS_KO_CLIENT_DIR` (the 1534 client) or `CS_KO_CLIENTS_DIR` (a folder of client folders, `<version>/client`).
//! Only asset IDs, counts and times are printed, never the clients' text.

use std::{
    io::Write,
    path::{Path, PathBuf},
    time::Instant,
};

use cs_convert::studio::{
    Cancel, SourceKind, Studio, Workspace,
    preview::{self, CharacterClips, PreviewRequest},
};
use cs_viewer::Subject;

fn skip(why: &str) {
    writeln!(std::io::stdout().lock(), "SKIPPED {why}").unwrap();
}

/// Scans `client` in a new studio and converts the preview of its entry `name` as the window's worker does: the
/// package converts and opens for the viewport. Returns the character's clips.
fn character_preview(client: &Path, name: &str) -> CharacterClips {
    let temp = tempfile::tempdir().unwrap();
    let mut studio = Studio::open(Workspace::open(&temp.path().join("workspace")).unwrap());
    let registry = cs_convert::stock_registry().unwrap();
    let id = studio.add_source(SourceKind::Client, client).unwrap();
    studio.scan(&registry, &mut |_| {}, &Cancel::default()).unwrap();
    studio.choose_client(&id).unwrap();
    let index = studio.index();
    let entry = index
        .entries()
        .iter()
        .find(|entry| entry.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| panic!("no index entry {name}"));
    let request = PreviewRequest::for_entry(&studio, entry).unwrap();
    let started = Instant::now();
    let converted = preview::convert(&registry, studio.workspace(), &request);
    let converted_in = started.elapsed();
    assert_eq!(converted.code, 0, "{:?}", converted.report);
    assert!(converted.shown(), "{:?}", converted.subject);
    let started = Instant::now();
    preview::open_package(converted.package.as_deref().unwrap(), &mut Vec::new()).unwrap();
    let clips = converted.clips.unwrap();
    writeln!(
        std::io::stdout().lock(),
        "{name}: converted in {converted_in:?}, opened in {:?}, {} clips",
        started.elapsed(),
        clips.count
    )
    .unwrap();
    clips
}

/// The 1534 client's character with an animation table previews with its clips.
#[test]
fn q_1854_a_1534_character_previews_with_its_clips() {
    let Some(client) = std::env::var_os("CS_KO_CLIENT_DIR").map(PathBuf::from) else {
        return skip("Q-1854 1534 character preview (CS_KO_CLIENT_DIR)");
    };
    let clips = character_preview(&client, "chr/npc_patric_upc.n3chr");
    assert!(clips.count > 0);
    assert_eq!(clips.note, None);
}

/// The 1097 client's `mob_dun_trol.n3chr` names no animation table: its file's animation reference is empty (the
/// `.n3anim` of the same name beside it is named by no character, and its monster looks row names another one, in a
/// looks table layout the converter does not read). The preview therefore converts it rigid (MAP-068) and says why,
/// beside the rest pose, rather than waiting silently.
#[test]
fn q_1854_a_1097_character_without_an_animation_table_previews_at_rest_with_a_note() {
    let Some(client) = std::env::var_os("CS_KO_CLIENTS_DIR")
        .map(|dir| PathBuf::from(dir).join("1097/client"))
        .filter(|dir| dir.is_dir())
    else {
        return skip("Q-1854 1097 character preview (CS_KO_CLIENTS_DIR/1097/client)");
    };
    let clips = character_preview(&client, "chr/mob_dun_trol.n3chr");
    assert_eq!(clips.count, 0);
    let note = clips.note.unwrap();
    assert!(note.contains("names no animation table"), "{note}");
}

/// CONV-056: a 1534 part a character file names previews alone on that character.
#[test]
fn conv_056_a_1534_part_previews_on_a_character_that_wears_it() {
    let Some(client) = std::env::var_os("CS_KO_CLIENT_DIR").map(PathBuf::from) else {
        return skip("CONV-056 1534 part preview (CS_KO_CLIENT_DIR)");
    };
    let temp = tempfile::tempdir().unwrap();
    let mut studio = Studio::open(Workspace::open(&temp.path().join("workspace")).unwrap());
    let registry = cs_convert::stock_registry().unwrap();
    let id = studio.add_source(SourceKind::Client, &client).unwrap();
    studio.scan(&registry, &mut |_| {}, &Cancel::default()).unwrap();
    studio.choose_client(&id).unwrap();
    let index = studio.index();
    let name = "item/npc_patric_upc_helmat.n3cpart";
    let entry = index
        .entries()
        .iter()
        .find(|entry| entry.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| panic!("no index entry {name}"));
    let request = PreviewRequest::for_entry(&studio, entry).unwrap();
    let started = Instant::now();
    let converted = preview::convert(&registry, studio.workspace(), &request);
    assert!(
        converted.shown(),
        "{:?} {:?}",
        converted.subject,
        converted.report
    );
    let Ok(Subject::Character(look)) = &converted.subject else {
        panic!("{:?}", converted.subject);
    };
    assert!(look.parts.iter().all(|(_, part)| part.is_none()));
    preview::open_package(converted.package.as_deref().unwrap(), &mut Vec::new()).unwrap();
    writeln!(
        std::io::stdout().lock(),
        "{name}: on {}, {} other part slots emptied, converted and opened in {:?}",
        converted.worn_by.as_deref().unwrap_or_default(),
        look.parts.len(),
        started.elapsed()
    )
    .unwrap();
}

/// CONV-056: a 1534 zone preview holds the environment its zone names, and opens as the viewer opens a package, with
/// its profile.
#[test]
fn conv_056_a_1534_zone_preview_has_its_environment() {
    let Some(client) = std::env::var_os("CS_KO_CLIENT_DIR").map(PathBuf::from) else {
        return skip("CONV-056 1534 zone preview (CS_KO_CLIENT_DIR)");
    };
    let temp = tempfile::tempdir().unwrap();
    let mut studio = Studio::open(Workspace::open(&temp.path().join("workspace")).unwrap());
    let registry = cs_convert::stock_registry().unwrap();
    let id = studio.add_source(SourceKind::Client, &client).unwrap();
    studio.scan(&registry, &mut |_| {}, &Cancel::default()).unwrap();
    studio.choose_client(&id).unwrap();
    let request = PreviewRequest::for_feature(&studio, "zones").unwrap();
    let started = Instant::now();
    let converted = preview::convert(&registry, studio.workspace(), &request);
    assert!(
        converted.shown(),
        "{:?} {:?}",
        converted.subject,
        converted.report
    );
    let Ok(Subject::Zone { id, .. }) = &converted.subject else {
        panic!("{:?}", converted.subject);
    };
    let package = converted.package.as_deref().unwrap();
    let config = preview::open_package(package, &mut Vec::new()).unwrap();
    let zones: toml::Table =
        toml::from_str(&std::fs::read_to_string(package.join("tables/zones.toml")).unwrap()).unwrap();
    let rows = zones["row"].as_array().unwrap();
    for row in rows {
        let environment = row["environment"].as_str().unwrap();
        assert!(
            config
                .package
                .resolver
                .get(&environment.parse().unwrap())
                .is_some(),
            "zone {}: {environment}",
            row["id"]
        );
    }
    writeln!(
        std::io::stdout().lock(),
        "zones preview: zone {id} shown, {} zones with their environments, converted and opened in {:?}",
        rows.len(),
        started.elapsed()
    )
    .unwrap();
}
