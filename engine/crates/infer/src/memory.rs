//! The memory that inference holds: the models' sessions, as the registry estimates them, and
//! the graphics card's, as the system tells what this process uses of it.
//!
//! On Windows the card is asked through DXGI (`IDXGIAdapter3::QueryVideoMemoryInfo` of its
//! local segment). On macOS the memory is the processor's and the card's alike (unified memory),
//! and `CoreML` keeps what it puts there in this process: what this process uses is its physical
//! footprint (`ri_phys_footprint` of `proc_pid_rusage`, the ledger that `TASK_VM_INFO` tells as
//! `phys_footprint` too), and what it may use is that and what the system has available besides,
//! its free, inactive and purgeable pages (`host_statistics64` with `HOST_VM_INFO64`); the card
//! is named by the chip of Apple silicon that holds it. Elsewhere, or where any call fails, the
//! card says nothing, and a model is taken to fit. The calls of the system that the compiler
//! cannot check are the only reason that this module may hold `unsafe`.
//!
//! The card is the adapter that DXGI 1.6 prefers for high performance
//! (`IDXGIFactory6::EnumAdapterByGpuPreference`), the one that the sessions on the GPU are made
//! on (`DirectML` with the same preference, §8.1 of the video AI spec), so that what the models
//! use and what is read of memory are of one card; where DXGI 1.6 is missing, the first adapter
//! that is not a software one.

use serde::Serialize;

/// The memory that inference holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Memory {
    /// The bytes that the sessions loaded are estimated to take (the registry's `memory` of each
    /// model with a session).
    pub models: u64,
    /// The bytes that the sessions on the graphics card are estimated to take there (the
    /// registry's `vram` of each model with a session on the card).
    pub gpu_models: u64,
    /// The graphics card's memory, where the system tells it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<CardMemory>,
}

/// What this process uses of the local memory of the graphics card, and what the system lets
/// it use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct CardMemory {
    pub used: u64,
    pub budget: u64,
}

/// The most adapters looked through for one that is not a software one.
#[cfg(windows)]
const ADAPTERS: u32 = 16;

/// The adapter of the card that the sessions on the GPU are made on, and its description: the
/// first that is not a software one in the order of the high-performance preference (DXGI 1.6),
/// else in the order of the system.
#[cfg(windows)]
fn chosen() -> Option<(
    windows::Win32::Graphics::Dxgi::IDXGIAdapter1,
    windows::Win32::Graphics::Dxgi::DXGI_ADAPTER_DESC1,
)> {
    use windows::core::Interface as _;
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIFactory6,
        DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
    };

    let software = DXGI_ADAPTER_FLAG_SOFTWARE.0.cast_unsigned();
    // SAFETY: the factory is made by the system and handed back as a reference counted
    // interface, which is released when it is dropped; nothing is passed in.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    if let Ok(preferring) = factory.cast::<IDXGIFactory6>() {
        for index in 0..ADAPTERS {
            // SAFETY: the factory is alive; an index past the last adapter is answered with an
            // error (`DXGI_ERROR_NOT_FOUND`), which ends the search.
            let Ok(adapter) = (unsafe {
                preferring.EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                    index,
                    DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
                )
            }) else {
                break;
            };
            // SAFETY: the adapter is alive; its description is written into a value of this
            // frame.
            let Ok(description) = (unsafe { adapter.GetDesc1() }) else {
                break;
            };
            if description.Flags & software == 0 {
                return Some((adapter, description));
            }
        }
    }
    for index in 0..ADAPTERS {
        // SAFETY: the factory is alive; an index past the last adapter is answered with an
        // error (`DXGI_ERROR_NOT_FOUND`), which ends the search.
        let adapter = unsafe { factory.EnumAdapters1(index) }.ok()?;
        // SAFETY: the adapter is alive; its description is written into a value of this frame.
        let description = unsafe { adapter.GetDesc1() }.ok()?;
        if description.Flags & software == 0 {
            return Some((adapter, description));
        }
    }
    None
}

/// The memory of the card that the sessions on the GPU are made on, as DXGI tells it of this
/// process; none where there is no such card or a call fails.
#[cfg(windows)]
pub(crate) fn card() -> Option<CardMemory> {
    use windows::core::Interface as _;
    use windows::Win32::Graphics::Dxgi::{
        IDXGIAdapter3, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
    };

    let (adapter, _) = chosen()?;
    let adapter: IDXGIAdapter3 = adapter.cast().ok()?;
    let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    // SAFETY: the adapter is alive; node 0 is the card's only node (or its first), and the
    // answer is written into `info`, a value of this frame that outlives the call.
    unsafe { adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &raw mut info) }
        .ok()?;
    Some(CardMemory {
        used: info.CurrentUsage,
        budget: info.Budget,
    })
}

/// The description of the card that the sessions on the GPU are made on (its name, as the
/// system gives it); none where there is no such card or a call fails.
#[cfg(windows)]
pub(crate) fn adapter() -> Option<String> {
    let (_, description) = chosen()?;
    let name = &description.Description;
    let length = name
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(name.len());
    let text = String::from_utf16_lossy(&name[..length]);
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The unified memory of a Mac, which the sessions on the card take as those on the processor
/// do: what this process uses of it (its physical footprint), and what it may use (that, and
/// what the system has available besides); none where a call fails.
#[cfg(target_os = "macos")]
pub(crate) fn card() -> Option<CardMemory> {
    let used = footprint()?;
    Some(CardMemory {
        used,
        budget: used.saturating_add(available()?),
    })
}

/// The physical footprint of this process, as `proc_pid_rusage` tells it: what the system
/// counts against it of memory, compressed pages and those of the graphics card included.
#[cfg(target_os = "macos")]
fn footprint() -> Option<u64> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v0>::uninit();
    // SAFETY: the process asks of itself; the answer is written into `usage`, a value of this
    // frame of the size of the version asked for, which is read only where the call succeeded.
    #[allow(unsafe_code)]
    let usage = unsafe {
        if libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V0,
            usage.as_mut_ptr().cast(),
        ) != 0
        {
            return None;
        }
        usage.assume_init()
    };
    Some(usage.ri_phys_footprint)
}

/// The bytes that the system has available for this process besides what it uses: its free,
/// inactive and purgeable pages, which it gives without paging anything out, as
/// `host_statistics64` (`HOST_VM_INFO64`) counts them.
#[cfg(target_os = "macos")]
fn available() -> Option<u64> {
    /// The port of the host, asked once: each asking adds a reference to it.
    static HOST: std::sync::OnceLock<libc::mach_port_t> = std::sync::OnceLock::new();
    // SAFETY: the call takes nothing and gives a port of this task. libc marks it deprecated in
    // favour of `mach2`, which the engine does not have.
    #[allow(unsafe_code, deprecated)]
    let host = *HOST.get_or_init(|| unsafe { libc::mach_host_self() });
    let mut stats = std::mem::MaybeUninit::<libc::vm_statistics64>::zeroed();
    let mut count = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: the statistics are written into `stats`, a value of this frame of `count` integers,
    // which the call lowers to what it wrote; zeroed first, what it did not write is zero, and
    // it is read only where the call succeeded. The page size is a constant of the system.
    #[allow(unsafe_code)]
    let (stats, page) = unsafe {
        if libc::host_statistics64(
            host,
            libc::HOST_VM_INFO64,
            stats.as_mut_ptr().cast(),
            &raw mut count,
        ) != libc::KERN_SUCCESS
        {
            return None;
        }
        (stats.assume_init(), libc::vm_page_size)
    };
    let pages = u64::from(stats.free_count)
        + u64::from(stats.inactive_count)
        + u64::from(stats.purgeable_count);
    Some(pages.saturating_mul(u64::try_from(page).ok()?))
}

/// Elsewhere the card is not asked.
#[cfg(not(any(windows, target_os = "macos")))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "the card's memory is told on Windows and macOS alone; elsewhere it is always none"
)]
pub(crate) fn card() -> Option<CardMemory> {
    None
}

/// The chip of Apple silicon whose graphics card `CoreML` runs the sessions on the GPU on, as
/// `sysctl` names it (`Apple M4`), asked once; none where it cannot be told.
#[cfg(target_os = "macos")]
pub(crate) fn adapter() -> Option<String> {
    static CHIP: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    CHIP.get_or_init(|| {
        let output = std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "machdep.cpu.brand_string"])
            .output()
            .ok()?;
        let text = String::from_utf8(output.stdout).ok()?;
        let text = text.trim();
        (output.status.success() && !text.is_empty()).then(|| text.to_owned())
    })
    .clone()
}

/// Elsewhere the card is not asked.
#[cfg(not(any(windows, target_os = "macos")))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "the card is named on Windows and macOS alone; elsewhere it is always none"
)]
pub(crate) fn adapter() -> Option<String> {
    None
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn a_mac_tells_its_unified_memory_as_what_this_process_uses_and_what_it_may_use() {
        let footprint = footprint().expect("the footprint of this process");
        assert!(footprint > 0);
        assert!(available().expect("the memory available") > 0);
        let card = card().expect("the unified memory");
        assert!(card.used > 0);
        assert!(card.budget >= card.used);
        assert!(
            card.budget > card.used,
            "a Mac that runs the tests has memory available"
        );
    }
}
