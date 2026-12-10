#![no_main]
#![forbid(unsafe_code)]

use ko_formats::meshes::{material::Material, n3pmesh::ProgressiveMesh};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = ProgressiveMesh::from_slice(data);
    if data.len() == Material::BYTE_LEN {
        let _ = Material::from_slice(data);
    }
});
