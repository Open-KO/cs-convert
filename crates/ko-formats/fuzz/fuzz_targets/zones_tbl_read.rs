#![no_main]

use ko_formats::zones::ZonesTable;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = ZonesTable::from_slice(bytes);
});
