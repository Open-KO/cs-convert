//! MAP-198D (Q-2332): a later client's own login and nation windows, drawn in place of the look's when the client has
//! MAP-191B's select scene and its `UIs` table names them.

use cs_formats::layout::{self, LayoutNode, NodeKind, registry};
use ko_formats::tables::uis::UiTable;
use toml::{Table, Value};

use super::{UI_TABLE, table_mut, warn};
use crate::{
    asset::{Asset, Target, ValidatedAsset},
    index::ClientIndex,
    plugin::FormatResult,
    report::Report,
    writer::Package,
};

/// The login window's column (51g's one-based numbers) and the stem the later client's table names there.
const LOGIN: (usize, &str) = (119, "re_login_intro");

/// The nation window's column and stem.
const NATION: (usize, &str) = (130, "re_nation_select");

/// MAP-198F (Q-2468): the later message box and nation confirmation box, each the window, its column and the stem
/// the later client's table names there.
const MESSAGE_BOX: &str = "message_box";
const BOXES: [(&str, (usize, &str)); 2] = [
    (MESSAGE_BOX, (27, "re_MessageBox")),
    ("nation_confirm", (100, "re_MsgBoxOkCancel")),
];
/// The message box's parts for features CS has not, left out with everything in them, and its entry, authored hidden
/// as 2613 hides it on loading: a prompt still shows it (UIS-051), and a window's own box shows it as authored.
const MESSAGE_BOX_OUT: [&str; 3] = ["progress_durationtime", "Btn_ban", "base_item"];
const MESSAGE_BOX_ENTRY: &str = "Edit_Common";

/// The background pictures, played as one loop: the first nine three frames each, the last twenty, at 20 a second.
const BACKGROUNDS: usize = 10;
const BACKGROUND_FPS: f32 = 20.0;
const FRAMES_EACH: usize = 3;
const LAST_FRAMES: usize = 20;

/// The world list's rows lie this many pixels apart.
const ROW_PITCH: i32 = 23;

const WORLD_LIST: &str = "Group_ServerList_01";
const INTRODUCTION: &str = "Group_Introduction";

/// The two windows' layouts, as package ids, and the boxes' (Q-2468) the client has.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Windows {
    login: String,
    nation: String,
    boxes: Vec<(&'static str, String)>,
}

/// The client's window table read in 2613's layout (`version::UIS_2613`), or none when it does not have that layout.
fn later_table(index: &ClientIndex) -> FormatResult<Option<UiTable>> {
    let Ok(mut file) = index.open(UI_TABLE) else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut file, &mut bytes)?;
    let adaptation = crate::version::UIS_2613.adaptation()?;
    if ko_formats::tbl::columns(&bytes).ok().as_ref() != Some(&adaptation.source) {
        return Ok(None);
    }
    let bytes = ko_formats::tbl::adapt(&bytes, &adaptation.source, &adaptation.target, &adaptation.fill)?;
    Ok(Some(UiTable::from_slice(&bytes)?))
}

/// MAP-198F (Q-2434): the later window table as the client has it, for the columns past 1534's that the read table
/// leaves out.
pub(super) fn later_raw_table(index: &ClientIndex) -> FormatResult<Option<ko_formats::tbl::Table>> {
    let Ok(mut file) = index.open(UI_TABLE) else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut file, &mut bytes)?;
    Ok(ko_formats::tbl::Table::from_slice(&bytes).ok())
}

/// A window's layout, as a package id, when both nation rows of the later window table name a `.uif` with the window's
/// stem in that column, the same file for both, and the package holds its converted layout.
pub(super) fn window_layout(
    index: &ClientIndex,
    package: &Package,
    table: &UiTable,
    (column, stem): (usize, &str),
) -> FormatResult<Option<String>> {
    let mut ids = Vec::new();
    for nation in [1, 2] {
        let Some(key) = table
            .rows
            .iter()
            .find(|row| row.nation == nation)
            .and_then(|row| row.path(column))
            .and_then(|path| index.lookup(path))
            .map(|file| file.key().to_owned())
        else {
            return Ok(None);
        };
        let named = key
            .rsplit('/')
            .next()
            .and_then(|name| name.strip_suffix(".uif"))
            .is_some_and(|name| name.eq_ignore_ascii_case(stem));
        let id = Target::Layout.asset_id(&key)?;
        if !named || package.asset(&id).is_none() {
            return Ok(None);
        }
        ids.push(id.to_string());
    }
    ids.dedup();
    Ok((ids.len() == 1).then(|| ids.remove(0)))
}

/// The later window table when the client has MAP-191B's scene and its window table has the later layout.
pub(super) fn later_windows_table(index: &ClientIndex) -> FormatResult<Option<UiTable>> {
    if !super::later_scene::shipped(index) {
        return Ok(None);
    }
    later_table(index)
}

/// The later windows, when the client has MAP-191B's scene and its `UIs` table names both windows in both nation rows,
/// and the package holds their layouts.
pub(super) fn found(index: &ClientIndex, package: &Package) -> FormatResult<Option<Windows>> {
    let Some(table) = later_windows_table(index)? else {
        return Ok(None);
    };
    let layout = |window| window_layout(index, package, &table, window);
    let mut boxes = Vec::new();
    for (window, column) in BOXES {
        if let Some(id) = layout(column)? {
            boxes.push((window, id));
        }
    }
    Ok(match (layout(LOGIN)?, layout(NATION)?) {
        (Some(login), Some(nation)) => Some(Windows { login, nation, boxes }),
        _ => None,
    })
}

/// The registry's `login` (both nations) and `nation_select` entries become the later windows, each `centre`d, and each
/// of `boxes` draws its later layout, placed as before.
fn register(package: &mut Package, windows: &Windows, boxes: &[(&str, String)]) -> FormatResult<()> {
    let asset = package
        .asset(&registry::ASSET_ID.parse()?)
        .ok_or("MAP-198D: no window registry")?;
    let (kind, role) = (asset.kind, asset.role);
    let mut table: Table = toml::from_slice(&asset.bytes)?;
    let entry = |layout: Value| {
        Value::Table(Table::from_iter([
            ("layout".to_owned(), layout),
            ("place".to_owned(), Value::String("centre".into())),
        ]))
    };
    let both =
        Table::from_iter(["1", "2"].map(|nation| (nation.to_owned(), Value::String(windows.login.clone()))));
    table.insert("login".into(), entry(Value::Table(both)));
    table.insert(
        "nation_select".into(),
        entry(Value::String(windows.nation.clone())),
    );
    for (window, id) in boxes {
        if let Some(entry) = table.get_mut(*window).and_then(Value::as_table_mut) {
            entry.insert("layout".into(), Value::String(id.clone()));
        }
    }
    package.replace(ValidatedAsset::toml(registry::ASSET_ID, kind, role, &table)?)
}

fn frame(node: &LayoutNode, origin: [i32; 2]) -> LayoutNode {
    let mut frame = node.clone();
    frame.id = String::new();
    let [left, top, right, bottom] = node.rect;
    frame.rect = [
        left - origin[0],
        top - origin[1],
        right - origin[0],
        bottom - origin[1],
    ];
    frame
}

/// The background pictures `bg_ground0` to `bg_ground9` as one animated image, drawn first; the selected-row picture
/// as one copy per row; both introductions in one group; the row buttons left out (returned: how many).
fn reshape(root: &mut LayoutNode) -> FormatResult<usize> {
    let background: Vec<LayoutNode> = (0..BACKGROUNDS)
        .map(|n| {
            root.children
                .iter()
                .find(|child| child.id.eq_ignore_ascii_case(&format!("bg_ground{n}")))
                .cloned()
                .ok_or_else(|| format!("MAP-198D: the login layout has no bg_ground{n}"))
        })
        .collect::<Result<_, _>>()?;
    root.children
        .retain(|child| !background.iter().any(|picture| picture.id == child.id));
    let mut animated = background[0].clone();
    animated.id = "bg_ground".into();
    animated.kind = NodeKind::Image {
        texture: None,
        uv: [0.0; 4],
        animated: true,
        fps: BACKGROUND_FPS,
    };
    let origin = [animated.rect[0], animated.rect[1]];
    animated.children = background
        .iter()
        .enumerate()
        .flat_map(|(n, picture)| {
            let count = if n + 1 == BACKGROUNDS {
                LAST_FRAMES
            } else {
                FRAMES_EACH
            };
            std::iter::repeat_n(frame(picture, origin), count)
        })
        .collect();
    root.children.insert(0, animated);

    let list = root
        .children
        .iter_mut()
        .find(|child| child.id.eq_ignore_ascii_case(WORLD_LIST))
        .ok_or("MAP-198D: the login layout has no world list")?;
    let rows = (1..)
        .take_while(|n| {
            list.children
                .iter()
                .any(|child| child.id.eq_ignore_ascii_case(&format!("server_{n}")))
        })
        .count();
    let at = list
        .children
        .iter()
        .position(|child| child.id.eq_ignore_ascii_case("Img_selected"))
        .ok_or("MAP-198D: the world list has no Img_selected")?;
    let selected = list.children.remove(at);
    for n in (1..=rows).rev() {
        let mut copy = selected.clone();
        copy.id = format!("group_mark_left_{n}");
        let shift = ROW_PITCH * (n as i32 - 1);
        copy.rect[1] += shift;
        copy.rect[3] += shift;
        list.children.insert(at, copy);
    }
    let buttons = list.children.len();
    list.children.retain(|child| {
        !child
            .id
            .get(..9)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("btn_list_"))
    });
    let buttons = buttons - list.children.len();
    // Q-2338: the list's other children, the row bands among them, stay as the client has them.

    let groups = ["Group_introduction_ka", "Group_introduction_el"];
    let first = root
        .children
        .iter()
        .position(|child| groups.iter().any(|group| child.id.eq_ignore_ascii_case(group)))
        .ok_or("MAP-198D: the login layout has no introduction")?;
    let (moved, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut root.children)
        .into_iter()
        .partition(|child| groups.iter().any(|group| child.id.eq_ignore_ascii_case(group)));
    if moved.len() != groups.len() {
        return Err("MAP-198D: the login layout needs both introductions".into());
    }
    root.children = kept;
    // One group of the window's full size, so that both are hidden and shown together with the world list.
    let introduction = LayoutNode {
        kind: NodeKind::Window { styles: Vec::new() },
        id: INTRODUCTION.into(),
        rect: [0, 0, root.rect[2] - root.rect[0], root.rect[3] - root.rect[1]],
        drag: None,
        role: 0,
        tooltip: None,
        sounds: Default::default(),
        resident: Default::default(),
        hidden: false,
        children: moved,
    };
    root.children.insert(first, introduction);
    Ok(buttons)
}

fn reshape_layout(package: &mut Package, id: &str) -> FormatResult<usize> {
    let asset = package.asset(&id.parse()?).ok_or("MAP-198D: no login layout")?;
    let (kind, role) = (asset.kind, asset.role);
    let mut parsed = layout::read(&asset.bytes)?;
    let buttons = reshape(&mut parsed.root)?;
    package.replace(ValidatedAsset::new(Asset {
        id: id.parse()?,
        kind,
        role,
        bytes: layout::write(&parsed)?.into_bytes(),
    })?)?;
    Ok(buttons)
}

/// Q-2468: the later message box without the parts CS has no feature for, its entry hidden.
fn rewrite_message_box(root: &mut LayoutNode) -> Result<(), String> {
    let at = |root: &LayoutNode, id: &str| {
        root.children
            .iter()
            .position(|child| child.id.eq_ignore_ascii_case(id))
            .ok_or_else(|| format!("it has no `{id}`"))
    };
    for id in MESSAGE_BOX_OUT {
        let index = at(root, id)?;
        root.children.remove(index);
    }
    let entry = at(root, MESSAGE_BOX_ENTRY)?;
    root.children[entry].hidden = true;
    Ok(())
}

/// The layout `id` rewritten by `rewrite`, unless that fails, which is returned and leaves the layout as it was.
fn rewrite_layout(
    package: &mut Package,
    id: &str,
    rewrite: fn(&mut LayoutNode) -> Result<(), String>,
) -> FormatResult<Result<(), String>> {
    let asset = package
        .asset(&id.parse()?)
        .ok_or("MAP-198F: no message box layout")?;
    let (kind, role) = (asset.kind, asset.role);
    let mut parsed = layout::read(&asset.bytes)?;
    if let Err(why) = rewrite(&mut parsed.root) {
        return Ok(Err(why));
    }
    package.replace(ValidatedAsset::new(Asset {
        id: id.parse()?,
        kind,
        role,
        bytes: layout::write(&parsed)?.into_bytes(),
    })?)?;
    Ok(Ok(()))
}

/// The front values: the panels centred, the world list's colours.
pub(super) fn values(values: &mut Table) -> FormatResult<()> {
    table_mut(values, "login")?.insert("centre_panels".into(), Value::Boolean(true));
    let list = table_mut(values, "world_list")?;
    list.insert("colour".into(), Value::Integer(0xFFFF_FFFF));
    list.insert("selected_colour".into(), Value::Integer(0xFFFF_E400));
    Ok(())
}

/// The login bindings that differ from KOP-072's: the introduction group and its texts, and the selected-row copies.
pub(super) fn bindings(screens: &mut Table) -> FormatResult<()> {
    let login = table_mut(screens, "login")?;
    let path = |nation: &str, text: &str| {
        Value::String(format!(
            "{INTRODUCTION}/Group_introduction_{nation}/text_{nation}_{text}"
        ))
    };
    login.insert("introduction".into(), Value::String(INTRODUCTION.into()));
    login.insert("king.1".into(), path("ka", "king"));
    login.insert("intro_text.1".into(), path("ka", "introduction"));
    login.insert("king.2".into(), path("el", "king"));
    login.insert("intro_text.2".into(), path("el", "introduction"));
    login.insert(
        "group_mark_left.{n}".into(),
        Value::String(format!("{WORLD_LIST}/group_mark_left_{{n}}")),
    );
    login.insert("group_mark_right.{n}".into(), Value::String(String::new()));
    Ok(())
}

/// Registers the later windows and reshapes the login layout (MAP-198D).
pub(super) fn apply(package: &mut Package, windows: &Windows, report: &mut Report) -> FormatResult<()> {
    let mut boxes = Vec::new();
    for (window, id) in &windows.boxes {
        if *window == MESSAGE_BOX
            && let Err(why) = rewrite_layout(package, id, rewrite_message_box)?
        {
            warn(
                report,
                id,
                format!("MAP-198F (Q-2468): the message box keeps the look's layout: {why}"),
            );
            continue;
        }
        boxes.push((*window, id.clone()));
    }
    register(package, windows, &boxes)?;
    let buttons = reshape_layout(package, &windows.login)?;
    if buttons > 0 {
        warn(
            report,
            &windows.login,
            format!(
                "MAP-198D (Q-2332): the world list's {buttons} row buttons only add a hover picture and are not \
                 converted"
            ),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(id: &str, rect: [i32; 4], texture: &str) -> String {
        format!(
            "[[root.children]]\nkind = \"image\"\ntexture = \"{texture}\"\nuv = [0.0, 0.0, 1.0, 1.0]\nid = \"{id}\"\n\
             rect = {rect:?}\nrole = 0\nresident = \"on_open\"\nhidden = false\n[root.children.sounds]\n"
        )
    }

    /// A login layout of the later client's shape: ten backgrounds, a world list of three rows with its selected-row
    /// picture, row buttons and sub list, two introductions and the account panel. The rows, buttons and texts are
    /// images here: only their ids and places matter.
    fn layout() -> layout::Layout {
        let mut text = String::from(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nstyles = []\nid = \"\"\n\
             rect = [0, 0, 1024, 768]\nrole = 0\nresident = \"on_open\"\nhidden = false\n[root.sounds]\n",
        );
        for n in 0..BACKGROUNDS {
            text += &image(
                &format!("bg_ground{n}"),
                [0, 0, 1024, 768],
                &format!("ui/bg{n}.ktx2"),
            );
        }
        let group = |id: &str, rect: [i32; 4], children: &[(&str, &str, [i32; 4])]| {
            let mut text = format!(
                "[[root.children]]\nkind = \"window\"\nstyles = []\nid = \"{id}\"\nrect = {rect:?}\nrole = 0\n\
                 resident = \"on_open\"\nhidden = false\n[root.children.sounds]\n"
            );
            for (kind, id, rect) in children {
                let extra = match *kind {
                    "image" => "texture = \"ui/mark.ktx2\"\nuv = [0.0, 0.0, 1.0, 1.0]\n",
                    "window" => "styles = []\n",
                    _ => "",
                };
                text += &format!(
                    "[[root.children.children]]\nkind = \"{kind}\"\n{extra}id = \"{id}\"\nrect = {rect:?}\nrole = 0\n\
                     resident = \"on_open\"\nhidden = false\n[root.children.children.sounds]\n"
                );
            }
            text
        };
        text += &group(
            WORLD_LIST,
            [348, 81, 665, 707],
            &[
                ("image", "Btn_list_1", [8, 42, 317, 127]),
                ("image", "Btn_list_2", [8, 65, 317, 150]),
                ("image", "Img_selected", [14, 45, 313, 126]),
                ("image", "server_1", [79, 74, 252, 95]),
                ("image", "server_2", [79, 97, 252, 118]),
                ("image", "server_3", [78, 120, 251, 141]),
                ("window", "Group_ServerListSub", [167, 75, 276, 539]),
            ],
        );
        text += &group(
            "Group_introduction_el",
            [655, 181, 1010, 589],
            &[("image", "text_el_king", [66, 116, 294, 132])],
        );
        text += &group(
            "Group_introduction_ka",
            [23, 181, 378, 588],
            &[("image", "text_ka_king", [66, 116, 294, 132])],
        );
        text += &group("Group_Login", [385, 180, 650, 556], &[]);
        layout::read(text.as_bytes()).unwrap()
    }

    /// MAP-198D (Q-2332): the ten backgrounds become one animated image drawn first, 47 frames at 20 a second (each of
    /// the first nine three times, the last twenty), each frame its picture; the selected-row picture becomes one copy
    /// per row, 23 px apart, where it stood; the row buttons are left out and counted; the rest of the list stays shown (Q-2338); both
    /// introductions move, unchanged, into one group of the window's size where the first stood.
    #[test]
    fn map_198d_the_login_layout_is_reshaped() {
        let mut layout = layout();
        let buttons = reshape(&mut layout.root).unwrap();
        assert_eq!(buttons, 2);
        let root = &layout.root;
        let ids: Vec<&str> = root.children.iter().map(|child| child.id.as_str()).collect();
        assert_eq!(ids, ["bg_ground", WORLD_LIST, INTRODUCTION, "Group_Login"]);

        let background = &root.children[0];
        assert!(matches!(
            background.kind,
            NodeKind::Image { animated: true, fps, texture: None, .. } if fps == BACKGROUND_FPS
        ));
        assert_eq!(background.children.len(), 47);
        let texture = |node: &LayoutNode| match &node.kind {
            NodeKind::Image { texture, .. } => texture.clone().unwrap(),
            _ => panic!("{}", node.id),
        };
        let frames: Vec<String> = background.children.iter().map(texture).collect();
        assert_eq!(frames[..3], ["ui/bg0.ktx2"; 3]);
        assert_eq!(frames[24..27], ["ui/bg8.ktx2"; 3]);
        assert_eq!(frames[27..], ["ui/bg9.ktx2"; 20]);
        assert!(
            background
                .children
                .iter()
                .all(|frame| frame.rect == [0, 0, 1024, 768] && frame.id.is_empty())
        );

        let list = &root.children[1];
        let ids: Vec<&str> = list.children.iter().map(|child| child.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "group_mark_left_1",
                "group_mark_left_2",
                "group_mark_left_3",
                "server_1",
                "server_2",
                "server_3",
                "Group_ServerListSub"
            ]
        );
        assert_eq!(list.children[0].rect, [14, 45, 313, 126]);
        assert_eq!(list.children[2].rect, [14, 91, 313, 172]);
        assert!(!list.children[6].hidden);

        let introduction = &root.children[2];
        assert!(matches!(introduction.kind, NodeKind::Window { .. }));
        assert_eq!(introduction.rect, [0, 0, 1024, 768]);
        let ids: Vec<&str> = introduction
            .children
            .iter()
            .map(|child| child.id.as_str())
            .collect();
        assert_eq!(ids, ["Group_introduction_el", "Group_introduction_ka"]);
        assert_eq!(introduction.children[1].rect, [23, 181, 378, 588]);
        layout::validate_layout(&layout).unwrap();
    }

    /// MAP-198D: a layout without its ten backgrounds, or either introduction, is refused naming the rule.
    #[test]
    fn map_198d_an_unexpected_login_layout_is_refused() {
        let mut layout = layout();
        layout.root.children.retain(|child| child.id != "bg_ground9");
        let error = reshape(&mut layout.root).unwrap_err().to_string();
        assert!(
            error.starts_with("MAP-198D: ") && error.contains("bg_ground9"),
            "{error}"
        );
        let mut layout = self::layout();
        layout
            .root
            .children
            .retain(|child| child.id != "Group_introduction_ka");
        assert!(
            reshape(&mut layout.root)
                .unwrap_err()
                .to_string()
                .starts_with("MAP-198D: ")
        );
    }

    /// MAP-198F (Q-2468): the later message box leaves out its three parts with what is in them and hides its entry;
    /// one without any of them is refused, naming it.
    #[test]
    fn map_198f_q2468_the_later_message_box() {
        // The rewrite looks at ids only, so every control here is a plain group.
        let node = |id: &str, children: &str| {
            format!("[[{children}]]\nkind = \"window\"\nid = \"{id}\"\nrect = [0, 0, 10, 10]\n")
        };
        let mut source = String::from(
            "format = 1\ndesign_size = [360, 296]\n[root]\nkind = \"window\"\nid = \"box\"\nrect = [0, 0, 360, 296]\n",
        );
        for id in [
            "Text_Message",
            "Edit_Common",
            "Btn_Ok",
            "progress_durationtime",
            "Btn_ban",
            "base_item",
        ] {
            source.push_str(&node(id, "root.children"));
        }
        source.push_str(&node("str_itemname", "root.children.children"));
        let parsed = layout::read(source.as_bytes()).unwrap();
        let mut root = parsed.root.clone();
        rewrite_message_box(&mut root).unwrap();
        let ids: Vec<&str> = root.children.iter().map(|child| child.id.as_str()).collect();
        assert_eq!(ids, ["Text_Message", "Edit_Common", "Btn_Ok"]);
        assert!(root.children[1].hidden && !root.children[0].hidden && !root.children[2].hidden);
        let mut root = parsed.root;
        root.children.retain(|child| child.id != "Btn_ban");
        assert_eq!(rewrite_message_box(&mut root).unwrap_err(), "it has no `Btn_ban`");
    }

    /// MAP-198D: `login` (both nations) and `nation_select` name the later layouts, `centre`d; the panels are centred
    /// and the list's colours set; `introduction` binds the added group, the kings and texts sit under it, each row's
    /// mark binds its copy and the right marks are unbound.
    #[test]
    fn map_198d_registry_values_and_bindings() {
        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::toml(
                    registry::ASSET_ID,
                    cs_pack_core::AssetKind::Profile,
                    cs_pack_core::Role::Client,
                    &toml::from_str::<Table>(
                        "[message_box]\nlayout = \"ui/old.cslayout\"\nplace = \"centre_on_show\"\n",
                    )
                    .unwrap(),
                )
                .unwrap(),
            ])
            .unwrap();
        let windows = Windows {
            login: "ui/login.cslayout".into(),
            nation: "ui/nation.cslayout".into(),
            boxes: vec![],
        };
        register(
            &mut package,
            &windows,
            &[("message_box", "ui/box.cslayout".into())],
        )
        .unwrap();
        let table: Table =
            toml::from_slice(&package.asset(&registry::ASSET_ID.parse().unwrap()).unwrap().bytes).unwrap();
        assert_eq!(table["login"]["place"].as_str(), Some("centre"));
        assert_eq!(table["login"]["layout"]["1"].as_str(), Some("ui/login.cslayout"));
        assert_eq!(table["login"]["layout"]["2"].as_str(), Some("ui/login.cslayout"));
        assert_eq!(
            table["nation_select"]["layout"].as_str(),
            Some("ui/nation.cslayout")
        );
        assert_eq!(table["nation_select"]["place"].as_str(), Some("centre"));
        // Q-2468: a box takes its later layout and keeps its place; one the registry has not stays absent.
        assert_eq!(table["message_box"]["layout"].as_str(), Some("ui/box.cslayout"));
        assert_eq!(table["message_box"]["place"].as_str(), Some("centre_on_show"));
        assert!(!table.contains_key("nation_confirm"));

        let mut front: Table = toml::from_str(include_str!("values.toml")).unwrap();
        values(&mut front).unwrap();
        assert_eq!(front["login"]["centre_panels"].as_bool(), Some(true));
        assert_eq!(front["world_list"]["colour"].as_integer(), Some(0xFFFF_FFFF));
        assert_eq!(
            front["world_list"]["selected_colour"].as_integer(),
            Some(0xFFFF_E400)
        );
        assert_eq!(front["world_list"]["separator"].as_str(), Some("|"));

        let mut screens: Table = toml::from_str(include_str!("screens.toml")).unwrap();
        bindings(&mut screens).unwrap();
        let login = &screens["login"];
        assert_eq!(login["introduction"].as_str(), Some(INTRODUCTION));
        assert_eq!(
            login["king.1"].as_str(),
            Some("Group_Introduction/Group_introduction_ka/text_ka_king")
        );
        assert_eq!(
            login["intro_text.2"].as_str(),
            Some("Group_Introduction/Group_introduction_el/text_el_introduction")
        );
        assert_eq!(
            login["group_mark_left.{n}"].as_str(),
            Some("Group_ServerList_01/group_mark_left_{n}")
        );
        assert_eq!(login["group_mark_right.{n}"].as_str(), Some(""));
        assert_eq!(login["account"].as_str(), Some("Group_LogIn/Edit_ID"));
    }
}
