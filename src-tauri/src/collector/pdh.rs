//! Small wrapper over the Windows Performance Data Helper (PDH), shared by the telemetry
//! collectors that read performance counters (disk, memory, CPU clock, GPU memory, power).
//!
//! One `PdhQuery` owns many counters and is refreshed with a single `collect()` call, so a
//! collector never needs more than one query. A counter that does not exist on this PC is
//! skipped when it is added, and the collector reports that metric as unavailable.

#[link(name = "pdh")]
extern "system" {
    fn PdhOpenQueryW(szDataSource: *const u16, dwUserData: usize, phQuery: *mut isize) -> u32;
    fn PdhAddEnglishCounterW(
        hQuery: isize,
        szFullCounterPath: *const u16,
        dwUserData: usize,
        phCounter: *mut isize,
    ) -> u32;
    fn PdhCollectQueryData(hQuery: isize) -> u32;
    fn PdhGetFormattedCounterValue(
        hCounter: isize,
        dwFormat: u32,
        lpdwType: *mut u32,
        pValue: *mut PdhFmtCounterValue,
    ) -> u32;
    fn PdhGetFormattedCounterArrayW(
        hCounter: isize,
        dwFormat: u32,
        lpdwBufferSize: *mut u32,
        lpdwItemCount: *mut u32,
        ItemBuffer: *mut PdhFmtCounterValueItemW,
    ) -> u32;
    fn PdhCloseQuery(hQuery: isize) -> u32;
}

const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
const PDH_MORE_DATA: u32 = 0x8000_07D2;
const PDH_CSTATUS_VALID_DATA: u32 = 0;
const PDH_CSTATUS_NEW_DATA: u32 = 1;

#[repr(C)]
struct PdhFmtCounterValue {
    c_status: u32,
    double_value: f64,
}

#[repr(C)]
struct PdhFmtCounterValueItemW {
    sz_name: *const u16,
    fmt_value: PdhFmtCounterValue,
}

pub struct PdhQuery {
    query: isize,
    counters: Vec<isize>,
}

// PDH handles are plain integers and are only used from one thread at a time through `&mut`/`&`.
unsafe impl Send for PdhQuery {}
unsafe impl Sync for PdhQuery {}

impl PdhQuery {
    pub fn open() -> Option<Self> {
        let mut query: isize = 0;
        let status = unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) };
        if status != 0 || query == 0 {
            return None;
        }
        Some(Self { query, counters: Vec::new() })
    }

    /// Adds a counter by its English path. Returns its handle index, or `None` when this PC does
    /// not have the counter.
    pub fn add(&mut self, path: &str) -> Option<usize> {
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut counter: isize = 0;
        let status = unsafe { PdhAddEnglishCounterW(self.query, wide.as_ptr(), 0, &mut counter) };
        if status != 0 || counter == 0 {
            return None;
        }
        self.counters.push(counter);
        Some(self.counters.len() - 1)
    }

    /// Refreshes every counter. Rate counters need two collections before they have a value.
    pub fn collect(&self) -> bool {
        unsafe { PdhCollectQueryData(self.query) == 0 }
    }

    /// Value of a single-instance counter, or `None` when it has no valid reading yet.
    pub fn value(&self, index: usize) -> Option<f64> {
        let counter = *self.counters.get(index)?;
        let mut raw = PdhFmtCounterValue { c_status: 0, double_value: 0.0 };
        let status = unsafe {
            PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, std::ptr::null_mut(), &mut raw)
        };
        if status != 0 || !is_valid(raw.c_status) || !raw.double_value.is_finite() {
            return None;
        }
        Some(raw.double_value)
    }

    /// Every instance of a wildcard counter as `(instance name, value)`. Instances without a
    /// valid reading are left out.
    pub fn array(&self, index: usize) -> Vec<(String, f64)> {
        let Some(&counter) = self.counters.get(index) else {
            return Vec::new();
        };
        let mut buf_size: u32 = 0;
        let mut item_count: u32 = 0;
        let status = unsafe {
            PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut item_count,
                std::ptr::null_mut(),
            )
        };
        if status != PDH_MORE_DATA || buf_size == 0 || item_count == 0 {
            return Vec::new();
        }
        // u64 backing store keeps the buffer 8-byte aligned for the item structs.
        let mut buffer = vec![0u64; (buf_size as usize).div_ceil(8)];
        let items_ptr = buffer.as_mut_ptr() as *mut PdhFmtCounterValueItemW;
        let status = unsafe {
            PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut item_count,
                items_ptr,
            )
        };
        if status != 0 {
            return Vec::new();
        }
        let items = unsafe { std::slice::from_raw_parts(items_ptr, item_count as usize) };
        items
            .iter()
            .filter(|i| is_valid(i.fmt_value.c_status) && i.fmt_value.double_value.is_finite())
            .map(|i| (unsafe { read_wide(i.sz_name) }, i.fmt_value.double_value))
            .collect()
    }
}

impl Drop for PdhQuery {
    fn drop(&mut self) {
        if self.query != 0 {
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
        }
    }
}

fn is_valid(status: u32) -> bool {
    status == PDH_CSTATUS_VALID_DATA || status == PDH_CSTATUS_NEW_DATA
}

/// Reads a NUL-terminated UTF-16 string that PDH placed inside its result buffer.
unsafe fn read_wide(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *ptr.add(len) != 0 && len < 512 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
}
