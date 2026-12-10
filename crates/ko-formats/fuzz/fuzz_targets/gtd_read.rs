#![no_main]

use ko_formats::terrain::gtd;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = gtd::read(bytes);
});
