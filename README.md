# OpenKumite

A 3D fighting game engine in Rust that plays game paks. It runs natively (wgpu + winit), on Android and in the browser
(WebAssembly), with local multiplayer and online rollback netplay.

A **pak** is one file with a whole game in it: its data and its logic, built as WebAssembly. The engine draws, plays the
sounds, reads the controllers, keeps the saves and connects the players. It knows no game: a new game needs a new pak and
no change to the engine.

**Start with Game data → Main game.** Choose a game and select your own disc image. OpenKumite makes the game's pak on
your device and keeps it. The repository contains no game data.

## Games

Paks of these games can be made in OpenKumite from your own discs. Each pak builder is a project of its own, with the
game's logic and how to play it.

| Game | Stage | Your copy | Pak builder |
|---|---|---|---|
| Tekken 3 | full game | PlayStation, USA (SLUS-00402). Optional: Tekken 2 (USA v1.1), Half-Life's Counter-Strike levels, MAME's `tekken3.zip` | [ok_tekken_pak_builder](https://github.com/openkumite/ok_tekken_pak_builder) |
| Tekken Tag Tournament | full game | PlayStation 2, USA v2.00 (SLUS-20001) | the same |
| Tekken 4 | full game | PlayStation 2, Europe (SCES-50878) and Tekken Tag Tournament | the same |
| Battle Arena Toshinden 2 | full game, run by the disc's own program | PlayStation, USA (SLUS-00220) | [ok_toshinden2_pak_builder](https://github.com/openkumite/ok_toshinden2_pak_builder) |
| Tekken 5 | playable | PlayStation 2, USA (SLUS-21059) | [ok_tekken5_pak_builder](https://github.com/openkumite/ok_tekken5_pak_builder) |
| Dead or Alive 3 | playable | Xbox, USA | [ok_doa3_pak_builder](https://github.com/openkumite/ok_doa3_pak_builder) |
| Virtua Fighter 4 Evolution | playable | PlayStation 2, USA (SLUS-20616) | [ok_vf4_pak_builder](https://github.com/openkumite/ok_vf4_pak_builder) |
| Bloody Roar 3 | playable | PlayStation 2, USA (SLUS-20212) or Europe (SLES-50203) | [ok_bloody_roar_pak_builder](https://github.com/openkumite/ok_bloody_roar_pak_builder) |
| Mortal Kombat: Deception | **beta** | PlayStation 2, USA (SLUS-20881) | [ok_mk_deception_pak_builder](https://github.com/openkumite/ok_mk_deception_pak_builder) |
| Dead or Alive 2 Hardcore | **alpha** | PlayStation 2, USA (SLUS-20071) or Japan (SLPS-25026) | [ok_doa2_pak_builder](https://github.com/openkumite/ok_doa2_pak_builder) |
| Bloody Roar | **alpha**, versus mode | PlayStation, USA (SCUS-94199) and Bloody Roar 2 | [ok_bloody_roar_pak_builder](https://github.com/openkumite/ok_bloody_roar_pak_builder) |
| Bloody Roar 2 | **alpha** | PlayStation, USA (SCUS-94424) | the same |
| Bushido Blade 2 | **alpha** | PlayStation, USA (SLUS-00663) | [ok_bushido_blade2_pak_builder](https://github.com/openkumite/ok_bushido_blade2_pak_builder) |
| Dragon Ball Z: Budokai 3 | **alpha** | PlayStation 2, Europe (SLES-52730) | [ok_budokai3_pak_builder](https://github.com/openkumite/ok_budokai3_pak_builder) |
| Ehrgeiz: God Bless the Ring | **alpha** | PlayStation, USA (SLUS-00809) | [ok_ehrgeiz_pak_builder](https://github.com/openkumite/ok_ehrgeiz_pak_builder) |
| Garouden Breakblow: Fist or Twist | **alpha** | PlayStation 2, Japan (SLPS-25747) | [ok_garouden_pak_builder](https://github.com/openkumite/ok_garouden_pak_builder) |
| The King of Fighters: Maximum Impact 2 | **alpha** | PlayStation 2, Europe (SLES-54255) | [ok_kofmi2_pak_builder](https://github.com/openkumite/ok_kofmi2_pak_builder) |
| Last Bronx | **alpha** | Sega Saturn, USA (MK-81078) | [ok_lastbronx_pak_builder](https://github.com/openkumite/ok_lastbronx_pak_builder) |
| Rival Schools: United by Fate | **alpha** | PlayStation, USA (SLUS-00681), disc 1 | [ok_rivalschools_pak_builder](https://github.com/openkumite/ok_rivalschools_pak_builder) |
| Street Fighter EX3 | **alpha**, run by the disc's own program; from source, no download yet | PlayStation 2, USA (SLUS-20130) | [ok_sfex3_pak_builder](https://github.com/openkumite/ok_sfex3_pak_builder) |
| Zero Divide | **alpha** | PlayStation, USA (SLUS-00183) | [ok_zero_divide_pak_builder](https://github.com/openkumite/ok_zero_divide_pak_builder) |
| Tobal 2 | **playable prototype** | PlayStation, Japan (SLPM-86033) | [ok_tobal2_pak_builder](https://github.com/openkumite/ok_tobal2_pak_builder) |
| Soulcalibur II | **prototype** | PlayStation 2, USA (SLUS-20643) | [ok_soulcalibur2_pak_builder](https://github.com/openkumite/ok_soulcalibur2_pak_builder) |
| Cross-fight | experimental | the discs of any two of these games or more: their fighters against each other | [ok_crossfight_pak_builder](https://github.com/openkumite/ok_crossfight_pak_builder) |

## Repository layout

| Path | What it is |
|---|---|
| `app/` | `openkumite`: the window, the Game data screen, input, saves, settings, and [the player of paks](app/src/games/pak.rs) |
| [`crates/kumite_pak/`](crates/kumite_pak/src/lib.rs) | The pak file: its manifest, logic and assets |
| [`crates/kumite_sdk/`](crates/kumite_sdk/src/lib.rs) | What a game's logic calls: drawing, sound, input, saves, rollback |
| [`crates/kumite_vm/`](crates/kumite_vm/src/lib.rs) | Runs a pak's logic |
| [`crates/kumite_builders/`](crates/kumite_builders/src/lib.rs) | Loads and runs pak builders (`.builder` files), which make paks from discs; a browser runs them in `web/build_worker.js` |
| `crates/kumite_assets/` | Models, images, sounds and draw commands |
| `crates/kumite_render/`, `crates/kumite_view/` | GPU, scene renderer, palette and PS2 passes, frame capture; the camera and the vertices |
| `crates/kumite_audio/` | Audio output, music, samples and offline mixing |
| `crates/kumite_fs/` | File reads |
| `crates/kumite_net/` | UDP, WebRTC, room messages, input prediction, rollback and lockstep sessions |
| `crates/kumite_settings/` | Graphics settings and controls |
| `crates/serve/` | Small local web server for the browser build |
| `games/ledge/` | A tiny original game: the example of a pak |
| `web/`, `packaging/` | The browser build, and the packages of the other platforms |
| `fuzz/` | cargo-fuzz targets for everything read from files or the network |
| `vendor/` | Patched egui-wgpu, ggrs, matchbox_socket, wasmtime's instruction cache crate and winit |
| `check.sh` | Every check, also run by the git hooks |

See [the engine's services](docs/engine.md) for what belongs where. What the pak builders share is in
[ok_pak_common](https://github.com/openkumite/ok_pak_common).

## Adding games

**Game data** opens on first launch, and later from a game's title screen or menu. On desktop,
`openkumite --game-data` goes straight to it. Use the arrow keys, Enter and Esc, a mouse, a touchscreen or a gamepad.

A **pak builder** makes a game's pak from your disc. **Pak builders** downloads the one of your
game, keeps it up to date in the background, and offers its other versions, by number or by SHA-256. A `.builder` file
can be added there too, or dropped on the window. OpenKumite runs a builder in a sandbox: it sees only the disc you
choose, with the files beside it.

1. Get your game's builder in **Pak builders**.
2. Open **Main game** and select the game you want to play.
3. Choose your disc image. For a multi-track disc, keep the CUE and all its BIN files together; in a browser, select
   them all at once. The game's page lists every disc it needs and what is optional.
4. Wait for the pak to be made, then select **Play**.

A `.pak` made elsewhere can be added too, or played directly: `openkumite game.pak`. Every pak stands alone: it needs no
other pak and no disc. Paks hold data from your discs: keep them for your own use.

On desktop, paks are kept in the folder `paks`, and builders in `builders`, of the first of these:

1. `--assets DIR`
2. the `OPENKUMITE_ASSETS` environment variable
3. `assets/` next to the executable
4. per-OS places: on macOS the `.app`'s `Contents/Resources/assets` and `~/Library/Application Support/OpenKumite/assets`;
   on Windows `%APPDATA%\OpenKumite\assets`; on Linux `$XDG_DATA_HOME/openkumite/assets` (`~/.local/share`), then
   `$XDG_DATA_DIRS` (`/usr/local/share`, `/usr/share`)

## Running natively

```sh
cargo run --release --bin openkumite
cargo run --release --bin openkumite -- --help     # the full command line
```

### Nix (Linux)

`flake.nix` builds the game and `serve` for x86_64 and aarch64 Linux (macOS uses the `.app` from the releases).
Flakes must be enabled (`experimental-features = nix-command flakes`).

```sh
nix run github:openkumite/openkumite -- --assets DIR   # play without a checkout
nix profile add github:openkumite/openkumite           # install openkumite and serve (older Nix: install)
nix build                                              # in a checkout: result/bin/openkumite, result/bin/serve
nix develop                                            # the toolchain and libraries for check.sh and the browser build
```

On NixOS, add the flake as an input and put `inputs.openkumite.packages.${pkgs.system}.default` in
`environment.systemPackages` (or `home.packages`).  On other distributions a Nix-built program may not find the system's GPU driver;
if the game reports no GPU, start it through [nixGL](https://github.com/nix-community/nixGL).

### Controls

| | Move | Buttons 1 2 3 4 | Start |
|---|---|---|---|
| One player | arrows or WASD | U I J K | Enter |
| Two players, player 1 | WASD | F G V B | |
| Two players, player 2 | arrows | ; ' . / (or numpad 4 5 1 2) | |
| Gamepad | d-pad or stick | Square Triangle Cross Circle | Start (Select = back) |

Gamepads need no setup, also when plugged in during a game: PS5 and PS4 pads, Xbox Series and One pads, and other USB and
Bluetooth pads. On a Mac an Xbox pad on a cable needs macOS 15. The first pad used plays P1, the next P2, up to four.
A pad with a wrong layout takes an SDL line in `gamecontrollerdb.txt` beside the saves.

F7 opens the settings in any game: the picture, the volume, the keys and the gamepads, and the way back to Game data.

## Android build

The main Android renderer tries Vulkan first and falls back to OpenGL ES if
setup returns an error. Android Adreno GPUs use a simpler particle vertex
shader at startup. Other GPUs keep their existing particle shader.
The selected GPU and backend appear in `adb logcat -s openkumite`.

`sh packaging/android/build.sh` builds `target/android/openkumite.apk` for arm64 phones and tablets (needs
`ANDROID_HOME`, `ANDROID_NDK_HOME`, cargo-ndk and a JDK).

The APK makes the paks on the device. To install a disc from your phone, SD card or USB drive, follow these steps.

1. Put the disc image in its own folder, for example `Downloads/My disc/`. Keep the CUE
   and all BIN tracks together.
2. Open **Game data → Main game**, select your game and choose the disc's folder in the Android file picker.
3. Allow space for both the temporary copy and the pak. The app removes the temporary files afterwards. Then tap **Play**.

Use **Game data** to replace or remove a game. Uninstalling the app deletes its paks.
Play with the on-screen controls or a gamepad.

## Browser build

```sh
sh web/build.sh          # wasm + JS glue into web/pkg (installs wasm-bindgen-cli on first use); --fast for a quicker build
sh web/serve.sh          # http://127.0.0.1:8770/ ; `sh web/serve.sh 8080 --bind 0.0.0.0` for a LAN
```

On Windows, `web\build.bat [--fast]` does the same (the compressed copies come from `web\compress.ps1`: gzip,
and brotli too under PowerShell 7); serve with `cargo run --release -p serve -- 8770 web`.

Open **Game data → Main game** in the [web player](https://play.openkumiteengine.dev), choose the game and select all
files of its discs. The pak is made locally in a worker (`web/build_worker.js`) and
kept in the browser's private file system (OPFS). **Game data** shows the storage used and removes games. A `.pak` or
`.builder` file can be dropped on the page.

Stable releases deploy this build to [Cloudflare](https://play.openkumiteengine.dev)
and [GitHub Pages](https://openkumite.github.io/openkumite/). Each site keeps separate browser
storage. If you switch sites or clear site data, you may need to add your games again.

Each release's downloads are also on Cloudflare's CDN (R2), at `https://download.openkumiteengine.dev/vX.Y.Z/NAME`, with
`vX.Y.Z/release.json` (the files, sizes and SHA-256) and `latest.json` (the latest release's): release.yml calls cdn.yml,
which runs `packaging/cdn/upload.sh`. For the browser version, `pages.yml` compresses the Cloudflare
copy of `pkg/openkumite_bg.wasm` to fit the 25 MiB limit per file. The Worker in
`packaging/cloudflare/play.mjs` serves it at the original URL so the offline cache still works.
The workflow checks that the browser receives the same WebAssembly bytes as on GitHub Pages.
Both deployments take `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` from the
repository's `cloudflare` environment. An earlier release goes on the CDN by hand: Actions, cdn, Run workflow, its tag.

The page is a PWA: the browser offers to install it (Chrome and Edge: the install icon in the address bar; Android:
**Add to Home screen**; iPhone and iPad: Share → **Add to Home Screen**), and the installed game opens full screen.
Its service worker (`web/sw.js`) keeps the page and the game itself, so after one visit online it also starts
offline. The game data is never in that cache: it stays the copy the browser keeps. The install icons are in
`packaging/web/`, made from the SVG by `sh packaging/icons.sh`.

## Online play

Players meet in a room on a [matchbox](https://github.com/johanhelsing/matchbox) signalling server and connect over
WebRTC; matches use rollback netcode (ggrs). Which modes can be played online is up to the game: see its pak builder.
Every player needs the same pak: it is compared before a match starts. Native builds can also connect directly by IP.

## Saves

Records, unlocks and settings are kept in the system's application data folder (macOS
`~/Library/Application Support/OpenKumite`, Windows `%APPDATA%\OpenKumite`, otherwise
`$XDG_DATA_HOME/openkumite`), or in local storage in a browser. `OPENKUMITE_SAVE_DIR` overrides the folder.

## Releases

A release's tag is `vX.Y.Z`, equal to the workspace version in `Cargo.toml` (`vX.Y.Z-suffix` for a pre-release).
Either push the tag (`git tag v1.2.3 && git push origin v1.2.3`: the release is made with GitHub's list of changes),
or publish a release on GitHub's Releases page (its title and text are kept). Either way
`.github/workflows/release.yml` builds every platform with the `dist` profile and, only when all of them built,
attaches the files below and adds a Downloads section to the release's text. Run by hand
(Actions → release → Run workflow) on any branch, it builds the same files without publishing them: they are the
run's artifacts, named `vX.Y.Z-dev.<commit>`.

| Download | Built as |
|---|---|
| `linux-amd64`, `linux-arm64` | glibc 2.28 baseline (any distribution since 2018); only libc, ALSA and libudev needed, the GPU and display libraries are loaded at start. `serve` is static (musl) |
| `.deb`, `.rpm`, `.pkg.tar.zst` (Arch) | that build as a package (`packaging/linux/nfpm.yaml`, made with nfpm): `/usr/bin/openkumite`, a desktop entry and icon, the docs and licenses |
| `.apk` (Alpine) | Alpine's own build, linked dynamically to musl (`packaging/linux/alpine.sh`), packaged the same way |
| `windows-amd64`, `windows-arm64` | C runtime linked in (`.cargo/config.toml`): no VC++ redistributable; the icon is in the `.exe` |
| `macos-arm64`, `macos-amd64` | `OpenKumite.app` (`packaging/macos/bundle.sh`) for Apple Silicon or Intel, macOS 11+ |
| `web` | the browser build (`web/build.sh`) |
| `android-arm64.apk` | the Android build (`packaging/android/build.sh`), Android 8+, signed with the project's release key so each release updates the last |

The game is not a static musl binary on Linux: a static program cannot load libraries, and the game needs the
system's Vulkan / OpenGL and X11 / Wayland libraries to draw.

The icon is `packaging/openkumite.svg` (Linux and the browser use it as it is); `sh packaging/icons.sh` makes the
Windows `.ico` and the macOS `.icns` from it again after a change.

## Development

```sh
sh check.sh commit   # no games in the engine, rustfmt, clippy (native, wasm, fuzz) with -D warnings, tests
sh check.sh push     # the above and cargo deny (default)
sh check.sh all 60   # the above and every fuzz target for 60 s each
```

The git hooks (`.cargo-husky/hooks`) run `commit` and `push`. The wasm lint needs `rustup target add
wasm32-unknown-unknown` (`nix develop` on Linux has it all); fuzzing needs nightly and `cargo-fuzz`. Tests that need a
game's pak read its path from a variable and are skipped without it.

Code rules (workspace lints): no `unsafe` (except the macOS haptics FFI), and no `unwrap` / `expect` / `panic!` on
anything that comes from outside: the game must never crash on bad files or network packets.

### Adding a game

1. Write the game's logic against [`kumite_sdk`](crates/kumite_sdk/src/lib.rs); [`games/ledge`](games/ledge/src/lib.rs) is
   the smallest example. `sh games/build.sh` builds it into a pak.
2. To make its pak from a player's files in the Game data screen, write a pak builder: a project that implements
   `PakBuilder` of [ok_pak_common](https://github.com/openkumite/ok_pak_common), whose `build_module.sh` makes the
   `.builder` file.

Nothing in this repository names a game: `sh check.sh games` fails when something does.

## Support the project

OpenKumite is free and open source. If you'd like to support its development, donations are welcome at these
addresses:

| Coin | Address |
|---|---|
| Bitcoin (BTC) | `bc1puxjzrjz0yfw5xznkmv0yhe6wud28scph2y0cwtk6z6urlhuegrlqcvqrll` |
| Ethereum (ETH) | `0xC82E94EA70f60e63B6986A607d8A7B64E98Eb22A` |
| Litecoin (LTC) | `ltc1qxppr2tj7nhln2crjky9zv4v6ulrydwgqvgvr0w` |
| Monero (XMR) | `84fk4XZUEDUEMf361cRLPYWpb9rYboE3PhpVtfWBeYv9hjDVC7aRG9masitA4a7a53Vpj2FuCvRuuMAwqkmbnDEzK46kqiN` |
| Toncoin (TON) | `UQA7qAm9un_CIUXyF-MmTVjxrD-_xD6rIqg66ipBvunKWhEw` |
| TRON (TRX) | `TUUjouWAvzsbdpD6xBqNJgGAaoKb2BmG2K` |

Send only the coin named on each row to its address; a coin sent to another coin's address is lost.

## License

OpenKumite's code is licensed under the [MIT licence](LICENSE-MIT).
See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for the vendored code.
