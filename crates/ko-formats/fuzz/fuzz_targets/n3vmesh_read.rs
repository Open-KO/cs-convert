#![no_main]

use ko_formats::n3vmesh::CollisionMesh;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = CollisionMesh::from_slice(bytes);
});
