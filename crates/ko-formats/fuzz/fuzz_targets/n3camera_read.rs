#![no_main]
#![forbid(unsafe_code)]

use ko_formats::camera::Camera;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = Camera::from_slice(data);
});
