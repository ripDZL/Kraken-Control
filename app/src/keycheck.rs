//! Key check: press every key once and see which ones don't go all the way down
//! or don't come back up. Works on the live key depth of either board; nothing
//! is written to the keyboard.

use crate::theme::{self, pal};
use eframe::egui;
use std::time::{Duration, Instant};

/// Readings up to this count as "at rest", mm.
const REST_MM: f32 = 0.15;
/// How much less than expected a key may go down, mm.
const SHORT_MM: f32 = 0.4;
/// Checked keys needed before they set what to expect of the others.
const ENOUGH: usize = 8;
/// A key that hasn't moved for this long and isn't at rest didn't come back up.
const STUCK: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyState {
    /// Not pressed yet.
    Waiting,
    Down,
    Good,
    /// Didn't go all the way down.
    Short,
    /// Stays pressed a little.
    NotBack,
}

#[derive(Clone, Copy, Default)]
struct Reading {
    deepest: f32,
    now: f32,
    at: Option<Instant>,
}

/// One key of the keyboard drawing: its slot in the readings, name and full travel (mm).
pub struct Key {
    pub slot: usize,
    pub name: String,
    pub full: f32,
}

pub struct KeyCheck {
    keys: Vec<Reading>,
}

#[derive(Default)]
pub struct Report {
    pub done: usize,
    pub total: usize,
    pub waiting: Vec<String>,
    pub short: Vec<String>,
    pub not_back: Vec<String>,
}

impl KeyCheck {
    pub fn new(slots: usize) -> KeyCheck {
        KeyCheck { keys: vec![Reading::default(); slots] }
    }

    /// A new depth reading, mm.
    pub fn push(&mut self, slot: usize, mm: f32, at: Instant) {
        let Some(k) = self.keys.get_mut(slot) else { return };
        k.now = mm;
        k.at = Some(at);
        if mm > REST_MM {
            k.deepest = k.deepest.max(mm);
        }
    }

    pub fn deepest(&self, slot: usize) -> f32 {
        self.keys.get(slot).map_or(0.0, |k| k.deepest)
    }

    /// What a key should reach: its switch's travel, or what the other keys
    /// typically reach once enough of them are checked.
    fn expected(&self, full: f32) -> f32 {
        let mut d: Vec<f32> = self.keys.iter().filter(|k| k.deepest > 0.0 && k.now <= REST_MM).map(|k| k.deepest).collect();
        if d.len() < ENOUGH {
            return full;
        }
        d.sort_by(f32::total_cmp);
        d[d.len() / 2].min(full)
    }

    /// State of a key whose switch travels `full` mm.
    pub fn state(&self, slot: usize, full: f32, now: Instant) -> KeyState {
        match self.keys.get(slot) {
            Some(k) if k.deepest > 0.0 => {
                if k.now > REST_MM {
                    let still = k.at.is_some_and(|t| now.saturating_duration_since(t) >= STUCK);
                    if still { KeyState::NotBack } else { KeyState::Down }
                } else if k.deepest < self.expected(full) - SHORT_MM {
                    KeyState::Short
                } else {
                    KeyState::Good
                }
            }
            _ => KeyState::Waiting,
        }
    }

    pub fn report(&self, keys: &[Key], now: Instant) -> Report {
        let mut r = Report { total: keys.len(), ..Default::default() };
        for k in keys {
            let state = self.state(k.slot, k.full, now);
            match state {
                KeyState::Waiting => r.waiting.push(k.name.clone()),
                KeyState::Short => r.short.push(format!("{} ({:.2} mm)", k.name, self.deepest(k.slot))),
                KeyState::NotBack => r.not_back.push(format!("{} ({:.2} mm)", k.name, self.keys[k.slot].now)),
                KeyState::Down | KeyState::Good => {}
            }
            r.done += usize::from(state != KeyState::Waiting);
        }
        r
    }
}

/// Drops key events, so that testing Space, Enter or Tab doesn't press Kraken's own buttons.
pub fn block_typing(events: &mut Vec<egui::Event>) {
    use egui::Event::*;
    events.retain(|e| !matches!(e, Key { .. } | Text(_) | Copy | Cut | Paste(_) | Ime(_)));
}

/// What the user pressed on the card.
#[derive(PartialEq, Eq)]
pub enum Click {
    None,
    Again,
    Done,
}

/// Card shown instead of the settings while a check runs.
pub fn card(ui: &mut egui::Ui, r: &Report) -> Click {
    let mut click = Click::None;
    theme::section_with(ui, "Key check", |ui| {
        if theme::primary_button(ui, true, "Done").clicked() {
            click = Click::Done;
        }
        if ui.button("Start again").clicked() {
            click = Click::Again;
        }
    });
    theme::help(
        ui,
        "Press every key once, all the way down, and let go. Keys still work in Windows meanwhile: Win opens the Start menu, Caps Lock switches over. None of your settings change.",
    );
    ui.separator();
    ui.label(egui::RichText::new(format!("{} of {} keys checked", r.done, r.total)).text_style(egui::TextStyle::Name("strong".into())));
    if !r.waiting.is_empty() && r.waiting.len() <= 12 {
        theme::help(ui, format!("Still to press: {}", r.waiting.join(", ")));
    }
    if !r.short.is_empty() {
        ui.add_space(6.0);
        theme::note(ui, format!("Not all the way down: {}", r.short.join(", ")));
        theme::help(ui, "Press them again, fully. If a key stays short, check for dirt or a loose switch, then calibrate the keyboard in the official driver.");
    }
    if !r.not_back.is_empty() {
        ui.add_space(6.0);
        theme::note(ui, format!("Not back up: {}", r.not_back.join(", ")));
        theme::help(ui, "These still read as slightly pressed. Check for dirt under the key, then calibrate the keyboard in the official driver.");
    }
    if r.waiting.is_empty() && r.short.is_empty() && r.not_back.is_empty() {
        ui.add_space(6.0);
        ui.label("Every key goes all the way down and comes back up.");
    }
    click
}

/// Outline of a key during the check, and the word on it if something is wrong.
pub fn mark(state: KeyState) -> (Option<egui::Color32>, Option<&'static str>) {
    match state {
        KeyState::Waiting | KeyState::Down => (None, None),
        KeyState::Good => (Some(pal().key_tag), None),
        KeyState::Short => (Some(pal().unsaved), Some("short")),
        KeyState::NotBack => (Some(pal().unsaved), Some("down")),
    }
}

impl Report {
    /// One line for the log.
    pub fn line(&self) -> String {
        let list = |l: &[String]| if l.is_empty() { "none".to_string() } else { l.join(", ") };
        format!("{} of {} keys checked; short: {}; not back up: {}", self.done, self.total, list(&self.short), list(&self.not_back))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: f32 = 4.0;

    /// Presses `slot` down to `mm` and lets go.
    fn press(c: &mut KeyCheck, slot: usize, mm: f32, at: Instant) {
        for d in [mm / 2.0, mm, mm / 2.0, 0.0] {
            c.push(slot, d, at);
        }
    }

    #[test]
    fn a_key_goes_from_waiting_to_good() {
        let (mut c, t) = (KeyCheck::new(4), Instant::now());
        assert_eq!(c.state(0, FULL, t), KeyState::Waiting);
        c.push(0, 0.05, t); // noise at rest
        assert_eq!(c.state(0, FULL, t), KeyState::Waiting);
        c.push(0, 3.95, t);
        assert_eq!(c.state(0, FULL, t), KeyState::Down);
        c.push(0, 0.0, t);
        assert_eq!((c.state(0, FULL, t), c.deepest(0)), (KeyState::Good, 3.95));
        c.push(99, 1.0, t); // not a slot: ignored
    }

    /// Only a clear difference counts: against the switch at first, then against the
    /// other keys, so a keyboard that reads a little low everywhere isn't all "short".
    #[test]
    fn short_keys_stand_out_from_the_others() {
        let (mut c, t) = (KeyCheck::new(20), Instant::now());
        press(&mut c, 0, 3.0, t);
        assert_eq!(c.state(0, FULL, t), KeyState::Short);
        press(&mut c, 0, 3.9, t); // pressed again, properly
        assert_eq!(c.state(0, FULL, t), KeyState::Good);
        for s in 1..12 {
            press(&mut c, s, 3.45, t);
        }
        press(&mut c, 12, 2.8, t);
        assert_eq!((c.state(5, FULL, t), c.state(12, FULL, t)), (KeyState::Good, KeyState::Short));
    }

    #[test]
    fn a_key_that_stays_down_is_reported() {
        let (mut c, t) = (KeyCheck::new(2), Instant::now());
        c.push(1, 3.9, t);
        c.push(1, 0.6, t);
        assert_eq!(c.state(1, FULL, t + Duration::from_secs(1)), KeyState::Down);
        assert_eq!(c.state(1, FULL, t + Duration::from_secs(5)), KeyState::NotBack);
        c.push(1, 0.02, t + Duration::from_secs(6));
        assert_eq!(c.state(1, FULL, t + Duration::from_secs(6)), KeyState::Good);
    }

    #[test]
    fn report_counts_and_names() {
        let (mut c, t) = (KeyCheck::new(3), Instant::now());
        let keys = [Key { slot: 0, name: "A".into(), full: FULL }, Key { slot: 1, name: "G".into(), full: FULL }, Key { slot: 2, name: "Esc".into(), full: 3.6 }];
        press(&mut c, 0, 4.0, t);
        press(&mut c, 1, 3.1, t);
        let r = c.report(&keys, t);
        assert_eq!((r.done, r.total, r.waiting.clone(), r.short.clone(), r.not_back.len()), (2, 3, vec!["Esc".to_string()], vec!["G (3.10 mm)".to_string()], 0));
        assert_eq!(r.line(), "2 of 3 keys checked; short: G (3.10 mm); not back up: none");
        // A 3.6 mm switch that goes all the way down is fine.
        press(&mut c, 2, 3.6, t);
        assert_eq!(c.report(&keys, t).waiting.len(), 0);
        assert_eq!(c.state(2, 3.6, t), KeyState::Good);
    }

    /// Space, Enter and Tab would press or move between Kraken's own buttons.
    #[test]
    fn typing_doesnt_reach_the_window() {
        let key = egui::Event::Key { key: egui::Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        let mut e = vec![key, egui::Event::Text(" ".into()), egui::Event::PointerGone, egui::Event::Copy, egui::Event::Paste("x".into())];
        block_typing(&mut e);
        assert_eq!(e, vec![egui::Event::PointerGone]);
    }
}
