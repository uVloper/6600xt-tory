//! Diagnostics: where the CPU mappings of D3D12 buffers we made lie, so that
//! the memory map can tell its blocks of ours from the driver's
//! (`copystat::log_memory_map`). Each entry goes when its buffer is
//! destroyed: a small COM object set as the buffer's private data is
//! released with it.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Graphics::Direct3D12::{ID3D12Object, ID3D12Resource};
use windows::core::{GUID, HRESULT, IUnknown, Interface};

/// What a mapping is: an upload buffer, a shared buffer (CUSTOM, the PC's
/// memory), a buffer in the card's memory the CPU maps.
pub(crate) const KINDS: [&str; 3] = ["upload", "shared", "card-mapped"];

/// Mappings by their first byte: (bytes, kind).
static MAPS: Mutex<BTreeMap<usize, (usize, u8)>> = Mutex::new(BTreeMap::new());

/// `resource`, of `kind` ([`KINDS`]), is mapped at `data` for `size` bytes.
pub(crate) fn mapped(resource: &ID3D12Resource, data: *mut u8, size: u64, kind: u8) {
    if data.is_null() {
        return;
    }
    let Ok(object) = resource.cast::<ID3D12Object>() else { return };
    let at = data as usize;
    MAPS.lock().unwrap_or_else(|e| e.into_inner()).insert(at, (size as usize, kind));
    const KEY: GUID = GUID::from_u128(0x6b1f4c2e_53a8_4d6e_9f27_c4a1e0b83d52);
    let notice = Box::into_raw(Box::new(Notice { methods: &METHODS.0, references: AtomicU32::new(1), at }));
    // SAFETY: a COM object of ours with one reference, which this drops; the
    // resource takes its own and releases it when it is destroyed.
    unsafe {
        let notice = IUnknown::from_raw(notice.cast());
        if object.SetPrivateDataInterface(&KEY, &notice).is_err() {
            // Not told when it goes: not kept either.
            MAPS.lock().unwrap_or_else(|e| e.into_inner()).remove(&at);
        }
    }
}

/// A point-in-time copy of the registered CPU mappings, sorted by address.
/// The map lock is not held during the VirtualQuery walk or attribution.
pub(crate) fn ranges() -> Vec<(usize, usize, u8)> {
    let maps = MAPS.lock().unwrap_or_else(|e| e.into_inner());
    maps.iter()
        .map(|(&at, &(size, kind))| (at, at.saturating_add(size.max(1)), kind))
        .collect()
}

/// Count the intersection of a committed region with registered payloads.
/// `first` advances as regions are visited in increasing address order.
/// Overlapping registrations are counted at most once.
pub(crate) fn overlap(
    mappings: &[(usize, usize, u8)],
    first: &mut usize,
    start: usize,
    end: usize,
) -> [u64; 3] {
    while *first < mappings.len() && mappings[*first].1 <= start {
        *first += 1;
    }
    let mut bytes = [0u64; 3];
    let mut cursor = start;
    for &(lo, hi, kind) in &mappings[*first..] {
        if lo >= end || cursor >= end {
            break;
        }
        let from = cursor.max(lo);
        let to = end.min(hi);
        if from < to {
            bytes[usize::from(kind).min(2)] += (to - from) as u64;
            cursor = to;
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::overlap;

    #[test]
    fn partial_region_and_multiple_mappings() {
        let maps = [(20, 40, 0), (60, 80, 1), (80, 110, 2)];
        let mut first = 0;
        assert_eq!(overlap(&maps, &mut first, 10, 100), [20, 20, 20]);
        assert_eq!(overlap(&maps, &mut first, 100, 120), [0, 0, 10]);
    }

    #[test]
    fn overlapping_mappings_are_not_double_counted() {
        let maps = [(20, 50, 0), (30, 70, 1)];
        let mut first = 0;
        assert_eq!(overlap(&maps, &mut first, 10, 80), [30, 20, 0]);
    }
}

#[repr(C)]
struct Notice {
    methods: &'static [*const (); 3],
    references: AtomicU32,
    at: usize,
}

struct Methods([*const (); 3]);
// SAFETY: the entries are immutable addresses of functions.
unsafe impl Sync for Methods {}
static METHODS: Methods = Methods([query as *const (), add_ref as *const (), release as *const ()]);

unsafe extern "system" fn query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() {
        return HRESULT(0x8000_4003u32 as i32);
    }
    // SAFETY: COM output and IID arguments.
    unsafe {
        *out = std::ptr::null_mut();
        if iid.as_ref().is_some_and(|iid| *iid == IUnknown::IID) {
            add_ref(this);
            *out = this;
            return HRESULT(0);
        }
    }
    HRESULT(0x8000_4002u32 as i32)
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    // SAFETY: the caller owns a COM reference to the notice.
    unsafe { (*this.cast::<Notice>()).references.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    // SAFETY: the caller owns a COM reference to the notice.
    let left = unsafe { (*this.cast::<Notice>()).references.fetch_sub(1, Ordering::AcqRel) - 1 };
    if left == 0 {
        // SAFETY: this was its last reference.
        let notice = unsafe { Box::from_raw(this.cast::<Notice>()) };
        MAPS.lock().unwrap_or_else(|e| e.into_inner()).remove(&notice.at);
    }
    left
}
