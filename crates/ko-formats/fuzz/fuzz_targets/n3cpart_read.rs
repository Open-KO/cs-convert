#![no_main]
#![forbid(unsafe_code)]

use ko_formats::characters::n3cpart::Part;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = Part::from_slice(data);
});
