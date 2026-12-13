#![no_main]

use libfuzzer_sys::fuzz_target;
use sunrise_plugin_sdk_fuzz::check_command_line;

fuzz_target!(|data: &[u8]| {
    let line = String::from_utf8_lossy(data);
    if let Err(err) = check_command_line(&line) {
        panic!("command line harness setup failed: {err}");
    }
});
