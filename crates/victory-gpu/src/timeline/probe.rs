//! Opt-in frame measurements, with a bounded queue for writing delimited events.

use std::io::Write;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::OnceLock;

use super::record::{frequency, thread, ticks};

static FRAME: AtomicU64 = AtomicU64::new(0);
static LOST: AtomicU64 = AtomicU64::new(0);
static PRESENT_THREAD: AtomicU32 = AtomicU32::new(0);
static TITLE_BASE: AtomicUsize = AtomicUsize::new(0);
static TITLE_SIZE: AtomicUsize = AtomicUsize::new(0);

struct Event {
    frame: u64,
    thread: u32,
    kind: &'static str,
    start: u64,
    end: u64,
    resource: u64,
    bytes: u64,
}

fn sender() -> Option<&'static SyncSender<Event>> {
    static TX: OnceLock<Option<SyncSender<Event>>> = OnceLock::new();
    TX.get_or_init(|| {
        let path = std::env::var_os("VICTORY_FRAME_PROBE")?;
        let file = match std::fs::OpenOptions::new().create_new(true).write(true).open(path) {
            Ok(file) => file,
            Err(error) => {
                tracing::warn!(%error, "frame probe output could not be opened");
                return None;
            }
        };
        let (tx, rx) = sync_channel::<Event>(32768);
        std::thread::Builder::new().name("victory-frame-probe".into()).spawn(move || {
            let mut output = std::io::BufWriter::new(file);
            if writeln!(output, "#qpc_frequency,{}\nframe,thread,kind,start_ticks,end_ticks,resource,bytes", frequency()).is_err() {
                return;
            }
            let mut names = super::report::Names::new();
            let mut last_flush = std::time::Instant::now();
            for e in rx {
                let kind = if e.kind == "sample" {
                    let pc = e.resource as usize;
                    let base = TITLE_BASE.load(Ordering::Relaxed);
                    let size = TITLE_SIZE.load(Ordering::Relaxed);
                    if pc >= base && pc - base < size {
                        "sample_title"
                    } else if names.of(pc).contains("victory_hle::") {
                        "sample_hle"
                    } else {
                        "sample_other"
                    }
                } else {
                    e.kind
                };
                if writeln!(output, "{},{},{},{},{},{:#x},{}", e.frame, e.thread, kind, e.start, e.end, e.resource, e.bytes).is_err() {
                    return;
                }
                if e.kind == "frame_end" || last_flush.elapsed().as_secs() >= 5 {
                    if output.flush().is_err() { return; }
                    last_flush = std::time::Instant::now();
                }
            }
        }).ok()?;
        Some(tx)
    }).as_ref()
}

pub(crate) fn enabled() -> bool {
    sender().is_some()
}

pub fn title_image(base: usize, size: usize) {
    TITLE_BASE.store(base, Ordering::Relaxed);
    TITLE_SIZE.store(size, Ordering::Relaxed);
}

fn put(event: Event) {
    if let Some(sender) = sender()
        && sender.try_send(event).is_err()
    {
        LOST.fetch_add(1, Ordering::Relaxed);
    }
}

pub(crate) fn current() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

pub(crate) fn gpu(frame: u64, start: u64, end: u64) {
    put(Event { frame, thread: 0, kind: "gpu", start, end, resource: 0, bytes: 0 });
}

pub(crate) fn present_thread() {
    if !enabled() {
        return;
    }
    let previous = PRESENT_THREAD.swap(thread(), Ordering::Relaxed);
    if previous == 0 {
        let _ = std::thread::Builder::new().name("victory-frame-sample".into()).spawn(sample);
    }
}

pub(crate) fn frame_end() {
    if !enabled() {
        return;
    }
    let frame = FRAME.fetch_add(1, Ordering::Relaxed);
    let now = ticks();
    put(Event { frame, thread: thread(), kind: "frame_end", start: now, end: now,
        resource: 0, bytes: LOST.swap(0, Ordering::Relaxed) });
}

pub(crate) struct Span {
    kind: &'static str,
    start: Option<u64>,
    resource: u64,
    bytes: u64,
}

pub(crate) struct RelayReadback {
    end: u64,
    frame: u64,
}

pub(crate) fn finished_relay_readback(took: std::time::Duration, bytes: u64) -> Option<RelayReadback> {
    if !enabled() {
        return None;
    }
    let end = ticks();
    let elapsed = (took.as_nanos() * u128::from(frequency()) / 1_000_000_000) as u64;
    let frame = current();
    put(Event { frame, thread: thread(), kind: "relay_readback",
        start: end.saturating_sub(elapsed), end, resource: 0, bytes });
    Some(RelayReadback { end, frame })
}

impl RelayReadback {
    pub(crate) fn merged(self, by_land: bool, resources: impl Iterator<Item = (u64, u64)>) {
        let thread = thread();
        let end = ticks();
        let frame = current();
        let kind = if by_land { "relay_land_cpu" } else { "relay_merge_cpu" };
        let mut totals = std::collections::BTreeMap::<u64, u64>::new();
        for (resource, bytes) in resources {
            *totals.entry(resource).or_default() += bytes;
        }
        for (resource, bytes) in totals {
            put(Event { frame: self.frame, thread, kind: "relay_resource",
                start: self.end, end: self.end, resource, bytes });
            put(Event { frame, thread, kind, start: self.end, end, resource, bytes });
        }
    }
}

pub(crate) fn recorded(took: std::time::Duration) {
    if took.as_micros() < 100 || !enabled() {
        return;
    }
    let end = ticks();
    let elapsed = (took.as_nanos() * u128::from(frequency()) / 1_000_000_000) as u64;
    put(Event { frame: current(), thread: thread(), kind: "translation",
        start: end.saturating_sub(elapsed), end, resource: 0, bytes: 0 });
}

pub(crate) fn span(kind: &'static str) -> Span {
    readback(kind, 0, 0)
}

pub(crate) fn readback(kind: &'static str, resource: u64, bytes: u64) -> Span {
    Span { kind, start: enabled().then(ticks), resource, bytes }
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some(start) = self.start {
            put(Event { frame: current(), thread: thread(), kind: self.kind, start, end: ticks(),
                resource: self.resource, bytes: self.bytes });
        }
    }
}

fn sample() {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, CONTEXT_CONTROL_AMD64, GetThreadContext};
    use windows_sys::Win32::System::Threading::{
        OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_SUSPEND_RESUME,
    };
    #[repr(align(16))]
    struct Aligned(CONTEXT);
    let mut id = 0;
    let mut handle: *mut std::ffi::c_void = std::ptr::null_mut();
    loop {
        let target = PRESENT_THREAD.load(Ordering::Relaxed);
        if target != id {
            // SAFETY: closing an owned handle and opening the present thread.
            unsafe {
                if !handle.is_null() { CloseHandle(handle); }
                handle = OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT, 0, target);
            }
            id = target;
        }
        // SAFETY: the thread is always resumed before sending, allocating or locking.
        let pc = unsafe {
            if handle.is_null() || SuspendThread(handle) == u32::MAX {
                None
            } else {
                let mut context = Aligned(std::mem::zeroed());
                context.0.ContextFlags = CONTEXT_CONTROL_AMD64;
                let found = GetThreadContext(handle, &mut context.0) != 0;
                ResumeThread(handle);
                found.then_some(context.0.Rip)
            }
        };
        if let Some(resource) = pc {
            let at = ticks();
            put(Event { frame: current(), thread: id, kind: "sample", start: at, end: at, resource, bytes: 0 });
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
