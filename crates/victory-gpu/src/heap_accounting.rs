//! Allocation telemetry for physical D3D12 heaps and implicit committed heaps.
//! Placed resources share their parent heap and never add bytes here.

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{Interface, Result};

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
        // SAFETY: identical arguments and contract to CreateHeap.
        unsafe { self.CreateHeap(desc, out) }?;
        #[cfg(feature = "diagnostics")]
        if enabled()
            // SAFETY: a successful call with an output initializes it.
            && let Some((desc, object)) = unsafe { desc.as_ref().zip(out.as_ref().and_then(Option::as_ref)) }
        {
            let texture = desc.Flags.0 & D3D12_HEAP_FLAG_DENY_BUFFERS.0 != 0;
            count(self, &desc.Properties, desc.SizeInBytes, 0, texture, object);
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
        // SAFETY: identical arguments and contract to CreateCommittedResource.
        unsafe { self.CreateCommittedResource(heap, flags, desc, state, clear, out) }?;
        #[cfg(feature = "diagnostics")]
        if enabled()
            // SAFETY: a successful call with an output initializes it.
            && let Some(((heap, desc), object)) = unsafe {
                heap.as_ref().zip(desc.as_ref()).zip(out.as_ref().and_then(Option::as_ref))
            }
        {
            // SAFETY: the descriptor was just accepted on this device.
            let info = unsafe { self.GetResourceAllocationInfo(heap.VisibleNodeMask, &[*desc]) };
            count(
                self,
                heap,
                info.SizeInBytes,
                1,
                desc.Dimension != D3D12_RESOURCE_DIMENSION_BUFFER,
                object,
            );
        }
        Ok(())
    }
}

/// Marks shared buffers created for loose title-memory windows.
pub(crate) fn shadow_window<T>(make: impl FnOnce() -> T) -> T {
    #[cfg(feature = "diagnostics")]
    return telemetry::with_shadow_window(make);
    #[cfg(not(feature = "diagnostics"))]
    make()
}

#[cfg(feature = "diagnostics")]
use telemetry::{count, enabled};

#[cfg(feature = "diagnostics")]
mod telemetry {
    use super::*;
    use std::ffi::c_void;
    use std::io::{BufWriter, Write};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use windows::core::{GUID, HRESULT, IUnknown};

    const TYPES: [&str; 6] = [
        "OTHER",
        "DEFAULT",
        "UPLOAD",
        "READBACK",
        "CUSTOM",
        "GPU_UPLOAD",
    ];
    const POOLS: [&str; 3] = ["UNKNOWN", "L0", "L1"];
    const APIS: [&str; 2] = ["CreateHeap", "CreateCommittedResource"];

    #[derive(Default)]
    struct Counts {
        created: AtomicU64,
        bytes_created: AtomicU64,
        live: AtomicU64,
        bytes_live: AtomicU64,
        missing: AtomicU64,
    }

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

    static ROWS: [[[[[Counts; 2]; 2]; 3]; 6]; 2] =
        [const { [const { [const { [const { [const { Counts::zero() }; 2] }; 2] }; 3] }; 6] }; 2];

    thread_local! {
        static SHADOW_WINDOW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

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

    pub(super) fn enabled() -> bool {
        static RUNNING: OnceLock<bool> = OnceLock::new();
        *RUNNING.get_or_init(|| {
            let Some(path) = std::env::var_os("VICTORY_D3D12_HEAP_STATS") else {
                return false;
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

    pub(super) fn count<T: Interface>(
        device: &ID3D12Device,
        properties: &D3D12_HEAP_PROPERTIES,
        bytes: u64,
        api: usize,
        texture: bool,
        object: &T,
    ) {
        let kind = usize::try_from(properties.Type.0)
            .ok()
            .filter(|&index| index < TYPES.len())
            .unwrap_or(0);
        let pool = if properties.Type == D3D12_HEAP_TYPE_CUSTOM {
            properties.MemoryPoolPreference
        } else {
            // SAFETY: query the device's effective pool for the accepted heap type.
            unsafe { device.GetCustomHeapProperties(properties.CreationNodeMask, properties.Type) }
                .MemoryPoolPreference
        };
        let pool = match pool {
            D3D12_MEMORY_POOL_L0 => 1,
            D3D12_MEMORY_POOL_L1 => 2,
            _ => 0,
        };
        let row = &ROWS[api][kind][pool][usize::from(texture)][usize::from(SHADOW_WINDOW.get())];
        row.created.fetch_add(1, Ordering::Relaxed);
        if bytes == u64::MAX {
            row.missing.fetch_add(1, Ordering::Relaxed);
            return;
        }
        row.bytes_created.fetch_add(bytes, Ordering::Relaxed);
        let Ok(object) = object.cast::<ID3D12Object>() else {
            row.missing.fetch_add(1, Ordering::Relaxed);
            return;
        };
        row.live.fetch_add(1, Ordering::Relaxed);
        row.bytes_live.fetch_add(bytes, Ordering::Relaxed);
        const KEY: GUID = GUID::from_u128(0x9fac38b3_7cec_4ca4_a108_823aced19208);
        let notice = Box::into_raw(Box::new(Notice {
            methods: &METHODS.0,
            references: AtomicU32::new(1),
            row,
            bytes,
        }));
        // SAFETY: notice is an IUnknown with one reference; the resource
        // takes its own reference, released only on destruction.
        let notice = unsafe { IUnknown::from_raw(notice.cast()) };
        if unsafe { object.SetPrivateDataInterface(&KEY, &notice) }.is_err() {
            row.missing.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[repr(C)]
    struct Notice {
        methods: &'static [*const (); 3],
        references: AtomicU32,
        row: &'static Counts,
        bytes: u64,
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
            notice.row.live.fetch_sub(1, Ordering::Relaxed);
            notice
                .row
                .bytes_live
                .fetch_sub(notice.bytes, Ordering::Relaxed);
        }
        left
    }
}
