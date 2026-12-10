#![no_main]
#![forbid(unsafe_code)]

use ko_formats::audio::Wav;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = Wav::from_slice(bytes);
});
