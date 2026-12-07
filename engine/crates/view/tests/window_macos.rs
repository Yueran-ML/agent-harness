//! A view on macOS shown as the desktop shows it: a window of this process lays a `CALayerHost`
//! of the view's context at the top left corner of its content, its coordinates going down,
//! scaled by the inverse of the window's backing scale factor (as `desktop/native/view-host` does
//! in Electron's window), and what the window shows is read back as the window server composes
//! it. The view is black at first; its picture is drawn one pixel of the screen for each of its
//! own, from the pixel of the window that the page measured; it follows `place`, is hidden by
//! `show`, and leaves nothing once it is dropped.
//!
//! The host is of this process here, where the desktop's is of another: the window server finds
//! the context by its number either way. A window of this process is read back without the right
//! to record the screen; one of another process would need it, and would be read without the
//! layers of any process but its own.
//!
//! It puts a window on the screen for a few seconds, so it runs only when asked, as the tests of
//! the window of Windows do:
//!
//! ```text
//! cargo test -p columbina-view --test window_macos -- --ignored
//! ```
//!
//! `AppKit` is used on the main thread alone, which the harness of the tests keeps for itself: so
//! this test has a `main` of its own (`harness = false`).

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    let asked = std::env::args().any(|arg| arg == "--ignored" || arg == "--include-ignored");
    if !asked {
        println!("window_macos: ignored: needs a desktop that can be seen: run with --ignored");
        return;
    }
    host::a_hosted_view_draws_pixel_for_pixel_where_it_is_laid_and_hides();
    println!("window_macos: a_hosted_view_draws_pixel_for_pixel_where_it_is_laid_and_hides ... ok");
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod host {
    use std::ffi::{c_char, c_void, CStr};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use columbina_view::{NativePicture, Picture, RawParent, Rect, View};
    use objc2::msg_send;
    use objc2::rc::{Allocated, Retained};
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_core_foundation::{kCFRunLoopDefaultMode, CFRunLoop, CGPoint, CGRect, CGSize};
    use objc2_quartz_core::{CALayer, CATransaction, CATransform3D};

    /// How long anything that should be seen soon is waited for.
    const WAIT: Duration = Duration::from_secs(5);

    /// The window, in points: borderless, so that what is read back is its content alone.
    const FRAME: CGRect = CGRect::new(CGPoint::new(260.0, 260.0), CGSize::new(360.0, 240.0));

    const BLACK: [u8; 3] = [0, 0, 0];
    const WHITE: [u8; 3] = [255, 255, 255];

    // NSApplication and NSWindow, looked up by name below.
    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: *const c_void);
        fn CFDataGetLength(data: *const c_void) -> isize;
        fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGImageGetWidth(image: *const c_void) -> usize;
        fn CGImageGetHeight(image: *const c_void) -> usize;
        fn CGImageGetBytesPerRow(image: *const c_void) -> usize;
        fn CGImageGetBitsPerPixel(image: *const c_void) -> usize;
        fn CGImageGetBitmapInfo(image: *const c_void) -> u32;
        fn CGImageGetDataProvider(image: *const c_void) -> *const c_void;
        fn CGDataProviderCopyData(provider: *const c_void) -> *const c_void;
    }

    extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    /// `RTLD_DEFAULT` of macOS: every image of the process.
    const EVERY_IMAGE: isize = -2;

    /// `CGWindowListCreateImage`, which the SDK no longer declares but the system still has.
    type ListImage = unsafe extern "C" fn(CGRect, u32, u32, u32) -> *const c_void;

    fn class(name: &CStr) -> &'static AnyClass {
        AnyClass::get(name).unwrap_or_else(|| panic!("no class {name:?}"))
    }

    /// Let the main thread do what is waiting: the window drawn, the layers committed.
    fn pump(seconds: f64) {
        // SAFETY: a constant of CoreFoundation, read.
        let mode = unsafe { kCFRunLoopDefaultMode };
        CFRunLoop::run_in_mode(mode, seconds, false);
    }

    /// What the window showed, as the window server composed it, in pixels of the screen.
    struct Shot {
        width: usize,
        height: usize,
        row: usize,
        bytes: Vec<u8>,
        /// Where red, green and blue are in a pixel of four bytes.
        order: [usize; 3],
    }

    impl Shot {
        fn of(window: u32) -> Shot {
            // SAFETY: a symbol of the system looked up by its name, of the type it has.
            let list = unsafe {
                let symbol = dlsym(
                    std::ptr::without_provenance_mut(EVERY_IMAGE.cast_unsigned()),
                    c"CGWindowListCreateImage".as_ptr(),
                );
                assert!(!symbol.is_null(), "no CGWindowListCreateImage");
                std::mem::transmute::<*mut c_void, ListImage>(symbol)
            };
            let null = CGRect::new(CGPoint::new(f64::INFINITY, f64::INFINITY), CGSize::ZERO);
            // The window alone (kCGWindowListOptionIncludingWindow), without its shadow
            // (kCGWindowImageBoundsIgnoreFraming).
            // SAFETY: it takes a rectangle, two options and the number of a window, and returns
            // an image, or null, which is released below.
            let image = unsafe { list(null, 1 << 3, window, 1) };
            assert!(!image.is_null(), "no image of the window");
            // SAFETY: the image is alive until it is released at the end; its data is copied.
            unsafe {
                let width = CGImageGetWidth(image);
                let height = CGImageGetHeight(image);
                let row = CGImageGetBytesPerRow(image);
                assert_eq!(CGImageGetBitsPerPixel(image), 32);
                let info = CGImageGetBitmapInfo(image);
                let data = CGDataProviderCopyData(CGImageGetDataProvider(image));
                let length = usize::try_from(CFDataGetLength(data)).unwrap();
                let bytes = std::slice::from_raw_parts(CFDataGetBytePtr(data), length).to_vec();
                CFRelease(data);
                CFRelease(image);
                // kCGBitmapByteOrder32Little, and whether alpha comes first (PremultipliedFirst,
                // First, NoneSkipFirst) or last.
                let little = info & 0x7000 == 0x2000;
                let first = matches!(info & 0x1F, 2 | 4 | 6);
                let order = match (little, first) {
                    (true, true) => [2, 1, 0],
                    (true, false) => [3, 2, 1],
                    (false, true) => [1, 2, 3],
                    (false, false) => [0, 1, 2],
                };
                Shot {
                    width,
                    height,
                    row,
                    bytes,
                    order,
                }
            }
        }

        /// The pixel at `(x, y)` from the top left corner of the content, in pixels of the screen.
        fn at(&self, x: i32, y: i32) -> [u8; 3] {
            let (x, y) = (usize::try_from(x).unwrap(), usize::try_from(y).unwrap());
            assert!(
                x < self.width && y < self.height,
                "({x}, {y}) is out of the window"
            );
            let pixel = &self.bytes[y * self.row + x * 4..][..4];
            self.order.map(|at| pixel[at])
        }
    }

    fn near(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
    }

    /// Read the window back until `seen` holds of it, letting the main thread work between.
    fn until(what: &str, window: u32, seen: impl Fn(&Shot) -> Result<(), String>) {
        let deadline = Instant::now() + WAIT;
        loop {
            pump(0.05);
            let shot = Shot::of(window);
            match seen(&shot) {
                Ok(()) => return,
                Err(why) if Instant::now() >= deadline => panic!("not {what}: {why}"),
                Err(_) => {}
            }
        }
    }

    /// Whether each of `points` shows its colour.
    fn shows(shot: &Shot, points: &[((i32, i32), [u8; 3])]) -> Result<(), String> {
        for &((x, y), wanted) in points {
            let got = shot.at(x, y);
            if !near(got, wanted) {
                return Err(format!("({x}, {y}) is {got:?}, not {wanted:?}"));
            }
        }
        Ok(())
    }

    /// A picture of columns of a pixel each, black and white in turn from black, of BT.709 of
    /// limited range: black and white are the same in every space of colour, so that only where
    /// its pixels land is read.
    fn stripes(width: u32, height: u32) -> Arc<NativePicture> {
        let stride = (width as usize).next_multiple_of(64);
        let rows = height as usize;
        let mut luma = vec![16; stride * rows];
        for row in luma.chunks_mut(stride) {
            for (x, code) in row.iter_mut().enumerate() {
                *code = if x % 2 == 0 { 16 } else { 235 };
            }
        }
        Arc::new(columbina_compose::yuv::native_of(Picture {
            frame: 0,
            width,
            height,
            bits: 8,
            luma,
            chroma: vec![128; stride * rows.div_ceil(2)],
            luma_stride: stride,
            chroma_stride: stride,
        }))
    }

    /// What a view at `rect` shows of the stripes, and the window about it.
    fn striped_at(rect: Rect, background: [u8; 3]) -> Vec<((i32, i32), [u8; 3])> {
        let middle = rect.y + i32::try_from(rect.height / 2).unwrap();
        let bottom = rect.y + i32::try_from(rect.height).unwrap() - 1;
        let right = rect.x + i32::try_from(rect.width).unwrap() - 1;
        let mut points: Vec<_> = (0..8)
            .map(|column| {
                (
                    (rect.x + column, middle),
                    if column % 2 == 0 { BLACK } else { WHITE },
                )
            })
            .collect();
        points.extend([
            // Its corners: the first column black, the last white (an even width).
            ((rect.x, rect.y), BLACK),
            ((right, bottom), WHITE),
            // The window about it.
            ((rect.x - 1, middle), background),
            ((rect.x, rect.y - 1), background),
            ((right + 1, middle), background),
            ((rect.x, bottom + 1), background),
        ]);
        points
    }

    /// A borderless window of this process in front of the others, its content backed by a
    /// layer, on green: the window, its content view, its backing scale factor and its number.
    fn open_window() -> (Retained<AnyObject>, Retained<AnyObject>, f64, u32) {
        // SAFETY: each message below is sent to an object of its class, with the arguments
        // that it takes, on the main thread, as AppKit wants.
        unsafe {
            let app: Retained<AnyObject> = msg_send![class(c"NSApplication"), sharedApplication];
            // An accessory: no icon in the Dock, no menu.
            let _: bool = msg_send![&*app, setActivationPolicy: 1_isize];
            let () = msg_send![&*app, finishLaunching];
            let window: Allocated<AnyObject> = msg_send![class(c"NSWindow"), alloc];
            let window: Retained<AnyObject> = msg_send![
                window,
                initWithContentRect: FRAME,
                styleMask: 0_usize,
                backing: 2_usize,
                defer: false
            ];
            let () = msg_send![&*window, setReleasedWhenClosed: false];
            let green: Retained<AnyObject> = msg_send![
                class(c"NSColor"),
                colorWithSRGBRed: 0.1_f64,
                green: 0.6_f64,
                blue: 0.25_f64,
                alpha: 1.0_f64
            ];
            let () = msg_send![&*window, setBackgroundColor: &*green];
            let () = msg_send![&*window, orderFrontRegardless];
            let view: Retained<AnyObject> = msg_send![&*window, contentView];
            let () = msg_send![&*view, setWantsLayer: true];
            let scale: f64 = msg_send![&*window, backingScaleFactor];
            let number: isize = msg_send![&*window, windowNumber];
            (window, view, scale, u32::try_from(number).unwrap())
        }
    }

    /// Lay over the content of the window what the desktop lays over its page: a layer that
    /// covers it from its top left corner, its coordinates going down, and in it a host of the
    /// context numbered `hosted`, at that corner, scaled so that a unit of the engine's is a pixel
    /// of the screen.
    fn host_over(view: &AnyObject, scale: f64, hosted: u32) {
        // SAFETY: the content view is backed by a layer (open_window), which it has.
        let layer: Retained<CALayer> = unsafe { msg_send![view, layer] };
        // SAFETY: a CALayerHost is a layer, made by `new`.
        let host: Retained<CALayer> = unsafe { msg_send![class(c"CALayerHost"), new] };
        CATransaction::begin();
        let cover = CALayer::new();
        cover.setAnchorPoint(CGPoint::ZERO);
        cover.setPosition(CGPoint::ZERO);
        cover.setBounds(CGRect::new(CGPoint::ZERO, FRAME.size));
        cover.setGeometryFlipped(true);
        // SAFETY: a CALayerHost takes the number of a context.
        let () = unsafe { msg_send![&*host, setContextId: hosted] };
        host.setAnchorPoint(CGPoint::ZERO);
        host.setPosition(CGPoint::ZERO);
        host.setTransform(CATransform3D::new_scale(1.0 / scale, 1.0 / scale, 1.0));
        cover.addSublayer(&host);
        layer.addSublayer(&cover);
        CATransaction::commit();
    }

    pub(crate) fn a_hosted_view_draws_pixel_for_pixel_where_it_is_laid_and_hides() {
        let Some(gpu) = columbina_compose::gpu_for_tests() else {
            return;
        };
        let (window, view_of_window, scale, number) = open_window();
        pump(0.3);
        let background = Shot::of(number).at(4, 4);

        let rect = Rect {
            x: 40,
            y: 30,
            width: 200,
            height: 120,
        };
        let parent = RawParent::MacOS(Retained::as_ptr(&view_of_window).addr());
        let view = View::attach_with_hdr(parent, rect, gpu, Arc::new(|_| {}), false)
            .expect("a view, on a desktop");
        host_over(
            &view_of_window,
            scale,
            view.ca_context().expect("a context to host"),
        );

        // Black at first, over its rectangle alone.
        let middle = (rect.x + 100, rect.y + 60);
        until("black at first", number, |shot| {
            shows(
                shot,
                &[
                    (middle, BLACK),
                    ((rect.x, rect.y), BLACK),
                    ((rect.x - 1, rect.y), background),
                    ((rect.x, rect.y - 1), background),
                ],
            )
        });
        // A picture of its size, drawn a pixel of the screen for each of its own: columns of a
        // pixel stay columns of a pixel, from the pixel that the page measured.
        view.present(stripes(rect.width, rect.height), 0);
        until("drawn pixel for pixel", number, |shot| {
            shows(shot, &striped_at(rect, background))
        });
        // Moved and sized again: drawn there, and the window shows where it was.
        let moved = Rect {
            x: 300,
            y: 200,
            width: 240,
            height: 160,
        };
        view.place(moved).unwrap();
        view.present(stripes(moved.width, moved.height), 0);
        until("moved", number, |shot| {
            let mut points = striped_at(moved, background);
            points.push((middle, background));
            shows(shot, &points)
        });
        // Hidden while something of the page lies over it, and shown again.
        let centre = (moved.x + 120, moved.y + 80);
        view.show(false).unwrap();
        until("hidden", number, |shot| {
            shows(shot, &[(centre, background)])
        });
        view.show(true).unwrap();
        until("shown again", number, |shot| {
            shows(shot, &striped_at(moved, background))
        });
        // Dropped: its context is emptied, and the host shows nothing.
        drop(view);
        until("gone with the view", number, |shot| {
            shows(
                shot,
                &[(centre, background), ((moved.x, moved.y), background)],
            )
        });
        // SAFETY: the window is this thread's own.
        let () = unsafe { msg_send![&*window, close] };
        pump(0.1);
    }
}
