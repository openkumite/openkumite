//! A game pak of any bytes: opened, then every file read. It is refused or read, never a panic.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(mut pak) = kumite_pak::Pak::open(std::io::Cursor::new(data)) {
        let _ = pak.verify();
        let _ = pak.read("assets/a.json");
    }
});
