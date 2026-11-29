//! What a project of the studio is, as plain data that the engine reads and writes.
//!
//! The JSON of a project is read by JavaScript too, which holds every number as a double: so
//! every integer in it stays within 2^53.

pub mod audio;
pub mod beauty;
pub mod catalog;
pub mod color;
pub mod color_management;
pub mod count;
pub mod edit;
pub mod footage;
pub mod fusion;
pub mod grade;
pub mod history;
pub mod keyframes;
pub mod layers;
pub mod lens;
pub mod marker;
pub mod media_audio;
pub mod multicam;
pub mod ops;
pub mod photo;
pub mod photo_analysis;
pub mod photo_effects;
pub mod photo_preset;
pub mod photo_settings;
pub mod project;
pub mod raw;
pub mod render_cache;
pub mod resolve;
pub mod retime;
#[cfg(any(test, feature = "sample"))]
pub mod samples;
pub mod shared;
pub mod slate;
pub mod span;
pub mod stabilize;
pub mod sync_bin;
pub mod time;
pub mod timecode;
pub mod upgrade;
pub mod xml;

// The AI features of video: what media, clips and the project hold of them, and their analyses.
pub mod ai;
pub mod beats;
pub mod captions;
pub mod motion;
pub mod people;
pub mod smart_bin;
pub mod sound_class;
pub mod super_scale;
pub mod transcript;

pub use audio::{
    AudioFade, AudioKey, AudioParam, AutomationArm, Bus, BusFormat, ChannelMap, ChannelOrder,
    ChannelSource, ChannelSources, ClipPitch, CrossfadeLevel, Effect, Equalizer, GroupControl,
    Insert, KeyInterp, Lane, LaneKind, LanePoint, LaneScale, Lanes, Output, Pan, RemixSource, Send,
    SourceRef, Stage, Strip, TimelineAudio, TrackAudio, TrackFormat, TrackGroup, Vca,
};
pub use color::{
    input_space, Basis, ColorFacts, ColorRange, DisplayPrimaries, Gamma, Gamut, InputSpace,
    LightLevel, Luminance, MasteringDisplay,
};
pub use color_management::{ColorOverride, ColorSettings, Levels, Science};
pub use edit::{
    expand, Attribute, Change, CopyOf, CueItem, Edge, Edit, EditError, Expansion, Given, KeyAction,
    Keyed, Material, Straddling, Which,
};
pub use footage::{Footage, FootagePicture, FootageSound};
pub use fusion::{Composition, Fused, FusedKind, FusedNode};
pub use grade::{
    Composite, Corrector, Grade, Group, Interp, Key, Kind, Link, Node, NodeKind, Param, Port, Pos,
    Qualifier, QualifierMode, ShotMatch, Target,
};
pub use history::{
    step_bytes, Applied, Changed, History, Step, TransactionError, HISTORY_MOST, HISTORY_MOST_BYTES,
};
pub use layers::{Layer, LayerContent, Mask, Selection};
pub use marker::{Marker, MarkerColor};
pub use media_audio::MediaAudioTrack;
pub use multicam::{Angle, Multicam, SyncBy};
pub use ops::{
    apply, apply_done, AlbumPlace, InsertsOf, Invalid, LanesOf, Op, OpError, PhotoChange,
    PhotoPlace, LARGEST,
};
pub use photo::{Album, Flag, Frame, Label, Look, Photo, Rect};
pub use photo_preset::{AppliedPreset, PresetLook};
pub use project::{
    Alignment, AudioFacts, AudioStream, Bin, Clip, Crop, Cropped, Cue, Facts, Id, Identity, Media,
    Placed, Project, Proxy, ReadError, Rgba, Source, Styled, TextAlign, Timeline, TitleBackground,
    TitleShadow, TitleSpan, TitleStroke, TitleStyle, Track, TrackKind, Transform, Transition,
    TransitionKind, VideoFacts, SCHEMA,
};
pub use render_cache::{CacheFormat, CacheMode, CacheSettings, ClipCache};
pub use shared::Shared;
pub use slate::Slate;
pub use stabilize::Stabilize;
pub use time::{Rate, Speed, Time};
pub use timecode::Timecode;
