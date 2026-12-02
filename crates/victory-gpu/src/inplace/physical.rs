//! VIctory V2: canonical identity of mapped guest physical memory.
//!
//! The caller owns the mapping lock. A section lifetime is not its OS
//! handle, and a mapping lifetime is not its virtual address. No D3D12
//! allocation, synchronization or copy-elision policy belongs here.
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Binding {
    section: u64,
    generation: u64,
}

// Keep the existing virtual and reverse indexes; store the lifetime in the
// virtual entry itself rather than introducing a second index per page.
pub(super) type View = (usize, usize, u64, Option<Binding>);

#[derive(Clone, Copy)]
pub(super) struct Section {
    id: u64,
    pub(super) bytes: u64,
    pub(super) committed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct PhysicalSpan {
    pub(super) section: u64,
    pub(super) start: u64,
    pub(super) end: u64,
}

/// A fully covered contiguous run. Equal `span` means equal physical bytes;
/// equal `generation` additionally means none of its constituent views
/// have been replaced since this identity was captured. It is not a fence
/// or a pin: callers must still exclude remapping while using addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Run {
    pub(super) handle: usize,
    pub(super) span: PhysicalSpan,
    pub(super) generation: u64,
}

pub(super) struct Registry {
    pub(super) sections: BTreeMap<usize, Section>,
    next: u64,
}

impl Registry {
    pub(super) const fn new() -> Self {
        Self { sections: BTreeMap::new(), next: 1 }
    }

    fn serial(&mut self) -> u64 {
        let id = self.next;
        self.next = id.checked_add(1).expect("physical identity exhausted");
        id
    }

    pub(super) fn register(&mut self, handle: usize, bytes: u64, committed: bool) {
        let id = self.serial();
        self.sections.insert(handle, Section { id, bytes, committed });
    }

    pub(super) fn unregister(&mut self, handle: usize) {
        self.sections.remove(&handle);
    }

    pub(super) fn bind(&mut self, handle: usize, offset: u64, bytes: usize) -> Option<Binding> {
        let section = *self.sections.get(&handle)?;
        if bytes == 0 || offset.checked_add(bytes as u64)? > section.bytes { return None; }
        Some(Binding { section: section.id, generation: self.serial() })
    }

    /// Clip a virtual view to an exact byte range and validate its saved
    /// lifetime against the current section registry. Unknown registrations
    /// (including legacy synthetic test views) never become physical IDs.
    pub(super) fn span(&self, base: usize, view: &View, lo: usize, hi: usize) -> Option<PhysicalSpan> {
        let (bytes, handle, offset, binding) = *view;
        let binding = binding?;
        let section = self.sections.get(&handle)?;
        if binding.section != section.id || lo < base || hi <= lo || hi > base.checked_add(bytes)? {
            return None;
        }
        let start = offset.checked_add((lo - base) as u64)?;
        let end = start.checked_add((hi - lo) as u64)?;
        (end <= section.bytes).then_some(PhysicalSpan { section: section.id, start, end })
    }

    /// All bytes must be mapped, current, and consecutive in one section.
    /// No claim is made about private memory or a partially mapped window.
    pub(super) fn resolve(&self, views: &BTreeMap<usize, View>, at: usize, len: usize) -> Option<Run> {
        let end = at.checked_add(len)?;
        if len == 0 { return None; }
        let (&first, _) = views.range(..=at).next_back()?;
        let mut cursor = at;
        let mut run: Option<Run> = None;
        for (&base, view) in views.range(first..end) {
            if base > cursor { return None; }
            let hi = base.checked_add(view.0)?.min(end);
            if hi <= cursor { continue; }
            // Overlapping view entries are an invalid registry state. Only
            // the first view may begin before the requested address.
            if run.is_some() && base != cursor { return None; }
            let span = self.span(base, view, cursor, hi)?;
            let generation = view.3?.generation;
            match &mut run {
                None => run = Some(Run { handle: view.1, span, generation }),
                Some(old) if old.span.section == span.section && old.span.end == span.start => {
                    old.span.end = span.end;
                    old.generation = old.generation.max(generation);
                }
                Some(_) => return None,
            }
            cursor = hi;
            if cursor == end { return run; }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const P: usize = 65536;
    fn add(r: &mut Registry, v: &mut BTreeMap<usize, View>, at: usize, n: usize, h: usize, off: u64) {
        let b = r.bind(h, off, n);
        v.insert(at, (n, h, off, b));
    }
    #[test]
    fn aliases_have_one_physical_identity_but_distinct_mapping_lifetimes() {
        let mut r = Registry::new();
        let mut v = BTreeMap::new();
        r.register(7, (4 * P) as u64, false);
        add(&mut r, &mut v, P, 2 * P, 7, P as u64);
        add(&mut r, &mut v, 8 * P, 2 * P, 7, P as u64);
        let a = r.resolve(&v, P + 12, P).unwrap();
        let b = r.resolve(&v, 8 * P + 12, P).unwrap();
        assert_eq!(a.span, b.span);
        assert_ne!(a.generation, b.generation);
        add(&mut r, &mut v, P, 2 * P, 7, P as u64);
        let remapped = r.resolve(&v, P + 12, P).unwrap();
        assert_eq!(a.span, remapped.span);
        assert_ne!(a.generation, remapped.generation);
    }
    #[test]
    fn recycled_handles_do_not_resurrect_old_views() {
        let mut r = Registry::new();
        let mut v = BTreeMap::new();
        r.register(7, P as u64, true);
        add(&mut r, &mut v, P, P, 7, 0);
        let old = r.resolve(&v, P, P).unwrap();
        r.unregister(7);
        assert!(r.resolve(&v, P, P).is_none());
        r.register(7, P as u64, true);
        assert!(r.resolve(&v, P, P).is_none());
        add(&mut r, &mut v, P, P, 7, 0);
        assert_ne!(old.span, r.resolve(&v, P, P).unwrap().span);
    }
    #[test]
    fn contiguous_views_and_partial_remaps() {
        let mut r = Registry::new();
        let mut v = BTreeMap::new();
        r.register(1, (4 * P) as u64, true);
        add(&mut r, &mut v, P, P, 1, 0);
        add(&mut r, &mut v, 2 * P, P, 1, P as u64);
        let old = r.resolve(&v, P + 16, P).unwrap();
        assert_eq!(old.span.start, 16);
        assert_eq!(old.span.end, (P + 16) as u64);
        add(&mut r, &mut v, 2 * P, P, 1, P as u64);
        let new = r.resolve(&v, P + 16, P).unwrap();
        assert_eq!(old.span, new.span);
        assert_ne!(old.generation, new.generation);
        add(&mut r, &mut v, 2 * P, P, 1, (3 * P) as u64);
        assert!(r.resolve(&v, P + 16, P).is_none());
        v.remove(&(2 * P));
        assert!(r.resolve(&v, P + 16, P).is_none());
    }
    #[test]
    fn unknown_out_of_bounds_and_overflow_are_not_physical() {
        let mut r = Registry::new();
        let mut v = BTreeMap::new();
        add(&mut r, &mut v, P, P, 1, 0);
        r.register(1, P as u64, true);
        assert!(r.resolve(&v, P, P).is_none());
        add(&mut r, &mut v, P, P, 1, 1);
        assert!(r.resolve(&v, P, P).is_none());
        assert!(r.resolve(&v, usize::MAX, 2).is_none());
        assert!(r.resolve(&v, P, 0).is_none());
        assert!(r.bind(1, u64::MAX, P).is_none());
    }
}
