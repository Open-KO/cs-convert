#![no_main]

use ko_formats::zones::ObjectEffects;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = ObjectEffects::from_slice(bytes);
});
