#![no_main]

use ko_formats::zones::Bird;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = Bird::from_slice(bytes);
});
