//! CONV-056 (Q-1854): a character preview's clips. A character whose clip table is empty (MAP-068's rigid clips) is
//! shown in its rest pose (ENT-056), with a note saying it has no clips and why: its character file names no
//! animation table, or the report's warning about the one it names, or an animation table with no clip.

use std::{fs, path::Path};

use cs_formats::character::{clips, descriptor};

/// The suffix of MAP-068's empty clip table, written for a character without a usable `.n3anim`.
const RIGID: &str = ".static.csclips";

/// The clips of a converted character, read on the preview worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharacterClips {
    /// How many clips its clip table holds.
    pub count: usize,
    /// Why it has none and how it is shown; `None` when it has clips.
    pub note: Option<String>,
}

/// The clips of `character` in `package`; `warnings` are the run's report warnings, `<file>: <class>: <reason>`,
/// of which those about an animation table explain a rigid character.
pub(crate) fn read(package: &Path, character: &str, warnings: &[String]) -> Result<CharacterClips, String> {
    let read = |id: &str| fs::read(package.join(id)).map_err(|error| format!("{id}: {error}"));
    let descriptor = descriptor::parse(&read(character)?).map_err(|error| format!("{character}: {error}"))?;
    let table =
        clips::parse(&read(&descriptor.clips)?).map_err(|error| format!("{}: {error}", descriptor.clips))?;
    let count = table.clips().len();
    if count > 0 {
        return Ok(CharacterClips { count, note: None });
    }
    let why = if descriptor.clips.ends_with(RIGID) {
        warnings
            .iter()
            .find(|line| line.contains("animation table"))
            .cloned()
            .unwrap_or_else(|| "its character file names no animation table (.n3anim)".to_owned())
    } else {
        format!("its clip table {} holds no clip", descriptor.clips)
    };
    Ok(CharacterClips {
        count,
        note: Some(format!(
            "{character} has no clips, so it is shown in its rest pose: {why}."
        )),
    })
}
