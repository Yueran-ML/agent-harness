//! No views on this platform (neither Windows nor macOS, which have their own):
//! [`crate::View::attach`] fails at once with [`crate::ViewError::Unsupported`], and nothing of
//! the platform's windows is touched.
#![allow(
    clippy::unused_self,
    clippy::unnecessary_wraps,
    clippy::needless_pass_by_ref_mut,
    reason = "the shape of the module of Windows"
)]

use std::sync::Arc;
use std::time::Duration;

use crate::{RawParent, Rect, Shared, ViewError};

/// Why there is no view.
const UNSUPPORTED: &str = "views are made on Windows and macOS only";

pub(crate) fn prepare_process() {}

pub(crate) fn match_colours(_handle: usize, _color_space: Option<wgpu::SurfaceColorSpace>) {}

pub(crate) fn settle() {}

pub(crate) fn dpi_awareness() -> String {
    "not applicable".into()
}

pub(crate) struct Native;

#[derive(Clone)]
pub(crate) struct Syncer;

impl Syncer {
    pub(crate) fn sync(&self) {}
}

impl Native {
    pub(crate) fn open(
        _parent: RawParent,
        _rect: Rect,
        _shared: &Arc<Shared>,
    ) -> Result<Native, ViewError> {
        Err(ViewError::Unsupported(UNSUPPORTED.into()))
    }

    pub(crate) fn handle(&self) -> usize {
        0
    }

    pub(crate) fn syncer(&self) -> Syncer {
        Syncer
    }

    pub(crate) fn close(&mut self, _within: Duration) {}
}

pub(crate) fn create_surface(
    _instance: &wgpu::Instance,
    _handle: usize,
) -> Result<wgpu::Surface<'static>, String> {
    Err(UNSUPPORTED.into())
}
