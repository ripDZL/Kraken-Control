//! Diagnostics log in the data folder. `log.txt`: events, always written, kept
//! for a long time. `packets.txt`: only with the detailed log on, everything in
//! order (events and packet hex); one read of the keyboard is some 80 KB there,
//! which would push the events out of a shared file within minutes. Each file
//! moves to `*.old.txt` when full.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

static PACKETS_ON: AtomicBool = AtomicBool::new(false);
static EVENTS: Mutex<LogFile> = Mutex::new(LogFile::new("log", 1 << 20));
static PACKETS: Mutex<LogFile> = Mutex::new(LogFile::new("packets", 4 << 20));

pub fn dir() -> PathBuf {
    crate::store::data_dir()
}

pub fn set_packet_logging(on: bool) {
    PACKETS_ON.store(on, Ordering::Relaxed);
}

pub fn packet_logging() -> bool {
    PACKETS_ON.load(Ordering::Relaxed)
}

pub fn line(msg: impl AsRef<str>) {
    let text = format!("{} {}\n", timestamp(), msg.as_ref());
    write(&EVENTS, &text);
    if packet_logging() {
        write(&PACKETS, &text);
    }
}

/// Logs a packet if packet logging is on. `dir` is "->" (sent) or "<-" (received).
pub fn packet(dir: &str, bytes: &[u8]) {
    if !packet_logging() {
        return;
    }
    let mut s = String::with_capacity(32 + bytes.len() * 3);
    s.push_str(&timestamp());
    s.push(' ');
    s.push_str(dir);
    for b in bytes {
        s.push_str(&format!(" {b:02x}"));
    }
    s.push('\n');
    write(&PACKETS, &s);
}

fn write(file: &Mutex<LogFile>, text: &str) {
    if let Ok(mut f) = file.lock() {
        f.write(dir, text);
    }
}

/// One log file, appended to by the window and the tray agent at the same time.
struct LogFile {
    name: &'static str,
    max: u64,
    file: Option<File>,
}

impl LogFile {
    const fn new(name: &'static str, max: u64) -> Self {
        Self { name, max, file: None }
    }

    fn write(&mut self, dir: impl Fn() -> PathBuf, text: &str) {
        if self.file.is_none() {
            let dir = dir();
            let _ = fs::create_dir_all(&dir);
            self.file = OpenOptions::new().create(true).append(true).open(dir.join(format!("{}.txt", self.name))).ok();
        }
        let Some(f) = self.file.as_mut() else { return };
        let _ = f.write_all(text.as_bytes());
        if f.metadata().map(|m| m.len() > self.max).unwrap_or(false) {
            self.file = None;
            let (now, old) = (dir().join(format!("{}.txt", self.name)), dir().join(format!("{}.old.txt", self.name)));
            // The other process may have moved the full file already: this one then
            // still wrote to the moved file, and the current one is a fresh log that
            // must not replace it.
            if fs::metadata(&now).map(|m| m.len() > self.max).unwrap_or(false) {
                let _ = fs::rename(now, old);
            }
        }
    }
}

/// UTC `YYYY-MM-DD HH:MM:SS.mmm`.
pub(crate) fn timestamp() -> String {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs() as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        rem / 60 % 60,
        rem % 60,
        d.subsec_millis()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_shape() {
        let t = super::timestamp();
        assert_eq!(t.len(), 24, "{t}");
        assert!(t.ends_with('Z'));
    }

    /// Window and tray agent write the same file. When it is full, both notice;
    /// only one may move it, or the full log is replaced by the fresh one.
    #[test]
    fn two_processes_keep_the_old_log() {
        let dir = std::env::temp_dir().join(format!("kraken-log-{}", std::process::id()));
        let at = || dir.clone();
        let read = |n: &str| fs::read_to_string(dir.join(n)).unwrap_or_default();
        let (mut window, mut agent) = (LogFile::new("log", 100), LogFile::new("log", 100));
        window.write(at, "window: start\n");
        agent.write(at, "agent: start\n");
        window.write(at, &format!("window: {}\n", "x".repeat(100))); // full: moved
        window.write(at, "window: after\n");
        agent.write(at, "agent: after\n"); // still the moved file; must not move the fresh one
        agent.write(at, "agent: later\n");
        let (old, now) = (read("log.old.txt"), read("log.txt"));
        assert!(old.starts_with("window: start\nagent: start\nwindow: xxx") && old.ends_with("agent: after\n"), "{old}");
        assert_eq!(now, "window: after\nagent: later\n");
        // The next full log replaces the old one as usual.
        agent.write(at, &format!("agent: {}\n", "y".repeat(100)));
        window.write(at, "window: moved on\n");
        window.write(at, "window: last\n");
        assert!(read("log.old.txt").starts_with("window: after\nagent: later\nagent: yyy"));
        assert_eq!(read("log.txt"), "window: last\n");
        drop((window, agent)); // Windows can't delete a folder with open files
        fs::remove_dir_all(&dir).unwrap();
    }
}
