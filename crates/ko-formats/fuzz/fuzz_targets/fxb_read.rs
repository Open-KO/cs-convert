#![no_main]
#![forbid(unsafe_code)]

use ko_formats::effects::FxBundle;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = FxBundle::from_slice(bytes);
});
