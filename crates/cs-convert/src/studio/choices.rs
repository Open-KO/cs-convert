//! CONV-055: a source per layer, and the item, monster and NPC number check between the chosen client and server.

use std::{collections::BTreeMap, fmt, str::FromStr};

use serde::Serialize;

use super::{scan::SourceScan, source::SourceKind};

/// The layers an operator picks a source for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    FrontEnd,
    /// The HUD and window look.
    Hud,
    Zones,
    /// Items and models.
    Items,
    Effects,
    Strings,
    /// Server data.
    Server,
}

impl Layer {
    pub const ALL: [Self; 7] = [
        Self::FrontEnd,
        Self::Hud,
        Self::Zones,
        Self::Items,
        Self::Effects,
        Self::Strings,
        Self::Server,
    ];

    /// The name a recipe's `[layers]` uses.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FrontEnd => "front_end",
            Self::Hud => "hud",
            Self::Zones => "zones",
            Self::Items => "items",
            Self::Effects => "effects",
            Self::Strings => "strings",
            Self::Server => "server",
        }
    }

    /// CONV-072: the layers a look may supply from another client source than the rest.
    pub const LOOK: [Self; 2] = [Self::FrontEnd, Self::Hud];

    /// The kind of source the layer takes.
    pub fn source_kind(self) -> SourceKind {
        match self {
            Self::Server => SourceKind::Server,
            _ => SourceKind::Client,
        }
    }
}

impl fmt::Display for Layer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Layer {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|layer| layer.as_str() == name)
            .ok_or_else(|| format!("unknown layer {name:?}"))
    }
}

/// Why a set of choices cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChoiceError {
    UnknownSource {
        layer: Layer,
        source: String,
    },
    WrongKind {
        layer: Layer,
        source: String,
        kind: SourceKind,
    },
    /// One client source for every client layer but the look's (CONV-055, CONV-072); a look from two sources is not
    /// yet supported either.
    MixedClients(Vec<(Layer, String)>),
    MissingClient(Vec<Layer>),
    MissingServer,
}

impl fmt::Display for ChoiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownSource { layer, source } => {
                write!(f, "layer {layer} names an unknown source {source:?}")
            }
            Self::WrongKind { layer, source, kind } => {
                write!(
                    f,
                    "layer {layer} takes a {} source; {source:?} is a {kind} source",
                    layer.source_kind()
                )
            }
            Self::MixedClients(layers) => {
                let layers: Vec<String> = layers
                    .iter()
                    .map(|(layer, source)| format!("{layer} = {source}"))
                    .collect();
                write!(
                    f,
                    "choosing different client sources for different layers is not yet supported ({})",
                    layers.join(", ")
                )
            }
            Self::MissingClient(layers) => {
                let layers: Vec<&str> = layers.iter().map(|layer| layer.as_str()).collect();
                write!(f, "no client source chosen for {}", layers.join(", "))
            }
            Self::MissingServer => f.write_str("no server source chosen"),
        }
    }
}

impl std::error::Error for ChoiceError {}

/// The source chosen for each layer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Choices(BTreeMap<Layer, String>);

impl Choices {
    pub fn set(&mut self, layer: Layer, source: impl Into<String>) {
        self.0.insert(layer, source.into());
    }

    pub fn clear(&mut self, layer: Layer) {
        self.0.remove(&layer);
    }

    pub fn get(&self, layer: Layer) -> Option<&str> {
        self.0.get(&layer).map(String::as_str)
    }

    pub fn iter(&self) -> impl Iterator<Item = (Layer, &str)> {
        self.0.iter().map(|(layer, source)| (*layer, source.as_str()))
    }

    /// Drops every choice of `source`.
    pub fn forget(&mut self, source: &str) {
        self.0.retain(|_, chosen| chosen != source);
    }

    /// Checks each choice names a source of the layer's kind, given each source id's kind.
    pub fn check_kinds(&self, kind_of: impl Fn(&str) -> Option<SourceKind>) -> Result<(), ChoiceError> {
        for (layer, source) in self.iter() {
            match kind_of(source) {
                None => {
                    return Err(ChoiceError::UnknownSource {
                        layer,
                        source: source.to_owned(),
                    });
                }
                Some(kind) if kind != layer.source_kind() => {
                    return Err(ChoiceError::WrongKind {
                        layer,
                        source: source.to_owned(),
                        kind,
                    });
                }
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// The base client source: the one of every client layer chosen so far but the look's (CONV-072), or the
    /// look's one when only its layers are chosen.
    pub fn client(&self) -> Result<Option<&str>, ChoiceError> {
        let chosen: Vec<(Layer, &str)> = self.iter().filter(|(layer, _)| *layer != Layer::Server).collect();
        let mixed = || {
            ChoiceError::MixedClients(
                chosen
                    .iter()
                    .map(|(layer, source)| (*layer, (*source).to_owned()))
                    .collect(),
            )
        };
        let (look, data): (Vec<_>, Vec<_>) = chosen
            .iter()
            .copied()
            .partition(|(layer, _)| Layer::LOOK.contains(layer));
        let base = one(&data).ok_or_else(mixed)?;
        // A look's layers take one source other than the base's.
        let looks: Vec<&str> = look
            .iter()
            .map(|(_, source)| *source)
            .filter(|source| Some(*source) != base)
            .collect();
        if looks.windows(2).any(|pair| pair[0] != pair[1]) {
            return Err(mixed());
        }
        Ok(base.or_else(|| one(&look).flatten()))
    }

    /// CONV-072: the look source and the layers it supplies, when the front end or the HUD names another client
    /// source than the base's.
    pub fn look(&self) -> Result<Option<(&str, Vec<Layer>)>, ChoiceError> {
        let base = self.client()?;
        let layers: Vec<(Layer, &str)> = Layer::LOOK
            .into_iter()
            .filter_map(|layer| Some((layer, self.get(layer)?)))
            .filter(|(_, source)| Some(*source) != base)
            .collect();
        Ok(layers
            .first()
            .map(|(_, source)| (*source, layers.iter().map(|(layer, _)| *layer).collect())))
    }

    /// The client source when every client layer names it (what a build takes).
    pub fn complete_client(&self) -> Result<&str, ChoiceError> {
        let client = self.client()?;
        let missing: Vec<Layer> = Layer::ALL
            .into_iter()
            .filter(|layer| *layer != Layer::Server && self.get(*layer).is_none())
            .collect();
        match client {
            Some(client) if missing.is_empty() => Ok(client),
            _ => Err(ChoiceError::MissingClient(missing)),
        }
    }

    pub fn server(&self) -> Option<&str> {
        self.get(Layer::Server)
    }
}

/// The one source the layers name: `Some(None)` when none is chosen, `None` when they name more than one.
fn one<'a>(layers: &[(Layer, &'a str)]) -> Option<Option<&'a str>> {
    match layers.first() {
        None => Some(None),
        Some((_, first)) => layers
            .iter()
            .all(|(_, source)| source == first)
            .then_some(Some(*first)),
    }
}

/// The numbers a check compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NumberKind {
    Item,
    Monster,
    Npc,
}

/// How much a mismatch matters (CONV-055).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// A server number the chosen client lacks.
    Error,
    /// A client row the server lacks.
    Note,
}

/// One number on which the chosen client and server disagree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Mismatch {
    pub kind: NumberKind,
    pub severity: Severity,
    /// The server's number for an error; the client row's key for a note.
    pub number: i64,
    pub reason: String,
}

/// The result of the number check.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct NumberCheck {
    /// Server items, monsters and NPCs compared.
    pub items: usize,
    pub monsters: usize,
    pub npcs: usize,
    /// Errors and notes, by kind, errors first.
    pub mismatches: Vec<Mismatch>,
    /// What could not be compared, and why.
    pub not_checked: Vec<String>,
}

impl NumberCheck {
    /// Server numbers the client lacks.
    pub fn errors(&self) -> impl Iterator<Item = &Mismatch> {
        self.mismatches
            .iter()
            .filter(|mismatch| mismatch.severity == Severity::Error)
    }

    /// Client rows the server lacks.
    pub fn notes(&self) -> impl Iterator<Item = &Mismatch> {
        self.mismatches
            .iter()
            .filter(|mismatch| mismatch.severity == Severity::Note)
    }
}

/// The client's item base table (51g §2.6), name tables (51g §2.14) and NPC looks table (51g §2.10).
const ITEM_BASE: &str = "data/item_org_us.tbl";
const MONSTER_NAMES: &str = "data/mob_us.tbl";
const NPC_NAMES: &str = "data/npc_us.tbl";
const NPC_LOOKS: &str = "data/npc_looks.tbl";

/// CONV-055: item, monster and NPC numbers between the chosen client and server, both ways.
///
/// Errors, server numbers the client lacks:
/// - an `ITEM` number N needs the client base row N − (N mod 1000) (MAP-320); a missing extension row is not a
///   mismatch, since the stock client still knows the item;
/// - a `K_MONSTER` or `K_NPC` template needs its looks row: its `sPid` as a key of the client's NPC looks table
///   (MAP-251, 51g §2.10).
///
/// Notes, client rows the server lacks:
/// - a client item base row no server `ITEM` number falls in (R to R + 999);
/// - a row of the client's monster or NPC name table (51g §2.14) whose number has no `K_MONSTER` or `K_NPC`
///   template.
pub fn number_check(client: &SourceScan, server: &SourceScan) -> NumberCheck {
    let mut check = NumberCheck::default();
    let client_rows = |path: &str| client.file(path).and_then(|file| file.rows.as_deref());
    let server_table = |name: &str| {
        server.files.iter().find_map(|file| {
            if file
                .csv_table()
                .is_some_and(|table| table.eq_ignore_ascii_case(name))
            {
                return Some((file.rows.as_deref(), file.looks.as_deref()));
            }
            file.tables
                .iter()
                .find(|table| table.name.eq_ignore_ascii_case(name))
                .map(|table| (table.rows.as_deref(), table.looks.as_deref()))
        })
    };
    let has = |rows: Option<&[i64]>, key: i64| rows.is_some_and(|rows| rows.binary_search(&key).is_ok());

    match server_table("ITEM").and_then(|(rows, _)| rows) {
        None => check
            .not_checked
            .push("items: the server source's ITEM table was not read".into()),
        Some(items) => {
            check.items = items.len();
            let base = client_rows(ITEM_BASE);
            for &number in items {
                let row = number - number.rem_euclid(1000);
                if !has(base, row) {
                    check.mismatches.push(Mismatch {
                        kind: NumberKind::Item,
                        severity: Severity::Error,
                        number,
                        reason: format!("no client item row {row} in {ITEM_BASE} (MAP-320)"),
                    });
                }
            }
            for &row in base.unwrap_or_default() {
                let first = items.partition_point(|&number| number < row);
                if items.get(first).is_none_or(|&number| number >= row + 1000) {
                    check.mismatches.push(Mismatch {
                        kind: NumberKind::Item,
                        severity: Severity::Note,
                        number: row,
                        reason: format!(
                            "the client item row in {ITEM_BASE} has no server ITEM number from {row} to {}",
                            row + 999
                        ),
                    });
                }
            }
        }
    }

    let looks_rows = client_rows(NPC_LOOKS);
    for (kind, table, names) in [
        (NumberKind::Monster, "K_MONSTER", MONSTER_NAMES),
        (NumberKind::Npc, "K_NPC", NPC_NAMES),
    ] {
        let Some((Some(numbers), Some(looks))) = server_table(table) else {
            check
                .not_checked
                .push(format!("{table}: the server source's {table} table was not read"));
            continue;
        };
        match kind {
            NumberKind::Npc => check.npcs = numbers.len(),
            _ => check.monsters = numbers.len(),
        }
        for &(number, look) in looks {
            if !has(looks_rows, look) {
                check.mismatches.push(Mismatch {
                    kind,
                    severity: Severity::Error,
                    number,
                    reason: format!("its looks number {look} has no client row in {NPC_LOOKS} (MAP-251)"),
                });
            }
        }
        for &row in client_rows(names).unwrap_or_default() {
            if !has(Some(numbers), row) {
                check.mismatches.push(Mismatch {
                    kind,
                    severity: Severity::Note,
                    number: row,
                    reason: format!("the client row in {names} has no server {table} template"),
                });
            }
        }
    }
    check
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_client_source_for_every_client_layer() {
        let mut choices = Choices::default();
        assert_eq!(choices.client(), Ok(None));
        choices.set(Layer::Hud, "a");
        choices.set(Layer::Server, "s");
        assert_eq!(choices.client(), Ok(Some("a")));
        assert!(
            matches!(choices.complete_client(), Err(ChoiceError::MissingClient(layers)) if layers.len() == 5)
        );
        for layer in Layer::ALL.into_iter().filter(|layer| *layer != Layer::Server) {
            choices.set(layer, "a");
        }
        assert_eq!(choices.complete_client(), Ok("a"));
        assert_eq!(choices.look(), Ok(None));
        choices.set(Layer::Zones, "b");
        let error = choices.client().unwrap_err();
        assert!(error.to_string().contains("not yet supported"), "{error}");
        assert!(error.to_string().contains("zones = b"), "{error}");
        choices.set(Layer::Zones, "a");

        // CONV-072: the front end and the HUD may take another client source, the look; the base stays the build's.
        choices.set(Layer::Hud, "b");
        assert_eq!(choices.complete_client(), Ok("a"));
        assert_eq!(choices.look(), Ok(Some(("b", vec![Layer::Hud]))));
        choices.set(Layer::FrontEnd, "b");
        assert_eq!(choices.look(), Ok(Some(("b", vec![Layer::FrontEnd, Layer::Hud]))));
        // A look from two sources is not yet supported.
        choices.set(Layer::FrontEnd, "c");
        let error = choices.client().unwrap_err();
        assert!(error.to_string().contains("not yet supported"), "{error}");
        choices.set(Layer::FrontEnd, "a");
        choices.set(Layer::Hud, "a");
        let kinds = |id: &str| match id {
            "a" | "b" => Some(SourceKind::Client),
            "s" => Some(SourceKind::Server),
            _ => None,
        };
        assert_eq!(choices.check_kinds(kinds), Ok(()));
        choices.set(Layer::Server, "a");
        assert!(matches!(
            choices.check_kinds(kinds),
            Err(ChoiceError::WrongKind {
                layer: Layer::Server,
                ..
            })
        ));
        choices.set(Layer::Server, "x");
        assert!(matches!(
            choices.check_kinds(kinds),
            Err(ChoiceError::UnknownSource { .. })
        ));
    }
}
