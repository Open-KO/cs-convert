#![no_main]

use ko_formats::zones::ObjectPlacement;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = ObjectPlacement::from_slice(bytes);
});
