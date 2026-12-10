#![no_main]

use ko_formats::textures::{dxt, image};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    if let Some((&kind, data)) = bytes.split_first() {
        match kind % 4 {
            0 => {
                let _ = dxt::read(data, data.len() as u64);
            }
            1 => {
                let _ = dxt::read_group(data, data.len() as u64);
            }
            2 => {
                let _ = image::read_tga(data);
                let _ = image::is_misnamed_tga(data);
            }
            3 => {
                let _ = image::read_bmp(data);
            }
            _ => {}
        }
    }
});
