//! Bounded adaptation of victory-amd renderer port #1 (GPL-3.0-or-later).
//! Open only fully mapped, contiguous physical pages through our own view.
//! Never pin the title's virtual view or create overlapping placed resources.
//! Experimental: the existing in-place path does not track all GPU writes
//! through aliases. Require synchronous submissions and explicit opt-in.
use super::*;
use std::sync::{Mutex, OnceLock};

const LOW: u64 = 1 << 32;
const MAX_ONE: u64 = 256 << 20;
static LIVE: Mutex<Vec<Region>> = Mutex::new(Vec::new());
static COUNTS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
static REUSED: AtomicU64 = AtomicU64::new(0);
static REUSED_BYTES: AtomicU64 = AtomicU64::new(0);
static ALIAS_LIMIT: AtomicU64 = AtomicU64::new(0);
const MAX_ALIASES: usize = 128;

/// Opt-in until descriptor invalidation and GPU ordering are validated on
/// the actual driver. This does not enable section sharing by itself.
fn reuse_backing() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_V2_SHARED_BACKING").is_some_and(|v| v == "1"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Alias {
    virtual_start: u64,
    generation: u64,
}

/// Bounded history of virtual ranges that have been handed out from a
/// backing. Old entries stay until the backing dies: a remap can still
/// require rebinding a descriptor which holds an old COM reference.
fn note_alias(aliases: &mut Vec<Alias>, alias: Alias) -> bool {
    if let Some(old) = aliases.iter_mut().find(|a| a.virtual_start == alias.virtual_start) {
        old.generation = alias.generation;
        return true;
    }
    if aliases.len() >= MAX_ALIASES || aliases.try_reserve(1).is_err() {
        return false;
    }
    aliases.push(alias);
    true
}

/// Only equal aligned spans are interchangeable today. A contained span
/// with a different extent would change the host resource width seen by
/// descriptor validation, and a partial overlap needs a different strategy.
fn same_extent(a: PhysicalSpan, b: PhysicalSpan) -> bool {
    a == b && a.start < a.end
}

fn count_view(window: bool, len: u64) {
    let at = if window { 0 } else { 2 };
    STATS[at].fetch_add(1, Ordering::Relaxed);
    STATS[at + 1].fetch_add(len, Ordering::Relaxed);
}

struct Region {
    // Release buffer first, heap second, view last. Keep the view even if
    // UnmapViewOfFile temporarily fails (the driver may still pin it).
    buffer: Option<ID3D12Resource>,
    heap: Option<ID3D12Heap>,
    view: usize,
    section_id: u64,
    offset: u64,
    bytes: u64,
    aliases: Vec<Alias>,
}

impl Region {
    fn span(&self) -> PhysicalSpan {
        PhysicalSpan { section: self.section_id, start: self.offset, end: self.offset + self.bytes }
    }
}
// SAFETY: D3D12 objects are free-threaded; the view is only an integer here.
unsafe impl Send for Region {}

fn mode() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let wanted = match std::env::var("VICTORY_SECTION_PORT").as_deref() {
            Ok("1") => 1, // low 32-bit graphics heap only
            Ok("2") => 2, // all contiguous physical ranges, experimental
            _ => 0,
        };
        if wanted != 0 && (crate::host::late()
            || crate::shadow::relay()
            || std::env::var_os("VICTORY_THIN").is_none_or(|v| v != "0")
            || std::env::var_os("VICTORY_HEAP_SYNC_ASIDE").is_none_or(|v| v != "0")
            || std::env::var_os("VICTORY_HEAP_SYNC").is_some_and(|v| v == "0"))
        {
            tracing::warn!("section port refused: requires RELAY=0, LATE_WAIT=0, THIN=0, HEAP_SYNC=1, HEAP_SYNC_ASIDE=0");
            return 0;
        }
        wanted
    })
}

fn budget() -> u64 {
    static BUDGET: OnceLock<u64> = OnceLock::new();
    *BUDGET.get_or_init(|| std::env::var("VICTORY_SECTION_PORT_MB").ok()
        .and_then(|s| s.parse::<u64>().ok()).unwrap_or(512).min(1024) << 20)
}

pub(super) fn enabled() -> bool { mode() != 0 && budget() != 0 }

fn aligned(start: u64, len: u64) -> Option<(u64, u64)> {
    if len == 0 { return None; }
    let lo = start & !(K64 as u64 - 1);
    let hi = start.checked_add(len)?.checked_next_multiple_of(K64 as u64)?;
    let bytes = hi.checked_sub(lo)?;
    (bytes != 0 && bytes <= MAX_ONE).then_some((lo, bytes))
}

fn overlaps(a: u64, n: u64, b: u64, m: u64) -> bool {
    n != 0 && m != 0 && a < b.saturating_add(m) && b < a.saturating_add(n)
}

fn rejected(index: usize) {
    COUNTS[index].fetch_add(1, Ordering::Relaxed);
}

fn unmap(view: usize) -> bool {
    // SAFETY: a view that this module mapped, never a title address.
    unsafe { mem::UnmapViewOfFile(mem::MEMORY_MAPPED_VIEW_ADDRESS { Value: view as *mut c_void }) != 0 }
}

fn committed(view: usize, len: usize) -> bool {
    let Some(end) = view.checked_add(len) else { return false; };
    let mut at = view;
    while at < end {
        let mut info: mem::MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a plain query into a sized output.
        let n = unsafe { mem::VirtualQuery(at as *const c_void, &mut info, size_of_val(&info)) };
        if n == 0 || info.State != mem::MEM_COMMIT || info.Type != mem::MEM_MAPPED
            || info.Protect != mem::PAGE_READWRITE { return false; }
        let next = (info.BaseAddress as usize).saturating_add(info.RegionSize);
        if next <= at { return false; }
        at = next;
    }
    true
}

/// Called under the shadow map lock. Never block for the mapping lock:
/// remapping takes that lock first and then removes shadows from the maps.
pub(super) fn place_for(start: u64, len: u64, window: bool) -> Option<Placed> {
    if !enabled() { return None; }
    let (lo, bytes) = aligned(start, len)?;
    if mode() == 1 && lo.checked_add(bytes)? > LOW { return None; }
    let Some(_mapping) = crate::watch::title_memory_reading_now() else { rejected(2); return None; };
    let host = crate::host::host()?;
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    // The handle stays valid during MapViewOfFile: section destruction
    // removes its registration under this same lock before closing it.
    let v = views();
    let Some(run) = v.physical.resolve(&v.views, lo as usize, bytes as usize) else {
        rejected(1); return None;
    };
    let (handle, section_id, offset) = (run.handle, run.span.section, run.span.start);
    if offset % K64 as u64 != 0 {
        rejected(1); return None;
    }
    let alias = Alias { virtual_start: lo, generation: run.generation };
    // Reuse the *same* resource, not a second placed resource over the
    // same pages. We hold LIVE and the mapping read guard throughout.
    // Resource/heap clones keep the original pinned view alive; sweep
    // cannot remove it while any of those references exist.
    if reuse_backing() {
        if let Some(region) = live.iter_mut().find(|r| same_extent(r.span(), run.span)) {
            if let (Some(buffer), Some(heap)) = (&region.buffer, &region.heap) {
                if !note_alias(&mut region.aliases, alias) {
                    ALIAS_LIMIT.fetch_add(1, Ordering::Relaxed);
                    return None;
                }
                let bias = start - lo;
                // SAFETY: the registry holds a live resource. The validated
                // physical extent is identical, so the old bias calculation
                // also applies to this virtual view.
                let gpu = unsafe { buffer.GetGPUVirtualAddress() }.checked_add(bias)?;
                count_view(window, len);
                REUSED.fetch_add(1, Ordering::Relaxed);
                REUSED_BYTES.fetch_add(len, Ordering::Relaxed);
                return Some(Placed { buffer: buffer.clone(), heap: heap.clone(), gpu, bias, section_backed: true });
            }
        }
    }
    // Partial overlaps and failed/retiring regions are not reusable.
    // Never create another placed resource over these physical pages.
    if live.iter().any(|r| r.section_id == section_id && overlaps(r.offset, r.bytes, offset, bytes)) {
        rejected(3); return None;
    }
    let used = live.iter().fold(0u64, |n, r| n.saturating_add(r.bytes));
    if used.saturating_add(bytes) > budget() || crate::residency::critical_commit() {
        rejected(4); return None;
    }
    // Reserve the bookkeeping slot before mapping. Error paths can then
    // retain a view which refuses to unmap, rather than leak an untracked pin.
    if live.try_reserve(1).is_err() { rejected(4); return None; }
    let mut aliases = Vec::new();
    if !note_alias(&mut aliases, alias) { rejected(4); return None; }
    // SAFETY: the handle and checked extent belong to a registered section.
    let view = unsafe { mem::MapViewOfFile(handle as _, mem::FILE_MAP_WRITE,
        (offset >> 32) as u32, offset as u32, bytes as usize) }.Value as usize;
    drop(v);
    if view == 0 { rejected(5); return None; }
    let mut region = Region { buffer: None, heap: None, view, section_id, offset, bytes, aliases };
    if !committed(view, bytes as usize) {
        rejected(1);
        if !unmap(view) { live.push(region); }
        return None;
    }
    let heap = match open(&host.device, From::Part(view, bytes as usize)) {
        Ok(heap) => heap,
        Err(error) => {
            let n = COUNTS[5].fetch_add(1, Ordering::Relaxed) + 1;
            if n.is_power_of_two() { tracing::warn!(n, %error, bytes, "section port: driver declined shared heap"); }
            if !unmap(view) { live.push(region); }
            return None;
        }
    };
    // Never issue tile mappings. One resource covers exactly the aligned
    // requested extent; the Shadow's bias handles the unaligned start.
    let buffer = match place(&host.device, &heap, 0, bytes) {
        Ok(buffer) => buffer,
        Err(error) => {
            rejected(5);
            tracing::debug!(%error, bytes, "section port: placed buffer refused");
            region.heap = Some(heap);
            live.push(region); // sweep releases the heap, then the view
            return None;
        }
    };
    // SAFETY: a live buffer.
    let gpu = unsafe { buffer.GetGPUVirtualAddress() } + (start - lo);
    region.buffer = Some(buffer.clone());
    region.heap = Some(heap.clone());
    live.push(region);
    count_view(window, len);
    let n = COUNTS[0].fetch_add(1, Ordering::Relaxed) + 1;
    if n <= 16 || n.is_power_of_two() {
        tracing::info!(n, start = format_args!("{start:#x}"), bytes, section_id, mapping_generation = run.generation, pinned_mib = (used + bytes) >> 20,
            "section port: physical pages shared without host copy");
    }
    Some(Placed { buffer, heap, gpu, bias: start - lo, section_backed: true })
}

/// A successful shared buffer has one extra COM reference in LIVE.
/// Reuse and sweep both hold LIVE, so refs==1 here means nobody outside
/// the registry holds it, and no new reference can be issued during sweep.
/// A concurrently dropping Shadow may still
/// hold the heap; only release that after its own reference count is one.
/// Host::sweep calls this with no submission in flight.
pub(super) fn sweep() {
    if !enabled() { return; }
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    live.retain_mut(|r| {
        if r.buffer.as_ref().is_some_and(|b| crate::host::references(b) != 1) { return true; }
        drop(r.buffer.take());
        if r.heap.as_ref().is_some_and(|h| crate::host::references(h) != 1) { return true; }
        drop(r.heap.take());
        if !unmap(r.view) { return true; }
        COUNTS[6].fetch_add(1, Ordering::Relaxed);
        COUNTS[7].fetch_add(r.bytes, Ordering::Relaxed);
        false
    });
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::now_ms();
    let last = LAST.load(Ordering::Relaxed);
    if now.saturating_sub(last) >= 5000 && LAST.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
        let bytes: u64 = live.iter().map(|r| r.bytes).sum();
        let live_resources = live.iter().filter(|r| r.buffer.is_some()).count();
        tracing::info!(regions = live.len(), live_resources, pinned_mib = bytes >> 20,
            opened = COUNTS[0].load(Ordering::Relaxed), not_contiguous = COUNTS[1].load(Ordering::Relaxed),
            remapping = COUNTS[2].load(Ordering::Relaxed), overlaps = COUNTS[3].load(Ordering::Relaxed),
            budget_or_commit = COUNTS[4].load(Ordering::Relaxed), driver_or_view = COUNTS[5].load(Ordering::Relaxed),
            released = COUNTS[6].load(Ordering::Relaxed), released_mib = COUNTS[7].load(Ordering::Relaxed) >> 20,
            aliases_tracked = live.iter().map(|r| r.aliases.len()).sum::<usize>(),
            reused_views = REUSED.load(Ordering::Relaxed),
            reused_logical_mib = REUSED_BYTES.load(Ordering::Relaxed) >> 20,
            alias_limit = ALIAS_LIMIT.load(Ordering::Relaxed),
            "section port lifetime census");
    }
}

/// On a remap, only expand the shadow scan if a live physical region
/// actually overlaps the changed address. Never hold this lock while
/// taking the shadow maps (the allocation path takes them first).
pub(super) fn touches(at: u64, len: u64) -> bool {
    enabled() && LIVE.lock().unwrap_or_else(|e| e.into_inner()).iter()
        .any(|r| r.buffer.is_some() && r.aliases.iter().any(|alias| overlaps(alias.virtual_start, r.bytes, at, len)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn equal_extent_only_and_section_lifetime() {
        let a = PhysicalSpan { section: 1, start: 0, end: 2 * K64 as u64 };
        assert!(same_extent(a, a));
        assert!(!same_extent(a, PhysicalSpan { section: 2, ..a }));
        assert!(!same_extent(a, PhysicalSpan { end: K64 as u64, ..a }));
        assert!(!same_extent(a, PhysicalSpan { start: K64 as u64, ..a }));
        assert!(!same_extent(a, PhysicalSpan { start: K64 as u64, end: 3 * K64 as u64, ..a }));
    }
    #[test]
    fn alias_history_is_bounded_and_remaps_update_generation() {
        let mut aliases = Vec::new();
        for i in 0..MAX_ALIASES {
            assert!(note_alias(&mut aliases, Alias { virtual_start: i as u64 * K64 as u64, generation: 1 }));
        }
        assert!(!note_alias(&mut aliases, Alias { virtual_start: MAX_ALIASES as u64 * K64 as u64, generation: 2 }));
        assert!(note_alias(&mut aliases, Alias { virtual_start: 0, generation: 3 }));
        assert_eq!(aliases.len(), MAX_ALIASES);
        assert_eq!(aliases[0].generation, 3);
    }
    #[test]
    fn checked_alignment_and_half_open_overlap() {
        assert_eq!(aligned(0x10010, 0x10000), Some((0x10000, 0x20000)));
        assert_eq!(aligned(0x10000, 0), None);
        assert_eq!(aligned(u64::MAX - 3, 3), None);
        assert_eq!(aligned(0, MAX_ONE + 1), None);
        assert!(!overlaps(0, K64 as u64, K64 as u64, K64 as u64));
        assert!(overlaps(0, K64 as u64, K64 as u64 - 1, 1));
    }
}
