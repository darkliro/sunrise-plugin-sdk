#![no_main]

use libfuzzer_sys::fuzz_target;
use sunrise_plugin_sdk_fuzz::check_namespaced_key;

fuzz_target!(|data: &[u8]| {
    let raw = String::from_utf8_lossy(data);
    check_namespaced_key(&raw);
});
