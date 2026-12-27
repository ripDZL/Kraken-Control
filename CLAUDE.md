# drunkdeer-rs (Kraken Control) — agent rules

- Read `docs/AI_CONTEXT.md`, `docs/TODO.md`, `docs/SESSION_SUMMARY.md` first.
- Protocol facts come from the official driver bundle only (`docs/protocol-a75-master-ultra.md`); cite line refs. Never copy bundle code.
- `dd-proto` stays pure (no I/O). Add a golden test for every new packet builder/parser.
- Verify: `cargo test --workspace`; `cargo clippy --workspace --all-targets -- -D warnings` (CI runs both on Windows with newer stable Rust); `cargo check -p kraken-control --features check-win` type-checks Win32 HID on non-Windows hosts.
- UI screenshots on Linux: `xvfb-run` + `kraken-control --demo [--tab=performance|keymap|advanced|lighting|profiles|settings]` (gen-2: `--demo-gen2 --g2tab=...`, `--g2board=pro|master|x60|x60he` for the other 2025 boards; `--g2draft=dks|rs|oks|socd|mt|tgl|macro` opens an editor, `--g2check` the key check, `--import=<file>` opens the import dialog), `--theme=grey|dark|white|cb|cb-light|plumb` and `--font=atkinson|inter|roboto|opensans|notosans|firasans|figtree|mono` (not saved).
- Colours only via `theme::pal()`; fonts in `app/res/fonts` (OFL, no Reserved Font Names: files are subsets). A new font needs its sizes in `UiFont::sizes` (test `fonts_fit_the_same_space`); new UI symbols must be in every font or the fallbacks (test `fonts_cover_ui_text`). UI text never names a colour.
- Source of truth: github.com/ripDZL/Kraken-Control `main`. Cloud: clone, build/clippy/test/screenshot, push `main`; user runs `git pull` (see SESSION_SUMMARY Workflow). Commit as `228260327+ripDZL@users.noreply.github.com`. Device VM has no Rust and must not run git.
- App icon: `app/res/kraken.png` -> `app/res/kraken.ico` (regenerate with a script; 16–64 px DIB + 256 PNG). `app/build.rs` writes the .res itself (no rc.exe); output was verified byte-identical to llvm-rc.
