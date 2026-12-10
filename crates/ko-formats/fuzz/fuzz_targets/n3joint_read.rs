#![no_main]
#![forbid(unsafe_code)]

use ko_formats::n3joint::Skeleton;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = Skeleton::from_slice(data);
});
