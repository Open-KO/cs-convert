#![no_main]

use ko_formats::zones::ZoneLights;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = ZoneLights::from_slice(bytes);
});
