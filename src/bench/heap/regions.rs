//! Sparse snapshots of this process only. No addresses or contents leave the probe.
use std::collections::BTreeMap;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, VirtualQuery,
};

#[derive(Default)]
pub(super) struct Trace {
    previous: BTreeMap<usize, (usize, usize)>,
}

impl Trace {
    pub(super) fn report(&mut self, index: usize) {
        let mut current = BTreeMap::<usize, (usize, usize)>::new();
        let mut cursor = 0usize;
        loop {
            let mut info = MEMORY_BASIC_INFORMATION::default();
            // SAFETY: VirtualQuery reads only the region descriptors for the
            // calling process. No pointer from the snapshot is dereferenced.
            let n = unsafe {
                VirtualQuery(
                    cursor as *const _,
                    &mut info,
                    size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            };
            if n == 0 {
                break;
            }
            if info.State == MEM_COMMIT && info.Type == MEM_PRIVATE {
                let base = info.AllocationBase as usize;
                current.entry(base).or_default().0 += info.RegionSize;
            }
            let Some(next) = (info.BaseAddress as usize).checked_add(info.RegionSize) else {
                break;
            };
            assert!(next > cursor);
            cursor = next;
        }
        assert!(!current.is_empty());
        let mut histogram = BTreeMap::<usize, (usize, usize)>::new();
        let mut total = 0;
        for (base, (bytes, since)) in &mut current {
            *since = self
                .previous
                .get(base)
                .filter(|(old, _)| old == bytes)
                .map_or(index, |(_, start)| *start);
            total += *bytes;
            if *bytes >= 1 << 20 {
                let (count, oldest) = histogram.entry(*bytes).or_default();
                *count += 1;
                *oldest = (*oldest).max(index - *since);
            }
        }
        self.previous = current;
        let mut line = format!("FRAME_REGIONS,{index},{total}");
        for (bytes, (count, age)) in histogram {
            use std::fmt::Write;
            write!(&mut line, ",{bytes}:{count}:{age}").unwrap();
        }
        println!("{line}");
    }
}
