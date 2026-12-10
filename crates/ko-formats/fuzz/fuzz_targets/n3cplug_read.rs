#![no_main]
#![forbid(unsafe_code)]

use ko_formats::characters::n3cplug::Plug;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = Plug::from_slice(data);
});
