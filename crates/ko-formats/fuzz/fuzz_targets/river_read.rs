#![no_main]

use ko_formats::terrain::water;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = water::read_rivers(bytes);
});
