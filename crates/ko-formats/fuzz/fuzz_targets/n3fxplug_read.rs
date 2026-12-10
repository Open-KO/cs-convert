#![no_main]
#![forbid(unsafe_code)]

use ko_formats::effects::FxPlug;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = FxPlug::from_slice(bytes);
});
