#![no_main]

use ko_formats::zones::Flags;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = Flags::from_slice(bytes);
});
