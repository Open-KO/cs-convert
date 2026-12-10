#![no_main]

use ko_formats::server_maps::read_evt;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = read_evt(bytes);
});
