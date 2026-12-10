#![no_main]
#![forbid(unsafe_code)]

use ko_formats::light::Light;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = Light::from_slice(data);
});
