//! Stock UI layouts and window registration (MAP-120–128).

use std::collections::{BTreeMap, BTreeSet};

use crate::index::DataFile;

use cs_formats::layout::{
    self, AreaKind, ButtonMode, Entry, FillDirection, Font, HorizontalAlign, Layout, LayoutNode, NodeKind,
    NodeSounds, Rect, Residency, Text, TextValue, VerticalAlign, WindowStyle,
};
use cs_pack_core::{AssetKind, Role};
use ko_formats::{
    tables::uis::{COLUMN_COUNT, UiRow, UiTable},
    ui::{self, Control, Node, RootKind},
};
use serde_json::{Value, json};

use crate::{
    asset::{Asset, Target},
    cli::sound::{MappedSound, SoundSource},
    index::{ClientIndex, FileClass, extension, fold, relative_key},
    plugin::{
        ConversionContext, Converted, DeviationNote, ErasedParsed, Format, FormatResult, Parsed, Registry,
        TextureUse,
    },
    report::Report,
    texture::{self, TextureInput},
    writer::Package,
};

pub struct LayoutFormat;
pub struct UiTableFormat;

pub(crate) const UI_TABLE: &str = "data/uis_us.tbl";
/// CONV-012 (Q-1567): MAP-725's by-name exceptions, the layouts in no UI-table column that are still converted:
/// the costume preview tabs (MAP-831) and the layouts the client opens by name (MAP-672, Q-1567).
const BY_NAME: [&str; 3] = [
    "ui_us/co_cos_p_us.uif",
    "ui_us/co_check_us.uif",
    "ui_us/co_hotkey_us.uif",
];
const OBSOLETE: &str = "chrselect/char_select.uif";
const TARGET_SHAPE: usize = 16;

pub fn register(registry: &mut Registry) -> FormatResult<()> {
    registry.register(LayoutFormat)?;
    registry.register(UiTableFormat)
}

impl Format for LayoutFormat {
    type Data = Option<ui::Layout>;
    const KIND: &'static str = "uif";
    const EXTENSIONS: &'static [&'static str] = &["uif"];

    /// CONV-012 (Q-1567): layouts from the UI table's columns (its reader names them) plus MAP-725's by-name
    /// exceptions.
    fn roots(&self, index: &ClientIndex) -> Vec<String> {
        UiTableFormat
            .roots(index)
            .into_iter()
            .chain(
                BY_NAME
                    .into_iter()
                    .filter_map(|path| index.lookup(path))
                    .filter(|file| file.class() == FileClass::Data)
                    .map(|file| file.key().to_owned()),
            )
            .collect()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        self.read_named("", file)
    }

    fn read_named(&self, source: &str, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        if source == OBSOLETE {
            return Ok(Parsed {
                data: None,
                references: Vec::new(),
                known_defects: vec!["MAP-127: obsolete character-select layout omitted".into()],
            });
        }
        let data = ui::Layout::read_as(file, root_kind(source))?;
        let mut references = BTreeSet::new();
        let mut known_defects = BTreeSet::new();
        for node in data.root.preorder() {
            references.extend(
                sound_paths(node)
                    .filter(|path| !path.is_empty())
                    .map(str::to_owned),
            );
            if let Control::Image { texture, .. } = &node.control
                && !texture.is_empty()
            {
                if valid_texture_path(texture) {
                    references.insert(texture.clone());
                } else {
                    known_defects.insert(format!("MAP-123: invalid texture reference {texture:?} omitted"));
                }
            }
            let hit = match node.control {
                Control::Button { click_rect, .. } => click_rect,
                _ => [0; 4],
            };
            if [node.region, node.drag_rect, hit].into_iter().any(inverted) {
                known_defects.insert("MAP-120: collapsed a reversed rectangle extent to zero".into());
            }
            match node.control {
                // 51f §1.2.2 (Q-1846): CS draws no Flash; the report names each movie control.
                Control::Flash { .. } => {
                    known_defects.insert(format!(
                        "Q-1846: Flash control {:?} converted as a plain window of its region",
                        node.id
                    ));
                }
                Control::Tooltip {
                    omitted_tail: true, ..
                } => {
                    known_defects.insert("MAP-128: omitted tooltip click sound defaulted to empty".into());
                }
                Control::Text {
                    text_had_errors: true,
                    ..
                } => {
                    known_defects
                        .insert("MAP-124: malformed CP949 label decoded with replacement characters".into());
                }
                _ => {}
            }
        }
        Ok(Parsed {
            data: Some(data),
            references: references.into_iter().collect(),
            known_defects: known_defects.into_iter().collect(),
        })
    }

    fn convert(
        &self,
        source: &str,
        data: &Self::Data,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        let Some(data) = data else {
            return Ok(Converted::default());
        };
        let mut root = convert_node(&data.root, [0, 0], context)?;
        if source.rsplit('/').next() == Some("co_quest_edit_us.uif") {
            hide_prompt_cancel(&mut root);
        }
        hide_never_drawn(source, context.index.version(), &mut root);
        let (login, hidden) = CLASSIC_LOGIN_HIDDEN;
        if crate::version::names_layout(
            context.index.version(),
            login,
            source.rsplit('/').next().unwrap_or(source),
        ) && classic_login_layout(context.index, &root)?
        {
            hide_ids(&mut root, hidden);
        }
        let mut layout = Layout {
            format: layout::FORMAT_VERSION,
            design_size: [1024, 768],
            root,
        };
        crate::profile::helper::hide_unused_map_controls(source, &mut layout.root);
        c7_layout(source, &mut layout.root);
        let deviations = name_unnamed_texts(source, context.index.version(), &mut layout.root);
        if source.rsplit('/').next() == Some("co_fortune_us.uif") {
            let light = Target::Texture.asset_id("ui/cardimg/fx_taro_back_w_0000.dxt")?;
            if context
                .package
                .is_some_and(|package| package.asset(&light).is_some())
            {
                replace_fortune_light(&mut layout.root, light.as_str());
            }
        }
        Ok(Converted {
            assets: vec![Asset {
                id: Target::Layout.asset_id(source)?,
                kind: AssetKind::Layout,
                role: Role::Client,
                bytes: layout::write(&layout)?.into_bytes(),
            }],
            deviations,
        })
    }

    fn inspect(&self, data: &Self::Data) -> FormatResult<Value> {
        Ok(json!({ "node_count": data.as_ref().map(|layout| layout.root.preorder().count()) }))
    }
}

pub(crate) fn root_kind(key: &str) -> RootKind {
    match key.rsplit('/').next() {
        Some("co_tooltip_us.uif") => RootKind::Tooltip,
        _ => RootKind::Window,
    }
}

// MAP-742 and MAP-843: disambiguate numeric controls before string IDs are assigned.
fn c7_layout(source: &str, root: &mut LayoutNode) {
    fn familiar_controls(node: &mut LayoutNode, inventory: bool) {
        if inventory
            && node.id.eq_ignore_ascii_case("feeding_message")
            && let Some(question) = node
                .children
                .iter_mut()
                .find(|child| child.id.is_empty() && matches!(child.kind, NodeKind::Text(_)))
        {
            question.id = "text_msg".into();
        }
        node.children.retain(|child| {
            let [left, top, ..] = child.rect;
            !(inventory
                && child.id.is_empty()
                && matches!(
                    (&child.kind, [left, top]),
                    (
                        NodeKind::Area {
                            area_kind: AreaKind::Number(14)
                        },
                        [130, 157]
                    ) | (
                        NodeKind::Area {
                            area_kind: AreaKind::Number(0)
                        },
                        [152, 354]
                    )
                ))
        });
        for child in &mut node.children {
            if let Ok(index) = child.id.parse::<u8>() {
                let prefix = match (&child.kind, inventory, index) {
                    (
                        NodeKind::Area {
                            area_kind: AreaKind::Number(14),
                        },
                        true,
                        0..=6,
                    ) => "place",
                    (
                        NodeKind::Area {
                            area_kind: AreaKind::Number(13),
                        },
                        true,
                        0..=27,
                    ) => "bag",
                    (NodeKind::Text(_), true, 0..=27) => "count",
                    (
                        NodeKind::Area {
                            area_kind: AreaKind::Number(15),
                        },
                        false,
                        0..=9,
                    ) => "skill",
                    _ => "",
                };
                if !prefix.is_empty() {
                    child.id = format!("{prefix}_{index}");
                }
            }
            familiar_controls(child, inventory);
        }
    }

    fn seal_info(node: &mut LayoutNode) {
        for id in ["1", "4"] {
            let first = node
                .children
                .iter()
                .enumerate()
                .filter(|(_, child)| child.id == id && matches!(child.kind, NodeKind::Area { .. }))
                .min_by_key(|(_, child)| child.rect[0]);
            if let Some((index, child)) = first
                && child.rect[0] <= 1
                && node.children.iter().enumerate().any(|(other, child)| {
                    other != index && child.id == id && matches!(child.kind, NodeKind::Area { .. })
                })
            {
                node.children.remove(index);
            }
        }
        if node.id.starts_with("str_skill_") {
            node.hidden = true;
        }
        for child in &mut node.children {
            seal_info(child);
        }
    }

    match source.rsplit('/').next() {
        Some("co_pet_page_inventory_us.uif") => familiar_controls(root, true),
        Some("co_pet_page_skil_us.uif") => familiar_controls(root, false),
        Some("co_character_seal_tooltip_us.uif") => seal_info(root),
        Some("co_pet_hpbar_us.uif") if root.find_child("area_statuses").is_none() => {
            root.children.push(LayoutNode {
                kind: NodeKind::Area {
                    area_kind: AreaKind::Number(0),
                },
                id: "area_statuses".into(),
                rect: [0, 70, 146, 86],
                drag: None,
                role: 0,
                tooltip: None,
                sounds: NodeSounds::default(),
                resident: Residency::OnOpen,
                hidden: false,
                children: vec![],
            });
        }
        _ => {}
    }
}

/// CONV-062 (Q-1963): names a version's unnamed text control by meaning (`version::unnamed_texts`), as MAP-742 names
/// `text_msg`. The control is an unnamed text among the direct children of a node with the rule's parent ID that also
/// holds every sibling ID the rule lists. Exactly one such control in the layout is named, and the naming is reported;
/// any other count is reported and leaves the layout as it is.
pub(crate) fn name_unnamed_texts(
    source: &str,
    version: crate::version::ClientVersion,
    root: &mut LayoutNode,
) -> Vec<DeviationNote> {
    fn candidates(
        node: &LayoutNode,
        rule: &crate::version::UnnamedText,
        path: &mut Vec<usize>,
        found: &mut Vec<Vec<usize>>,
    ) {
        let has = |id: &str| {
            node.children
                .iter()
                .any(|child| child.id.eq_ignore_ascii_case(id))
        };
        if node.id.eq_ignore_ascii_case(rule.parent) && rule.siblings.iter().all(|id| has(id)) {
            for (index, child) in node.children.iter().enumerate() {
                if child.id.is_empty() && matches!(child.kind, NodeKind::Text(_)) {
                    found.push(path.iter().copied().chain([index]).collect());
                }
            }
        }
        for (index, child) in node.children.iter().enumerate() {
            path.push(index);
            candidates(child, rule, path, found);
            path.pop();
        }
    }
    let file = source.rsplit('/').next().unwrap_or(source);
    let mut notes = Vec::new();
    for rule in crate::version::unnamed_texts(version)
        .iter()
        .filter(|rule| crate::version::names_layout(version, rule.file, file))
    {
        let mut found = Vec::new();
        candidates(root, rule, &mut Vec::new(), &mut found);
        let reason = if let [path] = found.as_slice() {
            let node = path
                .iter()
                .fold(&mut *root, |node, &index| &mut node.children[index]);
            node.id = rule.name.into();
            format!(
                "named the {version} unnamed text under {} {} (Q-1963)",
                rule.parent, rule.name
            )
        } else {
            format!(
                "left the {version} {} unnamed: {} unnamed texts under {} match, not one (Q-1963)",
                rule.name,
                found.len(),
                rule.parent
            )
        };
        notes.push(DeviationNote {
            requirement: "CONV-062".into(),
            reason,
        });
    }
    notes
}

fn replace_fortune_light(node: &mut LayoutNode, asset: &str) {
    if node.id.eq_ignore_ascii_case("img_cardback_light")
        && let NodeKind::Image { texture, .. } = &mut node.kind
    {
        *texture = Some(asset.into());
    }
    for child in &mut node.children {
        replace_fortune_light(child, asset);
    }
}

/// MAP-210 "Controls that start hidden": the stock client hides these at load, so they are written hidden (LAY-002) and
/// the behaviour that owns one shows it. The HP bar's mail icons; the chat window's filter base, second entry frame
/// (never drawn, KOP-086, Q-1396) and knights button (KOP-082); the minimap's war map groups and button (WKC-021);
/// the target bar's trailing health bars; the seal window's answer-field name pieces and placeholder text, which the
/// stock client never shows (51m §7.5, Q-2021); the older login's portal marks and premium line (MAP-198B, Q-2258).
const START_HIDDEN: &[(&str, &[&str])] = &[
    ("co_hpbar_us.uif", &["img_mail_normal", "img_mail_on"]),
    (
        "co_chatting_box_us.uif",
        &["base_filter", "img_edit2", "btn_knights"],
    ),
    (
        "co_minimap_us.uif",
        &[
            "Group_Mark",
            "Group_Note",
            "Group_WarMap",
            "Group_Toggle",
            "Btn_WarMap",
        ],
    ),
    (
        "co_targetbar_us.uif",
        &["Progress_HP_slow", "Progress_HP_drop", "Progress_HP_lasting"],
    ),
    ("co_item_seal_us.uif", &["img_name0", "img_name1", "str_finname"]),
];

/// MAP-198B: the older login's portal marks and premium line, hidden only where the login is drawn in the classic
/// form (Q-2265); a client whose login window has its own layout (1.298's) keeps the older one as it is.
const CLASSIC_LOGIN_HIDDEN: (&str, &[&str]) = ("co_login_us.uif", &["Img_Daum", "Img_MGame", "premium"]);

/// MAP-198B: whether `root`, an older login layout, is drawn in the classic form: the pinned engine declares the whole
/// form, the client ships no layout the UI table names for the login window, so the older one serves it (MAP-198A),
/// and the layout has the form's controls (`version::OLDER_FORMS`).
fn classic_login_layout(index: &crate::index::ClientIndex, root: &LayoutNode) -> FormatResult<bool> {
    let form = crate::version::OLDER_FORMS
        .iter()
        .find(|form| form.window == "login")
        .ok_or("MAP-198B: no login form")?;
    Ok(crate::profile::front::form_complete(form)?
        && window_layouts(index, |name| name == "login")
            .iter()
            .all(|path| index.lookup(path).is_none())
        && form
            .controls
            .iter()
            .all(|control| root.find_path(control.split('/')).is_some()))
}

fn hide_ids(node: &mut LayoutNode, ids: &[&str]) {
    if ids.iter().any(|id| node.id.eq_ignore_ascii_case(id)) {
        node.hidden = true;
    }
    for child in &mut node.children {
        hide_ids(child, ids);
    }
}

fn hide_never_drawn(source: &str, version: crate::version::ClientVersion, root: &mut LayoutNode) {
    let file = source.rsplit('/').next().unwrap_or(source);
    for (_, ids) in START_HIDDEN
        .iter()
        .chain(crate::version::start_hidden(version))
        .filter(|(name, _)| crate::version::names_layout(version, name, file))
    {
        hide_ids(root, ids);
    }
}

fn hide_prompt_cancel(node: &mut LayoutNode) {
    if node.id == "Btn_Cancel" {
        node.hidden = true;
    }
    for child in &mut node.children {
        hide_prompt_cancel(child);
    }
}

fn sound_paths(node: &Node) -> impl Iterator<Item = &str> {
    let (hover, click, typing) = control_sounds(&node.control);
    [node.open_sound.as_str(), &node.close_sound, hover, click, typing].into_iter()
}

fn valid_texture_path(reference: &str) -> bool {
    let path = fold(reference);
    !path.contains("load fail.") && relative_key(&path).is_some()
}

fn control_sounds(control: &Control) -> (&str, &str, &str) {
    match control {
        Control::Button {
            hover_sound,
            click_sound,
            ..
        } => (hover_sound, click_sound, ""),
        Control::Entry {
            click_sound,
            typing_sound,
        } => ("", click_sound, typing_sound),
        Control::Tooltip { click_sound, .. } | Control::Static { click_sound } => ("", click_sound, ""),
        _ => ("", "", ""),
    }
}

pub(crate) fn texture_references(layout: &ui::Layout) -> impl Iterator<Item = &str> {
    layout.root.preorder().filter_map(|node| match &node.control {
        Control::Image { texture, .. } if valid_texture_path(texture) => Some(texture.as_str()),
        _ => None,
    })
}

pub(crate) fn texture_sources<'a>(
    index: &'a ClientIndex,
    parsed: &BTreeMap<String, ErasedParsed>,
) -> BTreeSet<&'a str> {
    parsed
        .values()
        .filter_map(|data| data.data.downcast_ref::<Option<ui::Layout>>()?.as_ref())
        .flat_map(texture_references)
        .filter_map(|reference| {
            let file = index.lookup(reference)?;
            (file.class() == FileClass::Data).then(|| file.key())
        })
        .collect()
}

pub(crate) fn preserve_textures(
    index: &ClientIndex,
    parsed: &BTreeMap<String, ErasedParsed>,
    uses: &mut BTreeMap<&str, TextureUse>,
) {
    for key in texture_sources(index, parsed) {
        if let Some(usage) = uses.get_mut(key) {
            usage.character_first = false;
            usage.mixed = false;
        }
    }
}

fn convert_node(node: &Node, parent: [i32; 2], context: &ConversionContext<'_>) -> FormatResult<LayoutNode> {
    let bit = |mask| node.style & mask != 0_u32;
    let (hover, click, typing) = control_sounds(&node.control);
    let sounds = NodeSounds {
        open: sound(&node.open_sound, context)?,
        close: sound(&node.close_sound, context)?,
        hover: sound(hover, context)?,
        click: sound(click, context)?,
        typing: sound(typing, context)?,
    };
    let kind = match &node.control {
        // 51f §1.2.2 (Q-1846): a frame bar and a Flash movie convert as plain windows of their regions.
        Control::Window | Control::FrameBar | Control::Flash { .. } => NodeKind::Window {
            styles: [
                (0x1, WindowStyle::AlwaysOnTop),
                (0x4, WindowStyle::NeverFocus),
                (0x8, WindowStyle::HidesOthers),
                (0x10, WindowStyle::KeepOnHideAll),
                (0x20, WindowStyle::HideOnMove),
                (0x40, WindowStyle::DockLeft),
                (0x80, WindowStyle::DockRight),
                (0x100, WindowStyle::ExclusiveMouse),
            ]
            .into_iter()
            .filter_map(|(mask, style)| bit(mask).then_some(style))
            .collect(),
        },
        Control::Button { click_rect, .. } => NodeKind::Button {
            mode: if bit(0x20000) {
                ButtonMode::Toggle
            } else {
                ButtonMode::Push
            },
            hit: (*click_rect != node.region)
                .then(|| relative_rect(*click_rect, parent))
                .transpose()?,
        },
        Control::Static { .. } => NodeKind::Static,
        Control::Progress => NodeKind::Progress {
            direction: match node.style & 0xe0000000 {
                0x20000000 => FillDirection::Left,
                0x40000000 => FillDirection::Down,
                0x80000000 => FillDirection::Up,
                _ => FillDirection::Right,
            },
        },
        Control::Image {
            texture,
            uv,
            frame_rate,
        } => {
            let (texture, uv) = image(texture, *uv, context)?;
            NodeKind::Image {
                texture,
                uv,
                animated: bit(0x10000),
                fps: *frame_rate,
            }
        }
        Control::ScrollBar => NodeKind::Scrollbar {
            vertical: node.style != 0x10000,
        },
        Control::Text {
            font,
            color,
            text,
            line_spacing,
            ..
        } => NodeKind::Text(Text {
            font: font.as_ref().map_or_else(
                || ui_font(16, false, false),
                |font| ui_font(font.point_size, font.flags & 1 != 0, font.flags & 2 != 0),
            ),
            colour: *color,
            text: literal(text),
            line_spacing: line_spacing.unwrap_or(0),
            single_line: bit(0x100000),
            align: if bit(0x800000) {
                HorizontalAlign::Centre
            } else if bit(0x400000) {
                HorizontalAlign::Right
            } else {
                HorizontalAlign::Left
            },
            valign: if bit(0x4000000) {
                VerticalAlign::Middle
            } else if bit(0x2000000) {
                VerticalAlign::Bottom
            } else {
                VerticalAlign::Top
            },
            shadow: bit(0x8000000),
        }),
        Control::TrackBar => NodeKind::Slider {
            vertical: bit(0x20000),
        },
        Control::Entry { .. } => NodeKind::Entry(Entry {
            text: Text {
                font: ui_font(16, false, false),
                colour: u32::MAX,
                text: None,
                line_spacing: 0,
                single_line: !bit(0x80000000),
                align: HorizontalAlign::Left,
                valign: VerticalAlign::Top,
                shadow: false,
            },
            password: bit(0x10000000),
            digits: bit(0x20000000),
            multi_line: bit(0x80000000),
            auto_scroll: bit(0x1000000),
            replace_on_first_key: bit(0x40000000),
            max_bytes: u16::MAX,
        }),
        Control::HotArea { kind } => NodeKind::Area {
            area_kind: AreaKind::Number(u16::try_from(*kind)?),
        },
        Control::Tooltip { .. } => NodeKind::Tooltip,
        Control::List { font } => NodeKind::List {
            font: font.as_ref().map_or_else(
                || ui_font(10, false, false),
                |font| ui_font(font.point_size, font.bold != 0, font.italic != 0),
            ),
            row_colour: font.as_ref().map_or(u32::MAX, |font| font.color),
        },
        Control::Tree => NodeKind::Tree,
        Control::TreeNode => NodeKind::TreeNode,
    };
    let mut ordered: Vec<_> = node.children.iter().collect();
    if matches!(kind, NodeKind::Image { animated: true, .. }) {
        let is_frame = |child: &&Node| matches!(child.control, Control::Image { .. });
        let mut frames: Vec<_> = ordered.iter().copied().filter(is_frame).collect();
        frames.sort_by_key(|frame| frame.role_index);
        ordered
            .iter_mut()
            .filter(|child| is_frame(child))
            .zip(frames)
            .for_each(|(slot, frame)| *slot = frame);
    }
    // MAP-120 (Q-1789): a button's state images (its image children with roles 0 to 3, 51f 1.3) come first, and its
    // other children follow in file order: the stock button draws its current state image, then its other children.
    if matches!(kind, NodeKind::Button { .. }) {
        ordered.sort_by_key(|child| !is_state_image(child));
    }
    let children = ordered
        .into_iter()
        .map(|child| convert_node(child, [node.region[0], node.region[1]], context))
        .collect::<FormatResult<Vec<_>>>()?;
    Ok(LayoutNode {
        kind,
        id: node.id.clone(),
        rect: relative_rect(node.region, parent)?,
        drag: (node.drag_rect != [0; 4])
            .then(|| relative_rect(node.drag_rect, parent))
            .transpose()?,
        role: node.role_index,
        tooltip: literal(&node.tooltip_text),
        sounds,
        resident: match node.texture_residency {
            None | Some(0) => Residency::OnOpen,
            Some(1) => Residency::Always,
            Some(2) => Residency::Linger,
            Some(other) => return Err(format!("MAP-125: unsupported residency {other}").into()),
        },
        hidden: false,
        children,
    })
}

/// A button's state image (51f 1.3): an image child with role 0 (normal), 1 (pressed), 2 (hover) or 3 (disabled).
fn is_state_image(child: &Node) -> bool {
    matches!(child.control, Control::Image { .. }) && child.role_index <= 3
}

fn inverted([left, top, right, bottom]: Rect) -> bool {
    right < left || bottom < top
}

fn relative_rect(rect: Rect, origin: [i32; 2]) -> FormatResult<Rect> {
    let mut relative = rect;
    for (value, base) in relative.iter_mut().zip(origin.into_iter().cycle()) {
        *value = value
            .checked_sub(base)
            .ok_or("MAP-120: relative rectangle overflow")?;
    }
    if relative
        .iter()
        .any(|value| !(-layout::MAX_RECT_COORD..=layout::MAX_RECT_COORD).contains(value))
    {
        return Err("LAY-003: relative rectangle exceeds the coordinate limit".into());
    }
    relative[2] = relative[2].max(relative[0]);
    relative[3] = relative[3].max(relative[1]);
    Ok(relative)
}

/// MAP-124: a layout string as written. U+24D2 ⓒ is written as © U+00A9 (Q-2152): cp949 has no ©, so Korean-made
/// text uses ⓒ for it.
fn literal(text: &str) -> Option<TextValue> {
    (!text.is_empty()).then(|| {
        TextValue::Literal(crate::strings::rewrite_markup(
            &text.replace('\u{24D2}', "\u{A9}"),
        ))
    })
}

fn ui_font(size: u32, bold: bool, italic: bool) -> Font {
    Font {
        role: "ui".into(),
        size: size as f32,
        bold,
        italic,
    }
}

fn image(
    reference: &str,
    uv: [f32; 4],
    context: &ConversionContext<'_>,
) -> FormatResult<(Option<String>, [f32; 4])> {
    if valid_texture_path(reference)
        && let Some(asset) = texture::referenced_asset_id(context, reference, None)?
        && context
            .package
            .is_some_and(|package| package.asset(&asset).is_some())
    {
        let extent = match context.reference::<TextureInput>(reference) {
            Some(TextureInput::Dxt(record)) => record
                .levels
                .first()
                .map(|level| (level.layout.width, level.layout.height)),
            Some(TextureInput::Direct(image)) => Some((image.width, image.height)),
            _ => None,
        };
        if let Some((w, h)) = extent {
            return Ok((
                Some(asset.to_string()),
                [
                    uv[0] * w as f32,
                    uv[1] * h as f32,
                    uv[2] * w as f32,
                    uv[3] * h as f32,
                ],
            ));
        }
    }
    Ok((None, uv))
}

fn sound(reference: &str, context: &ConversionContext<'_>) -> FormatResult<Option<String>> {
    if reference.is_empty() {
        return Ok(None);
    }
    let Some(source) = context.resolve(reference) else {
        return Ok(None);
    };
    if context.reference::<SoundSource>(source).is_none() {
        return Ok(None);
    }
    let id = MappedSound::new(context.index, source)?.id;
    let encoded = cs_pack_core::folder::AudioSource::resolve(&id, false)?;
    Ok(encoded
        .filter(|_| {
            context
                .package
                .is_some_and(|package| package.asset(&id).is_some())
        })
        .map(|(_, id)| id.to_string()))
}

impl Format for UiTableFormat {
    type Data = UiTable;
    const KIND: &'static str = "ui_table";
    const EXTENSIONS: &'static [&'static str] = &[];
    const PATHS: &'static [&'static str] = &[UI_TABLE];

    fn roots(&self, index: &ClientIndex) -> Vec<String> {
        index
            .lookup(UI_TABLE)
            .map(|_| UI_TABLE.to_owned())
            .into_iter()
            .collect()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        let data = UiTable::read(file)?;
        let references = data
            .rows
            .iter()
            .flat_map(|row| {
                (2..=COLUMN_COUNT)
                    // MAP-700's column 22 and MAP-819's and MAP-445's columns name layouts that are not converted.
                    .filter(|&column| column != 22 && !windows::unconverted(column))
                    .filter_map(move |column| row.path(column))
                    .filter(|path| !path.is_empty())
                    .map(str::to_owned)
            })
            .collect::<BTreeSet<_>>();
        Ok(Parsed {
            data,
            references: references.into_iter().collect(),
            known_defects: Vec::new(),
        })
    }

    fn convert(
        &self,
        _source: &str,
        data: &Self::Data,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        let (bytes, substituted_report_check, generated_buff_bar, cornered) = window_registry(data, context)?;
        let mut assets = vec![Asset {
            id: layout::registry::ASSET_ID.parse()?,
            kind: AssetKind::Profile,
            role: Role::Client,
            bytes,
        }];
        if generated_buff_bar {
            assets.push(Asset {
                id: windows::GENERATED_BUFF_BAR.parse()?,
                kind: AssetKind::Layout,
                role: Role::Client,
                bytes: windows::GENERATED_BUFF_BAR_LAYOUT.as_bytes().to_vec(),
            });
        }
        Ok(Converted {
            assets,
            deviations: substituted_report_check
                .then(|| DeviationNote {
                    requirement: "MAP-672".into(),
                    reason: "report_check uses ui_us/co_check_us.uif for missing ui_us/co_check.uif".into(),
                })
                .into_iter()
                .chain(generated_buff_bar.then(|| DeviationNote {
                    requirement: "MAP-156".into(),
                    reason: format!(
                        "the client has no co_buffer: buff_bar takes the generated {} (an empty img_bar, Q-2172)",
                        windows::GENERATED_BUFF_BAR
                    ),
                }))
                // MAP-636 (Q-2584): a window that would open in the screen's corner, as no `place` or dock puts it.
                .chain((!cornered.is_empty()).then(|| DeviationNote {
                    requirement: "MAP-636".into(),
                    reason: format!(
                        "Q-2584: {} start within 8 px of the corner with no place and are not placed by their \
                         behaviour",
                        cornered.join(", ")
                    ),
                }))
                .collect(),
        })
    }

    fn inspect(&self, data: &Self::Data) -> FormatResult<Value> {
        Ok(json!({ "rows": data.rows_read(), "columns": COLUMN_COUNT }))
    }
}

#[path = "layout/windows.rs"]
mod windows;
pub(crate) use windows::GENERATED_BUFF_BAR;

/// CONV-056: the layouts the UI table names for the HUD's windows (the engine's HUD roles), for a preview of the HUD.
pub(crate) fn hud_layouts(index: &ClientIndex) -> FormatResult<Vec<String>> {
    let roles: BTreeSet<&str> = cs_profile::engine::hud::WindowRole::ALL
        .iter()
        .map(|role| role.name())
        .collect();
    Ok(window_layouts(index, |name| roles.contains(name)))
}

/// The layout files the UI table names for the windows `wanted` takes, by the window names MAP-198 registers.
pub(crate) fn window_layouts(index: &ClientIndex, wanted: impl Fn(&str) -> bool) -> Vec<String> {
    // A UI table that is missing or does not read gives no layouts; the run's report says why (CONV-056, Q-1853).
    let Ok(table) = index.open(UI_TABLE).and_then(UiTable::read) else {
        return Vec::new();
    };
    let paths: BTreeSet<String> = table
        .rows
        .iter()
        .flat_map(|row| {
            (2..=COLUMN_COUNT)
                .filter(|&column| windows::window_name(column).is_some_and(&wanted))
                .filter_map(move |column| row.path(column))
        })
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect();
    paths.into_iter().collect()
}

/// CONV-056 (Q-1853): the words that open the report line of a run that converts the UI table and wrote no window
/// registry.
pub(crate) const NO_REGISTRY: &str = "no window registry";

/// The general reason a stock table in another column layout does not read (ko-formats' column check).
const COLUMN_CHECK: &str = "unexpected stock table columns";

/// CONV-056 (Q-1853): the report line of a run that converts the UI table and wrote no window registry: the UI table
/// looked for, and what the client has instead (its other `UIs` tables, or the table's own column count). One line
/// per cause (Q-1855): for a UI table in another column layout it takes the place of the column check's line.
pub(crate) fn report_no_registry(index: &ClientIndex, report: &mut crate::report::Report) {
    let (line, other_layout) = no_registry(index);
    if other_layout {
        report
            .errors
            .retain(|error| !(error.file == line.file && error.reason.contains(COLUMN_CHECK)));
    }
    report.errors.insert(line);
}

/// The CONV-056 line, and whether it names a UI table in another column layout.
fn no_registry(index: &ClientIndex) -> (crate::report::FileError, bool) {
    use std::io::Read;
    let tail = |tail: &str| {
        if tail.is_empty() {
            "no language tail".to_owned()
        } else {
            format!("language tail {tail}")
        }
    };
    let mut other_layout = false;
    let (file, why) = match index.lookup(UI_TABLE) {
        Some(file) => {
            let mut header = Vec::new();
            let columns = index
                .open(file.key())
                .and_then(|opened| opened.take(1 << 20).read_to_end(&mut header))
                .and_then(|_| ko_formats::tbl::columns(&header));
            let why = match columns {
                Ok(columns) if columns.len() != COLUMN_COUNT => {
                    other_layout = true;
                    format!(
                        "the UI table has {} columns, not the {COLUMN_COUNT} of the {} layout it is read in",
                        columns.len(),
                        index.version()
                    )
                }
                Ok(_) => "the UI table did not convert: see its other lines".to_owned(),
                Err(error) => format!("the UI table does not read as a table: {error}"),
            };
            (file.key().to_owned(), why)
        }
        None => {
            let found: Vec<String> = index
                .tails_found()
                .iter()
                .map(|found| format!("data/uis{found}.tbl"))
                .collect();
            let has = if found.is_empty() {
                "the client has no UIs table".to_owned()
            } else {
                format!("the client has {}", found.join(", "))
            };
            (
                format!("data/uis{}.tbl", index.tail()),
                format!("the UI table is missing ({}); {has}", tail(index.tail())),
            )
        }
    };
    let line = crate::report::FileError {
        file,
        stage: crate::report::ErrorStage::Read,
        reason: format!("CONV-056: {NO_REGISTRY}: {why}"),
    };
    (line, other_layout)
}

use windows::window_registry;
pub(crate) use windows::{align_status_pages, edge_x, unconverted_file, window_column};

pub(crate) fn report_textures(context: &ConversionContext<'_>, package: &Package, report: &mut Report) {
    // LAY-051 derives the sampler from layout use, even when another asset uses the same texture.
    report.ui_point_textures = context
        .parsed
        .iter()
        .filter_map(|(source, parsed)| {
            let layout = parsed.data.downcast_ref::<Option<ui::Layout>>()?.as_ref()?;
            package.asset(&Target::Layout.asset_id(source).ok()?)?;
            Some(layout)
        })
        .flat_map(texture_references)
        .filter_map(|reference| {
            texture::referenced_asset_id(context, reference, None)
                .ok()
                .flatten()
        })
        .filter(|id| package.asset(id).is_some())
        .map(|id| id.to_string())
        .collect();
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::version::ClientVersion;

    // TST-044 (Q-1396): MAP-210 starts the chat window's `img_edit2` hidden; other layouts keep it.
    #[test]
    fn map_210_chat_second_entry_frame_starts_hidden_q_1396() {
        let leaf = |id: &str| LayoutNode {
            kind: NodeKind::Static,
            id: id.into(),
            rect: [0, 0, 1, 1],
            drag: None,
            role: 0,
            tooltip: None,
            sounds: NodeSounds::default(),
            resident: Residency::OnOpen,
            hidden: false,
            children: vec![],
        };
        let tree = || {
            let mut root = leaf("chat");
            root.children = vec![leaf("img_edit1"), leaf("IMG_Edit2")];
            root
        };
        let mut chat = tree();
        hide_never_drawn("ui_us/co_chatting_box_us.uif", ClientVersion::Ko1534, &mut chat);
        assert!(!chat.children[0].hidden);
        assert!(chat.children[1].hidden);
        let mut other = tree();
        hide_never_drawn("ui_us/co_chat_name_us.uif", ClientVersion::Ko1534, &mut other);
        assert!(!other.children[1].hidden);
    }

    // MAP-210 (Q-2021): all 16 controls that start hidden are written hidden in their window's layout, nested or not, and
    // their siblings and the same names in other layouts stay shown.
    #[test]
    fn map_210_controls_that_start_hidden() {
        let leaf = |id: &str| LayoutNode {
            kind: NodeKind::Static,
            id: id.into(),
            rect: [0, 0, 1, 1],
            drag: None,
            role: 0,
            tooltip: None,
            sounds: NodeSounds::default(),
            resident: Residency::OnOpen,
            hidden: false,
            children: vec![],
        };
        let mut total = 0;
        for &(file, ids) in START_HIDDEN {
            let tree = || {
                let mut group = leaf("Group_Base");
                group.children = ids.iter().map(|id| leaf(&id.to_ascii_lowercase())).collect();
                let mut root = leaf("window");
                root.children = vec![leaf("kept"), group];
                root
            };
            let mut root = tree();
            hide_never_drawn(
                &format!("ui_us/{}", file.to_ascii_uppercase()),
                ClientVersion::Ko1534,
                &mut root,
            );
            assert!(!root.children[0].hidden, "{file}");
            assert!(!root.children[1].hidden, "{file}");
            assert!(root.children[1].children.iter().all(|node| node.hidden), "{file}");
            total += root.children[1].children.len();
            let mut other = tree();
            hide_never_drawn("ui_us/co_other_us.uif", ClientVersion::Ko1534, &mut other);
            assert!(
                other.children[1].children.iter().all(|node| !node.hidden),
                "{file}"
            );
        }
        // The older login's three hidden with the classic form are not among them (MAP-198B, Q-2265).
        assert_eq!(total, 16);
    }

    /// A converted inventory layout whose `area_samma` holds the destroy panel: `img_Destroy`, the texts `texts` (an
    /// empty ID is an unnamed text), the buttons `buttons` and an unnamed image, read through the converted-layout
    /// reader.
    pub(crate) fn destroy_panel(texts: &[&str], buttons: &[&str]) -> LayoutNode {
        let mut source = String::from(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 350, 400]\n\
             [[root.children]]\nid = \"area_samma\"\nkind = \"area\"\narea_kind = 0\nrect = [313, 270, 348, 305]\n\
             [[root.children.children]]\nid = \"img_Destroy\"\nkind = \"image\"\nrect = [-217, -73, 17, 23]\n",
        );
        for id in texts {
            source.push_str(&format!(
                "[[root.children.children]]\nid = \"{id}\"\nkind = \"text\"\nrect = [-202, -54, 6, -31]\n\
                 font = {{ role = \"ui\", size = 9.0, bold = true }}\n"
            ));
        }
        for id in buttons {
            source.push_str(&format!(
                "[[root.children.children]]\nid = \"{id}\"\nkind = \"button\"\nrect = [-188, -12, -131, 5]\n"
            ));
        }
        // An unnamed image in the panel and an unnamed text outside it never match.
        source.push_str(
            "[[root.children.children]]\nid = \"\"\nkind = \"image\"\nrect = [-217, -73, 17, 23]\n",
        );
        source.push_str(
            "[[root.children]]\nid = \"\"\nkind = \"text\"\nrect = [0, 0, 10, 10]\nfont = { role = \"ui\", size = 9.0 }\n",
        );
        layout::read(source.as_bytes()).unwrap().root
    }

    /// CONV-062 (Q-1963): in the 1.298 nation-1 inventory, the one unnamed text under `area_samma` beside
    /// `img_Destroy`, `btn_Destroy_ok` and `btn_Destroy_cancel` is named `string_Destroy`, and the naming is reported.
    /// No match, two matches or a missing sibling are reported and leave the layout as it is. A 1534 conversion, and
    /// the nation-2 inventory, are left as they are with nothing reported.
    #[test]
    fn conv_062_the_1298_destroy_question_text_is_named_q_1963() {
        const BUTTONS: [&str; 2] = ["btn_Destroy_ok", "btn_Destroy_cancel"];
        let ids = |root: &LayoutNode| -> Vec<String> {
            fn walk(node: &LayoutNode, out: &mut Vec<String>) {
                out.push(node.id.clone());
                node.children.iter().for_each(|child| walk(child, out));
            }
            let mut out = Vec::new();
            walk(root, &mut out);
            out
        };
        let file = "UI_US/Ka_Inventory_us.uif";

        let mut root = destroy_panel(&[""], &BUTTONS);
        let notes = name_unnamed_texts(file, ClientVersion::Ko1298, &mut root);
        let panel = root.find_child("area_samma").unwrap();
        assert_eq!(panel.children[1].id, "string_Destroy");
        assert!(matches!(panel.children[1].kind, NodeKind::Text(_)));
        assert_eq!(root.children[1].id, "", "the text outside the panel");
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].requirement, "CONV-062");
        assert!(
            notes[0]
                .reason
                .starts_with("named the ko1298 unnamed text under area_samma string_Destroy")
        );

        for (texts, buttons, count) in [
            (&["", ""][..], &BUTTONS[..], 2),
            (&["string_Destroy"][..], &BUTTONS[..], 0),
            (&[""][..], &BUTTONS[..1], 0),
        ] {
            let mut root = destroy_panel(texts, buttons);
            let before = ids(&root);
            let notes = name_unnamed_texts(file, ClientVersion::Ko1298, &mut root);
            assert_eq!(ids(&root), before, "{texts:?} {buttons:?}");
            assert_eq!(notes.len(), 1);
            assert!(
                notes[0].reason.contains(&format!(
                    "left the ko1298 string_Destroy unnamed: {count} unnamed texts"
                )),
                "{}",
                notes[0].reason
            );
        }

        for (file, version) in [
            (file, ClientVersion::Ko1534),
            ("ui_us/el_inventory_us.uif", ClientVersion::Ko1298),
        ] {
            let mut root = destroy_panel(&[""], &BUTTONS);
            let before = ids(&root);
            assert!(name_unnamed_texts(file, version, &mut root).is_empty());
            assert_eq!(ids(&root), before);
        }
    }

    /// GST-059 (Q-2263): the 1.298 world list's row arrows are written hidden in both nations' login layouts; a 1534
    /// client's layout of the same name hides nothing.
    #[test]
    fn gst_059_the_1298_world_list_row_arrows_are_hidden_q_2263() {
        let mut source = String::from(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 1024, 768]\n",
        );
        for (index, id) in ["img_arrow1", "img_arrow20", "List_Server"]
            .into_iter()
            .enumerate()
        {
            let top = 20 * index as i32;
            source.push_str(&format!(
                "[[root.children]]\nid = \"{id}\"\nkind = \"text\"\nrect = [0, {top}, 100, {}]\n\
                 font = {{ role = \"ui\", size = 10.0 }}\n",
                top + 10
            ));
        }
        let hidden = |file: &str, version| {
            let mut root = layout::read(source.as_bytes()).unwrap().root;
            hide_never_drawn(file, version, &mut root);
            root.children
                .iter()
                .filter(|node| node.hidden)
                .map(|node| node.id.clone())
                .collect::<Vec<_>>()
        };
        for file in ["ui_us/ka_login_intro_us.uif", "ui_us/el_login_intro_us.uif"] {
            assert_eq!(
                hidden(file, ClientVersion::Ko1298),
                ["img_arrow1", "img_arrow20"],
                "{file}"
            );
            assert!(hidden(file, ClientVersion::Ko1534).is_empty(), "{file}");
        }
    }

    /// HUD-032 (Q-1961): the debug texts of the 1.298 state bars (`Text_Version`, `string_fps` and both
    /// `SystemTime` texts) are written hidden; the bars and the experience text are not. A 1534 conversion of a file of
    /// the same name, and a 1.298 file of another name, hide nothing.
    #[test]
    fn hud_032_the_1298_debug_texts_are_hidden_q_1961() {
        let text = |id: &str, top: i32| {
            format!(
                "[[root.children]]\nid = \"{id}\"\nkind = \"text\"\nrect = [0, {top}, 100, {}]\n\
                 font = {{ role = \"ui\", size = 10.0 }}\n",
                top + 10
            )
        };
        let mut source = String::from(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 340, 65]\n\
             [[root.children]]\nid = \"Progress_ExpP\"\nkind = \"progress\"\nrect = [5, 5, 120, 18]\n",
        );
        for (index, id) in [
            "Text_ExpP",
            "Text_Version",
            "string_fps",
            "SystemTime",
            "SystemTime",
        ]
        .into_iter()
        .enumerate()
        {
            source.push_str(&text(id, 20 * index as i32));
        }
        let hidden = |file: &str, version| {
            let mut root = layout::read(source.as_bytes()).unwrap().root;
            hide_never_drawn(file, version, &mut root);
            root.children
                .iter()
                .filter(|node| node.hidden)
                .map(|node| node.id.clone())
                .collect::<Vec<_>>()
        };
        for file in ["UI_US/Ka_StateBar_us.uif", "ui_us/el_statebar_us.uif"] {
            assert_eq!(
                hidden(file, ClientVersion::Ko1298),
                ["Text_Version", "string_fps", "SystemTime", "SystemTime"],
                "{file}"
            );
            assert!(hidden(file, ClientVersion::Ko1534).is_empty(), "{file}");
        }
        assert!(hidden("ui_us/ka_cmd_us.uif", ClientVersion::Ko1298).is_empty());
    }

    // MAP-120 (Q-1789): a button whose file lists its text before its state images gets the state images first, in
    // file order, and its other children after them in file order; other parents keep file order.
    #[test]
    fn map_120_button_state_images_come_first_q_1789() {
        let node = |control, role_index, id: &str| Node {
            name: String::new(),
            version: 2,
            children: Vec::new(),
            id: id.into(),
            region: [10, 10, 90, 30],
            drag_rect: [0; 4],
            style: 0,
            role_index,
            tooltip_text: String::new(),
            open_sound: String::new(),
            close_sound: String::new(),
            texture_residency: Some(0),
            version_3_byte: None,
            control,
        };
        let image = || Control::Image {
            texture: String::new(),
            uv: [0.0, 0.0, 1.0, 1.0],
            frame_rate: 0.0,
        };
        let text = || Control::Text {
            font: None,
            color: u32::MAX,
            text: "Synthetic".into(),
            text_had_errors: false,
            line_spacing: None,
        };
        let children = || {
            vec![
                node(text(), 0, "label"),
                node(image(), 0, "normal"),
                node(image(), 1, "down"),
                node(text(), 0, "shadow"),
                node(image(), 2, "on"),
                node(image(), 3, "dis"),
            ]
        };
        let mut button = node(
            Control::Button {
                click_rect: [10, 10, 90, 30],
                hover_sound: String::new(),
                click_sound: String::new(),
            },
            0,
            "btn_ok",
        );
        button.style = 0x10000;
        button.children = children();
        let mut window = node(Control::Window, 0, "group");
        window.children = children();
        let directory = tempfile::tempdir().unwrap();
        let index = ClientIndex::build(directory.path()).unwrap();
        let context = ConversionContext {
            index: &index,
            parsed: &BTreeMap::new(),
            texture_uses: &BTreeMap::new(),
            options: &Default::default(),
            package: None,
            unresolved: None,
        };
        let ids = |node: &LayoutNode| {
            node.children
                .iter()
                .map(|child| child.id.clone())
                .collect::<Vec<_>>()
        };
        let converted = convert_node(&button, [0, 0], &context).unwrap();
        assert!(matches!(converted.kind, NodeKind::Button { .. }));
        assert_eq!(
            ids(&converted),
            ["normal", "down", "on", "dis", "label", "shadow"]
        );
        assert_eq!(
            converted
                .children
                .iter()
                .map(|child| child.role)
                .collect::<Vec<_>>(),
            [0, 1, 2, 3, 0, 0]
        );
        let converted = convert_node(&window, [0, 0], &context).unwrap();
        assert_eq!(
            ids(&converted),
            ["label", "normal", "down", "shadow", "on", "dis"]
        );
    }

    #[test]
    fn t_conv_02_map_120_and_121_relative_rectangles_and_animation_order() {
        let node = |control, region, style, role_index| Node {
            name: String::new(),
            version: 2,
            children: Vec::new(),
            id: String::new(),
            region,
            drag_rect: [0; 4],
            style,
            role_index,
            tooltip_text: String::new(),
            open_sound: String::new(),
            close_sound: String::new(),
            texture_residency: Some(1),
            version_3_byte: None,
            control,
        };
        let image = || Control::Image {
            texture: String::new(),
            uv: [0.0, 0.0, 1.0, 1.0],
            frame_rate: 12.0,
        };
        let mut animation = node(image(), [92, 37, 144, 80], 0x10000, 0);
        animation.children = vec![
            node(image(), [92, 37, 144, 80], 0, 2),
            node(Control::Window, [92, 37, 144, 93], 0, 7),
            node(image(), [92, 37, 86, 80], 0, 1),
            node(image(), [92, 37, 144, 80], 0, 0),
        ];
        animation.drag_rect = [90, 39, 140, 73];
        let directory = tempfile::tempdir().unwrap();
        let index = ClientIndex::build(directory.path()).unwrap();
        let context = ConversionContext {
            index: &index,
            parsed: &BTreeMap::new(),
            texture_uses: &BTreeMap::new(),
            options: &Default::default(),
            package: None,
            unresolved: None,
        };
        let converted = convert_node(&animation, [100, 31], &context).unwrap();
        assert_eq!(converted.rect, [-8, 6, 44, 49]);
        assert_eq!(converted.drag, Some([-10, 8, 40, 42]));
        assert_eq!(converted.resident, Residency::Always);
        assert_eq!(
            converted
                .children
                .iter()
                .map(|child| child.role)
                .collect::<Vec<_>>(),
            [0, 7, 1, 2],
        );
        assert_eq!(converted.children[2].rect, [0, 0, 0, 43]);
        assert_eq!(converted.children[2].drag, None);
        assert!(matches!(
            converted.kind,
            NodeKind::Image {
                animated: true,
                fps: 12.0,
                ..
            }
        ));
    }
}

#[cfg(test)]
mod c7_tests {
    use super::*;

    fn area(id: &str, kind: u16, left: i32) -> LayoutNode {
        LayoutNode {
            kind: NodeKind::Area {
                area_kind: AreaKind::Number(kind),
            },
            id: id.into(),
            rect: [left, 0, left + 10, 10],
            drag: None,
            role: 0,
            tooltip: None,
            sounds: NodeSounds::default(),
            resident: Residency::OnOpen,
            hidden: false,
            children: vec![],
        }
    }

    #[test]
    fn map_742_numeric_inventory_and_skill_ids_are_qualified_by_area_kind() {
        let mut inventory = area("", 0, 0);
        inventory.children = vec![area("0", 14, 0), area("0", 13, 10)];
        c7_layout("ui_us/co_pet_page_inventory_us.uif", &mut inventory);
        assert_eq!(inventory.children[0].id, "place_0");
        assert_eq!(inventory.children[1].id, "bag_0");

        let mut skills = area("", 0, 0);
        skills.children.push(area("9", 15, 0));
        c7_layout("ui_us/co_pet_page_skil_us.uif", &mut skills);
        assert_eq!(skills.children[0].id, "skill_9");
    }

    #[test]
    fn map_833_seal_information_keeps_the_usable_duplicate_area() {
        let mut root = area("", 0, 0);
        root.children = vec![area("1", 1, 40), area("1", 1, 0), area("1", 2, 80)];
        root.children[2].kind = NodeKind::Static;
        c7_layout("ui_us/co_character_seal_tooltip_us.uif", &mut root);
        assert_eq!(root.children.len(), 2);
        assert_eq!(root.children[0].rect[0], 40);
        assert!(matches!(root.children[1].kind, NodeKind::Static));
    }
}

#[cfg(test)]
mod map_tests {
    use cs_formats::layout::{self, NodeKind as Kind, Residency as Resident};

    use crate::{
        report::RunOptions,
        test_support::{Client, character_fixture, convert_with},
    };

    const CONTROLS: &[u8] = include_bytes!("../../../ko-formats/fuzz/seed_corpus/uif_read/controls.uif");
    const TOOLTIP: &[u8] = include_bytes!("../../../ko-formats/fuzz/seed_corpus/uif_read/tooltip.uif");

    /// MAP-123: an image's texture maps by MAP-001 and its UVs become texel coordinates of the texture's size,
    /// those outside 0..1 beyond it; a missing texture becomes none. MAP-125: residency 2 → `linger`. MAP-127: the
    /// obsolete character-select layout is not converted. MAP-128: the tooltip's missing tail reads as an empty
    /// click sound, reported. The seed layouts through the stock reader and a run in process.
    #[test]
    fn map_123_125_127_128_layouts_in_process() {
        let client = Client::new();
        client
            .file("UI/Synthetic.uif", CONTROLS)
            .file("UI/Missing.uif", CONTROLS)
            .file("UI_US/Co_ToolTip_us.uif", TOOLTIP)
            .file("ChrSelect/char_select.uif", CONTROLS)
            .file("Art/Synthetic.dxt", character_fixture::dxt());
        let options = RunOptions {
            all: true,
            only: ["uif".to_owned(), "texture".to_owned()].into(),
            ..RunOptions::default()
        };
        // The texture is present for the first layout only.
        let (package, report) = convert_with(&client, options.clone());
        let read = |package: &crate::writer::Package, id: &str| {
            layout::read(
                &package
                    .asset(&id.parse().unwrap())
                    .unwrap_or_else(|| panic!("{id}"))
                    .bytes,
            )
            .unwrap()
        };
        let synthetic = read(&package, "ui/synthetic.cslayout");
        assert_eq!(synthetic.root.resident, Resident::Linger);
        let Kind::Image { texture, uv, .. } = &synthetic.root.children[4].kind else {
            panic!("image")
        };
        assert_eq!(texture.as_deref(), Some("art/synthetic.ktx2"));
        // UVs (-0.5, 0, 1.25, 1) on a 4 × 4 texture.
        assert_eq!(*uv, [-2.0, 0.0, 5.0, 4.0]);

        assert!(
            package
                .asset(&"chrselect/char_select.cslayout".parse().unwrap())
                .is_none()
        );
        let warned = |file: &str, text: &str| {
            report
                .warnings
                .iter()
                .any(|w| w.file == file && w.reason.contains(text))
        };
        assert!(warned(
            "chrselect/char_select.uif",
            "MAP-127: obsolete character-select layout omitted"
        ));
        assert!(warned(
            "ui_us/co_tooltip_us.uif",
            "MAP-128: omitted tooltip click sound defaulted to empty"
        ));
        read(&package, "ui_us/co_tooltip_us.cslayout");

        let without = Client::new();
        without.file("UI/Synthetic.uif", CONTROLS);
        let (package, report) = convert_with(&without, options);
        let Kind::Image { texture, uv, .. } = &read(&package, "ui/synthetic.cslayout").root.children[4].kind
        else {
            panic!("image")
        };
        assert_eq!((texture.as_deref(), *uv), (None, [-0.5, 0.0, 1.25, 1.0]));
        assert!(
            report
                .missing_references
                .iter()
                .any(|missing| missing.reference == "Art\\Synthetic.dxt")
        );
    }

    /// 51f §1.2 (Q-1846): a layout of node version 3, read from a pack (CONV-016), converts: its frame bar and its
    /// Flash movie become plain windows of their regions, the inverted one kept and drawing nothing, and the report
    /// names the Flash control.
    #[test]
    fn q_1846_version_3_frame_bars_and_flash_movies_convert_as_plain_windows() {
        let client = Client::new();
        crate::test_support::pack(
            client.root(),
            "UI",
            crate::test_support::PackForm::B,
            &[("Co_Later.uif", &crate::test_support::version_3_layout())],
        );
        let options = RunOptions {
            all: true,
            only: ["uif".to_owned()].into(),
            ..RunOptions::default()
        };
        let (package, report) = convert_with(&client, options);
        let converted = layout::read(
            &package
                .asset(&"ui/co_later.cslayout".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let [frame, movie] = &converted.root.children[..] else {
            panic!("two children")
        };
        assert!(matches!(frame.kind, Kind::Window { .. }));
        assert!(matches!(movie.kind, Kind::Window { .. }));
        assert_eq!((frame.id.as_str(), frame.rect), ("frame", [10, 10, 90, 20]));
        // Inverted: right below left and bottom above top, collapsed to no extent.
        assert_eq!((movie.id.as_str(), movie.rect), ("movie", [60, 40, 60, 40]));
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.file == "ui/co_later.uif"
                    && warning
                        .reason
                        .contains("Q-1846: Flash control \"movie\" converted as a plain window")),
            "{:?}",
            report.warnings
        );
        assert!(report.errors.is_empty(), "{:?}", report.errors);
    }

    /// MAP-124 (Q-2152): a layout string's ⓒ (U+24D2) is written as © (U+00A9), in its text and its tooltip alike;
    /// other text is unchanged.
    #[test]
    fn map_124_circled_c_is_written_as_the_copyright_sign_q_2152() {
        use super::{TextValue, literal};
        let written = |text: &str| match literal(text) {
            Some(TextValue::Literal(text)) => text,
            other => panic!("{other:?}"),
        };
        assert_eq!(written("\u{24D2} 2001"), "\u{A9} 2001");
        assert_eq!(written("\u{A9} \u{24D0} plain"), "\u{A9} \u{24D0} plain");
        assert!(literal("").is_none());
    }
}
