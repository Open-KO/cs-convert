#![no_main]

use ko_formats::zones::read_sky_image;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = read_sky_image(bytes);
});
