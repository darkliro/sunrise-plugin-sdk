#![no_main]

use libfuzzer_sys::fuzz_target;
use sunrise_plugin_sdk_fuzz::{argument_types, check_parse_arg};

fuzz_target!(|data: &[u8]| {
    let types = argument_types();
    let index = data
        .first()
        .map_or(0, |byte| usize::from(*byte) % types.len());
    let input = String::from_utf8_lossy(data);
    check_parse_arg(&input, &types[index]);
});
