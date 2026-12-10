#![no_main]
#![forbid(unsafe_code)]

use ko_formats::audio::SoundTable;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = SoundTable::from_slice(bytes);
});
