//! Windows' performance counters, the ones Task Manager reads. None of the
//! counters used here need administrator rights.

use windows_sys::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhGetFormattedCounterValue, PdhOpenQueryW, PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA,
    PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE,
    PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
};

use super::wide;

/// Not in the bindings: without it a percentage stops at 100, which would hide
/// a processor running faster than its rated speed.
const PDH_FMT_NOCAP100: u32 = 0x8000;

/// A set of counters read together.
pub struct Query(PDH_HQUERY);

/// One counter of a query. It lives as long as the query does.
#[derive(Clone, Copy)]
pub struct Counter(PDH_HCOUNTER);

fn good(status: u32) -> bool {
    status == PDH_CSTATUS_VALID_DATA || status == PDH_CSTATUS_NEW_DATA
}

impl Query {
    pub fn new() -> Option<Self> {
        let mut query: PDH_HQUERY = std::ptr::null_mut();
        // SAFETY: `query` is only kept if the call succeeds.
        let opened = unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) };
        (opened == 0).then_some(Self(query))
    }

    /// `path` uses the English names, whatever language Windows is in. `None`
    /// if this computer has no such counter.
    pub fn add(&self, path: &str) -> Option<Counter> {
        let path = wide(path);
        let mut counter: PDH_HCOUNTER = std::ptr::null_mut();
        // SAFETY: the path is null terminated and outlives the call.
        let added = unsafe { PdhAddEnglishCounterW(self.0, path.as_ptr(), 0, &mut counter) };
        (added == 0).then_some(Counter(counter))
    }

    /// Take a new sample of every counter.
    pub fn collect(&self) -> bool {
        // SAFETY: the query is open for as long as `self` lives.
        unsafe { PdhCollectQueryData(self.0) == 0 }
    }

    /// The value of a counter with a single instance. Rates need two samples,
    /// so the first is `None`.
    pub fn value(&self, counter: Counter) -> Option<f64> {
        // SAFETY: zero is a valid starting value and is only read on success.
        let mut value: PDH_FMT_COUNTERVALUE = unsafe { std::mem::zeroed() };
        let format = PDH_FMT_DOUBLE | PDH_FMT_NOCAP100;
        let read = unsafe {
            PdhGetFormattedCounterValue(counter.0, format, std::ptr::null_mut(), &mut value)
        };
        // SAFETY: a double was asked for, so that is the field filled in.
        (read == 0 && good(value.CStatus)).then(|| unsafe { value.Anonymous.doubleValue })
    }

    /// Every instance of a counter written with `(*)`, by name.
    pub fn values(&self, counter: Counter) -> Vec<(String, f64)> {
        let format = PDH_FMT_DOUBLE | PDH_FMT_NOCAP100;
        let (mut bytes, mut count) = (0u32, 0u32);
        // SAFETY: the first call only asks how much room is needed.
        let asked = unsafe {
            PdhGetFormattedCounterArrayW(
                counter.0,
                format,
                &mut bytes,
                &mut count,
                std::ptr::null_mut(),
            )
        };
        if asked != PDH_MORE_DATA || bytes == 0 {
            return Vec::new();
        }
        // The buffer holds the items followed by their names, so it is measured
        // in bytes; `u64` keeps it aligned for the items.
        let mut buffer = vec![0u64; (bytes as usize).div_ceil(8)];
        let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        // SAFETY: `buffer` has at least `bytes` bytes.
        let read = unsafe {
            PdhGetFormattedCounterArrayW(counter.0, format, &mut bytes, &mut count, items)
        };
        if read != 0 {
            return Vec::new();
        }
        (0..count as usize)
            .filter_map(|at| {
                // SAFETY: the call filled in `count` items, whose names point
                // into the same buffer.
                unsafe {
                    let item = &*items.add(at);
                    good(item.FmtValue.CStatus).then(|| {
                        (super::from_wide_pointer(item.szName), item.FmtValue.Anonymous.doubleValue)
                    })
                }
            })
            .collect()
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: opened in `new`, closed once.
        unsafe { PdhCloseQuery(self.0) };
    }
}
