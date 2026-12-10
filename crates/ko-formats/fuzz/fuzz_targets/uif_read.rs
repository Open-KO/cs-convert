#![no_main]
#![forbid(unsafe_code)]

use ko_formats::ui::{Layout, RootKind};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = Layout::from_slice(data);
    let _ = Layout::from_slice_as(data, RootKind::Tooltip);
});
