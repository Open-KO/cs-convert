//! CONV-066 to CONV-069: the character studio's model, C1 (bodies, faces, hair, body, hand and back items, clips).
//!
//! - [`look`]: a look, the Character tab's choices saved as a looks file (CONV-067).
//! - [`data`]: the source's character data, its tables converted whole once per source and kept in the workspace,
//!   on a worker of its own (CONV-066, CONV-050).
//! - [`model`]: what the tab picks from, read from that data: bodies, faces and hair, the items of each slot, who may
//!   wear them, their variants and whether this client has their model.
//! - [`dress`]: a look dressed with the engine's shared dresser (ENG-165), each chosen item's assets converted on
//!   demand, for the viewport's dressed subject, the tab's clip controls and "what was used", and the export.
//!
//! - [`effects`]: the weapon effects of a dressing (51e §4): the glows its hands draw, converted on demand, and why an
//!   effect a hand item names draws nothing (CONV-069 C2).
//! - [`export`]: the dressed look exported as ENG-166's `.glb`, the same bytes from the tab and from
//!   `cs-convert character` (CONV-068).
//! - [`blend`]: the `.blend` beside it, saved by a Blender program the operator has (CONV-068).

pub mod blend;
pub mod data;
pub mod dress;
pub mod effects;
pub mod export;
pub mod look;
pub mod model;
#[cfg(test)]
pub(super) mod tests;

pub use data::{
    CharacterData, CharacterTables, DataError, DataFinished, DataRequest, DataWorker, NO_FRONT_END,
    character_dir, convert_tables, data_key, load_or_convert,
};
pub use dress::{
    DressBase, DressError, DressFinished, DressRequest, DressWorker, Dressed, Dresser, Glow, GlowBand,
    RuleRun, SkeletalSlot, dress_dir, dressing_of,
};
pub use effects::{EffectBundle, WeaponEffect};
pub use export::{ExportFailure, ExportJobSpec, ExportTask, Exported, export_clips};
pub use look::{Equip, LOOK_FORMAT, Look, LookError, slot_keys};
pub use model::{
    CharacterModel, Class, Item, ItemFilter, ItemLook, Nation, Race, SkeletalPlug, Slot, VariantChoice,
};
