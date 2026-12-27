//! egui front end.

use std::collections::BTreeSet;
use std::time::{Duration, Instant, SystemTime};

use dd_proto::catalog::{self, CATEGORIES};
use dd_proto::knob::{self, KnobEvent, KnobMap};
use dd_proto::model::KNOB_POS;
use dd_proto::packets::{self, CommonFlags, Travel};
use dd_proto::rtp::{self, MatchMode, RdtPair};
use dd_proto::{gen2, led, pattern};
use dd_proto::{Identity, KeyAction, KeyDef, Keymap, Layer, Model, SLOTS};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use crate::backup;
use crate::saved::{self, Saved};
use crate::device::{self, Cmd, Event, Snapshot, TravelSet, Values};
use crate::store::{self, AgentConfig, AppRule, LightPreset1, Profile, Store};
use crate::sys;
use crate::update;
use crate::theme::{self, pal, Cap, Page, PresetAction, ThemeId, UiFont};

/// Which board family the window shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Board {
    /// A75 Master / Ultra gen-1 (VID 0x352D).
    Gen1,
    /// 2025 A75 Ultra and other VID 0x19F5 boards.
    Gen2,
}

/// Pages of the gen-1 UI (shared list, see `theme::Page`).
type Tab = Page;

/// Last Win and RDT are mutually exclusive (official UI rule).
#[derive(Clone, Copy, PartialEq, Eq)]
enum PairMode {
    Off,
    LastWin,
    Rdt,
}

const DEFAULT_AP: f32 = 2.0;

pub struct App {
    dev: device::Handle,
    gen2: crate::ui2::Gen2Panel,
    board: Board,
    store: Store,

    identity: Option<Identity>,
    model: Model,
    status: String,
    status_is_error: bool,
    busy: bool,

    // Working state; `*_synced` = last value read from the keyboard.
    travel: TravelSet,
    travel_synced: Option<TravelSet>,
    flags: CommonFlags,
    flags_synced: Option<CommonFlags>,
    lw: Vec<(u8, u8)>,
    lw_synced: Option<Vec<(u8, u8)>>,
    rdt: Vec<RdtPair>,
    rdt_synced: Option<Vec<RdtPair>>,
    match_mode: Option<MatchMode>,
    match_synced: Option<Option<MatchMode>>,
    lw_replace: bool,
    lw_replace_synced: Option<bool>,
    /// Onboard profile slot count (firmware >= 81).
    slots: Option<u8>,
    keymap: Keymap,
    keymap_dirty: bool,
    /// Gen-1 knob (app copy; written on Save, not readable).
    knob: KnobMap,
    knob_dirty: bool,
    /// Knob event being edited on the Keymap page (instead of a key).
    knob_event: Option<KnobEvent>,
    /// Cached per model (parsing the embedded JSON every frame is wasteful).
    factory: Keymap,
    layout: Vec<KeyDef>,

    // UI state.
    tab: Tab,
    selected: BTreeSet<u8>,
    layer: Layer,
    /// Pair being built on the Pairs tab: kind and first key.
    pick: Option<(PairMode, Option<u8>)>,
    new_profile_name: String,
    /// Name and keyboard of the 2025-board copies on this PC; `None` until the
    /// Profiles page first needs them. The copies stay in their file.
    saved2: Option<Vec<(String, &'static str)>>,
    /// Demo mode keeps its copies here, never in the user's file.
    saved2_demo: Vec<Saved>,
    /// Replace / Delete of a saved copy waiting for a second click.
    saved_ask: Option<SavedAct>,
    update: UpdateCheck,
    /// `--demo`: fake connected A75 Master, no device I/O.
    demo: bool,
    /// Window icon, also shown in the header.
    icon: Option<egui::TextureHandle>,

    // Apps tab (tray agent).
    agent_cfg: AgentConfig,
    /// Profile name being typed (profile, text as typed).
    profile_edit: Option<(u8, String)>,
    agent_cfg_stamp: Option<SystemTime>,
    agent_running: bool,
    autostart: bool,
    agent_checked: Option<Instant>,
    running_apps: Vec<String>,
    new_rule_exe: String,
    new_rule_slot: u8,

    // Lighting tab (gen-1, write-only: `light` is what Kraken last sent).
    light: store::Lighting1,
    light_paint: [u8; 3],
    light_paint2: [u8; 3],
    light_dir: pattern::Direction,
    light_palette: usize,
    /// Brush stroke in progress: last pointer position.
    light_stroke: Option<Pos2>,
    light_undo: Vec<Vec<[u8; 3]>>,
    /// Pending lighting write and when it may go.
    light_due: Option<Instant>,
    /// Name typed for a new lighting preset.
    light_preset_name: String,
    /// Export / import: file dialog running on a worker thread (export?, chosen path).
    backup_job: Option<std::sync::mpsc::Receiver<(bool, Option<std::path::PathBuf>)>>,
    /// File read and checked, waiting for the user to choose what to import.
    backup_pending: Option<PendingImport>,
    /// Start time and last memory log line (see `log_memory`).
    started: Instant,
    mem_logged: Option<Instant>,
    /// Live key depth (Performance page): switched on, last frame in mm, and
    /// whether the device thread was told to track.
    live_depth: bool,
    depth: Option<Box<device::Values>>,
    tracking_sent: bool,
}

impl App {
    pub fn new(egui_ctx: &egui::Context) -> Self {
        let ctx = egui_ctx.clone();
        let dev = device::spawn(move || ctx.request_repaint());
        let demo_gen2 = std::env::args().any(|a| a == "--demo-gen2");
        let store = Store::load();
        let gen2 = crate::ui2::Gen2Panel::new(egui_ctx.clone(), demo_gen2, store.settings.live_depth);
        let live_depth = store.settings.live_depth;
        // `--theme=` / `--font=` (screenshots) are not saved.
        let theme_id = std::env::args().find_map(|a| a.strip_prefix("--theme=").and_then(ThemeId::from_arg)).unwrap_or(store.settings.theme);
        let font = std::env::args().find_map(|a| a.strip_prefix("--font=").and_then(UiFont::from_arg)).or(store.settings.font);
        theme::apply(egui_ctx, theme_id, font);
        crate::log::set_packet_logging(store.settings.log_packets);
        let model = Model::A75Master;
        let args: Vec<String> = std::env::args().collect();
        let demo = args.iter().any(|a| a == "--demo");
        let mut app = Self {
            dev,
            gen2,
            board: if demo_gen2 { Board::Gen2 } else { Board::Gen1 },
            keymap: store.keymap(model),
            knob: store.knob(model),
            knob_dirty: false,
            knob_event: None,
            light: store.lighting(model),
            store,
            identity: None,
            model,
            status: "Looking for keyboard…".into(),
            status_is_error: false,
            busy: false,
            travel: TravelSet { ap: [DEFAULT_AP; SLOTS], ds: [0.5; SLOTS], us: [0.5; SLOTS] },
            travel_synced: None,
            flags: CommonFlags::default(),
            flags_synced: None,
            lw: Vec::new(),
            lw_synced: None,
            rdt: Vec::new(),
            rdt_synced: None,
            match_mode: None,
            match_synced: None,
            lw_replace: false,
            lw_replace_synced: None,
            slots: None,
            keymap_dirty: false,
            factory: Keymap::factory(model),
            layout: model.layout(),
            tab: Tab::Performance,
            selected: BTreeSet::new(),
            layer: Layer::Default,
            pick: None,
            new_profile_name: String::new(),
            saved2: None,
            saved2_demo: Vec::new(),
            saved_ask: None,
            update: UpdateCheck::Idle,
            demo,
            icon: crate::icon::rgba(64).map(|rgba| {
                egui_ctx.load_texture("kraken", egui::ColorImage::from_rgba_unmultiplied([64, 64], &rgba), egui::TextureOptions::LINEAR)
            }),
            agent_cfg: AgentConfig::load(),
            profile_edit: None,
            agent_cfg_stamp: AgentConfig::stamp(),
            agent_running: false,
            autostart: false,
            agent_checked: None,
            running_apps: Vec::new(),
            new_rule_exe: String::new(),
            new_rule_slot: 0,
            light_paint: [255, 60, 30],
            light_paint2: [0, 60, 255],
            light_dir: pattern::Direction::LeftToRight,
            light_palette: 0,
            light_stroke: None,
            light_undo: Vec::new(),
            light_due: None,
            light_preset_name: String::new(),
            backup_job: None,
            backup_pending: None,
            started: Instant::now(),
            mem_logged: None,
            live_depth,
            depth: None,
            tracking_sent: false,
        };
        if let Some(page) = args.iter().find_map(|a| a.strip_prefix("--tab=")).and_then(Page::from_arg) {
            app.tab = page;
        }
        let rdt_demo = args.iter().any(|a| a == "--tab=rdt");
        // `--import=<file>` opens the import dialog for that file (screenshots / testing).
        let import = args.iter().find_map(|a| a.strip_prefix("--import=")).map(std::path::PathBuf::from);
        if demo {
            app.live_depth = args.iter().any(|a| a == "--live-depth");
            app.enter_demo();
            if rdt_demo {
                app.set_pair_mode(PairMode::Rdt);
                app.pick = None;
            }
        }
        if let Some(path) = import {
            match backup::read(&path) {
                Ok(file) => {
                    let (keyboard, kraken) = (file.keyboard.is_some(), file.kraken.is_some());
                    app.backup_pending = Some(PendingImport { path, file, keyboard, kraken });
                }
                Err(e) => app.set_status(e, true),
            }
        }
        app
    }

    fn enter_demo(&mut self) {
        // Identity reply captured from a real A75 Master (fw 85).
        const ID: [u8; 37] = [
            0xa0, 0x02, 0x00, 0x01, 0x0b, 0x05, 0x04, 0x55, 0x00, 0, 0, 0, 0, 0, 0x01, 0x01, 0x01, 0, 0, 0x01, 0, 0, 0x12,
            0x06, 0x09, 0, 0, 0, 0, 0x01, 0, 0x02, 0, 0x02, 0x02, 0x03, 0x04,
        ];
        let id = Identity::parse(&ID).expect("demo identity");
        let mut t = self.travel.clone();
        for (i, v) in t.ap.iter_mut().enumerate() {
            *v = [2.0, 1.2, 0.6, 0.4, 3.3][i % 5];
        }
        for s in [44, 64, 65, 66] {
            t.ap[s] = 0.2;
            t.ds[s] = 0.05;
            t.us[s] = 0.05;
        }
        let snap = Snapshot {
            identity: id,
            travel: t,
            lw: vec![(64, 66)],
            rdt: vec![RdtPair { main: 44, trigger: 65, active_mm: 0.1, reset_mm: 2.0 }],
            slots: Some(3),
        };
        self.apply_snapshot(snap);
        if self.live_depth {
            // The captured identity has Turbo on, which blocks live depth.
            self.flags.turbo = false;
        }
        match self.tab {
            Tab::Performance if self.live_depth => self.selected.clear(),
            Tab::Performance => self.selected = [44u8, 64, 65, 66].into_iter().collect(),
            Tab::Keymap => {
                self.selected = [63u8].into_iter().collect();
                self.keymap.set(Layer::Default, 63, KeyAction::hid(41));
                self.keymap_dirty = true;
            }
            Tab::Advanced => {
                self.flags.rapid_trigger = true;
                self.lw.push((44, 65));
                self.pick = Some((PairMode::LastWin, Some(43)));
            }
            Tab::Lighting => self.light.custom = true,
            Tab::Profiles | Tab::Settings => {
                // In memory only; not written to agent.json.
                self.agent_cfg = AgentConfig {
                    auto_switch: true,
                    default_slot: Some(0),
                    rules: vec![
                        AppRule { exe: "valorant.exe".into(), slot: 1 },
                        AppRule { exe: "cs2.exe".into(), slot: 2 },
                    ],
                    names: Vec::new(),
                };
            }
        }
        self.set_status("Demo mode — no keyboard I/O", false);
    }

    fn connected_model(&self) -> Option<Model> {
        self.identity.as_ref().and_then(|i| i.model)
    }

    fn key_name(&self, slot: u8) -> &'static str {
        self.layout.iter().find(|k| k.slot == slot).map(|k| k.label).unwrap_or("?")
    }

    // ---------------------------------------------------------- dirty state

    /// Travel tables that differ from the keyboard (at wire resolution).
    fn travel_dirty_kinds(&self) -> Vec<Travel> {
        let Some(s) = &self.travel_synced else { return Vec::new() };
        let diff = |a: &Values, b: &Values, k: Travel| {
            a.iter().zip(b).any(|(x, y)| packets::mm_to_units(k, *x) != packets::mm_to_units(k, *y))
        };
        [(Travel::Ap, &self.travel.ap, &s.ap), (Travel::Ds, &self.travel.ds, &s.ds), (Travel::Us, &self.travel.us, &s.us)]
            .into_iter()
            .filter(|(k, a, b)| diff(a, b, *k))
            .map(|(k, _, _)| k)
            .collect()
    }

    fn travel_dirty(&self) -> bool {
        !self.travel_dirty_kinds().is_empty()
    }

    fn flags_dirty(&self) -> bool {
        self.flags_synced.is_some_and(|f| f != self.flags)
    }

    /// Pair tables are written when their mode is on and the table changed
    /// or the mode is being switched on.
    fn pairs_dirty(&self) -> bool {
        let Some(f) = self.flags_synced else { return false };
        let lw = self.flags.last_win && (!f.last_win || self.lw_synced.as_ref() != Some(&self.lw));
        let rdt = self.flags.rdt && (!f.rdt || !self.rdt_synced.as_ref().is_some_and(|s| same_rdt(s, &self.rdt)));
        lw || rdt
    }

    fn match_dirty(&self) -> bool {
        self.match_synced.is_some_and(|m| m != self.match_mode)
    }

    fn lw_replace_dirty(&self) -> bool {
        self.lw_replace_synced.is_some_and(|v| v != self.lw_replace)
    }

    fn any_dirty(&self) -> bool {
        self.travel_dirty()
            || self.flags_dirty()
            || self.keymap_dirty
            || self.knob_dirty
            || self.pairs_dirty()
            || self.match_dirty()
            || self.lw_replace_dirty()
    }

    fn set_status(&mut self, s: impl Into<String>, err: bool) {
        self.status = s.into();
        self.status_is_error = err;
    }

    // ---------------------------------------------------------- device events

    fn poll_device(&mut self) {
        while let Ok(ev) = self.dev.rx.try_recv() {
            match ev {
                Event::Connected(id) => {
                    match id.model {
                        Some(m) => {
                            if m != self.model {
                                self.model = m;
                                self.factory = Keymap::factory(m);
                                self.layout = m.layout();
                                self.keymap = self.store.keymap(m);
                                self.keymap_dirty = false;
                                self.knob = self.store.knob(m);
                                self.knob_dirty = false;
                                self.knob_event = None;
                                self.light = self.store.lighting(m);
                                self.light_undo.clear();
                                self.selected.clear();
                            }
                            let mut msg = format!("Connected: {} (firmware {})", m.name(), id.firmware_label);
                            if id.upgrade_recommended() {
                                msg.push_str(" — official driver recommends a firmware update");
                            }
                            self.set_status(msg, false);
                        }
                        None => self.set_status(
                            format!(
                                "Unsupported keyboard (type bytes {:02x} {:02x} {:02x}). Only A75 Master/Ultra are supported.",
                                id.type_bytes[0], id.type_bytes[1], id.type_bytes[2]
                            ),
                            true,
                        ),
                    }
                    self.apply_identity(&id);
                    self.identity = Some(id);
                }
                Event::Snapshot(s) => self.apply_snapshot(*s),
                Event::Flags(id) => {
                    self.apply_identity(&id);
                    self.identity = Some(id);
                }
                Event::Disconnected(why) => {
                    self.identity = None;
                    self.travel_synced = None;
                    self.flags_synced = None;
                    self.lw_synced = None;
                    self.rdt_synced = None;
                    self.match_synced = None;
                    self.lw_replace_synced = None;
                    self.slots = None;
                    self.pick = None;
                    self.busy = false;
                    self.depth = None;
                    self.tracking_sent = false;
                    self.set_status(format!("Disconnected ({why}). Looking for keyboard…"), true);
                }
                Event::Travel(t) => {
                    self.travel = (*t).clone();
                    self.travel_synced = Some(*t);
                }
                Event::Pairs { lw, rdt } => {
                    self.lw = lw.clone();
                    self.lw_synced = Some(lw);
                    self.rdt = rdt.clone();
                    self.rdt_synced = Some(rdt);
                }
                Event::Slots(n) => self.slots = Some(n),
                Event::Busy(b) => self.busy = b,
                Event::Done(msg) => self.set_status(msg, false),
                Event::Error(msg) => self.set_status(msg, true),
                Event::Depth(d) => self.depth = Some(d),
                Event::TrackingStopped(msg) => {
                    self.live_depth = false;
                    self.depth = None;
                    self.tracking_sent = false;
                    self.set_status(msg, true);
                }
            }
        }
    }

    fn apply_snapshot(&mut self, s: Snapshot) {
        self.apply_identity(&s.identity);
        self.identity = Some(s.identity);
        self.travel = s.travel.clone();
        self.travel_synced = Some(s.travel);
        self.lw = s.lw.clone();
        self.lw_synced = Some(s.lw);
        self.rdt = s.rdt.clone();
        self.rdt_synced = Some(s.rdt);
        self.slots = s.slots;
        self.pick = None;
    }

    fn apply_identity(&mut self, id: &Identity) {
        let f = CommonFlags {
            turbo: id.turbo,
            rapid_trigger: id.rapid_trigger,
            last_win: id.last_win,
            rdt: id.rdt,
            rt_match: id.rt_match,
        };
        self.flags = f;
        self.flags_synced = Some(f);
        let m = MatchMode::from_wire(id.auto_match_mode);
        self.match_mode = m;
        self.match_synced = Some(m);
        self.lw_replace = id.lw_replace;
        self.lw_replace_synced = Some(id.lw_replace);
    }

    fn save_to_keyboard(&mut self) {
        // Same order as the official driver: switches + actuation, then pair tables.
        let pairs = self.pairs_dirty();
        if self.flags_dirty() {
            self.dev.send(Cmd::SaveCommon(self.flags));
        }
        let kinds = self.travel_dirty_kinds();
        if !kinds.is_empty() {
            self.dev.send(Cmd::SaveTravel { set: Box::new(self.travel.clone()), kinds });
        }
        if self.match_dirty() {
            self.dev.send(Cmd::SetMatchMode(self.match_mode));
        }
        if self.lw_replace_dirty() {
            self.dev.send(Cmd::SetLwReplace(self.lw_replace));
        }
        if pairs {
            self.dev.send(Cmd::SavePairs {
                last_win: self.flags.last_win,
                rdt: self.flags.rdt,
                lw: self.lw.clone(),
                rdt_pairs: self.rdt.clone(),
            });
        }
        if self.keymap_dirty {
            self.dev.send(Cmd::SaveKeymap(Box::new(self.keymap.clone())));
            self.store.set_keymap(self.model, &self.keymap);
            self.keymap_dirty = false;
            self.persist();
        }
        if self.knob_dirty && self.knob_supported() {
            self.dev.send(Cmd::SaveKnob(Box::new(self.knob)));
            self.store.set_knob(self.model, &self.knob);
            self.knob_dirty = false;
            self.persist();
        }
    }

    /// Official driver: knob for A75 Master / Ultra with firmware 0.063+.
    fn knob_supported(&self) -> bool {
        self.demo || self.identity.as_ref().is_some_and(|i| i.model.is_some() && i.firmware >= knob::MIN_FIRMWARE)
    }

    fn persist(&mut self) {
        if self.demo || self.gen2.is_demo() {
            return; // demo edits must not end up in the user's own settings
        }
        if let Err(e) = self.store.save() {
            self.set_page_status(format!("Could not save app state: {e}"), true);
        }
    }

    // ---------------------------------------------------------- lighting

    /// Lighting tab (gen-1). The keyboard can't report its lighting, so this
    /// shows what Kraken last sent; every change goes out straight away.
    /// Effect card (Lighting page): effect, brightness, speed, colour.
    fn lighting_tab(&mut self, ui: &mut egui::Ui) {
        let before = self.light.clone();
        theme::section(ui, "Effect");
        theme::help(
            ui,
            if self.light.sent {
                "Lighting belongs to the current profile."
            } else {
                "The keyboard can't report its current lighting; this shows Kraken's defaults until you pick something."
            },
        );
        if self.flags.turbo {
            theme::note(ui, "Turbo mode is on: the keyboard keeps lighting static until Turbo is off.");
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.add(egui::Button::new("Custom (per key)").selected(self.light.custom).min_size(Vec2::new(110.0, 26.0))).clicked() {
                self.light.custom = true;
            }
            for e in led::EFFECTS {
                let on = !self.light.custom && self.light.effect == e.code;
                if ui.add(egui::Button::new(e.name).selected(on).min_size(Vec2::new(110.0, 26.0))).clicked() {
                    self.light.custom = false;
                    self.light.effect = e.code;
                    if self.light.colour == led::COLOURFUL && !e.colourful {
                        self.light.colour = 1;
                    }
                }
            }
        });
        let fx = if self.light.custom { None } else { led::effect_by_code(self.light.effect) };
        let off = fx.is_some_and(|e| e.code == led::OFF);
        if self.light.custom {
            theme::help(ui, "Custom: every key shows the colour painted on it in Custom colours above.");
        }
        ui.add_space(6.0);
        if !off {
            ui.spacing_mut().slider_width = theme::setting_slider_width(ui);
            theme::setting(ui, "Brightness", "How bright the lights are.", |ui| {
                ui.add(egui::Slider::new(&mut self.light.bright, 0..=led::MAX_LEVEL));
            });
            if !self.light.custom {
                theme::setting(ui, "Speed", "How fast the effect moves.", |ui| {
                    ui.add(egui::Slider::new(&mut self.light.speed, 0..=led::MAX_LEVEL));
                });
            }
        }
        if let Some(e) = fx.filter(|e| e.preset || e.colourful) {
            theme::setting(ui, "Colour", "Colour of the effect.", |ui| {
                if e.colourful && ui.add(egui::Button::new("Colourful").selected(self.light.colour == led::COLOURFUL)).clicked() {
                    self.light.colour = led::COLOURFUL;
                }
                if e.preset {
                    for (i, (name, c)) in led::PRESETS.iter().enumerate() {
                        let idx = i as u8 + 1;
                        let (r, p) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                        ui.painter().rect_filled(r, 4.0, Color32::from_rgb(c[0], c[1], c[2]));
                        let stroke = if self.light.colour == idx { Stroke::new(2.0_f32, pal().text) } else { Stroke::new(1.0_f32, pal().disabled) };
                        ui.painter().rect_stroke(r, 4.0, stroke, StrokeKind::Inside);
                        if p.on_hover_text(*name).clicked() {
                            self.light.colour = idx;
                        }
                    }
                }
            });
        }
        if self.light != before {
            let held = ui.input(|i| i.pointer.primary_down());
            self.light_due = Some(Instant::now() + if held { Duration::from_millis(150) } else { Duration::ZERO });
        }
    }

    /// Lighting presets (saved on this PC): one click applies a look live.
    fn light_presets(&mut self, ui: &mut egui::Ui) {
        let model = self.model;
        let idx: Vec<usize> = self.store.light_presets.iter().enumerate().filter(|(_, p)| p.model == model).map(|(i, _)| i).collect();
        let names: Vec<String> = idx.iter().map(|&i| self.store.light_presets[i].name.clone()).collect();
        let active = idx.iter().position(|&i| same_look(&self.store.light_presets[i].light, &self.light));
        let Some(action) = theme::presets_row(ui, &names, active, &mut self.light_preset_name) else { return };
        match action {
            PresetAction::Apply(n) => {
                let mut l = self.store.light_presets[idx[n]].light.clone();
                l.sent = self.light.sent;
                l.keys.resize(SLOTS, [255, 255, 255]);
                if l.keys != self.light.keys {
                    self.push_light_undo(self.light.keys.clone());
                }
                self.light = l;
                // light_live sends it and saves it as the current lighting.
                self.light_due = Some(Instant::now());
                self.set_status(format!("Lighting preset '{}' applied", names[n]), false);
                return;
            }
            PresetAction::Save(name) => {
                let p = LightPreset1 { name: name.clone(), model, light: self.light.clone() };
                match self.store.light_presets.iter_mut().find(|q| q.model == model && q.name == name) {
                    Some(q) => *q = p,
                    None => self.store.light_presets.push(p),
                }
                self.set_status(format!("Lighting preset '{name}' saved"), false);
            }
            PresetAction::Replace(n) => {
                self.store.light_presets[idx[n]].light = self.light.clone();
                self.set_status(format!("Lighting preset '{}' replaced with the current lighting", names[n]), false);
            }
            PresetAction::Delete(n) => {
                self.store.light_presets.remove(idx[n]);
                self.set_status(format!("Lighting preset '{}' deleted", names[n]), false);
            }
        }
        self.persist();
    }

    /// Custom colours card: brush, fill, undo, highlight groups and generated patterns.
    fn light_custom_tools(&mut self, ui: &mut egui::Ui) {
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
            if ui.add_enabled(!self.light_undo.is_empty(), egui::Button::new("Undo")).clicked() {
                if let Some(prev) = self.light_undo.pop() {
                    self.light.keys = prev;
                    self.light_due = Some(Instant::now());
                }
            }
            if ui.button("Fill all keys").on_hover_text("Paint every key with the brush colour").clicked() {
                let all = vec![Some(self.light_paint); self.layout.len()];
                self.set_light_keys(&all);
            }
        });
        theme::help(ui, "Click or drag across keys to paint, right-click a key to pick its colour. Undo steps back one change.");
        ui.separator();
        theme::setting(ui, "Brush", "The colour you paint with.", |ui| {
            ui.color_edit_button_srgb(&mut self.light_paint);
            for c in SWATCHES {
                let (r, p) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                ui.painter().rect_filled(r, 4.0, Color32::from_rgb(c[0], c[1], c[2]));
                let stroke = if self.light_paint == c { Stroke::new(2.0_f32, pal().text) } else { Stroke::new(1.0_f32, pal().disabled) };
                ui.painter().rect_stroke(r, 4.0, stroke, StrokeKind::Inside);
                if p.clicked() {
                    self.light_paint = c;
                }
            }
        });
        theme::setting(ui, "Highlight", "Paints a group of keys with the brush colour.", |ui| {
            ui.horizontal_wrapped(|ui| {
                for g in pattern::Group::ALL {
                    if ui.button(g.label()).clicked() {
                        // Groups go by what the key sends in the factory layout.
                        let per_key: Vec<_> = self
                            .layout
                            .iter()
                            .map(|k| self.factory.get(Layer::Default, k.slot as usize).usage().is_some_and(|u| g.contains(u)).then_some(self.light_paint))
                            .collect();
                        self.set_light_keys(&per_key);
                    }
                }
            });
        });
        let centres: Vec<[f32; 2]> = self.layout.iter().map(|k| [k.x + k.w / 2.0, k.y + k.h / 2.0]).collect();
        let mut generated = None;
        theme::setting(ui, "Second colour", "Gradient, Stripes and Checker use the brush and this colour.", |ui| {
            ui.color_edit_button_srgb(&mut self.light_paint2);
        });
        theme::setting(ui, "Pattern", "Repaints every key at once, along the direction picked here.", |ui| {
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("g1pattern_dir").selected_text(self.light_dir.label()).show_ui(ui, |ui| {
                    for d in pattern::Direction::ALL {
                        ui.selectable_value(&mut self.light_dir, d, d.label());
                    }
                });
                if ui.button("Gradient").on_hover_text("Brush colour to the second colour").clicked() {
                    generated = Some(pattern::gradient(&centres, self.light_dir, self.light_paint, self.light_paint2));
                }
                if ui.button("Stripes").on_hover_text("Brush / second colour: rows, columns, diagonals or rings").clicked() {
                    generated = Some(pattern::stripes(&centres, self.light_dir, self.light_paint, self.light_paint2));
                }
                if ui.button("Checker").on_hover_text("Brush / second colour checkerboard").clicked() {
                    generated = Some(pattern::checker(&centres, self.light_paint, self.light_paint2));
                }
                if ui.button("Rainbow").clicked() {
                    generated = Some(pattern::rainbow(&centres, self.light_dir, 5.0 / 6.0, 0.0));
                }
                if ui.button("Random").clicked() {
                    let seed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
                    generated = Some(pattern::random(centres.len(), seed));
                }
            });
        });
        theme::setting(ui, "Palette", "Three-colour blend along the pattern direction.", |ui| {
            let name = |i: usize| pattern::PRESETS.get(i).map_or("?", |p| p.0);
            egui::ComboBox::from_id_salt("g1palette").selected_text(name(self.light_palette)).show_ui(ui, |ui| {
                for i in 0..pattern::PRESETS.len() {
                    ui.selectable_value(&mut self.light_palette, i, name(i));
                }
            });
            if ui.button("Apply palette").clicked() {
                if let Some((_, stops)) = pattern::PRESETS.get(self.light_palette) {
                    generated = Some(pattern::palette(&centres, self.light_dir, stops));
                }
            }
        });
        if let Some(colors) = generated {
            let per_key: Vec<_> = colors.into_iter().map(Some).collect();
            self.set_light_keys(&per_key);
        }
    }

    fn push_light_undo(&mut self, keys: Vec<[u8; 3]>) {
        self.light_undo.push(keys);
        if self.light_undo.len() > 30 {
            self.light_undo.remove(0);
        }
    }

    /// Sets per-key colours by layout index (`None` = leave) as one undo step, sent live.
    fn set_light_keys(&mut self, per_key: &[Option<[u8; 3]>]) {
        let before = self.light.keys.clone();
        for (k, c) in self.layout.iter().zip(per_key) {
            if let (Some(c), Some(dst)) = (c, self.light.keys.get_mut(k.slot as usize)) {
                *dst = *c;
            }
        }
        if self.light.keys != before {
            self.push_light_undo(before);
            self.light_due = Some(Instant::now());
        }
    }

    /// Brush stroke on the keyboard: starts with a primary press on it (not
    /// under a popup), paints every key crossed until release.
    fn light_paint_stroke(&mut self, ui: &egui::Ui, area: Rect, keys: &[KeyDef], origin: Pos2, unit: f32, gap: f32) {
        let (pos, down, pressed) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.pointer.primary_pressed()));
        if self.light_stroke.is_none() && pressed && ui.rect_contains_pointer(area) {
            self.push_light_undo(self.light.keys.clone());
            self.light_stroke = pos;
        }
        let Some(prev) = self.light_stroke else { return };
        if let Some(p) = pos {
            let steps = ((p - prev).length() / (unit * 0.2)).ceil().max(1.0) as usize;
            let mut changed = false;
            for n in 0..=steps {
                let q = prev + (p - prev) * (n as f32 / steps as f32);
                if let Some(k) = keys.iter().find(|k| key_rect(origin, unit, gap, k).contains(q)) {
                    if let Some(c) = self.light.keys.get_mut(k.slot as usize) {
                        if *c != self.light_paint {
                            *c = self.light_paint;
                            changed = true;
                        }
                    }
                }
            }
            if changed {
                self.light_due = Some(Instant::now());
            }
            self.light_stroke = Some(p);
        }
        if !down {
            self.light_stroke = None;
            if self.light_undo.last() == Some(&self.light.keys) {
                self.light_undo.pop();
            } else {
                self.store.set_lighting(self.model, &self.light);
                self.persist();
            }
        }
    }

    /// Sends pending lighting: at once for clicks and painting (also
    /// mid-stroke), a held slider after a short pause; one write in flight.
    fn light_live(&mut self, ctx: &egui::Context) {
        let Some(due) = self.light_due else { return };
        let now = Instant::now();
        let held = ctx.input(|i| i.pointer.primary_down());
        if self.busy || (held && self.light_stroke.is_none() && now < due) {
            ctx.request_repaint_after(due.saturating_duration_since(now).max(Duration::from_millis(30)));
            return;
        }
        self.light_due = None;
        self.light.sent = true;
        if !self.demo && self.identity.is_some() {
            let (packets, what) = if self.light.custom {
                let keys: Vec<(u8, [u8; 3])> =
                    self.layout.iter().map(|k| (k.slot, self.light.keys.get(k.slot as usize).copied().unwrap_or([0; 3]))).collect();
                (led::custom(&keys, self.light.bright), "Key colours")
            } else {
                (vec![led::effect(self.light.effect, self.light.speed, self.light.bright, self.light.colour)], "Lighting")
            };
            self.dev.send(Cmd::Lighting { packets, what });
            self.busy = true;
        }
        if self.light_stroke.is_none() {
            self.store.set_lighting(self.model, &self.light);
            self.persist();
        }
    }

    // ---------------------------------------------------------- switch rules

    fn pair_mode(&self) -> PairMode {
        if self.flags.last_win {
            PairMode::LastWin
        } else if self.flags.rdt {
            PairMode::Rdt
        } else {
            PairMode::Off
        }
    }

    /// Official rules: LW/RDT exclusive; either one forces Rapid Trigger on
    /// and Turbo off ("Turbo mode cannot be used under LW and RDT functions").
    fn set_pair_mode(&mut self, mode: PairMode) {
        self.flags.last_win = mode == PairMode::LastWin;
        self.flags.rdt = mode == PairMode::Rdt;
        if mode != PairMode::Off {
            self.flags.rapid_trigger = true;
            self.flags.turbo = false;
        }
        if self.pick.is_some_and(|(k, _)| k != mode) {
            self.pick = None;
        }
    }

    // ---------------------------------------------------------- UI

    /// Reload / Save and the unsaved count (header, left).
    fn actions(&mut self, ui: &mut egui::Ui) {
        let p = pal();
        let ready = self.connected_model().is_some() && !self.busy && !self.demo;
        let dirty = self.any_dirty();
        let unsaved = self.unsaved_count().max(dirty as usize);
        if ui
            .add_enabled(ready, egui::Button::new("Reload from keyboard"))
            .on_hover_text("Reads the keyboard again and replaces unsaved changes. The keymap and lighting stay as shown here (the keyboard can't report them).")
            .clicked()
        {
            self.dev.send(Cmd::Refresh);
        }
        if theme::primary_button(ui, ready && dirty, "Save to keyboard").clicked() {
            self.save_to_keyboard();
        }
        if self.busy {
            ui.spinner();
        }
        if unsaved > 0 {
            theme::dot(ui, p.unsaved);
            let text = if unsaved == 1 { "1 unsaved change".to_string() } else { format!("{unsaved} unsaved changes") };
            ui.label(egui::RichText::new(text).color(p.unsaved));
        }
    }

    /// Keyboard pill and profile (header, right-to-left). Returns the pill.
    fn device_info(&self, ui: &mut egui::Ui, switch: bool, compact: bool) -> egui::Response {
        let p = pal();
        let profile = match (&self.identity, self.slots, self.connected_model()) {
            (Some(id), Some(_), Some(m)) => Some(self.agent_cfg.profile_text(Some(m.name()), id.profile_index)),
            _ => None,
        };
        if let Some(t) = profile.as_ref().filter(|_| !compact) {
            ui.label(egui::RichText::new(t).color(p.muted));
        }
        let (dot, name, state) = match (&self.identity, self.connected_model()) {
            (Some(_), Some(m)) => (p.accent, m.name().to_string(), "Connected"),
            (Some(_), None) => (p.unsaved, "Unsupported keyboard".to_string(), ""),
            (None, _) => (p.disabled, "No keyboard found".to_string(), ""),
        };
        let mut tip: Vec<String> = Vec::new();
        if let Some(id) = &self.identity {
            tip.push(format!("Firmware {}", id.firmware_label));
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

    fn unsaved_count(&self) -> usize {
        [self.travel_dirty(), self.flags_dirty(), self.pairs_dirty() || self.lw_replace_dirty(), self.match_dirty(), self.keymap_dirty || self.knob_dirty]
            .into_iter()
            .filter(|d| *d)
            .count()
    }

    /// Amber dot in the page menu.
    fn page_dirty(&self, page: Tab) -> bool {
        match page {
            Tab::Performance => self.travel_dirty() || self.flags_dirty() || self.match_dirty(),
            Tab::Keymap => self.keymap_dirty || self.knob_dirty,
            Tab::Advanced => self.pairs_dirty() || self.lw_replace_dirty(),
            _ => false,
        }
    }

    fn diagnostics(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "Troubleshooting");
        theme::help(ui, "log.txt holds what happened; send it with your report. For problems with the keyboard itself, turn on the detailed log, repeat the steps and send packets.txt too.");
        let was = self.store.settings.log_packets;
        theme::switch_row(ui, &mut self.store.settings.log_packets, "Detailed log for bug reports", "Leave it off unless you are reporting a keyboard problem.");
        if self.store.settings.log_packets != was {
            crate::log::set_packet_logging(self.store.settings.log_packets);
            self.persist();
        }
        if ui.button("Open log folder").clicked() {
            let _ = std::fs::create_dir_all(crate::log::dir());
            let _ = std::process::Command::new("explorer").arg(crate::log::dir()).spawn();
        }
    }

    /// Whole-keyboard switches (Performance page).
    fn keyboard_switches(&mut self, ui: &mut egui::Ui) {
        let rt = theme::switch_row(
            ui,
            &mut self.flags.rapid_trigger,
            "Rapid Trigger",
            "Resets a key as soon as it starts rising, so you can press again without letting go fully.",
        );
        if rt.changed() && !self.flags.rapid_trigger {
            self.set_pair_mode(PairMode::Off);
        }
        let turbo = theme::switch_row(ui, &mut self.flags.turbo, "Turbo", "Fastest response. Lighting stays still and key pairs turn off while Turbo is on.");
        if turbo.changed() && self.flags.turbo && self.pair_mode() != PairMode::Off {
            self.set_pair_mode(PairMode::Off);
            self.set_status("Turbo can't be used with Last Win / RDT — key pairs turned off", false);
        }
        let rtm = theme::switch_row(ui, &mut self.flags.rt_match, "RT Match", "Lets the keyboard tune Rapid Trigger for you.");
        if rtm.changed() && !self.flags.rt_match {
            // Official: turning RT Match off also clears the auto mode (255).
            self.match_mode = None;
        }
        if self.flags.rt_match {
            theme::setting(ui, "RT Match mode", "", |ui| {
                egui::ComboBox::from_id_salt("match_mode")
                    .selected_text(self.match_mode.map_or("Manual", MatchMode::name))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.match_mode, None, "Manual");
                        for m in MatchMode::ALL {
                            ui.selectable_value(&mut self.match_mode, Some(m), m.name()).on_hover_text(m.help());
                        }
                    });
            });
        }
    }

    /// Off / Last Win / RDT (Advanced keys page).
    fn pair_mode_picker(&mut self, ui: &mut egui::Ui) {
        let before = self.pair_mode();
        let mut mode = before;
        theme::section(ui, "Key pairs");
        theme::help(ui, "Two keys that work together. The keyboard runs one kind at a time.");
        ui.separator();
        theme::setting(ui, "Mode", "Both modes need Rapid Trigger and turn Turbo off.", |ui| {
            ui.selectable_value(&mut mode, PairMode::Off, "Off");
            ui.selectable_value(&mut mode, PairMode::LastWin, "Last Win")
                .on_hover_text("When both keys of a pair are held, the last one pressed wins.");
            ui.selectable_value(&mut mode, PairMode::Rdt, "RDT")
                .on_hover_text("Release Dual-Trigger: releasing the press key triggers the release key.");
        });
        if mode != before {
            self.set_pair_mode(mode);
        }
        if self.flags.last_win {
            theme::switch_row(ui, &mut self.lw_replace, "Full replace", "Official 'Replace full action' option for Last Win.");
        }
    }

    /// Keyboard name the profile names belong to (page shown, connected or demo).
    fn profile_board(&self) -> Option<&'static str> {
        match self.board {
            Board::Gen2 => self.gen2.profile().map(|(b, _)| b),
            Board::Gen1 => self.connected_model().or(self.demo.then_some(self.model)).map(|m| m.name()),
        }
    }

    /// One row per profile on the keyboard: number, name (typed in place), and
    /// the current one or a Switch button. Returns the profile to switch to.
    fn profile_rows(&mut self, ui: &mut egui::Ui, board: &'static str, count: u8, cur: u8, can_switch: bool) -> Option<u8> {
        let mut switch = None;
        let mut renamed = false;
        egui::Grid::new("profile_rows").num_columns(3).min_col_width(12.0).spacing([12.0, 8.0]).show(ui, |ui| {
            for i in 0..count {
                ui.label(egui::RichText::new((i + 1).to_string()).color(if i == cur { pal().text } else { pal().muted }));
                let mut text = match &self.profile_edit {
                    Some((e, t)) if *e == i => t.clone(), // as typed: the stored name is trimmed
                    _ => self.agent_cfg.profile_name(board, i).unwrap_or_default().to_string(),
                };
                let default = store::default_profile_name(board, i).unwrap_or("Name");
                let field = egui::TextEdit::singleline(&mut text).hint_text(theme::hint(default)).char_limit(store::PROFILE_NAME_MAX);
                // Fixed size: a grid column would squeeze the field to its first width.
                let r = ui.add_sized([200.0, 24.0], field);
                if r.changed() {
                    renamed |= self.agent_cfg.set_profile_name(board, i, &text);
                    self.profile_edit = Some((i, text));
                }
                if r.lost_focus() {
                    self.profile_edit = None;
                }
                if i == cur {
                    ui.horizontal(|ui| {
                        theme::dot(ui, pal().accent);
                        ui.label("In use");
                    });
                } else if ui.add_enabled(can_switch, egui::Button::new("Switch")).clicked() {
                    switch = Some(i);
                }
                ui.end_row();
            }
        });
        if renamed {
            self.save_agent_cfg();
        }
        switch
    }

    fn slot_selector(&mut self, ui: &mut egui::Ui, n: u8) {
        theme::section(ui, "Profiles on the keyboard");
        let cur = self.identity.as_ref().map_or(0, |i| i.profile_index);
        let dirty = self.any_dirty();
        let can = !self.busy && !dirty && !self.demo && self.connected_model().is_some();
        if let Some(index) = self.profile_board().and_then(|b| self.profile_rows(ui, b, n, cur, can)) {
            self.dev.send(Cmd::SelectSlot { index, count: n });
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(can && n < rtp::MAX_SLOTS, egui::Button::new("Add profile")).clicked() {
                self.dev.send(Cmd::SetSlotCount(n + 1));
            }
            let can_remove = can && n > 1 && cur + 1 < n;
            if ui.add_enabled(can_remove, egui::Button::new("Remove last")).on_hover_text("Removes the last profile").clicked() {
                self.dev.send(Cmd::SetSlotCount(n - 1));
            }
        });
        theme::help(ui, if dirty { "Save or reload first to switch profiles." } else { "Each profile keeps its own key settings on the keyboard. Names are kept on this PC and shown in the tray menu." });
    }

    /// Profiles card of the 2025 boards.
    fn gen2_profiles(&mut self, ui: &mut egui::Ui) {
        let Some((board, cur)) = self.gen2.profile() else { return };
        let can = self.gen2.can_switch_profile();
        theme::section(ui, "Profiles on the keyboard");
        if let Some(i) = self.profile_rows(ui, board, gen2::PROFILES, cur, can) {
            self.gen2.switch_profile(i);
        }
        let help = if self.gen2.dirty() {
            "Save or reload first to switch profiles."
        } else {
            "Each profile has its own keys, travel and lighting. Names are kept on this PC and shown in the tray menu."
        };
        theme::help(ui, help);
    }

    // ------------------------------------------------- saved on this PC

    /// "Saved on this PC" card (Profiles page, both boards).
    fn saved_card(&mut self, ui: &mut egui::Ui) {
        let gen2 = self.board == Board::Gen2;
        if gen2 && self.gen2.profile().is_none() {
            return; // copies belong to a keyboard; which one isn't known yet
        }
        theme::section(ui, "Saved on this PC");
        theme::help(
            ui,
            if gen2 {
                "Copies of everything on the keyboard pages, as many as you like. Load one, check the pages, then press Save to keyboard. To copy a profile to another one: save it here, switch, load it."
            } else {
                "Copies of your settings kept on this computer. Load one, then press Save to keyboard."
            },
        );
        let names = self.saved_names();
        let can_load = !(gen2 && self.gen2.busy());
        let mut act = None;
        if !names.is_empty() {
            egui::Grid::new("saved_rows").num_columns(2).min_col_width(200.0).spacing([12.0, 8.0]).show(ui, |ui| {
                for name in &names {
                    ui.label(name);
                    ui.horizontal(|ui| match &self.saved_ask {
                        Some(ask) if ask.name() == name => {
                            let (question, yes) = match ask {
                                SavedAct::Replace(_) => ("Replace with what the pages show now?", "Replace"),
                                _ => ("Delete this copy?", "Delete"),
                            };
                            ui.label(question);
                            if ui.button(yes).clicked() {
                                act = self.saved_ask.clone();
                            }
                            if ui.button("Cancel").clicked() {
                                act = Some(SavedAct::Cancel);
                            }
                        }
                        _ => {
                            if ui.add_enabled(can_load, egui::Button::new("Load")).clicked() {
                                act = Some(SavedAct::Load(name.clone()));
                            }
                            if ui.button("Replace").on_hover_text("Overwrite this copy with what the pages show now").clicked() {
                                act = Some(SavedAct::Ask(Box::new(SavedAct::Replace(name.clone()))));
                            }
                            if ui.button("Delete").clicked() {
                                act = Some(SavedAct::Ask(Box::new(SavedAct::Delete(name.clone()))));
                            }
                        }
                    });
                    ui.end_row();
                }
            });
            ui.add_space(4.0);
        }
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.new_profile_name).hint_text(theme::hint("Name, e.g. FPS")).char_limit(saved::NAME_MAX);
            let r = ui.add_sized([200.0, 24.0], field);
            let name = self.new_profile_name.trim().to_string();
            let exists = names.contains(&name);
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !exists;
            let b = egui::Button::new(if exists { "Replace copy" } else { "Save a copy" });
            if ui.add_enabled(!name.is_empty(), b).clicked() || (enter && !name.is_empty()) {
                act = Some(SavedAct::Replace(name));
                self.new_profile_name.clear();
            }
        });
        if let Some(a) = act {
            self.saved_act(a);
        }
    }

    /// Names of the copies for the keyboard shown.
    fn saved_names(&mut self) -> Vec<String> {
        if self.board == Board::Gen1 {
            return self.store.profiles.iter().filter(|p| p.model == self.model).map(|p| p.name.clone()).collect();
        }
        let Some((board, _)) = self.gen2.profile() else { return Vec::new() };
        if self.saved2.is_none() {
            let list = self.saved2_load();
            if let Err(e) = &list {
                self.set_page_status(format!("Could not read the profiles saved on this PC: {e}"), true);
            }
            self.saved2_index(&list.unwrap_or_default());
        }
        self.saved2.iter().flatten().filter(|(_, b)| *b == board).map(|(n, _)| n.clone()).collect()
    }

    fn saved2_load(&self) -> std::io::Result<Vec<Saved>> {
        if self.gen2.is_demo() {
            return Ok(self.saved2_demo.clone());
        }
        saved::load(&saved::path())
    }

    fn saved2_store(&mut self, list: Vec<Saved>) -> std::io::Result<()> {
        if !self.gen2.is_demo() {
            saved::save(&saved::path(), &list)?;
        }
        self.saved2_index(&list);
        if self.gen2.is_demo() {
            self.saved2_demo = list;
        }
        Ok(())
    }

    fn saved2_index(&mut self, list: &[Saved]) {
        let known = |b: &str| gen2::BOARDS.iter().find(|k| k.name == b).map(|k| k.name);
        self.saved2 = Some(list.iter().filter_map(|s| Some((s.name.clone(), known(&s.keyboard.board)?))).collect());
    }

    /// Status line of the board whose pages are shown: for everything that isn't
    /// news from the original board itself (`set_status` alone is invisible while
    /// a 2025 board is shown).
    /// Also logged: these are the results of what the user did.
    fn set_page_status(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        crate::log::line(format!("window: {}{text}", if error { "error: " } else { "" }));
        match self.board {
            Board::Gen1 => self.set_status(text, error),
            Board::Gen2 => self.gen2.set_status(text, error),
        }
    }

    fn saved_act(&mut self, act: SavedAct) {
        self.saved_ask = None;
        if let SavedAct::Ask(a) = act {
            self.saved_ask = Some(*a);
            return;
        }
        let r = match self.board {
            Board::Gen1 => Ok(self.saved_act1(act)),
            Board::Gen2 => self.saved_act2(act),
        };
        match r {
            Ok(Some(text)) => self.set_page_status(text, false),
            Ok(None) => {}
            Err(e) => self.set_page_status(e, true),
        }
    }

    /// Original A75: copies live in `state.json`.
    fn saved_act1(&mut self, act: SavedAct) -> Option<String> {
        let find = |s: &Store, name: &str, model| s.profiles.iter().position(|p| p.name == name && p.model == model);
        match act {
            SavedAct::Load(name) => {
                let p = self.store.profiles[find(&self.store, &name, self.model)?].clone();
                self.travel.ap.copy_from_slice(&p.ap);
                self.travel.ds.copy_from_slice(&p.ds);
                self.travel.us.copy_from_slice(&p.us);
                self.flags = p.flags;
                // Profiles from before pair support carry no tables: keep the current ones.
                if !p.lw.is_empty() {
                    self.lw = p.lw;
                }
                if !p.rdt.is_empty() {
                    self.rdt = p.rdt;
                }
                self.match_mode = p.match_mode;
                self.lw_replace = p.lw_replace;
                self.keymap_dirty |= self.keymap != p.keymap;
                self.keymap = p.keymap;
                Some(format!("Loaded '{name}'. Press Save to keyboard to use it"))
            }
            SavedAct::Replace(name) => {
                let p = self.working_profile(name.clone());
                match find(&self.store, &name, self.model) {
                    Some(i) => self.store.profiles[i] = p,
                    None => self.store.profiles.push(p),
                }
                self.persist();
                Some(format!("Saved '{name}' on this PC"))
            }
            SavedAct::Delete(name) => {
                self.store.profiles.remove(find(&self.store, &name, self.model)?);
                self.persist();
                Some(format!("Deleted '{name}'"))
            }
            SavedAct::Ask(_) | SavedAct::Cancel => None,
        }
    }

    /// 2025 boards: copies live in their own file, in the back-up format, and go
    /// through the same checks as an import when loaded.
    fn saved_act2(&mut self, act: SavedAct) -> Result<Option<String>, String> {
        let Some((board, profile)) = self.gen2.profile() else { return Ok(None) };
        if matches!(act, SavedAct::Ask(_) | SavedAct::Cancel) {
            return Ok(None);
        }
        let mut list = self.saved2_load().map_err(|e| format!("Could not read the profiles saved on this PC: {e}"))?;
        let text = match act {
            SavedAct::Load(name) => {
                let Some(s) = list.into_iter().find(|s| s.is(board, &name)) else { return Err(format!("'{name}' is no longer there")) };
                let notes = self.gen2.import_backup(&s.keyboard)?;
                if !s.keyboard.macros.is_empty() {
                    saved::set_macro_names(&mut self.store.macro_names, board, profile, &s.macro_names);
                    self.persist();
                }
                let notes = if notes.is_empty() { String::new() } else { format!(" ({})", notes.join("; ")) };
                let next = if self.gen2.dirty() { ". Press Save to keyboard to use it" } else { ": the keyboard already has these settings" };
                return Ok(Some(format!("Loaded '{name}'{next}{notes}")));
            }
            SavedAct::Replace(name) => {
                let Some(keyboard) = self.gen2.export_backup() else { return Ok(None) };
                let macro_names = saved::macro_names(&self.store.macro_names, board, profile);
                saved::put(&mut list, Saved { name: name.clone(), keyboard, macro_names });
                format!("Saved '{name}' on this PC")
            }
            SavedAct::Delete(name) => {
                list.retain(|s| !s.is(board, &name));
                format!("Deleted '{name}'")
            }
            SavedAct::Ask(_) | SavedAct::Cancel => return Ok(None),
        };
        self.saved2_store(list).map_err(|e| format!("Could not save on this PC: {e}"))?;
        Ok(Some(text))
    }

    /// Everything on the gen-1 keyboard pages as shown now (unsaved edits included).
    fn working_profile(&self, name: String) -> Profile {
        Profile {
            name,
            model: self.model,
            ap: self.travel.ap.to_vec(),
            ds: self.travel.ds.to_vec(),
            us: self.travel.us.to_vec(),
            flags: self.flags,
            keymap: self.keymap.clone(),
            lw: self.lw.clone(),
            rdt: self.rdt.clone(),
            match_mode: self.match_mode,
            lw_replace: self.lw_replace,
        }
    }

    /// Badge shown on a key in the Pairs tab.
    fn pair_tag(&self, slot: u8) -> Option<String> {
        if self.flags.last_win {
            if let Some(i) = self.lw.iter().position(|&(a, b)| a == slot || b == slot) {
                return Some(format!("LW{}", i + 1));
            }
        }
        if self.flags.rdt {
            for (i, p) in self.rdt.iter().enumerate() {
                if p.main == slot {
                    return Some(format!("R{} press", i + 1));
                }
                if p.trigger == slot {
                    return Some(format!("R{} release", i + 1));
                }
            }
        }
        None
    }

    fn keyboard(&mut self, ui: &mut egui::Ui) {
        let keys = std::mem::take(&mut self.layout);
        let unit = theme::key_unit(ui);
        let size = Vec2::new(16.25 * unit, 6.5 * unit);
        let drag_select = self.tab == Tab::Performance;
        let (resp, painter) = ui.allocate_painter(size, if drag_select { Sense::click_and_drag() } else { Sense::click() });
        theme::plate(&painter, resp.rect);
        let origin = resp.rect.min;
        let gap = (unit * 0.06).max(2.0);
        let ctrl = ui.input(|i| i.modifiers.ctrl || i.modifiers.command || i.modifiers.shift);
        let mut clicked = None;
        let mut right_clicked = None;

        // Knob (not a key). On the Keymap page it can be clicked to remap its six actions.
        let kc = origin + Vec2::new((KNOB_POS.0 + 0.5) * unit, (KNOB_POS.1 + 0.5) * unit);
        let knob_page = self.tab == Tab::Keymap;
        let knob_resp = knob_page.then(|| {
            ui.interact(Rect::from_center_size(kc, Vec2::splat(unit * 0.9)), ui.id().with("knob"), Sense::click())
                .on_hover_text("Knob: click to choose what turning and pressing it does")
        });
        let knob_ring = if knob_page && self.knob_event.is_some() {
            pal().accent
        } else if knob_page && self.knob.iter().any(Option::is_some) {
            pal().key_tag
        } else if knob_resp.as_ref().is_some_and(|r| r.hovered()) {
            pal().text
        } else {
            pal().key_top
        };
        painter.circle(kc, unit * 0.45, pal().key_skirt, Stroke::new(2.0_f32, knob_ring));
        if knob_resp.as_ref().is_some_and(|r| r.clicked()) {
            self.selected.clear();
            self.knob_event = Some(self.knob_event.unwrap_or(KnobEvent::RotateRight));
        }

        // Keys inside a dragged box (Performance): shown selected while dragging,
        // selected on release (added to the selection with Ctrl / Shift).
        let marquee = drag_select.then(|| theme::marquee(ui, &resp)).flatten();
        let boxed: BTreeSet<u8> = marquee.map_or_else(BTreeSet::new, |(m, _)| {
            keys.iter().filter(|k| key_rect(origin, unit, gap, k).intersects(m)).map(|k| k.slot).collect()
        });
        let factory_layer = self.factory.layers[self.layer as usize];
        let picked = self.pick.and_then(|(_, first)| first);
        let small = FontId::proportional(theme::key_font(unit, 0.22, 9.0, 13.0));
        let big = FontId::proportional(theme::key_font(unit, 0.26, 10.0, 15.0));
        let tiny = FontId::proportional(theme::key_font(unit, 0.18, 8.0, 11.0));
        for key in &keys {
            let rect = key_rect(origin, unit, gap, key);
            let id = ui.id().with(("key", key.slot));
            let r = ui.interact(rect, id, Sense::click());
            if r.clicked() {
                clicked = Some(key.slot);
            }
            if r.secondary_clicked() {
                right_clicked = Some(key.slot);
            }
            let slot = key.slot as usize;
            let (selected, accent) = match self.tab {
                Tab::Performance if marquee.is_some() => (boxed.contains(&key.slot) || (ctrl && self.selected.contains(&key.slot)), false),
                Tab::Performance => (self.selected.contains(&key.slot), false),
                Tab::Keymap => (self.selected.contains(&key.slot), self.keymap.get(self.layer, slot) != factory_layer[slot]),
                Tab::Advanced => (picked == Some(key.slot), false),
                Tab::Lighting | Tab::Profiles | Tab::Settings => (false, false),
            };
            let tag = if self.tab == Tab::Advanced { self.pair_tag(key.slot) } else { None };
            let key_color = (self.tab == Tab::Lighting && self.light.custom).then(|| self.light.keys.get(slot).copied()).flatten();
            let edge = if accent || tag.is_some() { Some(pal().key_tag) } else { None };
            let cap = Cap { fill: key_color.map(|c| Color32::from_rgb(c[0], c[1], c[2])), selected, hovered: r.hovered(), edge, empty: false };
            // Text goes on the top face.
            let rect = theme::keycap(&painter, rect, cap);
            let pad = unit * 0.06;
            let live = (self.tab == Tab::Performance && self.live_depth).then(|| self.depth.as_ref().map(|d| d[slot])).flatten();
            if let Some(mm) = live {
                theme::depth_overlay(&painter, rect, mm, self.travel.ap[slot]);
            }
            match self.tab {
                Tab::Performance => {
                    let name = painter.text(rect.left_top() + Vec2::splat(pad), Align2::LEFT_TOP, key.label, small.clone(), pal().key_legend);
                    let ap = self.travel.ap[slot];
                    let value = painter.text(rect.left_bottom() + Vec2::new(pad, -pad), Align2::LEFT_BOTTOM, format!("{ap:.2}"), big.clone(), ap_color(ap));
                    let (ds, us) = (self.travel.ds[slot], self.travel.us[slot]);
                    let rt = self.flags.rapid_trigger;
                    // Press / release sensitivity between name and value, only where it fits;
                    // 0 = keyboard default, not shown. The tooltip always has all values.
                    if rt && (ds > 0.0 || us > 0.0) {
                        let fmt = |v: f32| if v > 0.0 { theme::mm(v) } else { "-".into() };
                        let space = Rect::from_x_y_ranges(name.left()..=rect.right() - pad, name.bottom() + 1.0..=value.top() - 1.0);
                        theme::key_text_if_fits(&painter, space, format!("{} {}", fmt(ds), fmt(us)), FontId::proportional(theme::key_font(unit, 0.16, 8.0, 11.0)), pal().muted);
                    }
                    let tip = if rt {
                        format!("{}: actuation {} mm, press {}, release {}", key.label, theme::mm(ap), theme::mm(ds), theme::mm(us))
                    } else {
                        format!("{}: actuation {} mm", key.label, theme::mm(ap))
                    };
                    let tip = match live {
                        Some(mm) => format!("{tip}\nNow pressed {} mm", theme::mm(mm)),
                        None => tip,
                    };
                    let _ = r.clone().on_hover_text(tip);
                }
                Tab::Keymap => {
                    painter.text(rect.left_top() + Vec2::splat(pad), Align2::LEFT_TOP, key.label, small.clone(), pal().muted);
                    let action = self.keymap.get(self.layer, slot);
                    let text = if action.is_none() { "—".to_string() } else { catalog::label(action) };
                    let color = if accent { pal().key_tag } else { pal().text };
                    painter.text(rect.center() + Vec2::new(0.0, unit * 0.12), Align2::CENTER_CENTER, text, big.clone(), color);
                }
                Tab::Profiles | Tab::Settings => {}
                Tab::Lighting => {
                    // Dark text on light keys.
                    let ink = key_color.map_or(pal().key_legend, |c| theme::ink_on(Color32::from_rgb(c[0], c[1], c[2])));
                    painter.text(rect.left_top() + Vec2::splat(pad), Align2::LEFT_TOP, key.label, small.clone(), ink);
                }
                Tab::Advanced => {
                    let label_color = if tag.is_some() || selected { pal().text } else { pal().muted };
                    painter.text(rect.left_top() + Vec2::splat(pad), Align2::LEFT_TOP, key.label, small.clone(), label_color);
                    if let Some(t) = tag {
                        painter.text(rect.left_bottom() + Vec2::new(pad, -pad), Align2::LEFT_BOTTOM, t, tiny.clone(), pal().key_tag);
                    }
                }
            }
        }
        if let Some((m, done)) = marquee {
            theme::paint_marquee(&painter, m);
            if done {
                if !ctrl {
                    self.selected.clear();
                }
                self.selected.extend(boxed);
            }
        }
        if self.tab == Tab::Lighting && self.light.custom {
            if let Some(c) = right_clicked.and_then(|s| self.light.keys.get(s as usize)) {
                self.light_paint = *c;
            }
            self.light_paint_stroke(ui, resp.rect, &keys, origin, unit, gap);
        }
        self.layout = keys;
        match clicked {
            Some(slot) => self.click_key(slot, ctrl),
            None if resp.clicked() && !ctrl => self.selected.clear(),
            None => {}
        }
    }

    fn click_key(&mut self, slot: u8, additive: bool) {
        match (self.tab, additive) {
            (Tab::Advanced, _) => self.pick_key(slot),
            (Tab::Lighting | Tab::Profiles | Tab::Settings, _) => {}
            (Tab::Keymap, _) | (Tab::Performance, false) => {
                self.knob_event = None;
                let only_this = self.selected.len() == 1 && self.selected.contains(&slot);
                self.selected.clear();
                if !only_this {
                    self.selected.insert(slot);
                }
            }
            (Tab::Performance, true) => {
                if !self.selected.remove(&slot) {
                    self.selected.insert(slot);
                }
            }
        }
    }

    fn slot_paired(&self, kind: PairMode, slot: u8) -> bool {
        match kind {
            PairMode::LastWin => self.lw.iter().any(|&(a, b)| a == slot || b == slot),
            PairMode::Rdt => self.rdt.iter().any(|p| p.main == slot || p.trigger == slot),
            PairMode::Off => false,
        }
    }

    fn pick_key(&mut self, slot: u8) {
        let Some((kind, first)) = self.pick else { return };
        if first == Some(slot) {
            self.pick = Some((kind, None));
            return;
        }
        if self.slot_paired(kind, slot) {
            self.set_status(format!("{} is already in a pair", self.key_name(slot)), true);
            return;
        }
        match first {
            None => self.pick = Some((kind, Some(slot))),
            Some(a) => {
                match kind {
                    PairMode::LastWin => self.lw.push((a, slot)),
                    PairMode::Rdt => self.rdt.push(RdtPair::new(a, slot)),
                    PairMode::Off => {}
                }
                self.pick = None;
            }
        }
    }

    fn performance_editor(&mut self, ui: &mut egui::Ui) {
        if ui.available_width() > 860.0 {
            ui.columns(2, |c| {
                theme::card(&mut c[0], |ui| self.travel_card(ui));
                theme::card(&mut c[1], |ui| self.switches_card(ui));
            });
        } else {
            theme::card(ui, |ui| self.travel_card(ui));
            theme::card(ui, |ui| self.switches_card(ui));
        }
    }

    fn switches_card(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "Whole keyboard");
        theme::help(ui, "These apply to every key.");
        ui.separator();
        self.keyboard_switches(ui);
        ui.separator();
        self.live_depth_switch(ui);
    }

    /// Turbo as the keyboard has it now (the official driver doesn't track depth with Turbo on).
    fn turbo_on_keyboard(&self) -> bool {
        if self.demo {
            self.flags.turbo
        } else {
            self.identity.as_ref().is_some_and(|i| i.turbo)
        }
    }

    fn live_depth_switch(&mut self, ui: &mut egui::Ui) {
        let turbo = self.turbo_on_keyboard();
        let was = self.live_depth;
        ui.add_enabled_ui(!turbo, |ui| {
            theme::switch_row(
                ui,
                &mut self.live_depth,
                "Show live key depth",
                "Press keys on your keyboard to see how far each one goes down. The shading changes colour once a key passes its actuation point (the line across it).",
            );
        });
        if turbo {
            theme::help(ui, "Live key depth needs Turbo off (saved to the keyboard).");
        }
        if self.live_depth != was {
            self.save_live_depth(self.live_depth);
        }
    }

    /// Remembers "Show live key depth" for the next start (both boards). Not in demo mode.
    fn save_live_depth(&mut self, on: bool) {
        self.live_depth = on;
        self.gen2.set_live_depth(on);
        if !self.demo && !self.gen2.is_demo() && self.store.settings.live_depth != on {
            self.store.settings.live_depth = on;
            self.persist();
        }
    }

    /// Starts or stops depth tracking on the device thread to match the page.
    fn sync_tracking(&mut self, ctx: &egui::Context) {
        let want = self.live_depth && self.tab == Tab::Performance && self.board == Board::Gen1 && !self.turbo_on_keyboard();
        if self.demo {
            self.demo_depth(want, ctx);
            return;
        }
        let want = want && self.identity.as_ref().is_some_and(|i| i.model.is_some());
        if want != self.tracking_sent {
            self.dev.send(Cmd::Tracking(want));
            self.tracking_sent = want;
            if !want {
                self.depth = None;
            }
        }
    }

    /// Demo mode: W, A, S and D move up and down so the view can be checked without a keyboard.
    fn demo_depth(&mut self, on: bool, ctx: &egui::Context) {
        if !on {
            self.depth = None;
            return;
        }
        let t = self.started.elapsed().as_secs_f32();
        let mut d = [0f32; SLOTS];
        for (i, name) in ["W", "A", "S", "D"].iter().enumerate() {
            if let Some(k) = self.layout.iter().find(|k| k.label == *name) {
                let phase = t * 1.3 + i as f32 * 1.7;
                d[k.slot as usize] = ((phase.sin() * 0.5 + 0.5) * 3.6 - 0.3).clamp(0.0, 3.3);
            }
        }
        self.depth = Some(Box::new(d));
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }

    fn travel_card(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            theme::section(ui, "Selected keys");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("None").clicked() {
                    self.selected.clear();
                }
                if ui.button("WASD").clicked() {
                    self.selected = [44u8, 64, 65, 66].into_iter().collect();
                }
                if ui.button("All").clicked() {
                    self.selected = self.layout.iter().map(|k| k.slot).collect();
                }
            });
        });
        if self.selected.is_empty() {
            theme::help(ui, "Click a key on the keyboard to change it, or drag a box around several. Ctrl+click adds more keys.");
            return;
        }
        let names: Vec<&str> = self.selected.iter().take(6).map(|&s| self.key_name(s)).collect();
        let more = self.selected.len().saturating_sub(names.len());
        let list = if more > 0 { format!("{} and {more} more", names.join(", ")) } else { names.join(", ") };
        theme::help(ui, format!("{list}. Ctrl+click adds more keys."));
        ui.separator();
        let sel: Vec<usize> = self.selected.iter().map(|&s| s as usize).collect();
        let avg = |v: &Values| sel.iter().map(|&s| v[s]).sum::<f32>() / sel.len() as f32;
        let mixed = |v: &Values| sel.iter().any(|&s| (v[s] - v[sel[0]]).abs() > 0.004);
        let w = ui.available_width();
        ui.spacing_mut().slider_width = (w - (w * 0.42).clamp(170.0, 340.0) - 110.0).clamp(110.0, 360.0);
        for (kind, name, help) in [
            (Travel::Ap, "Actuation point", "How far down the key goes before it registers. Lower is faster; higher avoids accidental presses."),
            (Travel::Ds, "Press sensitivity", "Rapid Trigger: how far you press again to re-trigger the key."),
            (Travel::Us, "Release sensitivity", "Rapid Trigger: how far the key rises before it resets."),
        ] {
            // DS/US 0 = keyboard default (official range 0..3.1).
            let (lo, hi) = kind.range_mm();
            let values = match kind {
                Travel::Ap => &mut self.travel.ap,
                Travel::Ds => &mut self.travel.ds,
                Travel::Us => &mut self.travel.us,
            };
            let mut v = avg(values);
            let label = if mixed(values) { format!("{name} (mixed)") } else { name.to_string() };
            theme::setting(ui, &label, help, |ui| {
                let slider = egui::Slider::new(&mut v, lo..=hi).step_by(0.01);
                let slider = if kind == Travel::Ap {
                    slider.fixed_decimals(2).suffix(" mm")
                } else {
                    slider
                        .custom_formatter(|v, _| if v <= 0.0 { "default".into() } else { format!("{v:.2} mm") })
                        .custom_parser(|t| {
                            let t = t.trim().trim_end_matches("mm").trim();
                            if t.eq_ignore_ascii_case("default") {
                                Some(0.0)
                            } else {
                                t.parse().ok()
                            }
                        })
                };
                if ui.add(slider).changed() {
                    for &s in &sel {
                        values[s] = v;
                    }
                }
            });
        }
        if !self.flags.rapid_trigger {
            theme::help(ui, "Rapid Trigger is off, so the two sensitivity values are not used yet.");
        }
    }

    fn remap_editor(&mut self, ui: &mut egui::Ui) {
        if let Some(ev) = self.knob_event {
            self.knob_editor(ui, ev);
            return;
        }
        let layer = self.layer.name();
        theme::setting(ui, "Layer", "The keymap can't be read from the keyboard; Save writes all three layers exactly as shown here.", |ui| {
            for l in Layer::ALL {
                ui.selectable_value(&mut self.layer, l, l.name());
            }
            ui.separator();
            let reset = ui.button("Reset to factory").on_hover_text(format!("Puts every key on the {layer} layer back to the factory layout."));
            if reset.clicked() {
                self.keymap.layers[self.layer as usize] = self.factory.layers[self.layer as usize];
                self.keymap_dirty = true;
            }
        });
        if self.knob_supported() {
            theme::setting(ui, "Knob", "Six actions, the same on every layer. Or click the knob on the keyboard.", |ui| {
                if ui.button("Edit knob actions").clicked() {
                    self.knob_event = Some(KnobEvent::RotateRight);
                    self.selected.clear();
                }
                let changed = self.knob.iter().filter(|a| a.is_some()).count();
                if changed > 0 {
                    ui.label(theme::hint(&format!("{changed} changed")));
                }
            });
        }
        ui.separator();
        let Some(&slot) = self.selected.iter().next() else {
            theme::section(ui, "Selected key");
            theme::help(ui, "Click a key on the keyboard, then pick what it should send.");
            return;
        };
        let s = slot as usize;
        let factory = self.factory.get(self.layer, s);
        let current = self.keymap.get(self.layer, s);
        let name = self.key_name(slot);
        theme::section_with(ui, &format!("{name} · {} layer", self.layer.name()), |ui| {
            if ui.add_enabled(!current.is_none(), egui::Button::new("Clear")).on_hover_text("Sends nothing").clicked() {
                self.keymap.set(self.layer, s, KeyAction::NONE);
                self.keymap_dirty = true;
            }
            if ui.add_enabled(current != factory, egui::Button::new("Restore")).on_hover_text("Back to the factory action").clicked() {
                self.keymap.set(self.layer, s, factory);
                self.keymap_dirty = true;
            }
        });
        theme::help(
            ui,
            format!("Sends {}. Factory: {}. Pick a new action below.", none_dash(catalog::label(current)), none_dash(catalog::label(factory))),
        );
        ui.add_space(4.0);
        // The page scrolls; no inner scroll area, so the keyboard keeps its size.
        ui.scope(|ui| {
            for cat in CATEGORIES {
                egui::CollapsingHeader::new(cat.name).default_open(true).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for item in cat.items {
                            let on = item.action == current;
                            if ui.add(egui::Button::new(item.label).selected(on).min_size(Vec2::new(40.0, 24.0))).clicked() {
                                self.keymap.set(self.layer, s, item.action);
                                self.keymap_dirty = true;
                            }
                        }
                    });
                });
            }
        });
    }

    fn knob_editor(&mut self, ui: &mut egui::Ui, ev: KnobEvent) {
        if !self.knob_supported() {
            theme::help(ui, "Knob remapping needs keyboard firmware 0.063 or newer.");
            return;
        }
        let any = self.knob.iter().any(Option::is_some);
        theme::section_with(ui, "Knob", |ui| {
            if ui.button("Back to keys").clicked() {
                self.knob_event = None;
            }
            if ui.add_enabled(any, egui::Button::new("Reset all")).on_hover_text("Every knob action back to the knob's own").clicked() {
                self.knob = [None; 6];
                self.knob_dirty = true;
            }
        });
        theme::help(ui, "The knob works the same on every layer. It can't be read from the keyboard; Save writes all six knob actions as shown here.");
        ui.separator();
        theme::setting(ui, "Action", "A dot marks actions changed from the knob's own.", |ui| {
            ui.horizontal_wrapped(|ui| {
                for e in KnobEvent::ALL {
                    let mapped = self.knob[e.index()].is_some();
                    let text = if mapped { format!("{} •", e.name()) } else { e.name().to_string() };
                    if ui.selectable_label(e == ev, text).clicked() {
                        self.knob_event = Some(e);
                    }
                }
            });
        });
        let i = ev.index();
        let current = self.knob[i];
        ui.separator();
        theme::section_with(ui, ev.name(), |ui| {
            if ui.add_enabled(current.is_some(), egui::Button::new("Use knob's own action")).clicked() {
                self.knob[i] = None;
                self.knob_dirty = true;
            }
        });
        theme::help(ui, format!("Sends {}. Pick a new action below.", current.map_or("the knob's own action".to_string(), catalog::label)));
        ui.add_space(4.0);
        ui.scope(|ui| {
            for cat in CATEGORIES {
                egui::CollapsingHeader::new(cat.name).id_salt(("knob", cat.name)).default_open(true).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for item in cat.items {
                            let on = Some(item.action) == current;
                            if ui.add(egui::Button::new(item.label).selected(on).min_size(Vec2::new(40.0, 24.0))).clicked() {
                                self.knob[i] = Some(item.action);
                                self.knob_dirty = true;
                            }
                        }
                    });
                });
            }
        });
    }

    /// Pairs of the chosen mode (Advanced keys page, second card).
    fn pairs_editor(&mut self, ui: &mut egui::Ui) {
        let mode = self.pair_mode();
        let (title, doc, count, max) = match mode {
            PairMode::Off => return,
            PairMode::LastWin => (
                "Last Win pairs",
                "When both keys of a pair are held, the last one pressed wins.",
                self.lw.len(),
                rtp::MAX_LW_PAIRS,
            ),
            PairMode::Rdt => (
                "Release Dual-Trigger pairs",
                "Releasing the press key triggers the release key.",
                self.rdt.len(),
                rtp::MAX_RDT_PAIRS,
            ),
        };
        let picking = self.pick.is_some();
        theme::section_with(ui, title, |ui| {
            if ui.add_enabled(count < max && !picking, egui::Button::new("Add pair")).clicked() {
                self.pick = Some((mode, None));
            }
        });
        theme::help(ui, format!("{doc} {count} of {max} pairs used."));
        if let Some((_, first)) = self.pick {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let text = match first {
                    None => "Click the first key on the keyboard above.".to_string(),
                    Some(a) if mode == PairMode::Rdt => format!("Press key: {} — now click the release key.", self.key_name(a)),
                    Some(a) => format!("{} picked — now click the second key.", self.key_name(a)),
                };
                theme::note(ui, text);
                if ui.button("Cancel").clicked() {
                    self.pick = None;
                }
            });
        }
        ui.separator();
        if count == 0 {
            theme::help(ui, "No pairs yet. Add pair, then click two keys.");
            return;
        }
        let mut remove = None;
        let layout = &self.layout;
        let name = |s: u8| layout.iter().find(|k| k.slot == s).map(|k| k.label).unwrap_or("?");
        let tag = |t: String| egui::RichText::new(t).color(pal().key_tag);
        match mode {
            PairMode::LastWin => {
                egui::Grid::new("lw_pairs").num_columns(3).spacing([14.0, 6.0]).striped(true).show(ui, |ui| {
                    for (i, &(a, b)) in self.lw.iter().enumerate() {
                        ui.label(tag(format!("LW{}", i + 1)));
                        ui.label(theme::strong(format!("{} + {}", name(a), name(b))));
                        if ui.small_button("Remove").clicked() {
                            remove = Some(i);
                        }
                        ui.end_row();
                    }
                });
            }
            PairMode::Rdt => {
                ui.spacing_mut().slider_width = 180.0;
                egui::Grid::new("rdt_pairs").num_columns(5).spacing([14.0, 8.0]).striped(true).show(ui, |ui| {
                    ui.label("");
                    ui.label(theme::hint("Press → release key"));
                    ui.label(theme::hint("Trigger point"));
                    ui.label(theme::hint("Reset point"));
                    ui.label("");
                    ui.end_row();
                    for (i, p) in self.rdt.iter_mut().enumerate() {
                        ui.label(tag(format!("R{}", i + 1)));
                        ui.label(theme::strong(format!("{} → {}", name(p.main), name(p.trigger))));
                        let (lo, hi) = RdtPair::ACTIVE_RANGE;
                        ui.add(egui::Slider::new(&mut p.active_mm, lo..=hi).step_by(0.01).fixed_decimals(2).suffix(" mm"))
                            .on_hover_text("How far the press key goes down before the release key can trigger.");
                        let (lo, hi) = RdtPair::RESET_RANGE;
                        ui.add(egui::Slider::new(&mut p.reset_mm, lo..=hi).step_by(0.01).fixed_decimals(2).suffix(" mm"))
                            .on_hover_text("How far the press key rises before the pair resets.");
                        if ui.small_button("Remove").clicked() {
                            remove = Some(i);
                        }
                        ui.end_row();
                    }
                });
            }
            PairMode::Off => {}
        }
        if let Some(i) = remove {
            match mode {
                PairMode::LastWin => {
                    self.lw.remove(i);
                }
                PairMode::Rdt => {
                    self.rdt.remove(i);
                }
                PairMode::Off => {}
            }
        }
    }

    // ---------------------------------------------------------- Apps tab

    /// Agent / autostart state and agent.json edits from the tray, at most once a second.
    fn refresh_agent_status(&mut self) {
        if self.agent_checked.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.agent_checked = Some(Instant::now());
        self.agent_running = sys::agent_running();
        self.autostart = sys::autostart_enabled();
        let stamp = AgentConfig::stamp();
        if stamp != self.agent_cfg_stamp {
            self.agent_cfg = AgentConfig::load();
            self.agent_cfg_stamp = stamp;
        }
    }

    fn start_agent(&mut self) {
        match sys::spawn_self(&["--agent"]) {
            Ok(()) => self.set_page_status("Tray agent started", false),
            Err(e) => self.set_page_status(format!("Could not start tray agent: {e}"), true),
        }
        // Its window appears a moment later; re-check on the next tick.
        self.agent_checked = Some(Instant::now() - Duration::from_millis(700));
    }

    fn save_agent_cfg(&mut self) {
        if self.demo || self.gen2.is_demo() {
            return; // demo rules and names must not replace the user's own
        }
        match self.agent_cfg.save() {
            Ok(()) => {
                self.agent_cfg_stamp = AgentConfig::stamp();
                let c = &self.agent_cfg;
                let on = if c.auto_switch { "on" } else { "off" };
                crate::log::line(format!("window: saved per-app switching {on}, {} rules, {} profile names", c.rules.len(), c.names.len()));
            }
            Err(e) => self.set_page_status(format!("Could not save agent settings: {e}"), true),
        }
        if self.agent_cfg.auto_switch && !self.agent_running {
            self.start_agent();
        }
    }

    /// Tray agent and Start with Windows (Settings page, both boards).
    fn tray_settings(&mut self, ui: &mut egui::Ui) {
        self.refresh_agent_status();
        if self.running_apps.is_empty() {
            self.running_apps = sys::running_apps();
        }
        ui.ctx().request_repaint_after(Duration::from_secs(1));

        theme::section(ui, "Tray and startup");
        ui.horizontal(|ui| {
            let (dot, text) = if self.agent_running {
                (pal().accent, "Running in the tray")
            } else {
                (pal().disabled, "Not running")
            };
            let (r, p) = ui.allocate_painter(Vec2::splat(14.0), Sense::hover());
            p.circle_filled(r.rect.center(), 5.0, dot);
            ui.label(text);
            if self.agent_running {
                if ui.button("Stop").clicked() {
                    sys::stop_agent();
                    self.agent_checked = Some(Instant::now() - Duration::from_millis(700));
                }
            } else if ui.add_enabled(!self.demo, egui::Button::new("Start")).clicked() {
                self.start_agent();
            }
        });
        theme::help(ui, "Runs without a window: a tray icon with a profile menu. It opens the keyboard only to switch profiles.");
        let mut autostart = self.autostart;
        theme::switch_row(ui, &mut autostart, "Start with Windows", "Starts the tray agent when you sign in.");
        if autostart != self.autostart {
            match sys::set_autostart(autostart) {
                Ok(()) => {
                    self.autostart = autostart;
                    if autostart && !self.agent_running {
                        self.start_agent();
                    }
                }
                Err(e) => self.set_page_status(format!("Start with Windows: {e}"), true),
            }
        }

    }

    /// Per-app profile rules (Profiles page, both boards).
    fn per_app(&mut self, ui: &mut egui::Ui) {
        self.refresh_agent_status();
        if self.running_apps.is_empty() {
            self.running_apps = sys::running_apps();
        }
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        theme::section(ui, "Switch profile per app");
        theme::help(ui, "The tray agent switches to the profile you pick whenever that app comes to the front.");
        // Rules are profile numbers, used with whichever keyboard is connected.
        let known = if self.board == Board::Gen2 { Some(gen2::PROFILES) } else { self.slots };
        let count = known.unwrap_or(rtp::MAX_SLOTS);
        let board = self.profile_board();
        // A rule may name a profile the connected keyboard doesn't have.
        let last = self.agent_cfg.rules.iter().map(|r| r.slot).chain(self.agent_cfg.default_slot).chain([count, self.new_rule_slot]).max().unwrap_or(count);
        let texts: Vec<String> = (0..=last).map(|i| self.agent_cfg.profile_text(board, i)).collect();
        let slot_text = |slot: Option<u8>| match slot {
            Some(i) => texts.get(i as usize).cloned().unwrap_or_default(),
            None => "Keep current profile".to_string(),
        };
        if known.is_none() {
            theme::help(ui, "Profile count unknown (keyboard not connected, or firmware older than 0.081).");
        }
        let was = self.agent_cfg.auto_switch;
        theme::switch_row(ui, &mut self.agent_cfg.auto_switch, "Switch profile to match the app in front", "The rules below only work while this is on.");
        let mut changed = self.agent_cfg.auto_switch != was;
        ui.horizontal(|ui| {
            ui.label("Apps without a rule:");
            egui::ComboBox::from_id_salt("default_slot")
                .selected_text(slot_text(self.agent_cfg.default_slot))
                .show_ui(ui, |ui| {
                    changed |= ui.selectable_value(&mut self.agent_cfg.default_slot, None, slot_text(None)).changed();
                    for i in 0..count {
                        changed |= ui.selectable_value(&mut self.agent_cfg.default_slot, Some(i), slot_text(Some(i))).changed();
                    }
                });
        });

        ui.add_space(6.0);
        let mut remove = None;
        egui::Grid::new("rules").num_columns(3).spacing([16.0, 6.0]).striped(true).show(ui, |ui| {
            for (i, r) in self.agent_cfg.rules.iter_mut().enumerate() {
                ui.label(&r.exe);
                egui::ComboBox::from_id_salt(("rule", i)).selected_text(slot_text(Some(r.slot))).show_ui(ui, |ui| {
                    for s in 0..count.max(r.slot + 1) {
                        changed |= ui.selectable_value(&mut r.slot, s, slot_text(Some(s))).changed();
                    }
                });
                if ui.small_button("Remove").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = remove {
            self.agent_cfg.rules.remove(i);
            changed = true;
        }

        // Wraps: a long profile name makes the row wider than a small window.
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("running").selected_text("Running apps").width(180.0).show_ui(ui, |ui| {
                for app in &self.running_apps {
                    if ui.selectable_label(self.new_rule_exe == *app, app).clicked() {
                        self.new_rule_exe = app.clone();
                    }
                }
            });
            if ui.small_button("Refresh").clicked() {
                self.running_apps = sys::running_apps();
            }
            ui.add(egui::TextEdit::singleline(&mut self.new_rule_exe).hint_text(theme::hint("game.exe")).desired_width(170.0));
            theme::wrap_for(ui, if self.agent_cfg.names.is_empty() { 170.0 } else { 300.0 });
            egui::ComboBox::from_id_salt("new_rule_slot").selected_text(slot_text(Some(self.new_rule_slot))).show_ui(ui, |ui| {
                for s in 0..count {
                    ui.selectable_value(&mut self.new_rule_slot, s, slot_text(Some(s)));
                }
            });
            let exe = store::normalize_exe(&self.new_rule_exe);
            let dup = self.agent_cfg.rules.iter().any(|r| r.exe == exe);
            if ui.add_enabled(!exe.is_empty() && !dup, egui::Button::new("Add rule")).clicked() {
                self.agent_cfg.rules.push(AppRule { exe, slot: self.new_rule_slot });
                self.new_rule_exe.clear();
                changed = true;
            }
        });
        if changed {
            self.save_agent_cfg();
        }
        ui.add_space(6.0);
        theme::help(ui, "Kraken Control itself never switches profiles; only the tray agent does.");
        if !self.agent_cfg.auto_switch && !self.agent_cfg.rules.is_empty() {
            theme::note(ui, "These rules do nothing yet: turn on Switch profile to match the app in front.");
        }
        if self.agent_cfg.auto_switch && !self.agent_running {
            theme::note(ui, "Per-app switching needs the tray agent running (Settings › Tray and startup).");
        }
    }
}

/// "Check for updates" (Settings).
enum UpdateCheck {
    Idle,
    Running(std::sync::mpsc::Receiver<Result<update::Answer, String>>),
    Done(Result<update::Answer, String>),
}

/// What the user did with a copy saved on this PC (by name).
#[derive(Clone)]
enum SavedAct {
    Load(String),
    /// Save under this name, replacing a copy that has it.
    Replace(String),
    Delete(String),
    /// Ask first.
    Ask(Box<SavedAct>),
    Cancel,
}

impl SavedAct {
    fn name(&self) -> &str {
        match self {
            SavedAct::Load(n) | SavedAct::Replace(n) | SavedAct::Delete(n) => n,
            SavedAct::Ask(a) => a.name(),
            SavedAct::Cancel => "",
        }
    }
}

impl App {
    /// Follows whichever board is connected; with both, keeps the user's choice.
    fn pick_board(&mut self) {
        let g1 = self.connected_model().is_some() || (self.demo && self.board == Board::Gen1);
        let g2 = self.gen2.connected.is_some();
        match self.board {
            Board::Gen1 if !g1 && g2 => self.board = Board::Gen2,
            Board::Gen2 if !g2 && g1 => self.board = Board::Gen1,
            _ => {}
        }
    }

}

impl App {
    fn set_tab(&mut self, page: Tab) {
        if page == Tab::Keymap && self.selected.len() > 1 {
            let first = *self.selected.iter().next().unwrap();
            self.selected = [first].into_iter().collect();
        }
        self.tab = page;
        self.pick = None;
    }

    fn page_blurb(&self) -> &'static str {
        match self.tab {
            Tab::Performance => "Choose how far each key travels before it registers, and how quickly it resets.",
            Tab::Keymap => "Change what each key sends. Click a key, then pick its new action.",
            Tab::Advanced => "Pair two keys: the last one pressed wins, or releasing one triggers the other.",
            Tab::Lighting => "Changes show on the keyboard straight away. No need to save.",
            Tab::Profiles => "Switch between profiles on the keyboard, keep copies on this PC, and switch automatically per app.",
            Tab::Settings => "Look of the app, the tray icon and troubleshooting.",
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.set_min_height(34.0);
            // Narrow window: the profile moves into the keyboard tooltip.
            let compact = ui.available_width() < 1100.0;
            let gen2 = self.board == Board::Gen2;
            if gen2 {
                self.gen2.actions(ui);
            } else {
                self.actions(ui);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // With both keyboards plugged in, the pill switches between them.
                let both = self.connected_model().is_some() && self.gen2.connected.is_some();
                let pill = if gen2 { self.gen2.device_info(ui, both, compact, &self.agent_cfg) } else { self.device_info(ui, both, compact) };
                if both && pill.clicked() {
                    self.board = if gen2 { Board::Gen1 } else { Board::Gen2 };
                }
            });
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        let (text, err) = if self.board == Board::Gen2 { self.gen2.status() } else { (self.status.as_str(), self.status_is_error) };
        ui.horizontal(|ui| theme::status_line(ui, text, err));
    }

    /// Appearance and troubleshooting cards (Settings page, both boards).
    fn common_settings(&mut self, ui: &mut egui::Ui) {
        theme::card(ui, |ui| {
            theme::section(ui, "Appearance");
            let mut id = theme::current();
            theme::setting(
                ui,
                "Theme",
                "Dark Grey is the default. The Colour-blind themes keep every state apart with any type of colour blindness and mark selected keys with a thick outline.",
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for t in ThemeId::ALL {
                            ui.selectable_value(&mut id, t, t.name());
                        }
                    });
                },
            );
            let mut font = self.store.settings.font;
            theme::setting(ui, "Font", "Free, open-licensed fonts, each sized to fit the same space. Theme's font follows the theme.", |ui| {
                let theme_font = id.font().name();
                let text = font.map_or(format!("Theme's font ({theme_font})"), |f| f.name().to_string());
                egui::ComboBox::from_id_salt("ui_font").width(240.0).selected_text(text).show_ui(ui, |ui| {
                    ui.selectable_value(&mut font, None, format!("Theme's font ({theme_font})"));
                    for f in UiFont::ALL {
                        ui.selectable_value(&mut font, Some(f), f.name());
                    }
                });
            });
            if id != theme::current() || font != self.store.settings.font {
                theme::apply(ui.ctx(), id, font);
                ui.ctx().request_repaint();
                self.store.settings.theme = id;
                self.store.settings.font = font;
                self.persist();
            }
        });
        theme::card(ui, |ui| self.renderer_setting(ui));
        theme::card(ui, |ui| self.update_setting(ui));
        theme::card(ui, |ui| {
            self.diagnostics(ui);
            ui.add_space(4.0);
            let atlas = ui.ctx().fonts(|f| f.font_image_size());
            theme::help(ui, format!("Memory: {}", crate::mem::summary(atlas)));
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        });
    }

    /// Software / GPU drawing (Settings › Performance); applies at the next start.
    fn renderer_setting(&mut self, ui: &mut egui::Ui) {
        use store::Renderer;
        theme::section(ui, "Drawing");
        let mut r = self.store.settings.renderer;
        theme::setting(
            ui,
            "Draw the window with",
            "Processor uses far less memory: the graphics driver isn't loaded. Graphics card can feel smoother on very large screens.",
            |ui| {
                ui.selectable_value(&mut r, Renderer::Software, "Processor (low memory)");
                ui.selectable_value(&mut r, Renderer::Gpu, "Graphics card");
            },
        );
        if r != self.store.settings.renderer {
            self.store.settings.renderer = r;
            self.persist();
        }
        let running = if crate::soft::active() { Renderer::Software } else { Renderer::Gpu };
        if r != running {
            ui.horizontal(|ui| {
                theme::note(ui, "Takes effect when Kraken Control restarts.");
                if ui.button("Restart now").clicked() {
                    match sys::spawn_self(&["--restarted"]) {
                        Ok(()) => std::process::exit(0),
                        Err(e) => self.set_page_status(format!("Could not restart: {e}"), true),
                    }
                }
            });
        }
    }

    /// Version card: asks GitHub only when the button is pressed.
    fn update_setting(&mut self, ui: &mut egui::Ui) {
        if let UpdateCheck::Running(rx) = &self.update {
            match rx.try_recv() {
                Ok(r) => self.update = UpdateCheck::Done(r),
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(_) => self.update = UpdateCheck::Done(Err("The check stopped unexpectedly".into())),
            }
        }
        theme::section(ui, "Updates");
        let mut start = false;
        let mut open = false;
        theme::setting(
            ui,
            concat!("Kraken Control ", env!("CARGO_PKG_VERSION")),
            "Asks GitHub for the newest version when you press the button. Kraken Control never goes online by itself and installs nothing.",
            |ui| {
                let running = matches!(self.update, UpdateCheck::Running(_));
                let text = if running { "Checking…" } else { "Check for updates" };
                start = ui.add_enabled(!running, egui::Button::new(text)).clicked();
            },
        );
        // On a line of its own: next to the button it doesn't fit a small window.
        match &self.update {
            UpdateCheck::Done(Ok(update::Answer::UpToDate)) => {
                ui.label("This is the newest version.");
            }
            UpdateCheck::Done(Ok(update::Answer::Newer(v))) => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Version {v} is available."));
                    open = ui.button("Open download page").clicked();
                });
            }
            UpdateCheck::Done(Err(e)) => theme::note(ui, e),
            UpdateCheck::Idle | UpdateCheck::Running(_) => {}
        }
        if open {
            sys::open_url(update::PAGE);
        }
        if start {
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(update::check());
                ctx.request_repaint();
            });
            self.update = UpdateCheck::Running(rx);
        }
    }

    /// Memory line in the log 10 s after start, then every 30 minutes.
    fn log_memory(&mut self, ctx: &egui::Context) {
        let due = match self.mem_logged {
            None => self.started.elapsed() >= Duration::from_secs(10),
            Some(t) => t.elapsed() >= Duration::from_secs(30 * 60),
        };
        if due {
            self.mem_logged = Some(Instant::now());
            let atlas = ctx.fonts(|f| f.font_image_size());
            crate::log::line(format!("memory: {}", crate::mem::summary(atlas)));
            if let Some(b) = crate::mem::breakdown() {
                crate::log::line(format!("memory blocks: {b}"));
            }
        }
    }

    fn keyboard_legend(&self) -> Option<&'static str> {
        match self.tab {
            Tab::Performance if self.live_depth && self.depth.is_some() => {
                Some("Live key depth: the shading shows how far each key is pressed and changes colour past its actuation point (the line across the key).")
            }
            Tab::Performance if self.flags.rapid_trigger => {
                Some("Big number: actuation point in mm. Small pair: press and release sensitivity (- = keyboard default). Drag a box or Ctrl+click to select more keys.")
            }
            Tab::Performance => Some("Numbers show the actuation point in mm. Drag a box or Ctrl+click to select more keys."),
            Tab::Keymap => Some("Keys show what they send on this layer. Outlined keys differ from the factory layout."),
            Tab::Advanced => Some("Outlined keys belong to a pair."),
            _ => None,
        }
    }

    fn gen1_page(&mut self, ui: &mut egui::Ui) {
        let (title, blurb) = (self.tab.title(), self.page_blurb());
        if self.tab == Tab::Lighting && (self.identity.is_some() || self.demo) {
            // Presets sit beside the title so the keyboard doesn't move down.
            theme::page_header_with(ui, title, blurb, |ui| self.light_presets(ui));
        } else {
            theme::page_header(ui, title, blurb);
        }
        if self.identity.is_none() && !self.demo && !matches!(self.tab, Tab::Profiles | Tab::Settings) {
            theme::no_keyboard(ui);
            return;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.gen1_body(ui));
    }

    fn gen1_body(&mut self, ui: &mut egui::Ui) {
        match self.tab {
            Tab::Profiles => {
                if let Some(n) = self.slots {
                    theme::card(ui, |ui| self.slot_selector(ui, n));
                }
                theme::card(ui, |ui| self.saved_card(ui));
                theme::card(ui, |ui| self.per_app(ui));
                theme::card(ui, |ui| self.backup_card(ui));
                return;
            }
            Tab::Settings => {
                self.common_settings(ui);
                theme::card(ui, |ui| self.tray_settings(ui));
                return;
            }
            _ => {}
        }
        if self.tab != Tab::Lighting || self.light.custom {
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
            Tab::Performance => self.performance_editor(ui),
            Tab::Keymap => theme::card(ui, |ui| self.remap_editor(ui)),
            Tab::Advanced => {
                theme::card(ui, |ui| self.pair_mode_picker(ui));
                if self.pair_mode() != PairMode::Off {
                    theme::card(ui, |ui| self.pairs_editor(ui));
                }
            }
            Tab::Lighting => {
                if self.light.custom {
                    theme::card(ui, |ui| self.light_custom_tools(ui));
                }
                theme::card(ui, |ui| self.lighting_tab(ui));
            }
            Tab::Profiles | Tab::Settings => {}
        }
    }

    fn gen2_page(&mut self, ui: &mut egui::Ui) {
        let page = self.gen2.page();
        let blurb = self.gen2.blurb();
        if page == Tab::Lighting {
            // Presets sit beside the title so the keyboard doesn't move down.
            let mut changed = false;
            theme::page_header_with(ui, page.title(), blurb, |ui| changed = self.gen2.light_presets(ui, &mut self.store.light_presets2));
            if changed {
                self.persist();
            }
        } else {
            theme::page_header(ui, page.title(), blurb);
        }
        let mut names_changed = false;
        let depth_was = self.gen2.live_depth();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            names_changed = self.gen2.body(ui, &mut self.store.macro_names);
            if page == Tab::Profiles {
                if self.gen2.profile().is_some() {
                    theme::card(ui, |ui| self.gen2_profiles(ui));
                    theme::card(ui, |ui| self.saved_card(ui));
                }
                theme::card(ui, |ui| self.per_app(ui));
                theme::card(ui, |ui| self.backup_card(ui));
            }
            if page == Tab::Settings {
                self.common_settings(ui);
                theme::card(ui, |ui| self.tray_settings(ui));
            }
        });
        if names_changed {
            self.persist();
        }
        if self.gen2.live_depth() != depth_was {
            self.save_live_depth(self.gen2.live_depth());
        }
    }
}

/// GPU renderer (eframe + OpenGL); the software renderer calls the same two methods.
impl eframe::App for App {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.input_hook(raw_input);
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame(ctx);
    }
}

impl App {
    /// The font atlas is as wide as the GPU allows (often 16384 px); 2048 is
    /// plenty for this UI and keeps the atlas small.
    pub fn input_hook(&mut self, raw_input: &mut egui::RawInput) {
        raw_input.max_texture_side = Some(raw_input.max_texture_side.map_or(2048, |m| m.min(2048)));
        if self.board == Board::Gen2 && self.gen2.checking() {
            crate::keycheck::block_typing(&mut raw_input.events);
        }
    }

    /// One UI frame.
    pub fn frame(&mut self, ctx: &egui::Context) {
        self.poll_device();
        self.gen2.poll();
        self.poll_backup();
        self.pick_board();
        self.log_memory(ctx);
        let gen2 = self.board == Board::Gen2;
        egui::TopBottomPanel::top("top").frame(theme::chrome_frame(egui::Margin::symmetric(16, 8))).show(ctx, |ui| self.header(ui));
        egui::TopBottomPanel::bottom("status").frame(theme::chrome_frame(egui::Margin::symmetric(16, 5))).show(ctx, |ui| self.status_bar(ui));
        egui::SidePanel::left("nav").resizable(false).exact_width(196.0).frame(theme::chrome_frame(egui::Margin::symmetric(10, 14))).show(ctx, |ui| {
            if gen2 {
                let mut page = self.gen2.page();
                let changed = {
                    let g = &self.gen2;
                    theme::nav(ui, &mut page, |p| g.page_dirty(p), |_| true)
                };
                if changed {
                    self.gen2.set_page(page);
                }
            } else {
                let mut page = self.tab;
                let changed = theme::nav(ui, &mut page, |p| self.page_dirty(p), |_| true);
                if changed {
                    self.set_tab(page);
                }
            }
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                ui.label(egui::RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION"))).small().color(pal().muted));
                ui.horizontal(|ui| {
                    if let Some(t) = &self.icon {
                        ui.add(egui::Image::from_texture((t.id(), Vec2::splat(28.0))));
                    }
                    ui.label(theme::strong("Kraken Control"));
                });
            });
        });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(pal().bg).inner_margin(egui::Margin::symmetric(24, 18)))
            .show(ctx, |ui| if gen2 { self.gen2_page(ui) } else { self.gen1_page(ui) });
        if !gen2 {
            self.light_live(ctx);
        }
        self.sync_tracking(ctx);
    }
}

/// A back-up file that was read and checked, waiting for the user's choice.
struct PendingImport {
    path: std::path::PathBuf,
    file: backup::File,
    keyboard: bool,
    kraken: bool,
}

/// Export / import (Profiles page).
impl App {
    fn shown_keyboard(&self) -> Option<String> {
        match self.board {
            Board::Gen2 => self.gen2.export_backup().map(|g| g.board),
            Board::Gen1 => self.connected_model().map(|m| m.name().to_string()),
        }
    }

    fn backup_card(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "Move to another PC");
        theme::help(
            ui,
            "Saves every page (performance, keymap, advanced keys, lighting, keyboard settings) and Kraken's own settings \
             (theme, drawing, lighting presets, saved profiles, profile names, per-app rules) to one file. Import it after a fresh install or on another PC.",
        );
        let busy = self.backup_job.is_some();
        ui.horizontal(|ui| {
            if ui.add_enabled(!busy, egui::Button::new("Export to file…")).clicked() {
                self.start_file_dialog(ui.ctx(), true);
            }
            if ui.add_enabled(!busy, egui::Button::new("Import from file…")).clicked() {
                self.start_file_dialog(ui.ctx(), false);
            }
            if busy {
                ui.spinner();
                theme::help(ui, "Choose a file in the window that opened.");
            }
        });
        theme::help(ui, "The export has what the pages show now, including changes not saved to the keyboard yet.");
        if self.board == Board::Gen2 {
            theme::help(ui, "Import also takes a profile exported by the official web driver (key travel, keymap and advanced keys).");
        }

        let shown = self.shown_keyboard();
        let gen2 = self.board == Board::Gen2;
        let Some(p) = self.backup_pending.as_mut() else { return };
        ui.separator();
        let name = p.path.file_name().map_or_else(|| p.path.display().to_string(), |n| n.to_string_lossy().into_owned());
        ui.label(theme::strong(format!("Import {name}")));
        let date = p.file.created.chars().take(10).collect::<String>();
        let official = p.file.keyboard.as_ref().is_some_and(backup::Keyboard::official);
        if official {
            theme::help(ui, format!("Exported by the official web driver on {date}."));
        } else {
            theme::help(ui, format!("Exported by Kraken Control {} on {date}.", p.file.app_version));
        }
        if let Some(k) = p.file.keyboard.as_ref().filter(|_| official) {
            // The official file names no keyboard: any connected gen-2 board may take it
            // (the import itself still checks that the layout matches).
            let fits = gen2 && shown.is_some();
            ui.add_enabled_ui(fits, |ui| {
                theme::checkbox(ui, &mut p.keyboard, "Key travel, keymap and advanced keys from the official driver");
            });
            if fits {
                theme::help(ui, "Go into the current profile as unsaved changes: review the pages, then press Save to keyboard. Lighting, keyboard settings and macros are not in this file and stay as they are.");
            } else {
                p.keyboard = false;
                theme::note(ui, format!("Connect a 2025 keyboard to import this {}.", k.name()));
            }
        } else if let Some(k) = &p.file.keyboard {
            let fits = shown.as_deref() == Some(k.name().as_str());
            ui.add_enabled_ui(fits, |ui| {
                theme::checkbox(ui, &mut p.keyboard, format!("Keyboard settings for the {}", k.name()));
            });
            if fits {
                theme::help(ui, "Go into the current profile as unsaved changes: review the pages, then press Save to keyboard. Gen 1 lighting changes right away.");
            } else {
                p.keyboard = false;
                theme::note(ui, match &shown {
                    Some(s) => format!("These are for the {}; the keyboard shown now is the {s}, so they can't be used here.", k.name()),
                    None => format!("Connect the {} to import its keyboard settings.", k.name()),
                });
            }
        }
        if let Some(k) = &p.file.kraken {
            theme::checkbox(ui, &mut p.kraken, "Kraken settings");
            theme::help(ui, format!("{}. Presets and profiles with the same name are replaced.", k.summary()));
        }
        let any = p.keyboard || p.kraken;
        let mut go = false;
        let mut cancel = false;
        ui.horizontal(|ui| {
            go = theme::primary_button(ui, any, "Import").clicked();
            cancel = ui.button("Cancel").clicked();
        });
        if cancel {
            self.backup_pending = None;
        } else if go {
            self.apply_import(ui.ctx());
        }
    }

    fn start_file_dialog(&mut self, ctx: &egui::Context, export: bool) {
        let name = backup::suggested_name(self.shown_keyboard().as_deref());
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let path = sys::file_dialog(export, &name);
            let _ = tx.send((export, path));
            ctx.request_repaint();
        });
        self.backup_job = Some(rx);
    }

    fn poll_backup(&mut self) {
        let Some(rx) = &self.backup_job else { return };
        let (export, path) = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => (false, None),
        };
        self.backup_job = None;
        let Some(path) = path else { return };
        if export {
            self.export_to(&path);
        } else {
            match backup::read(&path) {
                Ok(file) => {
                    let (keyboard, kraken) = (file.keyboard.is_some(), file.kraken.is_some());
                    self.backup_pending = Some(PendingImport { path, file, keyboard, kraken });
                }
                Err(e) => self.set_page_status(e, true),
            }
        }
    }

    fn export_to(&mut self, path: &std::path::Path) {
        let keyboard = match self.board {
            Board::Gen2 => self.gen2.export_backup().map(|g| backup::Keyboard::Gen2(Box::new(g))),
            Board::Gen1 if self.connected_model().is_some() || self.demo => Some(backup::Keyboard::Gen1(Box::new(backup::Gen1 {
                model: self.model,
                settings: self.working_profile(String::new()),
                lighting: self.light.clone(),
                knob: Some(self.knob),
            }))),
            Board::Gen1 => None,
        };
        // The rest is still worth exporting if this file can't be read, but say so.
        let (saved, missing) = match self.saved2_load() {
            Ok(s) => (s, String::new()),
            Err(e) => (Vec::new(), format!(", without the profiles saved on this PC ({e})")),
        };
        let kraken = backup::Kraken {
            theme: self.store.settings.theme,
            font: self.store.settings.font,
            renderer: self.store.settings.renderer,
            light_presets: self.store.light_presets.clone(),
            light_presets2: self.store.light_presets2.clone(),
            profiles: self.store.profiles.clone(),
            agent: self.agent_cfg.clone(),
            macro_names: self.store.macro_names.clone(),
            saved,
        };
        let what = if keyboard.is_some() { "keyboard and Kraken settings" } else { "Kraken settings (no keyboard connected)" };
        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        match backup::write(path, &backup::new_file(keyboard, Some(kraken))) {
            Ok(()) => {
                crate::log::line(format!("exported {what} to {}", path.display()));
                self.set_page_status(format!("Exported {what} to {name}{missing}"), !missing.is_empty());
            }
            Err(e) => self.set_page_status(format!("Couldn't save {name}: {e}"), true),
        }
    }

    fn apply_import(&mut self, ctx: &egui::Context) {
        let Some(p) = self.backup_pending.take() else { return };
        let mut done = Vec::new();
        let mut notes: Vec<String> = Vec::new();
        if p.keyboard {
            match p.file.keyboard {
                Some(backup::Keyboard::Gen1(g)) if self.board == Board::Gen1 && g.model == self.model => {
                    let mut g = *g;
                    match backup::check_gen1_profile(&mut g.settings, &self.factory, &self.layout) {
                        Ok(n) => {
                            notes.extend(n);
                            let s = g.settings;
                            self.travel.ap.copy_from_slice(&s.ap);
                            self.travel.ds.copy_from_slice(&s.ds);
                            self.travel.us.copy_from_slice(&s.us);
                            self.flags = s.flags;
                            self.lw = s.lw;
                            self.rdt = s.rdt;
                            self.match_mode = s.match_mode;
                            self.lw_replace = s.lw_replace;
                            self.keymap_dirty |= self.keymap != s.keymap;
                            self.keymap = s.keymap;
                            if let Some(mut k) = g.knob {
                                if backup::check_knob(&mut k) > 0 {
                                    notes.push("knob actions not offered by Kraken were left out".into());
                                }
                                self.knob_dirty |= self.knob != k;
                                self.knob = k;
                            }
                            if backup::check_lighting1(&mut g.lighting) {
                                notes.push("lighting values adjusted".into());
                            }
                            if g.lighting.keys != self.light.keys {
                                self.push_light_undo(self.light.keys.clone());
                            }
                            // Lighting has no Save step on gen 1: it is sent now.
                            g.lighting.sent = self.light.sent;
                            self.light = g.lighting;
                            self.light_due = Some(Instant::now());
                            done.push("keyboard settings");
                        }
                        Err(e) => notes.push(e),
                    }
                }
                Some(backup::Keyboard::Gen2(g)) if self.board == Board::Gen2 => match self.gen2.import_backup(&g) {
                    Ok(n) => {
                        notes.extend(n);
                        done.push("keyboard settings");
                    }
                    Err(e) => notes.push(e),
                },
                Some(k) => notes.push(format!("keyboard settings are for the {}, skipped", k.name())),
                None => {}
            }
        }
        if p.kraken {
            if let Some(mut k) = p.file.kraken {
                notes.extend(backup::check_kraken(&mut k));
                notes.extend(self.merge_kraken(ctx, k));
                done.push("Kraken settings");
            }
        }
        crate::log::line(format!("imported {} from {} ({})", done.join(" + "), p.path.display(), notes.join("; ")));
        let mut msg = if done.is_empty() { "Nothing imported".to_string() } else { format!("Imported {}", done.join(" and ")) };
        if done.contains(&"keyboard settings") {
            msg.push_str(". Review the pages, then press Save to keyboard");
        }
        if !notes.is_empty() {
            msg.push_str(&format!(" ({})", notes.join("; ")));
        }
        self.set_page_status(msg, done.is_empty());
    }

    /// Kraken settings from a back-up: same-named presets / profiles / app rules are replaced.
    /// Returns a note about anything that couldn't be added.
    fn merge_kraken(&mut self, ctx: &egui::Context, k: backup::Kraken) -> Option<String> {
        let mut note = None;
        if k.theme != theme::current() || k.font != self.store.settings.font {
            theme::apply(ctx, k.theme, k.font);
        }
        self.store.settings.theme = k.theme;
        self.store.settings.font = k.font;
        self.store.settings.renderer = k.renderer;
        for p in k.light_presets {
            match self.store.light_presets.iter_mut().find(|q| q.model == p.model && q.name == p.name) {
                Some(q) => *q = p,
                None => self.store.light_presets.push(p),
            }
        }
        for m in k.macro_names {
            store::set_macro_name(&mut self.store.macro_names, &m.board, m.profile, m.id, &m.name);
        }
        for p in k.light_presets2 {
            match self.store.light_presets2.iter_mut().find(|q| q.board == p.board && q.name == p.name) {
                Some(q) => *q = p,
                None => self.store.light_presets2.push(p),
            }
        }
        for p in k.profiles {
            match self.store.profiles.iter_mut().find(|q| q.model == p.model && q.name == p.name) {
                Some(q) => *q = p,
                None => self.store.profiles.push(p),
            }
        }
        if !k.saved.is_empty() {
            let r = self.saved2_load().and_then(|mut list| {
                k.saved.into_iter().for_each(|s| saved::put(&mut list, s));
                self.saved2_store(list)
            });
            if let Err(e) = r {
                note = Some(format!("saved profiles not added: {e}"));
            }
        }
        self.agent_cfg.auto_switch = k.agent.auto_switch;
        self.agent_cfg.default_slot = k.agent.default_slot;
        for n in &k.agent.names {
            self.agent_cfg.set_profile_name(&n.board, n.profile, &n.name);
        }
        for r in k.agent.rules {
            match self.agent_cfg.rules.iter_mut().find(|q| q.exe == r.exe) {
                Some(q) => *q = r,
                None => self.agent_cfg.rules.push(r),
            }
        }
        self.persist();
        self.save_agent_cfg();
        note
    }
}

/// Same visible lighting (per-key colours only matter for Custom).
fn same_look(a: &store::Lighting1, b: &store::Lighting1) -> bool {
    a.custom == b.custom
        && a.bright == b.bright
        && if a.custom { a.keys == b.keys } else { a.effect == b.effect && a.speed == b.speed && a.colour == b.colour }
}

/// Same RDT tables at wire resolution.
fn same_rdt(a: &[RdtPair], b: &[RdtPair]) -> bool {
    let units = |v: f32| (v * 200.0).round() as i32;
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.main == y.main && x.trigger == y.trigger && units(x.active_mm) == units(y.active_mm) && units(x.reset_mm) == units(y.reset_mm)
        })
}

fn key_rect(origin: Pos2, unit: f32, gap: f32, k: &KeyDef) -> Rect {
    let min = origin + Vec2::new(k.x * unit + gap / 2.0, k.y * unit + gap / 2.0);
    Rect::from_min_size(min, Vec2::new(k.w * unit - gap, k.h * unit - gap))
}

fn ap_color(ap: f32) -> Color32 {
    theme::travel_color(ap)
}

fn none_dash(s: String) -> String {
    if s.is_empty() {
        "nothing".into()
    } else {
        s
    }
}
