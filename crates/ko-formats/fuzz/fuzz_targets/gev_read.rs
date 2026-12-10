#![no_main]

use ko_formats::zones::EventCells;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = EventCells::from_slice(bytes);
});
