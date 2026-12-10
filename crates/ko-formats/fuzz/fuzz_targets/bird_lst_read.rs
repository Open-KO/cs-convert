#![no_main]

use ko_formats::zones::BirdList;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = BirdList::from_slice(bytes);
});
