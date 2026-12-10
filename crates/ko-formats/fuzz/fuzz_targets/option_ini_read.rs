#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    if let Ok(options) = ko_formats::option_ini::Options::read(bytes) {
        let _ = options.get("Video", "Width");
    }
});
