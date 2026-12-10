#![no_main]

use ko_formats::n3shape::Shape;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = Shape::from_slice(bytes);
});
