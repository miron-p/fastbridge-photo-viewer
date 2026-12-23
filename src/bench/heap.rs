//! Diagnostic builds only. Track requested Rust bytes, excluding allocator
//! bookkeeping, retained free blocks and direct native or driver allocations.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

#[global_allocator]
static ALLOCATOR: Measured = Measured;
struct Measured;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn added(size: usize) {
    let live = LIVE.fetch_add(size, Relaxed).wrapping_add(size);
    PEAK.fetch_max(live, Relaxed);
}

// SAFETY: pass the original pointers, sizes and layouts straight to System.
// Counter updates never allocate or panic. Failed realloc keeps the old block.
unsafe impl GlobalAlloc for Measured {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            added(layout.size());
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            added(layout.size());
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let p = unsafe { System.realloc(ptr, layout, size) };
        if !p.is_null() {
            if size > layout.size() {
                added(size - layout.size());
            } else {
                LIVE.fetch_sub(layout.size() - size, Relaxed);
            }
        }
        p
    }
}

pub(super) fn report(index: usize) {
    let live = LIVE.load(Relaxed);
    let peak = PEAK.load(Relaxed);
    println!("FRAME_HEAP,{index},{live},{peak}");
}

#[cfg(windows)]
pub(super) mod native {
    use windows::Win32::Graphics::Dxgi::*;
    use windows::core::Interface;
    use windows_sys::Win32::System::Memory::{GetProcessHeap, HEAP_SUMMARY, HeapSummary};

    fn adapters() -> Vec<IDXGIAdapter3> {
        // SAFETY: DXGI returns owned interfaces. Keep them on the sampling
        // thread, and never query a software adapter as a physical device.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().unwrap();
            let mut list = Vec::new();
            for i in 0.. {
                match factory.EnumAdapters1(i) {
                    Ok(adapter) => {
                        if adapter.GetDesc1().unwrap().Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32
                            == 0
                        {
                            list.push(adapter.cast().unwrap());
                        }
                    }
                    Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                    Err(e) => panic!("DXGI adapter enumeration failed: {e}"),
                }
            }
            assert!(
                !list.is_empty(),
                "No hardware adapters for memory diagnostics"
            );
            list
        }
    }

    pub(in crate::bench) struct Probe {
        adapters: Vec<IDXGIAdapter3>,
        regions: Option<super::regions::Trace>,
    }
    impl Probe {
        pub(in crate::bench) fn enabled() -> Option<Self> {
            std::env::var_os("FASTBRIDGE_NATIVE_MEMORY").map(|_| Self {
                adapters: adapters(),
                regions: std::env::var_os("FASTBRIDGE_TRACE_REGIONS").map(|_| Default::default()),
            })
        }
        pub(in crate::bench) fn report(&mut self, index: usize) {
            let [local, shared] = [
                DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
                DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
            ]
            .map(|group| {
                self.adapters
                    .iter()
                    .map(|adapter| {
                        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                        // SAFETY: node zero exists on every adapter. The output lives through the call.
                        unsafe { adapter.QueryVideoMemoryInfo(0, group, &mut info) }.unwrap();
                        info.CurrentUsage
                    })
                    .sum::<u64>()
            });
            let mut summary = HEAP_SUMMARY {
                cb: size_of::<HEAP_SUMMARY>() as u32,
                ..Default::default()
            };
            // SAFETY: the default heap lives for the process lifetime. Do not
            // walk transient heaps owned by other threads or libraries.
            assert_ne!(unsafe { HeapSummary(GetProcessHeap(), 0, &mut summary) }, 0);
            println!(
                "FRAME_NATIVE,{index},{},{},{local},{shared}",
                summary.cbAllocated, summary.cbCommitted
            );
            if let Some(regions) = &mut self.regions
                && (index == 1 || index % 16 == 0)
            {
                regions.report(index);
            }
        }
    }
}

#[cfg(windows)]
mod regions;
