#![no_main]

use ko_formats::terrain::tlt;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = tlt::read(bytes);
    if let Some((&side, data)) = bytes.split_first() {
        let _ = tlt::read_for_terrain(data, usize::from(side));
    }
});
