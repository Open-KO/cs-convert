#![no_main]
#![forbid(unsafe_code)]

use ko_formats::audio::Mp3;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = Mp3::from_slice(bytes);
});
