//! The render cache, below the pictures: what an entry is known by ([`key`]), where the entries
//! are kept and how much room they may take ([`store`]), and whether there is one for a frame
//! ([`gate`]), and what an entry holds ([`payload`]). Nothing here draws or works on its own:
//! these are functions that the writer of the cache, the player and the exporter call.
//!
//! A key is a digest of what decides the pixels, and of nothing else: an edit that leaves the
//! pixels of a frame as they were leaves its key as it was, wherever the frame has gone on the
//! timeline, and an edit that changes them gives the frame another key. So nothing is ever
//! invalidated: the entry of the old key is no longer asked for, and is deleted when its room is
//! wanted; an undo asks for it again, and it is there.

pub mod gate;
pub mod key;
pub mod payload;
pub mod store;

pub use gate::{cached, found, presence_of_clip, presence_of_span, Found, Presence, Reader, Run};
pub use key::{
    key_of_value, Beside, ClipDigest, Engine, Key, Keys, Outside, CACHE_VERSION, CLIP_AFTER_SOURCE,
    CLIP_NEVER, GROUP_NEVER, MEDIA_NEVER, TRANSITION_NEVER,
};
pub use store::{
    Budget, CacheError, Entry, Evicted, Format, Index, Kind, Record, Room, Skipped, Store, Volume,
    Why, FREE_BYTES, PROJECT_BYTES, RENDER_DIR,
};
