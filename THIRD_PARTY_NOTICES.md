# Third-party notices

OpenKumite's own code is under the [MIT licence](LICENSE-MIT). It contains, or is derived from, the following third-party
work. The Rust crates it depends on are under their own licences
(MIT, Apache-2.0, BSD, Zlib, MPL-2.0, ...), checked by `cargo deny` against `deny.toml`.

## OpenKumiteBeast

The console renderer (`crates/kumite_render/src/console`), its file formats (`crates/kumite_assets/src/console`), the
lockstep sessions (`crates/kumite_net/src/lockstep`) and parts of the audio output derive from
[OpenKumiteBeast v0.2.0](https://github.com/openkumite/open_kumite_beast/tree/v0.2.0).
Copyright (c) 2026 the OpenKumiteBeast contributors. Distributed under the MIT licence reproduced in
[LICENSE-MIT](LICENSE-MIT).

The unmodified Symphonia audio crates use MPL-2.0.
Their [source](https://github.com/pdeljanov/Symphonia) is available through crates.io.

## egui-wgpu 0.38 (`vendor/egui-wgpu/`)

A patched copy of [egui-wgpu](https://github.com/emilk/egui/tree/main/crates/egui-wgpu) by Nils Hasenbanck, embotech and
Emil Ernerfeldt, licensed MIT OR Apache-2.0; used here under the MIT licence ([its text](vendor/egui-wgpu/LICENSE-MIT)).
The patch builds it with wgpu 31.

## ggrs 0.13 (`vendor/ggrs/`)

A patched copy of [ggrs](https://github.com/gschup/ggrs) by Georg Schuppe and the ggrs contributors, licensed MIT OR
Apache-2.0; used here under the MIT licence ([its text](vendor/ggrs/LICENSE-MIT)). The patch lets it run in a game pak.

## matchbox_socket 0.14 (`vendor/matchbox_socket/`)

A patched copy of [matchbox_socket](https://github.com/johanhelsing/matchbox) by Johan Helsing and the matchbox
contributors, licensed MIT OR Apache-2.0; used here under the MIT licence ([its text](vendor/matchbox_socket/LICENSE-MIT)).
The patch uses rustls and isolates failed handshakes so other players can still join.

## wasmtime-internal-jit-icache-coherence 52 (`vendor/wasmtime-jit-icache-coherence/`)

A patched copy of [wasmtime's instruction cache crate](https://github.com/bytecodealliance/wasmtime) by the Wasmtime
Project Developers, licensed Apache-2.0 WITH LLVM-exception ([its text](vendor/wasmtime-jit-icache-coherence/LICENSE)).
The patch runs game paks on Android kernels without `membarrier`.

## winit 0.30 (`vendor/winit/`)

A patched copy of [winit](https://github.com/rust-windowing/winit) by the winit contributors, licensed Apache-2.0
([its text](vendor/winit/LICENSE)). The patch leaves a gamepad's stick and hat motion on Android to the system.

## Big Shoulders Display (`web/fonts/`, `app/fonts/`)

The Game data screen's typeface (its ExtraBold and Medium weights, built into the program: `app/fonts/`), and the
browser page's, [Big Shoulders Display](https://github.com/xotypeco/big_shoulders) by
Patric King (XO Type Co), licensed under the SIL Open Font License 1.1 ([its text](web/fonts/OFL.txt), also in `app/fonts/`). The web file is
the variable font's Latin subset, as packaged by [Fontsource](https://fontsource.org); `app/fonts/` holds two static
instances of it (weights 800 and 500, made with fontTools' instancer).

## bzip2 (through libbz2-rs-sys)

Disc images in bzip2-compressed `.zip` and `.7z` archives are read with libbz2-rs-sys, a Rust translation of bzip2 and
libbzip2 by Julian R Seward (Copyright (C) 1996-2021 Julian R Seward, 2019-2020 Federico Mena Quintero, 2021 Micah
Snyder; the translation (C) 2024-2025 Trifecta Tech Foundation and contributors), under the bzip2 licence
(`bzip2-1.0.6`).

## No game data

The repository contains no game data. Everything game-specific is read by the converters (ok_tekken3_converter,
ok_tekken2_converter, ok_hl_cs_converter, separate projects the game links) from the player's own copies, on the
player's device.
