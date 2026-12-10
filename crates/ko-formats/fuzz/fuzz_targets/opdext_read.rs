#![no_main]

use ko_formats::zones::ExtraCollision;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = ExtraCollision::from_slice(bytes);
});
