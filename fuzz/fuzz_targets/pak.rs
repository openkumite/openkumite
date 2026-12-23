//! A game pak or a pak builder of any bytes: opened, then every file read, and given other logic. It is refused or
//! read, never a panic.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(mut pak) = kumite_pak::Pak::open(std::io::Cursor::new(data)) {
        let _ = pak.verify();
        let _ = pak.read("assets/a.json");
        let _ = kumite_pak::update(std::io::Cursor::new(data), pak.manifest(), b"\0asm\x01\0\0\0", std::io::Cursor::new(vec![]), |_| Ok(()));
    }
    let _ = kumite_pak::builder::manifest(std::io::Cursor::new(data));
    let _ = kumite_pak::builder::code(std::io::Cursor::new(data));
});
