//! The graphics card, the way Task Manager reads it: load from the graphics
//! kernel's own running times, temperature, fan and memory clock from the
//! driver, memory in use from the performance counters. NVIDIA's own library,
//! which comes with its driver, adds power in watts and the core clock. None of
//! this needs administrator rights.

use std::ffi::c_void;
use std::time::Instant;

use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
use windows_sys::Wdk::Graphics::Direct3D::{
    D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, D3DKMTQueryStatistics,
    D3DKMT_ADAPTER_PERFDATA, D3DKMT_CLOSEADAPTER, D3DKMT_NODE_PERFDATA,
    D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO, D3DKMT_QUERYSTATISTICS,
    D3DKMT_QUERYSTATISTICS_ADAPTER, D3DKMT_QUERYSTATISTICS_NODE, KMTQAITYPE_ADAPTERPERFDATA,
    KMTQAITYPE_NODEPERFDATA,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

use super::pdh::{Counter, Query};
use super::{from_wide, wide};

const MICROSOFT: u32 = 0x1414;
const NVIDIA: u32 = 0x10DE;
/// Less dedicated memory than this is a graphics chip sharing the computer's
/// own memory, which the RAM card already shows.
const OWN_MEMORY: u64 = 512 << 20;
/// A card has a handful of engines; this is only a guard.
const MOST_NODES: u32 = 64;

/// What was found, for the log and the problem report.
#[derive(Debug, Clone)]
pub struct Adapter {
    pub name: String,
    pub vendor: u32,
    pub dedicated: u64,
    luid: (i32, u32),
}

/// The real graphics cards, leaving out the software renderer.
pub fn adapters() -> Vec<Adapter> {
    let mut found = Vec::new();
    // SAFETY: creating a factory and reading descriptions has no preconditions.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return found;
    };
    for at in 0.. {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(at) }) else {
            break;
        };
        let Ok(info) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        let software = info.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0;
        if software || info.VendorId == MICROSOFT {
            continue;
        }
        let LUID { LowPart, HighPart } = info.AdapterLuid;
        found.push(Adapter {
            name: from_wide(&info.Description),
            vendor: info.VendorId,
            dedicated: info.DedicatedVideoMemory as u64,
            luid: (HighPart, LowPart),
        });
    }
    found
}

/// One look at the card. A field the driver does not report is `None`.
#[derive(Debug, Default, Clone, Copy)]
pub struct Sample {
    pub load: f32,
    pub temp_c: Option<f32>,
    pub core_mhz: Option<f32>,
    pub memory_mhz: Option<f32>,
    pub power_w: Option<f32>,
    pub fan_rpm: u32,
    /// Used and total bytes of the card's own memory.
    pub memory: Option<(u64, u64)>,
}

/// The card with the most memory of its own.
pub struct Gpu {
    adapter: Adapter,
    /// The driver's handle, for temperature and clocks.
    handle: Option<u32>,
    nodes: u32,
    /// Running time of each engine at the last look.
    running: Vec<i64>,
    looked: Instant,
    used: Option<(Query, Counter)>,
    nvidia: Option<Nvml>,
}

impl Gpu {
    pub fn new() -> Option<Self> {
        let adapter = adapters().into_iter().max_by_key(|a| a.dedicated)?;
        let luid = windows_sys::Win32::Foundation::LUID {
            LowPart: adapter.luid.1,
            HighPart: adapter.luid.0,
        };
        let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, hAdapter: 0 };
        // SAFETY: the structure is filled in by the call, read on success only.
        let handle = (unsafe { D3DKMTOpenAdapterFromLuid(&mut open) } == 0).then_some(open.hAdapter);
        let nodes = node_count(adapter.luid);
        let used = (adapter.dedicated >= OWN_MEMORY)
            .then(|| {
                let query = Query::new()?;
                let counter = query.add(r"\GPU Adapter Memory(*)\Dedicated Usage")?;
                Some((query, counter))
            })
            .flatten();
        let nvidia = (adapter.vendor == NVIDIA).then(Nvml::new).flatten();
        Some(Self {
            adapter,
            handle,
            nodes,
            running: Vec::new(),
            looked: Instant::now(),
            used,
            nvidia,
        })
    }

    pub fn sample(&mut self) -> Sample {
        let mut sample = Sample { load: self.load(), ..Sample::default() };
        if let Some(perf) = self.perf() {
            // Zero means the driver does not say.
            sample.temp_c = (perf.Temperature > 0).then(|| perf.Temperature as f32 / 10.0);
            sample.memory_mhz =
                (perf.MemoryFrequency > 0).then(|| (perf.MemoryFrequency / 1_000_000) as f32);
            sample.fan_rpm = perf.FanRPM;
        }
        sample.core_mhz = self.core_mhz();
        if let Some(nvidia) = &self.nvidia {
            sample.power_w = nvidia.watts();
            sample.core_mhz = nvidia.core_mhz().or(sample.core_mhz);
        }
        sample.memory = self.memory_used().map(|used| (used, self.adapter.dedicated));
        sample
    }

    /// The busiest engine, which is the figure Task Manager shows.
    fn load(&mut self) -> f32 {
        let now = Instant::now();
        let running: Vec<i64> =
            (0..self.nodes).map(|node| running_time(self.adapter.luid, node).unwrap_or(0)).collect();
        // The kernel counts in tenths of a microsecond.
        let span = now.duration_since(self.looked).as_secs_f64() * 1e7;
        let load = busiest(&self.running, &running, span);
        self.running = running;
        self.looked = now;
        load
    }

    fn query<T>(&self, kind: i32, data: &mut T) -> Option<()> {
        let mut ask = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.handle?,
            Type: kind,
            pPrivateDriverData: (data as *mut T).cast::<c_void>(),
            PrivateDriverDataSize: std::mem::size_of::<T>() as u32,
        };
        // SAFETY: the pointer and size describe `data`, which outlives the call.
        (unsafe { D3DKMTQueryAdapterInfo(&mut ask) } == 0).then_some(())
    }

    fn perf(&self) -> Option<D3DKMT_ADAPTER_PERFDATA> {
        // SAFETY: plain numbers, for which zero is valid; adapter 0 is asked for.
        let mut perf: D3DKMT_ADAPTER_PERFDATA = unsafe { std::mem::zeroed() };
        self.query(KMTQAITYPE_ADAPTERPERFDATA, &mut perf)?;
        Some(perf)
    }

    /// The first engine is the 3D one; its clock is the card's core clock.
    fn core_mhz(&self) -> Option<f32> {
        // SAFETY: plain numbers, for which zero is valid.
        let mut node: D3DKMT_NODE_PERFDATA = unsafe { std::mem::zeroed() };
        self.query(KMTQAITYPE_NODEPERFDATA, &mut node)?;
        (node.Frequency > 0).then(|| (node.Frequency / 1_000_000) as f32)
    }

    fn memory_used(&self) -> Option<u64> {
        let (query, counter) = self.used.as_ref()?;
        if !query.collect() {
            return None;
        }
        let ours = instance(self.adapter.luid);
        query
            .values(*counter)
            .into_iter()
            .filter(|(name, _)| name.to_ascii_lowercase().starts_with(&ours))
            .map(|(_, bytes)| bytes as u64)
            .reduce(|a, b| a + b)
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        if let Some(handle) = self.handle {
            let close = D3DKMT_CLOSEADAPTER { hAdapter: handle };
            // SAFETY: opened in `new`, closed once.
            unsafe { D3DKMTCloseAdapter(&close) };
        }
    }
}

/// How the counters name a card.
fn instance((high, low): (i32, u32)) -> String {
    format!("luid_0x{:08x}_0x{low:08x}_phys_", high as u32)
}

/// The share of `span` the busiest engine ran for, from two looks.
fn busiest(before: &[i64], now: &[i64], span: f64) -> f32 {
    if span <= 0.0 {
        return 0.0;
    }
    let most = before.iter().zip(now).map(|(a, b)| b.saturating_sub(*a)).max().unwrap_or(0);
    (100.0 * most.max(0) as f64 / span).min(100.0) as f32
}

fn statistics(kind: i32, (high, low): (i32, u32)) -> D3DKMT_QUERYSTATISTICS {
    let mut ask = D3DKMT_QUERYSTATISTICS::default();
    ask.Type = kind;
    ask.AdapterLuid = windows_sys::Win32::Foundation::LUID { LowPart: low, HighPart: high };
    ask
}

fn node_count(luid: (i32, u32)) -> u32 {
    let ask = statistics(D3DKMT_QUERYSTATISTICS_ADAPTER, luid);
    // SAFETY: the structure is complete, and the adapter part of the result is
    // the one filled in for this kind of question.
    unsafe {
        if D3DKMTQueryStatistics(&ask) != 0 {
            return 0;
        }
        let answer = std::ptr::read_volatile(&ask);
        answer.QueryResult.AdapterInformation.NodeCount.min(MOST_NODES)
    }
}

fn running_time(luid: (i32, u32), node: u32) -> Option<i64> {
    let mut ask = statistics(D3DKMT_QUERYSTATISTICS_NODE, luid);
    ask.Anonymous.QueryNode.NodeId = node;
    // SAFETY: as above, with the node part of the result.
    unsafe {
        if D3DKMTQueryStatistics(&ask) != 0 {
            return None;
        }
        // The kernel writes into the structure behind the compiler's back.
        let answer = std::ptr::read_volatile(&ask);
        Some(answer.QueryResult.NodeInformation.GlobalInformation.RunningTime)
    }
}

type Device = *mut c_void;
type Init = unsafe extern "system" fn() -> i32;
type ByIndex = unsafe extern "system" fn(u32, *mut Device) -> i32;
type Number = unsafe extern "system" fn(Device, *mut u32) -> i32;
type Clock = unsafe extern "system" fn(Device, i32, *mut u32) -> i32;

/// NVIDIA's management library (`nvml.dll`), loaded from Windows' own folder.
struct Nvml {
    device: Device,
    power: Number,
    clock: Clock,
}

impl Nvml {
    fn new() -> Option<Self> {
        let name = wide("nvml.dll");
        // SAFETY: each function is called with the signature NVIDIA documents
        // for it, and the library is never unloaded.
        unsafe {
            let library =
                LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if library.is_null() {
                return None;
            }
            let find = |symbol: &[u8]| GetProcAddress(library, symbol.as_ptr());
            let init: Init = std::mem::transmute(find(b"nvmlInit_v2\0")?);
            let by_index: ByIndex = std::mem::transmute(find(b"nvmlDeviceGetHandleByIndex_v2\0")?);
            let power: Number = std::mem::transmute(find(b"nvmlDeviceGetPowerUsage\0")?);
            let clock: Clock = std::mem::transmute(find(b"nvmlDeviceGetClockInfo\0")?);
            let mut device: Device = std::ptr::null_mut();
            if init() != 0 || by_index(0, &mut device) != 0 {
                return None;
            }
            Some(Self { device, power, clock })
        }
    }

    fn watts(&self) -> Option<f32> {
        let mut milliwatts = 0;
        // SAFETY: the device handle came from the same library.
        (unsafe { (self.power)(self.device, &mut milliwatts) } == 0)
            .then(|| milliwatts as f32 / 1000.0)
    }

    fn core_mhz(&self) -> Option<f32> {
        const GRAPHICS: i32 = 0;
        let mut mhz = 0;
        // SAFETY: as above.
        (unsafe { (self.clock)(self.device, GRAPHICS, &mut mhz) } == 0 && mhz > 0)
            .then_some(mhz as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_is_the_busiest_engine() {
        assert_eq!(busiest(&[0, 100], &[2_500_000, 100], 1e7), 25.0);
        assert_eq!(busiest(&[0, 0], &[1, 30_000_000], 1e7), 100.0);
        assert_eq!(busiest(&[], &[5_000_000], 1e7), 0.0, "the first look");
        assert_eq!(busiest(&[50], &[10], 1e7), 0.0, "a counter that started again");
    }

    #[test]
    fn counters_are_matched_to_their_card() {
        assert!("luid_0x00000000_0x0000d1a5_phys_0".starts_with(&instance((0, 0xd1a5))));
        assert!(!"luid_0x00000000_0x0000d1a6_phys_0".starts_with(&instance((0, 0xd1a5))));
    }

    /// Whatever this computer has, asking must not fail or crash.
    #[test]
    fn this_computers_graphics_can_be_asked() {
        println!("adapters: {:?}", adapters());
        if let Some(mut gpu) = Gpu::new() {
            gpu.sample();
            std::thread::sleep(std::time::Duration::from_millis(200));
            let sample = gpu.sample();
            println!("sample: {sample:?}");
            assert!((0.0..=100.0).contains(&sample.load));
        }
    }
}
