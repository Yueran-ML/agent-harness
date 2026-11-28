//! The memory that inference holds: the models' sessions, as the registry estimates them, and
//! the graphics card's, as the system tells what this process uses of it.
//!
//! On Windows the card is asked through DXGI (`IDXGIAdapter3::QueryVideoMemoryInfo` of its
//! local segment), the calls of this module that the compiler cannot check and the only reason
//! that it may hold `unsafe`. Elsewhere, or where any call fails, the card says nothing.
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

/// Elsewhere the card is not asked.
#[cfg(not(windows))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "the card's memory is told on Windows alone; elsewhere it is always none"
)]
pub(crate) fn card() -> Option<CardMemory> {
    None
}

/// Elsewhere the card is not asked.
#[cfg(not(windows))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "the card is named on Windows alone; elsewhere it is always none"
)]
pub(crate) fn adapter() -> Option<String> {
    None
}
