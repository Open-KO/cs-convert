#![no_main]

use ko_formats::lua_quest;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = lua_quest::read(bytes);
});
