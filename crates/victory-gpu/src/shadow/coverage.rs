//! Exact declarations and their derived byte coverage. Coverage is never a
//! flight identifier: retirement must remove the original declarations.
//! All operations are protected by Shadow::pending's existing mutex.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

type Span = (usize, usize);

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_V2_COHERENCY").is_some_and(|v| v == "1"))
}

static QUERIES: AtomicU64 = AtomicU64::new(0);
static EXACT: AtomicU64 = AtomicU64::new(0);
static UNION: AtomicU64 = AtomicU64::new(0);
pub(super) static RELEASED: AtomicU64 = AtomicU64::new(0);

pub(super) fn line() {
    let q = QUERIES.swap(0, Relaxed);
    let exact = EXACT.swap(0, Relaxed);
    let union = UNION.swap(0, Relaxed);
    let released = RELEASED.swap(0, Relaxed);
    if q != 0 || released != 0 {
        tracing::info!(queries = q, exact_ranges = exact, coverage_ranges = union,
            released_snapshot_bytes = released, "V2 coherency coverage since last frame line");
    }
}

pub(super) struct PendingWrites {
    exact: Vec<Span>,
    // Sorted, non-overlapping half-open intervals. Adjacent spans join.
    union: Vec<Span>,
    indexed: bool,
    valid: bool,
}

impl Default for PendingWrites {
    fn default() -> Self { Self::new(enabled()) }
}

impl PendingWrites {
    fn new(indexed: bool) -> Self {
        Self { exact: Vec::new(), union: Vec::new(), indexed, valid: true }
    }

    pub(super) fn iter(&self) -> std::slice::Iter<'_, Span> { self.exact.iter() }
    pub(super) fn exact(&self) -> &[Span] { &self.exact }
    pub(super) fn contains(&self, span: &Span) -> bool { self.exact.contains(span) }
    pub(super) fn is_empty(&self) -> bool { self.exact.is_empty() }

    pub(super) fn push(&mut self, span: Span) {
        self.exact.push(span);
        if !self.indexed || !self.valid { return; }
        if span.0 >= span.1 {
            self.valid = false;
            self.union.clear();
        } else {
            insert(&mut self.union, span);
        }
    }

    pub(super) fn retain(&mut self, keep: impl FnMut(&Span) -> bool) {
        let before = self.exact.len();
        self.exact.retain(keep);
        if !self.indexed || before == self.exact.len() { return; }
        // Rebuild from surviving exact declarations, not the old union:
        // retiring one flight may leave part of its range held by another.
        self.union.clear();
        self.valid = self.exact.iter().all(|&(a,b)| a < b);
        if self.valid {
            self.union.extend_from_slice(&self.exact);
            self.union.sort_unstable();
            let mut n = 0;
            for i in 0..self.union.len() {
                let span = self.union[i];
                if n != 0 && span.0 <= self.union[n-1].1 {
                    self.union[n-1].1 = self.union[n-1].1.max(span.1);
                } else {
                    self.union[n] = span;
                    n += 1;
                }
            }
            self.union.truncate(n);
        }
    }

    // Invalid/empty spans retain the legacy path, including its boundaries.
    pub(super) fn gaps(&self, from: usize, to: usize) -> Option<Vec<Span>> {
        if !self.indexed || !self.valid || from >= to { return None; }
        QUERIES.fetch_add(1, Relaxed);
        EXACT.fetch_add(self.exact.len() as u64, Relaxed);
        UNION.fetch_add(self.union.len() as u64, Relaxed);
        let mut out = Vec::new();
        let mut at = from;
        let first = self.union.partition_point(|&(_, b)| b <= from);
        for &(a,b) in &self.union[first..] {
            if a >= to { break; }
            if a > at { out.push((at, a)); }
            at = at.max(b);
            if at >= to { break; }
        }
        if at < to { out.push((at, to)); }
        Some(out)
    }

    pub(super) fn overlaps(&self, from: usize, to: usize) -> bool {
        if self.indexed && self.valid && from < to {
            let i = self.union.partition_point(|&(_, b)| b <= from);
            self.union.get(i).is_some_and(|&(a,_)| a < to)
        } else {
            self.exact.iter().any(|&(a,b)| a < to && b > from)
        }
    }
}

fn insert(union: &mut Vec<Span>, (mut a, mut b): Span) {
    let first = union.partition_point(|&(_, end)| end < a);
    let mut last = first;
    while last < union.len() && union[last].0 <= b {
        a = a.min(union[last].0);
        b = b.max(union[last].1);
        last += 1;
    }
    if first == last {
        union.insert(first, (a,b));
    } else {
        union[first] = (a,b);
        if first + 1 < last { drop(union.drain(first+1..last)); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlapping_flights_survive_partial_retirement() {
        let mut p = PendingWrites::new(true);
        p.push((0,16)); p.push((8,24)); p.push((24,32));
        assert_eq!(p.gaps(0,40), Some(vec![(32,40)]));
        p.retain(|&r| r != (0,16));
        assert_eq!(p.gaps(0,40), Some(vec![(0,8),(32,40)]));
        assert!(p.overlaps(8,9));
        assert!(!p.overlaps(7,8));
        assert_eq!(p.exact(), &[(8,24),(24,32)]);
    }
    #[test]
    fn degenerate_ranges_fall_back_until_removed() {
        let mut p = PendingWrites::new(true);
        p.push((0,20)); p.push((10,10));
        assert_eq!(p.gaps(0,30), None);
        p.retain(|&(a,b)| a < b);
        assert_eq!(p.gaps(0,30), Some(vec![(20,30)]));
        let mut legacy = PendingWrites::new(false);
        legacy.push((2,9));
        assert_eq!(legacy.gaps(0,10), None);
        assert!(legacy.overlaps(8,10));
    }
    #[test]
    fn byte_model_matches_index_across_insert_and_retire() {
        let mut p = PendingWrites::new(true);
        let mut seed = 17u32;
        for step in 0..1200 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let a = (seed as usize >> 8) % 128;
            let b = (a+1+(seed as usize % 20)).min(128);
            if step % 3 == 0 { p.retain(|&(x,y)| !(x < b && y > a)); }
            else { p.push((a,b)); }
            let gaps = p.gaps(0,128).unwrap();
            for i in 0..128 {
                let covered = p.exact().iter().any(|&(x,y)| x <= i && i < y);
                assert_eq!(p.overlaps(i,i+1), covered);
                assert_eq!(gaps.iter().any(|&(x,y)| x <= i && i < y), !covered);
            }
        }
    }
}
