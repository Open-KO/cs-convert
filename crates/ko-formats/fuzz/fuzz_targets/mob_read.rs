#![no_main]

use ko_formats::zones::MonsterList;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = MonsterList::from_slice(bytes);
});
