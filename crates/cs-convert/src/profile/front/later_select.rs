//! MAP-198C (Q-2331): a later client's own select and create windows, drawn in place of the look's when the client has
//! MAP-191B's select scene, its `UIs` table names them, and the pinned engine declares the groups form (GST-100B) and
//! the turn buttons (GST-120A).

use cs_formats::layout::{self, LayoutNode, registry};
use toml::{Table, Value};

use super::{later_login, table_mut, warn};
use crate::{
    asset::{Asset, ValidatedAsset},
    index::ClientIndex,
    plugin::FormatResult,
    report::Report,
    writer::Package,
};

/// The select window's column (51g's one-based numbers: MAP-198's column 120) and the stem the later client's table names
/// there.
const SELECT: (usize, &str) = (121, "re_characterselect");

/// The create window's column (MAP-198's 121) and stem.
const CREATE: (usize, &str) = (122, "re_charactercreate");

const SELECT_WINDOW: &str = "Group_SelectWindow";
const OTHER_CHARACTER: &str = "Group_OtherCharacter";

/// A part of the select window placed on the viewport (GST-100B): path, at, pivot, width.
type Part = (&'static str, [f64; 2], [f64; 2], Option<f64>);

/// The select window's parts, in MAP-198C's order.
const GROUPS: [Part; 5] = [
    ("Group_Bottom_Img/img_left", [0.0, 1.0], [0.0, 1.0], Some(0.5)),
    ("Group_Bottom_Img/img_right", [0.5, 1.0], [0.0, 1.0], Some(0.5)),
    ("logo", [0.0, 0.0], [0.0, 0.0], None),
    (OTHER_CHARACTER, [0.5, 0.9], [0.5, 0.0], None),
    (SELECT_WINDOW, [1.0, 0.5], [1.0, 0.5], None),
];

/// The create controls this realm does not serve, hidden and reported once each, with the reason: the fifth race of
/// each nation and its classes need class rules this realm does not have.
const NOT_SERVED: [(&str, &str); 5] = [
    (
        "Group_race/btn_race_ka_ku",
        "needs class rules this realm does not have",
    ),
    (
        "Group_race/btn_race_el_ku",
        "needs class rules this realm does not have",
    ),
    (
        "Group_race/btn_class_kurian",
        "needs class rules this realm does not have",
    ),
    (
        "Group_race/btn_class_porutu",
        "needs class rules this realm does not have",
    ),
    ("Group_class/btn_hair_color", "is not served"),
];

/// The class buttons' slots and their controls' class words.
const CLASSES: [&str; 4] = ["warrior", "rogue", "mage", "priest"];

/// The two windows' layouts, as package ids.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Windows {
    select: String,
    create: String,
}

/// What a later client's select and create windows come to.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Found {
    /// The client has no such windows.
    None,
    /// It has them, but the pinned engine does not declare what they need: the look's are drawn.
    Waiting,
    /// They are drawn.
    Drawn(Windows),
}

/// Whether the pinned schema declares the groups form's parts (GST-100B) and the preview's turn rate (GST-120A), both of
/// which come with the engine change these windows need.
fn declared() -> FormatResult<bool> {
    let schema = cs_profile::engine::profile_schema()?;
    Ok(["front.select.groups", "front.create.turn_rate"]
        .iter()
        .all(|key| schema.entry(key).is_some()))
}

/// The later select and create windows, when the client has MAP-191B's scene and its `UIs` table names both windows in
/// both nation rows, and the package holds their layouts.
pub(super) fn found(index: &ClientIndex, package: &Package) -> FormatResult<Found> {
    let Some(table) = later_login::later_windows_table(index)? else {
        return Ok(Found::None);
    };
    let layout = |window| later_login::window_layout(index, package, &table, window);
    let (Some(select), Some(create)) = (layout(SELECT)?, layout(CREATE)?) else {
        return Ok(Found::None);
    };
    Ok(if declared()? {
        Found::Drawn(Windows { select, create })
    } else {
        Found::Waiting
    })
}

/// The registry's `character_select` (both nations) and `character_create` entries take the later layouts; each keeps
/// its place.
fn register(package: &mut Package, windows: &Windows) -> FormatResult<()> {
    let asset = package
        .asset(&registry::ASSET_ID.parse()?)
        .ok_or("MAP-198C: no window registry")?;
    let (kind, role) = (asset.kind, asset.role);
    let mut table: Table = toml::from_slice(&asset.bytes)?;
    let both =
        Table::from_iter(["1", "2"].map(|nation| (nation.to_owned(), Value::String(windows.select.clone()))));
    table_mut(&mut table, "character_select")?.insert("layout".into(), Value::Table(both));
    table_mut(&mut table, "character_create")?.insert("layout".into(), Value::String(windows.create.clone()));
    package.replace(ValidatedAsset::toml(registry::ASSET_ID, kind, role, &table)?)
}

fn child_mut<'a>(root: &'a mut LayoutNode, path: &str) -> Option<&'a mut LayoutNode> {
    path.split('/').try_fold(root, |node, id| {
        node.children
            .iter_mut()
            .find(|child| child.id.eq_ignore_ascii_case(id))
    })
}

/// The controls this realm does not serve are hidden; a layout without one of them is refused naming the rule.
fn reshape(root: &mut LayoutNode) -> FormatResult<()> {
    for (path, _) in NOT_SERVED {
        child_mut(root, path)
            .ok_or_else(|| format!("MAP-198C: the create layout has no {path}"))?
            .hidden = true;
    }
    Ok(())
}

fn reshape_layout(package: &mut Package, id: &str) -> FormatResult<()> {
    let asset = package.asset(&id.parse()?).ok_or("MAP-198C: no create layout")?;
    let (kind, role) = (asset.kind, asset.role);
    let mut parsed = layout::read(&asset.bytes)?;
    reshape(&mut parsed.root)?;
    package.replace(ValidatedAsset::new(Asset {
        id: id.parse()?,
        kind,
        role,
        bytes: layout::write(&parsed)?.into_bytes(),
    })?)
}

fn floats(values: [f64; 2]) -> Value {
    Value::Array(values.into_iter().map(Value::Float).collect())
}

/// The front values: the select window in groups (GST-100B), and create's slide with its default groups, the race and
/// class groups centred on the other axis (GST-116A).
pub(super) fn values(values: &mut Table) -> FormatResult<()> {
    let groups = GROUPS
        .iter()
        .map(|&(path, at, pivot, width)| {
            let mut group = Table::from_iter([
                ("path".to_owned(), Value::String(path.into())),
                ("at".to_owned(), floats(at)),
                ("pivot".to_owned(), floats(pivot)),
            ]);
            if let Some(width) = width {
                group.insert("width".into(), Value::Float(width));
            }
            Value::Table(group)
        })
        .collect();
    let select = table_mut(values, "select")?;
    select.insert("form".into(), Value::String("groups".into()));
    select.insert("groups".into(), Value::Array(groups));

    let slide: Table = toml::from_str(
        "groups = [\n\
         { group = 'race_group', from = 'left', margin = 50, pace = 'own', cross = 'centre' },\n\
         { group = 'class_group', from = 'right', margin = 50, pace = 'own', cross = 'centre' },\n\
         { group = 'name_group', from = 'bottom', margin = 30, pace = 'with:class_group' },\n\
         ]",
    )?;
    table_mut(values, "create")?.insert("slide".into(), Value::Table(slide));
    Ok(())
}

/// The select bindings, and the create bindings that differ from KOP-072's.
pub(super) fn bindings(screens: &mut Table) -> FormatResult<()> {
    let text = |value: String| Value::String(value);
    let select = table_mut(screens, "character_select")?;
    for (role, control) in [
        ("start", "btn_start"),
        ("create", "btn_create"),
        ("back", "btn_back"),
        ("exit", "btn_exit"),
        ("name", "str_id"),
        ("level", "str_lev"),
        ("class", "str_job"),
    ] {
        select.insert(role.into(), text(format!("{SELECT_WINDOW}/{control}")));
    }
    for role in ["left", "right"] {
        select.insert(role.into(), text(format!("{OTHER_CHARACTER}/btn_{role}")));
    }
    select.insert("delete".into(), text(String::new()));

    let create = table_mut(screens, "character_create")?;
    create.insert("create".into(), text("Group_class/btn_create".into()));
    create.insert("cancel".into(), text("Group_class/btn_cancel".into()));
    for (slot, class) in CLASSES.iter().enumerate() {
        let slot = slot + 1;
        create.insert(
            format!("class_button.{slot}"),
            text(format!("Group_race/btn_class_{class}")),
        );
        create.insert(format!("class_disabled.{slot}"), text(String::new()));
    }
    create.insert("stat_area.{key}".into(), text(String::new()));
    create.insert("stat_favoured.{key}".into(), text(String::new()));
    // Q-2341: one label per stat; bound as the plain one it would be hidden for a favoured stat.
    create.insert("stat_plain.{key}".into(), text(String::new()));
    create.insert("turn_left".into(), text("Group_name/btn_rot_left".into()));
    create.insert("turn_right".into(), text("Group_name/btn_rot_right".into()));
    Ok(())
}

/// Registers the later windows and hides the create controls this realm does not serve (MAP-198C), each reported
/// once; or, when the engine does not declare what they need, reports that the look's are drawn.
pub(super) fn apply(package: &mut Package, found: &Found, report: &mut Report) -> FormatResult<()> {
    match found {
        Found::None => {}
        Found::Waiting => warn(
            report,
            registry::ASSET_ID,
            "MAP-198C (Q-2331): the client's own select and create windows wait for an engine that declares GST-100B \
             and GST-120A; the look's are drawn"
                .to_owned(),
        ),
        Found::Drawn(windows) => {
            register(package, windows)?;
            reshape_layout(package, &windows.create)?;
            for (path, reason) in NOT_SERVED {
                warn(
                    report,
                    &windows.create,
                    format!("MAP-198C (Q-2331): create's {path} {reason}; it is hidden"),
                );
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use cs_formats::layout::Layout;

    use super::*;

    fn layout() -> Layout {
        let node = |id: &str, children: &str| {
            format!(
                "[[root.children]]\nid = \"{id}\"\nkind = \"window\"\nstyles = []\nrect = [0, 0, 10, 10]\nrole = 0\n\
                 resident = \"on_open\"\nhidden = false\n[root.children.sounds]\n{children}"
            )
        };
        let leaf = |id: &str| {
            format!(
                "[[root.children.children]]\nid = \"{id}\"\nkind = \"window\"\nstyles = []\nrect = [0, 0, 5, 5]\nrole = 0\n\
                 resident = \"on_open\"\nhidden = false\n[root.children.children.sounds]\n"
            )
        };
        let race: String = [
            "btn_race_ka_at",
            "btn_race_ka_ku",
            "btn_race_el_ku",
            "btn_class_kurian",
            "btn_class_porutu",
        ]
        .map(leaf)
        .concat();
        let class: String = ["btn_hair_color", "btn_create"].map(leaf).concat();
        let text = format!(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nid = \"\"\nkind = \"window\"\nstyles = []\nrect = [0, 0, 1024, 768]\nrole = 0\n\
             resident = \"on_open\"\nhidden = false\n[root.sounds]\n{}{}",
            node("Group_race", &race),
            node("Group_class", &class)
        );
        layout::read(text.as_bytes()).unwrap()
    }

    /// MAP-198C: the fifth race's buttons, its classes and the hair colour are hidden; the rest stay shown; a layout
    /// without one of them is refused naming the rule.
    #[test]
    fn map_198c_the_create_layout_hides_what_is_not_served() {
        let mut layout = layout();
        reshape(&mut layout.root).unwrap();
        let mut hidden = |path: &str| child_mut(&mut layout.root, path).unwrap().hidden;
        for (path, _) in NOT_SERVED {
            assert!(hidden(path), "{path}");
        }
        assert!(!hidden("Group_race/btn_race_ka_at"));
        assert!(!hidden("Group_class/btn_create"));
        assert!(!hidden("Group_race"));
        layout::validate_layout(&layout).unwrap();

        let mut layout = self::layout();
        let class = child_mut(&mut layout.root, "Group_class").unwrap();
        class.children.retain(|child| child.id != "btn_hair_color");
        let error = reshape(&mut layout.root).unwrap_err().to_string();
        assert!(
            error.starts_with("MAP-198C: ") && error.contains("Group_class/btn_hair_color"),
            "{error}"
        );
    }

    /// MAP-198C: the registry's select (both nations) and create entries take the later layouts and keep their places;
    /// the select form is `groups` with MAP-198C's five parts; create's slide keeps its default groups, the race and
    /// class groups centred; the select and create bindings follow MAP-198C.
    #[test]
    fn map_198c_registry_values_and_bindings() {
        let mut package = Package::default();
        let registry: Table = toml::from_str(
            "[character_select]\nlayout = { 1 = 'ui/a.cslayout', 2 = 'ui/b.cslayout' }\n\
             place = { anchor = { edge = 'bottom', offset = [0, -10] } }\n\
             [character_create]\nlayout = 'ui/c.cslayout'\nplace = 'full_viewport'\n",
        )
        .unwrap();
        package
            .add(vec![
                ValidatedAsset::toml(
                    registry::ASSET_ID,
                    cs_pack_core::AssetKind::Profile,
                    cs_pack_core::Role::Client,
                    &registry,
                )
                .unwrap(),
            ])
            .unwrap();
        let windows = Windows {
            select: "ui/select.cslayout".into(),
            create: "ui/create.cslayout".into(),
        };
        register(&mut package, &windows).unwrap();
        let table: Table =
            toml::from_slice(&package.asset(&registry::ASSET_ID.parse().unwrap()).unwrap().bytes).unwrap();
        assert_eq!(
            table["character_select"]["layout"]["1"].as_str(),
            Some("ui/select.cslayout")
        );
        assert_eq!(
            table["character_select"]["layout"]["2"].as_str(),
            Some("ui/select.cslayout")
        );
        assert_eq!(
            table["character_select"]["place"],
            registry["character_select"]["place"]
        );
        assert_eq!(
            table["character_create"]["layout"].as_str(),
            Some("ui/create.cslayout")
        );
        assert_eq!(table["character_create"]["place"].as_str(), Some("full_viewport"));

        let mut front: Table = toml::from_str(include_str!("values.toml")).unwrap();
        values(&mut front).unwrap();
        let select = &front["select"];
        assert_eq!(select["form"].as_str(), Some("groups"));
        let groups = select["groups"].as_array().unwrap();
        assert_eq!(groups.len(), 5);
        assert_eq!(groups[0]["path"].as_str(), Some("Group_Bottom_Img/img_left"));
        assert_eq!(groups[0]["width"].as_float(), Some(0.5));
        assert_eq!(groups[3]["at"], floats([0.5, 0.9]));
        assert_eq!(groups[3]["pivot"], floats([0.5, 0.0]));
        assert_eq!(groups[4]["path"].as_str(), Some(SELECT_WINDOW));
        assert!(groups[2].get("width").is_none());
        let slide = front["create"]["slide"]["groups"].as_array().unwrap();
        let crosses: Vec<(&str, Option<&str>)> = slide
            .iter()
            .map(|group| {
                (
                    group["group"].as_str().unwrap(),
                    group.get("cross").and_then(Value::as_str),
                )
            })
            .collect();
        assert_eq!(
            crosses,
            [
                ("race_group", Some("centre")),
                ("class_group", Some("centre")),
                ("name_group", None)
            ]
        );
        assert_eq!(slide[0]["from"].as_str(), Some("left"));
        assert_eq!(slide[2]["pace"].as_str(), Some("with:class_group"));

        let mut screens: Table = toml::from_str(include_str!("screens.toml")).unwrap();
        bindings(&mut screens).unwrap();
        let select = &screens["character_select"];
        assert_eq!(select["start"].as_str(), Some("Group_SelectWindow/btn_start"));
        assert_eq!(select["class"].as_str(), Some("Group_SelectWindow/str_job"));
        assert_eq!(select["right"].as_str(), Some("Group_OtherCharacter/btn_right"));
        assert_eq!(select["delete"].as_str(), Some(""));
        let create = &screens["character_create"];
        assert_eq!(create["cancel"].as_str(), Some("Group_class/btn_cancel"));
        assert_eq!(
            create["class_button.4"].as_str(),
            Some("Group_race/btn_class_priest")
        );
        assert_eq!(create["class_disabled.1"].as_str(), Some(""));
        assert_eq!(create["stat_area.{key}"].as_str(), Some(""));
        assert_eq!(create["stat_favoured.{key}"].as_str(), Some(""));
        assert_eq!(create["turn_right"].as_str(), Some("Group_name/btn_rot_right"));
        assert_eq!(create["stat_plain.{key}"].as_str(), Some(""));
        assert_eq!(
            create["stat_value.{key}"].as_str(),
            Some("Group_class/text_{key}")
        );
    }

    /// MAP-198C: the pinned engine declares the groups form and the turn rate, and its loader takes the written select
    /// and create values.
    #[test]
    fn map_198c_the_pinned_loader_takes_the_values() {
        assert!(declared().unwrap());
        let mut front: Table = toml::from_str(include_str!("values.toml")).unwrap();
        values(&mut front).unwrap();
        let written =
            Table::from_iter(["select", "create"].map(|group| (group.to_owned(), front[group].clone())));
        let profile = crate::profile::load_written(
            &["front"],
            &[(
                cs_profile::engine::front::FRONT_FILE.to_owned(),
                toml::to_string(&written).unwrap().into_bytes(),
            )],
        );
        crate::profile::assert_values(&profile, r#""front.select.form" = "groups""#);
    }
}
