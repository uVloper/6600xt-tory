//! Host-memory admission for speculative texture work and reusable upload storage.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use windows_sys::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;
static PRESSURED: AtomicBool = AtomicBool::new(false);
static RECLAIM_REQUESTED: AtomicBool = AtomicBool::new(false);
static HEADROOM: AtomicU64 = AtomicU64::new(u64::MAX);

fn memory_status() -> Option<MEMORYSTATUSEX> {
    // SAFETY: the API initializes the fields of a correctly sized structure.
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some(status)
}

// The texture sweep may run for seconds inside a single submitted frame.
static NEXT_COMMIT_SAMPLE: AtomicU64 = AtomicU64::new(0);
static AVAILABLE_COMMIT: AtomicU64 = AtomicU64::new(u64::MAX);
static ABOVE_SOFT: AtomicBool = AtomicBool::new(false);
static ABOVE_HARD: AtomicBool = AtomicBool::new(false);
static RETRY_UPLOAD_AT: AtomicU64 = AtomicU64::new(0);

pub(crate) fn allocation_error(error: &windows::core::Error) {
    if error.code() == windows::Win32::Foundation::E_OUTOFMEMORY {
        external_allocation_failure();
    }
}

/// Something could not get memory: the next sweep trims at once
/// (`take_reclaim_request`), as after a failed D3D12 allocation.
pub(crate) fn external_allocation_failure() {
    request_reclaim();
    RETRY_UPLOAD_AT.fetch_max(crate::host::coarse_ms().saturating_add(500), Ordering::Relaxed);
}

/// Admission hint only: read the last published commit sample without taking
/// renderer locks, since the caller can hold the DirectStorage scheduler lock.
/// Keep a progress floor so a load is not dependent on a future GPU present.
pub(crate) fn streaming_budget(configured: u64) -> u64 {
    streaming_budget_for(configured, AVAILABLE_COMMIT.load(Ordering::Relaxed))
}

fn streaming_budget_for(configured: u64, available: u64) -> u64 {
    configured.min((available.saturating_sub(512 * MIB) / 4).max(32 * MIB))
}

#[cfg(test)]
#[test]
fn streaming_budget_keeps_progress_and_honors_configured_limit() {
    assert_eq!(streaming_budget_for(256 * MIB, u64::MAX), 256 * MIB);
    assert_eq!(streaming_budget_for(256 * MIB, 768 * MIB), 64 * MIB);
    assert_eq!(streaming_budget_for(256 * MIB, 0), 32 * MIB);
    assert_eq!(streaming_budget_for(16 * MIB, 0), 16 * MIB);
}

pub(crate) fn request_reclaim() {
    RECLAIM_REQUESTED.store(true, Ordering::Release);
}

pub(crate) fn reclaim_requested() -> bool {
    RECLAIM_REQUESTED.load(Ordering::Acquire)
}

pub(crate) fn take_reclaim_request() -> bool {
    RECLAIM_REQUESTED.swap(false, Ordering::AcqRel)
}

thread_local! {
    static STAGING_DEFERRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn note_staging_deferred() {
    STAGING_DEFERRED.set(true);
}

pub(crate) fn take_staging_deferred() -> bool {
    STAGING_DEFERRED.replace(false)
}

pub(crate) fn upload_refused() -> bool {
    crate::host::coarse_ms() < RETRY_UPLOAD_AT.load(Ordering::Relaxed)
}

fn configured_limits() -> (Option<u64>, Option<u64>) {
    static LIMITS: OnceLock<(Option<u64>, Option<u64>)> = OnceLock::new();
    *LIMITS.get_or_init(|| {
        let bytes = |name| std::env::var(name).ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .and_then(|value| value.checked_mul(MIB))
            .filter(|&value| value != 0);
        (bytes("VICTORY_COMMIT_SOFT_MIB"), bytes("VICTORY_COMMIT_HARD_MIB"))
    })
}

fn commit_ceiling(limit: u64, configured: (Option<u64>, Option<u64>)) -> (u64, u64) {
    let hard = configured.1.unwrap_or_else(|| limit.saturating_sub(1536 * MIB))
        .min(limit.saturating_sub(256 * MIB));
    let soft = configured.0.unwrap_or_else(|| limit.saturating_sub(4 * GIB)).min(hard);
    (soft, hard)
}

/// GlobalMemoryStatusEx's commit fields may reflect a lower process limit.
/// Use the system-wide total for configured MiB ceilings and honor the
/// smaller process headroom for decisions to admit speculative work.
fn update_commit(status: &MEMORYSTATUSEX) -> u64 {
    let mut perf = PERFORMANCE_INFORMATION::default();
    perf.cb = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
    // SAFETY: perf is writable for its full, correctly reported size.
    let system = unsafe { GetPerformanceInfo(&mut perf, perf.cb) } != 0;
    let mut available = status.ullAvailPageFile;
    let (soft, hard) = if system {
        let page = perf.PageSize as u64;
        let total = (perf.CommitTotal as u64).saturating_mul(page);
        let limit = (perf.CommitLimit as u64).saturating_mul(page);
        let (soft, hard) = commit_ceiling(limit, configured_limits());
        available = available.min(limit.saturating_sub(total));
        (total >= soft, total >= hard)
    } else {
        (available <= 4 * GIB, available <= 1536 * MIB)
    };
    // The card's share of the PC's memory runs out on its own, with commit
    // left. Kept apart from commit: only what lives in that share (upload,
    // shared and staging buffers) is admitted by its room
    // ([`shared_room`]). Folded into commit (14f7109), a share 700 MB short
    // of its budget read as commit under 1.5 GiB: `critical_commit` stood
    // for the whole 01/12 GPURO run, the snapshot pool was emptied at every
    // return (58 GB committed again in 152 s), windows idle 250 ms were let
    // go and texture prefetch was held to 16 MiB a frame.
    SHARED_ROOM.store(update_shared(), Ordering::Relaxed);
    AVAILABLE_COMMIT.store(available, Ordering::Relaxed);
    ABOVE_SOFT.store(soft || SHARED_SOFT.load(Ordering::Relaxed), Ordering::Relaxed);
    ABOVE_HARD.store(hard, Ordering::Relaxed);
    available
}

/// Room left in the card's share of the PC's memory, as last sampled
/// (`u64::MAX`: not known or not watched).
static SHARED_ROOM: AtomicU64 = AtomicU64::new(u64::MAX);

/// Room for a new buffer in the card's share of the PC's memory: the
/// smaller of the commit left and that share's room.
fn shared_room(commit: u64) -> u64 {
    commit.min(SHARED_ROOM.load(Ordering::Relaxed))
}

/// Whether the PC's memory the card may use (DXGI's non-local segment) is
/// watched beside the system's commit (on by default;
/// `VICTORY_SHARED_GUARD=0`: commit alone, as before).
///
/// Windows lets a card use at most about half the PC's RAM: 8 GB on a 16 GB
/// PC. Every host copy of title memory (`Host::shared_buffer`), upload
/// buffer, list scratch chunk and texture staging buffer is in that share.
/// Once it is full the driver refuses allocations of 256 KiB with
/// `E_OUTOFMEMORY` while the system still has commit left: the 01/12 run
/// on a 16 GB PC failed thousands of them with 484 MiB of commit free and
/// ended when a host list could not close. Vice-Tay (TaynanGT/Vice-Tay
/// d7dd084, `docs/small-memory.md`, issue #1520) found the same end on 16
/// GB and sizes its caches to that share.
fn shared_guard() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_SHARED_GUARD").is_none_or(|v| v != "0"))
}

/// The card's share of the PC's memory: its budget, its use, and whether
/// the use is past the soft and the hard line ([`shared_lines`]).
static SHARED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static SHARED_SOFT: AtomicBool = AtomicBool::new(false);
static SHARED_HARD: AtomicBool = AtomicBool::new(false);

/// The soft and hard lines of use for a shared budget of `budget` bytes:
/// a fifth (at least 1.5 GiB) and a sixteenth (at least 512 MiB) below it.
/// On 16 GB (8 GiB budget): 6.4 and 7.5 GiB.
fn shared_lines(budget: u64) -> (u64, u64) {
    (budget.saturating_sub((budget / 5).max(1536 * MIB)), budget.saturating_sub((budget / 16).max(512 * MIB)))
}

#[cfg(test)]
#[test]
fn shared_lines_on_sixteen_gigabytes() {
    let (soft, hard) = shared_lines(8 * GIB);
    assert!(soft < hard && hard < 8 * GIB);
    assert_eq!(hard, 8 * GIB - 512 * MIB);
}

/// Samples the card's share of the PC's memory. Returns the room left in it
/// (`u64::MAX` when not known or not watched).
fn update_shared() -> u64 {
    if !shared_guard() {
        return u64::MAX;
    }
    let Some([_, _, budget, used]) = crate::host::host().and_then(|h| h.video_memory()) else {
        return u64::MAX;
    };
    if budget == 0 {
        return u64::MAX;
    }
    SHARED[0].store(budget, Ordering::Relaxed);
    SHARED[1].store(used, Ordering::Relaxed);
    let (soft, hard) = shared_lines(budget);
    SHARED_SOFT.store(used >= soft, Ordering::Relaxed);
    SHARED_HARD.store(used >= hard, Ordering::Relaxed);
    budget.saturating_sub(used)
}

/// For the log: the shared budget and use, in bytes.
pub(crate) fn shared_memory() -> [u64; 2] {
    [SHARED[0].load(Ordering::Relaxed), SHARED[1].load(Ordering::Relaxed)]
}

fn sample_commit(now: u64) -> u64 {
    let next = NEXT_COMMIT_SAMPLE.load(Ordering::Relaxed);
    if now >= next
        && NEXT_COMMIT_SAMPLE
            .compare_exchange(next, now.saturating_add(32), Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        && let Some(status) = memory_status()
    {
        update_commit(&status);
    }
    AVAILABLE_COMMIT.load(Ordering::Relaxed)
}

fn has_upload_reserve(commit: u64, bake: bool) -> bool {
    // Keep a protective floor against Rust/game OOM aborts without starving
    // bindless world textures or one-shot ped decoration bakes when steady-state
    // commit headroom sits in the 1-4 GiB range on 32 GiB hosts.
    commit >= if bake { 256 * MIB } else { 512 * MIB }
}

fn has_growth_reserve(commit: u64, bake: bool) -> bool {
    // Growing a fresh 64 MiB upload block for speculative bindless prefetch
    // requires more headroom than reusing slices already committed inside the
    // staging pool.
    commit >= if bake { 256 * MIB } else { 1024 * MIB }
}

/// Leave commit for game allocations and submissions already in flight while
/// still letting bindless textures and one-shot material bakes upload.
pub(crate) fn admit_texture_pass(bake: bool) -> bool {
    let now = crate::host::coarse_ms();
    if now < RETRY_UPLOAD_AT.load(Ordering::Relaxed) {
        return false;
    }
    let available = shared_room(sample_commit(now));
    (bake || !(ABOVE_HARD.load(Ordering::Relaxed) || SHARED_HARD.load(Ordering::Relaxed)))
        && has_upload_reserve(available, bake)
}

/// Whether the staging allocator may commit a brand-new OS upload buffer
/// (reusing existing free ranges in already-committed pool blocks stays open
/// whenever `admit_texture_pass` is true).
pub(crate) fn allow_staging_growth(bake: bool) -> bool {
    let now = crate::host::coarse_ms();
    if now < RETRY_UPLOAD_AT.load(Ordering::Relaxed) {
        return false;
    }
    let available = shared_room(sample_commit(now));
    (bake || !(ABOVE_HARD.load(Ordering::Relaxed) || SHARED_HARD.load(Ordering::Relaxed)))
        && has_growth_reserve(available, bake)
}

/// The PC's physical memory, in bytes (0 if the system does not say).
pub(crate) fn physical_total() -> u64 {
    static TOTAL: OnceLock<u64> = OnceLock::new();
    *TOTAL.get_or_init(|| memory_status().map_or(0, |s| s.ullTotalPhys))
}

/// `1/divisor` of the PC's physical memory, at most `most` and at least
/// `least`: for caches whose size was a constant chosen on 32 GB hosts.
pub(crate) fn ram_share(divisor: u64, least: u64, most: u64) -> u64 {
    match physical_total() {
        0 => most,
        total => (total / divisor).clamp(least, most),
    }
}

#[cfg(test)]
#[test]
fn ram_share_is_bounded() {
    let share = ram_share(64, MIB, 512 * MIB);
    assert!((MIB..=512 * MIB).contains(&share));
}

pub(crate) fn limited_host_ram() -> bool {
    static LIMITED: OnceLock<bool> = OnceLock::new();
    *LIMITED.get_or_init(|| memory_status().is_some_and(|s| s.ullTotalPhys <= 32 * GIB))
}

fn next_pressure(was: bool, physical: u64, commit: u64) -> bool {
    if was {
        physical < 5 * GIB || commit < 6 * GIB
    } else {
        physical <= 3 * GIB || commit <= 4 * GIB
    }
}

/// Called by the once-per-second submission sweep. A failed sample keeps the last good state.
pub(crate) fn refresh() {
    let Some(status) = memory_status() else { return };
    let (physical, commit) = (status.ullAvailPhys, update_commit(&status));
    HEADROOM.store(physical.min(commit), Ordering::Relaxed);
    let was = pressured();
    let pressure = ABOVE_SOFT.load(Ordering::Relaxed) || next_pressure(was, physical, commit);
    if pressure != was {
        PRESSURED.store(pressure, Ordering::Relaxed);
        if pressure {
            tracing::warn!(
                pid = std::process::id(),
                frame = crate::frame::current(),
                physical_free_mib = physical >> 20,
                available_commit_mib = commit >> 20,
                buffer_mirror_span_mib = crate::shadow::live_span_bytes() >> 20,
                texture_staging_mib = crate::texture::live_staging_bytes() >> 20,
                spare_scratch_mib = crate::host::ALIVE[4].load(Ordering::Relaxed) >> 20,
                game_filled_gpu_texture_mib = crate::resource::KINDS[1].load(Ordering::Relaxed) >> 20,
                shared_budget_mib = SHARED[0].load(Ordering::Relaxed) >> 20,
                shared_used_mib = SHARED[1].load(Ordering::Relaxed) >> 20,
                "host memory pressure: limiting texture prefetch and idle upload storage"
            );
        } else {
            tracing::info!(physical_free_mib = physical >> 20, available_commit_mib = commit >> 20, "host memory pressure cleared");
        }
    }
}

pub(crate) fn headroom() -> Option<u64> {
    let bytes = HEADROOM.load(Ordering::Relaxed);
    (bytes != u64::MAX).then_some(bytes)
}

pub(crate) fn pressured() -> bool {
    PRESSURED.load(Ordering::Relaxed)
}

/// True when OS commit headroom is critically low (< 1.5 GiB) or an allocation
/// just failed with `E_OUTOFMEMORY`, requiring emergency throttling.
pub(crate) fn critical_commit() -> bool {
    commit_short() || SHARED_HARD.load(Ordering::Relaxed)
}

/// [`critical_commit`] of the system's commit alone: for memory of the
/// process's own (snapshots, the Rust heap), which the card's share of the
/// PC's memory does not hold.
pub(crate) fn commit_short() -> bool {
    let now = crate::host::coarse_ms();
    now < RETRY_UPLOAD_AT.load(Ordering::Relaxed)
        || sample_commit(now) < 1536 * MIB
        || ABOVE_HARD.load(Ordering::Relaxed)
}

/// A soft per-frame admission limit. A single texture can cross it. The
/// queue retains unserved slots so they can be retried on later frames.
pub(crate) fn prefetch_limit(bytes: u64, pressure: bool, critical: bool, limited: bool, staging: u64) -> u64 {
    if critical {
        bytes.min(16 << 20)
    } else if limited && staging >= 768 << 20 {
        bytes.min(32 << 20)
    } else if pressure {
        bytes.min(64 << 20)
    } else {
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bake_and_lookahead_leave_room_for_live_game_allocations() {
        for (commit, bake, lookahead, growth) in [
            (128 * MIB, false, false, false),
            (256 * MIB, true, false, false),
            (512 * MIB, true, true, false),
            (768 * MIB, true, true, false),
            (1024 * MIB, true, true, true),
        ] {
            assert_eq!(has_upload_reserve(commit, true), bake);
            assert_eq!(has_upload_reserve(commit, false), lookahead);
            assert_eq!(has_growth_reserve(commit, false), growth);
        }
    }

    #[test]
    fn either_constraint_enters_pressure_and_both_must_recover() {
        assert!(next_pressure(false, 12 * GIB, 4 * GIB));
        assert!(next_pressure(false, 3 * GIB, 16 * GIB));
        assert!(next_pressure(true, 4 * GIB, 7 * GIB));
        assert!(next_pressure(true, 6 * GIB, 5 * GIB));
        assert!(!next_pressure(true, 5 * GIB, 6 * GIB));
        assert!(!next_pressure(false, 4 * GIB, 5 * GIB));
    }

    #[test]
    fn prefetch_respects_existing_budgets_and_resumes_after_recovery() {
        assert_eq!(prefetch_limit(512 << 20, false, false, true, GIB), 32 << 20);
        assert_eq!(prefetch_limit(512 << 20, false, false, true, (768 << 20) - 1), 512 << 20);
        assert_eq!(prefetch_limit(512 << 20, false, false, false, 2 * GIB), 512 << 20);
        assert_eq!(prefetch_limit(0, true, true, false, 0), 0);
        assert_eq!(prefetch_limit(8 << 20, true, true, false, 0), 8 << 20);
        assert_eq!(prefetch_limit(512 << 20, true, false, false, 0), 64 << 20);
        assert_eq!(prefetch_limit(512 << 20, true, true, false, 0), 16 << 20);
        assert_eq!(prefetch_limit(192 << 20, false, false, false, 0), 192 << 20);
    }
}
