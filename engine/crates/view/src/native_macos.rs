//! The layer of a view on macOS: a `CAMetalLayer` that the engine draws in, in a context of Core
//! Animation of the engine's own (`CAContext`), which the desktop shows in its window with a
//! `CALayerHost` of that context (see "The view" in `PROTOCOL.md`).
//!
//! Electron's window is in another process: the `NSView *` that it gives means nothing here, and
//! the engine's main thread, which never serves `AppKit`, could not touch it anyway. So the engine
//! makes no view of `AppKit` at all. It makes a tree of layers of its own, and the desktop is told
//! the number of its context ([`crate::View::ca_context`]); the desktop's main process lays a
//! `CALayerHost` of that number over its page, and the window server shows the engine's layers
//! there, drawn by the engine's card as on Windows. No frame crosses between the processes, and
//! the desktop has nothing to do for each frame.
//!
//! - The host lies at the top left corner of the window's content, its coordinates going down,
//!   and is scaled by the inverse of the window's backing scale factor: the engine lays its layer
//!   in device pixels, as the page measures them and as on Windows, its drawable one pixel of the
//!   screen for each of its own. [`crate::View::place`] and [`crate::View::show`] move and hide
//!   the layer here, and the desktop is not asked.
//! - The layers are changed by whichever thread asks, while a lock is held, each change in an
//!   explicit transaction that is committed and flushed at once: no thread of the engine runs a
//!   loop that would commit them later (a thread without one commits nothing by itself). The
//!   drawer presents its drawables outside any transaction, as Metal does by default.
//! - `CAContext` and `CALayerHost` are private classes of `QuartzCore`: those with which Chromium
//!   shows the pictures of its GPU process in the window of its browser, and so Electron's own
//!   page. A system without them is told as [`ViewError::Unsupported`].
//! - The host answers no hit test, so every click goes to the page beneath it. While the view
//!   takes the pointer ([`crate::View::take_pointer`]), the page tells it what the pointer does
//!   over it ([`crate::View::input`]) and shows the cursor asked for: nothing here changes.
//! - What the screen says of its extended dynamic range is read by `AppKit` on the main thread
//!   only, of a window of the process: the desktop reads it of its window and tells the view
//!   ([`crate::View::tell_screen`]). The drawn layer asks for EDR only while it shows HDR content
//!   (wgpu sets `wantsExtendedDynamicRangeContent` for a surface in extended linear sRGB).
//! - The drawn layer declares the colour space of what is drawn in it, from which Core Animation
//!   matches its colours to those of the screen: extended linear sRGB in HDR, as wgpu sets it,
//!   and sRGB in SDR ([`match_colours`]), which wgpu leaves undeclared, and so unmatched.

use std::ffi::c_void;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use objc2::msg_send;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{AnyClass, AnyObject};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{kCGColorSpaceSRGB, CGColor, CGColorSpace};
use objc2_foundation::NSDictionary;
use objc2_quartz_core::{CALayer, CAMetalLayer, CATransaction};

use crate::{RawParent, Rect, Shared, ViewError};

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    /// The connection of this process to the window server, made at the first call.
    fn CGSMainConnectionID() -> u32;
}

pub(crate) fn prepare_process() {}

/// How the rectangles of the page are taken, as `view_ready` says it.
pub(crate) fn dpi_awareness() -> String {
    "not applicable: the layer is laid in device pixels, which the host scales to points".into()
}

/// The context and its layers. Core Animation lets its objects be used from any thread, each
/// change in a transaction; these are changed only while the lock of [`Layers`] is held.
struct Tree {
    /// None once the view is closed: the host shows nothing more, and nothing more is changed.
    /// It holds its root, which the host lays at its own corner, and the root the drawn layer.
    context: Option<Retained<AnyObject>>,
    /// The layer that the drawer's surface draws in, at the view's rectangle.
    drawn: Retained<CAMetalLayer>,
    /// Where the drawn layer was last laid, and whether it was seen.
    laid: (Rect, bool),
}

// SAFETY: the objects of Core Animation are made to be used from any thread, as long as each
// thread changes them in transactions (CALayer, "Thread Safety"); the tree is only ever changed
// while the mutex that owns it is held, each change in an explicit transaction committed at once.
unsafe impl Send for Tree {}

/// The tree of a view, as its threads share it.
struct Layers {
    tree: Mutex<Tree>,
}

impl Layers {
    fn lock(&self) -> MutexGuard<'_, Tree> {
        self.tree.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Change the layers in an explicit transaction, without the animations that Core Animation
/// would make of the changes, committed and flushed before it returns.
fn transaction<T>(change: impl FnOnce() -> T) -> T {
    autoreleasepool(|_| {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let done = change();
        CATransaction::commit();
        // A transaction begun while one is open by itself on this thread (as when wgpu configured
        // the drawn layer from it) is nested in it, and only that one's commit is sent: flushing
        // sends it.
        CATransaction::flush();
        done
    })
}

/// Lay `layer` at `rect`, in device pixels from the host's corner, seen or not.
fn lay(layer: &CALayer, rect: Rect, seen: bool) {
    layer.setPosition(CGPoint::new(f64::from(rect.x), f64::from(rect.y)));
    layer.setBounds(CGRect::new(
        CGPoint::ZERO,
        CGSize::new(f64::from(rect.width), f64::from(rect.height)),
    ));
    layer.setHidden(!seen);
}

/// The layer of a view, in the context that the desktop shows.
pub(crate) struct Native {
    layers: Arc<Layers>,
    /// The drawn layer, as the drawer's surface is made of it.
    handle: usize,
    /// The number of the context, which the desktop hosts.
    context: u32,
    shared: Weak<Shared>,
}

/// What lays the layer as the view's state says, from any thread.
#[derive(Clone)]
pub(crate) struct Syncer {
    layers: Arc<Layers>,
    shared: Weak<Shared>,
}

impl Syncer {
    /// Lay the layer where the view's state says, seen or not. The state is read while the
    /// layers are held, so that two threads that ask at once leave the layer as it was last asked.
    pub(crate) fn sync(&self) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let mut tree = self.layers.lock();
        if tree.context.is_none() {
            return;
        }
        let (rect, seen) = {
            let state = shared.lock();
            (state.rect(), state.visible())
        };
        if tree.laid != (rect, seen) {
            transaction(|| lay(&tree.drawn, rect, seen));
            tree.laid = (rect, seen);
        }
        drop(tree);
        shared.change(|state| state.sized((rect.width, rect.height)));
    }
}

impl Native {
    /// Make the context and its layers, the drawn layer at `rect`, seen and black. `parent` is
    /// the handle of the desktop's window, of another process: it is only checked to be of macOS.
    pub(crate) fn open(
        parent: RawParent,
        rect: Rect,
        shared: &Arc<Shared>,
    ) -> Result<Native, ViewError> {
        let RawParent::MacOS(_) = parent else {
            return Err(ViewError::Unsupported(
                "on macOS the parent of a view is an NSView".into(),
            ));
        };
        let (tree, context) = transaction(|| make(rect))?;
        let handle = Retained::as_ptr(&tree.drawn).expose_provenance();
        shared.change(|state| state.sized((rect.width, rect.height)));
        Ok(Native {
            layers: Arc::new(Layers {
                tree: Mutex::new(tree),
            }),
            handle,
            context,
            shared: Arc::downgrade(shared),
        })
    }

    pub(crate) fn handle(&self) -> usize {
        self.handle
    }

    /// The number of the context, for the desktop's `CALayerHost`.
    pub(crate) fn context(&self) -> u32 {
        self.context
    }

    pub(crate) fn syncer(&self) -> Syncer {
        Syncer {
            layers: Arc::clone(&self.layers),
            shared: Weak::clone(&self.shared),
        }
    }

    /// Take the layers out of the context, so that the host shows nothing more, and let the
    /// context go. A drawer left behind still holding the drawn layer draws where no one sees.
    pub(crate) fn close(&mut self, _within: Duration) {
        let mut tree = self.layers.lock();
        let Some(context) = tree.context.take() else {
            return;
        };
        transaction(|| {
            tree.drawn.removeFromSuperlayer();
            // SAFETY: `setLayer:` of a context takes a layer or nil.
            let () = unsafe { msg_send![&*context, setLayer: None::<&CALayer>] };
        });
        drop(tree);
        autoreleasepool(|_| drop(context));
    }

    /// Whether the drawn layer asks for extended dynamic range, as Core Animation has it: for the
    /// tests.
    #[cfg(feature = "test-hooks")]
    pub(crate) fn wants_edr(&self) -> bool {
        self.layers.lock().drawn.wantsExtendedDynamicRangeContent()
    }

    /// The name of the colour space that the drawn layer declares, as Core Animation has it, or
    /// none where it declares none: for the tests.
    #[cfg(feature = "test-hooks")]
    pub(crate) fn colour_space(&self) -> Option<String> {
        let tree = self.layers.lock();
        autoreleasepool(|_| {
            let space = tree.drawn.colorspace()?;
            CGColorSpace::name(Some(&space)).map(|name| name.to_string())
        })
    }

    /// Where the drawn layer lies, in device pixels from the host's corner, and whether it is
    /// seen, as Core Animation has it: for the tests.
    #[cfg(feature = "test-hooks")]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "whole pixels, as they were laid"
    )]
    pub(crate) fn laid(&self) -> (Rect, bool) {
        let tree = self.layers.lock();
        let position = tree.drawn.position();
        let bounds = tree.drawn.bounds();
        (
            Rect {
                x: position.x.round() as i32,
                y: position.y.round() as i32,
                width: bounds.size.width.round() as u32,
                height: bounds.size.height.round() as u32,
            },
            !tree.drawn.isHidden(),
        )
    }
}

/// Make the context, its root, and the drawn layer at `rect`, in the transaction that is open.
fn make(rect: Rect) -> Result<(Tree, u32), ViewError> {
    let class = AnyClass::get(c"CAContext").ok_or_else(|| {
        ViewError::Unsupported("this macOS has no CAContext to show the view in".into())
    })?;
    if AnyClass::get(c"CALayerHost").is_none() {
        return Err(ViewError::Unsupported(
            "this macOS has no CALayerHost to show the view with".into(),
        ));
    }
    let root = CALayer::new();
    root.setAnchorPoint(CGPoint::ZERO);
    // Its sublayers are laid from its top left corner, going down, as the page lays the viewer.
    root.setGeometryFlipped(true);
    let drawn = CAMetalLayer::new();
    drawn.setAnchorPoint(CGPoint::ZERO);
    // A pixel of the drawable for each of the layer's units, which the host makes a pixel of
    // the screen.
    drawn.setContentsScale(1.0);
    drawn.setOpaque(true);
    // Black, until the first frame.
    drawn.setBackgroundColor(Some(&CGColor::new_generic_gray(0.0, 1.0)));
    lay(&drawn, rect, true);
    root.addSublayer(&drawn);
    // SAFETY: it takes nothing and returns the number of the connection, made if there was none.
    let connection = unsafe { CGSMainConnectionID() };
    let options = NSDictionary::<AnyObject, AnyObject>::new();
    // SAFETY: `+[CAContext contextWithCGSConnection:options:]` takes the number of a connection
    // and a dictionary, and returns a context, or nil.
    let context: Option<Retained<AnyObject>> =
        unsafe { msg_send![class, contextWithCGSConnection: connection, options: &*options] };
    let context = context.ok_or_else(|| {
        ViewError::Window(format!(
            "no context of Core Animation could be made on the connection {connection} to the \
             window server"
        ))
    })?;
    // SAFETY: `setLayer:` takes a layer; `contextId` returns an unsigned int.
    let () = unsafe { msg_send![&*context, setLayer: &*root] };
    let number: u32 = unsafe { msg_send![&*context, contextId] };
    if number == 0 {
        return Err(ViewError::Window(
            "the context of Core Animation has no number to be shown by".into(),
        ));
    }
    Ok((
        Tree {
            context: Some(context),
            drawn,
            laid: (rect, true),
        },
        number,
    ))
}

/// Have Core Animation match the colours of the drawn layer of `handle` to those of its screen
/// while its surface is configured in sRGB (`color_space`, as wgpu resolved it): wgpu leaves the
/// layer of a surface in sRGB without a colour space, and a `CAMetalLayer` without one sends its
/// values to the screen unmatched, too saturated on a screen of a wider gamut (Display P3). The
/// layer of any other colour space keeps the one that wgpu gave it (extended linear sRGB in HDR,
/// which is matched). Called on the drawer's thread after each configuration, before [`settle`]
/// sends what changed.
pub(crate) fn match_colours(handle: usize, color_space: Option<wgpu::SurfaceColorSpace>) {
    if handle == 0 || color_space != Some(wgpu::SurfaceColorSpace::Srgb) {
        return;
    }
    let layer = std::ptr::with_exposed_provenance::<CAMetalLayer>(handle);
    // SAFETY: `handle` is the drawn CAMetalLayer of the view's Native, which holds it while the
    // view lives, as the surface that was just configured on it does.
    let layer = unsafe { &*layer };
    autoreleasepool(|_| {
        // SAFETY: the name of a colour space, a constant of Core Graphics.
        let srgb = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
        layer.setColorspace(srgb.as_deref());
    });
}

/// Send what was changed on this thread outside a transaction of the view's (wgpu configuring
/// the drawn layer, on the drawer's thread) to the window server.
pub(crate) fn settle() {
    autoreleasepool(|_| CATransaction::flush());
}

/// The surface of the drawn layer, for the card to draw in.
pub(crate) fn create_surface(
    instance: &wgpu::Instance,
    handle: usize,
) -> Result<wgpu::Surface<'static>, String> {
    if handle == 0 {
        return Err("the view has no layer".into());
    }
    let layer = std::ptr::with_exposed_provenance_mut::<c_void>(handle);
    // SAFETY: `handle` is the drawn CAMetalLayer of the view's Native, which holds it while the
    // view lives; the surface retains it besides, for as long as it lives itself.
    unsafe { instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer)) }
        .map_err(|error| format!("the layer takes no surface: {error}"))
}
