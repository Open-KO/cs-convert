#![no_main]
#![forbid(unsafe_code)]

use ko_formats::audio::Vorbis;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = Vorbis::from_slice(bytes);
});
