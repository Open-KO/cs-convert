#![no_main]
#![forbid(unsafe_code)]

use ko_formats::server_ini::version_files;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = version_files(data);
});
