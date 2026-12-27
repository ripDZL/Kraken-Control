# TODO

## P0 — hardware checks (user)
- [x] `cargo build --release` on Windows (needed `%USERPROFILE%\.cargo\bin` on PATH).
- [x] Remap save works on hardware without scrambling layout (user, 2026-11-07).
- [x] v0.2 LW/RDT/RT Match/Full replace/slots: user "everything seemed to be good" (log 2026-11-07, no errors; RDT bytes not packet-logged).
- [ ] Save one AP change -> "verified by read-back" (not explicitly confirmed).
- [ ] After slot switch, do remaps differ per slot? (decides per-slot keymap store)
- [x] v0.3 rename: title, icon, settings migrated (user, 2026-11-07). Task Manager name/version not yet confirmed.
- [ ] v0.3 tray: agent starts from UI, tray menu works, slot switch by app (rule + default), autostart survives reboot, UI open while agent runs (no "keyboard busy" errors).

- [x] v0.4 gen-2: connect, read, labels, key travel saves verified, settings save, polling-rate change + reconnect (user log 2026-11-08).
- [x] v0.5 gen-2: remap (Main + FN1) verified, lighting + Custom per-key colours verified (user, 2026-11-08).
- [x] v0.6 gen-2: knob press remap (slot 92 Play/Pause -> consumer 0x192 -> back), both verified by read-back; existing SOCD pairs (A/D, W/S) listed OK (user log 2026-11-08 08:17Z).
- [x] v0.6 gen-2 (log 09:41–09:46Z): knob left/right remap + revert; SOCD T/G add (MT entries 4/5, keymap 148 k slotB) + remove, existing A/D, W/S kept; W/S priority write S=1, W=2 (A1). All verified by read-back.
- [x] v0.6 gen-2: SOCD priority + Mod Tap (slot 12: tap I / hold Z, 200 ms; 146 4 20) add/remove work on keyboard (user, log 09:55Z).
- [ ] v0.6 gen-2: Toggle add/remove (no 145 / A7 write yet).
- [x] v0.7 built + ran on Windows (2026-11-08); drag painting + live colour writes work (log 10:07–10:09Z).
- [x] v0.7.1 (user OK 2026-11-08): painting writes mid-stroke (one in flight, next follows), clicks immediate, held slider/picker after 150 ms pause or release. Fill/Undo moved before Brush picker (picker popup may have covered them).
- [x] Fill bug (not reproduced in v0.7.1, user OK): v0.7 log showed Fill P (82 keys) written + verified twice, but a later Fill attempt produced no write (10:08:18–10:08:28; user then pressed Read and painted by hand). Cause unknown; v0.7.1 logs `gen2 ui: fill all keys` per click — check next log.

- [x] v0.8.2 portable package: built on Windows, tester ran the zip on another PC (2026-11-08); release zips now built by CI. Not yet confirmed: writes only to `data\`.

- [ ] `dev` 2026-12-06: live key depth on at first start without touching the switch (both boards); turning it off survives a restart. Gen-2 part confirmed in the user's log 2026-12-24: on when Performance opens, off when leaving, no leftover debug bit.

- [x] UI overhaul phase 1 (v0.10–v0.11). Remaining items: see "UI overhaul" below.

## P1
- [x] Diagnostics log (%APPDATA%\KrakenControl\log.txt, packet hex toggle).
- [x] LW / RDT pairs (FC 0A clear, FC 01 / FC 03 write, FC 05 / FC 07 pull).
- [x] RT Match + auto modes (B5 byte 11, FD 0C) and LW full replace (FC 0B).
- [x] Onboard slots fw>=81 (A2 count, FB 05 switch, identity byte 20). AB delete intentionally not used.
- [x] Tray agent (`--agent`), start with Windows (HKCU Run), per-app slot switching, single UI instance, generated icon (v0.3, untested on hardware).

- [x] Gen-2 remap (cmd 09, 4 layers, safe picker), per-key RGB (cmd 0A/0B), lighting effect grid (v0.5, untested).
- [x] Gen-2 knob remap + advanced keys SOCD/MT/TGL create/remove, RS/OKS/DKS list/remove (v0.6, untested).
- [x] Gen-2 DKS / RS / OKS editors (2026-11-11, cloud-tested in demo; hardware untested).
- [x] Gen-2 light direction + live view (2026-11-11, demo-tested).
- [ ] Hardware (A75 Ultra 2025): Lighting > Wave / Up and down waves / Fountain / Spin: Direction buttons do what they say (Fountain Outward / Inward is read from icon names); Live view card follows the keyboard, typing and saving still feel instant while it runs; log has no `live colours not readable`.
- [x] Import of the official driver's profile export (2026-11-11, unit-tested against the format read from the bundle).
- [x] Import dialog refused official files ("These are for the official driver export…", user 2026-11-12): the dialog compared the file's board name with the connected one before `import_backup` ran. Fixed: official files are offered to any connected gen-2 board; dialog says where the file is from. Verified in demo with `--import=<file>` (dialog -> Import -> unsaved changes).
- [x] User 2026-11-12: official-profile import and Kraken export / import "now works correctly" on the 2025 board (c5b4e16).
- [ ] Memory creeps up from ~8 MB over time on Windows (user 2026-11-12, parked at their request). Not reproduced in Linux demo (flat with live view + pointer activity); HID code read, no leak found. User's log 2026-12-24 (cebb0ba, 10 s after start): private 66.3 MB, working set 25.3 MB, Kraken heap 2.2 MB, 0.9 ms/frame. So ~64 MB private is outside Kraken's allocator and a 4K frame buffer is ruled out by the frame time. Since then the log has a `memory blocks:` line (block sizes, stacks, DLLs not from Windows) 10 s after start and every 30 min: compared 2026-12-24: user's PC private 64-66 MB with one 51.2 MB block, 57 modules, `rtsshooks64.dll` (RivaTuner Statistics Server) the only DLL not from Windows; clean Windows in CI (18947f3, same window) 10.6 MB, largest block 3.4 MB (the window's picture), 48 modules; Kraken heap 2.2 MB on both. So the extra memory comes from something on that PC, most likely RTSS. To prove: exit RTSS (or give kraken-control.exe detection level None in it), restart Kraken, read the line again.
- [ ] Fixture still wanted: a real official export JSON; earlier wording: export a profile in the official 2025 driver, Import from file in Kraken (2025 board connected) -> pages show the same travel / keymap / advanced keys; send the JSON if anything is refused or differs (worth adding as a test fixture).
- [x] Live view works on hardware (user, 2026-11-12) but looked slow at the official 300 ms -> now 60 ms + fade between reads. Check: smooth enough? Log line `live colours read in N ms` (if N is well above 60 the read itself is the limit); typing / saving still instant, keyboard still responsive in games while the Lighting page is open.
- [x] Gen-2 live key depth works on hardware (user, 2026-11-13: "looks good").
- [x] Gen-2 advanced keys + macro keys on FN layers (2026-11-13, local branch `dev`): layer selector on Advanced (locked while an editor is open), list over all layers with layer column, create / remove on that layer, SOCD priority kept while the key is in a SOCD pair on another layer. Demo-tested (FN1 Toggle on J).
- [x] User 2026-11-13 on hardware (dev f62ce98): FN-layer advanced keys + macro names "everything looks good". Was: advanced key on FN1 works only with FN held; Main keys unaffected; Remove restores the FN1 factory key; macro on FN1 key plays.
- [x] v0.8 (user OK 2026-11-08; `dd-proto::pattern` tested standalone 6/6 + clippy): Custom lighting Highlight groups (WASD/Arrows/F-keys/Numbers/Modifiers by factory HID code) + Pattern (direction; Gradient brush->2nd colour, Rainbow 5/6 wheel, Random) -> `set_key_colors` (one undo step, live write).
- [ ] v0.8.1 (compiled since v0.10; hardware check pending): Stripes, Checker (brush + 2nd colour), palettes Sunset/Ocean/Forest/Fire/Vapor/Ice (3-stop blend along direction).
- [x] Firmware effects using per-key colours (user request): not possible. Bundle checked 2026-12-23: `[12]` is only ever 0 / 1 (single colour / effect colours), the per-key table belongs to effect 0 (protocol-gen2).
- [ ] Gen-2 animated custom lighting: Animated host effects only if bundle has a RAM-only live RGB command (search `gen2-bundle` for music/screen-sync); repeated 0B writes may wear storage (unknown if 0B is flash). Bundle folder access was blocked this session.
- [x] Tray agent per-app switching for gen-2 profiles (cmd 0E) (2026-11-20, `dev`; compiles for Windows, hardware untested).
- [x] Hardware (2025 A75 Ultra): tray menu switches profiles and the open UI follows, no "keyboard busy" (user's log 2026-12-24 00:09, profiles 3, 4, 1).
- [ ] Hardware (2025 A75 Ultra, `dev`): a per-app rule switches when its app comes to the front (log `agent: <exe> -> profile N`; no `agent.json` on the user's PC yet).
- [x] Gen-2 shortcuts = official Combination Keys (2026-12-23, `dev`; demo-tested).
- [ ] Hardware (A75 Ultra 2025, `dev`): Keymap > a key > Shortcuts > Copy, Save -> "verified by read-back", key copies; own combination with Shift / Win; AltGr; a shortcut on a knob turn (official editor only binds keys, so unproven); shortcut as Mod Tap hold.
- [x] Saved on this PC for the 2025 boards (2026-12-23, `dev`; round trip unit-tested, UI demo-tested).
- [ ] Hardware (A75 Ultra 2025, `dev`): save a copy, switch to another profile, load it, Save to keyboard -> all tables "verified by read-back", keys / macros / lighting as in the first profile; copy still there after restart. Export / import with a 2025 board: status bar shows the result.
- [x] Profile names, both boards (2026-12-23, `dev`; demo-tested, tray part compiles for Windows).
- [x] Hardware: typing a profile name in the window, name survives profile switches 1 -> 2 -> 1 (user's log 2026-12-27, 7a45350).
- [x] Hidden-feature scan (2026-12-27, `dev`): protocol-gen2 "Hidden features". No unknown commands were sent, by design.
- [ ] Hardware (A75 Ultra 2025, `dev`): Keymap lists the FN shortcuts; "Remove shortcut" on FN2 + Esc + Save -> "verified by read-back" (each profile). On profile 2: FN1 / FN2 are not outlined, FN1 + key works after loading a copy from profile 1.
- [ ] Hardware: "Hold at the bottom" on + Save -> verified; any difference with Rapid Trigger and a 0.1 mm release? Functions RT on/off, Bottom mode, ~, Search, screenshots on a spare key: which ones work on fw 121? Then name them as confirmed or drop them.
- [x] Log at connect (user, c4ba8b4, 2026-12-27): built Apr 15 2026, GL8KH-PRO; collections 0001/000c, 0001/0000 (65/65, settings), 000c/0001, 0001/0006 (16, NKRO), 0001/0080, 0001/0002, 0001/0006 (9/2): nothing hidden, no gamepad / analog interface.
- [ ] Log after opening Lighting with an effect on: `lit slots outside the keys` (empty = no logo / side light).
- [ ] Hardware (A75 Ultra 2025, `dev`): Performance > Start check, press every key, Done -> log `key check: 82 of 82 keys checked; short: ...`. Use the numbers to see what a healthy key reads (limits in `keycheck.rs`: 0.4 mm short, 0.15 mm at rest, 3 s) and whether dead zones change the reading.
- [ ] Hardware: Switch type on one key -> Save verified, then back. Only with the right switch does the travel make sense, so don't leave it changed.
- [ ] Key check for the original boards: `FD 06` frames carry the whole table, so feed `KeyCheck` only values that changed (else "not back up" never triggers); live depth on them is unconfirmed too.
- [ ] Windows (`dev`): name a profile -> tray menu and tooltip show it (also with `&`), per-app rule lists it, name kept after restart; UI and tray agent from the same build (an older agent drops names when it saves its settings).
- [x] Other gen-2 boards (2026-12-08, `dev`): FB5C A75 Pro (2025), FB5E A75 Master (2025, K75M), FB50 X60 Future, FB42 X60 HE (K65) from the bundle's device table + layouts; demo `--g2board=pro|master|x60|x60he`. No hardware to test.
- [ ] Owner of an A75 Pro / A75 Master (2025) / X60: connect, every key in the right place (no "keys could not be matched" note), save travel, remap, lighting, knob on the A75 Pro (fw ≥ 108).
- [ ] Not done: X60 Future side / logo light (type 102, L15067); FB63 (type 103, unnamed) and FB7B (type 106, K75Air); wireless dongles (AFxx).

## P2
- [x] Knob remap (C1 03, 6 events) and live key depth (FD 03 + FD 06) — v0.13, cloud-tested (demo), UNTESTED on hardware.
- [ ] Lighting (AE 01, custom per-key). Tester (friend, A75 Master) asked for Lighting 2026-11-08. -> v0.9 gen-1 Lighting tab written (effects + custom per-key + patterns), UNTESTED on hardware; knob/key depth still open. Needs gen-1 bundle `DrunkDeer-Control\tools\captures\antler-beta\index.exKUY8vl.js` (folder request denied by auto mode; user must add folder).
- [x] Performance pass 1 (v0.10.3): memory counters, default fonts dropped, atlas width 2048, whole-pixel key fonts. GL config already minimal (no MSAA/depth/stencil); agent already windowless.
- [x] Performance pass 2 (v0.11.0): software renderer (default) — Linux-verified only.
- [ ] Windows (builds since v0.11; user: "looks good so far"): check software renderer (window, typing, clipboard, DPI scaling, resize, minimise/restore), memory vs GPU, frame ms maximised.
- [ ] Other models: extract tables from bundle (tools in C# fork `tools/antler-extract/`).
- [x] Drag-rectangle multi-select (Performance, both boards; 2026-11-20, `dev`). Ctrl/Shift+drag adds: not verifiable in Xvfb (XTest Ctrl doesn't reach the app; Ctrl+click fails the same way there), same check as Ctrl+click.

## Web-driver parity (user request 2026-11-11)
- [x] Gen-1: live key depth (Performance > Show live key depth; needs Turbo off).
- Note (user 2026-11-13, "no Turbo toggle"): Turbo exists on gen-1 only (Performance > Whole keyboard, verified in demo). The 2025 A75 Ultra has no Turbo (0 references in the gen-2 bundle). CHANGELOG now says "original A75 Master / Ultra" for gen-1 items.
- [x] Gen-1: knob, 6 actions (Keymap > click the knob).
- [ ] Hardware: both of the above on A75 Master / Ultra (check log for FD 06 frames, C1 acks).
- [x] Gen-2: DKS / Rappy Snappy / OKS editors (Advanced keys > Add; DKS rows have Edit).
- [x] User on A75 Ultra 2025, build a655f15 (2026-11-11): "everything seems okay" after the DKS / RS / OKS / macro check list; not itemised, no log seen. Items below stay open until confirmed one by one.
- [x] Live key depth on gen-2 (2026-11-13): user's screen recording showed the official Performance page doing it; mechanism = debug bit func[7] b3 (protocol-gen2 "Live key travel"). Built: Performance > Show live key depth. Demo-tested only.
- [ ] Hardware (A75 Ultra 2025): live depth follows each key; keys still type normally while it is on; turning it off / leaving the page / closing Kraken stops the reports (log: `live key depth off`); profile switch on the keyboard keeps it working; next start shows no `cleared a leftover debug bit` unless Kraken was killed. Travel unit 0.01 mm assumed from the official bar (max 400 / 360) — check a full press reads ~3.6–4.0 mm.
- [ ] Hardware (A75 Ultra 2025): DKS create / edit / remove -> log shows `Saved Dks table (verified by read-back)` and the key behaves as set; DKS key made in the official driver reads back the same spans; RS pair (does it work with travel left as is? official writes 1.50 / 0.10 / 0.10 mm to both keys); OKS pair.
- [x] Gen-2: macros (Advanced keys > Macros: record / edit / put on a key; 2026-11-11, demo-tested).
- [ ] Hardware (A75 Ultra 2025): log line at connect (no `macro block not readable`); record a macro, Save -> `Saved macros (verified by read-back)`, key plays it; Reload keeps it on the same M number; macro made in the official driver shows up; Win / right-hand modifiers picked by hand play correctly.
- [x] Macro names (2026-11-13, local `dev`): `state.json` `macro_names` per board / profile / id, editor name field, list column, in back-up Kraken part. FN-layer binds done too.
- [x] Macros: mouse steps, repeat count: left out. The official writer has no working mouse step (it would store buttons 0-3 as key steps, and its reader stops at code 0; L2914-2949, L2970-2973) and never writes a repeat count but 1.
- [x] Gen-2: light direction + live LED preview done (v0.13.0); light position = type 102 only, sleep time not in the bundle (not applicable).
- [x] Gen-2: import the official driver's config export (v0.13.0).

## Release / repo
- [x] v0.12.0 draft release built by CI (zip + .sha256).
- [x] Published v0.12.0 (2026-11-10, Latest) with CHANGELOG notes; topics set; private vulnerability reporting on.
- [x] Social preview set to `docs/social-preview.png` (verified identical SHA-256).
- [x] Release workflow fills What's new from CHANGELOG (2026-11-20, `dev`; script reproduces the published 0.13.1 notes exactly). CI also runs on `dev` pushes and checks the CHANGELOG section.

## Back-up (v0.12.0)
- [ ] Windows: Export / Import dialogs, import into a fresh install, Save to keyboard after import (both boards).

## UI overhaul (v0.10.0)
- [x] Builds on Windows (v0.10 onwards; CI on every push).
- [ ] Check all six themes on every page (Settings > Appearance), window at 1180x760 and minimum 960x600.
- [x] Same keyboard size on every page, both boards (v0.10.2).
- [x] Lighting presets, both boards (v0.10.2, cloud-tested; hardware untested).
- [x] Gen-2 Performance: same Selected keys / Whole keyboard cards as gen-1 (2026-11-14, `dev`). Anti-shake level + Adaptive Stable moved from Settings to Whole keyboard; polling, tick rate, key locks stay in Settings.
- [x] Restyle gen-2 Keymap / Advanced / Lighting editors (setting rows, helper text, primary Create / Apply; 2026-11-14, `dev`, demo-tested both themes, 1180 and 960 wide).
- [ ] Hardware (A75 Ultra 2025, `dev`): Performance cards (edit, Save, Reload), Whole keyboard anti-shake / Adaptive Stable save, Advanced editors (SOCD / RS / OKS / MT / Toggle / DKS create + DKS edit), macro editor, Custom colours tools, Settings rows.
- [x] Gen-1 Keymap / Advanced / Lighting editors restyled (2026-11-20, `dev`), + Highlight groups for gen-1 custom lighting (`KeyAction::usage`).
- [ ] Windows (`dev`): original A75 Keymap (knob editor), Advanced (Add pair flow, RDT sliders), Lighting (Highlight buttons paint the right keys on the keyboard); drag-select on Performance, also Ctrl+drag.
- [ ] Optional: load the user's theme JSON directly instead of the built-in Black-Plumb copy.
- [x] White and Colour-blind themes (2026-11-14, `dev`; demo-tested on every gen-2 page + gen-1 Performance / Advanced).
- [x] Dark + Colour-blind Light themes, Settings order (Black-Plumb last), 8 OFL fonts with a Font picker (2026-11-14, `dev`; demo-tested every font on Performance / Advanced editor / Settings at 1180 and Custom lighting at 960, every theme on Performance or Keymap).
- [ ] Windows (`dev`): all six themes and a few fonts on every page, both boards; popups / combo boxes / tooltips readable on the light themes; switching theme / font in Settings applies at once; font kept after restart.
