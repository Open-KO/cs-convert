#![no_main]
#![forbid(unsafe_code)]

use ko_formats::n3anim::AnimationTable;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = AnimationTable::from_slice(data);
});
