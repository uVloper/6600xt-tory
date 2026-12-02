//! Optional resource-only retirement index. The caller supplies the same
//! conservative submission horizon as the legacy retirement path. This is
//! not a last-use tracker for unsubmitted command lists.
use std::collections::{BTreeMap, HashMap};

pub(super) enum Insert<T> {
    Kept,
    Duplicate(T),
    Unindexed(T),
}

pub(super) struct ResourceQueue<T> {
    by_deadline: BTreeMap<(u64, usize), T>,
    deadlines: HashMap<usize, u64>,
}

impl<T> Default for ResourceQueue<T> {
    fn default() -> Self {
        Self { by_deadline: BTreeMap::new(), deadlines: HashMap::new() }
    }
}

impl<T> ResourceQueue<T> {
    /// `identity` must remain unique while any queued reference is alive.
    /// Keep one owning reference, extending its horizon to the maximum of
    /// all retire requests. Return redundant references to the caller so
    /// driver destruction never runs while the retirement lock is held.
    pub(super) fn insert(&mut self, identity: usize, at: u64, object: T) -> Insert<T> {
        if let Some(old) = self.deadlines.get_mut(&identity) {
            if at > *old {
                let held = self.by_deadline.remove(&(*old, identity))
                    .expect("retirement index must own its resource");
                let previous = self.by_deadline.insert((at, identity), held);
                debug_assert!(previous.is_none());
                *old = at;
            }
            return Insert::Duplicate(object);
        }
        if self.deadlines.try_reserve(1).is_err() {
            return Insert::Unindexed(object);
        }
        let previous = self.by_deadline.insert((at, identity), object);
        debug_assert!(previous.is_none());
        let _ = self.deadlines.insert(identity, at);
        Insert::Kept
    }

    #[cfg(any(feature = "diagnostics", test))]
    pub(super) fn len(&self) -> usize { self.deadlines.len() }

    pub(super) fn has_ready(&self, through: u64) -> bool {
        self.by_deadline.first_key_value().is_some_and(|((at, _), _)| *at <= through)
    }

    /// Move only completed resources, in deadline order, without allocating
    /// more than the caller's reserved batch capacity. Generic retired
    /// objects are deliberately kept in the legacy FIFO.
    pub(super) fn take_ready(&mut self, through: u64, out: &mut Vec<T>) {
        while out.len() < out.capacity() {
            if !self.has_ready(through) {
                break;
            }
            let ((at, identity), object) = self.by_deadline.pop_first().expect("ready entry");
            let old = self.deadlines.remove(&identity);
            debug_assert_eq!(old, Some(at));
            out.push(object);
        }
    }
}

/// No deadline, including zero, is eligible before the configured lag has
/// elapsed. A device-removal sentinel is never a valid completion watermark.
pub(super) fn completed_through(finished: u64, lag: u64) -> Option<u64> {
    if finished == u64::MAX { None } else { finished.checked_sub(lag) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_resource_extends_deadline_and_never_shortens_it() {
        let mut q = ResourceQueue::default();
        assert!(matches!(q.insert(1, 5, "first"), Insert::Kept));
        assert!(matches!(q.insert(1, 9, "second"), Insert::Duplicate("second")));
        assert!(matches!(q.insert(1, 3, "third"), Insert::Duplicate("third")));
        let mut out = Vec::with_capacity(8);
        q.take_ready(8, &mut out);
        assert!(out.is_empty());
        assert_eq!(q.len(), 1);
        q.take_ready(9, &mut out);
        assert_eq!(out, vec!["first"]);
        assert_eq!(q.len(), 0);
    }

    #[test]
    fn out_of_order_deadlines_and_recycled_identity() {
        let mut q = ResourceQueue::default();
        assert!(matches!(q.insert(10, 100, 10), Insert::Kept));
        assert!(matches!(q.insert(20, 2, 20), Insert::Kept));
        let mut out = Vec::with_capacity(8);
        q.take_ready(2, &mut out);
        assert_eq!(out, vec![20]);
        assert!(matches!(q.insert(20, 110, 21), Insert::Kept));
        out.clear();
        q.take_ready(100, &mut out);
        assert_eq!(out, vec![10]);
        out.clear();
        q.take_ready(110, &mut out);
        assert_eq!(out, vec![21]);
    }

    #[test]
    fn drains_are_bounded_and_keep_future_resources() {
        let mut q = ResourceQueue::default();
        for id in 1..=5 {
            assert!(matches!(q.insert(id, id as u64, id), Insert::Kept));
        }
        let mut out = Vec::with_capacity(2);
        // Vec may have a larger capacity; the implementation uses that limit.
        let cap = out.capacity();
        q.take_ready(4, &mut out);
        assert_eq!(out.len(), cap.min(4));
        assert_eq!(q.len(), 5 - out.len());
        out.clear();
        while q.len() > 1 {
            q.take_ready(4, &mut out);
            assert!(!out.is_empty());
            out.clear();
        }
        q.take_ready(4, &mut out);
        assert!(out.is_empty());
        q.take_ready(5, &mut out);
        assert_eq!(out, vec![5]);
    }

    #[test]
    fn lag_and_removal_are_not_completion() {
        assert_eq!(completed_through(3, 4), None);
        assert_eq!(completed_through(4, 4), Some(0));
        assert_eq!(completed_through(9, 4), Some(5));
        assert_eq!(completed_through(u64::MAX, 0), None);
    }
}
