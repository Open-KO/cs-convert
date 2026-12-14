//! CONV-056: a part or plug preview. The engine's viewport draws a part or a plug only on a character (a model
//! subject must be a mesh or a character), so a part is shown as a one-part look of a character that wears it: the
//! character's own skeleton and clips, the part in its slot, every other part slot emptied and every plug hidden. A
//! plug is shown the same way, alone on the character. A part or plug that no character file names has no skeleton
//! to be shown on, and the preview says so.

use std::path::Path;

use cs_viewer::{Look, Subject};
use ko_formats::characters::n3chr::Character as StockCharacter;

use crate::{
    asset::Target,
    index::{ClientIndex, FileClass, extension},
};

/// The character a part or plug is shown on: its client file and the asset it converts to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wearer {
    pub(crate) path: String,
    pub(crate) character: String,
}

/// The first character file of `client`, in path order, whose parts or plugs name `entry`.
pub(crate) fn wearer(client: &Path, entry: &str) -> Result<Wearer, String> {
    let index = ClientIndex::build(client).map_err(|error| format!("the client does not index: {error}"))?;
    let key = index
        .lookup(entry)
        .map(|file| file.key().to_owned())
        .ok_or_else(|| format!("{entry} is not in the client"))?;
    let names = |reference: &String| index.lookup(reference).is_some_and(|file| file.key() == key);
    for file in index.files() {
        if file.class() != FileClass::Data || extension(file.key()) != Some("n3chr") {
            continue;
        }
        let Some(character) = index
            .open(file.key())
            .ok()
            .and_then(|data| StockCharacter::read(data).ok())
        else {
            continue;
        };
        if character.parts.iter().chain(&character.plugs).any(names) {
            let id = Target::Character
                .asset_id(file.key())
                .map_err(|error| format!("{}: {error}", file.key()))?;
            return Ok(Wearer {
                path: file.key().to_owned(),
                character: id.to_string(),
            });
        }
    }
    Err(format!(
        "{entry} is a part or plug that no character file names, so it has no skeleton to be shown on (the \
         engine's viewport draws a part or plug only on a character)"
    ))
}

/// The one-part (or one-plug) look of `character` in `package` that shows `asset` alone.
pub(crate) fn look(package: &Path, character: &str, asset: &str) -> Result<Subject, String> {
    let bytes = std::fs::read(package.join(character)).map_err(|_| {
        format!("The conversion did not write {character}, the character the part is shown on: see its report lines.")
    })?;
    let descriptor =
        cs_formats::character::descriptor::parse(&bytes).map_err(|error| format!("{character}: {error}"))?;
    let plugs: Vec<_> = descriptor
        .plugs
        .iter()
        .map(|(slot, entry)| (slot, &entry.plug))
        .collect();
    let worn =
        descriptor.parts.values().any(|part| part == asset) || plugs.iter().any(|(_, plug)| *plug == asset);
    if !worn {
        return Err(format!(
            "{character} does not wear {asset}: the part or plug did not convert, see its report lines."
        ));
    }
    let mut look = Look::new(
        character
            .parse()
            .map_err(|error| format!("{character}: {error}"))?,
    );
    look.parts = descriptor
        .parts
        .iter()
        .filter(|(_, part)| *part != asset)
        .map(|(slot, _)| (slot.clone(), None))
        .collect();
    look.plugs = plugs
        .into_iter()
        .map(|(slot, plug)| (slot.clone(), plug == asset))
        .collect();
    Ok(Subject::Character(look))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A character file (51b §1) naming a skeleton and `parts`, no plugs and no animation table.
    fn character(parts: &[&str]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let string = |bytes: &mut Vec<u8>, text: &str| {
            bytes.extend((text.len() as i32).to_le_bytes());
            bytes.extend(text.bytes());
        };
        string(&mut bytes, "demo");
        for value in [0.0_f32, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([0_u8; 5 * 4]);
        string(&mut bytes, "Demo\\Rig.N3Joint");
        bytes.extend((parts.len() as i32).to_le_bytes());
        for part in parts {
            string(&mut bytes, part);
        }
        bytes.extend(0_i32.to_le_bytes());
        string(&mut bytes, "");
        for value in [-1_i32; 4] {
            bytes.extend(value.to_le_bytes());
        }
        bytes
    }

    // CONV-056: a part is shown on the first character file, in path order, that names it; one that no character
    // names has no skeleton to be shown on, and the preview says so.
    #[test]
    fn conv_056_a_part_is_shown_on_a_character_that_wears_it() {
        let temp = tempfile::tempdir().unwrap();
        let demo = temp.path().join("Demo");
        std::fs::create_dir_all(&demo).unwrap();
        std::fs::write(demo.join("Worn.N3CPart"), b"part").unwrap();
        std::fs::write(demo.join("Lone.N3CPart"), b"lone").unwrap();
        std::fs::write(demo.join("Bare.N3Chr"), character(&[])).unwrap();
        std::fs::write(demo.join("Wearer.N3Chr"), character(&["", "demo\\WORN.n3cpart"])).unwrap();
        std::fs::write(demo.join("Zlater.N3Chr"), character(&["Demo\\Worn.N3CPart"])).unwrap();
        let wearer = wearer(temp.path(), "Demo/Worn.N3CPart").unwrap();
        assert_eq!(wearer.path, "demo/wearer.n3chr");
        assert_eq!(wearer.character, "demo/wearer.cschr");
        let why = wearer_error(temp.path(), "Demo/Lone.N3CPart");
        assert!(why.contains("no character file names"), "{why}");
    }

    fn wearer_error(client: &Path, entry: &str) -> String {
        wearer(client, entry).unwrap_err()
    }
}
