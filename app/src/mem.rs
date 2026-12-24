//! Memory use: a counting allocator for Kraken's own heap, plus what the OS
//! reports for the whole process (graphics driver included).

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// System allocator that keeps a running total (two relaxed atomics per call).
pub struct Counting;

static HEAP: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn grow(n: usize) {
    let now = HEAP.fetch_add(n, Relaxed) + n;
    PEAK.fetch_max(now, Relaxed);
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            grow(l.size());
        }
        p
    }

    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(l) };
        if !p.is_null() {
            grow(l.size());
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        HEAP.fetch_sub(l.size(), Relaxed);
    }

    unsafe fn realloc(&self, p: *mut u8, l: Layout, new_size: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, new_size) };
        if !q.is_null() {
            if new_size >= l.size() {
                grow(new_size - l.size());
            } else {
                HEAP.fetch_sub(l.size() - new_size, Relaxed);
            }
        }
        q
    }
}

/// Bytes Kraken itself has allocated right now, and the most it ever had.
pub fn heap() -> (usize, usize) {
    (HEAP.load(Relaxed), PEAK.load(Relaxed))
}

/// Whole process: (private bytes, working set). Private bytes is what Process
/// Explorer shows; Task Manager's "Memory" is the private part of the working set.
#[cfg(any(windows, feature = "check-win"))]
pub fn process() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
    c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: `c` is a valid, correctly sized PROCESS_MEMORY_COUNTERS_EX.
    let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb) };
    (ok != 0).then_some((c.PrivateUsage as u64, c.WorkingSetSize as u64))
}

/// What the private bytes are made of, for the log: committed memory by type,
/// the largest private blocks, thread stacks, and DLLs that aren't part of
/// Windows (overlays, input tools and the like load into every window).
#[cfg(any(windows, feature = "check-win"))]
pub fn breakdown() -> Option<String> {
    use std::collections::BTreeMap;
    use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
    use windows_sys::Win32::System::Memory::{VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, MEM_IMAGE, MEM_MAPPED, MEM_PRIVATE, PAGE_GUARD};
    use windows_sys::Win32::System::ProcessStatus::K32EnumProcessModules;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let size = std::mem::size_of::<MEMORY_BASIC_INFORMATION>();
    let (mut mapped, mut image) = (0usize, 0usize);
    // Allocation start -> (committed bytes, has a guard page = a thread stack).
    let mut private: BTreeMap<usize, (usize, bool)> = BTreeMap::new();
    let mut at = 0usize;
    loop {
        // SAFETY: plain data, for which all zeroes is valid.
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: only asks about the address; `m` has the size given.
        if unsafe { VirtualQuery(at as *const _, &mut m, size) } == 0 || m.RegionSize == 0 {
            break;
        }
        if m.State == MEM_COMMIT {
            match m.Type {
                MEM_PRIVATE => {
                    let e = private.entry(m.AllocationBase as usize).or_default();
                    e.0 += m.RegionSize;
                    e.1 |= m.Protect & PAGE_GUARD != 0;
                }
                MEM_MAPPED => mapped += m.RegionSize,
                MEM_IMAGE => image += m.RegionSize,
                _ => {}
            }
        }
        let Some(next) = (m.BaseAddress as usize).checked_add(m.RegionSize) else { break };
        at = next;
    }
    let (stacks, mut blocks): (Vec<_>, Vec<_>) = private.into_values().partition(|b| b.1);
    let sum = |v: &[(usize, bool)]| mb(v.iter().map(|b| b.0 as u64).sum());
    blocks.sort_by(|a, b| b.cmp(a));
    let largest: Vec<_> = blocks.iter().take(6).map(|b| format!("{:.1}", mb(b.0 as u64))).collect();

    let mut mods = vec![std::ptr::null_mut(); 1024];
    let mut need = 0u32;
    let room = std::mem::size_of_val(&mods[..]) as u32;
    // SAFETY: `room` is the size of `mods` in bytes.
    let ok = unsafe { K32EnumProcessModules(GetCurrentProcess(), mods.as_mut_ptr(), room, &mut need) };
    mods.truncate(if ok == 0 { 0 } else { need as usize / std::mem::size_of::<usize>() });
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase();
    // The first module is Kraken itself.
    let other: Vec<_> = mods
        .iter()
        .skip(1)
        .filter_map(|&h| {
            let mut buf = [0u16; 512];
            // SAFETY: `buf` holds the number of characters given.
            let n = unsafe { GetModuleFileNameW(h, buf.as_mut_ptr(), buf.len() as u32) } as usize;
            let path = String::from_utf16_lossy(&buf[..n]).to_lowercase();
            (n > 0 && !path.starts_with(&windows)).then(|| path.rsplit('\\').next().unwrap_or_default().to_string())
        })
        .collect();
    Some(format!(
        "private {:.1} MB in {} blocks (largest {}), {} thread stacks {:.1} MB, files {:.1} MB, programs {:.1} MB in {} modules, not from Windows: {}",
        sum(&blocks),
        blocks.len(),
        largest.join(" / "),
        stacks.len(),
        sum(&stacks),
        mb(mapped as u64),
        mb(image as u64),
        mods.len(),
        if other.is_empty() { "none".to_string() } else { other.join(", ") }
    ))
}

#[cfg(not(any(windows, feature = "check-win")))]
pub fn breakdown() -> Option<String> {
    None
}

/// Linux (demo / screenshots): anonymous resident memory and total resident memory.
#[cfg(not(any(windows, feature = "check-win")))]
pub fn process() -> Option<(u64, u64)> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let kb = |key: &str| -> Option<u64> {
        let line = s.lines().find(|l| l.starts_with(key))?;
        line.split_whitespace().nth(1)?.parse::<u64>().ok().map(|v| v * 1024)
    };
    Some((kb("RssAnon:")?, kb("VmRSS:")?))
}

pub fn mb(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// One line for the log and the Troubleshooting card.
pub fn summary(font_atlas: [usize; 2]) -> String {
    let (heap, peak) = heap();
    let os = process().map_or(String::new(), |(private, ws)| format!("private {:.1} MB, working set {:.1} MB, ", mb(private), mb(ws)));
    let renderer = if crate::soft::active() {
        format!("software renderer {:.1} ms/frame", crate::soft::last_frame_ms())
    } else {
        "GPU renderer".to_string()
    };
    format!(
        "{os}Kraken heap {:.1} MB (peak {:.1} MB), font atlas {}x{}, {renderer}",
        mb(heap as u64),
        mb(peak as u64),
        font_atlas[0],
        font_atlas[1]
    )
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn breakdown_finds_a_large_block() {
        // Far above the allocator's own segments, so it gets a block to itself.
        let big = std::hint::black_box(vec![1u8; 48 << 20]);
        let s = super::breakdown().unwrap();
        println!("{s}");
        assert!(s.contains("(largest 48.0 "), "{s}");
        assert!(!s.contains(" 0 thread stacks") && !s.contains(" 0 modules"), "{s}");
        drop(big);
    }
}
