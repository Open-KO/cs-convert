#![no_main]

use ko_formats::terrain::tct;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = tct::read(bytes);
    if let Some((&side, data)) = bytes.split_first() {
        let _ = tct::read_for_terrain(data, usize::from(side));
    }
});
