//! Allocation telemetry for physical D3D12 heaps and implicit committed heaps.
//! Placed resources share their parent heap and never add bytes here.

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{Interface, Result};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

const MIB: u64 = 1 << 20;
static L1_LIVE: AtomicU64 = AtomicU64::new(0);
static L1_DEFERRED: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static DEFERRED_ON_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn take_l1_deferral() -> bool {
    DEFERRED_ON_THREAD.replace(false)
}

pub(crate) fn l1_limit() -> Option<u64> {
    static LIMIT: OnceLock<Option<u64>> = OnceLock::new();
    *LIMIT.get_or_init(|| std::env::var("VICTORY_L1_BUDGET_MIB").ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|&value| value != 0)
        .and_then(|value| value.checked_mul(MIB)))
}

pub(crate) fn l1_tight() -> bool {
    l1_limit().is_some_and(|limit| limit.saturating_sub(L1_LIVE.load(Ordering::Relaxed)) < 128 * MIB)
}

pub(crate) fn l1_deferred() -> windows::core::HRESULT {
    windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAS_STILL_DRAWING
}

fn physical_pool(device: &ID3D12Device, p: &D3D12_HEAP_PROPERTIES) -> D3D12_MEMORY_POOL {
    if p.Type == D3D12_HEAP_TYPE_CUSTOM {
        return p.MemoryPoolPreference;
    }
    // SAFETY: a query for the physical properties of this heap type.
    unsafe { device.GetCustomHeapProperties(p.CreationNodeMask, p.Type) }.MemoryPoolPreference
}

struct Reservation(u64);

impl Reservation {
    fn take(limit: Option<u64>, bytes: u64) -> Result<Option<Self>> {
        let Some(limit) = limit else { return Ok(None) };
        if L1_LIVE.fetch_update(Ordering::AcqRel, Ordering::Acquire, |live|
            live.checked_add(bytes).filter(|&next| next <= limit)
        ).is_err() {
            DEFERRED_ON_THREAD.set(true);
            let deferred = L1_DEFERRED.fetch_add(1, Ordering::Relaxed) + 1;
            if deferred.is_power_of_two() {
                tracing::info!(deferred, bytes, live = L1_LIVE.load(Ordering::Relaxed), limit, "L1 allocation deferred");
            }
            return Err(windows::core::Error::from_hresult(l1_deferred()));
        }
        Ok(Some(Self(bytes)))
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        L1_LIVE.fetch_sub(self.0, Ordering::AcqRel);
    }
}

pub(crate) trait CountedAllocations {
    unsafe fn create_counted_heap<T: Interface>(
        &self,
        desc: *const D3D12_HEAP_DESC,
        out: *mut Option<T>,
    ) -> Result<()>;

    unsafe fn create_counted_resource<T: Interface>(
        &self,
        heap: *const D3D12_HEAP_PROPERTIES,
        flags: D3D12_HEAP_FLAGS,
        desc: *const D3D12_RESOURCE_DESC,
        state: D3D12_RESOURCE_STATES,
        clear: Option<*const D3D12_CLEAR_VALUE>,
        out: *mut Option<T>,
    ) -> Result<()>;
}

impl CountedAllocations for ID3D12Device {
    unsafe fn create_counted_heap<T: Interface>(
        &self,
        desc: *const D3D12_HEAP_DESC,
        out: *mut Option<T>,
    ) -> Result<()> {
        // SAFETY: the input descriptor is valid by the caller's contract.
        let accounting = unsafe { desc.as_ref() }.filter(|_| !out.is_null())
            .filter(|_| l1_limit().is_some() || telemetry::enabled());
        let limit = accounting
            .filter(|d| physical_pool(self, &d.Properties) == D3D12_MEMORY_POOL_L1)
            .and(l1_limit());
        let reservation = Reservation::take(limit, accounting.map_or(0, |d| d.SizeInBytes))?;
        // SAFETY: identical arguments and contract to CreateHeap.
        unsafe { self.CreateHeap(desc, out) }?;
        // SAFETY: a successful call with an output initializes it.
        if let Some((desc, object)) = accounting.zip(unsafe { out.as_ref().and_then(Option::as_ref) }) {
            let texture = desc.Flags.0 & D3D12_HEAP_FLAG_DENY_BUFFERS.0 != 0;
            if let Err(error) = telemetry::count(self, &desc.Properties, desc.SizeInBytes, 0, texture, object, reservation) {
                // SAFETY: the caller owns this initialized output slot.
                unsafe { *out = None };
                return Err(error);
            }
        }
        Ok(())
    }

    unsafe fn create_counted_resource<T: Interface>(
        &self,
        heap: *const D3D12_HEAP_PROPERTIES,
        flags: D3D12_HEAP_FLAGS,
        desc: *const D3D12_RESOURCE_DESC,
        state: D3D12_RESOURCE_STATES,
        clear: Option<*const D3D12_CLEAR_VALUE>,
        out: *mut Option<T>,
    ) -> Result<()> {
        // SAFETY: the input descriptors are valid by the caller's contract.
        let accounting = unsafe { heap.as_ref().zip(desc.as_ref()) }
            .filter(|_| !out.is_null())
            .filter(|_| l1_limit().is_some() || telemetry::enabled());
        let limit = accounting
            .filter(|(heap, _)| physical_pool(self, heap) == D3D12_MEMORY_POOL_L1)
            .and(l1_limit());
        let allocation_size = |heap: &D3D12_HEAP_PROPERTIES, desc: &D3D12_RESOURCE_DESC| {
            // SAFETY: a query of the allocation size for the passed description.
            unsafe { self.GetResourceAllocationInfo(heap.VisibleNodeMask, &[*desc]) }.SizeInBytes
        };
        let reserved_size = accounting.filter(|_| limit.is_some())
            .map(|(heap, desc)| allocation_size(heap, desc));
        let reservation = Reservation::take(limit, reserved_size.unwrap_or(0))?;
        // SAFETY: identical arguments and contract to CreateCommittedResource.
        unsafe { self.CreateCommittedResource(heap, flags, desc, state, clear, out) }?;
        // SAFETY: a successful call with an output initializes it.
        if let Some(((heap, desc), object)) = accounting.zip(unsafe { out.as_ref().and_then(Option::as_ref) }) {
            let bytes = reserved_size.unwrap_or_else(|| allocation_size(heap, desc));
            if let Err(error) = telemetry::count(self, heap, bytes, 1, desc.Dimension != D3D12_RESOURCE_DIMENSION_BUFFER, object, reservation) {
                // SAFETY: the caller owns this initialized output slot.
                unsafe { *out = None };
                return Err(error);
            }
        }
        Ok(())
    }
}

/// For the memory line (`VICTORY_D3D12_HEAP_LIVE=1` or `_STATS`): what is
/// alive of what the counted paths made, by heap type and pool. Empty when
/// not counted.
#[cfg(feature = "diagnostics")]
pub(crate) fn live_line() -> Option<String> {
    telemetry::enabled().then(telemetry::live_line)
}

/// Marks shared buffers created for loose title-memory windows.
pub(crate) fn shadow_window<T>(make: impl FnOnce() -> T) -> T {
    #[cfg(feature = "diagnostics")]
    return telemetry::with_shadow_window(make);
    #[cfg(not(feature = "diagnostics"))]
    make()
}

mod telemetry {
    use super::*;
    use std::ffi::c_void;
    #[cfg(feature = "diagnostics")]
    use std::io::{BufWriter, Write};
    use std::sync::atomic::AtomicU32;
    #[cfg(feature = "diagnostics")]
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use windows::core::{GUID, HRESULT, IUnknown};

    #[cfg(feature = "diagnostics")]
    const TYPES: [&str; 6] = [
        "OTHER",
        "DEFAULT",
        "UPLOAD",
        "READBACK",
        "CUSTOM",
        "GPU_UPLOAD",
    ];
    #[cfg(feature = "diagnostics")]
    const POOLS: [&str; 3] = ["UNKNOWN", "L0", "L1"];
    #[cfg(feature = "diagnostics")]
    const APIS: [&str; 2] = ["CreateHeap", "CreateCommittedResource"];

    #[derive(Default)]
    struct Counts {
        created: AtomicU64,
        bytes_created: AtomicU64,
        live: AtomicU64,
        bytes_live: AtomicU64,
        missing: AtomicU64,
    }

    #[cfg(feature = "diagnostics")]
    impl Counts {
        const fn zero() -> Self {
            Self {
                created: AtomicU64::new(0),
                bytes_created: AtomicU64::new(0),
                live: AtomicU64::new(0),
                bytes_live: AtomicU64::new(0),
                missing: AtomicU64::new(0),
            }
        }
    }

    #[cfg(feature = "diagnostics")]
    static ROWS: [[[[[Counts; 2]; 2]; 3]; 6]; 2] =
        [const { [const { [const { [const { [const { Counts::zero() }; 2] }; 2] }; 3] }; 6] }; 2];

    thread_local! {
        static SHADOW_WINDOW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    #[cfg(feature = "diagnostics")]
    pub(super) fn with_shadow_window<T>(make: impl FnOnce() -> T) -> T {
        struct Restore(bool);
        impl Drop for Restore {
            fn drop(&mut self) {
                SHADOW_WINDOW.set(self.0);
            }
        }
        let _restore = Restore(SHADOW_WINDOW.replace(true));
        make()
    }

    #[cfg(not(feature = "diagnostics"))]
    pub(super) fn enabled() -> bool { false }

    #[cfg(feature = "diagnostics")]
    pub(super) fn enabled() -> bool {
        static RUNNING: OnceLock<bool> = OnceLock::new();
        *RUNNING.get_or_init(|| {
            let Some(path) = std::env::var_os("VICTORY_D3D12_HEAP_STATS") else {
                // `VICTORY_D3D12_HEAP_LIVE=1`: counted for the memory line
                // ([`super::live_line`]) without the CSV.
                return std::env::var_os("VICTORY_D3D12_HEAP_LIVE").is_some_and(|v| v == "1");
            };
            let Ok(file) = std::fs::File::create(path) else {
                tracing::warn!("could not open D3D12 heap statistics CSV");
                return false;
            };
            std::thread::Builder::new()
                .name("victory-heap-stats".into())
                .spawn(move || {
                    if let Err(error) = sample(BufWriter::new(file)) {
                        tracing::warn!(%error, "could not write D3D12 heap statistics CSV");
                    }
                })
                .is_ok()
        })
    }

    #[cfg(feature = "diagnostics")]
    fn sample(mut file: BufWriter<std::fs::File>) -> std::io::Result<()> {
        writeln!(
            file,
            "UnixMilliseconds,ProcessPrivateBytes,DxgiLocalBytes,DxgiNonlocalBytes,Api,Type,Pool,TextureOnly,Source,Calls,CreatedBytes,LiveCount,LiveBytes,UntrackedCalls"
        )?;
        loop {
            let timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            let (_, private) = crate::copystat::process_memory();
            let [_, local, _, nonlocal] = crate::host::made_host()
                .and_then(|host| host.video_memory())
                .unwrap_or_default();
            for (api, by_type) in ROWS.iter().enumerate() {
                for (kind, by_pool) in by_type.iter().enumerate() {
                    for (pool, by_resource) in by_pool.iter().enumerate() {
                        for (texture, by_source) in by_resource.iter().enumerate() {
                            for (source, row) in by_source.iter().enumerate() {
                                let calls = row.created.load(Ordering::Relaxed);
                                let missing = row.missing.load(Ordering::Relaxed);
                                if calls == 0 && missing == 0 {
                                    continue;
                                }
                                writeln!(
                                    file,
                                    "{timestamp},{private},{local},{nonlocal},{},{},{},{},{},{calls},{},{},{},{missing}",
                                    APIS[api],
                                    TYPES[kind],
                                    POOLS[pool],
                                    texture != 0,
                                    if source == 1 {
                                        "shadow_window"
                                    } else {
                                        "other"
                                    },
                                    row.bytes_created.load(Ordering::Relaxed),
                                    row.live.load(Ordering::Relaxed),
                                    row.bytes_live.load(Ordering::Relaxed)
                                )?;
                            }
                        }
                    }
                }
            }
            file.flush()?;
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// Live resources and heaps made through the counted paths, by heap
    /// type and memory pool, in MB, for the memory line.
    #[cfg(feature = "diagnostics")]
    pub(super) fn live_line() -> String {
        let mut parts = Vec::new();
        for (kind, heap_type) in TYPES.iter().enumerate() {
            for (pool, pool_name) in POOLS.iter().enumerate() {
                let (mut n, mut bytes) = (0u64, 0u64);
                for api in 0..2 {
                    for by_source in &ROWS[api][kind][pool] {
                        for row in by_source {
                            n += row.live.load(Ordering::Relaxed);
                            bytes += row.bytes_live.load(Ordering::Relaxed);
                        }
                    }
                }
                if n != 0 {
                    parts.push(format!("{heap_type} {pool_name}: {n} alive {} MB", bytes >> 20));
                }
            }
        }
        parts.join("; ")
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn count<T: Interface>(
        device: &ID3D12Device,
        properties: &D3D12_HEAP_PROPERTIES,
        bytes: u64,
        api: usize,
        texture: bool,
        object: &T,
        reservation: Option<Reservation>,
    ) -> Result<()> {
        #[cfg(feature = "diagnostics")]
        let row = enabled().then(|| {
            let kind = usize::try_from(properties.Type.0).ok()
                .filter(|&index| index < TYPES.len()).unwrap_or(0);
            let pool = match physical_pool(device, properties) {
                D3D12_MEMORY_POOL_L0 => 1,
                D3D12_MEMORY_POOL_L1 => 2,
                _ => 0,
            };
            &ROWS[api][kind][pool][usize::from(texture)][usize::from(SHADOW_WINDOW.get())]
        });
        #[cfg(not(feature = "diagnostics"))]
        let row: Option<&'static Counts> = { let _ = (device, properties, api, texture); None };
        if let Some(row) = row {
            row.created.fetch_add(1, Ordering::Relaxed);
            if bytes == u64::MAX {
                row.missing.fetch_add(1, Ordering::Relaxed);
                return Ok(());
            }
            row.bytes_created.fetch_add(bytes, Ordering::Relaxed);
        }
        if row.is_none() && reservation.is_none() {
            return Ok(());
        }
        let enforced = reservation.is_some();
        let object = match object.cast::<ID3D12Object>() {
            Ok(object) => object,
            Err(error) if enforced => return Err(error),
            Err(_) => {
                if let Some(row) = row { row.missing.fetch_add(1, Ordering::Relaxed); }
                return Ok(());
            }
        };
        if let Some(row) = row {
            row.live.fetch_add(1, Ordering::Relaxed);
            row.bytes_live.fetch_add(bytes, Ordering::Relaxed);
        }
        const KEY: GUID = GUID::from_u128(0x9fac38b3_7cec_4ca4_a108_823aced19208);
        let notice = Box::into_raw(Box::new(Notice {
            methods: &METHODS.0,
            references: AtomicU32::new(1),
            row,
            bytes,
            _reservation: reservation,
        }));
        // SAFETY: notice is an IUnknown with one reference; the resource
        // takes its own reference, released only on destruction.
        let notice = unsafe { IUnknown::from_raw(notice.cast()) };
        if let Err(error) = unsafe { object.SetPrivateDataInterface(&KEY, &notice) } {
            if let Some(row) = row { row.missing.fetch_add(1, Ordering::Relaxed); }
            if enforced { return Err(error); }
        }
        Ok(())
    }

    #[repr(C)]
    struct Notice {
        methods: &'static [*const (); 3],
        references: AtomicU32,
        row: Option<&'static Counts>,
        bytes: u64,
        _reservation: Option<Reservation>,
    }

    struct Methods([*const (); 3]);
    // SAFETY: the entries are immutable addresses of functions.
    unsafe impl Sync for Methods {}
    static METHODS: Methods = Methods([
        query as *const (),
        add_ref as *const (),
        release as *const (),
    ]);

    unsafe extern "system" fn query(
        this: *mut c_void,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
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
        unsafe {
            (*this.cast::<Notice>())
                .references
                .fetch_add(1, Ordering::Relaxed)
                + 1
        }
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        // SAFETY: the caller owns a COM reference to the notice.
        let left = unsafe {
            (*this.cast::<Notice>())
                .references
                .fetch_sub(1, Ordering::AcqRel)
                - 1
        };
        if left == 0 {
            // SAFETY: this was its last reference.
            let notice = unsafe { Box::from_raw(this.cast::<Notice>()) };
            if let Some(row) = notice.row {
                row.live.fetch_sub(1, Ordering::Relaxed);
                row.bytes_live.fetch_sub(notice.bytes, Ordering::Relaxed);
            }
        }
        left
    }
}
