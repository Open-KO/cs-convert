#![no_main]

use ko_formats::server_export::Rates;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = Rates::parse(bytes);
});
