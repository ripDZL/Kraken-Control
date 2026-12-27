# Changelog

Notable changes to Kraken Control. Versions follow [Semantic Versioning](https://semver.org/).

## Unreleased

- **Shortcuts on one key (2025 boards):** Keymap › Shortcuts makes a key or a knob action send a combination such as Ctrl+Shift+S, on any layer. Build your own from any modifiers and a key, or pick a common one (Copy, Paste, Screenshot, Task Manager and more). Mod Tap can use the common ones too, and shortcuts set in the official driver now survive export and import.
- **Keep profiles on this PC (2025 boards):** Profiles › Saved on this PC keeps as many copies of a whole profile as you like (travel, keymap, advanced keys, macros and their names, lighting, keyboard settings). Load one and press Save to keyboard, or use a copy to move a profile to another of the keyboard's four. Copies are part of the back-up file. On both boards, Replace and Delete now ask first.
- **Name your profiles:** give each profile on the keyboard a name (Profiles page, both boards). Names show in the header, in the per-app rules and in the tray menu, and are part of the back-up file.
- **More 2025 boards (experimental):** A75 Pro (2025), A75 Master (2025), X60 Future and X60 HE are detected and get their own key layout from the official driver (the X60's 64 keys, F13 on the A75 Master). Knob remapping on the A75 Pro (press = Mute), as in the official driver. Not tested on these keyboards yet: a note says so until dismissed; please send a log if something is off. Side and logo lights on the X60 Future are not supported.
- **Per-app profiles on the 2025 A75 Ultra:** the tray agent now switches the 2025 board's profiles when an app comes to the front, as it does for the original A75. Rules are on the Profiles page, the tray agent and Start with Windows in Settings.
- **Drag to select:** on the Performance page, drag a box across the keyboard to select every key it touches; hold Ctrl or Shift to add to the selection.
- **Live key depth stays on:** Performance › Show live key depth is now on by default and remembered between starts (both boards), like the official driver's Performance tab. Before, it was off at every start, so pressed keys showed no depth until it was turned on again.
- **Cleaner pages (original A75):** Keymap, Advanced keys and Lighting use the same labelled rows and cards as the 2025 board. Lighting gets highlight groups (WASD, arrows, F-keys, numbers, modifiers), and the knob editor has its own section.
- **Check for updates:** Settings › Updates asks GitHub for the newest version when you press the button and links to the download page. Kraken Control never goes online by itself and installs nothing.
- **Log keeps its history:** with the window and the tray agent both running, a full log could be thrown away instead of kept as `log.old.txt`. The detailed log now goes to a file of its own, `packets.txt`, so it no longer pushes out the normal one. The log also lists what the app's memory is made of.
- **Clearer switches:** per-app switching, Start with Windows and the detailed log are proper switches instead of check boxes that were hard to see while off, and app rules say so when they are not active yet.
- **Key check (2025 boards):** Performance › Whole keyboard › Start check. Press every key once; Kraken shows how far each one went down and points out keys that don't reach the bottom or don't come back up. None of your settings change.
- **Switch type (2025 boards):** Performance › Selected keys sets which switch is fitted under a key (Qian 4.0 mm or BeiDou 3.6 mm), as in the official driver. Travel settings are kept within what the switch can do.
- **Shortcuts on the FN layers (2025 boards):** the Keymap page lists what your keyboard's FN keys already do, read from the keyboard itself (on the A75 Ultra: FN1 + I / O / P / [ for the profiles, FN1 + H for the web driver and more). FN2 + Esc is the keyboard's own factory reset: one button removes it, so it can't be pressed by accident. After a reset made on the keyboard, Kraken reads everything again.
- **Keyboard functions explained (2025 boards):** functions in the key picker have a tooltip and clearer names, and say when the official app doesn't offer them (Rapid Trigger on / off, bottom mode, profile keys, screenshot and more).
- **Hold at the bottom (2025 boards, unconfirmed):** Performance › Whole keyboard has a switch for a setting the official driver knows but never shows. It should keep a key pressed while it is all the way down.
- **Fixed (2025 boards):** on profiles 2, 3 and 4, an FN key picked, restored or loaded in Kraken opened profile 1's FN layer instead of the profile's own. FN keys there also looked changed when they weren't. Copies, back-ups and official exports from one profile now work on any other.
- **Fixed (2025 boards):** a file made by hand could put the keyboard's factory reset on an ordinary key; import now keeps it only where the factory put it.
- **Fixed (2025 boards):** importing a back-up left out lighting presets saved since 0.13.0, and the result of an export or import, tray errors and "could not save settings" errors never showed in the status bar.

## [0.13.1] - 2026-11-14

- **Six themes:** Settings › Appearance offers Dark Grey (default), Dark, White, Colour-blind Dark, Colour-blind Light and Black-Plumb. The colour-blind themes keep selected, unsaved, error and advanced-key colours apart with any type of colour blindness and mark selected keys with a thick outline, so nothing depends on colour alone.
- **Eight fonts:** Settings › Appearance › Font: Atkinson Hyperlegible Next, Inter, Roboto, Open Sans, Noto Sans, Fira Sans, Figtree or JetBrains Mono (all free, SIL Open Font License), or the theme's own font. Each is sized to take the same room, so every page fits in any font and theme. Theme and font are included in Kraken's back-up file.
- **Cleaner pages (A75 Ultra 2025):** Performance has the same Selected keys / Whole keyboard cards as the original A75 boards; anti-shake level and Adaptive Stable moved there from Settings. Keymap, Advanced keys (each editor in its own card), macros, Lighting (Custom colours tools in their own card) and Settings use labelled rows with a short explanation under each option. Changed keys on the Keymap page are outlined, like on the original boards.
- **Live key depth (A75 Ultra 2025):** Performance › Show live key depth shades each key as you press it and marks its actuation point, as the official driver's Performance tab does.
- **Advanced keys and macros on FN layers (A75 Ultra 2025):** Advanced keys has a Main / FN1 / FN2 / FN3 selector; new advanced keys and macro keys go on the layer shown, like the official driver. The list shows every layer.
- **Macro names (A75 Ultra 2025):** give macros a name in the macro editor. Names are kept on this PC (the keyboard stores macros without names) and are included in Kraken's back-up file.
- **Fix:** the marker on the selected knob action (original A75, Keymap) was missing from the fonts and did not show.

## [0.13.0] - 2026-11-12

- **Import from the official driver (A75 Ultra 2025):** Import from file also takes a profile exported by the official web driver: key travel, keymap and advanced keys, with the same checks as Kraken's own files.
- **Lighting (A75 Ultra 2025):** Direction for Wave, Up and down waves, Fountain and Spin. A Live view under the lighting controls shows the colours the keys have right now while a built-in effect runs.
- **Macros (A75 Ultra 2025):** Advanced keys › Macros. Record your typing or build a macro step by step (press / release, key, pause), then put it on a key. Up to 16 macros per profile, stored on the keyboard; included in export / import.
- **Advanced keys (A75 Ultra 2025):** new editors for Rappy Snappy and One Key Switch pairs and for DKS (Dynamic Keystroke): up to four actions on one key, each tapped or held between four depths of the stroke. DKS keys made in the official driver can be edited, and are included in export / import.
- **Live key depth (original A75 Master / Ultra, not the 2025 model):** Performance › Show live key depth shades each key as you press it on your keyboard, and marks its actuation point. Needs Turbo off, like the official driver.
- **Knob (original A75 Master / Ultra, firmware 0.063+):** Keymap › click the knob to set Rotate Right / Left, Press, Lift and Press + Rotate actions. Saved with the keymap and included in export / import.

## [0.12.0] - 2026-11-10

First public release.

- **Both A75 generations:** per-key actuation and Rapid Trigger, remapping,
  lighting with one-click presets, onboard profiles.
- **Move to another PC:** Profiles › Move to another PC exports every setting
  to one file and imports it on a fresh install. Imported values are checked
  before anything reaches the keyboard.
- **Light on memory:** drawing is done on the CPU by default, so no graphics
  driver is loaded (Settings › Drawing to switch).
- **Two themes:** Dark Grey (default) and Black-Plumb.

Earlier versions were private test builds.

[0.12.0]: https://github.com/ripDZL/Kraken-Control/releases/tag/v0.12.0
