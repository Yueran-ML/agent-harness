//! Plugins: programs apart from the engine that read the camera raw of a maker with that
//! maker's library, which the engine itself never holds (`PROTOCOL.md`, The protocol of
//! plugins).
//!
//! A plugin is a process of its own. Whatever its library does, to its memory, its threads or
//! the graphics card, is done there: when it crashes or hangs, the engine says so of the clips
//! that it read and goes on. The engine speaks with it over its stdin and stdout, in messages
//! of a few bytes of header, JSON, and the bytes of pixels or samples ([`wire`], [`message`]).
//!
//! - [`wire`] writes and reads the messages.
//! - [`message`] is what is said in them, and what the engine believes of it.
//! - [`Plugin`] runs the processes of a plugin: started when they are first needed, ended when
//!   they do not answer in time, started again after a wait that grows.
//! - [`PluginSource`] is a plugin as a source of camera raw ([`crate::raw::RawSource`]), which
//!   is all that whoever reads frames knows of it.
//!
//! Who finds the plugins that are installed, and reads their manifests, is the server: this
//! crate is given a [`Launch`] for each.

mod client;
pub mod message;
mod process;
mod source;
pub mod wire;

pub use process::{
    Backoff, Contain, Launch, Log, Plugin, Prepare, State, Status, Timeouts, SAID_MOST,
};
pub use source::PluginSource;
