#![no_main]
#![forbid(unsafe_code)]

use ko_formats::characters::n3chr::Character;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = Character::from_slice(data);
});
