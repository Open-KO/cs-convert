//! CONV-072 to CONV-075: a look, one era's windows over a base package. A look is not the character looks of
//! `looks.rs`: it is the `front_end` and `hud` layers' windows, taken from another client's conversion.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use toml::{Table, Value};

use crate::{
    asset::{Asset, ValidatedAsset},
    plugin::FormatResult,
    version::ClientVersion,
    writer::Package,
};

const REGISTRY: &str = cs_formats::layout::registry::ASSET_ID;
/// CONV-073: the cursors follow the HUD layer.
const CURSORS: &str = cs_profile::engine::ui::CURSORS_FILE;

/// The layers a look supplies (CONV-072): each may name the look source or leave the base's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Layers {
    pub(crate) front_end: bool,
    pub(crate) hud: bool,
}

/// CONV-072: a look source's own conversion, with the layers it supplies and the version it was read as.
pub(crate) struct Seed {
    pub(crate) package: Package,
    pub(crate) report: crate::report::Report,
    pub(crate) version: ClientVersion,
    pub(crate) layers: Layers,
    /// Q-2300: a ko1534 look over a base detected as a later version.
    pub(crate) stopgap: bool,
    /// The front end's windows (MAP-198); every other window is the HUD's.
    pub(crate) front: BTreeSet<String>,
}

impl std::fmt::Debug for Seed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Seed")
            .field("version", &self.version)
            .field("layers", &self.layers)
            .field("stopgap", &self.stopgap)
            .finish_non_exhaustive()
    }
}

/// Where a window's entry came from (CONV-075).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Source {
    Look,
    #[default]
    Base,
}

/// What the report's `look` section lists (CONV-075).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct LookReport {
    /// Each window of the package, with the source of its entry.
    pub(crate) windows: BTreeMap<String, Source>,
    /// The source of the cursors, which follow the HUD layer.
    pub(crate) cursors: Source,
    /// Each base window kept in a layer the look supplies, with the reason.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) kept: BTreeMap<String, String>,
    /// The look's layout files whose contents differ from the base's of that ID.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) layouts_differ: BTreeSet<String>,
    /// Each prefixed ID, with the base ID whose file it differs from.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) prefixed: BTreeMap<String, String>,
    /// The base's layout files no kept window names any more, not shipped.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) dropped: BTreeSet<String>,
    /// The look's HUD changes (CONV-062's, to the look's windows): each control mapped and each turned off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) hud: Option<crate::profile::older_hud::HudReport>,
    /// MAP-198E (Q-2344): each in-game window of a later base, with the layout it draws and, for one that keeps the
    /// look's, why.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) later_windows: BTreeMap<String, LaterWindow>,
    /// MAP-198E (Q-2362): the layout strings a later base has empty that take the look's text.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) strings_from_look: Vec<String>,
}

/// MAP-198E: what one in-game window of a later base draws.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct LaterWindow {
    /// `base` when it draws the base's own layout, `look` when it keeps the look's.
    pub(crate) layout: Source,
    /// Why the base's layout does not serve it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) kept: Option<String>,
    /// The bound paths the base's layout lacks, left out with an empty `ids` value (MAP-198E rule 2).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) left_out: Vec<String>,
    /// The named controls of the base's layout CS can't drive, left out with what is in them (MAP-198E item 5).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) removed: Vec<String>,
    /// The named images of the base's layout CS can't drive, which stay (MAP-198E item 5).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) images: Vec<String>,
    /// The wrapped texts of the base's layout lower than one line, made single-line (MAP-198E item 7).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) single_line: Vec<String>,
    /// Whether it draws the base's layout by an entry of its own (MAP-198F).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) entry: bool,
    /// What its entry leaves the window without, said once (MAP-198F).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) note: Option<String>,
}

/// Replaces the base's asset of that ID, or adds it when the base has none.
fn put(base: &mut Package, asset: ValidatedAsset) -> FormatResult<()> {
    if base.peek(&asset.asset().id.to_string()).is_some() {
        base.replace(asset)
    } else {
        base.add(vec![asset])
    }
}

/// CONV-073: merges the look's windows of the chosen `layers` into `base`. `look` is the look source's own
/// conversion; `front` names the front end's windows (MAP-198), every other window being the HUD's. Each look window
/// takes the look's registry entry, and the layouts and images that entry names, directly or through a layout. A
/// file whose bytes, its references rewritten, differ from the base's file of that ID takes that ID under
/// `<version>/`, and the look's references follow it; files that agree are one file. A window of a chosen layer the
/// look lacks keeps the base's entry (Q-2105). A base layout no kept window and no other file names is not shipped.
pub(crate) fn merge(
    base: &mut Package,
    look: &Package,
    version: ClientVersion,
    layers: Layers,
    front: &BTreeSet<String>,
) -> FormatResult<LookReport> {
    let look_registry_asset = look
        .peek(REGISTRY)
        .ok_or("CONV-073: the look's package has no window registry")?;
    let look_registry: Table = toml::from_slice(&look_registry_asset.bytes)?;
    // Q-2300: a base detected as a later version registers no windows of its own; the look's are its windows.
    let (kind, role, mut registry) = match base.peek(REGISTRY) {
        Some(asset) => (asset.kind, asset.role, toml::from_slice(&asset.bytes)?),
        None => (look_registry_asset.kind, look_registry_asset.role, Table::new()),
    };
    let chosen = |window: &str| {
        if front.contains(window) {
            layers.front_end
        } else {
            layers.hud
        }
    };
    let ours: BTreeSet<String> = look_registry
        .keys()
        .filter(|window| chosen(window))
        .cloned()
        .collect();

    // The look files its windows name, directly or through a layout.
    let mut wanted = BTreeSet::new();
    let look_cursors: Option<Table> = match look.peek(CURSORS) {
        Some(asset) if layers.hud => Some(toml::from_slice(&asset.bytes)?),
        _ => None,
    };
    let mut queue: Vec<String> = ours
        .iter()
        .flat_map(|window| strings(&look_registry[window]))
        .chain(
            look_cursors
                .iter()
                .flat_map(|cursors| strings(&Value::Table(cursors.clone()))),
        )
        .filter(|id| look.peek(id).is_some())
        .collect();
    while let Some(id) = queue.pop() {
        if !wanted.insert(id.clone()) {
            continue;
        }
        if is_layout(&id) {
            let document: Table = toml::from_slice(&look.peek(&id).ok_or("listed")?.bytes)?;
            queue.extend(
                strings(&Value::Table(document))
                    .into_iter()
                    .filter(|named| look.peek(named).is_some() && !wanted.contains(named)),
            );
        }
    }

    // Each file's ID: its own, or under the prefix when its bytes, references rewritten, differ from the base's.
    let prefix = format!("{}/", version.as_str());
    let mut renamed: BTreeMap<String, String> = BTreeMap::new();
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    loop {
        let mut changed = false;
        for id in &wanted {
            let bytes = rewritten(id, &look.peek(id).ok_or("listed")?.bytes, &renamed)?;
            if !renamed.contains_key(id) && base.peek(id).is_some_and(|ours| ours.bytes != bytes) {
                renamed.insert(id.clone(), format!("{prefix}{id}"));
                changed = true;
            }
            files.insert(id.clone(), bytes);
        }
        if !changed {
            break;
        }
    }
    let mut report = LookReport::default();
    let mut incoming = Vec::new();
    for (id, bytes) in files {
        let source = look.peek(&id).ok_or("listed")?;
        let target = renamed.get(&id).cloned().unwrap_or_else(|| id.clone());
        if base.peek(&target).is_some() {
            continue;
        }
        if let Some(target) = renamed.get(&id) {
            report.prefixed.insert(target.clone(), id.clone());
            if is_layout(&id) {
                report.layouts_differ.insert(id.clone());
            }
        }
        incoming.push(ValidatedAsset::new(Asset {
            id: target.parse()?,
            kind: source.kind,
            role: source.role,
            bytes,
        })?);
    }
    base.add(incoming)?;

    // The registry: the look's entries for its windows, the base's for the rest.
    let mut replaced = BTreeSet::new();
    for window in &ours {
        let mut entry = look_registry[window].clone();
        rewrite(&mut entry, &renamed);
        if let Some(previous) = registry.insert(window.clone(), entry) {
            replaced.extend(strings(&previous).into_iter().filter(|id| is_layout(id)));
        }
    }
    for window in registry.keys() {
        let source = if ours.contains(window) {
            Source::Look
        } else {
            if chosen(window) {
                report.kept.insert(window.clone(), "the look has none".to_owned());
            }
            Source::Base
        };
        report.windows.insert(window.clone(), source);
    }
    put(base, ValidatedAsset::toml(REGISTRY, kind, role, &registry)?)?;
    if let Some(cursors) = look_cursors {
        let mut cursors = Value::Table(cursors);
        rewrite(&mut cursors, &renamed);
        let asset = look.peek(CURSORS).ok_or("listed")?;
        let table = cursors.as_table().ok_or("a table")?;
        put(
            base,
            ValidatedAsset::toml(CURSORS, asset.kind, asset.role, table)?,
        )?;
        report.cursors = Source::Look;
    }

    // A base layout the look's entry replaced is shipped only while another file still names it.
    for id in replaced {
        let quoted = format!("\"{id}\"");
        let named = base.ids().any(|other| {
            let other = other.as_str();
            (other.ends_with(".toml") || is_layout(other))
                && base
                    .peek(other)
                    .is_some_and(|asset| contains(&asset.bytes, quoted.as_bytes()))
        });
        if !named && base.remove(&id).is_some() {
            report.dropped.insert(id);
        }
    }
    Ok(report)
}

/// MAP-198E (Q-2362): each layout string (`ko.ui.`) a later base's package has empty and the look's has a text for
/// takes the look's text, so a string the profile or a table names is not empty because the later layout lacks the
/// control it comes from. Returns the string IDs filled.
pub(crate) fn fill_layout_strings(base: &mut Package, look: &Package) -> FormatResult<Vec<String>> {
    let files: Vec<String> = base
        .ids()
        .map(|id| id.as_str().to_owned())
        .filter(|id| id.starts_with("strings/") && id.ends_with(".toml"))
        .collect();
    let mut filled = Vec::new();
    for file in files {
        let Some(theirs) = look.peek(&file) else {
            continue;
        };
        let theirs: Table = toml::from_slice(&theirs.bytes)?;
        let look_strings: BTreeMap<String, String> = theirs
            .iter()
            .filter_map(|(id, value)| Some((id.clone(), value.as_str()?.to_owned())))
            .collect();
        let asset = base.peek(&file).ok_or("listed")?;
        let (kind, role) = (asset.kind, asset.role);
        let ours: Table = toml::from_slice(&asset.bytes)?;
        let mut text = String::from_utf8(asset.bytes.clone())?;
        let mut changed = false;
        for (id, value) in &ours {
            if !id.starts_with("ko.ui.") || value.as_str() != Some("") {
                continue;
            }
            // The look's own text for the string, or, for a quest choice label the look's run wrote no namespace for
            // (it has no server data), the caption of the look's quest viewer layout.
            let Some(look_text) = look_strings
                .get(id)
                .filter(|text| !text.is_empty())
                .cloned()
                .or_else(|| crate::profile::npc::quest_label_from(&look_strings, id))
            else {
                continue;
            };
            let key = Value::String(id.clone()).to_string();
            let empty = format!("{key} = \"\"\n");
            if text.starts_with(&empty) || text.contains(&format!("\n{empty}")) {
                let line = format!("{key} = {}\n", Value::String(look_text));
                text = if let Some(rest) = text.strip_prefix(&empty) {
                    format!("{line}{rest}")
                } else {
                    text.replacen(&format!("\n{empty}"), &format!("\n{line}"), 1)
                };
                filled.push(id.clone());
                changed = true;
            }
        }
        if changed {
            base.replace(ValidatedAsset::source(&file, kind, role, text)?)?;
        }
    }
    filled.sort();
    Ok(filled)
}

fn is_layout(id: &str) -> bool {
    id.ends_with(".cslayout")
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

/// Every string a TOML value holds, at any depth.
fn strings(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) => vec![text.clone()],
        Value::Array(items) => items.iter().flat_map(strings).collect(),
        Value::Table(table) => table.values().flat_map(strings).collect(),
        _ => Vec::new(),
    }
}

/// Replaces each string that is a renamed ID by its new ID.
fn rewrite(value: &mut Value, renamed: &BTreeMap<String, String>) {
    match value {
        Value::String(text) => {
            if let Some(new) = renamed.get(text.as_str()) {
                text.clone_from(new);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| rewrite(item, renamed)),
        Value::Table(table) => table.iter_mut().for_each(|(_, item)| rewrite(item, renamed)),
        _ => {}
    }
}

/// A look file's bytes with its references to renamed IDs rewritten: a layout naming one is rewritten through the
/// layout format's own writer; any other file, or a layout naming none, keeps its bytes.
fn rewritten(id: &str, bytes: &[u8], renamed: &BTreeMap<String, String>) -> FormatResult<Vec<u8>> {
    if !is_layout(id) {
        return Ok(bytes.to_vec());
    }
    let mut document = Value::Table(toml::from_slice(bytes)?);
    if !strings(&document).iter().any(|text| renamed.contains_key(text)) {
        return Ok(bytes.to_vec());
    }
    rewrite(&mut document, renamed);
    let layout = cs_formats::layout::read(toml::to_string(&document)?.as_bytes())?;
    Ok(cs_formats::layout::write(&layout)?.into_bytes())
}

#[cfg(test)]
pub(crate) mod tests {
    use cs_pack_core::{AssetKind, Role};

    use super::*;

    /// A 1 × 1 texture whose one texel is `grey`.
    pub(crate) fn texture(id: &str, grey: u8) -> ValidatedAsset {
        use cs_formats::texture::{
            ColorSpace, Metadata, Payload, PixelFormat, Supercompression, TextureInfo, TextureShape,
            WriteTexture,
        };
        let bytes = cs_formats::texture::write(&WriteTexture {
            info: TextureInfo {
                width: 1,
                height: 1,
                shape: TextureShape::D2,
                payload: Payload::Native(PixelFormat::Rgba8),
                color_space: ColorSpace::Srgb,
                color_primaries: 1,
                premultiplied_alpha: false,
                metadata: Metadata::default(),
            },
            supercompression: Supercompression::None,
            levels: &[&[grey, grey, grey, 255]],
            global_data: &[],
        })
        .unwrap();
        ValidatedAsset::new(Asset {
            id: id.parse().unwrap(),
            kind: AssetKind::Texture,
            role: Role::Client,
            bytes,
        })
        .unwrap()
    }

    /// A layout of one image drawing `texture`, `width` wide.
    fn layout(id: &str, texture: &str, width: u32) -> ValidatedAsset {
        let text = format!(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, {width}, 20]\n\
             [[root.children]]\nid = \"img\"\nkind = \"image\"\ntexture = \"{texture}\"\nrect = [0, 0, 10, 10]\n"
        );
        let layout = cs_formats::layout::read(text.as_bytes()).unwrap();
        ValidatedAsset::new(Asset {
            id: id.parse().unwrap(),
            kind: AssetKind::Layout,
            role: Role::Client,
            bytes: cs_formats::layout::write(&layout).unwrap().into_bytes(),
        })
        .unwrap()
    }

    fn package(registry: &str, mut assets: Vec<ValidatedAsset>) -> Package {
        let registry: Table = toml::from_str(registry).unwrap();
        assets.push(ValidatedAsset::toml(REGISTRY, AssetKind::Profile, Role::Both, &registry).unwrap());
        let mut package = Package::default();
        package.add(assets).unwrap();
        package
    }

    fn text(package: &Package, id: &str) -> String {
        String::from_utf8(package.peek(id).unwrap_or_else(|| panic!("{id}")).bytes.clone()).unwrap()
    }

    /// CONV-073 (Q-2104, Q-2105), T-CONV-16's synthetic case: the look's windows take its entries, layouts and
    /// images; a layout or image whose bytes differ from the base's of that ID takes the ID under `ko1298/` and the
    /// look's references follow it, while equal bytes stay one file; a window only the base has keeps the base's
    /// entry, with the reason; and a base layout no kept window names is not shipped. CONV-075 lists each.
    #[test]
    fn conv_073_the_look_takes_its_windows_and_prefixes_what_differs() {
        let mut base = package(
            "[login]\nlayout = \"ui_us/login.cslayout\"\n[chat]\nlayout = \"ui_us/chat.cslayout\"\n\
             [mail]\nlayout = \"ui_us/mail.cslayout\"\n",
            vec![
                layout("ui_us/login.cslayout", "ui_us/message.ktx2", 300),
                layout("ui_us/chat.cslayout", "ui_us/chat.ktx2", 200),
                layout("ui_us/mail.cslayout", "ui_us/message.ktx2", 250),
                texture("ui_us/message.ktx2", 10),
                texture("ui_us/chat.ktx2", 20),
            ],
        );
        let look = package(
            "[login]\nlayout = \"ui_us/login.cslayout\"\n[chat]\nlayout = \"ui_us/chat.cslayout\"\n",
            vec![
                layout("ui_us/login.cslayout", "ui_us/message.ktx2", 400),
                layout("ui_us/chat.cslayout", "ui_us/chat.ktx2", 200),
                texture("ui_us/message.ktx2", 99),
                texture("ui_us/chat.ktx2", 20),
            ],
        );
        let chat = base.peek("ui_us/chat.cslayout").unwrap().bytes.clone();
        let front = BTreeSet::from(["login".to_owned()]);
        let report = merge(
            &mut base,
            &look,
            crate::version::ClientVersion::Ko1298,
            Layers {
                front_end: true,
                hud: true,
            },
            &front,
        )
        .unwrap();

        let registry: Table = toml::from_str(&text(&base, REGISTRY)).unwrap();
        assert_eq!(
            registry["login"]["layout"].as_str(),
            Some("ko1298/ui_us/login.cslayout")
        );
        assert_eq!(registry["chat"]["layout"].as_str(), Some("ui_us/chat.cslayout"));
        assert_eq!(registry["mail"]["layout"].as_str(), Some("ui_us/mail.cslayout"));
        // The look's login draws the look's message image; the base's mail keeps the base's.
        assert!(text(&base, "ko1298/ui_us/login.cslayout").contains("\"ko1298/ui_us/message.ktx2\""));
        assert!(text(&base, "ui_us/mail.cslayout").contains("\"ui_us/message.ktx2\""));
        assert!(base.peek("ko1298/ui_us/message.ktx2").is_some());
        assert!(base.peek("ui_us/message.ktx2").is_some());
        // Equal bytes are one file; the base's login layout is named by no kept window.
        assert_eq!(base.peek("ui_us/chat.cslayout").unwrap().bytes, chat);
        assert!(base.peek("ko1298/ui_us/chat.cslayout").is_none());
        assert!(base.peek("ko1298/ui_us/chat.ktx2").is_none());
        assert!(base.peek("ui_us/login.cslayout").is_none());

        assert_eq!(
            report.windows,
            BTreeMap::from([
                ("chat".to_owned(), Source::Look),
                ("login".to_owned(), Source::Look),
                ("mail".to_owned(), Source::Base),
            ])
        );
        assert_eq!(
            report.kept,
            BTreeMap::from([("mail".to_owned(), "the look has none".to_owned())])
        );
        assert_eq!(
            report.layouts_differ,
            BTreeSet::from(["ui_us/login.cslayout".to_owned()])
        );
        assert_eq!(
            report.prefixed,
            BTreeMap::from([
                (
                    "ko1298/ui_us/login.cslayout".to_owned(),
                    "ui_us/login.cslayout".to_owned()
                ),
                (
                    "ko1298/ui_us/message.ktx2".to_owned(),
                    "ui_us/message.ktx2".to_owned()
                ),
            ])
        );
        assert_eq!(
            report.dropped,
            BTreeSet::from(["ui_us/login.cslayout".to_owned()])
        );
    }

    /// CONV-072: a layer that takes the base keeps the base's windows, without a reason; the look's other layer
    /// still applies.
    #[test]
    fn conv_072_a_layer_left_to_the_base_keeps_its_windows() {
        let mut base = package(
            "[login]\nlayout = \"ui_us/login.cslayout\"\n[chat]\nlayout = \"ui_us/chat.cslayout\"\n",
            vec![
                layout("ui_us/login.cslayout", "ui_us/a.ktx2", 300),
                layout("ui_us/chat.cslayout", "ui_us/a.ktx2", 200),
                texture("ui_us/a.ktx2", 1),
            ],
        );
        let look = package(
            "[login]\nlayout = \"ui_us/login.cslayout\"\n[chat]\nlayout = \"ui_us/chat.cslayout\"\n",
            vec![
                layout("ui_us/login.cslayout", "ui_us/a.ktx2", 301),
                layout("ui_us/chat.cslayout", "ui_us/a.ktx2", 201),
                texture("ui_us/a.ktx2", 1),
            ],
        );
        let front = BTreeSet::from(["login".to_owned()]);
        let report = merge(
            &mut base,
            &look,
            crate::version::ClientVersion::Ko1298,
            Layers {
                front_end: false,
                hud: true,
            },
            &front,
        )
        .unwrap();
        let registry: Table = toml::from_str(&text(&base, REGISTRY)).unwrap();
        assert_eq!(registry["login"]["layout"].as_str(), Some("ui_us/login.cslayout"));
        assert_eq!(
            registry["chat"]["layout"].as_str(),
            Some("ko1298/ui_us/chat.cslayout")
        );
        assert_eq!(report.windows["login"], Source::Base);
        assert!(report.kept.is_empty());
    }

    /// CONV-073: the cursors follow the HUD layer, their images prefixed when they differ from the base's; a look
    /// that supplies only the front end leaves the base's cursors.
    #[test]
    fn conv_073_the_cursors_follow_the_hud() {
        let cursors = |image: &str| {
            let table: Table = toml::from_str(&format!(
                "[shared.normal]\nshape = \"arrow\"\nimage = \"{image}\"\n"
            ))
            .unwrap();
            ValidatedAsset::toml(CURSORS, AssetKind::Profile, Role::Client, &table).unwrap()
        };
        let base = || {
            package(
                "[chat]\nlayout = \"ui_us/chat.cslayout\"\n",
                vec![
                    layout("ui_us/chat.cslayout", "ui_us/chat.ktx2", 200),
                    texture("ui_us/chat.ktx2", 20),
                    texture("program/cursors/1.ktx2", 5),
                    cursors("program/cursors/1.ktx2"),
                ],
            )
        };
        let look = package(
            "[chat]\nlayout = \"ui_us/chat.cslayout\"\n",
            vec![
                layout("ui_us/chat.cslayout", "ui_us/chat.ktx2", 200),
                texture("ui_us/chat.ktx2", 20),
                texture("ui/cursorka01.ktx2", 6),
                texture("program/cursors/1.ktx2", 7),
                cursors("ui/cursorka01.ktx2"),
            ],
        );
        let version = crate::version::ClientVersion::Ko1298;
        let hud = Layers {
            front_end: false,
            hud: true,
        };
        let mut merged = base();
        let report = merge(&mut merged, &look, version, hud, &BTreeSet::new()).unwrap();
        assert_eq!(report.cursors, Source::Look);
        assert!(text(&merged, CURSORS).contains("\"ui/cursorka01.ktx2\""));
        assert!(merged.peek("ui/cursorka01.ktx2").is_some());
        // The look's program image its cursors do not name is not taken.
        assert_eq!(
            merged.peek("program/cursors/1.ktx2").unwrap().bytes,
            base().peek("program/cursors/1.ktx2").unwrap().bytes
        );

        let mut merged = base();
        let front_end = Layers {
            front_end: true,
            hud: false,
        };
        let report = merge(&mut merged, &look, version, front_end, &BTreeSet::new()).unwrap();
        assert_eq!(report.cursors, Source::Base);
        assert!(text(&merged, CURSORS).contains("\"program/cursors/1.ktx2\""));
        assert!(merged.peek("ui/cursorka01.ktx2").is_none());
    }

    /// CONV-072 (Q-2300): a base detected as a later version registers no windows; a ko1534 look's windows, their
    /// layouts, images and cursors are its windows, the registry and the cursors added; a look image whose base file
    /// of that ID differs still takes the prefix, and the layout naming it follows.
    #[test]
    fn q_2300_a_look_dresses_a_base_without_windows() {
        let cursors = |image: &str| {
            let table: Table = toml::from_str(&format!(
                "[shared.normal]\nshape = \"arrow\"\nimage = \"{image}\"\n"
            ))
            .unwrap();
            ValidatedAsset::toml(CURSORS, AssetKind::Profile, Role::Client, &table).unwrap()
        };
        let mut base = Package::default();
        base.add(vec![texture("ui_us/chat.ktx2", 21)]).unwrap();
        let look = package(
            "[chat]\nlayout = \"ui_us/chat.cslayout\"\n[login]\nlayout = \"ui_us/login.cslayout\"\n",
            vec![
                layout("ui_us/chat.cslayout", "ui_us/chat.ktx2", 200),
                texture("ui_us/chat.ktx2", 20),
                layout("ui_us/login.cslayout", "ui_us/login.ktx2", 100),
                texture("ui_us/login.ktx2", 10),
                texture("ui/cursor.ktx2", 6),
                cursors("ui/cursor.ktx2"),
            ],
        );
        let version = crate::version::ClientVersion::Ko1534;
        let both = Layers {
            front_end: true,
            hud: true,
        };
        let front = BTreeSet::from(["login".to_owned()]);
        let report = merge(&mut base, &look, version, both, &front).unwrap();
        assert_eq!(
            report.windows,
            BTreeMap::from([("chat".into(), Source::Look), ("login".into(), Source::Look)])
        );
        assert!(report.kept.is_empty());
        assert_eq!(report.cursors, Source::Look);
        let registry = text(&base, REGISTRY);
        assert!(registry.contains("\"ui_us/login.cslayout\""), "{registry}");
        assert!(registry.contains("\"ui_us/chat.cslayout\""), "{registry}");
        // The base has no layout of that ID, so the layout keeps it; its image follows the prefixed file.
        assert!(text(&base, "ui_us/chat.cslayout").contains("\"ko1534/ui_us/chat.ktx2\""));
        assert!(base.peek("ui_us/login.ktx2").is_some());
        assert!(base.peek("ko1534/ui_us/chat.ktx2").is_some());
        assert!(text(&base, CURSORS).contains("\"ui/cursor.ktx2\""));
    }

    /// MAP-198E (Q-2362): a layout string a later base has empty takes the look's text, a quest choice label the look's
    /// quest viewer caption when the look's run wrote no label (it has no server data); one the base has a text for,
    /// one the look has empty too, and a string that is not a layout's keep the base's.
    #[test]
    fn q_2362_empty_layout_strings_take_the_look_s_text() {
        let strings = |text: &str| {
            ValidatedAsset::source(
                "strings/en/ko.toml",
                AssetKind::Strings,
                Role::Client,
                text.to_owned(),
            )
            .unwrap()
        };
        let mut base = package(
            "",
            vec![strings(
                "\"ko.item.1\" = \"\"\n\"ko.ui.quest_viewer.btn_accept\" = \"\"\n\
                 \"ko.ui.quest_viewer.btn_close\" = \"\"\n\"ko.ui.other.btn\" = \"\"\n\"ko.ui.own.btn\" = \"Own\"\n",
            )],
        );
        let look = package(
            "",
            vec![strings(
                "\"ko.item.1\" = \"Item\"\n\"ko.ui.quest_viewer.btn_accept\" = \"Accept\"\n\
                 \"ko.ui.ui_us.co_quest_viewer_us.base.btn_close.text\" = \"Close \\\"x\\\"\"\n\"ko.ui.other.btn\" = \"\"\n\
                 \"ko.ui.own.btn\" = \"Look\"\n",
            )],
        );
        let filled = fill_layout_strings(&mut base, &look).unwrap();
        assert_eq!(
            filled,
            ["ko.ui.quest_viewer.btn_accept", "ko.ui.quest_viewer.btn_close"]
        );
        let written: Table = toml::from_str(&text(&base, "strings/en/ko.toml")).unwrap();
        assert_eq!(written["ko.ui.quest_viewer.btn_accept"].as_str(), Some("Accept"));
        assert_eq!(
            written["ko.ui.quest_viewer.btn_close"].as_str(),
            Some("Close \"x\"")
        );
        assert_eq!(written["ko.ui.other.btn"].as_str(), Some(""));
        assert_eq!(written["ko.ui.own.btn"].as_str(), Some("Own"));
        assert_eq!(written["ko.item.1"].as_str(), Some(""));
        assert_eq!(written.len(), 5);
    }
}
