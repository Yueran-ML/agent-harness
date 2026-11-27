//! The memory that inference holds: the models' sessions, as the registry estimates them, and
//! the graphics card's, as the system tells what this process uses of it.
//!
//! On Windows the card is asked through DXGI (`IDXGIAdapter3::QueryVideoMemoryInfo` of its
//! local segment), the calls of this module that the compiler cannot check and the only reason
//! that it may hold `unsafe`. Elsewhere, or where any call fails, the card says nothing.

use serde::Serialize;

/// The memory that inference holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Memory {
    /// The bytes that the sessions loaded are estimated to take (the registry's `memory` of each
    /// model with a session).
    pub models: u64,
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

/// The memory of the first graphics card that is not a software one, as DXGI tells it of this
/// process; none where there is no such card or a call fails.
#[cfg(windows)]
pub(crate) fn card() -> Option<CardMemory> {
    use windows::core::Interface as _;
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIAdapter3, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
        DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
    };

    /// The most adapters looked through for one that is not a software one.
    const ADAPTERS: u32 = 16;

    // SAFETY: the factory is made by the system and handed back as a reference counted
    // interface, which is released when it is dropped; nothing is passed in.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    let software = DXGI_ADAPTER_FLAG_SOFTWARE.0.cast_unsigned();
    for index in 0..ADAPTERS {
        // SAFETY: the factory is alive; an index past the last adapter is answered with an
        // error (`DXGI_ERROR_NOT_FOUND`), which ends the search.
        let adapter = unsafe { factory.EnumAdapters1(index) }.ok()?;
        // SAFETY: the adapter is alive; its description is written into a value of this frame.
        let description = unsafe { adapter.GetDesc1() }.ok()?;
        if description.Flags & software != 0 {
            continue;
        }
        let adapter: IDXGIAdapter3 = adapter.cast().ok()?;
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: the adapter is alive; node 0 is the card's only node (or its first), and the
        // answer is written into `info`, a value of this frame that outlives the call.
        unsafe { adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &raw mut info) }
            .ok()?;
        return Some(CardMemory {
            used: info.CurrentUsage,
            budget: info.Budget,
        });
    }
    None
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
