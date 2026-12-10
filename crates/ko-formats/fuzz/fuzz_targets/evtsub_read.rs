#![no_main]

use ko_formats::zones::EventAreas;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = EventAreas::from_slice(bytes);
});
