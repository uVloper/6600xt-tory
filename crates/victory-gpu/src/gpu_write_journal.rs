//! Experimental observer for the declared buffer writes of host submissions.
//! Physical identities survive virtual aliases, but not section destruction.
//! The observer is NOT a source of coherency decisions: declarations are not
//! proof of writes, and unmapped/private memory and texture writes are not
//! fully represented. It must never suppress waits or copy-back.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

const MAX_SPANS: usize = 32_768;
const MAX_PENDING_SPANS: usize = 65_536;
const MAX_FLIGHTS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Span {
    /// Monotonically assigned identity, not a recyclable Windows handle.
    pub(crate) section: u64,
    pub(crate) start: u64,
    pub(crate) end: u64,
}

#[derive(Default)]
pub(crate) struct Batch {
    spans: Vec<Span>,
    pub(crate) declared: u64,
    pub(crate) mapped: u64,
    pub(crate) incomplete: bool,
}

impl Batch {
    /// Collect exact byte intervals, without allocating a record per byte or
    /// per physical page. On exhaustion, explicitly lose coverage.
    pub(crate) fn add(&mut self, span: Span) -> bool {
        if span.start >= span.end || span.section == 0 {
            self.incomplete = true;
            return false;
        }
        if self.spans.len() >= MAX_SPANS || self.spans.try_reserve(1).is_err() {
            self.incomplete = true;
            return false;
        }
        self.mapped = self.mapped.saturating_add(span.end - span.start);
        self.spans.push(span);
        true
    }

    /// Merge overlapping or adjacent writes to the same physical identity.
    /// This also deduplicates identical declarations through aliases.
    fn normalize(&mut self) -> u64 {
        self.spans.sort_unstable();
        let mut n = 0usize;
        for i in 0..self.spans.len() {
            let span = self.spans[i];
            if n > 0 && self.spans[n - 1].section == span.section
                && span.start <= self.spans[n - 1].end
            {
                self.spans[n - 1].end = self.spans[n - 1].end.max(span.end);
            } else {
                self.spans[n] = span;
                n += 1;
            }
        }
        self.spans.truncate(n);
        self.spans.iter().map(|r| r.end - r.start).fold(0, u64::saturating_add)
    }
}

/// Inputs have been normalized and sorted by physical identity and offset.
fn overlaps(a: &[Span], b: &[Span]) -> bool {
    let (mut i, mut j) = (0, 0);
    while let (Some(x), Some(y)) = (a.get(i), b.get(j)) {
        if x.section < y.section || (x.section == y.section && x.end <= y.start) {
            i += 1;
        } else if y.section < x.section || (x.section == y.section && y.end <= x.start) {
            j += 1;
        } else {
            return true;
        }
    }
    false
}

struct Flight {
    number: u64,
    writes: Batch,
}

#[derive(Default)]
struct Journal {
    flights: VecDeque<Flight>,
    // If a submission was discarded because of a limit or allocation
    // failure, its potential conflicts remain unknown until completion.
    lost_through: u64,
}

#[derive(Debug, PartialEq, Eq)]
enum Coverage {
    Overlap,
    Unknown,
    NoRecordedOverlap,
}

impl Journal {
    fn retire(&mut self, finished: u64) {
        while self.flights.front().is_some_and(|f| f.number <= finished) {
            self.flights.pop_front();
        }
        if self.lost_through <= finished {
            self.lost_through = 0;
        }
    }

    fn compare(&self, writes: &Batch) -> Coverage {
        if self.flights.iter().any(|f| overlaps(&f.writes.spans, &writes.spans)) {
            return Coverage::Overlap;
        }
        if self.lost_through != 0 || writes.incomplete
            || self.flights.iter().any(|f| f.writes.incomplete)
        {
            Coverage::Unknown
        } else {
            Coverage::NoRecordedOverlap
        }
    }

    fn record(&mut self, number: u64, writes: Batch) {
        // Even an empty incomplete batch matters. Keep its uncertainty
        // until the corresponding submission has finished.
        let capacity = writes.spans.capacity();
        if capacity > MAX_PENDING_SPANS {
            self.lost_through = self.lost_through.max(number);
            return;
        }
        while self.flights.len() >= MAX_FLIGHTS
            || self.flights.iter().map(|f| f.writes.spans.capacity()).sum::<usize>()
                .saturating_add(capacity) > MAX_PENDING_SPANS
        {
            let Some(old) = self.flights.pop_front() else { break; };
            self.lost_through = self.lost_through.max(old.number);
        }
        if self.flights.try_reserve(1).is_err() {
            self.lost_through = self.lost_through.max(number);
            return;
        }
        self.flights.push_back(Flight { number, writes });
    }
}

static JOURNAL: OnceLock<Mutex<Journal>> = OnceLock::new();

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_GPU_WRITE_JOURNAL").is_some_and(|v| v == "1"))
}

/// Observe the virtual addresses at preparation time. This cannot prove
/// that an already-recorded GPU resource still refers to those same pages
/// after a remap, so the result is diagnostic even with full coverage.
pub(crate) fn observe(number: u64, finished: u64, ranges: impl Iterator<Item = (usize, usize)>) {
    let started = std::time::Instant::now();
    let mut batch = crate::inplace::capture_physical_writes(ranges);
    let unique = batch.normalize();
    let declared = batch.declared;
    let mapped = batch.mapped;
    let incomplete = batch.incomplete;
    let mut journal = JOURNAL.get_or_init(|| Mutex::new(Journal::default()))
        .lock().unwrap_or_else(|e| e.into_inner());
    journal.retire(finished);
    let coverage = journal.compare(&batch);
    let pending_before = journal.flights.len();
    journal.record(number, batch);
    let lost = journal.lost_through != 0;
    drop(journal);

    // Cumulative counts, rather than a log line per submission. Time is
    // included to quantify the overhead of this optional observer.
    static TOTAL: Mutex<[u64; 8]> = Mutex::new([0; 8]);
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    use std::sync::atomic::Ordering::Relaxed;
    let values = [1, declared, mapped, unique, u64::from(incomplete),
        u64::from(coverage == Coverage::Overlap), u64::from(coverage == Coverage::Unknown),
        started.elapsed().as_micros() as u64];
    let mut total = TOTAL.lock().unwrap_or_else(|e| e.into_inner());
    for (old, value) in total.iter_mut().zip(values) {
        *old = old.saturating_add(value);
    }
    let values = *total;
    drop(total);
    let total = values;
    let now = crate::host::coarse_ms();
    let last = LAST.load(Relaxed);
    if now.saturating_sub(last) >= 5000
        && LAST.compare_exchange(last, now, Relaxed, Relaxed).is_ok()
    {
        tracing::info!(submission = number, finished, pending_before, lost,
            submissions = total[0], declared_mib = total[1] >> 20,
            mapped_mib = total[2] >> 20, unique_per_submission_mib = total[3] >> 20,
            incomplete_submissions = total[4], overlapping_submissions = total[5],
            unknown_submissions = total[6], observer_ms = total[7] / 1000,
            "GPU write journal: declared buffer ranges, cumulative (not observed GPU stores)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(ranges: &[(u64, u64, u64)]) -> Batch {
        let mut b = Batch::default();
        for &(section, start, end) in ranges {
            assert!(b.add(Span { section, start, end }));
        }
        b.normalize();
        b
    }

    #[test]
    fn aliases_merge_but_distinct_section_generations_do_not() {
        let mut b = batch(&[(1, 0, 64), (1, 32, 96), (1, 0, 64), (2, 0, 64)]);
        assert_eq!(b.normalize(), 160);
        assert_eq!(b.spans.len(), 2);
        assert_eq!(b.mapped, 256);
        assert!(!overlaps(&b.spans, &batch(&[(3, 0, 96)]).spans));
    }

    #[test]
    fn overlapping_inflight_writes_are_retired_only_after_completion() {
        let mut j = Journal::default();
        j.record(4, batch(&[(1, 0, 100)]));
        let b = batch(&[(1, 99, 200)]);
        assert_eq!(j.compare(&b), Coverage::Overlap);
        assert_eq!(j.compare(&batch(&[(1, 100, 200)])), Coverage::NoRecordedOverlap);
        j.retire(3);
        assert_eq!(j.compare(&b), Coverage::Overlap);
        j.retire(4);
        assert_eq!(j.compare(&b), Coverage::NoRecordedOverlap);
    }

    #[test]
    fn incomplete_coverage_and_capacity_loss_cannot_report_no_overlap() {
        let mut j = Journal::default();
        let mut unknown = Batch::default();
        unknown.incomplete = true;
        j.record(1, unknown);
        let b = batch(&[(2, 0, 32)]);
        assert_eq!(j.compare(&b), Coverage::Unknown);
        j.retire(1);
        for n in 2..=MAX_FLIGHTS as u64 + 2 {
            j.record(n, batch(&[(1, 0, 32)]));
        }
        assert_eq!(j.lost_through, 2);
        assert_eq!(j.compare(&b), Coverage::Unknown);
        j.retire(2);
        assert_eq!(j.compare(&b), Coverage::NoRecordedOverlap);
    }
}
