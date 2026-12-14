//! CONV-065: the formats a client's files are in, as detection reports them: packs by form (CONV-016), texture
//! versions (51a §1.2, §1.11), layout node versions (51f §1.2.5) and table containers (51g §1.2, §1.5). A texture or a
//! layout is told from its first bytes, a table from the whole file.

use std::{collections::BTreeMap, io::Read};

use ko_formats::tbl::Container;

use crate::index::{ClientIndex, extension};

/// The most leading bytes a label needs: a 255-byte name after its length, and the fields after it.
pub(crate) const PREFIX_BYTES: usize = 4 + 255 + 16;

/// The largest table read whole to tell its container (the table reader's own limit, and one byte to refuse more).
const TABLE_BYTES: u64 = 16 * 1024 * 1024 + 1;

/// The word list (51g §3) shares the table extension but is not in a table container.
const WORD_LIST: &str = "data/slander_us.tbl";

/// The label of a pack index of `form`.
pub(crate) fn pack_label(form: &str) -> String {
    format!("pack index form {form}")
}

/// The format variant a file shows, for the formats whose variants detection reports: `bytes` is a table's whole file,
/// or at least another file's first [`PREFIX_BYTES`].
pub(crate) fn label(key: &str, bytes: &[u8]) -> Option<String> {
    let prefix = bytes;
    match extension(key)? {
        "dxt" => texture_version(prefix).map(|version| format!("texture version {version}")),
        "uif" => layout_version(prefix).map(|version| format!("layout node version {version}")),
        "tbl" => {
            table_container(key, bytes).map(|container| format!("table container {}", container.as_str()))
        }
        _ => None,
    }
}

/// A table file's container (51g §1.5's order: the later container's magic, then a 1.2 table that parses, else not
/// decoded), from the whole file; `None` for a file that is no table.
pub(crate) fn table_container(key: &str, bytes: &[u8]) -> Option<Container> {
    (extension(key) == Some("tbl") && key != WORD_LIST).then(|| Container::of(bytes))
}

/// 51a §0.1, §1.2: the name (its length, then its bytes when the length is 1 to 255), then `NTF` and the version.
fn texture_version(prefix: &[u8]) -> Option<u8> {
    let length = i32::from_le_bytes(*prefix.first_chunk::<4>()?);
    let name = if (1..256).contains(&length) {
        length as usize
    } else {
        0
    };
    let magic = prefix.get(4 + name..8 + name)?;
    (magic[..3] == *b"NTF").then_some(magic[3])
}

/// 51f §1.2.1: the top-level node's version, after its name and child count.
fn layout_version(prefix: &[u8]) -> Option<i16> {
    let length = i32::from_le_bytes(*prefix.first_chunk::<4>()?).max(0) as usize;
    let version = prefix.get(4 + length + 2..4 + length + 4)?;
    Some(i16::from_le_bytes([version[0], version[1]]))
}

/// Counts every label in the client: its packs by form, then each texture and layout by its first bytes and each table
/// by its whole file. Files that cannot be read are left out.
pub(crate) fn found(index: &ClientIndex) -> BTreeMap<String, usize> {
    let mut found = BTreeMap::new();
    for pack in index.packs() {
        if let Some(form) = &pack.form {
            *found.entry(pack_label(form)).or_default() += 1;
        }
    }
    for file in index.files() {
        if !matches!(extension(file.key()), Some("dxt" | "uif" | "tbl")) {
            continue;
        }
        let limit = if extension(file.key()) == Some("tbl") {
            TABLE_BYTES
        } else {
            PREFIX_BYTES as u64
        };
        let mut bytes = Vec::new();
        if index
            .open_stored(file)
            .and_then(|opened| opened.take(limit).read_to_end(&mut bytes))
            .is_err()
        {
            continue;
        }
        if let Some(label) = label(file.key(), &bytes) {
            *found.entry(label).or_default() += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    // CONV-065: textures and layouts are labelled from their headers, tables from the whole file.
    #[test]
    fn labels_from_headers_and_tables() {
        let mut texture = 3_i32.to_le_bytes().to_vec();
        texture.extend(b"abcNTF\x07");
        assert_eq!(label("ui/a.dxt", &texture).as_deref(), Some("texture version 7"));
        let mut unnamed = 0_i32.to_le_bytes().to_vec();
        unnamed.extend(b"NTF\x03");
        assert_eq!(label("ui/a.DXT", &unnamed), None, "keys are lower case");
        assert_eq!(label("ui/a.dxt", &unnamed).as_deref(), Some("texture version 3"));
        assert_eq!(label("ui/a.dxt", b"\0\0\0\0TGA"), None);
        let mut layout = 2_i32.to_le_bytes().to_vec();
        layout.extend(b"ab");
        layout.extend(0_i16.to_le_bytes());
        layout.extend(3_i16.to_le_bytes());
        assert_eq!(
            label("ui/a.uif", &layout).as_deref(),
            Some("layout node version 3")
        );
        let stock = ko_formats::tbl::obfuscate(
            [1_i32.to_le_bytes(), 6_u32.to_le_bytes(), 0_i32.to_le_bytes()].concat(),
        );
        assert_eq!(
            label("data/a.tbl", &stock).as_deref(),
            Some("table container 51g §1.2")
        );
        // A 1.2 header whose rows are cut short is not decoded.
        let mut cut = ko_formats::tbl::obfuscate(
            [1_i32.to_le_bytes(), 6_u32.to_le_bytes(), 1_i32.to_le_bytes()].concat(),
        );
        cut.push(0);
        assert_eq!(
            label("data/a.tbl", &cut).as_deref(),
            Some("table container not decoded")
        );
        let later = crate::test_support::later_container_table();
        assert_eq!(
            label("data/a.tbl", &later).as_deref(),
            Some("table container 51g §1.5")
        );
        assert_eq!(label(WORD_LIST, &later), None);
        assert_eq!(label("data/a.n3pmesh", &later), None);
    }
}
