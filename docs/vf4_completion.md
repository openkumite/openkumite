# Virtua Fighter 4 Evolution completion

Target agreed on 2026-12-05: reproduce the original USA PS2 Evolution game
(SLUS-20616), including combat, menus, Arcade, Quest, Training, saves, and
audiovisual presentation. Gameplay accuracy takes priority. Supported targets:
macOS, Windows, Linux, and Android remain eventual targets. The user narrowed
current testing to macOS on 2026-12-05; other platform validation is deferred.
Browser support is outside this milestone.

Architecture confirmed by the user: a native, high-level port in OpenKumite,
not an emulator or a recompilation of PS2 machine code. Reverse engineering
establishes the rules; the converter exports assets and declarative game data;
OpenKumite implements the behavior in its own simulation and presentation code.
PCSX2 is an optional development reference for measurements, never a runtime
dependency of the port.
The implementation must be our own Rust code. Optimize measured costs while
preserving the observed gameplay rules; performance gains need measurements.

Completion requires implemented behavior and evidence against the original;
exporting a table or passing the existing combat fixtures alone is insufficient.
The user requires graphics at least as good as the original: compare models,
animation, stage geometry, materials, lighting, effects, camera, and UI against
matched PS2 reference scenes. Higher resolution alone does not satisfy this.
Show a tested playable demo when the full milestone is complete.

Host resource constraint (2026-12-06): aim to keep total macOS RAM usage below
95%. Run conversion, builds and graphical checks sequentially; use limited
build parallelism. The local `target/vf4-run/memory-guard.py` checks host memory
and job headroom before starting, then terminates its own process group at 93%
to leave a margin. It cannot guarantee that unrelated host allocations remain
below the limit. At 00:15 Dubai time the host reported about 31/32 GiB used,
including 29 GiB wired, despite all emulator/engine/converter processes having
exited. Heavy validation must wait for host memory to recover.

## Baseline

- Engine: `f6118065`, workspace 0.7.5.
- Public converter: `76acb2f`, pack format 5.
- Native macOS release build passes. A 600-frame Akira/Lau CPU fight renders on
  Metal. All 7 VF4 unit tests and 9 real-data integration tests pass.
- Current application: title and one fight; keyboard input, standing dummy,
  second player or simplified CPU. This is an alpha, not a complete game.
- Prior research under the neighboring `32_openkumite_work/vf4/` contains
  specifications, PCSX2 traces, and a coverage audit. Its old local converter
  branches are frozen; development uses the public converter's history.

## Current coverage (2026-12-06, counterattack update)

The full milestone is **incomplete**. No final demo or graphical-parity claim.

| Area | Implemented and exercised | Still required |
| --- | --- | --- |
| Converter | Roster/stages/assets/gameplay tables, menu extraction fixes, Training windows and command icons | Remaining mode data, effects and export/runtime completeness |
| Combat | Native inputs, attacks, guards, damage/recovery, throws/reversals/escapes with PS2 fixtures | Exhaustive roster coverage, special stances/resources, defense/recovery and environmental edge cases |
| Versus | Two-player selection, results/rematch/reselection, saved win/loss profiles | Rank progression and full post-match presentation |
| Arcade | Four-course progression, round clock, Continue/Game Over | Full CPU behavior, ending, records and presentation |
| Free Training | Basic CPU reactions, jump, speed, rings, position save/restore, guard counterattacks | Command demos, tutorials/trials, recording/playback, display/details and special-state behavior |
| Quest / Options / Replay | Exported data and partial infrastructure | Complete playable native flows and persistence |
| Graphics/audio | Native Metal rendering, converted models/stages/textures, music and effects | Matched camera, shading, faces, hair/cloth, reflections, stage effects, transitions and audiovisual audit |
| Verification | macOS build; 31 VF4 unit and 26 real-asset combat tests; 6 converter UI tests; strict Clippy | Full-mode playthroughs, longer active stability tests, eventual Windows/Linux/Android testing |

The earlier host-memory emergency cleared. The latest hidden-window regression
stayed below 40% host RAM after fixing unsubmitted GPU uploads; see the final
section for measurements. Conversion/build checks continue under the RAM guard.

## Work and acceptance criteria

Each item stays open until both converter output and engine consumption are
verified. Existing tests must continue to pass; missing assets must be reported
as skipped coverage, not as evidence that a feature works.

- [ ] Combat inputs: command recognition, directional/held motion branches,
  cancels, buffered inputs, simultaneous buttons, side changes, throw escapes.
  Compare input and motion timelines with PCSX2, including boundary frames.
- [ ] Combat rules: all fighters, Shun drink-dependent rules, stances, throws,
  reversals, evades, stagger recovery, ukemi, rising, juggles, wall/fence and
  corner interactions. Record frame, damage, position, and recovery differences.
- [ ] CPU: original mode selection, difficulty/rank parameters, Arcade scaling,
  defensive responses, and Quest NPC characteristics.
- [ ] Round/match flow: intro, calls, clock, KO/time-up/draw, replay, win poses,
  camera, retry/continue, and transitions.
- [ ] Front end: original title/attract sequence, menu tree, character/costume
  and stage selection, pause, options, controller configuration, and results.
- [ ] Arcade: all four courses, progression, Dural, continues, ending and records.
- [ ] Quest: player card, arcade map, NPCs, rankings, quests, tournaments, prizes,
  shop, customization, progression, ending, and persistent saves.
- [ ] Training: Free settings/dummy, Command checks/demos, Trial tutorials,
  tactics/challenges/missions, and Guide.
- [ ] Replay: recording/playback and the original replay user flow.
- [ ] Presentation: fonts/text, HUD effects, faces, cloth/hair, stage effects,
  reflection surfaces, breakable scenery, hit/guard/voice sounds, ambience,
  music loops, and movies. Compare representative frames and audio events.
- [ ] Conversion: complete required data, explicit versioning and compatibility,
  repeatable output, malformed input handling, and conversion from the user's
  archived disc without external conversion programs.
- [ ] Native delivery: build and meaningful platform checks for macOS, Windows,
  Linux and Android; desktop/gamepad/touch flows as applicable. Document any
  platform that has only been cross-compiled rather than exercised.
- [ ] Other games: simulation/replay regressions and representative rendering
  checks for Tekken 3, Tekken Tag Tournament, and Tekken 4.

## Evidence discipline

Keep small behavioral fixtures and their provenance with tests. Keep disc data,
emulator states, converted assets and captures outside tracked source. Use an
isolated emulator data directory and test saves. Do not replace the user's
memory cards or active game selection. Label reverse-engineered code evidence,
live emulator measurements, and approximations separately.

## Current work

Implemented directional press/hold branch conditions and release thresholds.
The converter now emits Evolution's branch rules in `gameplay/input.json`
(pack format 6); the engine reads them and supports existing format-5 packs
with the verified Evolution table. Button counters now count all held subsets,
retain counts for one release frame, and restart after a one-frame release.

Evidence on 2026-12-05:

- Table values checked against SLUS-20616 and live PCSX2 2.8.2 memory.
- Aoi Tenchi up/down/release transitions compared against PCSX2; corresponding
  native regression test checks the destination motion and its first frame.
- G+P+K hold/release/repress timeline measured from the original's input
  counters; a native unit test checks the same counter/event timeline.
- Fresh conversion from the supplied ZIP completed: format 6, 16 fighters,
  44 stage entries, fingerprint `29dd0af4684be32c`.
- Converter tests pass, including Evolution disc checks, the input-table
  assembly test, and two complete conversions with matching fingerprints.
  The vanilla VF4 disc check had no supplied disc and skipped its assertions;
  four optional converter unit tests remain ignored.
- The VF4 simulation crate passes `cargo check` for Windows x86_64 MSVC,
  Linux x86_64 GNU, and Android aarch64. These are compile checks, not complete
  application builds or device gameplay tests; performed before the user
  narrowed current testing to macOS.
- Native macOS release build, strict VF4 lint checks, 11 unit tests and 18
  real-asset fight tests pass. The Aoi test also passes with the freshly
  converted format-6 rules. A 600-frame Aoi/Lau CPU fight renders on Metal.

The public converter dependency is still `76acb2f`; local converter work is in
the neighboring `32_openkumite_work/vf4_complete_conv` checkout. A coordinated
release needs the converter changes published and the engine lockfile updated.

Additional combat work on 2026-12-05:

- Base throw damage now waits for the victim's type-7 impact frame. Akira's
  throw is checked at every victim frame: 10 damage at 34, then 10/5/10 at
  40/47/62. Changing the animation cancels pending base damage.
- Neutral throw escapes run both characters' paired animations, cancel damage
  and the previous grab alignment, and release control independently. A live
  Brad/Akira trace verifies frame-10 escape, 41/47 recovery, wrong-direction
  and late-input rejection, and Akira's frame-42 follow-up jab.
- `tests/evo_ps2_escapes.json` records live escape destinations, transition
  frames, recovery fields and facing changes for all 16 fighters. The corresponding
  native roster test passes. These traces force the loaded throw on the training
  opponent so that the human player can enter the escape; they do not establish
  pose/position parity or every situational throw variant. Dural was captured on retry after its training state settled.
- Motion-entry turns (header bit `0x400000`, setup type 23 override) now apply;
  paired throw victims retain the facing supplied by their alignment. A native
  rendered escape exposed this missing half-turn. The corrected sequence is
  `target/vf4-run/escape-native-fixed.png`; traces include yaw, stance and mirror.
- Restricted escape attempts consume their type-7 counter before direction
  checks, following `rctc_check_nuke` and setup type-25 flags. Brad's left/right side escape direction and single-attempt restriction are now
  checked against live PCSX2 runs. A wrong attempt consumes the counter even if
  the correct direction follows inside the input window. Wider side-throw
  coverage remains open.
- Escape exit rotations are preserved until the next voluntary motion, including
  the type-6/type-7 angles. Recorded exit-facing transitions pass for 14 fighters;
  the longer Lau/Lei-Fei exits were outside the reference capture window.
- Throw fixture labels now map Brad/Goh to the actual MUE/JDK banks, so the
  existing default-throw damage test exercises all 16 fighters.

- Pre-grab inputs now replay through flag-2 branch records, using a bounded
  unprocessed history and preserving each sample's direction/counters. Live
  idle/busy-jab measurements and the 11/12-frame expiry boundary are recorded in
  `tests/evo_ps2_escape_buffer.json`, exercised from both native player seats.
- Native capture review caught a coordinate-convention mistake in entry/exit
  rotations: PS2 positive yaw faces +X, while the native model transform faces
  -X. Turn deltas are now negated. The original `rob_revise` also suppresses
  idle auto-turning for motion flag `0x1000`; the engine now respects it.
  Live Brad/Akira idle recovery was captured for 140 frames; the roster test
  checks normalized exit angles and that idle facing remains fixed afterward.

- Ordinary attack recovery now replays unprocessed command samples with the
  original press-combining delay. `tests/evo_ps2_command_buffer.json` records
  ten live whiffed-jab cases, including the expiry boundary and presses after
  recovery; native tests exercise both seats. Recognition now treats the first
  actionable update as free instead of waiting an extra frame.
- Accepted CTRL follow-up requests can replace a busy attack. Previously the
  recognizer accepted Akira's follow-up, but `control` discarded the request.
  `tests/evo_ps2_jab_followup.json` captures actual P, release, P input: early P
  starts motion 1332, later P starts a new jab 1079. Both seats pass.
- CLI window capture and targeted macOS keyboard events work with the current
  permissions. An actual native window was started with Enter, moved with
  Right, and punched with K; the captured HUD reports one hit / 12 damage.
  Captures: `target/vf4-run/native-window-start.png`, `native-window-jab.png`.
  Original PCSX2 window captures also work (`pcsx2-live.png`,
  `pcsx2-escape-end.png`). CUA host startup failure does not block this route.

- Corrected converter topology for word-indexed stage polygons. The original
  `put_dc_poly` path uses perimeter quads; compact byte-indexed fighter geometry
  still uses strips. A visual check caught the distinction before accepting the
  fix. All 1,639 fighter GLBs remain byte-identical to the previous conversion.
  Training Room 1's geometry check went from 408 folded quads to zero. Converter
  validation: 61 unit tests passed (four optional fixtures ignored), plus three
  enabled real-disc/input tests. `tests/model.rs` checks actual training panels;
  `docs/model_polygons.md` records executable addresses and format differences.
  Native captures: `geometry-fixed.png`, original `pcsx2-graphics-centre.png`.
  The captures still differ in lighting, stage surface passes and presentation;
  this is not graphical parity. The new local pack is `vf4_geometry_data`.

- Added named TTB stage texture sequences to the converter and native renderer.
  The complete local pack `vf4_animation_data` has fingerprint
  `4182d0b9ae52023d`. Training Room 1 exports all 56 frames of its four
  sequences; the native render binds them to 32 stage parts. Arena's 60-frame
  sequence binds to 52 parts. Frames are uploaded once when loading the scene,
  then shared by compatible materials; each tick changes only the binding.
  Existing packs without the optional animation table remain compatible.
  Original fractional timing is checked bit-for-bit against 151 live PS2
  frames in `evo_ps2_stage_textures.json`, including wraparound. Native default
  float rounding was caught by this test and corrected.
  Captures `animated-room-frames/0000.png` and `0012.png` show the monitor
  changes; `animated-room-check.mp4` is the local 125-frame verification clip.
  Tracks for separate effect models are exported but not yet drawn there.
- VF4 now uses the renderer's existing byte-colour modulation/blending path,
  matching GS colour arithmetic instead of linear-light modulation. The
  `gamma-room.png` check shows the changed fighter shading. This does not
  supply missing gloss, reflections or proper stage passes; room surfaces
  remain visibly different from the reference.
- Validation after these graphics changes: 13 VF4 unit tests and all 18
  real-asset fight tests pass with the new pack. Strict lint checks pass for
  the application, VF4 simulation and asset loader. Converter: 62 unit tests
  pass (four optional fixtures ignored), and both real-disc model/animation
  tests pass. `docs/stage_textures.md` in the converter records the format and
  original function addresses. No claim of full game or graphics completion.

- Found and fixed indexed TEX palette alpha conversion using an original GS
  dump. The source brown-panel palette has alpha 140; original VRAM has 70.
  The converter previously doubled/clamped source alpha, making it opaque.
  The new conversion preserves the original truncation and 255 exception for
  both indexed formats and all palette variants. Direct-colour decoding is
  unchanged. Converter validation: 63 unit tests pass, four optional fixtures
  ignored, three real-disc model/texture tests pass, strict lint passes.
  Details: converter `docs/texture_alpha.md`.
  Fresh pack `vf4_alpha_data` fingerprint `01c586c655e5aa38` rendered on Metal
  in `alpha-fixed-room.png`; the brown translucent room panels are restored.
  Inspection also shows unresolved fighter layer/depth artifacts around Akira's
  belt and trousers. This pack is still under visual review; the launcher
  remains on `vf4_animation_data` until that review passes. The old opaque-layer
  filter-removal experiment was reverted; no diagnostic shader changes remain.
- The latest live-window input attempts did not establish a successful hit
  (HUD still zero); do not count them as input validation. The current
  `--training` flag affects HUD only: an early input can land during the
  100-frame Ready phase, and after 30 seconds the normal round expires, leaving
  a standing pair under the training HUD. Proper Free Training flow is still
  required. Earlier successful one-hit window evidence remains separate.

Still open within combat inputs: full branch-list semantics, broader command
history/charge coverage, wider side-specific escape coverage, cancel timing and broader directional/
side-switch measurements. These changes do not establish fidelity of all 264
branch records with directional or hold conditions. The major mode and
presentation items above remain open.

The separate VF1 10th Anniversary bonus game is deferred until VF4 Evolution is
complete (user decision, 2026-12-05).

## Local macOS run

From the engine checkout, the local launcher uses the new format-6 conversion
and isolated saves:

```sh
./target/vf4-run/launch.sh --player AOI --opponent LAU --stage ARE
```

The build is `target/release/openkumite`. The converted game is under the
neighboring `32_openkumite_work/vf4_alpha_data/packs/vf4`. Neither the
launcher nor game data is tracked. The rendered verification frame is
`target/vf4-run/aoi-format6.png`. The scripted escape video is
`target/vf4-run/escape-native.mp4` (960x720, 60 fps, captured audio; local test
artifact, not an audiovisual parity claim). Press Enter to start; arrows move, J guards,
K punches, L kicks. This front end currently launches a single fight.

## Free Training and fighter depth follow-up (2026-12-06)

The user raised the host RAM ceiling to 95%; the guard now stops its own job
at 93%. An earlier reference launch was stopped at 83.1% under the old limit.
Host memory subsequently recovered, allowing sequential validation to resume.

Free Training now enters the fight immediately in both the window and headless
front ends. Its hidden 120-second clock refreshes each frame. Damage statistics
are independent of health, as `rob_sub_energy` (SLUS-20616 `0x1fc9b8`) records
damage then bypasses health subtraction in Training. The damage HUD consumes
combo damage instead of inferring it from health loss. A standing hit's combo
clears when stun reaches zero (`rob_info`, `0x2016c4`).

Live PCSX2 evidence: `tests/evo_ps2_training.json` retains the beginning and
end of a 1,950-frame measurement (full local trace in
`target/vf4-run/training-reference.json`). Akira's jab causes 12 combo damage,
health stays 201, the clock stays 7199/7200, and the combo clears 17 frames after
the hit. Native regression checks these rules, repeated jabs totaling 252
nonlethal damage, and ordinary matches retaining health loss and countdown.
All 19 real-asset fight tests pass with the alpha-corrected pack; 13 unit tests
also pass. Free Training's full settings, reset/ring-out flow, recording,
Command, Trial and Guide remain incomplete.

The GS dump also establishes fighter transparency depth behavior:
`set_rob_alpha_mode` (`0x2bbe90`) installs `TEST_1 = 0x5140B`, meaning alpha
at least 64/128 writes depth; smaller alpha writes framebuffer only. The shared
renderer previously used Tekken Tag's 128/128 threshold for these meshes.
VF4 now supplies its own threshold through lighting mode 5's fourth parameter;
other lighting modes retain their previous threshold. Akira TEX entries 9–14
match the dump's CLUT RGB and the corrected alpha upload exactly. Native `alpha-depth-room.png` removes the belt/trouser holes seen before the
change. Live keyboard captures `training-window-after-hit.png` and
`training-window-continued-hit.png` show a 12-damage jab, a 25-damage kick and
a later successful jab beyond the former 30-second time-out. These checks
do not establish visual parity or implement missing gloss passes.

Visual follow-up also rendered Aoi/Lau in ARE (`alpha-depth-arena.png`) and
Pai/Sarah in NYC (`alpha-depth-city.png`). The alpha-corrected pack is now the
local launcher's default. The NYC check exposes remaining lighting differences;
these captures are regression evidence, not an accepted final demo.
The additional Free Training throw test passes: Akira's 10/10/5/10 damage
impacts accumulate to 35 while health stays 201. Total verified VF4 coverage
is now 13 unit tests plus 20 real-asset tests (the original 19-test run and the
subsequent targeted run covering both Training tests).

Final validation for this follow-up: macOS release build and strict Clippy
(`--all-targets`, application/assets/render/VF4) pass. A fresh 240-frame native
throw capture verifies unchanged health and 35 accumulated damage; inspected
frames 118 and 131 show the 25- and 35-damage HUD states. Local
`target/vf4-run/training-regression.mp4` is a four-second 960x720 H.264/AAC
regression recording (60 simulation frames per second, 48 kHz stereo source).
The captured audio contains samples, but audiovisual parity is not established.
This is not the finished demo. No heavy job remains running after this check.

Front-end and font work (2026-12-06, still incomplete):

- Native menu navigation now follows the converted `sMainSel_*` links, remembers
  parent selections and wraps rows. PCSX2 confirmed that ordinary Arcade enters
  character selection directly, despite a course subtree in the stored data.
- Free and VS enter native character selection. A real macOS window was driven
  from the title through Training/Free, selected Akira/Brad, loaded TRA1, moved
  and landed a 12-damage jab, then returned to the Free menu. This is only a
  navigation/basic fight check, not completion of either mode.
- The converter exports all 128 English FTS files with their original subset
  fonts and text. It preserves inline markup and unassigned custom character
  codes; `TRIAL_TITLE_A26` needs two atlas pages. Main-menu help uses the original
  font. Live font fields verified 20x22 cells, one pixel tracking and US spacing.
- Constant-colour texture layout scoring now considers coverage, fixing the
  ring and other alpha masks. UI rendering comparisons still show background,
  animation, sprite sampling and selector composition differences. The original
  asymmetric LibWindow border is implemented; its latest sampling correction
  awaits another capture. The selector was corrected from the VF1 bonus atlas
  to the ordinary Evolution atlas; this correction also awaits window review.
- Arcade now enters native character selection and course fights (see below). Pause/settings,
  costumes/stages, Quest, command/trial checks, replay and
  saves remain open. Escape currently returns directly from a fight to the menu.

CPU rank work:

- Live `enm_rank_set` measurements cover every rank 0..30, including all three
  delays and eight base rates (`tests/evo_ps2_cpu_ranks.json`). The test varied
  the relevant in-memory rank-table cell with a standing training dummy, then
  restored it and reloaded the reference state; no memory-card save was changed.
- Found that the converter's generic word export truncates two bytes from the
  final fourteen-byte rank record. Added typed `rank_parameters` preserving
  all 31 rows, alongside the existing objects. Native CPU can select the base
  attack rate/delay and chapter-dependent sequence table. Situational rate
  adjustment, defensive modes, move memory and overall CPU parity remain open.

Validation after menu/rank changes: 17 VF4 unit tests and all 20 real-asset
fight integration tests passed against the new font/mask pack
(`vf4_menu_data`, fingerprint `817cb95810121355`). This pack predates the typed
CPU rank export and must be regenerated before explicit rank selection is used.
The window now also clears held inputs on focus loss and caps overdue catch-up
at six simulation updates, avoiding a burst of stale input after suspension.


Arcade progression and selector follow-up (2026-12-06, incomplete):

- Native Arcade state now uses all four converted 11-bout courses, their stage
  mapping and difficulty-dependent CPU ranks. It advances to Dural after the
  tenth win and terminates after the eleventh; it does not wrap the course.
  Pure tests cover all four courses, retry invariants and missing assets.
- A live retail win advanced course 3 from Lion/CAS to Brad/BAN. A controlled
  loss retained the chapter and 185 elapsed frames, and Start retried that bout
  without returning to character selection. Native total time consequently
  includes losses, as the original does. The 32401-frame threshold changes
  Dural's music. Full ending/replay/records behavior remains unimplemented.
- Arcade defaults to the measured original 30-second timer. The optional CLI
  round-time setting survives a round reset. A live native macOS test used
  five-second rounds to exercise timeout loss, Continue, and retry: it restarted
  Akira/Aoi on NOH at CPU rank 3 with restored health and cleared round scores.
  Captures: `target/vf4-run/retry-check-5.png` and `retry-check-6.png`.
  This validates the branch, not CPU or fight audiovisual parity.
- Converter texture-layout scoring now checks both axes and RGBA, fixing the
  selector's striped border masks. A disc-backed pixel test protects this case.
- The converter decodes SEL_SKY.VQM into 60 256x128 frames. Each frame contains
  a 256-entry RGB555 2x2-block codebook and 8192 indices. Frame 39 matched the
  entire live PS2 decoded buffer byte for byte; its independent fingerprint is
  in the converter's `tests/evo_ps2_selector_sky.json`. Malformed/truncated frames
  are rejected. The regenerated local pack includes the 30-fps loop and the
  typed CPU rank table. The native selector's sky and borders were inspected.
- Further selector corrections add profile labels, fix the per-character
  profile mapping, use original character nameplates, dim unselected portraits,
  tint the cursor, and add the measured timer coordinates. These drawing changes were
  inspected with Akira and Goh. The native 99-second countdown expired and
  automatically launched the highlighted Goh into course 0 against Aoi/NOH.
  The portrait offsets still differed; a subsequent converter change exports
  the original signed per-character/per-costume offsets for the next build.
- Live navigation confirmed Goh cannot move vertically into the locked cell.
  Eleven observed transitions are recorded in
  `crates/kumite_vf4/tests/evo_ps2_selector_navigation.json`.

Remaining completion blockers still include Quest, command/trial training,
settings and pause, persistent original-mode records, costumes/accessories,
correct replay/ending transitions, full CPU and combat parity, and substantial
stage/fighter lighting, effects and animation work. These checks are development
regressions and do not constitute the finished demo.

Validation: all 22 VF4 unit tests and 21 real-asset integration tests passed
against the sky/border/rank pack (43 total). Latest converter portrait-table
checks, rebuilt pack and window comparison are still in progress.

Arcade pause and selector follow-up (2026-12-06):

- The converter now exports signed per-character portrait/figure offsets and
  profile/name frame mappings from the Evolution ELF. Native selection consumes
  those fields. Akira and Goh positions were checked against live render requests;
  the rebuilt Akira selector was reviewed on macOS.
- Live selector navigation confirms Goh cannot move vertically into the locked
  upper-left cell; horizontal wrapping is preserved. The native navigation
  fixture records those transitions. The 100-second native Arcade selector
  countdown was allowed to expire and started the selected fighter's match.
- A native five-second-round loss ran through Continue and Game Over back to the
  main menu without input. Game Over now uses the original 420-frame wait and
  requests the original jingle/announcer IDs. These sound requests have not yet
  been independently verified by listening. Original save prompts remain absent.
- Arcade pause now freezes simulation, clears held keys, and rebases the clock
  when resuming. Start or Back resumes from either dialog; confirming NO returns
  to the first pause window; YES returns to the main menu. This was checked in
  the running original and native game. Two native paused captures three seconds
  apart were pixel-identical; resumed play advanced normally.
- The live pause test exposed texture IDs being reused across separate egui
  contexts. Front-end textures now reload when the context changes. The corrected
  pause border and the return to the main menu were visually rechecked.
- Native release build and strict app/VF4 Clippy checks pass after that fix.
  The 23 VF4 unit tests passed before extending the pause model for VS.
  Pause window transitions, exact translucency and audio behavior still need
  parity work; Free Training's full pause settings are not implemented.

No completion claim: Quest, most Training modes/settings, saves, full combat/CPU,
match presentation, VS results, replay/options and graphical parity remain open.

VS pause/results and Island surface (2026-12-06):

- VS pause offers character reselection and main-menu return; confirmation
  defaults to NO. Live original checks established clamped navigation and NO
  returning to the first row. Native reselection preserves the two fighters.
- VS results now wait for input, maintain session win counts and percentages,
  and offer rematch, character selection and main menu. Percentage rounding
  follows pauMakeVsEndMenu (0x232400), including 1/7 -> 12%/88%. The native
  macOS rematch restored health/time, increased 0-1 to 0-2 after the next
  match, and both exit paths were visually checked. Result presentation still
  lacks the original replay/winner camera and save interactions.
- 26 VF4 unit tests, strict app/VF4 Clippy, and the release build passed for
  these mode changes. Native controls used the local key helper and window
  capture; reference testing used the isolated PCSX2 data directory.
- The converter incorrectly supplied a translucent water-colored collision
  floor for Evolution UMI. A new Rust sand module reconstructs its initial
  76x76 grid from ELF data, sparse depressions, staggered repeating UVs and
  lighting; it resolves efumi_tex08 by name in EVOEF_UMI.TEX. Earlier VF4's
  water stage keeps its separate path. The geometry regression checks 38
  original live samples outside footprints and their normal neighborhoods,
  at 0.00005 world/UV tolerance and one color byte; it and converter Clippy
  pass. Full pack regeneration and native visual review are in progress.

Full-mode and graphics completion remains open. In particular, VS simultaneous
selection/stage selection, Quest, Training settings/lessons, persistence, CPU,
combat coverage, stage effects, cloth/face animation and match presentation
are not complete. Sand deformation and particles are not implemented yet.

The initial-sand pack finished successfully (fingerprint `adcb910bd39c1b5a`,
16 fighters / 44 stages). Its native UMI fight was visually checked in
`sand-native-active.png`; textured sand replaces the translucent fallback.
Native pause clamping was also checked with repeated Up inputs. The full
scene still differs materially from the original, so this is not a final demo.

### VS personal panels and records (continuing work)

Pack fingerprint `391681456a4a4dca` includes the converter's typed VS
portrait/figure offsets and appearance XOR table. Both native cursors
were operated independently and their chosen Goh/Brad matchup launched.
All attack/guard buttons now confirm; a ready player's full-body figure
is hidden. The incorrect single-player profile backdrop is omitted in VS.

The personal panels now use the original DSX artwork, original ASCII
counter atlas and UF_MESSAGE rank glyphs. Local per-side/per-character
records are stored in the existing atomic, backed-up VF4 save, separately
from the resettable VS session score. Completed matches update these
records once. Rank progression, selectable profiles, selector animations
and stage/costume selection remain incomplete. The default-name renderer
currently uses UF_MESSAGE glyphs; exact string-texture font parity remains
to be verified. No full-mode or graphical-parity completion is claimed.

The native VS personal-data flow was then exercised live: a completed CPU
match saved Goh's loss and Brad's win; character reselection displayed both;
Lei had independent 0/0 records; relaunching the process retained Goh/Brad's
records. Guard confirmed both players. The selector's two local menus now
cycle profiles, remember per-character choices, exchange profiles in mirror
matches, and return directly to the main menu. A three-second screenshot
comparison showed an unchanged timer while the menu was open.

A converter omission was fixed at MRG member classification: raw PTI images
inside WINTEX.MRG had been exported as BIN and were absent from the pack.
All four are now decoded/exported; the native menu uses its original green
player icon. Regenerated pack fingerprint: `ad90c0401b13fb9a` (16 fighters,
44 stages). Five converter UI tests, strict converter Clippy, 28 VF4 unit
tests and the 21 real-asset combat regression tests passed. The combat suite
ran before the WINTEX-only pack update. Host memory readings during this
iteration stayed approximately 37–45%; guarded conversion/builds completed.

These are incremental checks, not full mode or graphical parity acceptance.

### Local converter integration

The public Cargo dependency remains at `76acb2f`; these converter changes
are local and unpublished. For validation, Cargo's `paths` override points
to `../32_openkumite_work/vf4_complete_conv` via the ignored file
`target/vf4-run/local-converter.toml`. `cargo tree` confirms that openkumite,
kumite_packs and kumite_vf4 all resolve that checkout. This does not change
the published dependency pin or replace Cargo.lock's source entry.
Use `cargo --config target/vf4-run/local-converter.toml ...` for these local
builds/tests. A coordinated converter release and engine dependency update
remain required before delivery; a plain build still uses the public version.

### Main-menu visual work

Replaced the single oversized static ring with six independently rotating,
masked rings, using Console_MainSel_DispRing/DispRingOne at 0x25b140/0x25b7c0.
The two static masks are cached; frames only transform textured quads.
Also restored the electric cursor link, moving spark, white outline pulse
and blue glow from DispCursorWindowSub (0x25ae00). Live object inspection
distinguished table entry 78 (ring3 outline) from 98 (blue-tinted hikari).
Menu transition animations and exact phase alignment remain unfinished.
Removed a per-frame clone of the entire selector JSON from personal-panel
rendering; only the few selected sprites are copied for drawing.

### Free Training settings and jump corrections

The converter now exports typed Free Training windows, choices and each
character's state list; these local LibWindow definitions were missing from
the former symbol-prefix export. The regenerated format-6 pack fingerprint
is `33a5264af8293e83`. Six converter UI tests and strict converter Clippy pass.
See the converter's `docs/evolution_free_training.md` for source addresses.

The engine has native CPU-state/reaction settings, speed selection, ring
selection and exit navigation, rendered using converted text and window
art. Unfinished branches remain disabled. CPU counter-hit practice issues
an actual attack; evade and jump settings consume the converted controller
sequences. Jump setup previously requested the attack immediately and never
created a flight velocity. It now defers attack selection until button
release before takeoff, anchors the jump to the posed hips, and uses the
converted character flight duration. The input view now recognizes normal
jumps as airborne. Air damage truncates the original 0.8 multiplier: a
12-point jab deals 9 against the jumping dummy. Straight attacks now respect
successful evade motions; directional half-circular rules remain incomplete.

Eight basic dummy behavior cases match live PS2 jab results. A separate
53-frame Brad small-jump fixture matches animation timing, airborne status
and anchor height within 2 mm, including ascent pauses and landing. This
does not validate all directional/attack jumps or other characters. The
earlier 23 combat regressions and 30 unit tests passed before the final
jump synchronization refinement; subsequent verification is recorded below.

Full Training (recording, advanced states/actions, display options and
tutorial challenges), Quest, remaining Arcade/VS presentation, Options,
Replay and graphical parity are still unfinished. No final demo acceptance
or full-game completion is claimed.

The final jump refinement passed all 30 unit tests and all 24 real-asset
combat tests. Strict engine/app Clippy also passed. Live macOS checks
verified the CPU Jump setting, Ring 2 with settings retained, the speed
menu, and a paused scene whose two screenshots were pixel-identical.
Artifacts are in `target/vf4-run/training-v2-*`. A restart overlapped the
old process releasing its save lock, so that particular window deliberately
disabled saves; these checks exercised Training, not persistent records.
RAM briefly read 86.2% during process turnover and returned to 34.4%; the
95% cap was not reached.

### Training position controls

The converter additionally exports the two original edge positions at
0x4badc0. Native Center, Player/CPU edge, Save, Move and Delete commands
restart fighters in stance, clear active attacks and input state, and
preserve facing/camera when restoring a saved location. Saving is disabled
during combat motions/flight. Ring changes discard the prior saved position.
TRA1 edge coordinates were read after selecting both original menu actions:
(-3.6,-1.8) and (1.8,3.6), with facing +90/-90 degrees. Other ring offsets
come from frtrPositionSetting and still need live reference checks.

Pack fingerprint after this addition: `906803516dc3bb14`. Six converter UI
tests and six targeted Training fight tests pass, including saving/restoring
a camera and verifying that a canceled attack cannot hit after restoration.

Live testing caught a coordinate convention error in the first position
implementation: native model yaw is the negative of the original s16
heading. The fix is covered by an assertion against ordinary starting
stances, and the rebuilt window shows both fighters facing each other.
Ring 2's (-4.6,-2.8) edge offset was also checked live and added to the
fixture. Native save/center/restore/delete navigation was exercised; the
settings renderer now hides fighters/shadows as the original does. The
final build and strict engine/app Clippy pass. An older running build showed
unexpected memory growth; paused/active measurements of the latest build
are in progress before concluding that memory behavior is stable.

The subsequent 139-second paused/active/paused run stabilized near 470 MiB
RSS (macOS physical footprint about 283 MiB), with host RAM 33.5–33.9%.
See `training-memory-watch.log` and `training-memory-phase-*.log` for the
measurements. This did not reproduce the older process's approximately
11 GiB RSS; the cause remains unresolved, and the RAM guard stays enabled.
Heap inspection temporarily paused the process and caused audio underrun
messages during profiling, so that run is not audio continuity validation.
The final native save/center/restore recheck retained the edge placement and
correct facing (`training-position-final-restored.png`); the settings-screen
capture confirms hidden fighters and shadows (`training-position-hidden-native.png`).

### Hidden-window memory and Training counterattacks (2026-12-06)

A longer native run exposed 20.9 GiB of Metal graphics allocations (22.6 GiB
physical footprint). `Renderer::render_with` previously returned on an
occluded surface after queuing writes, without submitting them. Pose uploads
from the caller accumulated too. The renderer now acquires the surface first
and submits pending uploads even when acquisition fails, allowing staging
allocations to retire. The native VF4 front end sleeps on an occluded window
and resumes its simulation clock without replaying hidden time or held input.

A four-minute native test hid/restored the window twice. Graphics virtual
allocation stayed at 41.1 MiB (407 regions); physical footprint was 301 MiB
before hiding and 269 MiB at the final hidden sample, with a 347 MiB peak.
RSS settled around 466 MiB, hidden CPU use was 0%, and host RAM remained
below 40%. Evidence: `training-hidden-watch.log`,
`training-hidden-memory-{1,23,25,47}.log`. This verifies the observed
hidden-window leak, not every long-session memory behavior. The 93% RAM
stop guard remains enabled under the user's 95% limit.

Free Training now has the Counterattack-after-guarding branch. Choices use
converted per-character pad sequences, including random normal attacks,
P/2P, throws and the two designated mid attacks. Runtime uses its own
native deterministic random generator. Commands enter through ordinary
fighter controls and input buffering; they do not force attack animations.
Brad's four fixed choices match captured PS2 motion IDs and the first attack
frame after the guard lock. All sixteen characters' command tables load.
The broader original behavior still needs testing across characters, low
throws, attack strings and stance-specific exceptions. Vanessa's offensive
stance overrides and the crouching guard-cancel prelude remain open.

That comparison also exposed an extra native idle frame after hit/guard
stun expired. Buffered recognition now runs on the same frame that control
releases the zero lock. The fixture `evo_ps2_training_counter.json` records
all seven original choices and the lock timer. The reference guard animation
anticipates actual impact by two frames; that animation behavior remains
separate from this lock-timing correction.

The converter now exports original command-icon rectangles. Training text
renders CMD tags as P/K/G/direction sprites and respects explicit BR breaks.
This fixes missing P and down-P labels in the counter menu/help.

Validation for this update: release build passed; 31 VF4 unit tests and all
26 real-asset fight tests passed, including the roster lock/advantage suite
(112.23 s). All 6 converter UI tests passed. Strict Clippy passed for the
converter, VF4 simulation, renderer and application. Pack regeneration
completed with fingerprint `d3d2c76a2bd1d2b0`.

Native macOS keyboard testing opened the counter menu, verified P/down-P
icons and help, selected P, returned to CPU settings, resumed, walked into
range and triggered Brad's counter after guarding Akira. Screenshots
`training-counter-native-{menu,punch-help,selected,response-0,response-1}.png`
were visually inspected. The eight-second window recording is
`training-counter-native-test.mov`; this is test evidence, not the final
requested demo. Native RSS was about 442 MiB and host RAM 55.8% at the end.
No runtime errors appeared in `training-counter-native.log`.

Standalone game selection fix, 2026-12-06:

The Game data screen always offers MAIN GAME, including with no converted
packs. It opens a direct selector instead of cycling through games and
launching an intermediate game. Selecting an unconverted VF4 opens its own
disc page; selecting a converted VF4 launches its native front end. VF4
readiness checks its own manifest and assets directory, with no Tekken 3,
TTT or extras requirement. The desktop event loop now hands its window and
renderer between Game data and VF4, and VF4's title/main menu offer the
Game data button. Runtime errors still propagate to the launcher.

Validation: 9 active Game data tests and 9 active pack tests passed (3
existing integration tests ignored); strict application Clippy with all
targets and the macOS release build passed. Live macOS testing used a fresh
save profile and `vf4_menu_data`, containing only `packs/vf4`, no root
Tekken 3 manifest and no TTT pack. The selector launched VF4, both its title
and main menu returned to Game data, PLAY relaunched it, and restarting the
process retained VF4 and opened its title directly. A separate empty data
folder/profile confirmed VF4 can be selected before conversion and opens
its own CHOOSE DISC IMAGE page. No new conversion was needed for this UI
fix; the existing format-6 VF4 pack was used.

Evidence in `target/vf4-run/`: `standalone-selector.png`,
`standalone-selected-title.png`, `standalone-return.png`,
`standalone-main-menu.png`, `standalone-menu-return.png`,
`standalone-empty-vf4.png`, `standalone-restart-{title,menu}.png` and the
`standalone-*.log` test/build/runtime logs. Runtime logs showed no errors;
host RAM was 64.2% at the final check. The release app was left open at
VF4's main menu. This completes the standalone selection fix, not the full
VF4 port or graphical parity work described above.

## Main-menu animation and audio repair (2026-12-06)

The main menu now has a native 60 Hz presentation clock, square-root cursor
approach with the retail overshoot, collapse/move/expand submenu phases,
row entrance/exit motion, title stretch/fade, six rotating masked rings,
and the travelling rotating HIKARI spark. Cursor navigation stops at the
first and last rows. Main-menu launches and return-to-title defer dispatch
until the outgoing animation, rather than replacing the screen immediately.
Title-to-menu now includes the 30-frame mask fade and its own cue. Descriptions
wait for the cursor to settle. This is Rust presentation code; no guest code
executes in OpenKumite.

The reported black rectangle came from treating HIKARI's opaque dark atlas
background as alpha-over. The converter now declares that image additive;
the engine preserves its RGB with zero destination-occluding alpha. The spark
also retains its over-one brightness pulse through two additive passes.
The omitted GB atlas backdrop is restored, and the rings use the original
white alpha composition over that gradient. Electric link/spark sprites use
additive drawing. Ring masks are cached per egui context, not uploaded every
frame.

The converter exports direct MainSel cues that were absent from snd_name_tbl:
move 0x802, confirm 0x903, submenu/back 0x900, entrance 0x904, list restore 0x807,
and title-to-menu mask 0x806. Restore is not treated as an unconditional exit
sound. Character selector movement and confirmation now use system-bank sound
ids 926/925 (set 0, sequences 0/1). MainSel BGM is PS2_TOP, stream 41. Existing
format-6 packs have fallbacks; the local pack was regenerated from the user's
disc with the active converter and has fingerprint `2531a172b51dde81`.

Validation: eight menu/navigation/clock tests, seven disc-backed converter UI
tests, the real-texture Metal GPU blending regression, strict engine and
converter Clippy, and a macOS release build passed. The GPU regression checks
that HIKARI never darkens a gray background, including its opaque atlas corners.
Interactive testing exercised title entry, main navigation, Training entry,
FREE selector movement/confirmation, returning to Training and main, title exit
and re-entry. `target/vf4-run/menu-fixed-demo.mp4` includes captured system audio;
`menu-fixed-demo-inputs.json` records the inputs. The contact sheet and native
screenshot are `menu-fixed-contact.png` and `menu-fixed-native.png`.

This repair does not establish full original-game or graphical parity. Quest,
Command/Trial/Guide and several settings/replay flows remain incomplete as
recorded above. MainSel entrance/exit timing, mask details, text layout, selector
transitions/voices and combat SFX/VFX still need broader retail comparison.

### 2026-12-06: gameplay-demo facing and end-of-round cameras

The ordinary motion-transition path now consumes the old MOTHEAD exit turn
(flag `0x100`, default half-turn, setup 6/7/15 overrides, old mirror sign),
following `set_motion_main` at `0x200370`. Previously only throw escapes did
this, so Lau could recover from Akira's leg sweep still facing away and
continue walking/guarding backwards. Explicit paired throw/escape placement
still overrides the previous motion's turn. The existing 27 fight regressions
passed with this correction, including roster escapes, throw damage and frame
advantage; a new regression checks the exit heading in both stances.

The converter now exports `gameplay/cameras.json`: 288 authored camera tracks
from `pose_sicam_tbl`, eight half-float Hermite channels per track (eye, target,
roll and FOV), and all 17 characters' winner-pose mappings. Camera tangents use
seconds, unlike MOTDAT's frame/30 convention. The engine samples these curves
in the same model anchor frame used by the skeleton, including mirrored poses.
Recorded camera work samples for track 4 match within 0.00001 m in the checked-in
regression. A later audit found the reference motion-request prefix was wrong:
this establishes curve sampling, not verified playback of the requested winner
motion. A fresh matched winner-pose capture remains required.
All exported winner mappings are sampled for finite, nondegenerate
views and mirrored coordinates. Older packs without this file retain their
legacy camera; reconvert to get the authored shots.

Victory selection uses the original table's default three poses. The pose now
finishes before the next-round transition instead of being cut off at 180 pose
frames. The close-up hides the defeated fighter and fight HUD. A fresh round
reinitializes camera history, FOV and roll. The finishing shot holds its eye and
tracks the subject with the original stay-camera's 0.8 m dead zone / 0.02 easing,
preventing an orbit when the bodies cross after the decision.

Remaining limitations: this is not the original KO replay system; replay cuts,
slow-motion timing, stage-specific alternate winner cameras, winner selection
by held buttons, facial animation, cinematic masks and winner overlays still need parity work.
The stable finish shot is a native interim behavior, not a claim of complete
original finish/replay parity. Full game and graphics parity remain open.

The full disc pack was regenerated successfully with the new camera export
(fingerprint `fce5d9b63af476bd`). Strict Clippy passed for the app/engine and
converter. The deterministic Akira–Lau CPU-rank-3 check reached two KOs; the
finishing camera eye had zero drift across the 296 sampled pre-celebration
frames. Native macOS window captures are the final visual verification.

The second native match exposed opaque NYC foreground fences. NYC group 0
now uses the fence pass after the fighters, sorted by camera depth, with
per-vertex opacity `As * (1 - 1 / (1 + 0.1 * distance_to_eye_squared))`.
This follows `disp_stage_fence` (0x291150), `set_alpha_light_info` (0x28dbb0),
and `el_set_light_info` type 5 (0x28da38). The point at 0x4b89a0 is the live
camera eye, not its executable's initial value. An isolated PCSX2 capture
confirmed VU1 global alpha -1, material ambient alpha -0.5, point ambient
alpha 1 and attenuation (1, 0, 0.1). The converter already retains the object
display group, so this repair consumes that metadata without changing the
mesh or collision. NYC group 2 is now restricted to Free Training, as in
`disp_stage` 0x2917b0. Other stages' fence-pass selection is still pending.

The asset-independent Metal regression `vf4_fence` checks near/far opacity,
compositing over the fighter, depth rejection behind it, and unchanged opaque
materials. It passed on the host. Reference values and disassembly are in
`target/vf4-run/fence-light-reference.json` and `fence-vu1.txt`.

Final native verification: Akira–Lau on ARE and Sarah–Goh on NYC, CPU rank 3,
30-second rounds, driven through macOS keyboard events. Both matches reached
2–0, played the winner's pose and returned to the normal camera for a new
match. The NYC recording shows the foreground fence fading during the finish
and the authored Sarah close-up. The final engine run passed 35 unit tests,
2 camera tests and 27 fight tests; the fence GPU test, app/renderer strict
Clippy and release build also passed. RAM remained below the requested 95%
limit, with the guard configured to stop its jobs at 93%.

Demo: `target/vf4-run/vf4-two-fights-demo.mp4` (Akira–Lau first, then
Sarah–Goh). It contains native window recordings and system audio, trimmed
at match boundaries and cropped to the game viewport; no simulation state
was injected for either recording. Raw captures and input helper scripts
remain in the same directory for diagnosis. This demonstrates these repairs,
not completion of the remaining original-game parity work above.

### 2026-12-06: faces, ring-out and stage lighting follow-up

The converter exports the 33-node talking-face rig, its compact 31-joint skin,
per-costume deformation corrections and motion bindings. The engine plays
expression, blink and authored eye-rotation events. Expression meshes are
selected one at a time, including Akira's suffixed variants and eyelashes.
The Goh/Akira deformation regression matches captured PS2 matrices within
0.0001. The full VF4 suite passed 37 unit, 2 camera, 1 face, 27 fight and
2 ring-out tests. Opponent/camera gaze flags and broader live close-up comparison
remain open; this is not complete facial parity.

Ring boundaries now use enabled finite vertical polygons from the disc's
collision files. An entire walled stage no longer disables ring-out. Open
edges, New York/Castle corner openings, intact walls and broken Rome panels
have regression coverage. Wall hits select the named standing/down reactions,
clear incoming slide/launch, and play the first fence-break rebound inside.
The rebound's ring-out suppression clears on the next motion. Ring-out plays
the authored motion and timeline-38 `pp_fall` shift (also fixed in the
converter), awards the round with positive HP, shows HUD entry 34 and plays
SE_SYSTEM sequence 17. The winner's walking loop stops after the decision.
Body push/leash no longer drag a ring-out fighter back inside.

The fence regression now uses normal input `6P+K,P`, waits for recovery, walks
the victim through the opening, and checks that the next round restores it.
Native Metal renders and a desktop recording verified the New York corner
ring-out and the next round. Diagnostic starting positions were supplied;
subsequent movement was simulated normally. Evidence:
`target/vf4-run/ring-open-fixed.png`, `ring-corner-fixed.png`,
`ring-desktop.mov`, and `ring-desktop-3.png`.

Converter format 9 adds `gameplay/fences.json`: the original 24 panel/post
placements for Rome and Great Wall, EVOEF2 display groups and broken rail
remnants. The renderer now draws those effect models and changes visibility
from the simulation's broken panels, including shared posts. The meshes were
previously absent: they are not part of the static stage groups. Flying debris
and the authored fence-break motion remain unimplemented.

Lighting is based on VF4's own paths. Static stages now consume STAGE_LIGHT
and their normals; fighters retain ROB_LIGHT. All three infinite-light slots
are retained. Vertex-coloured scenery uses the original normal-light formula
`min(ambient + sum(diffuse / 2 * NdotL), 1) * vertex_rgb`, without material
ambient. Material-lit geometry keeps its separate scale. A live original
Castle color matrix at 0x924220 contained light columns (.7,.7,.7) and
(.3,.45,.6), ambient (0,.05,.05); the regression checks those factors.
The converter preserves RGB above 128 through valid glTF COLOR_0 plus a
`color_scale` extra, and preserves scenery material diffuse/ambient when the
mesh has no vertex colours. Asset and converter regressions cover these cases.

This is an initial lighting repair. Material specular, New York's separate
per-character search-light code, dynamic lights/shadows, mirrors/reflections,
Castle snow and other stage effect passes still need implementation and matched
reference checks. The Castle comparison is not pixel-aligned. Low-fence vault
reactions, region-specific outer-floor selection, downed ring-out variants,
KO replay and full finish-camera parity also remain open. Do not describe
these changes or the earlier two-fight recording as full gameplay/graphics parity.


The regenerated format-9 pack has fingerprint `772868ad9912ae1b`.
The final release was exercised in a live macOS Metal window with scripted
normal pad inputs: Rome, Goh vs Sarah, `6P+K,P`, recovery, then walking through
the broken panel. The recording shows the two hits, first rebound inside,
Ring Out with positive HP, round award, and Round 2. Only initial positions
were supplied through the diagnostic CLI. Live `--p1` now actually plays its
script before returning to keyboard input; previously only `--p2` worked.
The foreground fence uses the camera alpha pass. Evidence:
`target/vf4-run/vf4-fence-ringout-demo.mp4` (20 seconds, system audio),
`fence-live-final-1.png` through `-4.png`. This is a focused regression demo,
not the promised complete-game demo.

Great Wall's corresponding headless two-hit test also breaks its panel
(`fence-yam-pack9.png` / `.log`). Castle's new material export was visually
reviewed (`light-cas-pack9.png`), as were authored Akira/Sarah facial close-ups
(`face-akira-pack9.png`, `face-sarah-pack9.png`). These close-ups show expression
meshes correctly placed; they do not establish full gaze or animation parity.
The final Metal three-light and fence-alpha regressions, strict Clippy for
app/assets/render/VF4 and converter, and release build passed. Host RAM during
this final desktop review/encoding was about 54–57%.


## Browser and Android integration (2026-12-06)

The same Rust VF4 frontend now runs on WebAssembly and Android. Browser packs
use independent `vf4.pack`/`vf4.idx` storage, and VF4 can be the main game with
no Tekken pack installed. The converter accepts the browser worker's disc
stream and includes its manifest in the runtime asset root. Folder imports
also accept older format-9 packs that only have a root manifest. The browser
adapter checkpoints the completed pack before reopening it: the first full
ISO conversion exposed that reopening without the index discarded its output.
VF4 also bypasses Tekken extras installation.

Browser rendering initializes asynchronously and resizes only when the page
changes size. Resizing every event-loop iteration cleared the canvas and was
caught by the first live Chrome test. Browser keyboard, gamepads and the touch
pad feed the VF4 controls; touch labels are G/P/K with combination buttons.
Android has its own touch overlay and forwards lifecycle events to VF4,
releasing inputs, detaching the surface and pausing audio on suspension.

Local runtime evidence (generated assets and captures are not committed):

- Chrome/WebGPU: title, animated main menu, Arcade selection, Akira vs Aoi
  combat and pause. A fresh browser profile imported the entire 2.56 GB pack;
  its state reported VF4 playable with every Tekken pack absent. Reopening the
  same origin/profile loaded the stored pack. WebAudio was running and its
  clock advanced during combat; a WebAudio analyser measured nonzero output.
  Touch-only navigation, attacks and pause were exercised, along with returning
  to Game Data. Screenshots: `target/vf4-run/browser-vf4-storage/`.
- Installed Android API 35 arm64 emulator (`openkumite_test`): updated the APK
  without clearing its existing games/saves, selected VF4 independently,
  exercised Arcade and Free Training, touch movement/attacks, pause, and
  Home/background/resume. Free Training registered 25 damage after touch
  attacks. Evidence: `android-training-attacks.png` and silent screen recording
  `vf4-android-training.mp4` under `target/vf4-run/`.
- Host memory remained below the user's 95% limit; builds use two jobs and a
  monitor that terminates its own verification process group at 93%.

These checks establish functional browser/emulator gameplay, not complete
original-game parity or physical Android device coverage. The emulator's
surface-format fallback produces a brighter image than the tested Metal and
WebGPU paths; gamma/lighting parity across those devices remains to be resolved.
Quest, the other incomplete modes and the presentation gaps listed above
remain open. Windows/Linux runtime and physical gamepad testing are not part
of this validation.
