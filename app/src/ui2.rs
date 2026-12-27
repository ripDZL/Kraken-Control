//! UI for gen-2 boards (VID 0x19F5). Self-contained: own device worker,
//! state and panels; `ui.rs` hosts it and switches between boards.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use dd_proto::gen2::{self, func, Action, Advanced, Dks, LayoutKey, MacroEvent, MacroKey, PairKind, RtMode, Trigger};
use dd_proto::pattern;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use crate::device2::{self, Cmd, Event, Snapshot, Table};
use crate::backup;
use crate::keycheck::{Click, KeyCheck};
use crate::store::{self, LightPreset2};
use crate::theme::{self, pal, Cap, Page, PresetAction};

/// Pages of the gen-2 UI (shared list, see `theme::Page`).
type Tab = Page;

/// Advanced key being created on the Advanced tab.
#[derive(Clone, Copy, PartialEq)]
enum Draft {
    /// SOCD / Rappy Snappy / One Key Switch; `priority` is used by SOCD only.
    Pair { kind: PairKind, keys: [Option<usize>; 2], priority: u8 },
    /// `slot` is a matrix slot; `entry` is set while editing an existing DKS key.
    Dks { slot: Option<usize>, entry: Option<usize>, dks: Dks },
    ModTap { key: Option<usize>, tap: Action, hold: Action, hold_ms: u16 },
    Toggle { key: Option<usize>, action: Action },
    /// Waiting for a click on the key that should play macro `id`.
    MacroBind { id: usize },
}

/// Macro being recorded / edited (Advanced keys > Macros).
struct MacroEdit {
    id: usize,
    /// Name kept by Kraken (not on the keyboard).
    name: String,
    events: Vec<MacroEvent>,
    recording: bool,
    /// Record the real pauses between keys (else 50 ms each, the official default).
    timed: bool,
    last_event: Option<Instant>,
    mods: egui::Modifiers,
}

/// Time between live colour reads (Lighting page). A read is 7 short requests.
const LED_POLL: Duration = Duration::from_millis(60);

/// Pause the official recorder puts between events unless real timing is kept.
const MACRO_DELAY_MS: u16 = 50;

const KNOB_NAMES: [&str; 3] = ["Knob press", "Knob left", "Knob right"];
const LAYERS: [&str; 4] = ["Main", "FN1", "FN2", "FN3"];
/// DKS stages in stroke order (see `gen2::DksBind`).
const DKS_STAGES: [&str; 4] = ["Press", "Bottom", "Release", "Top"];
/// SOCD priority values 0..2 (`Trigger::priority`).
const SOCD_PRIORITY: [&str; 3] = ["Last input wins", "First key wins", "Second key wins"];

pub struct Gen2Panel {
    dev: device2::Handle,
    pub connected: Option<&'static str>,
    status: String,
    status_is_error: bool,
    busy: bool,

    snap: Option<Snapshot>,
    triggers: Vec<Trigger>,
    func: Vec<u8>,
    layout: &'static [LayoutKey],
    /// Layout key -> matrix slot.
    slots: Vec<Option<u8>>,

    /// Working keymap (4 layers) and per-key colours; `snap` holds the keyboard's copy.
    keymap: Vec<Vec<Action>>,
    colors: Vec<[u8; 3]>,
    /// Working advanced-key tables (MT/RS/SOCD/OKS, TGL, DKS).
    mt: Vec<u8>,
    tgl: Vec<u8>,
    dks: Vec<u8>,
    /// Macros by id (32 lists; empty Vec = the keyboard's macro block wasn't readable),
    /// the keyboard's copy, and what the last Save sent.
    macros: Vec<Vec<MacroEvent>>,
    macros_synced: Vec<Vec<MacroEvent>>,
    macros_sent: Option<Vec<Vec<MacroEvent>>>,
    macro_edit: Option<MacroEdit>,
    /// Live view (Lighting page, built-in effects): colours the keyboard shows now,
    /// when the last read was sent (None = none in flight) and whether the keyboard answers.
    leds: Vec<u8>,
    /// What was on screen when `leds` arrived, when that was, and the time between
    /// the last two reads: keys fade from one read to the next instead of jumping.
    leds_prev: Vec<u8>,
    leds_at: Instant,
    led_period: Duration,
    led_pending: Option<Instant>,
    led_next: Instant,
    led_off: bool,
    /// Live key depth (Performance page): switched on, sent to the worker, depth
    /// per matrix slot in mm, and when the page was last drawn.
    live_depth: bool,
    depth_sent: bool,
    depth: Vec<f32>,
    /// Key check in progress (Performance page).
    check: Option<KeyCheck>,
    body_at: Instant,
    /// Knob press / left / right matrix slots.
    knob: [Option<u8>; 3],
    /// "Not tested on this keyboard" note dismissed (this session).
    untested_ok: bool,
    /// Shortcut being put together on the Keymap page (modifier bits, HID key) and
    /// the (layer, slot) it was started for; another key starts it afresh.
    shortcut: (u8, u8),
    shortcut_for: Option<(usize, usize)>,
    /// Knob action selected for remapping (index into `knob`).
    knob_sel: Option<usize>,
    draft: Option<Draft>,

    tab: Tab,
    selected: BTreeSet<usize>,
    layer: usize,
    /// Brush colour for "Custom" lighting.
    paint: [u8; 3],
    /// Second gradient colour and the axis for generated patterns.
    paint2: [u8; 3],
    pattern_dir: pattern::Direction,
    /// Index into `pattern::PRESETS`.
    palette: usize,
    /// Brightness to restore when the backlight is switched back on.
    last_brightness: u8,
    /// Drag painting (Custom lighting): last pointer position of the stroke.
    painting: Option<Pos2>,
    /// Per-key colours before each stroke / fill / undo step, newest last.
    color_undo: Vec<Vec<[u8; 3]>>,
    /// When pending lighting edits may be written: now for clicks and painting,
    /// a short pause later while a slider / colour picker is still held.
    light_due: Option<Instant>,
    /// Name typed for a new lighting preset.
    preset_name: String,
    demo: bool,
}

/// Settings fields the UI edits (saved as read-modify-write edits).
const EDITABLE: &[func::Field] = &[
    func::POLLING,
    func::TICK,
    func::DEBOUNCE,
    func::ADAPTIVE,
    func::BOTTOM,
    func::BASE_LAYER,
    func::LOCK_WIN,
    func::LOCK_ALT_TAB,
    func::LOCK_ALT_F4,
    func::LIGHT_EFFECT,
    func::LIGHT_BRIGHTNESS,
    func::LIGHT_SPEED_INV,
    func::LIGHT_MULTI,
    func::LIGHT_R,
    func::LIGHT_G,
    func::LIGHT_B,
    func::LIGHT_DIRECTION,
];

/// Settings fields shown on Performance › Whole keyboard (the rest are on Settings).
const WHOLE_KEYBOARD: &[func::Field] = &[func::DEBOUNCE, func::ADAPTIVE, func::BOTTOM];

/// Keyboard settings and lighting fields saved in back-up files, by name.
const BACKUP_FIELDS: &[(&str, func::Field)] = &[
    ("polling", func::POLLING),
    ("tick", func::TICK),
    ("debounce", func::DEBOUNCE),
    ("adaptive_stable", func::ADAPTIVE),
    ("bottom_out", func::BOTTOM),
    ("lock_win", func::LOCK_WIN),
    ("lock_alt_tab", func::LOCK_ALT_TAB),
    ("lock_alt_f4", func::LOCK_ALT_F4),
    ("light_effect", func::LIGHT_EFFECT),
    ("light_brightness", func::LIGHT_BRIGHTNESS),
    ("light_speed_inv", func::LIGHT_SPEED_INV),
    ("light_multi", func::LIGHT_MULTI),
    ("light_r", func::LIGHT_R),
    ("light_g", func::LIGHT_G),
    ("light_b", func::LIGHT_B),
    ("light_direction", func::LIGHT_DIRECTION),
];

/// Values the Settings and Lighting pages can produce for `field`.
fn backup_value_ok(field: func::Field, v: u8) -> bool {
    let in_list = |opts: &[(u8, &str)]| opts.iter().any(|o| o.0 == v);
    match field {
        f if f == func::POLLING => in_list(func::POLLING_RATES),
        f if f == func::TICK => in_list(func::TICK_RATES),
        f if f == func::DEBOUNCE => in_list(func::DEBOUNCE_LEVELS),
        f if f == func::LIGHT_EFFECT => (v as usize) < gen2::EFFECTS.len(),
        f if f == func::LIGHT_BRIGHTNESS => v <= 100,
        f if f == func::LIGHT_SPEED_INV => v <= 4,
        f if f == func::LIGHT_R || f == func::LIGHT_G || f == func::LIGHT_B => true,
        // Switches: adaptive, bottom-out, locks, multi-colour.
        _ => v <= 1,
    }
}

/// Lighting fields the Lighting tab writes live (no Save needed).
const LIGHTING: &[func::Field] = &[
    func::LIGHT_EFFECT,
    func::LIGHT_BRIGHTNESS,
    func::LIGHT_SPEED_INV,
    func::LIGHT_MULTI,
    func::LIGHT_R,
    func::LIGHT_G,
    func::LIGHT_B,
    // Added after presets existed: keep it last (older presets have one field less).
    func::LIGHT_DIRECTION,
];

/// Whether a lighting preset's fields (`LIGHTING` order) are values the Lighting page
/// can produce. Presets from before the direction setting have one field less.
pub fn light_fields_ok(f: &[u8]) -> bool {
    (f.len() == LIGHTING.len() || f.len() + 1 == LIGHTING.len()) && LIGHTING.iter().zip(f).all(|(field, v)| backup_value_ok(*field, *v))
}

impl Gen2Panel {
    /// `live_depth`: the saved "Show live key depth" (demo mode starts with it off unless `--live-depth`).
    pub fn new(ctx: egui::Context, demo: bool, live_depth: bool) -> Self {
        let dev = device2::spawn(move || ctx.request_repaint());
        let mut p = Self {
            dev,
            connected: None,
            status: "Looking for gen-2 keyboard…".into(),
            status_is_error: false,
            busy: false,
            snap: None,
            triggers: Vec::new(),
            func: vec![0; gen2::FUNC_LEN],
            layout: gen2::layout_k75(),
            slots: Vec::new(),
            keymap: Vec::new(),
            colors: Vec::new(),
            mt: Vec::new(),
            tgl: Vec::new(),
            dks: Vec::new(),
            macros: Vec::new(),
            macros_synced: Vec::new(),
            macros_sent: None,
            macro_edit: None,
            leds: Vec::new(),
            leds_prev: Vec::new(),
            leds_at: Instant::now(),
            led_period: LED_POLL,
            led_pending: None,
            led_next: Instant::now(),
            led_off: false,
            live_depth: std::env::args().any(|a| a == "--live-depth") || (live_depth && !demo),
            depth_sent: false,
            depth: vec![0.0; gen2::KEYS],
            check: None,
            body_at: Instant::now(),
            knob: [None; 3],
            untested_ok: false,
            shortcut: (0, 0),
            shortcut_for: None,
            knob_sel: None,
            draft: None,
            tab: Tab::Performance,
            selected: BTreeSet::new(),
            layer: 0,
            paint: [255, 60, 30],
            paint2: [0, 60, 255],
            pattern_dir: pattern::Direction::LeftToRight,
            palette: 0,
            last_brightness: 100,
            painting: None,
            color_undo: Vec::new(),
            light_due: None,
            preset_name: String::new(),
            demo,
        };
        if demo {
            p.enter_demo();
            if let Some(page) = std::env::args().find_map(|a| a.strip_prefix("--g2tab=").and_then(Page::from_arg)) {
                p.tab = page;
            }
        }
        p
    }

    fn enter_demo(&mut self) {
        // `--g2board=pro|master|x60|x60he` (screenshots); default A75 Ultra.
        let pid = match std::env::args().find_map(|a| a.strip_prefix("--g2board=").map(str::to_string)).as_deref() {
            Some("pro") => 0xFB5C,
            Some("master") => 0xFB5E,
            Some("x60") => 0xFB50,
            Some("x60he") => 0xFB42,
            _ => 0xFB3E,
        };
        let board = gen2::board(pid).expect("demo board");
        let layout = board.layout.keys();
        let mut factory: Vec<Action> = layout
            .iter()
            .map(|k| match k.code {
                255 => Action { kind: gen2::kind::FUNCTION, code1: 255, code2: 1 },
                254 => Action { kind: gen2::kind::FUNCTION, code1: 255, code2: 2 },
                c @ 224..=231 => Action { kind: gen2::kind::KEY, code1: 1 << (c - 224), code2: 0 },
                c => Action { kind: gen2::kind::KEY, code1: 0, code2: c as u8 },
            })
            .chain(std::iter::repeat(Action::default()))
            .take(gen2::KEYS)
            .collect();
        if let Some(k) = &board.knob {
            for (i, c) in [(92usize, k.press), (93, 233), (94, 234)] {
                factory[i] = Action { kind: gen2::kind::MEDIA, code1: c, code2: 0 };
            }
        }
        let mut user0 = factory.clone();
        let (w, s_, caps) = (44usize, 46usize, 58usize); // demo: W/S SOCD, Caps mod-tap (layout order = slot order)
        let (aw, as_) = (factory[w], factory[s_]);
        user0[w] = Action { kind: gen2::kind::SOCD, code1: 0, code2: s_ as u8 };
        user0[s_] = Action { kind: gen2::kind::SOCD, code1: 1, code2: w as u8 };
        user0[caps] = Action { kind: gen2::kind::MT, code1: 2, code2: 20 };
        let mut mt = vec![0u8; gen2::MT_LEN];
        gen2::set_mt_entry(&mut mt, 0, aw, as_);
        gen2::set_mt_entry(&mut mt, 1, as_, aw);
        gen2::set_mt_entry(&mut mt, 2, Action { kind: gen2::kind::KEY, code1: 0, code2: 41 }, Action { kind: gen2::kind::KEY, code1: 1, code2: 0 });
        // demo: Q = DKS (Q on the way down, E held from the bottom to the top)
        let at = |name: &str| layout.iter().position(|k| k.name == name).unwrap_or(0);
        let (q, e) = (at("Q"), at("E"));
        let mut dks = vec![0u8; gen2::DKS_LEN];
        let mut demo_dks = Dks::default();
        demo_dks.binds[0] = gen2::DksBind { action: factory[q], spans: [2, 0, 0, 0] };
        demo_dks.binds[1] = gen2::DksBind { action: factory[e], spans: [0, 3, 0, 0] };
        gen2::set_dks_entry(&mut dks, 0, &demo_dks);
        user0[q] = Action { kind: gen2::kind::DKS, code1: 0, code2: 0 };
        let mut t = Trigger([0xA0, 1, 149, 0, 29, 0, 29, 0]);
        let mut triggers = vec![t; gen2::KEYS];
        for (i, tr) in triggers.iter_mut().enumerate().take(layout.len()) {
            tr.set_actuation_mm([1.5, 0.8, 0.3, 2.0, 3.5][i % 5]);
        }
        t.set_actuation_mm(0.2);
        t.set_mode(RtMode::Continuous);
        for i in [30, 44, 45, 46] {
            triggers[i] = t;
        }
        let mut func = vec![0u8; gen2::FUNC_LEN];
        func::set(&mut func, func::POLLING, 2);
        func::set(&mut func, func::LIGHT_EFFECT, if std::env::args().any(|a| a == "--g2custom") { 0 } else { 6 });
        func::set(&mut func, func::LIGHT_BRIGHTNESS, 80);
        func::set(&mut func, func::LIGHT_SPEED_INV, 2);
        func[14..17].copy_from_slice(&[255, 120, 40]);
        let snap = Snapshot {
            board,
            fw: "121".into(),
            build: Some(("Apr 15 2026".into(), "GL8KH-PRO".into())),
            profile: 0,
            func,
            triggers,
            keymap: std::iter::once(user0).chain(demo_fn_layers(layout)).collect(),
            factory: std::iter::once(factory.clone()).chain(demo_fn_layers(layout)).collect(),
            colors: (0..gen2::KEYS).map(|i| [(i * 37 % 256) as u8, (120 + i * 13 % 120) as u8, 255 - (i * 23 % 200) as u8]).collect(),
            mt,
            tgl: vec![0; gen2::TGL_LEN],
            dks,
            macros: {
                // demo: M1 = Ctrl+C
                let ev = |code: u8, press: bool| MacroEvent { key: MacroKey::Key(code), press, delay_ms: MACRO_DELAY_MS };
                let mut m = gen2::encode_macros(&[vec![ev(224, true), ev(6, true), ev(6, false), ev(224, false)]]).unwrap_or_default();
                m.resize(gen2::MACRO_LEN, 0);
                m
            },
        };
        self.connected = Some(snap.board.name);
        self.apply(snap);
        // `--g2check` opens the key check on the Performance page (screenshots).
        if self.demo && std::env::args().any(|a| a == "--g2check") {
            self.check_clicked();
        }
        // `--g2draft=dks|rs|oks|socd|mt|tgl|macro` opens an editor on the Advanced keys page (screenshots).
        self.draft = match std::env::args().find_map(|a| a.strip_prefix("--g2draft=").map(str::to_string)).as_deref() {
            Some("dks") => Some(Draft::Dks { slot: Some(q), entry: Some(0), dks: demo_dks }),
            Some("rs") => Some(Draft::Pair { kind: PairKind::Rs, keys: [Some(q), Some(e)], priority: 0 }),
            Some("oks") => Some(Draft::Pair { kind: PairKind::Oks, keys: [Some(q), None], priority: 0 }),
            Some("socd") => Some(Draft::Pair { kind: PairKind::Socd, keys: [Some(at("A")), Some(at("D"))], priority: 1 }),
            Some("mt") => Some(Draft::ModTap { key: Some(e), tap: factory[e], hold: Action { kind: gen2::kind::KEY, code1: 1, code2: 0 }, hold_ms: 200 }),
            Some("tgl") => Some(Draft::Toggle { key: None, action: Action::default() }),
            Some("macro") => {
                self.macro_edit = Some(MacroEdit { id: 0, name: "Copy".into(), events: self.macros[0].clone(), recording: false, timed: false, last_event: None, mods: egui::Modifiers::NONE });
                None
            }
            _ => None,
        };
        self.selected = [30usize, 44, 45, 46].into_iter().collect();
        if std::env::args().any(|a| a == "--g2tab=keymap") {
            self.selected = [30usize].into_iter().collect();
        }
        self.set_status("Demo mode — no keyboard I/O", false);
    }

    pub fn set_status(&mut self, s: impl Into<String>, err: bool) {
        self.status = s.into();
        self.status_is_error = err;
    }

    fn apply(&mut self, mut s: Snapshot) {
        // Kraken reads profile 1's factory layout; on the other profiles it differs
        // only in the Fn keys, which open the profile's own layers.
        s.factory.iter_mut().flatten().for_each(|a| *a = a.for_profile(s.profile));
        self.layout = s.board.layout.keys();
        // Selection holds layout indices; another board may have fewer keys.
        let n = self.layout.len();
        self.selected.retain(|&i| i < n);
        self.shortcut_for = None;
        self.slots = gen2::match_layout(self.layout, &s.factory[0]);
        let missing = self.slots.iter().filter(|s| s.is_none()).count();
        if missing > 0 {
            crate::log::line(format!("gen2: {missing} layout keys not found in factory keymap"));
        }
        self.triggers = s.triggers.clone();
        self.func = s.func.clone();
        self.keymap = s.keymap.clone();
        self.colors = s.colors.clone();
        self.mt = s.mt.clone();
        self.tgl = s.tgl.clone();
        self.dks = s.dks.clone();
        self.macros_synced = if s.macros.len() == gen2::MACRO_LEN { gen2::parse_macros(&s.macros, &gen2::macros_bound(&s.keymap)) } else { Vec::new() };
        self.macros = self.macros_synced.clone();
        self.macros_sent = None;
        self.macro_edit = None;
        self.leds.clear();
        self.leds_prev.clear();
        self.led_pending = None;
        self.led_off = false;
        // Official: knob page from a minimum firmware (`fw_ver` read as a decimal number).
        let fw: u16 = s.fw.trim().parse().unwrap_or(0);
        self.knob = match &s.board.knob {
            Some(k) if fw >= k.min_fw => gen2::knob_slots(&s.factory[0], k.press),
            _ => [None; 3],
        };
        self.draft = None;
        self.painting = None;
        self.color_undo.clear();
        self.light_due = None;
        let b = func::get(&s.func, func::LIGHT_BRIGHTNESS);
        if b > 0 {
            self.last_brightness = b;
        }
        self.snap = Some(s);
    }

    /// True when a device event arrived (caller may want to switch view).
    pub fn poll(&mut self) -> bool {
        let mut any = false;
        while let Ok(ev) = self.dev.rx.try_recv() {
            any = true;
            match ev {
                Event::Connected { name, pid } => {
                    self.connected = Some(name);
                    self.set_status(format!("Connected: {name} (PID {pid:04X})"), false);
                }
                Event::Unsupported(msg) => self.set_status(msg, true),
                Event::Disconnected(why) => {
                    self.depth_sent = false;
                    self.depth.fill(0.0);
                    self.connected = None;
                    self.snap = None;
                    self.busy = false;
                    self.painting = None;
                    self.light_due = None;
                    self.set_status(format!("Disconnected ({why})"), true);
                }
                Event::Snapshot(s) => self.apply(*s),
                Event::Triggers(t) => {
                    self.triggers = t.clone();
                    if let Some(s) = self.snap.as_mut() {
                        s.triggers = t;
                    }
                }
                Event::Func(f) => match self.snap.as_mut() {
                    Some(s) => {
                        merge_pending(&mut self.func, &s.func, &f);
                        s.func = f;
                    }
                    None => self.func = f,
                },
                Event::Keymap { layer, actions } => {
                    if let Some(l) = self.keymap.get_mut(layer) {
                        *l = actions.clone();
                    }
                    if let Some(l) = self.snap.as_mut().and_then(|s| s.keymap.get_mut(layer)) {
                        *l = actions;
                    }
                }
                Event::Colors(c) => match self.snap.as_mut() {
                    Some(s) => {
                        merge_pending(&mut self.colors, &s.colors, &c);
                        s.colors = c;
                    }
                    None => self.colors = c,
                },
                Event::Table { table, data } => {
                    let (work, synced) = match table {
                        Table::Mt => (&mut self.mt, self.snap.as_mut().map(|s| &mut s.mt)),
                        Table::Tgl => (&mut self.tgl, self.snap.as_mut().map(|s| &mut s.tgl)),
                        Table::Dks => (&mut self.dks, self.snap.as_mut().map(|s| &mut s.dks)),
                    };
                    *work = data.clone();
                    if let Some(s) = synced {
                        *s = data;
                    }
                }
                Event::Macros(back) => {
                    // What was sent is known exactly; a re-parse can't tell an empty
                    // macro from the first stored one (both have offset 64).
                    let sent = self.macros_sent.take().filter(|m| gen2::encode_macros(m).is_some_and(|d| back.get(..d.len()) == Some(&d[..])));
                    match sent {
                        Some(m) => self.macros_synced = m,
                        None => {
                            self.macros_synced = gen2::parse_macros(&back, &gen2::macros_bound(&self.keymap));
                            self.macros = self.macros_synced.clone();
                        }
                    }
                    if let Some(s) = self.snap.as_mut() {
                        s.macros = back;
                    }
                }
                Event::Travel(list) => self.on_travel(list),
                Event::Leds(d) => {
                    self.led_pending = None;
                    self.led_off = d.is_empty();
                    // Once per run: would show a logo or side light the official page doesn't list.
                    static LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                    if d.iter().any(|&b| b != 0) && !LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        crate::log::line(format!("gen2: lit slots outside the keys: {:?}", extra_lights(&d, &self.slots)));
                    }
                    // Start the next fade from what is on screen now.
                    let now = Instant::now();
                    self.leds_prev = (0..self.leds.len() / 3).flat_map(|s| self.led_rgb(s, now).unwrap_or_default()).collect();
                    self.led_period = now.duration_since(self.leds_at).clamp(Duration::from_millis(30), Duration::from_millis(400));
                    self.leds_at = now;
                    self.leds = d;
                }
                Event::Busy(b) => self.busy = b,
                Event::Done(m) => self.set_status(m, false),
                Event::Error(m) => self.set_status(m, true),
            }
        }
        any
    }

    fn triggers_dirty(&self) -> bool {
        self.snap.as_ref().is_some_and(|s| s.triggers != self.triggers)
    }

    fn func_edits(&self) -> Vec<(func::Field, u8)> {
        let Some(s) = &self.snap else { return Vec::new() };
        EDITABLE.iter().filter(|f| func::get(&s.func, **f) != func::get(&self.func, **f)).map(|f| (*f, func::get(&self.func, *f))).collect()
    }

    fn keymap_dirty_layers(&self) -> Vec<usize> {
        let Some(s) = &self.snap else { return Vec::new() };
        (0..self.keymap.len()).filter(|&l| s.keymap.get(l) != self.keymap.get(l)).collect()
    }

    fn colors_dirty(&self) -> bool {
        self.snap.as_ref().is_some_and(|s| s.colors != self.colors)
    }

    fn tables_dirty(&self) -> Vec<Table> {
        let Some(s) = &self.snap else { return Vec::new() };
        let mut v = Vec::new();
        if s.mt != self.mt {
            v.push(Table::Mt);
        }
        if s.tgl != self.tgl {
            v.push(Table::Tgl);
        }
        if s.dks != self.dks {
            v.push(Table::Dks);
        }
        v
    }

    /// Lighting page with a built-in effect on a real keyboard: the on-screen
    /// keyboard shows what the keys are doing (the official page does the same).
    fn live_view(&self) -> bool {
        self.tab == Tab::Lighting && !self.led_off && self.snap.is_some() && func::get(&self.func, func::LIGHT_EFFECT) != 0
    }

    /// Live colour of matrix slot `s`: the last read, faded in from the one before.
    fn led_rgb(&self, s: usize, now: Instant) -> Option<[u8; 3]> {
        let new = self.leds.get(3 * s..3 * s + 3)?;
        let Some(old) = self.leds_prev.get(3 * s..3 * s + 3) else { return Some([new[0], new[1], new[2]]) };
        let t = (now.duration_since(self.leds_at).as_secs_f32() / self.led_period.as_secs_f32()).clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
        Some([mix(old[0], new[0]), mix(old[1], new[1]), mix(old[2], new[2])])
    }

    pub fn live_depth(&self) -> bool {
        self.live_depth
    }

    pub fn set_live_depth(&mut self, on: bool) {
        self.live_depth = on;
    }

    pub fn is_demo(&self) -> bool {
        self.demo
    }

    /// Key travel reports from the keyboard.
    fn on_travel(&mut self, list: Vec<(Action, u16)>) {
        let Some((main, profile)) = self.snap.as_ref().and_then(|s| Some((s.factory.first()?, s.profile))) else { return };
        for (key, travel) in list {
            if let Some(slot) = gen2::travel_slot(main, key.for_profile(profile)) {
                self.depth[slot] = f32::from(travel) / 100.0;
                if let Some(c) = self.check.as_mut() {
                    c.push(slot, self.depth[slot], Instant::now());
                }
            }
        }
    }

    /// A key check is running and on screen.
    pub fn checking(&self) -> bool {
        self.check.is_some() && self.tab == Tab::Performance && self.snap.is_some()
    }

    fn start_check(&mut self) {
        self.check = Some(KeyCheck::new(gen2::KEYS));
        self.depth.fill(0.0);
        self.selected.clear();
    }

    /// "Start check" / "Start again"; the demo has a nearly finished one to show.
    fn check_clicked(&mut self) {
        self.start_check();
        if self.demo {
            self.demo_check();
        }
    }

    /// Ends the check and leaves its result in the log.
    fn end_check(&mut self) {
        if let Some(r) = self.check_report().filter(|r| r.done > 0) {
            crate::log::line(format!("key check: {}", r.line()));
        }
        self.check = None;
    }

    fn check_report(&self) -> Option<crate::keycheck::Report> {
        let key = |(k, s): (&gen2::LayoutKey, &Option<u8>)| {
            let slot = (*s)? as usize;
            Some(crate::keycheck::Key { slot, name: k.name.clone(), full: self.triggers.get(slot)?.switch_travel_mm() })
        };
        let keys: Vec<_> = self.layout.iter().zip(&self.slots).filter_map(key).collect();
        Some(self.check.as_ref()?.report(&keys, Instant::now()))
    }

    /// Demo mode: a check that is nearly done, with one key of each kind.
    fn demo_check(&mut self) {
        let old = Instant::now().checked_sub(Duration::from_secs(10)).unwrap_or_else(Instant::now);
        let Some(c) = self.check.as_mut() else { return };
        for (i, (k, slot)) in self.layout.iter().zip(&self.slots).enumerate() {
            let Some(slot) = slot.map(|s| s as usize) else { continue };
            let full = self.triggers[slot].switch_travel_mm();
            let (deepest, rest) = match k.name.as_str() {
                "W" | "A" | "S" | "D" | "F9" | "F10" | "End" => continue,
                "G" => (full - 0.9, 0.0),
                "L" => (full - 0.05, 0.42),
                _ => (full - 0.01 * (i % 9) as f32, 0.0),
            };
            c.push(slot, deepest, old);
            c.push(slot, rest, old);
        }
    }

    /// Starts or stops live key depth on the worker to match the page. The gen-2
    /// page not being drawn (other board shown) counts as leaving it.
    fn sync_depth(&mut self, ctx: &egui::Context) {
        let want = (self.live_depth || self.check.is_some()) && self.tab == Tab::Performance && self.snap.is_some() && self.body_at.elapsed() < Duration::from_millis(500);
        if self.demo {
            self.demo_depth(want, ctx);
            return;
        }
        if want != self.depth_sent {
            self.dev.send(Cmd::LiveDepth(want));
            self.depth_sent = want;
            self.depth.fill(0.0);
        }
    }

    /// Demo mode: W, A, S and D move up and down so the view can be checked without a keyboard.
    fn demo_depth(&mut self, on: bool, ctx: &egui::Context) {
        self.depth.fill(0.0);
        if !on {
            return;
        }
        let t = ctx.input(|i| i.time) as f32;
        for (i, name) in ["W", "A", "S", "D"].iter().enumerate() {
            let Some(slot) = self.layout.iter().position(|k| k.name == *name).and_then(|i| self.slots[i]) else { continue };
            let phase = t * 1.3 + i as f32 * 1.7;
            let mm = ((phase.sin() * 0.5 + 0.5) * 4.3 - 0.3).clamp(0.0, 4.0);
            self.depth[slot as usize] = mm;
            if let Some(c) = self.check.as_mut() {
                c.push(slot as usize, mm, Instant::now());
            }
        }
        ctx.request_repaint_after(Duration::from_millis(33));
    }

    /// Asks for the live colours again `LED_POLL` after the last request, one read
    /// at a time (the official page waits 300 ms, which looks choppy).
    fn led_poll(&mut self, ctx: &egui::Context) {
        if self.demo {
            // No keyboard: a fixed rainbow by matrix slot stands in for the live colours.
            self.leds = (0..gen2::KEYS).flat_map(|s| egui::ecolor::Hsva::new(s as f32 / 95.0 % 1.0, 0.85, 1.0, 1.0).to_srgb()).collect();
            return;
        }
        let now = Instant::now();
        if self.led_pending.is_some_and(|t| now.duration_since(t) > Duration::from_secs(3)) {
            self.led_pending = None;
        }
        if self.led_pending.is_none() && !self.busy && now >= self.led_next {
            self.dev.send(Cmd::ReadLeds);
            self.led_pending = Some(now);
            self.led_next = now + LED_POLL;
        }
        // ~30 frames a second while the fade runs.
        ctx.request_repaint_after(Duration::from_millis(33));
    }

    fn macros_dirty(&self) -> bool {
        self.macros != self.macros_synced
    }

    pub fn dirty(&self) -> bool {
        self.macros_dirty()
            || self.triggers_dirty()
            || !self.func_edits().is_empty()
            || !self.keymap_dirty_layers().is_empty()
            || self.colors_dirty()
            || !self.tables_dirty().is_empty()
    }

    fn save(&mut self) {
        let Some(profile) = self.snap.as_ref().map(|s| s.profile) else { return };
        if self.triggers_dirty() {
            self.dev.send(Cmd::SaveTriggers { profile, triggers: self.triggers.clone() });
        }
        let edits = self.func_edits();
        if !edits.is_empty() {
            self.dev.send(Cmd::SaveFunc { profile, edits });
        }
        // Tables before keymaps, so keys never point at entries not written yet.
        for table in self.tables_dirty() {
            let data = match table {
                Table::Mt => self.mt.clone(),
                Table::Tgl => self.tgl.clone(),
                Table::Dks => self.dks.clone(),
            };
            self.dev.send(Cmd::SaveTable { profile, table, data });
        }
        if self.macros_dirty() {
            if let Some(data) = gen2::encode_macros(&self.macros) {
                self.macros_sent = Some(self.macros.clone());
                self.dev.send(Cmd::SaveMacros { profile, data });
            }
        }
        for layer in self.keymap_dirty_layers() {
            self.dev.send(Cmd::SaveKeymap { profile, layer, actions: self.keymap[layer].clone() });
        }
        if self.colors_dirty() {
            self.dev.send(Cmd::SaveColors { profile, colors: self.colors.clone() });
        }
    }

    /// Writes pending lighting edits (effect fields, per-key colours) without
    /// Save, like the official driver: painting and clicks go out at once (also
    /// mid-stroke), a held slider / picker after a short pause; one write in
    /// flight, edits made meanwhile follow right after. Other edits wait for Save.
    fn live_lighting(&mut self, ctx: &egui::Context) {
        let Some(due) = self.light_due else { return };
        let now = Instant::now();
        let held = ctx.input(|i| i.pointer.primary_down());
        if self.busy || (held && self.painting.is_none() && now < due) {
            ctx.request_repaint_after(due.saturating_duration_since(now).max(Duration::from_millis(30)));
            return;
        }
        self.light_due = None;
        let Some(s) = self.snap.as_mut() else { return };
        if self.demo {
            for f in LIGHTING {
                func::set(&mut s.func, *f, func::get(&self.func, *f));
            }
            s.colors = self.colors.clone();
            return;
        }
        let profile = s.profile;
        let edits: Vec<_> = self.func_edits().into_iter().filter(|(f, _)| LIGHTING.contains(f)).collect();
        if !edits.is_empty() {
            self.dev.send(Cmd::SaveFunc { profile, edits });
            self.busy = true;
        }
        if self.colors_dirty() {
            self.dev.send(Cmd::SaveColors { profile, colors: self.colors.clone() });
            self.busy = true;
        }
    }

    // ------------------------------------------------------------ panels

    /// Reload / Save and the unsaved state (header, left).
    pub fn actions(&mut self, ui: &mut egui::Ui) {
        let p = pal();
        let ready = self.snap.is_some() && !self.busy && !self.demo;
        let dirty = self.dirty();
        if ui.add_enabled(ready, egui::Button::new("Reload from keyboard")).on_hover_text("Reads the keyboard again and replaces unsaved changes.").clicked() {
            self.dev.send(Cmd::Refresh);
        }
        if theme::primary_button(ui, ready && dirty, "Save to keyboard").clicked() {
            self.save();
        }
        if self.busy {
            ui.spinner();
        }
        if dirty {
            theme::dot(ui, p.unsaved);
            ui.label(egui::RichText::new("Unsaved changes").color(p.unsaved));
        }
    }

    /// Keyboard pill and profile (header, right-to-left). Returns the pill.
    pub fn device_info(&self, ui: &mut egui::Ui, switch: bool, compact: bool, names: &store::AgentConfig) -> egui::Response {
        let p = pal();
        let profile = self.snap.as_ref().map(|s| names.profile_text(Some(s.board.name), s.profile));
        if let Some(t) = profile.as_ref().filter(|_| !compact) {
            ui.label(egui::RichText::new(t).color(p.muted));
        }
        let (dot, name, state) = match (&self.snap, self.connected) {
            (Some(s), _) => (p.accent, s.board.name.to_string(), "Connected"),
            (None, Some(n)) => (p.unsaved, n.to_string(), "Reading…"),
            (None, None) => (p.disabled, "No keyboard found".to_string(), ""),
        };
        let mut tip: Vec<String> = Vec::new();
        if let Some(s) = &self.snap {
            match &s.build {
                Some((date, chip)) => tip.push(format!("Firmware {} ({date})\nController {chip}", s.fw)),
                None => tip.push(format!("Firmware {}", s.fw)),
            }
        }
        if let Some(t) = profile.filter(|_| compact) {
            tip.push(t);
        }
        if switch {
            tip.push("Click to show the other keyboard.".into());
        }
        let r = theme::pill(ui, dot, &name, state, switch);
        if tip.is_empty() {
            r
        } else {
            r.on_hover_text(tip.join("\n"))
        }
    }

    /// Last status message and whether it is an error.
    pub fn status(&self) -> (&str, bool) {
        (&self.status, self.status_is_error)
    }

    pub fn page(&self) -> Page {
        self.tab
    }

    pub fn set_page(&mut self, page: Page) {
        if page == Tab::Keymap && self.tab != Tab::Keymap && self.selected.len() > 1 {
            let first = *self.selected.iter().next().unwrap();
            self.selected = [first].into_iter().collect();
        }
        if page != self.tab {
            self.knob_sel = None;
            self.end_check();
        }
        self.tab = page;
    }

    /// Amber dot in the page menu (lighting is written live, never pending).
    pub fn page_dirty(&self, page: Page) -> bool {
        let on_performance = |f: &(func::Field, u8)| WHOLE_KEYBOARD.contains(&f.0);
        match page {
            Tab::Performance => self.triggers_dirty() || self.func_edits().iter().any(on_performance),
            Tab::Keymap => !self.keymap_dirty_layers().is_empty() || self.func_edits().iter().any(|f| f.0 == func::BASE_LAYER),
            Tab::Advanced => !self.tables_dirty().is_empty() || self.macros_dirty(),
            Tab::Settings => self.func_edits().iter().any(|f| !on_performance(f) && f.0 != func::BASE_LAYER),
            _ => false,
        }
    }

    fn profile_index(&self) -> u8 {
        self.snap.as_ref().map_or(0, |s| s.profile)
    }

    /// Knob remapping on this board and firmware, with its factory slots found.
    fn has_knob(&self) -> bool {
        self.knob.iter().any(Option::is_some)
    }

    pub fn blurb(&self) -> &'static str {
        match self.tab {
            Tab::Performance => "Choose how far each key travels before it registers, how quickly it resets, and its dead zones.",
            Tab::Keymap if self.has_knob() => "Change what each key and the knob send. Click a key, then pick its new action.",
            Tab::Keymap => "Change what each key sends. Click a key, then pick its new action.",
            Tab::Advanced => "Give keys extra jobs: SOCD, Rappy Snappy and One Key Switch pairs, Mod Tap, Toggle, DKS and macros.",
            Tab::Lighting => "Changes show on the keyboard straight away. No need to save.",
            Tab::Profiles => "Switch between the four profiles on the keyboard, keep copies on this PC, and switch automatically per app.",
            Tab::Settings => "Keyboard options, the look of the app and troubleshooting.",
        }
    }

    /// Connected keyboard and its current profile, once read.
    pub fn profile(&self) -> Option<(&'static str, u8)> {
        self.snap.as_ref().map(|s| (s.board.name, s.profile))
    }

    /// Reading or writing the keyboard right now.
    pub fn busy(&self) -> bool {
        self.busy
    }

    /// Whether a profile switch can go out now.
    pub fn can_switch_profile(&self) -> bool {
        self.snap.is_some() && !self.busy && !self.dirty() && !self.demo
    }

    pub fn switch_profile(&self, i: u8) {
        self.dev.send(Cmd::SelectProfile(i));
    }

    /// Content of the current page; the host draws header, menu and the shared Settings cards.
    /// Draws the current page. Returns whether `names` (macro names) changed.
    pub fn body(&mut self, ui: &mut egui::Ui, names: &mut Vec<store::MacroName>) -> bool {
        self.body_at = Instant::now();
        let mut names_changed = false;
        self.sync_depth(ui.ctx());
        if self.snap.is_none() {
            if self.connected.is_some() {
                theme::help(ui, "Reading keyboard…");
            } else if self.tab != Tab::Settings {
                theme::no_keyboard(ui);
            }
            return false;
        }
        if let Some(b) = self.snap.as_ref().map(|s| s.board).filter(|b| !b.tested && !self.untested_ok) {
            theme::card(ui, |ui| {
                theme::section(ui, &format!("New: {}", b.name));
                theme::help(
                    ui,
                    format!(
                        "Kraken Control hasn't been tested on the {} yet. It uses the official driver's commands and key layout for it. If something looks or works wrong, turn on the detailed log in Settings and send log.txt and packets.txt with your report.",
                        b.name
                    ),
                );
                if ui.button("Got it").clicked() {
                    self.untested_ok = true;
                }
            });
        }
        let custom_light = func::get(&self.func, func::LIGHT_EFFECT) == 0;
        let live_view = self.live_view();
        if live_view {
            self.led_poll(ui.ctx());
        }
        if matches!(self.tab, Tab::Performance | Tab::Keymap | Tab::Advanced) || (self.tab == Tab::Lighting && custom_light) {
            theme::card(ui, |ui| {
                ui.add_space(8.0);
                ui.vertical_centered(|ui| self.keyboard(ui));
                ui.add_space(10.0);
                if let Some(t) = self.keyboard_legend() {
                    theme::help(ui, t);
                }
            });
        }
        match self.tab {
            Tab::Performance => self.performance(ui),
            Tab::Keymap => {
                theme::card(ui, |ui| self.keymap_editor(ui));
                let list = self.fn_shortcuts();
                if !list.is_empty() {
                    theme::card(ui, |ui| self.fn_shortcuts_card(ui, &list));
                }
            }
            Tab::Advanced => {
                theme::card(ui, |ui| self.advanced(ui));
                if self.draft.is_some() {
                    theme::card(ui, |ui| self.draft_editor(ui));
                }
                theme::card(ui, |ui| names_changed = self.macros_card(ui, names));
            }
            Tab::Lighting => {
                if custom_light {
                    theme::card(ui, |ui| self.custom_colors(ui));
                }
                theme::card(ui, |ui| self.lighting(ui));
                if live_view {
                    // Below the controls, so they stay in view without scrolling.
                    theme::card(ui, |ui| {
                        theme::section(ui, "Live view");
                        theme::help(ui, "The lights as the keyboard shows them right now.");
                        ui.add_space(4.0);
                        ui.vertical_centered(|ui| self.keyboard(ui));
                        ui.add_space(10.0);
                    });
                }
            }
            Tab::Profiles => {} // drawn by the host, which has the profile names
            Tab::Settings => theme::card(ui, |ui| {
                theme::section(ui, "Keyboard");
                self.settings(ui);
            }),
        }
        self.live_lighting(ui.ctx());
        names_changed
    }

    fn light_fields(&self) -> Vec<u8> {
        LIGHTING.iter().map(|f| func::get(&self.func, *f)).collect()
    }

    /// Lighting presets (saved on this PC): one click applies a look live.
    /// Shown beside the Lighting page title. Returns true when the preset list changed.
    pub fn light_presets(&mut self, ui: &mut egui::Ui, presets: &mut Vec<LightPreset2>) -> bool {
        let Some(board) = self.snap.as_ref().map(|s| s.board.name) else { return false };
        let idx: Vec<usize> = presets.iter().enumerate().filter(|(_, p)| p.board == board).map(|(i, _)| i).collect();
        let names: Vec<String> = idx.iter().map(|&i| presets[i].name.clone()).collect();
        let fields = self.light_fields();
        let custom = func::get(&self.func, func::LIGHT_EFFECT) == 0;
        let active = idx.iter().position(|&i| presets[i].fields == fields && (!custom || presets[i].colors == self.colors));
        let Some(action) = theme::presets_row(ui, &names, active, &mut self.preset_name) else { return false };
        match action {
            PresetAction::Apply(n) => {
                let p = presets[idx[n]].clone();
                self.apply_light_preset(&p);
                self.set_status(format!("Lighting preset '{}' applied", p.name), false);
                return false;
            }
            PresetAction::Save(name) => {
                let p = LightPreset2 { name: name.clone(), board: board.to_string(), fields, colors: self.colors.clone() };
                match presets.iter_mut().find(|q| q.board == board && q.name == name) {
                    Some(q) => *q = p,
                    None => presets.push(p),
                }
                self.set_status(format!("Lighting preset '{name}' saved"), false);
            }
            PresetAction::Replace(n) => {
                let p = &mut presets[idx[n]];
                p.fields = fields;
                p.colors = self.colors.clone();
                self.set_status(format!("Lighting preset '{}' replaced with the current lighting", names[n]), false);
            }
            PresetAction::Delete(n) => {
                presets.remove(idx[n]);
                self.set_status(format!("Lighting preset '{}' deleted", names[n]), false);
            }
        }
        true
    }

    /// Everything on the keyboard pages, as shown now (unsaved edits included).
    pub fn export_backup(&self) -> Option<backup::Gen2> {
        let s = self.snap.as_ref()?;
        Some(backup::Gen2 {
            board: s.board.name.to_string(),
            keys: self
                .triggers
                .iter()
                .map(|t| backup::Gen2Key {
                    actuation: t.actuation_mm(),
                    mode: t.mode() as u8,
                    press: t.press_mm(),
                    release: t.release_mm(),
                    top_dz: t.top_dz_mm(),
                    bottom_dz: t.bottom_dz_mm(),
                    priority: t.priority(),
                })
                .collect(),
            keymap: self.keymap.iter().map(|l| l.iter().map(|a| [a.kind, a.code1, a.code2]).collect()).collect(),
            settings: BACKUP_FIELDS.iter().map(|(n, f)| (n.to_string(), func::get(&self.func, *f))).collect(),
            colors: self.colors.clone(),
            mt: self.mt.clone(),
            tgl: self.tgl.clone(),
            dks: self.dks.clone(),
            macros: gen2::encode_macros(&self.macros).unwrap_or_default(),
        })
    }

    /// Puts a back-up's values in place as unsaved edits (Save to keyboard writes them).
    /// Values are clamped to the page ranges; key actions Kraken doesn't offer go back
    /// to factory. Returns notes about what was changed.
    pub fn import_backup(&mut self, g: &backup::Gen2) -> Result<Vec<String>, String> {
        let Some(s) = self.snap.as_ref() else { return Err("Connect the keyboard first.".into()) };
        // A file from the official driver doesn't name its keyboard; the layout check below still applies.
        if g.board != s.board.name && g.board != backup::OFFICIAL_BOARD {
            return Err(format!("The keyboard settings are for {}, not the {}.", g.board, s.board.name));
        }
        if g.keys.len() != self.triggers.len() || g.keymap.len() != self.keymap.len() || g.keymap.iter().zip(&self.keymap).any(|(a, b)| a.len() != b.len()) {
            return Err("The keyboard settings in the file don't match this keyboard's layout.".into());
        }
        let factory = s.factory.clone();
        let current = s.keymap.clone();
        // The settings may come from another profile: its Fn keys must open this one's layers.
        let profile = s.profile;
        let mut g = g.clone();
        gen2::tables_for_profile(&mut g.mt, &mut g.tgl, &mut g.dks, profile);
        for v in g.keymap.iter_mut().flatten() {
            let a = Action { kind: v[0], code1: v[1], code2: v[2] }.for_profile(profile);
            *v = [a.kind, a.code1, a.code2];
        }
        let g = &g;
        let mut notes = Vec::new();
        let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });

        // Travel: only the values the Performance page edits; switch type and precision stay.
        for (t, k) in self.triggers.iter_mut().zip(&g.keys) {
            t.set_mode(match k.mode {
                1 => RtMode::On,
                2 => RtMode::Continuous,
                _ => RtMode::Off,
            });
            let fit = |v: f32, (lo, hi): (f32, f32)| v.is_finite().then(|| v.clamp(lo, hi.max(lo)));
            if let Some(v) = fit(k.actuation, (gen2::ACTUATION_MM.0, gen2::max_actuation_mm(t).min(gen2::ACTUATION_MM.1))) {
                t.set_actuation_mm(v);
            }
            if let Some(v) = fit(k.press, gen2::RT_MM) {
                t.set_press_mm(v);
            }
            if let Some(v) = fit(k.release, gen2::RT_MM) {
                t.set_release_mm(v);
            }
            if let Some(v) = fit(k.top_dz, gen2::DEADZONE_MM) {
                t.set_top_dz_mm(v);
            }
            if let Some(v) = fit(k.bottom_dz, gen2::DEADZONE_MM) {
                t.set_bottom_dz_mm(v);
            }
            t.set_priority(k.priority.min(2));
        }

        // Keymap: picker actions, shortcuts, factory actions, and advanced keys whose table entries hold such actions.
        let picker: Vec<Action> = gen2::picker().iter().flat_map(|(_, items)| items.iter().map(|i| i.action.for_profile(profile))).collect();
        let safe = |a: &Action| *a == Action::default() || picker.contains(a) || a.as_shortcut().is_some() || (factory.iter().any(|l| l.contains(a)) && !a.is_keyboard_reset());
        let mt_ok = g.mt.len() == gen2::MT_LEN;
        let tgl_ok = g.tgl.len() == gen2::TGL_LEN;
        // Back-ups from before v0.13 carry no DKS table: those keys stay as they are.
        let dks_ok = g.dks.len() == gen2::DKS_LEN;
        // Macros: only when the file has them and this keyboard's macro block is readable.
        let macros_in = (g.macros.len() >= gen2::MACRO_HEADER && g.macros.len() <= gen2::MACRO_LEN && !self.macros.is_empty()).then(|| {
            let layers: Vec<Vec<Action>> = g.keymap.iter().map(|l| l.iter().map(|v| Action { kind: v[0], code1: v[1], code2: v[2] }).collect()).collect();
            let mut block = g.macros.clone();
            block.resize(gen2::MACRO_LEN, 0);
            gen2::parse_macros(&block, &gen2::macros_bound(&layers))
        });
        let (mut reset, mut dks) = (0, 0);
        for (l, layer) in g.keymap.iter().enumerate() {
            for (i, v) in layer.iter().enumerate() {
                let a = Action { kind: v[0], code1: v[1], code2: v[2] };
                let cur = current.get(l).and_then(|x| x.get(i)).copied().unwrap_or_default();
                let fac = factory.get(l).and_then(|x| x.get(i)).copied().unwrap_or_default();
                let e = a.code1 as usize;
                let ok = match a.kind {
                    gen2::kind::DKS if dks_ok => e < gen2::ADV_ENTRIES && gen2::dks_actions(&g.dks, e).iter().all(safe),
                    // No DKS table in the file: keep what the keyboard has.
                    gen2::kind::DKS => {
                        if a != cur {
                            dks += 1;
                        }
                        self.keymap[l][i] = cur;
                        continue;
                    }
                    gen2::kind::MT | gen2::kind::SOCD | gen2::kind::RS | gen2::kind::OKS => {
                        mt_ok && 6 * e + 6 <= g.mt.len() && {
                            let (x, y) = gen2::mt_entry(&g.mt, e);
                            safe(&x) && safe(&y)
                        }
                    }
                    gen2::kind::TGL => tgl_ok && 3 * e + 3 <= g.tgl.len() && safe(&gen2::tgl_entry(&g.tgl, e)),
                    gen2::kind::MACRO => a.code2 == 1 && macros_in.as_ref().is_some_and(|m| m.get(e).is_some_and(|v| !v.is_empty())),
                    // The keyboard's reset is only accepted where the factory put it.
                    _ => a == fac || safe(&a),
                };
                self.keymap[l][i] = if ok {
                    a
                } else {
                    reset += 1;
                    fac
                };
            }
        }
        if mt_ok {
            self.mt = g.mt.clone();
        }
        if tgl_ok {
            self.tgl = g.tgl.clone();
        }
        if dks_ok {
            self.dks = g.dks.clone();
        }
        if let Some(m) = macros_in {
            self.macros = m;
            self.macro_edit = None;
        }
        if reset > 0 {
            notes.push(format!("{} not offered by Kraken, set back to factory", plural(reset, "key action", "key actions")));
        }
        if dks > 0 {
            notes.push(format!("{} left unchanged (this back-up has no DKS data)", plural(dks, "DKS key", "DKS keys")));
        }

        // Keyboard settings and lighting.
        let mut bad = 0;
        for (name, field) in BACKUP_FIELDS {
            if let Some(&v) = g.settings.get(*name) {
                if backup_value_ok(*field, v) || v == func::get(&self.func, *field) {
                    func::set(&mut self.func, *field, v);
                } else {
                    bad += 1;
                }
            }
        }
        if bad > 0 {
            notes.push(format!("{} not recognised, left unchanged", plural(bad, "setting", "settings")));
        }
        let b = func::get(&self.func, func::LIGHT_BRIGHTNESS);
        if b > 0 {
            self.last_brightness = b;
        }
        if g.colors.is_empty() {
            // No key colours in the file (official driver export): keep them.
        } else if g.colors.len() == self.colors.len() {
            if g.colors != self.colors {
                let before = std::mem::replace(&mut self.colors, g.colors.clone());
                self.color_undo.push(before);
            }
        } else {
            notes.push("key colours are for a different layout, left unchanged".into());
        }
        Ok(notes)
    }

    /// Puts a preset's effect fields and key colours in place; `live_lighting` writes them.
    fn apply_light_preset(&mut self, p: &LightPreset2) {
        if p.fields.len() == LIGHTING.len() || p.fields.len() + 1 == LIGHTING.len() {
            for (f, v) in LIGHTING.iter().zip(&p.fields) {
                func::set(&mut self.func, *f, *v);
            }
            let b = func::get(&self.func, func::LIGHT_BRIGHTNESS);
            if b > 0 {
                self.last_brightness = b;
            }
        }
        if p.colors.len() == self.colors.len() && p.colors != self.colors {
            let before = std::mem::replace(&mut self.colors, p.colors.clone());
            self.color_undo.push(before);
            if self.color_undo.len() > 30 {
                self.color_undo.remove(0);
            }
        }
        self.light_due = Some(Instant::now());
    }

    fn key_action(&self, layer: usize, i: usize) -> Option<Action> {
        let slot = self.slots.get(i).copied().flatten()? as usize;
        self.keymap.get(layer)?.get(slot).copied()
    }

    fn factory_action(&self, layer: usize, i: usize) -> Option<Action> {
        let slot = self.slots.get(i).copied().flatten()? as usize;
        self.snap.as_ref()?.factory.get(layer)?.get(slot).copied()
    }

    /// What a key normally types: its Main-layer action, or for advanced
    /// keys (types 144..149) the factory action.
    fn base_action(&self, slot: usize) -> Action {
        self.base_action_in(0, slot)
    }

    /// What a key does on `layer` when it isn't an advanced key: its own action
    /// there, or (empty / advanced / FN key) the factory Main action, which is
    /// what the official driver uses for advanced keys on every layer.
    fn base_action_in(&self, layer: usize, slot: usize) -> Action {
        let a = self.keymap.get(layer).and_then(|l| l.get(slot)).copied().unwrap_or_default();
        let plain = a.kind != 0 && a.kind != gen2::kind::FUNCTION && !(gen2::kind::DKS..=gen2::kind::OKS).contains(&a.kind);
        if plain {
            a
        } else {
            self.snap.as_ref().and_then(|s| s.factory[0].get(slot)).copied().unwrap_or_default()
        }
    }

    /// Advanced-key / macro tag of a key on the layer the page shows.
    fn advanced_tag(&self, slot: usize) -> Option<&'static str> {
        match self.keymap.get(self.layer)?.get(slot)?.kind {
            gen2::kind::DKS => Some("DKS"),
            gen2::kind::TGL => Some("TGL"),
            gen2::kind::MT => Some("MT"),
            gen2::kind::RS => Some("RS"),
            gen2::kind::SOCD => Some("SOCD"),
            gen2::kind::OKS => Some("OKS"),
            gen2::kind::MACRO => Some("MACRO"),
            _ => None,
        }
    }

    /// Line under the keyboard explaining what the keys show on this page.
    fn keyboard_legend(&self) -> Option<&'static str> {
        match self.tab {
            Tab::Performance if self.checking() => Some("The number is how far a key went down, in mm. Outlined keys are done; a word on a key says what is wrong."),
            Tab::Performance if self.live_depth => Some("Live key depth: the shading shows how far each key is pressed and changes colour past its actuation point (the line across the key)."),
            Tab::Performance => Some("Big number: actuation point in mm. Small pair: Rapid Trigger press and release sensitivity (C = continuous). Drag a box or Ctrl+click to select more keys."),
            Tab::Keymap if self.has_knob() => Some("Keys show what they send on this layer. Outlined keys differ from the factory layout. Click the knob's left, middle or right part for turning and pressing."),
            Tab::Keymap => Some("Keys show what they send on this layer. Outlined keys differ from the factory layout."),
            Tab::Advanced => Some("Outlined keys are advanced keys or macro keys on the layer chosen below; the tag says which kind."),
            _ => None,
        }
    }

    fn keyboard(&mut self, ui: &mut egui::Ui) {
        let live_view = self.live_view();
        let live_now = Instant::now();
        let unit = theme::key_unit(ui);
        let rows = self.layout.iter().map(|k| k.y + k.h).fold(0.0, f32::max);
        let size = Vec2::new(16.25 * unit, (rows + 0.2) * unit);
        let checking = self.checking();
        let drag_select = self.tab == Tab::Performance && !checking;
        let (resp, painter) = ui.allocate_painter(size, if drag_select { Sense::click_and_drag() } else { Sense::click() });
        theme::plate(&painter, resp.rect);
        let origin = resp.rect.min;
        let gap = (unit * 0.06).max(2.0);
        let additive = ui.input(|i| i.modifiers.ctrl || i.modifiers.command || i.modifiers.shift);
        let key_rect = |k: &gen2::LayoutKey| {
            Rect::from_min_size(origin + Vec2::new(k.x * unit + gap / 2.0, k.y * unit + gap / 2.0), Vec2::new(k.w * unit - gap, k.h * unit - gap))
        };
        // Keys inside a dragged box (Performance): shown selected while dragging,
        // selected on release (added to the selection with Ctrl / Shift).
        let marquee = drag_select.then(|| theme::marquee(ui, &resp)).flatten();
        let boxed: BTreeSet<usize> = marquee.map_or_else(BTreeSet::new, |(m, _)| {
            (0..self.layout.len()).filter(|&i| self.slots[i].is_some() && key_rect(&self.layout[i]).intersects(m)).collect()
        });
        let (small, big, tiny) = (theme::key_font(unit, 0.22, 9.0, 13.0), theme::key_font(unit, 0.26, 10.0, 15.0), theme::key_font(unit, 0.16, 8.0, 11.0));
        let teal = pal().key_tag;
        let mut clicked = None;
        let mut right_clicked = None;
        let mut rects = Vec::with_capacity(self.layout.len());
        for (i, k) in self.layout.iter().enumerate() {
            let rect = key_rect(k);
            rects.push(rect);
            let slot = self.slots.get(i).copied().flatten().map(|s| s as usize);
            let r = ui.interact(rect, ui.id().with(("g2key", i)), if slot.is_some() { Sense::click() } else { Sense::hover() });
            if r.clicked() {
                clicked = Some(i);
            }
            if r.secondary_clicked() {
                right_clicked = Some(i);
            }
            let selected = match self.tab {
                Tab::Advanced => self.draft_keys().contains(&i),
                Tab::Lighting | Tab::Profiles | Tab::Settings => false,
                Tab::Performance if checking => false,
                Tab::Performance if marquee.is_some() => boxed.contains(&i) || (additive && self.selected.contains(&i)),
                _ => self.knob_sel.is_none() && self.selected.contains(&i),
            };
            let key_color = match (self.tab == Tab::Lighting, live_view) {
                (true, false) => slot.and_then(|s| self.colors.get(s)).map(|c| Color32::from_rgb(c[0], c[1], c[2])),
                (true, true) => slot.and_then(|s| self.led_rgb(s, live_now)).map(|c| Color32::from_rgb(c[0], c[1], c[2])),
                _ => None,
            };
            let tag = slot.and_then(|s| self.advanced_tag(s));
            // Outline = advanced key (Advanced) or changed from the factory (Keymap):
            // a cue that doesn't rely on colour.
            let changed = self.tab == Tab::Keymap && self.factory_action(self.layer, i).is_some_and(|f| f != self.key_action(self.layer, i).unwrap_or_default());
            let edge = ((tag.is_some() && self.tab == Tab::Advanced) || changed).then_some(teal);
            let state = slot.filter(|_| checking).and_then(|s| Some((s, self.check.as_ref()?.state(s, self.triggers.get(s)?.switch_travel_mm(), live_now))));
            let (edge, problem) = state.map_or((edge, None), |(_, s)| crate::keycheck::mark(s));
            let cap = Cap { fill: key_color, selected, hovered: r.hovered(), edge, empty: slot.is_none() };
            // Text goes on the top face.
            let rect = theme::keycap(&painter, rect, cap);
            let pad = unit * 0.06;
            let max_w = rect.width() - 2.0 * pad;
            let label_layer = if self.tab == Tab::Advanced { self.layer } else { 0 };
            // A key that sends a shortcut keeps its printed name here; the Keymap page shows the shortcut.
            let base = slot.map(|s| self.base_action_in(label_layer, s)).filter(|a| a.as_shortcut().is_none());
            let label = base.map(|a| gen2::label(&a)).filter(|s| !s.is_empty()).unwrap_or_else(|| k.name.clone());
            let top_left = rect.left_top() + Vec2::splat(pad);
            match self.tab {
                Tab::Performance if checking => {
                    let Some((s, t)) = slot.and_then(|s| self.triggers.get(s).map(|t| (s, t))) else { continue };
                    let (full, deepest) = (t.switch_travel_mm(), self.check.as_ref().map_or(0.0, |c| c.deepest(s)));
                    theme::depth_overlay_to(&painter, rect, self.depth[s], t.actuation_mm(), full);
                    let ink = if deepest > 0.0 { pal().key_legend } else { pal().muted };
                    fit_text(&painter, top_left, Align2::LEFT_TOP, &label, max_w, small, ink);
                    if deepest > 0.0 {
                        let color = if problem.is_some() { pal().unsaved } else { pal().text };
                        let value = painter.text(rect.left_bottom() + Vec2::new(pad, -pad), Align2::LEFT_BOTTOM, format!("{deepest:.2}"), FontId::proportional(big), color);
                        if let Some(word) = problem {
                            painter.text(egui::pos2(rect.right() - pad, value.top()), Align2::RIGHT_BOTTOM, word, FontId::proportional(tiny), color);
                        }
                        let _ = r.clone().on_hover_text(format!("{label}: went down {deepest:.2} of {full:.2} mm"));
                    }
                }
                Tab::Performance => {
                    if let Some((s, t)) = slot.and_then(|s| self.triggers.get(s).map(|t| (s, t))).filter(|_| self.live_depth) {
                        theme::depth_overlay_to(&painter, rect, self.depth.get(s).copied().unwrap_or(0.0), t.actuation_mm(), t.switch_travel_mm());
                    }
                    let name = fit_text(&painter, top_left, Align2::LEFT_TOP, &label, max_w, small, pal().key_legend);
                    if let Some(t) = slot.and_then(|s| self.triggers.get(s)) {
                        let ap = t.actuation_mm();
                        let value = painter.text(rect.left_bottom() + Vec2::new(pad, -pad), Align2::LEFT_BOTTOM, format!("{ap:.2}"), FontId::proportional(big), ap_color(ap));
                        let tip = if t.mode() != RtMode::Off {
                            let c = if t.mode() == RtMode::Continuous { "C" } else { "" };
                            // Press / release between name and value, only where it fits; the tooltip has all values.
                            let space = Rect::from_x_y_ranges(name.left()..=rect.right() - pad, name.bottom() + 1.0..=value.top() - 1.0);
                            let text = format!("{} {}{c}", theme::mm(t.press_mm()), theme::mm(t.release_mm()));
                            theme::key_text_if_fits(&painter, space, text, FontId::proportional(tiny), pal().muted);
                            let mode = if t.mode() == RtMode::Continuous { "continuous Rapid Trigger" } else { "Rapid Trigger" };
                            format!("{label}: actuation {} mm, {mode} press {}, release {}", theme::mm(ap), theme::mm(t.press_mm()), theme::mm(t.release_mm()))
                        } else {
                            format!("{label}: actuation {} mm", theme::mm(ap))
                        };
                        let _ = r.clone().on_hover_text(tip);
                    }
                }
                Tab::Keymap => {
                    let a = self.key_action(self.layer, i).unwrap_or_default();
                    let changed = self.factory_action(self.layer, i).is_some_and(|f| f != a);
                    let (text, name) = match (cap_text(&a), gen2::label(&a)) {
                        (t, _) if t.is_empty() => ("—".to_string(), "nothing".to_string()),
                        t => t,
                    };
                    let color = if changed { pal().key_tag } else { pal().text };
                    if let Some((mods, key)) = a.as_shortcut() {
                        // Modifiers above the key: a third line (the printed name) doesn't fit
                        // on a 1u key, so that is in the tooltip and the editor title only.
                        let mods = gen2::label(&gen2::shortcut(mods, 0));
                        let key = gen2::label(&gen2::shortcut(0, key));
                        fit_text(&painter, rect.center() + Vec2::new(0.0, 1.0), Align2::CENTER_BOTTOM, &mods, max_w + pad, small, color);
                        fit_text(&painter, rect.center() - Vec2::new(0.0, 1.0), Align2::CENTER_TOP, &key, max_w, big, color);
                    } else {
                        fit_text(&painter, top_left, Align2::LEFT_TOP, &k.name, max_w, small, pal().muted);
                        fit_text(&painter, rect.center() + Vec2::new(0.0, unit * 0.12), Align2::CENTER_CENTER, &text, max_w, big, color);
                    }
                    if slot.is_some() {
                        let _ = r.clone().on_hover_text(format!("{} sends {name}", k.name));
                    }
                }
                Tab::Advanced => {
                    fit_text(&painter, top_left, Align2::LEFT_TOP, &label, max_w, small, pal().key_legend);
                    if let Some(t) = tag {
                        painter.text(rect.left_bottom() + Vec2::new(pad, -pad), Align2::LEFT_BOTTOM, t, FontId::proportional(tiny), teal);
                    }
                }
                Tab::Lighting => {
                    let ink = key_color.map_or(pal().key_legend, theme::ink_on);
                    fit_text(&painter, top_left, Align2::LEFT_TOP, &label, max_w, small, ink);
                }
                Tab::Profiles | Tab::Settings => {}
            }
        }

        // Knob (top right, boards with knob remapping): press in the middle, turn left / right on the sides.
        let center = origin + Vec2::new(15.5 * unit, 0.5 * unit);
        let radius = unit * 0.42;
        let knob_rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
        let has_knob = self.has_knob();
        let kr = has_knob.then(|| ui.interact(knob_rect, ui.id().with("g2knob"), Sense::click()));
        let knob_clicked = kr.as_ref().is_some_and(|r| r.clicked());
        if let Some(kr) = &kr {
            painter.circle(center, radius, if kr.hovered() { pal().key_hover } else { pal().key_skirt }, Stroke::new(2.0_f32, pal().key_top));
        }
        if let Some(kr) = kr.as_ref().filter(|_| self.tab == Tab::Keymap) {
            for (zone, dx) in [(1usize, -0.62), (0, 0.0), (2, 0.62)] {
                let on = self.knob_sel == Some(zone);
                let p = center + Vec2::new(dx * radius, 0.0);
                if on {
                    painter.circle_filled(p, radius * 0.32, pal().accent);
                }
                let t = ["P", "L", "R"][zone];
                painter.text(p, Align2::CENTER_CENTER, t, FontId::proportional(tiny), if on { pal().on_accent } else { pal().muted });
            }
            if kr.clicked() {
                let dx = kr.interact_pointer_pos().map_or(0.0, |p| p.x - center.x);
                self.knob_sel = Some(if dx < -radius / 3.0 {
                    1
                } else if dx > radius / 3.0 {
                    2
                } else {
                    0
                });
                self.selected.clear();
            }
        }

        if let Some((m, done)) = marquee {
            theme::paint_marquee(&painter, m);
            if done {
                if !additive {
                    self.selected.clear();
                }
                self.selected.extend(boxed);
            }
        }
        match self.tab {
            Tab::Lighting if live_view => {} // live view: nothing to edit on the keys
            Tab::Lighting => {
                // Brush: press and drag across keys to paint, right-click picks a key's colour.
                if let Some(s) = right_clicked.and_then(|i| self.slots[i]) {
                    self.paint = self.colors[s as usize];
                }
                self.paint_stroke(ui, resp.rect, &rects, unit);
            }
            Tab::Keymap => {
                if let Some(i) = clicked {
                    self.knob_sel = None;
                    let only = self.selected.len() == 1 && self.selected.contains(&i);
                    self.selected.clear();
                    if !only {
                        self.selected.insert(i);
                    }
                } else if resp.clicked() && !knob_clicked {
                    self.selected.clear();
                    self.knob_sel = None;
                }
            }
            Tab::Advanced => {
                if let Some(i) = clicked {
                    self.draft_pick(i);
                }
            }
            Tab::Performance if checking => {}
            Tab::Performance => match clicked {
                Some(i) if additive => {
                    if !self.selected.remove(&i) {
                        self.selected.insert(i);
                    }
                }
                Some(i) => {
                    let only = self.selected.len() == 1 && self.selected.contains(&i);
                    self.selected.clear();
                    if !only {
                        self.selected.insert(i);
                    }
                }
                None if resp.clicked() && !additive => self.selected.clear(),
                None => {}
            },
            Tab::Profiles | Tab::Settings => {}
        }
    }

    /// Custom-lighting brush. A stroke starts with a primary press on the
    /// keyboard (not under a popup) and paints every key the pointer crosses
    /// until release; one stroke = one undo step = one live write.
    fn paint_stroke(&mut self, ui: &egui::Ui, area: Rect, rects: &[Rect], unit: f32) {
        let (pos, down, pressed) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.pointer.primary_pressed()));
        if self.painting.is_none() && pressed && ui.rect_contains_pointer(area) {
            self.color_undo.push(self.colors.clone());
            if self.color_undo.len() > 30 {
                self.color_undo.remove(0);
            }
            self.painting = pos;
        }
        let Some(prev) = self.painting else { return };
        if let Some(p) = pos {
            // Sample the segment so fast drags don't skip keys.
            let steps = ((p - prev).length() / (unit * 0.2)).ceil().max(1.0) as usize;
            let mut changed = false;
            for n in 0..=steps {
                let q = prev + (p - prev) * (n as f32 / steps as f32);
                let slot = rects.iter().position(|r| r.contains(q)).and_then(|i| self.slots.get(i).copied().flatten());
                if let Some(c) = slot.and_then(|s| self.colors.get_mut(s as usize)) {
                    if *c != self.paint {
                        *c = self.paint;
                        changed = true;
                    }
                }
            }
            if changed {
                self.light_due = Some(Instant::now());
            }
            self.painting = Some(p);
        }
        if !down {
            self.painting = None;
            if self.color_undo.last() == Some(&self.colors) {
                self.color_undo.pop();
            }
        }
    }

    fn selected_slots(&self) -> Vec<usize> {
        self.selected.iter().filter_map(|i| self.slots.get(*i).copied().flatten()).map(|s| s as usize).collect()
    }

    /// Performance page: "Selected keys" and "Whole keyboard" cards, side by side
    /// when there is room (same layout as the original A75 boards).
    fn performance(&mut self, ui: &mut egui::Ui) {
        if let Some(report) = self.check_report() {
            // A key that stays down is only noticed after a while without reports.
            ui.ctx().request_repaint_after(Duration::from_millis(500));
            let mut click = Click::None;
            theme::card(ui, |ui| click = crate::keycheck::card(ui, &report));
            match click {
                Click::None => {}
                Click::Again => self.check_clicked(),
                Click::Done => self.end_check(),
            }
            return;
        }
        if ui.available_width() > 860.0 {
            ui.columns(2, |c| {
                theme::card(&mut c[0], |ui| self.travel_card(ui));
                theme::card(&mut c[1], |ui| self.whole_keyboard_card(ui));
            });
        } else {
            theme::card(ui, |ui| self.travel_card(ui));
            theme::card(ui, |ui| self.whole_keyboard_card(ui));
        }
    }

    fn travel_card(&mut self, ui: &mut egui::Ui) {
        theme::section_with(ui, "Selected keys", |ui| {
            if ui.button("None").clicked() {
                self.selected.clear();
            }
            if ui.button("WASD").clicked() {
                self.selected = self.layout.iter().enumerate().filter(|(_, k)| matches!(k.name.as_str(), "W" | "A" | "S" | "D")).map(|(i, _)| i).collect();
            }
            if ui.button("All").clicked() {
                self.selected = (0..self.layout.len()).filter(|i| self.slots[*i].is_some()).collect();
            }
        });
        let sel = self.selected_slots();
        if sel.is_empty() {
            theme::help(ui, "Click a key on the keyboard to change it, or drag a box around several. Ctrl+click adds more keys.");
            return;
        }
        let first = self.triggers[sel[0]];
        let names: Vec<&str> = self.selected.iter().filter(|&&i| self.slots[i].is_some()).take(6).map(|&i| self.layout[i].name.as_str()).collect();
        let more = sel.len().saturating_sub(names.len());
        let list = if more > 0 { format!("{} and {more} more", names.join(", ")) } else { names.join(", ") };
        theme::help(ui, format!("{list}. Ctrl+click adds more keys."));
        ui.separator();

        let mut mode = first.mode();
        let mode_label = if sel.iter().any(|&s| self.triggers[s].mode() != mode) { "Rapid Trigger (mixed)" } else { "Rapid Trigger" };
        theme::setting(ui, mode_label, "Resets a key as soon as it starts rising, so you can press again without letting go fully.", |ui| {
            for (m, name) in [(RtMode::Off, "Off"), (RtMode::On, "On"), (RtMode::Continuous, "Continuous")] {
                let r = ui.selectable_value(&mut mode, m, name);
                let r = if m == RtMode::Continuous { r.on_hover_text("The official driver's continuous Rapid Trigger mode.") } else { r };
                if r.changed() {
                    for &s in &sel {
                        self.triggers[s].set_mode(mode);
                    }
                }
            }
        });

        ui.spacing_mut().slider_width = theme::setting_slider_width(ui);
        let travel = sel.iter().map(|&s| self.triggers[s].switch_travel_mm()).fold(gen2::RT_MM.1, f32::min);
        let rt_mm = (gen2::RT_MM.0, travel);
        let max_ap = sel.iter().map(|&s| gen2::max_actuation_mm(&self.triggers[s])).fold(gen2::ACTUATION_MM.1, f32::min);
        let rt = mode != RtMode::Off;
        type Row = (&'static str, &'static str, fn(&Trigger) -> f32, fn(&mut Trigger, f32), (f32, f32), bool);
        let rows: [Row; 5] = [
            (
                "Actuation point",
                "How far down the key goes before it registers. Lower is faster; higher avoids accidental presses.",
                Trigger::actuation_mm,
                Trigger::set_actuation_mm,
                (gen2::ACTUATION_MM.0, max_ap),
                true,
            ),
            ("Press sensitivity", "Rapid Trigger: how far you press again to re-trigger the key.", Trigger::press_mm, Trigger::set_press_mm, rt_mm, rt),
            ("Release sensitivity", "Rapid Trigger: how far the key rises before it resets.", Trigger::release_mm, Trigger::set_release_mm, rt_mm, rt),
            ("Top dead zone", "Travel at the top of the press that is ignored.", Trigger::top_dz_mm, Trigger::set_top_dz_mm, gen2::DEADZONE_MM, true),
            (
                "Bottom dead zone",
                "Travel at the bottom that is ignored. The actuation point stays above it.",
                Trigger::bottom_dz_mm,
                Trigger::set_bottom_dz_mm,
                gen2::DEADZONE_MM,
                true,
            ),
        ];
        let mut edited = false;
        for (name, help, get, set, (lo, hi), enabled) in rows {
            let mut v = get(&first);
            let mixed = sel.iter().any(|&s| (get(&self.triggers[s]) - v).abs() > 0.004);
            let label = if mixed { format!("{name} (mixed)") } else { name.to_string() };
            ui.add_enabled_ui(enabled, |ui| {
                theme::setting(ui, &label, help, |ui| {
                    let r = ui.add(egui::Slider::new(&mut v, lo..=hi.max(lo)).step_by(0.01).fixed_decimals(2).suffix(" mm"));
                    if r.changed() {
                        edited = true;
                        for &s in &sel {
                            set(&mut self.triggers[s], v);
                        }
                    }
                });
            });
        }
        if !rt {
            theme::help(ui, "Rapid Trigger is off, so the two sensitivity values are not used.");
        }
        let types: BTreeSet<u8> = sel.iter().map(|&s| self.triggers[s].switch_type()).collect();
        let name = |t: u8| gen2::SWITCHES.get(t as usize).map_or(format!("Type {t}"), |s| format!("{} ({:.1} mm)", s.0, f32::from(s.1) / 100.0));
        theme::setting(ui, "Switch type", "The switch fitted under these keys; it sets how far they can travel. After swapping switches, also calibrate the keyboard in the official driver.", |ui| {
            let cur = if types.len() == 1 { name(first.switch_type()) } else { "Mixed".to_string() };
            egui::ComboBox::from_id_salt("g2_switch").selected_text(cur).show_ui(ui, |ui| {
                for t in 0..gen2::SWITCHES.len() as u8 {
                    if ui.selectable_label(types.len() == 1 && types.contains(&t), name(t)).clicked() {
                        for &s in &sel {
                            self.triggers[s].set_switch_type(t);
                        }
                    }
                }
            });
        });
        // Keep actuation inside travel minus bottom dead zone (only after an edit,
        // so selecting a key never changes it by itself).
        for &s in sel.iter().filter(|_| edited) {
            let m = gen2::max_actuation_mm(&self.triggers[s]);
            if self.triggers[s].actuation_mm() > m + 0.001 {
                self.triggers[s].set_actuation_mm(m);
            }
        }
    }

    fn whole_keyboard_card(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "Whole keyboard");
        theme::help(ui, "These apply to every key. Saved with Save to keyboard.");
        ui.separator();
        func_combo(
            ui,
            &mut self.func,
            func::DEBOUNCE,
            func::DEBOUNCE_LEVELS,
            ("g2_debounce", "Anti-shake level", "Debounce: a higher level filters out more flicker in a key's signal."),
        );
        func_switch(ui, &mut self.func, func::ADAPTIVE, "Adaptive Stable", "Helps switches that disconnect or don't trigger because of tolerances.");
        func_switch(
            ui,
            &mut self.func,
            func::BOTTOM,
            "Hold at the bottom",
            "Should keep a key pressed while it is all the way down. Hidden in the official driver and not confirmed yet.",
        );
        ui.separator();
        theme::switch_row(
            ui,
            &mut self.live_depth,
            "Show live key depth",
            "Press keys on your keyboard to see how far each one goes down. The shading changes colour once a key passes its actuation point (the line across it).",
        );
        theme::setting(ui, "Key check", "Press every key once to find keys that don't go all the way down or stay slightly pressed.", |ui| {
            if ui.button("Start check").clicked() {
                self.check_clicked();
            }
        });
    }

    /// What the Fn layers of this profile do beyond the Main layer, in keyboard order.
    /// Layers that no key on Main opens are left out.
    fn fn_shortcuts(&self) -> Vec<FnShortcut> {
        let mut out = Vec::new();
        let Some(factory) = self.snap.as_ref().and_then(|s| s.factory.first()) else { return out };
        let Some(main) = self.keymap.first() else { return out };
        let keys = || self.layout.iter().zip(&self.slots).filter_map(|(k, s)| Some((k, (*s)? as usize)));
        for (layer, map) in self.keymap.iter().enumerate().skip(1) {
            let open = gen2::fn_key(self.profile_index(), layer as u8);
            let Some((hold, _)) = keys().find(|(_, s)| main.get(*s) == Some(&open)) else { continue };
            for (k, slot) in keys() {
                let Some(&action) = map.get(slot) else { continue };
                let plain = action == Action::default() || Some(&action) == main.get(slot) || Some(&action) == factory.get(slot);
                if !plain && action.fn_layer().is_none() {
                    out.push(FnShortcut { hold: hold.name.clone(), key: k.name.clone(), action, layer, slot });
                }
            }
        }
        out
    }

    fn fn_shortcuts_card(&mut self, ui: &mut egui::Ui, list: &[FnShortcut]) {
        theme::section(ui, "Shortcuts on the FN layers");
        theme::help(ui, "Read from your keyboard, for this profile. Click one to change it.");
        ui.add_space(4.0);
        let text = |c: &FnShortcut| match gen2::label(&c.action) {
            t if t.is_empty() => format!("{} + {}", c.hold, c.key),
            t => format!("{} + {}:  {t}", c.hold, c.key),
        };
        ui.horizontal_wrapped(|ui| {
            for c in list.iter().filter(|c| !c.action.is_keyboard_reset()) {
                let mut r = ui.button(text(c));
                if let Some(help) = function_tip(&c.action) {
                    r = r.on_hover_text(help);
                }
                if r.clicked() {
                    self.layer = c.layer;
                    self.knob_sel = None;
                    self.selected = self.slots.iter().position(|s| *s == Some(c.slot as u8)).into_iter().collect();
                }
            }
        });
        for c in list.iter().filter(|c| c.action.is_keyboard_reset()) {
            ui.add_space(4.0);
            ui.separator();
            let name = format!("{} + {} resets the keyboard", c.hold, c.key);
            let help = "Built into the keyboard: a factory reset of the settings stored on it. Remove the shortcut to rule out pressing it by accident. Each profile has its own.";
            theme::setting(ui, &name, help, |ui| {
                let tip = "Clears this key on its FN layer. Save to keyboard writes it; Reset to factory on that layer brings it back.";
                if ui.button("Remove shortcut").on_hover_text(tip).clicked() {
                    self.keymap[c.layer][c.slot] = Action::default();
                }
            });
        }
    }

    fn keymap_editor(&mut self, ui: &mut egui::Ui) {
        let main = func::main_layer(&self.func);
        if main != 0 {
            let profile = self.profile_index();
            let name = LAYERS[main as usize];
            theme::setting(ui, "macOS mode is on", &format!("The keyboard uses {name} as its main layer instead of Main."), |ui| {
                if ui.button("Use Main").on_hover_text("Back to Windows mode. Save to keyboard writes it.").clicked() {
                    func::set(&mut self.func, func::BASE_LAYER, 4 * profile);
                }
            });
            ui.separator();
        }
        let layer_name = LAYERS[self.layer];
        theme::setting(ui, "Layer", "Keep an FN key on the Main layer to reach the FN layers.", |ui| {
            for (i, n) in LAYERS.iter().enumerate() {
                ui.selectable_value(&mut self.layer, i, *n);
            }
            let what = if self.has_knob() { "every key and the knob" } else { "every key" };
            let reset = ui.button("Reset to factory").on_hover_text(format!("Puts {what} on the {layer_name} layer back to the factory layout."));
            if reset.clicked() {
                if let (Some(w), Some(f)) = (self.keymap.get_mut(self.layer), self.snap.as_ref().and_then(|s| s.factory.get(self.layer))) {
                    *w = f.clone();
                }
            }
        });
        let layer_name = LAYERS[self.layer];
        let missing = self.slots.iter().filter(|s| s.is_none()).count();
        if missing > 0 {
            theme::note(ui, format!("{missing} keys could not be matched to the keyboard's factory map (shown dark)."));
        }
        if self.has_knob() {
            theme::setting(ui, "Knob", "What turning and pressing the knob sends on this layer.", |ui| {
                for z in [1, 0, 2] {
                    let Some(s) = self.knob[z] else { continue };
                    let a = self.keymap[self.layer][s as usize];
                    let name = Some(gen2::label(&a)).filter(|t| !t.is_empty()).unwrap_or_else(|| "nothing".into());
                    let text = format!("{}: {name}", ["Press", "Left", "Right"][z]);
                    if ui.add(egui::Button::new(text).selected(self.knob_sel == Some(z))).clicked() {
                        self.knob_sel = Some(z);
                        self.selected.clear();
                    }
                }
            });
        }
        ui.separator();
        let target = match self.knob_sel {
            Some(z) => self.knob[z].map(|s| (s as usize, KNOB_NAMES[z].to_string())),
            None => self.selected.iter().next().and_then(|&i| self.slots.get(i).copied().flatten().map(|s| (s as usize, self.layout[i].name.clone()))),
        };
        let Some((slot, title)) = target else {
            theme::section(ui, "Selected key");
            theme::help(ui, if self.has_knob() { "Click a key on the keyboard (or a knob action above), then pick what it should send." } else { "Click a key on the keyboard, then pick what it should send." });
            return;
        };
        let profile = self.profile_index();
        let current = self.keymap[self.layer][slot];
        let factory = self.snap.as_ref().and_then(|s| s.factory.get(self.layer)?.get(slot).copied()).unwrap_or_default();
        let name = |a: &Action| {
            let l = gen2::label(a);
            if l.is_empty() {
                "nothing".to_string()
            } else {
                l
            }
        };
        theme::section_with(ui, &format!("{title} · {layer_name} layer"), |ui| {
            if ui.add_enabled(current != Action::default(), egui::Button::new("Clear")).on_hover_text("Sends nothing").clicked() {
                self.keymap[self.layer][slot] = Action::default();
            }
            if ui.add_enabled(current != factory, egui::Button::new("Restore")).on_hover_text("Back to the factory action").clicked() {
                self.keymap[self.layer][slot] = factory;
            }
        });
        theme::help(ui, format!("Sends {}. Factory: {}. Pick a new action below.", name(&current), name(&factory)));
        ui.add_space(4.0);
        if let Some(a) = self.shortcut_editor(ui, slot, current) {
            self.keymap[self.layer][slot] = a;
        }
        // The page scrolls; no inner scroll area, so the keyboard keeps its size.
        ui.scope(|ui| {
            for (cat, items) in gen2::picker() {
                egui::CollapsingHeader::new(*cat).default_open(true).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for item in items {
                            let action = item.action.for_profile(profile);
                            let b = egui::Button::new(&item.label).selected(action == current).min_size(Vec2::new(40.0, 24.0));
                            let mut r = ui.add(b);
                            if let Some(help) = function_tip(&action) {
                                r = r.on_hover_text(help);
                            }
                            if r.clicked() {
                                self.keymap[self.layer][slot] = action;
                            }
                        }
                    });
                });
            }
        });
    }

    /// "Shortcut" group of the Keymap page: modifiers + key on one key, and the
    /// everyday ones ready made. Returns the action picked.
    fn shortcut_editor(&mut self, ui: &mut egui::Ui, slot: usize, current: Action) -> Option<Action> {
        let target = Some((self.layer, slot));
        if self.shortcut_for != target {
            self.shortcut_for = target;
            // A key that already is a shortcut can be changed from there.
            self.shortcut = current.as_shortcut().unwrap_or_default();
        }
        let mut picked = None;
        egui::CollapsingHeader::new("Shortcuts").default_open(true).show(ui, |ui| {
            theme::help(ui, "One press sends the whole combination. Choose at least one modifier and a key, or take a common one.");
            ui.horizontal_wrapped(|ui| {
                let (mods, key) = &mut self.shortcut;
                let mut chips = |ui: &mut egui::Ui, bits: [(u8, &str); 4], tip: &str| {
                    for (bit, name) in bits {
                        let b = egui::Button::new(name).selected(*mods & bit != 0).min_size(Vec2::new(44.0, 24.0));
                        if ui.add(b).on_hover_text(tip).clicked() {
                            *mods ^= bit;
                        }
                    }
                };
                chips(ui, [(0x01, "Ctrl"), (0x08, "Win"), (0x04, "Alt"), (0x02, "Shift")], "Left-hand modifier");
                ui.label(egui::RichText::new("Right:").color(pal().muted));
                chips(ui, [(0x10, "Ctrl"), (0x80, "Win"), (0x40, "AltGr"), (0x20, "Shift")], "Right-hand modifier");
                theme::wrap_for(ui, 150.0);
                ui.label(egui::RichText::new("+").color(pal().muted));
                let text = if *key == 0 { "Key".to_string() } else { macro_key_label(MacroKey::Key(*key)) };
                egui::ComboBox::from_id_salt("shortcut_key").width(120.0).height(320.0).selected_text(text).show_ui(ui, |ui| {
                    for (cat, items) in gen2::picker() {
                        let keys: Vec<_> = items.iter().filter(|i| i.action.kind == gen2::kind::KEY && i.action.code1 == 0).collect();
                        if !keys.is_empty() {
                            ui.label(egui::RichText::new(*cat).color(pal().muted));
                        }
                        for i in keys {
                            ui.selectable_value(key, i.action.code2, &i.label);
                        }
                    }
                });
                let a = gen2::shortcut(*mods, *key);
                let ready = a.as_shortcut().is_some();
                let text = if ready { format!("Use {}", gen2::label(&a)) } else { "Use shortcut".to_string() };
                if theme::primary_button(ui, ready && a != current, &text).clicked() {
                    picked = Some(a);
                }
            });
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                for (name, a) in gen2::SHORTCUTS {
                    let b = egui::Button::new(*name).selected(*a == current).min_size(Vec2::new(40.0, 24.0));
                    if ui.add(b).on_hover_text(gen2::label(a)).clicked() {
                        picked = Some(*a);
                    }
                }
            });
        });
        if let Some(sc) = picked.and_then(|a| a.as_shortcut()) {
            self.shortcut = sc;
        }
        picked
    }

    // ------------------------------------------------------------ advanced keys

    fn draft_keys(&self) -> Vec<usize> {
        match self.draft {
            Some(Draft::Pair { keys, .. }) => keys.iter().flatten().copied().collect(),
            Some(Draft::Dks { slot, .. }) => slot.and_then(|s| self.slots.iter().position(|x| *x == Some(s as u8))).into_iter().collect(),
            Some(Draft::ModTap { key, .. }) | Some(Draft::Toggle { key, .. }) => key.into_iter().collect(),
            Some(Draft::MacroBind { .. }) | None => Vec::new(),
        }
    }

    fn draft_pick(&mut self, i: usize) {
        let Some(slot) = self.slots[i].map(|s| s as usize) else { return };
        if matches!(self.draft, Some(Draft::Dks { entry: Some(_), .. })) {
            return; // editing an existing DKS key: the key is fixed
        }
        if self.draft.is_some() && self.advanced_tag(slot).is_some() {
            self.set_status(format!("{} is already an advanced key — remove it first", self.layout[i].name), true);
            return;
        }
        if let Some(Draft::MacroBind { id }) = self.draft {
            self.keymap[self.layer][slot] = gen2::macro_action(id as u8);
            self.draft = None;
            self.set_status(format!("{} ({}) plays M{} — Save to keyboard to apply", self.layout[i].name, LAYERS[self.layer], id + 1), false);
            return;
        }
        let base = self.base_action_in(self.layer, slot);
        match self.draft.as_mut() {
            Some(Draft::Dks { slot: s, .. }) => *s = Some(slot),
            Some(Draft::Pair { keys, .. }) => {
                if keys[0] == Some(i) {
                    keys[0] = None;
                } else if keys[1] == Some(i) {
                    keys[1] = None;
                } else if keys[0].is_none() {
                    keys[0] = Some(i);
                } else {
                    keys[1] = Some(i);
                }
            }
            Some(Draft::ModTap { key, tap, .. }) => {
                *key = Some(i);
                *tap = base;
            }
            Some(Draft::Toggle { key, action }) => {
                *key = Some(i);
                *action = base;
            }
            Some(Draft::MacroBind { .. }) | None => {}
        }
    }

    /// Name of the key (or knob action) at a matrix slot.
    fn slot_name(&self, slot: u8) -> String {
        let i = self.slots.iter().position(|s| *s == Some(slot));
        match (i, self.knob.iter().position(|k| *k == Some(slot))) {
            (Some(i), _) => self.layout[i].name.clone(),
            (None, Some(z)) => KNOB_NAMES[z].to_string(),
            _ => format!("slot {slot}"),
        }
    }

    /// Advanced keys card: layer, the list over all layers, and the Add buttons.
    fn advanced(&mut self, ui: &mut egui::Ui) {
        if self.snap.is_none() {
            return;
        }
        // New keys go on this layer; locked while an editor is open so a key isn't
        // picked on one layer and created on another.
        let editing = self.draft.is_some();
        theme::setting(ui, "Layer", "New advanced keys and macro keys go on this layer.", |ui| {
            ui.add_enabled_ui(!editing, |ui| {
                for (i, n) in LAYERS.iter().enumerate() {
                    ui.selectable_value(&mut self.layer, i, *n);
                }
            });
        });
        ui.separator();
        let list: Vec<(usize, Advanced)> =
            self.keymap.iter().enumerate().flat_map(|(l, keys)| gen2::find_advanced(keys, &self.mt, &self.tgl, &self.dks).into_iter().map(move |a| (l, a))).collect();
        let name_of = |slot: u8| self.slot_name(slot);
        let lbl = |a: &Action| match gen2::label(a) {
            t if t.is_empty() => "nothing".to_string(),
            t => t,
        };
        theme::section(ui, "Advanced keys");
        if list.is_empty() {
            theme::help(ui, "None yet. Add one below.");
        }
        let mut remove: Option<(usize, Advanced)> = None;
        let mut new_priority: Option<(u8, u8, u8)> = None;
        let mut edit: Option<(usize, u8, u8)> = None;
        egui::Grid::new("adv").num_columns(5).spacing([14.0, 6.0]).striped(true).show(ui, |ui| {
            for (layer, adv) in &list {
                ui.label(theme::hint(LAYERS[*layer]));
                match adv {
                    Advanced::Pair { kind, a, b, .. } => {
                        ui.label(theme::strong(kind.name()));
                        ui.label(format!("{} + {}", name_of(*a), name_of(*b)));
                        if *kind == PairKind::Socd {
                            let mut p = self.triggers[*a as usize].priority();
                            egui::ComboBox::from_id_salt(("prio", *a)).selected_text(*SOCD_PRIORITY.get(p as usize).unwrap_or(&"?")).show_ui(ui, |ui| {
                                for (v, n) in SOCD_PRIORITY.iter().enumerate() {
                                    ui.selectable_value(&mut p, v as u8, *n);
                                }
                            });
                            if p != self.triggers[*a as usize].priority() {
                                new_priority = Some((*a, *b, p));
                            }
                        } else {
                            ui.label("");
                        }
                    }
                    Advanced::Mt { slot, tap, hold, hold_ms, .. } => {
                        ui.label(theme::strong("Mod Tap"));
                        ui.label(format!("{}: tap {} · hold {} ({hold_ms} ms)", name_of(*slot), lbl(tap), lbl(hold)));
                        ui.label("");
                    }
                    Advanced::Tgl { slot, action, .. } => {
                        ui.label(theme::strong("Toggle"));
                        ui.label(format!("{}: toggles {}", name_of(*slot), lbl(action)));
                        ui.label("");
                    }
                    Advanced::Dks { slot, entry, .. } => {
                        ui.label(theme::strong("DKS"));
                        ui.label(format!("{}: {}", name_of(*slot), dks_summary(&gen2::dks_entry(&self.dks, *entry as usize))));
                        if ui.add_enabled(!editing, egui::Button::new("Edit").small()).clicked() {
                            edit = Some((*layer, *slot, *entry));
                        }
                    }
                }
                if ui.small_button("Remove").clicked() {
                    remove = Some((*layer, adv.clone()));
                }
                ui.end_row();
            }
        });
        if let Some((a, b, p)) = new_priority {
            self.triggers[a as usize].set_priority(p);
            self.triggers[b as usize].set_priority([0, 2, 1][p.min(2) as usize]);
        }
        if let Some((layer, slot, entry)) = edit {
            self.layer = layer; // the editor writes the key on the shown layer
            self.draft = Some(Draft::Dks { slot: Some(slot as usize), entry: Some(entry as usize), dks: gen2::dks_entry(&self.dks, entry as usize) });
        }
        if let Some((layer, adv)) = remove {
            self.remove_advanced(layer, &adv);
        }
        if self.draft.is_some() {
            return; // the editor card below takes over until Create / Cancel
        }

        ui.add_space(6.0);
        ui.separator();
        theme::section(ui, "Add an advanced key");
        let mut new = None;
        egui::Grid::new("adv_add").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
            for (draft, name, what) in [
                (Draft::Pair { kind: PairKind::Socd, keys: [None, None], priority: 0 }, "SOCD pair", "Two keys: the last one pressed wins, or a fixed priority."),
                (Draft::Pair { kind: PairKind::Rs, keys: [None, None], priority: 0 }, "Rappy Snappy", "Two keys: the one pressed deeper wins."),
                (Draft::Pair { kind: PairKind::Oks, keys: [None, None], priority: 0 }, "One Key Switch", "Two keys: letting go of one presses the other."),
                (
                    Draft::ModTap { key: None, tap: Action::default(), hold: Action { kind: gen2::kind::KEY, code1: 1, code2: 0 }, hold_ms: 200 },
                    "Mod Tap",
                    "One key: tap for one action, hold for another.",
                ),
                (Draft::Toggle { key: None, action: Action::default() }, "Toggle", "One key: one press holds an action until pressed again."),
                (Draft::Dks { slot: None, entry: None, dks: Dks::default() }, "DKS", "One key: up to four actions at different depths of one press."),
            ] {
                if ui.add(egui::Button::new(name).min_size(Vec2::new(130.0, 24.0))).clicked() {
                    new = Some(draft);
                }
                theme::help(ui, what);
                ui.end_row();
            }
        });
        if new.is_some() {
            self.draft = new;
        }
    }

    /// Editor card for the advanced key being created (or the DKS key being edited).
    fn draft_editor(&mut self, ui: &mut egui::Ui) {
        let profile = self.profile_index();
        let Some(mut draft) = self.draft else { return };
        let layer = LAYERS[self.layer];
        let key_name = |i: Option<usize>| i.map_or("click a key".to_string(), |i| self.layout[i].name.clone());
        let slot_name = |s: Option<usize>| s.map_or("click a key".to_string(), |s| self.slot_name(s as u8));
        let (title, help) = match &draft {
            Draft::Pair { kind: PairKind::Socd, .. } => (format!("New SOCD pair on {layer}"), "Click two keys on the keyboard above. With both held, the priority below decides which one counts."),
            Draft::Pair { kind: PairKind::Rs, .. } => (
                format!("New Rappy Snappy pair on {layer}"),
                "Click two keys on the keyboard above. With both down, only the one pressed deeper counts; both pressed all the way count together. Key travel settings stay as they are.",
            ),
            Draft::Pair { kind: PairKind::Oks, .. } => (format!("New One Key Switch pair on {layer}"), "Click two keys on the keyboard above. Letting go of one key presses the other for you."),
            Draft::ModTap { .. } => (format!("New Mod Tap key on {layer}"), "Click a key on the keyboard above. A short tap sends one action; holding it longer than the hold time sends the other."),
            Draft::Toggle { .. } => (format!("New Toggle key on {layer}"), "Click a key on the keyboard above. One press holds the action down until the key is pressed again."),
            Draft::Dks { entry: Some(_), .. } => (format!("Edit DKS on {layer}"), "Up to four actions at different depths of one key press."),
            Draft::Dks { .. } => (format!("New DKS key on {layer}"), "Click a key on the keyboard above. Up to four actions at different depths of one key press."),
            Draft::MacroBind { id } => (format!("Put M{} on a key ({layer})", id + 1), "Click the key that should play the macro."),
        };
        theme::section(ui, &title);
        theme::help(ui, help);
        ui.separator();
        let create = match &mut draft {
            Draft::Pair { kind, keys, priority } => {
                theme::setting(ui, "Keys", "Click a picked key again to drop it.", |ui| {
                    ui.label(theme::strong(format!("{} + {}", key_name(keys[0]), key_name(keys[1]))));
                });
                if *kind == PairKind::Socd {
                    theme::setting(ui, "Priority", "Which key counts while both are held.", |ui| {
                        for (v, n) in SOCD_PRIORITY.iter().enumerate() {
                            ui.selectable_value(priority, v as u8, *n);
                        }
                    });
                }
                Some(("Create", keys.iter().all(Option::is_some)))
            }
            Draft::Dks { slot, entry, dks } => {
                theme::setting(ui, "Key", if entry.is_some() { "Remove the DKS key to move it to another key." } else { "" }, |ui| {
                    ui.label(theme::strong(slot_name(*slot)));
                });
                dks_editor(ui, dks, profile);
                Some((if entry.is_some() { "Apply" } else { "Create" }, slot.is_some() && !dks.is_empty()))
            }
            Draft::ModTap { key, tap, hold, hold_ms } => {
                theme::setting(ui, "Key", "", |ui| {
                    ui.label(theme::strong(key_name(*key)));
                });
                theme::setting(ui, "Tap", "Sent on a short tap. Starts as what the key sends now.", |ui| action_pick(ui, "mt_tap", tap, true, profile));
                theme::setting(ui, "Hold", "Sent while the key is held.", |ui| action_pick(ui, "mt_hold", hold, true, profile));
                ui.spacing_mut().slider_width = theme::setting_slider_width(ui);
                theme::setting(ui, "Hold time", "How long a press lasts before it counts as a hold.", |ui| {
                    ui.add(egui::Slider::new(hold_ms, 100..=1000).step_by(10.0).suffix(" ms"));
                });
                Some(("Create", key.is_some()))
            }
            Draft::Toggle { key, action } => {
                theme::setting(ui, "Key", "", |ui| {
                    ui.label(theme::strong(key_name(*key)));
                });
                theme::setting(ui, "Toggles", "Starts as what the key sends now.", |ui| action_pick(ui, "tgl_action", action, false, profile));
                Some(("Create", key.is_some()))
            }
            Draft::MacroBind { .. } => None,
        };
        ui.add_space(6.0);
        let mut cancel = false;
        let mut confirmed = false;
        ui.horizontal(|ui| {
            if let Some((text, ready)) = create {
                confirmed = theme::primary_button(ui, ready, text).clicked();
            }
            cancel = ui.button("Cancel").clicked();
        });
        self.draft = Some(draft);
        if cancel {
            self.draft = None;
        } else if confirmed {
            match self.create_advanced(draft) {
                Ok(msg) => {
                    self.set_status(format!("{msg} — Save to keyboard to apply"), false);
                    self.draft = None;
                }
                Err(e) => self.set_status(e, true),
            }
        }
    }

    fn create_advanced(&mut self, d: Draft) -> Result<String, String> {
        let slot = |i: Option<usize>| -> Result<usize, String> { i.and_then(|i| self.slots[i]).map(|s| s as usize).ok_or("pick a key".to_string()) };
        match d {
            Draft::Pair { kind, keys, priority } => {
                let (a, b) = (slot(keys[0])?, slot(keys[1])?);
                let k = gen2::free_entries(&gen2::mt_entries_used(&self.keymap), 2).ok_or("advanced key table is full")?;
                let (aa, ab) = (self.base_action(a), self.base_action(b));
                gen2::set_mt_entry(&mut self.mt, k, aa, ab);
                gen2::set_mt_entry(&mut self.mt, k + 1, ab, aa);
                self.keymap[self.layer][a] = Action { kind: kind.kind(), code1: k as u8, code2: b as u8 };
                self.keymap[self.layer][b] = Action { kind: kind.kind(), code1: k as u8 + 1, code2: a as u8 };
                // The priority nibble belongs to SOCD; other pairs leave it at "last input".
                let priority = if kind == PairKind::Socd { priority.min(2) } else { 0 };
                self.triggers[a].set_priority(priority);
                self.triggers[b].set_priority([0, 2, 1][priority as usize]);
                Ok(format!("{} pair added", kind.name()))
            }
            Draft::Dks { slot, entry, mut dks } => {
                let s = slot.ok_or("pick a key")?;
                for b in dks.binds.iter_mut() {
                    if b.action.kind == 0 {
                        b.spans = [0; 4];
                    }
                }
                if dks.is_empty() {
                    return Err("Bind at least one action".into());
                }
                let k = match entry {
                    Some(k) => k,
                    None => gen2::free_entries(&gen2::dks_entries_used(&self.keymap), 1).ok_or("DKS table is full")?,
                };
                gen2::set_dks_entry(&mut self.dks, k, &dks);
                self.keymap[self.layer][s] = Action { kind: gen2::kind::DKS, code1: k as u8, code2: 0 };
                Ok(if entry.is_some() { "DKS key updated" } else { "DKS key added" }.into())
            }
            Draft::ModTap { key, tap, hold, hold_ms } => {
                let s = slot(key)?;
                let k = gen2::free_entries(&gen2::mt_entries_used(&self.keymap), 1).ok_or("advanced key table is full")?;
                gen2::set_mt_entry(&mut self.mt, k, tap, hold);
                self.keymap[self.layer][s] = Action { kind: gen2::kind::MT, code1: k as u8, code2: (hold_ms / 10).min(255) as u8 };
                Ok("Mod Tap added".into())
            }
            Draft::MacroBind { .. } => Err("click a key".into()),
            Draft::Toggle { key, action } => {
                let s = slot(key)?;
                let k = gen2::free_entries(&gen2::tgl_entries_used(&self.keymap), 1).ok_or("toggle table is full")?;
                gen2::set_tgl_entry(&mut self.tgl, k, action);
                self.keymap[self.layer][s] = Action { kind: gen2::kind::TGL, code1: k as u8, code2: 0 };
                Ok("Toggle added".into())
            }
        }
    }

    /// Puts the keys back to their factory Main-layer action and clears the table entries.
    fn remove_advanced(&mut self, layer: usize, adv: &Advanced) {
        let factory = |s: u8| self.snap.as_ref().and_then(|n| n.factory.get(layer)).map_or(Action::default(), |f| f[s as usize]);
        match adv {
            Advanced::Pair { a, b, entry, .. } => {
                for (s, e) in [(*a, *entry), (*b, *entry + 1)] {
                    self.keymap[layer][s as usize] = factory(s);
                    gen2::set_mt_entry(&mut self.mt, e as usize, Action::default(), Action::default());
                }
                // Priority lives on the key, not the layer: keep it while the key is
                // still in a SOCD pair on another layer.
                for s in [*a, *b] {
                    let still_socd = self.keymap.iter().any(|l| l[s as usize].kind == gen2::kind::SOCD);
                    if !still_socd {
                        self.triggers[s as usize].set_priority(0);
                    }
                }
            }
            Advanced::Mt { slot, entry, .. } => {
                self.keymap[layer][*slot as usize] = factory(*slot);
                gen2::set_mt_entry(&mut self.mt, *entry as usize, Action::default(), Action::default());
            }
            Advanced::Tgl { slot, entry, .. } => {
                self.keymap[layer][*slot as usize] = factory(*slot);
                gen2::set_tgl_entry(&mut self.tgl, *entry as usize, Action::default());
            }
            Advanced::Dks { slot, entry, .. } => {
                self.keymap[layer][*slot as usize] = factory(*slot);
                gen2::clear_dks_entry(&mut self.dks, *entry as usize);
            }
        }
        if matches!(self.draft, Some(Draft::Dks { entry: Some(_), .. })) {
            self.draft = None;
        }
        self.set_status("Advanced key removed — Save to keyboard to apply", false);
    }

    /// Puts every key that plays macro `id` back to its factory action (all layers).
    fn macro_unbind(&mut self, id: usize) {
        let Some(snap) = &self.snap else { return };
        for (layer, keys) in self.keymap.iter_mut().enumerate() {
            for (slot, a) in keys.iter_mut().enumerate() {
                if a.kind == gen2::kind::MACRO && a.code1 as usize == id {
                    *a = snap.factory.get(layer).and_then(|l| l.get(slot)).copied().unwrap_or_default();
                }
            }
        }
    }

    /// Macros: list, recorder / editor, and putting a macro on a key.
    /// Macros card. Returns whether a macro name changed.
    fn macros_card(&mut self, ui: &mut egui::Ui, names: &mut Vec<store::MacroName>) -> bool {
        if self.macros.is_empty() {
            theme::section(ui, "Macros");
            theme::help(ui, "This keyboard didn't answer when asked for its macros, so they are switched off here.");
            return false;
        }
        let (board, profile) = self.snap.as_ref().map_or((String::new(), 0), |s| (s.board.name.to_string(), s.profile));
        let mut names_changed = false;
        let total: usize = self.macros.iter().map(Vec::len).sum();
        let (mut edit, mut bind, mut unbind, mut delete) = (None, None, None, None);
        let free_id = (0..gen2::MACROS).find(|&id| self.macros[id].is_empty());
        let editing = self.macro_edit.is_some();
        theme::section_with(ui, "Macros", |ui| {
            if ui.add_enabled(free_id.is_some() && !editing, egui::Button::new("New macro")).clicked() {
                edit = free_id;
            }
        });
        theme::help(ui, "A macro is a list of key presses the keyboard plays back when you press the key it is on. Macros belong to the profile; their names are kept on this PC.");
        if total > 0 {
            ui.separator();
        }
        egui::Grid::new("macros").num_columns(7).spacing([14.0, 6.0]).striped(true).show(ui, |ui| {
            for (id, events) in self.macros.iter().enumerate().filter(|(_, e)| !e.is_empty()) {
                let keys: Vec<String> = self
                    .keymap
                    .iter()
                    .enumerate()
                    .flat_map(|(layer, l)| l.iter().enumerate().map(move |(slot, a)| (layer, slot, a)))
                    .filter(|(_, _, a)| a.kind == gen2::kind::MACRO && a.code1 as usize == id)
                    .map(|(layer, slot, _)| if layer == 0 { self.slot_name(slot as u8) } else { format!("{} {}", LAYERS[layer], self.slot_name(slot as u8)) })
                    .collect();
                ui.strong(format!("M{}", id + 1));
                ui.label(store::macro_name(names, &board, profile, id as u8).unwrap_or_default());
                ui.label(macro_summary(events));
                ui.label(if keys.is_empty() { "not on a key".to_string() } else { format!("on {}", keys.join(", ")) });
                if ui.small_button("Edit").clicked() {
                    edit = Some(id);
                }
                if ui.small_button("Put on a key").clicked() {
                    bind = Some(id);
                }
                if !keys.is_empty() && ui.small_button("Take off keys").clicked() {
                    unbind = Some(id);
                }
                if ui.small_button("Delete").clicked() {
                    delete = Some(id);
                }
                ui.end_row();
            }
        });
        // "M3 Copy" / "M3".
        let title = |names: &[store::MacroName], id: usize| match store::macro_name(names, &board, profile, id as u8) {
            Some(n) => format!("M{} {n}", id + 1),
            None => format!("M{}", id + 1),
        };
        if let Some(id) = edit {
            let name = store::macro_name(names, &board, profile, id as u8).unwrap_or_default().to_string();
            self.macro_edit = Some(MacroEdit { id, name, events: self.macros[id].clone(), recording: false, timed: false, last_event: None, mods: egui::Modifiers::NONE });
        }
        if let Some(id) = bind {
            self.draft = Some(Draft::MacroBind { id });
            self.set_status(format!("Click the key that should play {}", title(names, id)), false);
        }
        if let Some(id) = unbind.or(delete) {
            self.macro_unbind(id);
        }
        if let Some(id) = delete {
            let what = title(names, id);
            self.macros[id].clear();
            names_changed |= store::set_macro_name(names, &board, profile, id as u8, "");
            if self.macro_edit.as_ref().is_some_and(|e| e.id == id) {
                self.macro_edit = None;
            }
            self.set_status(format!("{what} deleted — Save to keyboard to apply"), false);
        }

        let Some(mut e) = self.macro_edit.take() else {
            return names_changed;
        };
        ui.add_space(6.0);
        ui.separator();
        // Room for this macro: the block holds 496 events for all macros together.
        let room = gen2::MACRO_EVENTS_MAX - (total - self.macros[e.id].len());
        match macro_editor(ui, &mut e, room) {
            Some(true) => {
                if let Some(last) = e.events.last_mut() {
                    last.delay_ms = 0;
                }
                names_changed |= store::set_macro_name(names, &board, profile, e.id as u8, &e.name);
                let what = title(names, e.id);
                // A name-only change needs no keyboard write.
                if self.macros[e.id] != e.events {
                    self.macros[e.id] = e.events;
                    self.set_status(format!("{what} updated — Save to keyboard to apply"), false);
                } else {
                    self.set_status(format!("{what} renamed"), false);
                }
            }
            Some(false) => {}
            None => self.macro_edit = Some(e),
        }
        names_changed
    }

    /// Lighting tab; any change to the effect fields is written live.
    fn lighting(&mut self, ui: &mut egui::Ui) {
        let before: Vec<u8> = LIGHTING.iter().map(|f| func::get(&self.func, *f)).collect();
        self.lighting_controls(ui);
        if LIGHTING.iter().map(|f| func::get(&self.func, *f)).ne(before.iter().copied()) {
            self.light_due = Some(Instant::now() + Duration::from_millis(150));
        }
    }

    fn lighting_controls(&mut self, ui: &mut egui::Ui) {
        // Fields are written back only when the user changes them, so values
        // outside the widget ranges never turn into phantom edits.
        let effect = func::get(&self.func, func::LIGHT_EFFECT);
        let bright = func::get(&self.func, func::LIGHT_BRIGHTNESS);
        theme::section(ui, "Effect");
        theme::help(ui, "Lighting belongs to the current profile.");
        ui.separator();
        let mut on = bright > 0;
        if theme::switch_row(ui, &mut on, "Backlight", "Turns the keyboard's lights on or off.").changed() {
            func::set(&mut self.func, func::LIGHT_BRIGHTNESS, if on { self.last_brightness.max(10) } else { 0 });
        }
        if !on {
            return;
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for (i, n) in gen2::EFFECTS.iter().enumerate() {
                if ui.add(egui::Button::new(*n).selected(effect == i as u8).min_size(Vec2::new(86.0, 26.0))).clicked() && effect != i as u8 {
                    func::set(&mut self.func, func::LIGHT_EFFECT, i as u8);
                }
            }
        });
        if effect == 0 {
            theme::help(ui, "Custom: every key shows the colour painted on it in Custom colours above.");
        }
        ui.add_space(6.0);
        ui.spacing_mut().slider_width = theme::setting_slider_width(ui);
        let mut b = bright;
        theme::setting(ui, "Brightness", "How bright the lights are.", |ui| {
            if ui.add(egui::Slider::new(&mut b, 1..=100)).changed() {
                func::set(&mut self.func, func::LIGHT_BRIGHTNESS, b);
                self.last_brightness = b;
            }
        });
        if gen2::effect_has_speed(effect) {
            let mut speed = 4u8.saturating_sub(func::get(&self.func, func::LIGHT_SPEED_INV)).min(4);
            theme::setting(ui, "Speed", "How fast the effect moves.", |ui| {
                if ui.add(egui::Slider::new(&mut speed, 0..=4)).changed() {
                    func::set(&mut self.func, func::LIGHT_SPEED_INV, 4 - speed);
                }
            });
        }
        if let Some(choices) = gen2::effect_directions(effect) {
            let mut dir = func::get(&self.func, func::LIGHT_DIRECTION);
            theme::setting(ui, "Direction", "Which way the effect moves.", |ui| {
                for (value, name) in choices {
                    if ui.selectable_value(&mut dir, value, name).changed() {
                        func::set(&mut self.func, func::LIGHT_DIRECTION, value);
                    }
                }
            });
        }
        if gen2::effect_has_color(effect) {
            let multi = func::get(&self.func, func::LIGHT_MULTI) != 0;
            let help = if multi { "Now multi-colour. Picking a colour switches the effect to that one colour." } else { "Colour of the effect." };
            theme::setting(ui, "Colour", help, |ui| {
                let mut rgb = [self.func[14], self.func[15], self.func[16]];
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    self.func[14..17].copy_from_slice(&rgb);
                    func::set(&mut self.func, func::LIGHT_MULTI, 0); // official: picking a colour = single colour
                }
            });
        }
    }

    /// "Custom" effect: per-key colours painted on the keyboard above.
    fn custom_colors(&mut self, ui: &mut egui::Ui) {
        const SWATCHES: [[u8; 3]; 9] = [
            [255, 0, 0],
            [255, 120, 0],
            [255, 220, 0],
            [0, 255, 0],
            [0, 220, 255],
            [0, 60, 255],
            [170, 0, 255],
            [255, 255, 255],
            [0, 0, 0],
        ];
        // Fill / Undo in the title row: colour picker popups open below their
        // buttons and must not cover them.
        theme::section_with(ui, "Custom colours", |ui| {
            if ui.add_enabled(!self.color_undo.is_empty(), egui::Button::new("Undo")).clicked() {
                if let Some(prev) = self.color_undo.pop() {
                    self.colors = prev;
                    self.light_due = Some(Instant::now());
                }
            }
            if ui.button("Fill all keys").on_hover_text("Paint every key with the brush colour").clicked() {
                let all = vec![Some(self.paint); self.layout.len()];
                self.set_key_colors("fill all keys", &all);
            }
        });
        theme::help(ui, "Click or drag across keys to paint, right-click a key to pick its colour. Undo steps back one change.");
        ui.separator();
        theme::setting(ui, "Brush", "The colour you paint with.", |ui| {
            ui.color_edit_button_srgb(&mut self.paint);
            for c in SWATCHES {
                let (r, p) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                ui.painter().rect_filled(r, 4.0, Color32::from_rgb(c[0], c[1], c[2]));
                let stroke = if self.paint == c { Stroke::new(2.0_f32, pal().text) } else { Stroke::new(1.0_f32, pal().disabled) };
                ui.painter().rect_stroke(r, 4.0, stroke, StrokeKind::Inside);
                if p.clicked() {
                    self.paint = c;
                }
            }
        });
        theme::setting(ui, "Highlight", "Paints a group of keys with the brush colour.", |ui| {
            ui.horizontal_wrapped(|ui| {
                // Groups this board has keys for (no F-keys on the X60).
                for g in pattern::Group::ALL.into_iter().filter(|g| self.layout.iter().any(|k| g.contains(k.code))) {
                    if ui.button(g.label()).clicked() {
                        let per_key: Vec<_> = self.layout.iter().map(|k| g.contains(k.code).then_some(self.paint)).collect();
                        self.set_key_colors(g.label(), &per_key);
                    }
                }
            });
        });
        let centres: Vec<[f32; 2]> = self.layout.iter().map(|k| [k.x + k.w / 2.0, k.y + k.h / 2.0]).collect();
        let mut generated = None;
        theme::setting(ui, "Second colour", "Gradient, Stripes and Checker use the brush and this colour.", |ui| {
            ui.color_edit_button_srgb(&mut self.paint2);
        });
        theme::setting(ui, "Pattern", "Repaints every key at once, along the direction picked here.", |ui| {
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("g2pattern_dir").selected_text(self.pattern_dir.label()).show_ui(ui, |ui| {
                    for d in pattern::Direction::ALL {
                        ui.selectable_value(&mut self.pattern_dir, d, d.label());
                    }
                });
                if ui.button("Gradient").on_hover_text("Brush colour to the second colour").clicked() {
                    generated = Some(("gradient", pattern::gradient(&centres, self.pattern_dir, self.paint, self.paint2)));
                }
                if ui.button("Stripes").on_hover_text("Brush / second colour: rows, columns, diagonals or rings").clicked() {
                    generated = Some(("stripes", pattern::stripes(&centres, self.pattern_dir, self.paint, self.paint2)));
                }
                if ui.button("Checker").on_hover_text("Brush / second colour checkerboard").clicked() {
                    generated = Some(("checker", pattern::checker(&centres, self.paint, self.paint2)));
                }
                if ui.button("Rainbow").clicked() {
                    generated = Some(("rainbow", pattern::rainbow(&centres, self.pattern_dir, 5.0 / 6.0, 0.0)));
                }
                if ui.button("Random").clicked() {
                    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
                    generated = Some(("random", pattern::random(centres.len(), seed)));
                }
            });
        });
        theme::setting(ui, "Palette", "Three-colour blend along the pattern direction.", |ui| {
            let name = |i: usize| pattern::PRESETS.get(i).map_or("?", |p| p.0);
            egui::ComboBox::from_id_salt("g2palette").selected_text(name(self.palette)).show_ui(ui, |ui| {
                for i in 0..pattern::PRESETS.len() {
                    ui.selectable_value(&mut self.palette, i, name(i));
                }
            });
            if ui.button("Apply palette").clicked() {
                if let Some((_, stops)) = pattern::PRESETS.get(self.palette) {
                    generated = Some(("palette", pattern::palette(&centres, self.pattern_dir, stops)));
                }
            }
        });
        if let Some((what, colors)) = generated {
            let per_key: Vec<_> = colors.into_iter().map(Some).collect();
            self.set_key_colors(what, &per_key);
        }
    }

    /// Sets colours per layout key (`None` = leave as is) as one undo step,
    /// written live.
    fn set_key_colors(&mut self, what: &str, per_key: &[Option<[u8; 3]>]) {
        let before = self.colors.clone();
        for (i, c) in per_key.iter().enumerate() {
            let (Some(c), Some(s)) = (c, self.slots.get(i).copied().flatten()) else { continue };
            if let Some(dst) = self.colors.get_mut(s as usize) {
                *dst = *c;
            }
        }
        let changed = self.colors.iter().zip(&before).filter(|(a, b)| a != b).count();
        crate::log::line(format!("gen2 ui: {what}: {changed} keys changed"));
        if changed > 0 {
            self.color_undo.push(before);
            if self.color_undo.len() > 30 {
                self.color_undo.remove(0);
            }
            self.light_due = Some(Instant::now());
        }
    }

    /// Settings › Keyboard (anti-shake and Adaptive Stable are on Performance › Whole keyboard).
    fn settings(&mut self, ui: &mut egui::Ui) {
        func_combo(ui, &mut self.func, func::POLLING, func::POLLING_RATES, ("g2_poll", "Polling rate", "Changing the polling rate makes the keyboard reconnect."));
        func_combo(ui, &mut self.func, func::TICK, func::TICK_RATES, ("g2_tick", "Tick rate", "Helps games that miss very short key presses. A higher rate helps more."));
        for (field, name, help) in [
            (func::LOCK_WIN, "Lock Win key", "The Win key does nothing while this is on."),
            (func::LOCK_ALT_TAB, "Lock Alt+Tab", "Alt+Tab does nothing while this is on."),
            (func::LOCK_ALT_F4, "Lock Alt+F4", "Alt+F4 does nothing while this is on."),
        ] {
            func_switch(ui, &mut self.func, field, name, help);
        }
        ui.add_space(6.0);
        theme::help(ui, "Factory reset, calibration and firmware update are intentionally not available here.");
    }
}

/// Factory Fn layers of the A75 Ultra (fw 121) for the demo, which uses layout order as slots.
fn demo_fn_layers(layout: &[gen2::LayoutKey]) -> [Vec<Action>; 3] {
    const FN1: [(u16, u8); 11] = [(12, 253), (18, 252), (19, 251), (47, 250), (80, 46), (79, 47), (82, 50), (81, 51), (43, 60), (227, 2), (11, 88)];
    let layer = |set: &[(u16, u8)]| {
        let mut l = vec![Action::default(); gen2::KEYS];
        for (i, k) in layout.iter().enumerate() {
            if let Some((_, f)) = set.iter().find(|(code, _)| *code == k.code) {
                l[i] = Action { kind: gen2::kind::FUNCTION, code1: *f, code2: 0 };
            }
        }
        l
    };
    [layer(&FN1), layer(&[(41, 8)]), layer(&[])]
}

/// Slots of a live colour read that are lit but belong to no key.
fn extra_lights(leds: &[u8], slots: &[Option<u8>]) -> Vec<usize> {
    leds.as_chunks::<3>().0.iter().enumerate().filter(|(i, c)| **c != [0, 0, 0] && !slots.contains(&Some(*i as u8))).map(|(i, _)| i).collect()
}

/// One thing an Fn layer does: hold `hold`, press `key`.
struct FnShortcut {
    hold: String,
    key: String,
    action: Action,
    layer: usize,
    slot: usize,
}

/// Name of an action on a key cap: functions with long names get a short one.
fn cap_text(a: &Action) -> String {
    let short = match (a.kind, a.code1) {
        (gen2::kind::FUNCTION, 3) => "WASD",
        (gen2::kind::FUNCTION, 46) => "Effect-",
        (gen2::kind::FUNCTION, 47) => "Effect+",
        (gen2::kind::FUNCTION, 48) => "Effect",
        (gen2::kind::FUNCTION, 53) => "No light",
        (gen2::kind::FUNCTION, 57) => "Dir L",
        (gen2::kind::FUNCTION, 58) => "Dir R",
        (gen2::kind::FUNCTION, 59) => "Dir",
        (gen2::kind::FUNCTION, 85) => "RT",
        (gen2::kind::FUNCTION, 86) => "Bottom",
        (gen2::kind::FUNCTION, 87) => "Bottom-",
        (gen2::kind::FUNCTION, 88) => "Web",
        (gen2::kind::FUNCTION, 250..=253) => return gen2::label(a).replace("Profile", "Prof"),
        _ => return gen2::label(a),
    };
    short.to_string()
}

/// Tooltip for a keyboard function, with a word about the ones the official app leaves out.
fn function_tip(a: &Action) -> Option<String> {
    let (help, hidden) = gen2::function_help(a)?;
    Some(if hidden { format!("{help}\nNot offered by the official app; your keyboard may not support it.") } else { help.to_string() })
}

/// Settings-block field picked from a list, as a setting row. Written back only
/// when changed, so values outside the list never turn into phantom edits.
fn func_combo(ui: &mut egui::Ui, block: &mut [u8], field: func::Field, opts: &[(u8, &str)], (id, name, help): (&str, &str, &str)) {
    let mut v = func::get(block, field);
    let before = v;
    theme::setting(ui, name, help, |ui| {
        let cur = opts.iter().find(|o| o.0 == v).map_or(format!("({v})"), |o| o.1.to_string());
        egui::ComboBox::from_id_salt(id).selected_text(cur).show_ui(ui, |ui| {
            for (val, label) in opts {
                ui.selectable_value(&mut v, *val, *label);
            }
        });
    });
    if v != before {
        func::set(block, field, v);
    }
}

/// On/off settings-block bit as a switch row.
fn func_switch(ui: &mut egui::Ui, block: &mut [u8], field: func::Field, name: &str, help: &str) {
    let mut on = func::get(block, field) != 0;
    if theme::switch_row(ui, &mut on, name, help).changed() {
        func::set(block, field, on as u8);
    }
}

/// Picker for one action (same catalog as the Keymap tab). `shortcuts` also lists
/// the common shortcuts: the official driver documents them for Mod Tap (L22724).
/// The Fn keys in it open the layers of `profile`.
fn action_pick(ui: &mut egui::Ui, id: impl std::hash::Hash, action: &mut Action, shortcuts: bool, profile: u8) {
    let text = match gen2::label(action) {
        t if t.is_empty() => "nothing".to_string(),
        t => t,
    };
    egui::ComboBox::from_id_salt(id).selected_text(text).height(320.0).show_ui(ui, |ui| {
        for (cat, items) in gen2::picker() {
            ui.label(egui::RichText::new(*cat).color(pal().muted));
            for item in items {
                let r = ui.selectable_value(action, item.action.for_profile(profile), &item.label);
                if let Some(help) = function_tip(&item.action) {
                    r.on_hover_text(help);
                }
            }
        }
        if shortcuts {
            ui.label(egui::RichText::new("Shortcuts").color(pal().muted));
            for (name, a) in gen2::SHORTCUTS {
                ui.selectable_value(action, *a, format!("{name} ({})", gen2::label(a)));
            }
        }
    });
}

fn macro_key_label(k: MacroKey) -> String {
    let a = match k {
        MacroKey::Key(c @ 224..=231) => Action { kind: gen2::kind::KEY, code1: 1 << (c - 224), code2: 0 },
        MacroKey::Key(c) => Action { kind: gen2::kind::KEY, code1: 0, code2: c },
        MacroKey::Mouse(b) => return format!("Mouse {b}"),
    };
    match gen2::label(&a) {
        t if t.is_empty() => format!("key {}", a.code2),
        t => t,
    }
}

/// Keys a macro step can use: the picker's plain keys and modifiers, as HID codes.
fn macro_keys() -> Vec<(&'static str, Vec<(String, u8)>)> {
    gen2::picker()
        .iter()
        .map(|(cat, items)| {
            let keys: Vec<(String, u8)> = items
                .iter()
                .filter_map(|i| match i.action {
                    Action { kind: gen2::kind::KEY, code1: 0, code2 } if code2 != 0 => Some((i.label.clone(), code2)),
                    Action { kind: gen2::kind::KEY, code1, code2: 0 } if code1.is_power_of_two() => Some((i.label.clone(), 224 + code1.trailing_zeros() as u8)),
                    _ => None,
                })
                .collect();
            (*cat, keys)
        })
        .filter(|(_, keys)| !keys.is_empty())
        .collect()
}

/// `6 steps: LCtrl C` — the keys pressed, in order.
fn macro_summary(events: &[MacroEvent]) -> String {
    let pressed: Vec<String> = events.iter().filter(|e| e.press).map(|e| macro_key_label(e.key)).collect();
    let shown = pressed.iter().take(10).cloned().collect::<Vec<_>>().join(" ");
    format!("{} steps: {shown}{}", events.len(), if pressed.len() > 10 { " …" } else { "" })
}

/// HID usage of a key egui reports (letters, digits, F1–F12 by name; the rest listed).
fn hid_of(key: egui::Key) -> Option<u8> {
    use egui::Key::*;
    Some(match key {
        Enter => 40,
        Escape => 41,
        Backspace => 42,
        Tab => 43,
        Space => 44,
        Minus => 45,
        Equals => 46,
        OpenBracket => 47,
        CloseBracket => 48,
        Backslash => 49,
        Semicolon => 51,
        Quote => 52,
        Backtick => 53,
        Comma => 54,
        Period => 55,
        Slash => 56,
        Insert => 73,
        Home => 74,
        PageUp => 75,
        Delete => 76,
        End => 77,
        PageDown => 78,
        ArrowRight => 79,
        ArrowLeft => 80,
        ArrowDown => 81,
        ArrowUp => 82,
        k => match k.name().as_bytes() {
            [c @ b'A'..=b'Z'] => 4 + (c - b'A'),
            [b'0'] => 39,
            [c @ b'1'..=b'9'] => 30 + (c - b'1'),
            [b'F', d @ b'1'..=b'9'] => 58 + (d - b'1'),
            [b'F', b'1', d @ b'0'..=b'2'] => 67 + (d - b'0'),
            _ => return None,
        },
    })
}

/// Recorder: turns this frame's key events into macro steps. Ctrl / Shift / Alt
/// are taken from the modifier state (egui has no key events for them) as the left keys.
fn macro_record(ui: &egui::Ui, e: &mut MacroEdit, room: usize) {
    // Keep Space / Enter from pressing a focused button while recording.
    ui.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
    });
    let (events, mods) = ui.input(|i| (i.events.clone(), i.modifiers));
    let mod_keys = [(mods.ctrl, e.mods.ctrl, 224u8), (mods.shift, e.mods.shift, 225), (mods.alt, e.mods.alt, 226)];
    let mut new: Vec<(u8, bool)> = mod_keys.iter().filter(|(now, was, _)| *now && !*was).map(|(_, _, c)| (*c, true)).collect();
    for ev in &events {
        if let egui::Event::Key { key, pressed, repeat: false, .. } = ev {
            if let Some(code) = hid_of(*key) {
                new.push((code, *pressed));
            }
        }
    }
    new.extend(mod_keys.iter().filter(|(now, was, _)| !*now && *was).map(|(_, _, c)| (*c, false)));
    e.mods = mods;
    for (code, press) in new {
        if e.events.len() >= room {
            e.recording = false;
            break;
        }
        let now = Instant::now();
        if let Some(prev) = e.events.last_mut() {
            let ms = e.last_event.map_or(u128::from(MACRO_DELAY_MS), |t| now.duration_since(t).as_millis());
            prev.delay_ms = if e.timed { ms.clamp(1, u128::from(u16::MAX)) as u16 } else { MACRO_DELAY_MS };
        }
        e.last_event = Some(now);
        e.events.push(MacroEvent { key: MacroKey::Key(code), press, delay_ms: 0 });
    }
}

/// Macro editor. Returns `Some(true)` on Apply, `Some(false)` on Cancel.
fn macro_editor(ui: &mut egui::Ui, e: &mut MacroEdit, room: usize) -> Option<bool> {
    theme::section(ui, &format!("Edit M{}", e.id + 1));
    theme::help(ui, "Record your typing, or build the list of steps by hand.");
    ui.add_space(4.0);
    theme::setting(ui, "Name", "Optional. Kept on this PC; the keyboard only knows the M number.", |ui| {
        ui.add(egui::TextEdit::singleline(&mut e.name).hint_text("name").char_limit(store::MACRO_NAME_MAX).desired_width(220.0));
    });
    theme::setting(ui, "Record", "Without Keep my timing every step waits 50 ms.", |ui| {
        if ui.button(if e.recording { "Stop recording" } else { "Record" }).clicked() {
            e.recording = !e.recording;
            e.last_event = None;
            e.mods = ui.input(|i| i.modifiers);
        }
        theme::checkbox(ui, &mut e.timed, "Keep my timing");
    });
    theme::setting(ui, "Steps", "Add key puts a press and a release of A at the end; change both in the list.", |ui| {
        ui.add_enabled_ui(!e.recording, |ui| {
            if ui.add_enabled(e.events.len() + 2 <= room, egui::Button::new("Add key")).clicked() {
                if let Some(last) = e.events.last_mut() {
                    last.delay_ms = last.delay_ms.max(MACRO_DELAY_MS);
                }
                e.events.push(MacroEvent { key: MacroKey::Key(4), press: true, delay_ms: MACRO_DELAY_MS });
                e.events.push(MacroEvent { key: MacroKey::Key(4), press: false, delay_ms: 0 });
            }
            if ui.button("Clear").clicked() {
                e.events.clear();
            }
        });
    });
    if e.recording {
        macro_record(ui, e, room);
        theme::note(ui, "Recording — type the keys now. Win and the right-hand Ctrl / Shift / Alt can't be told apart here; change them in the list afterwards.");
    }
    ui.add_space(4.0);
    let mut remove = None;
    let count = e.events.len();
    egui::Grid::new("macro_steps").num_columns(5).spacing([10.0, 4.0]).show(ui, |ui| {
        for (i, ev) in e.events.iter_mut().enumerate() {
            ui.label(theme::hint(&format!("{}", i + 1)));
            egui::ComboBox::from_id_salt(("macro_dir", i)).width(84.0).selected_text(if ev.press { "Press" } else { "Release" }).show_ui(ui, |ui| {
                ui.selectable_value(&mut ev.press, true, "Press");
                ui.selectable_value(&mut ev.press, false, "Release");
            });
            egui::ComboBox::from_id_salt(("macro_key", i)).width(120.0).height(320.0).selected_text(macro_key_label(ev.key)).show_ui(ui, |ui| {
                for (cat, keys) in macro_keys() {
                    ui.label(egui::RichText::new(cat).color(pal().muted));
                    for (label, code) in keys {
                        ui.selectable_value(&mut ev.key, MacroKey::Key(code), label);
                    }
                }
            });
            if i + 1 < count {
                ui.add(egui::DragValue::new(&mut ev.delay_ms).range(0..=u16::MAX).speed(1.0).suffix(" ms"));
            } else {
                ui.label(theme::hint("end"));
            }
            if ui.small_button("Remove").clicked() {
                remove = Some(i);
            }
            ui.end_row();
        }
    });
    if let Some(i) = remove {
        e.events.remove(i);
    }
    // Every press needs its release, or the key stays down after the macro.
    let mut down = std::collections::BTreeMap::new();
    for ev in &e.events {
        *down.entry(macro_key_label(ev.key)).or_insert(0i32) += if ev.press { 1 } else { -1 };
    }
    let stuck: Vec<&str> = down.iter().filter(|(_, n)| **n != 0).map(|(k, _)| k.as_str()).collect();
    if !stuck.is_empty() {
        theme::note(ui, format!("Press and Release don't pair up for: {}", stuck.join(", ")));
    }
    theme::help(ui, format!("{} steps (room for {room})", e.events.len()));
    ui.add_space(6.0);
    let mut out = None;
    ui.horizontal(|ui| {
        let ok = !e.recording && !e.events.is_empty() && e.events.len() <= room && stuck.is_empty();
        if theme::primary_button(ui, ok, "Apply").clicked() {
            out = Some(true);
        }
        if ui.button("Cancel").clicked() {
            out = Some(false);
        }
    });
    out
}

/// What a span of `len` stages starting at `stage` does, e.g. "Press to Release".
fn dks_span_name(stage: usize, len: u8) -> String {
    match len {
        0 => "off".into(),
        1 => "Tap".into(),
        n => format!("Hold to {}", DKS_STAGES[(stage + n as usize - 1).min(3)]),
    }
}

/// One line for the Advanced keys list: `A (Press), B (Bottom to Top)`.
fn dks_summary(d: &Dks) -> String {
    let parts: Vec<String> = d
        .binds
        .iter()
        .filter(|b| b.action.kind != 0)
        .map(|b| {
            let spans: Vec<String> = (0..4)
                .filter(|&s| b.spans[s] > 0)
                .map(|s| match b.spans[s] {
                    1 => DKS_STAGES[s].to_string(),
                    n => format!("{} to {}", DKS_STAGES[s], DKS_STAGES[(s + n as usize - 1).min(3)]),
                })
                .collect();
            let when = if spans.is_empty() { "never".to_string() } else { spans.join(", ") };
            format!("{} ({when})", gen2::label(&b.action))
        })
        .collect();
    if parts.is_empty() {
        "no actions".into()
    } else {
        parts.join(" · ")
    }
}

/// DKS editor: the four stage depths, then one row per action with what it
/// does at each stage. Choosing a longer hold clears the stages it passes.
fn dks_editor(ui: &mut egui::Ui, dks: &mut Dks, profile: u8) {
    theme::setting(ui, "Stage depths", "Press and Bottom on the way down, Release and Top on the way back up.", |ui| {
        ui.horizontal_wrapped(|ui| {
            for (i, name) in DKS_STAGES.iter().enumerate() {
                let (lo, hi) = gen2::dks_point_range(&dks.points, i);
                let mut mm = f32::from(dks.points[i]) / 10.0;
                ui.label(*name);
                let drag = egui::DragValue::new(&mut mm).range(f32::from(lo) / 10.0..=f32::from(hi) / 10.0).speed(0.02).fixed_decimals(1).suffix(" mm");
                if ui.add(drag).changed() {
                    dks.points[i] = ((mm * 10.0).round() as u8).clamp(lo, hi);
                }
                ui.add_space(6.0);
            }
        });
    });
    ui.add_space(4.0);
    ui.label(theme::strong("Actions"));
    theme::help(ui, "Tap presses and lets go at that stage. Hold keeps the action down until the stage named; a longer hold clears the stages it passes.");
    ui.add_space(2.0);
    egui::Grid::new("dks_binds").num_columns(6).spacing([10.0, 6.0]).show(ui, |ui| {
        ui.label("");
        for name in DKS_STAGES {
            ui.label(theme::hint(name));
        }
        ui.end_row();
        for (k, bind) in dks.binds.iter_mut().enumerate() {
            action_pick(ui, ("dks_action", k), &mut bind.action, false, profile);
            let active = bind.action.kind != 0;
            for stage in 0..4 {
                // Inside an earlier, longer hold: nothing can start here.
                let held = (0..stage).any(|p| p + bind.spans[p] as usize > stage + 1);
                if held {
                    ui.label(theme::hint("held"));
                    continue;
                }
                let mut len = bind.spans[stage];
                ui.add_enabled_ui(active, |ui| {
                    egui::ComboBox::from_id_salt(("dks_span", k, stage)).width(118.0).selected_text(dks_span_name(stage, len)).show_ui(ui, |ui| {
                        for n in 0..=gen2::DKS_SPAN_MAX[stage] {
                            ui.selectable_value(&mut len, n, dks_span_name(stage, n));
                        }
                    });
                });
                if len != bind.spans[stage] {
                    bind.spans[stage] = len;
                    let end = (stage + len as usize).saturating_sub(1).min(4);
                    bind.spans.iter_mut().take(end).skip(stage + 1).for_each(|s| *s = 0);
                    bind.spans = gen2::dks_normalize(bind.spans);
                }
            }
            if active && ui.small_button("Clear").clicked() {
                *bind = gen2::DksBind::default();
            }
            ui.end_row();
        }
    });
}

/// Draws `text` shrunk (down to 8 px, then wrapped) to fit `max_w`.
/// Takes the keyboard's copy `new` into the working copy, keeping elements the
/// user changed since the last sync (`work[i] != old[i]`), so a write that lands
/// mid-edit doesn't wipe newer or unrelated pending edits.
fn merge_pending<T: Clone + PartialEq>(work: &mut Vec<T>, old: &[T], new: &[T]) {
    if work.len() != old.len() || old.len() != new.len() {
        *work = new.to_vec();
        return;
    }
    for ((w, o), n) in work.iter_mut().zip(old).zip(new) {
        if *w == *o {
            *w = n.clone();
        }
    }
}

/// Draws `text` shrunk (down to 8 px) or wrapped to fit `max_w`; returns where it went.
fn fit_text(painter: &egui::Painter, anchor: egui::Pos2, align: Align2, text: &str, max_w: f32, size: f32, color: Color32) -> Rect {
    let mut s = size;
    let mut galley = painter.layout_no_wrap(text.to_owned(), FontId::proportional(s), color);
    while galley.size().x > max_w && s > 8.0 {
        s -= 1.0;
        galley = painter.layout_no_wrap(text.to_owned(), FontId::proportional(s), color);
    }
    if galley.size().x > max_w {
        galley = painter.layout(text.to_owned(), FontId::proportional(8.0), color, max_w.max(8.0));
    }
    let rect = align.anchor_size(anchor, galley.size());
    painter.galley(rect.min, galley, color);
    rect
}

fn ap_color(ap: f32) -> Color32 {
    theme::travel_color(ap)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shortcuts from a back-up or an official export are kept; actions Kraken
    /// never offers still go back to factory.
    #[test]
    fn import_keeps_shortcuts() {
        let mut p = Gen2Panel::new(egui::Context::default(), true, false);
        let slot = p.slots[12].unwrap() as usize; // F12
        let sc = gen2::shortcut(0x01 | 0x02, 22);
        let mut g = p.export_backup().unwrap();
        g.keymap[0][slot] = [sc.kind, sc.code1, sc.code2];
        g.keymap[1][slot] = [sc.kind, 0x40, 8];
        let reset = p.slots[11].unwrap() as usize;
        g.keymap[0][reset] = [gen2::kind::FUNCTION, 8, 0]; // keyboard-side function that is never offered
        p.import_backup(&g).unwrap();
        assert_eq!(p.keymap[0][slot], sc);
        assert_eq!(p.keymap[1][slot], gen2::shortcut(0x40, 8));
        assert_eq!(p.keymap[0][reset], p.snap.as_ref().unwrap().factory[0][reset]);
    }

    /// Every lighting preset the Lighting page can save must get through a back-up import.
    #[test]
    fn saved_light_presets_survive_import() {
        let mut p = Gen2Panel::new(egui::Context::default(), true, false);
        let mut presets = Vec::new();
        for effect in 0..gen2::EFFECTS.len() as u8 {
            func::set(&mut p.func, func::LIGHT_EFFECT, effect);
            for (dir, _) in gen2::effect_directions(effect).into_iter().flatten() {
                func::set(&mut p.func, func::LIGHT_DIRECTION, dir);
                presets.push(LightPreset2 { name: format!("{effect}/{dir}"), board: "x".into(), fields: p.light_fields(), colors: p.colors.clone() });
            }
        }
        // From before the direction setting: one field less.
        let mut old = presets[0].clone();
        old.fields.pop();
        presets.push(old);
        let n = presets.len();
        let mut k = backup::Kraken { light_presets2: presets, ..Default::default() };
        assert_eq!((backup::check_kraken(&mut k), k.light_presets2.len()), (Vec::<String>::new(), n));
        // Values the page can't produce, or another shape, are still left out.
        k.light_presets2.truncate(2);
        k.light_presets2[0].fields[0] = gen2::EFFECTS.len() as u8;
        k.light_presets2[1].fields.push(0);
        assert_eq!((backup::check_kraken(&mut k).len(), k.light_presets2.len()), (1, 0));
    }

    /// A copy saved on this PC puts every page back, bit for bit, through the file format.
    #[test]
    fn loading_a_copy_restores_every_page() {
        let mut p = Gen2Panel::new(egui::Context::default(), true, false);
        assert!(!p.dirty());
        let text = serde_json::to_string(&p.export_backup().unwrap()).unwrap();
        let (t0, k0, f0, c0) = (p.triggers.clone(), p.keymap.clone(), p.func.clone(), p.colors.clone());
        let (mt0, tgl0, dks0, m0) = (p.mt.clone(), p.tgl.clone(), p.dks.clone(), p.macros.clone());
        for t in &mut p.triggers {
            t.set_actuation_mm(3.1);
            t.set_press_mm(1.23);
            t.set_mode(RtMode::Off);
            t.set_priority(2);
        }
        for l in &mut p.keymap {
            l.iter_mut().for_each(|a| *a = gen2::shortcut(1, 6));
        }
        func::set(&mut p.func, func::LIGHT_EFFECT, 10);
        func::set(&mut p.func, func::POLLING, 0);
        p.colors.iter_mut().for_each(|c| *c = [1, 2, 3]);
        p.mt.fill(0);
        p.dks.fill(0);
        p.macros[0].clear();
        assert!(p.dirty());
        let notes = p.import_backup(&serde_json::from_str(&text).unwrap()).unwrap();
        assert_eq!(notes, Vec::<String>::new());
        assert!(p.triggers.iter().zip(&t0).all(|(a, b)| a.0 == b.0));
        assert!(p.keymap == k0 && p.func == f0 && p.colors == c0);
        assert!(p.mt == mt0 && p.tgl == tgl0 && p.dks == dks0 && p.macros == m0);
        assert!(!p.dirty(), "nothing left to save");
    }

    /// The demo keyboard as it would answer on `profile`: its own Fn keys in the
    /// keymap, and profile 1's factory layout (the only one Kraken reads).
    fn on_profile(profile: u8) -> Gen2Panel {
        let mut p = Gen2Panel::new(egui::Context::default(), true, false);
        let mut s = p.snap.take().unwrap();
        s.profile = profile;
        s.func[1] = 4 * profile;
        s.keymap = s.factory.iter().map(|l| l.iter().map(|a| a.for_profile(profile)).collect()).collect();
        p.apply(s);
        p
    }

    fn slot_of(p: &Gen2Panel, name: &str) -> usize {
        p.slots[p.layout.iter().position(|k| k.name == name).unwrap()].unwrap() as usize
    }

    /// Fn keys open their own profile's layers: untouched ones aren't "changed", and
    /// settings from another profile (copy, back-up, official export) are re-pointed.
    #[test]
    fn fn_keys_follow_the_profile() {
        let p1 = on_profile(0);
        let mut p = on_profile(2);
        let (fn1, a) = (slot_of(&p, "FN1"), slot_of(&p, "A"));
        assert!(p.snap.as_ref().unwrap().factory == p.keymap, "factory layout of this profile");
        assert_eq!(p.keymap[0][fn1], gen2::fn_key(2, 1));

        let mut g = p1.export_backup().unwrap();
        let own = gen2::fn_key(0, 2);
        g.keymap[0][a] = [own.kind, own.code1, own.code2];
        gen2::set_tgl_entry(&mut g.tgl, 0, own);
        gen2::set_mt_entry(&mut g.mt, 5, own, own);
        assert_eq!(p.import_backup(&g).unwrap(), Vec::<String>::new());
        assert_eq!((p.keymap[0][fn1], p.keymap[0][a]), (gen2::fn_key(2, 1), gen2::fn_key(2, 2)));
        assert_eq!((gen2::tgl_entry(&p.tgl, 0), gen2::mt_entry(&p.mt, 5).1), (gen2::fn_key(2, 2), gen2::fn_key(2, 2)));
    }

    /// Fn shortcuts come from the keyboard's layers; the reset one can be cleared.
    #[test]
    fn fn_shortcuts_are_listed() {
        let mut p = on_profile(1);
        let text = |p: &Gen2Panel| p.fn_shortcuts().iter().map(|c| format!("{} + {}: {}", c.hold, c.key, gen2::label(&c.action))).collect::<Vec<_>>();
        let list = text(&p);
        for want in ["FN1 + I: Profile 1", "FN1 + Tab: Color+", "FN1 + H: WebDriver", "FN2 + Esc: Reset"] {
            assert!(list.iter().any(|t| t == want), "{want} in {list:?}");
        }
        assert_eq!(list.len(), 12);
        let c = p.fn_shortcuts().into_iter().find(|c| c.action.is_keyboard_reset()).unwrap();
        p.keymap[c.layer][c.slot] = Action::default();
        assert_eq!((text(&p).len(), p.keymap_dirty_layers()), (11, vec![2]));
        // A layer no key opens has no shortcuts.
        let fn1 = slot_of(&p, "FN1");
        p.keymap[0][fn1] = Action::default();
        assert!(text(&p).is_empty());
    }

    /// Lights beyond the printed keys (a logo or side strip) are found by their slots.
    #[test]
    fn lights_outside_the_keys() {
        let slots = [Some(0), None, Some(2)];
        let mut leds = vec![0u8; 15];
        leds[0..3].copy_from_slice(&[9, 9, 9]);
        assert_eq!(extra_lights(&leds, &slots), Vec::<usize>::new());
        leds[5] = 1; // slot 1
        leds[12] = 200; // slot 4
        assert_eq!(extra_lights(&leds, &slots), vec![1, 4]);
    }

    /// Function names on a 1u key: short enough for one line.
    #[test]
    fn function_names_fit_a_key() {
        let f = |c, c2| Action { kind: gen2::kind::FUNCTION, code1: c, code2: c2 };
        for i in gen2::picker().iter().flat_map(|(_, i)| i).filter(|i| i.action.kind == gen2::kind::FUNCTION) {
            let t = cap_text(&i.action);
            assert!((1..=8).contains(&t.len()), "{} -> {t}", i.label);
        }
        assert_eq!((cap_text(&f(250, 0)), cap_text(&f(47, 0)), cap_text(&f(255, 6))), ("Prof 4".to_string(), "Effect+".to_string(), "FN2".to_string()));
        // Anything else keeps its name.
        assert_eq!(cap_text(&Action { kind: gen2::kind::KEY, code1: 0, code2: 4 }), "A");
    }

    /// Key check: fed by the same depth reports as the live view, ends with the page.
    #[test]
    fn key_check_follows_the_keyboard() {
        let mut p = on_profile(2);
        assert!(!p.checking());
        p.start_check();
        assert!(p.checking());
        let (a, fn1) = (p.keymap[0][slot_of(&p, "A")], gen2::fn_key(2, 1));
        p.on_travel(vec![(a, 120), (a, 398), (a, 3), (fn1, 395), (fn1, 0)]);
        let r = p.check_report().unwrap();
        assert_eq!((r.done, r.total, r.short.len()), (2, p.slots.iter().flatten().count(), 0));
        p.set_page(Tab::Keymap);
        assert!(!p.checking() && p.check.is_none());
    }
}
