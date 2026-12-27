<p align="center">
  <img src="app/res/kraken.svg" width="384" height="384" alt="Kraken Control icon">
</p>

<h1 align="center">Kraken Control</h1>

<p align="center">
  Native Windows control app for DrunkDeer A75 keyboards.<br>
  Key travel, Rapid Trigger, remapping, lighting and profiles, without the browser.
</p>

<p align="center">
  <a href="https://github.com/ripDZL/Kraken-Control/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/ripDZL/Kraken-Control?include_prereleases&sort=semver&label=release&color=3CC8B4"></a>
  <a href="https://github.com/ripDZL/Kraken-Control/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/ripDZL/Kraken-Control/total?color=3CC8B4"></a>
  <a href="https://github.com/ripDZL/Kraken-Control/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/ripDZL/Kraken-Control/actions/workflows/ci.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="MIT licence" src="https://img.shields.io/github/license/ripDZL/Kraken-Control"></a>
  <img alt="Windows 10 and 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4">
</p>

<p align="center">
  <a href="https://github.com/ripDZL/Kraken-Control/releases"><b>Download</b></a> &nbsp;|&nbsp;
  <a href="https://ripdzl.github.io/Kraken-Control/">Website</a> &nbsp;|&nbsp;
  <a href="#features">Features</a> &nbsp;|&nbsp;
  <a href="#safety">Safety</a> &nbsp;|&nbsp;
  <a href="#build">Build from source</a> &nbsp;|&nbsp;
  <a href="CHANGELOG.md">Changelog</a>
</p>

![Performance page, Dark Grey theme](docs/screenshots/performance.png)

Kraken Control does what the DrunkDeer web driver does in a single exe: no
browser, no .NET, no WebView, nothing to install. It is an unofficial
project, not made by or affiliated with DrunkDeer.

## Supported keyboards

| Keyboard | USB ID | Status |
| --- | --- | --- |
| A75 Master, A75 Ultra (original) | `352D` | Supported |
| A75 Ultra (2025) | `19F5:FB3E` | Supported |
| A75 Pro (2025), A75 Master (2025) | `19F5:FB5C`, `19F5:FB5E` | Experimental (not tested on a real keyboard yet) |
| X60 Future, X60 HE | `19F5:FB50`, `19F5:FB42` | Experimental (not tested on a real keyboard yet) |
| Other DrunkDeer models | | Detected, not supported yet |

Experimental boards use the official driver's commands and key layout for that
model. If you have one, please report what works (Settings › detailed log).

The model is identified from the keyboard's own identity reply, not the USB
product ID.

## Features

**Both keyboards**

- Performance: per-key actuation point and Rapid Trigger press/release
  sensitivity. Select keys by clicking, Ctrl+clicking or dragging a box, or
  with the WASD/All/None shortcuts.
- Keymap: remap every layer from a picker of letters, symbols, F-keys,
  navigation, modifiers, numpad, media and mouse keys. Firmware, reset and
  calibration functions are never offered.
- Lighting: effects, brightness, speed, colour, and per-key custom colours
  with highlight groups and patterns. Save lighting presets and switch between
  them with one click.
- Profiles: name and switch the keyboard's onboard profiles (the original A75
  can also add and remove them).
- Profiles saved on the PC: keep as many as you like; load one, then Save to
  keyboard.
- Tray agent: switches the onboard profile when an app comes to the front,
  can start with Windows; no window or graphics use while it runs.
- Move to another PC: export every setting (keyboard and app) to one JSON
  file and import it on a fresh install. Imported values are checked before
  anything reaches the keyboard.
- Import profiles exported by the official 2025 web driver (key travel,
  keymap, advanced keys).
- Live key depth: watch each key go down as you press it, against its
  actuation point.
- Six themes: Dark Grey (default), Dark, White, Colour-blind Dark,
  Colour-blind Light and Black-Plumb, all checked for WCAG text contrast. The
  colour-blind themes are checked against simulated protanopia, deuteranopia
  and tritanopia, and mark selected keys with a thick outline so nothing
  depends on colour alone.
- Eight free (SIL OFL) fonts: Atkinson Hyperlegible Next, Inter, Roboto, Open
  Sans, Noto Sans, Fira Sans, Figtree and JetBrains Mono, each sized to take
  the same room.
- Portable mode: put a file named `portable` next to the exe and settings
  stay in a `data` folder beside it.

**A75 Master / A75 Ultra (original)**

- Rapid Trigger, Turbo and RT Match (Standard / Competitive / Extreme).
- Knob: set what turning, pressing and press-and-turn do.
- Last Win and Release Dual-Trigger key pairs.
- Default, Fn and Fn2 layers.

**A75 Ultra (2025)**

- Rapid Trigger off / on / continuous, top and bottom dead zones, switch type per key.
- Key check: press every key once to find ones that don't go all the way down or
  don't come back up.
- Four layers (Main, FN1–FN3) and the knob (press, turn left, turn right).
- Lists the shortcuts your keyboard already has on its FN layers, and can remove its factory-reset shortcut.
- Shortcuts: one key sends a combination such as Ctrl+Shift+S; common ones are
  ready to pick.
- Advanced keys on any layer: SOCD pairs with priority, Rappy Snappy, One Key
  Switch, Mod Tap, Toggle and DKS (up to four actions at different depths of
  one key press).
- Macros: record or build key sequences, name them and put them on keys on
  any layer.
- Lighting direction for the moving effects, and a live view of the colours
  the keys show right now.
- Polling rate, tick rate, anti-shake, Adaptive Stable, Win / Alt+Tab /
  Alt+F4 locks.

## Screenshots

<table>
  <tr>
    <td width="33%"><img src="docs/screenshots/keymap.png" alt="Keymap page"></td>
    <td width="33%"><img src="docs/screenshots/advanced-gen2.png" alt="Advanced keys page on the 2025 A75 Ultra"></td>
    <td width="33%"><img src="docs/screenshots/lighting-gen2.png" alt="Lighting page on the 2025 A75 Ultra"></td>
  </tr>
  <tr>
    <td align="center">Keymap</td>
    <td align="center">Advanced keys (A75 Ultra 2025)</td>
    <td align="center">Lighting (A75 Ultra 2025)</td>
  </tr>
</table>

## Safety

- Never flashes firmware, never factory-resets, never calibrates.
- Lighting changes apply straight away. Everything else is written only when
  you press **Save to keyboard**, and only what changed.
- Writes are read back from the keyboard and checked wherever the keyboard
  can report them. The original A75's lighting and keymap can't be read
  back, so Kraken keeps its own copy and shows what it last sent.
- Never goes online by itself. Settings › Updates asks GitHub for the newest
  version only when you press the button, and installs nothing.
- Close the DrunkDeer web driver (and any other keyboard app) first. The
  keyboard handles one writer at a time.

To recover a keymap, use the Keymap page's reset to factory button (it resets
the layer shown), or the official driver's Remap › Reset all keys.

## Install

Download `KrakenControl-<version>-portable.zip` from
[Releases](https://github.com/ripDZL/Kraken-Control/releases), unzip it
somewhere you can write to (Desktop or Documents, not Program Files) and run
`kraken-control.exe`. Nothing is installed; settings stay in the `data` folder
next to the exe.

The exe isn't code-signed, so Windows SmartScreen may warn on first start:
click **More info**, then **Run anyway**. Each release lists the zip's SHA-256
so you can check the download (`Get-FileHash <zip>` in PowerShell).

Requirements: Windows 10 or 11, 64-bit. The app draws on the CPU by default,
so no particular graphics driver is needed. Settings › Drawing switches to
the graphics card (OpenGL).

## Build

You need Rust (stable, MSVC toolchain) and the Visual Studio Build Tools with
"Desktop development with C++".

```powershell
cargo build --release
.\target\release\kraken-control.exe
```

Portable zip (static C runtime, runs on a PC without the VC++ runtime):

```powershell
.\packaging\package.cmd
# -> dist\KrakenControl-<version>-portable.zip
```

### Development

```powershell
cargo test                                         # protocol + app tests
cargo run -p kraken-control -- --demo              # UI without a keyboard (original A75)
cargo run -p kraken-control -- --demo-gen2         # UI without a keyboard (2025 A75 Ultra)
cargo run -p kraken-control -- --demo --tab=lighting --theme=plumb --font=inter
```

Other switches: `--agent` (tray mode), `--software` / `--gpu` (renderer for
this run).

On Linux the UI builds and runs in demo mode (used for screenshots); the HID
transport is Windows-only. `cargo check -p kraken-control --features check-win`
type-checks the Win32 code from a non-Windows host.

## Project layout

```
crates/dd-proto   wire protocol for both keyboard generations (pure, no I/O, tested)
app               the Windows app: UI, HID transport, tray agent, software renderer
docs              protocol notes, architecture, project status
packaging         portable zip build
site              website (GitHub Pages)
```

Settings live in `%APPDATA%\KrakenControl` (`state.json`, `agent.json`,
`log.txt`), or in `data\` next to the exe in portable mode.

## How the protocol was worked out

The packet formats come from observing DrunkDeer's official web drivers
(beta.drunkdeer-antler.com for the original A75, drunkdeer.keybord.net.cn for
the 2025 A75 Ultra). The notes in `docs/protocol-*.md` describe the protocol
in prose; no driver code is included. The factory keymaps and key-name
tables in `crates/dd-proto/data/` are data extracted from those drivers for
interoperability.

## Credits

- [svumo/DrunkDeer-Control](https://github.com/svumo/DrunkDeer-Control) (MIT),
  the C# profile manager this project started from. Kraken Control is a
  rewrite in Rust; the C# app served as a reference.
- [egui](https://github.com/emilk/egui), [winit](https://github.com/rust-windowing/winit),
  [softbuffer](https://github.com/rust-windowing/softbuffer) and
  [windows-sys](https://github.com/microsoft/windows-rs).
- Fonts (SIL OFL 1.1, Latin subsets): [Atkinson Hyperlegible Next](https://github.com/googlefonts/atkinson-hyperlegible-next),
  [Inter](https://github.com/rsms/inter), [Roboto](https://github.com/googlefonts/roboto-classic),
  [Open Sans](https://github.com/googlefonts/opensans), [Noto Sans](https://github.com/notofonts/latin-greek-cyrillic),
  [Fira Sans](https://github.com/mozilla/Fira), [Figtree](https://github.com/erikdkennedy/figtree)
  and [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono); symbol glyphs
  from Hack (MIT / Bitstream Vera) and emoji-icon-font (MIT). Licence texts are
  in `app/res/fonts/`.

## Reporting problems and contributing

- Bugs and requests: [open an issue](https://github.com/ripDZL/Kraken-Control/issues/new/choose). For bugs, attach
  `log.txt` (in `data\` next to the exe, or `%APPDATA%\KrakenControl\`), and
  `packets.txt` if you turned on the detailed log in Settings.
- Code: see [CONTRIBUTING.md](CONTRIBUTING.md). Security issues: see [SECURITY.md](SECURITY.md).

## Licence

MIT. See [LICENSE](LICENSE).
