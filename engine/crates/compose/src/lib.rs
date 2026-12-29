//! The graphics card of the engine, and the frames of a timeline put together on it.
//!
//! - [`Gpu`]: the one device of the engine, which the views and the compositor share, so that a
//!   frame composed on the card is shown from the card.
//! - [`Compositor`]: the layers of a [`Scene`] (pictures, titles, colours, and subtitles in a
//!   preview) put together into a [`Target`]: a texture that a view shows, or a picture of NV12
//!   or P010 read back for an encoder. Playing and rendering a timeline go through it alike, so
//!   that what is rendered is what was seen.
//! - [`captions`]: the subtitles of a track of subtitles with a style (AI Animated Subtitles),
//!   drawn over the subtitles by the text machinery of titles, their words animated as they are
//!   said.
//! - [`color`]: the stages of colour of a frame, in the order of `DaVinci Resolve`: how a picture
//!   is decoded ([`YuvCoding`]), and the input transform, grade, timeline grade and output
//!   transform ([`Stage`]), with how later work plugs into them.
//! - [`flow`]: the flows between two pictures of one media, found on the card, along which a
//!   clip that is retimed by Optical Flow moves them before it mixes them.
//! - [`fusion`]: the composition of a clip, the graph of nodes that makes its picture, drawn
//!   into textures of its own before the layer of the clip is laid on the canvas; and
//!   [`merge`], the mathematics of its Merge node, on the processor.
//! - [`geometry`]: where a layer is put, worked out without the card.
//! - [`grade`]: a grade of the Color page at a frame, made into an operation of a [`Stage`].
//! - [`neighbourhood`]: the filters of the pixels about each one that operations of colour read
//!   (Midtone Detail; blur and sharpen), on the processor as the card takes them.
//! - [`plane`]: the bitmaps made on the processor that operations of colour read (the planes of
//!   grades: Magic Mask's mattes, depth maps and the other maps of effects).
//! - [`sample`]: a few pixels of a frame read back as they are, for a picker of colour.
//! - [`ocio`]: the transforms of colour management (`OpenColorIO`) as operations of a stage.
//! - [`tone`]: the tone mappings of colour management (its DRTs), and the matrices and limits
//!   of its gamuts, as operations of a stage.
//! - [`scopes`]: the video scopes of a frame counted on the card, and its figures for the agent.
//! - [`yuv`]: the planes of a picture on the card, and the shader that makes them R'G'B', which
//!   the view draws with too.

pub mod captions;
pub mod color;
mod compose;
pub mod flow;
pub mod fusion;
mod fusion_ai;
pub mod geometry;
mod gpu;
pub mod grade;
pub mod keyer;
pub mod lens;
pub mod mask;
pub mod merge;
pub mod mosaic;
pub mod neighbourhood;
pub mod ocio;
pub mod overlay;
pub mod photo_effects;
mod pipelines;
pub mod plane;
pub mod poisson;
mod ready;
pub mod sample;
pub mod scopes;
pub mod software;
mod text;
pub mod tone;
pub mod wipe;
pub mod yuv;

/// How the cubes of LUTs are read between their points ([`grade::CardLuts::set_interpolation`]).
pub use clavilux_lut::Interpolation;
/// How a layer is laid over those under it ([`SceneLayer::composite`]): the composite modes of
/// the model.
pub use clavilux_model::grade::Composite;
pub use color::{
    ColorOp, ColorRange, Correctors, Filter, LayerColor, Neighbourhood, OpTexture, Stage,
    TextureKind, YuvCoding, YuvMatrix,
};
pub use compose::{
    ComposeError, Compositor, Inner, Part, Sampling, Scaling, Scene, SceneLayer, Source, Target,
    WORKING_FORMAT,
};
pub use fusion::Fusion;
pub use geometry::{quarter_turns, Crop, Transform};
#[doc(hidden)]
pub use gpu::{card_for_tests, gpu_for_tests};
pub use gpu::{
    ChosenBy, CompilerKind, Gpu, GpuError, Preference, ShaderCompiler, Watch, COMPILER_VARIABLE,
};
pub use ready::{Read, ReadBack, Reading, Ready, OPAQUE_ALPHA};
pub use software::{Compiler, Drawn, Refusal};
pub use text::{missing_fonts, warm_up as warm_up_fonts, Text};
