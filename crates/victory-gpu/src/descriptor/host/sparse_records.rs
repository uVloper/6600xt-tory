//! Sparse byte-for-byte mirror of descriptor records, not GPU descriptors.
//! Missing chunks represent the same zero bytes as the dense initial mirror.
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

const CHUNK: usize = 4096;
const SHARDS: usize = 32;
static LIVE: AtomicU64 = AtomicU64::new(0);
static DENSE_EQUIVALENT: AtomicU64 = AtomicU64::new(0);
static ALLOCATED: AtomicU64 = AtomicU64::new(0);

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_SPARSE_DESCRIPTOR_RECORDS").is_some_and(|v| v == "1")
        || std::env::var_os("VICTORY_V2_RENDERER").is_some_and(|v| v == "1"))
}

pub(super) struct SparseRecords {
    len: usize,
    step: usize,
    pages: [Mutex<HashMap<usize, Box<[u8]>>>; SHARDS],
}

impl SparseRecords {
    pub(super) fn new(len: usize, step: usize) -> Self {
        assert!(matches!(step, 16 | 32));
        DENSE_EQUIVALENT.fetch_add(len as u64, Relaxed);
        Self { len, step, pages: std::array::from_fn(|_| Mutex::new(HashMap::new())) }
    }

    pub(super) fn len(&self) -> usize { self.len }

    pub(super) fn changes(&self, first: u32, records: &[u8], out: &mut Vec<u32>) {
        let Some(mut at) = (first as usize).checked_mul(self.step) else { return };
        let bytes = records.len().min(self.len.saturating_sub(at));
        // Match the dense path: trailing partial records do not participate.
        let mut records = &records[..bytes / self.step * self.step];
        while !records.is_empty() {
            let page = at / CHUNK;
            let offset = at % CHUNK;
            let n = records.len().min(CHUNK - offset);
            let (now, rest) = records.split_at(n);
            let mut shard = self.pages[page % SHARDS].lock().unwrap_or_else(|e| e.into_inner());
            if let Some(old) = shard.get_mut(&page) {
                let before = out.len();
                super::changed_records(&mut old[offset..offset + n], now, self.step, (at / self.step) as u32, out);
                // Missing pages mean exactly zero in this mirror. Report
                // all changes first, then reclaim only a wholly zero page.
                // Do not destroy host descriptor slots or GPU resources.
                if out.len() != before && now.iter().all(|&v| v == 0)
                    && old.iter().all(|&v| v == 0)
                {
                    shard.remove(&page);
                    LIVE.fetch_sub(CHUNK as u64, Relaxed);
                }
            } else if now.iter().any(|&b| b != 0) {
                let mut old = vec![0u8; CHUNK].into_boxed_slice();
                super::changed_records(&mut old[offset..offset + n], now, self.step, (at / self.step) as u32, out);
                shard.insert(page, old);
                LIVE.fetch_add(CHUNK as u64, Relaxed);
                ALLOCATED.fetch_add(1, Relaxed);
            }
            at += n;
            records = rest;
        }
    }
}

impl Drop for SparseRecords {
    fn drop(&mut self) {
        let pages: usize = self.pages.iter_mut().map(|s| s.get_mut().unwrap_or_else(|e| e.into_inner()).len()).sum();
        LIVE.fetch_sub((pages * CHUNK) as u64, Relaxed);
        DENSE_EQUIVALENT.fetch_sub(self.len as u64, Relaxed);
    }
}

pub(super) fn line() {
    if enabled() {
        tracing::info!(payload_bytes = LIVE.load(Relaxed), dense_equivalent_bytes = DENSE_EQUIVALENT.load(Relaxed),
            chunks_created = ALLOCATED.swap(0, Relaxed), "V2 sparse descriptor record cache (payload only, excludes map overhead)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_matches_dense_with_partial_and_overlapping_updates() {
        for step in [16, 32] {
            let len = 3 * CHUNK + 19 * step;
            let sparse = SparseRecords::new(len, step);
            let mut dense = vec![0; len];
            let mut seed = 31u64;
            for i in 0..400 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let first = ((seed >> 32) as usize % (len / step + 9)) as u32;
                let at = first as usize * step;
                let n = ((seed >> 40) as usize % 4000) + 1;
                let mut now = vec![0; n];
                if i % 3 != 0 { for b in &mut now { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1); *b = (seed >> 40) as u8; } }
                let mut expected = vec![u32::MAX];
                let mut actual = expected.clone();
                let valid = now.len().min(len.saturating_sub(at));
                if valid > 0 { super::super::changed_records(&mut dense[at..at + valid], &now[..valid], step, first, &mut expected); }
                sparse.changes(first, &now, &mut actual);
                assert_eq!(actual, expected);
            }
            let mut out = Vec::new();
            sparse.changes(0, &dense, &mut out);
            assert!(out.is_empty());
        }
    }

    #[test]
    fn zero_pages_do_not_allocate_and_changed_to_zero_is_reported() {
        let s = SparseRecords::new(CHUNK * 8, 32);
        let mut out = Vec::new();
        s.changes(0, &vec![0; CHUNK * 8], &mut out);
        assert!(out.is_empty());
        assert!(s.pages.iter().all(|p| p.lock().unwrap().is_empty()));
        s.changes(127, &[1; 64], &mut out);
        assert_eq!(out, [127, 128]);
        out.clear();
        s.changes(127, &[0; 64], &mut out);
        assert_eq!(out, [127, 128]);
        assert!(s.pages.iter().all(|p| p.lock().unwrap().is_empty()));
    }
}
