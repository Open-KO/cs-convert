use std::path::Path;

use cs_profile::{Profile, ProfileSource};

pub fn load(source: &dyn ProfileSource, package: &Path) -> Profile {
    cs_convert::verify::load_authoring_item_profile(source, package)
        .expect("load generated item profile and rules")
        .profile()
        .clone()
}
