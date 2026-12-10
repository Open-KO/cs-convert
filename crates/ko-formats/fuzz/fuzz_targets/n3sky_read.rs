#![no_main]

use ko_formats::zones::Sky;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = Sky::from_slice(bytes);
});
