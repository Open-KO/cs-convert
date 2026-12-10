#![no_main]
#![forbid(unsafe_code)]

use ko_formats::characters::n3cskin::{Skin, SkinSet};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = Skin::from_slice(data);
    let _ = SkinSet::from_slice(data);
});
