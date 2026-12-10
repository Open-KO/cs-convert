#![no_main]
#![forbid(unsafe_code)]

use ko_formats::meshes::n3mesh::PlainMesh;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = PlainMesh::from_slice(data);
});
