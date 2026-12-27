# SESSION_SUMMARY

Current state and handoff. History is in PROGRESS.md.

## State (2026-11-14)
- Kraken Control v0.12.0: native Rust app for DrunkDeer A75 Master/Ultra (gen-1, VID 352D) and A75 Ultra 2025 (gen-2, 19F5:FB3E). Public at github.com/ripDZL/Kraken-Control (`main`), MIT.
- Release v0.12.0 published (Latest), built by `.github/workflows/release.yml` on windows-latest (tests green on Windows), zip 1.6 MB (exe 3.1 MB, static CRT) + .sha256. Repo: topics set, private vulnerability reporting on, community files incl. CODE_OF_CONDUCT; social preview = `docs/social-preview.png`.
- Website live at https://ripdzl.github.io/Kraken-Control/ from `site/` (pages.yml). Dark slate page (#121417, since 2026-11-14; was light) + app Dark Grey surfaces, teal accent. Hero demo tabs: Simulate (drag keycap, gen-2 ranges) and Your keyboard (live keydown/keyup timeline; browsers can't read depth).
- CI (`ci.yml`, Windows, stable Rust 1.99: clippy -D warnings + tests) green on `main`.
- Local folder `drunkdeer-rs` on the user's PC is a git working copy (branch `dev`, no upstream set; `main` tracks origin/main).
- Branch `dev` is on GitHub (pushed 2026-11-14 with the user's OK) for unreleased work; merge to `main`, tag, release or version bump only when the user says. Commits must use `228260327+ripDZL@users.noreply.github.com` (never the account email; GitHub email privacy is on).

## Workflow
- Cloud: add_repo ripDZL/Kraken-Control, clone, edit, `cargo test` / clippy (cloud cargo 1.97; CI has newer lints), push `main`. User runs `git pull`.
- Session limits: tag pushes refused by the git proxy (HTTP 403); releases and repo settings refused by the API proxy. Tags: user pushes. Releases / settings: user, or the Claude app's built-in browser (signed in to GitHub).
- Release: bump `Cargo.toml` version + dated CHANGELOG section, push, user tags `v<version>` -> draft release (What's new filled from CHANGELOG by the workflow) -> check -> Publish.
- Screenshots: `xvfb-run -s "-screen 0 1180x760x24"` + `import -window root`; `APPDATA=<dir>` isolates state; move the pointer away (python-xlib warp) to avoid tooltips. Taller views: run `Xvfb -displayfd` with a taller screen and resize the window with python-xlib (`configure(width, height)`); XTest `fake_input` clicks work for demo checks.
- Device VM has no Rust; don't run git there (no delete permission -> stale .lock files). Files copied to the PC via device tools get C2PA metadata added to images.

## Decisions
- egui/eframe =0.31.1; software renderer default (winit + softbuffer), GPU (glow) optional + fallback. Raw Win32 HID via windows-sys.
- Gen-1 keymap is not readable: app copy is source of truth, written only when edited. Writes read back where possible; gen-1 lighting is ack-only.
- Never firmware / factory reset / calibration writes. Protocol facts from official driver bundles only.
- Tray agent = separate `--agent` process (no GL), `Local\KrakenControlHid` mutex shared with UI.

## Unverified on hardware / Windows
- v0.12.0 Export / Import with real file dialogs, import into a fresh install, then Save to keyboard (both boards).
- Software renderer checks (DPI, resize, clipboard, minimise), memory vs GPU.
- Gen-1 Lighting (v0.9) on hardware; gen-2 Toggle add/remove; tray agent end-to-end.
- Gen-2 DKS / Rappy Snappy / One Key Switch editors and macros (2026-11-11): user ran build a655f15 on the 2025 A75 Ultra, "everything seems okay" (not itemised, no log). Check list in TODO "Web-driver parity".

## Handoff (2026-11-20)
- GitHub `main` = eda0a4b (0.13.1 published, README / website / release notes up to date). `dev` = `main` + 2026-11-20 work, unreleased (CHANGELOG "Unreleased"): release notes from CHANGELOG in the workflow, original-A75 editor restyle + Highlight groups, drag-select on Performance, tray agent per-app profiles for the 2025 A75 Ultra. README / site text updated on `dev` (site goes live only from `main`).
- User's PC: on `main` (was ce790d5 at 2026-11-20); gets `dev` with `git checkout dev && git pull origin dev`.
- Open checks: TODO hardware lists for `dev` (gen-2 tray agent, gen-1 editors, drag-select), plus the 0.13.1 Windows theme / font check.
- Merge to `main` / version bump / tag only when the user says.
- Parked: Windows memory creep (TODO).

## Handoff (2026-12-06)
- `dev`: "Show live key depth" saved in settings, on by default (user report: no depth on pressed keys). No live-depth code regression found. Hardware check in TODO P0.

## Handoff (2026-12-08)
- `dev`: experimental support for A75 Pro (2025), A75 Master (2025), X60 Future, X60 HE (layouts from the official bundle; `gen2::BOARDS`). Nobody has tested them; user owns only the A75 Ultra (2025) and an original A75 Ultra. Bundle folder `Drunk Deer/gen2-bundle` was granted this session.

## Handoff (2026-12-23)
- `dev`: shortcuts on one key (2025 boards), profile names (both boards; user built 6ae61b8: "looks good", not itemised), then profiles saved on this PC for the 2025 boards + two back-up fixes. Hardware checks in TODO.
- Then (2026-12-24): log rotation fix + `packets.txt`, `memory blocks:` log line, Settings > Updates. User wants the version number decided when the work is done: no bump, no merge to `main` yet. Next look: `memory blocks:` line in the user's log (folder `%APPDATA%\KrakenControl` was granted read-only).
- User's build steps: `cd` to the repo, `Stop-Process -Name kraken-control -Force`, add `%USERPROFILE%\.cargo\bin` to PATH, `git pull origin dev`, `cargo build --release`.

## Next
1. User tests on hardware: gen-1 live key depth (Performance) and knob (Keymap), then the v0.12.0 zip items still open.
2. Web-driver parity, gen-2 (A75 Ultra 2025): the planned list is DONE on `main` (unreleased): DKS / Rappy Snappy / OKS editors, macros, light direction, live view, import of the official profile export. User reported DKS / RS / OKS / macros OK on hardware in general terms, and Live view working (then sped up, 2026-11-12, untested again); Direction buttons and official import untested. Open check lists: TODO "Web-driver parity". Gen-2 live key depth built 2026-11-13 via the debug bit (func[7] b3), hardware untested. Not applicable: light point (type 102 only), sleep time (not in the bundle).
   - 2026-11-12: user confirmed Live view (after speed-up: not re-confirmed) and official import / export working on hardware. Version bumped to 0.13.0 on `main`, CHANGELOG section dated; tag `v0.13.0` pushed by the user (31878ba), Release workflow built the DRAFT (zip + .sha256). Left for the user: paste the CHANGELOG 0.13.0 entry into "What's new", Publish (this session can't edit or publish releases: API 403 / auto-mode refusal). Parked: slow memory growth on Windows (TODO).
   - Local branch `dev` in the cloud clone (2026-11-13; user: no repo updates / no release until more changes are in): FN-layer advanced keys + macro keys. NOT pushed; push / merge to `main` + version bump only when the user says. If the session ends, the work is lost unless pushed.
   - Also on local `dev`: macro names.
   - Left from the inventory: other gen-2 models' layouts; macro mouse steps / repeat count.
3. Gen-1 bundle: ask the user to attach "New folder (21).zip" (gen-1 only, = live site, SHA-256 `0aa5b587f453d1b8…`), or read it in the built-in browser (`fetch('/js/index.exKUY8vl.js')` on beta.drunkdeer-antler.com); shells can't reach the site. Gen-2 bundle is only in `…\Drunk Deer\gen2-bundle\`.
4. UI overhaul remainder: gen-2 Performance two-card layout; restyle Keymap / Advanced / Lighting editors.

## Handoff (2026-12-27)
- `dev`: hidden-feature scan done (protocol-gen2 "Hidden features"), FN keys fixed on profiles 2-4, FN shortcut card, "Hold at the bottom", function tooltips. Hardware checks in TODO (three new lines). Next look: the user's `log.txt` for `USB collection`, `firmware built`, `lit slots outside the keys`.
- Still: no version bump, merge or release until the user says.
- Same day: key check (`keycheck.rs`, demo `--g2check`) and switch type per key on `dev`. Read the user's `log.txt` for `key check:` next.
