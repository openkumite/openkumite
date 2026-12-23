//! `browser`: the engine in a web page. (a game pak is wasm32 too, its sockets are the engine's: src/pak.rs)
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(browser)");
    let target = |k: &str| std::env::var(format!("CARGO_CFG_TARGET_{k}")).unwrap_or_default();
    if target("ARCH") == "wasm32" && target("OS") == "unknown" {
        println!("cargo::rustc-cfg=browser");
    }
}
