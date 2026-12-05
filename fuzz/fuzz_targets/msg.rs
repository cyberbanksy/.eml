//! Parse arbitrary bytes as an Outlook .msg and build the page doteml would render.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let msg = doteml::parse_msg_bytes(data);
    let _ = doteml::html::build_html(&msg, false);
    let _ = doteml::html::build_html(&msg, true);
});
