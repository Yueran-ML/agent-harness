//! Play the picture of a media file in a view, in a window of its own: for checks by hand, and
//! for those of Task 19, without Electron.
//!
//! ```text
//! cargo run -p columbina-view --example view_file -- <file> [--seconds <N>] [--shot <file.bgra>]
//!     [--software]
//! ```
//!
//! A window opens, dark grey, of 1280 × 800 device pixels (on Windows with its frame, on macOS
//! its content alone, below its title bar), with the view in its content 24 pixels from each
//! side; it follows the window as the window is sized. The file is decoded with columbina-media
//! (on the graphics card where it can, unless `--software`) and each frame is presented at the
//! rate of the media, from the start again at its end. It ends when the window is closed, or
//! after `--seconds`; with `--shot`, the content of the window is captured as it is shown (on
//! Windows its client area, by `PrintWindow` with `PW_RENDERFULLCONTENT`; on macOS what is below
//! its title bar, as the window server composes it, once the window is on the screen), as raw
//! BGRA, its size printed, halfway through. What it did is printed at the end: the adapter, the
//! decoder, the frames presented and their rate.
//!
//! On macOS the view is laid over the content of the window by a `CALayerHost` of its context, as
//! the desktop lays it (`desktop/native/view-host`). `AppKit` wants the main thread, so the frames
//! are decoded and presented there, between the events of the window: while the window is being
//! sized, the picture stands still.
#![allow(unsafe_code)]

#[cfg(not(any(windows, target_os = "macos")))]
fn main() {
    eprintln!("view_file runs on Windows and macOS only");
}

#[cfg(target_os = "macos")]
fn main() {
    if let Err(message) = macos_main::run() {
        eprintln!("view_file: {message}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn main() {
    if let Err(message) = windows_main::run() {
        eprintln!("view_file: {message}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
mod windows_main {
    use std::path::PathBuf;
    use std::sync::{mpsc, Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use columbina_media::{Converter, Hardware, VideoDecoder};
    use columbina_view::{RawParent, Rect, View};
    use windows::core::w;
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, CreateSolidBrush, DeleteDC, DeleteObject, GetDC,
        ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW,
        PostMessageW, PostQuitMessage, RegisterClassExW, TranslateMessage, CW_USEDEFAULT, MSG,
        WINDOW_EX_STYLE, WM_CLOSE, WM_DESTROY, WM_SIZE, WNDCLASSEXW, WS_CLIPCHILDREN,
        WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };

    /// Space between the view and the sides of the window.
    const MARGIN: i32 = 24;

    /// What the window tells the player.
    enum Told {
        Sized(i32, i32),
        Closed,
    }

    static TELL: OnceLock<Mutex<mpsc::Sender<Told>>> = OnceLock::new();

    fn tell(told: Told) {
        if let Some(sender) = TELL.get() {
            let _ = sender.lock().unwrap().send(told);
        }
    }

    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            WM_SIZE => {
                #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
                let (width, height) = (
                    (lparam.0 & 0xFFFF) as i32,
                    ((lparam.0 >> 16) & 0xFFFF) as i32,
                );
                tell(Told::Sized(width, height));
                LRESULT(0)
            }
            WM_DESTROY => {
                tell(Told::Closed);
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
        }
    }

    fn view_rect(width: i32, height: i32) -> Rect {
        Rect {
            x: MARGIN,
            y: MARGIN,
            width: u32::try_from(width - 2 * MARGIN).unwrap_or(0),
            height: u32::try_from(height - 2 * MARGIN).unwrap_or(0),
        }
    }

    struct Options {
        file: PathBuf,
        seconds: Option<f64>,
        shot: Option<PathBuf>,
        hardware: Hardware,
    }

    fn options() -> Result<Options, String> {
        let mut args = std::env::args_os().skip(1);
        let mut file = None;
        let mut seconds = None;
        let mut shot = None;
        let mut hardware = Hardware::Auto;
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--seconds") => {
                    let value = args.next().and_then(|value| value.into_string().ok());
                    seconds = Some(
                        value
                            .and_then(|value| value.parse().ok())
                            .ok_or("--seconds needs a number")?,
                    );
                }
                Some("--shot") => {
                    shot = Some(PathBuf::from(args.next().ok_or("--shot needs a file")?));
                }
                Some("--software") => hardware = Hardware::Off,
                _ => file = Some(PathBuf::from(arg)),
            }
        }
        Ok(Options {
            file: file.ok_or("usage: view_file <file> [--seconds N] [--shot FILE] [--software]")?,
            seconds,
            shot,
            hardware,
        })
    }

    /// Open the window on a thread of its own, which serves it until it is closed.
    fn open_window() -> isize {
        let (made, making) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            let class = WNDCLASSEXW {
                cbSize: u32::try_from(std::mem::size_of::<WNDCLASSEXW>()).unwrap(),
                lpfnWndProc: Some(procedure),
                hInstance: instance.into(),
                hbrBackground: CreateSolidBrush(COLORREF(0x0030_3030)),
                lpszClassName: w!("ColumbinaViewFile"),
                ..WNDCLASSEXW::default()
            };
            RegisterClassExW(&raw const class);
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("ColumbinaViewFile"),
                w!("columbina view_file"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                1280,
                800,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .unwrap();
            made.send(window.0 as isize).unwrap();
            let mut message = MSG::default();
            while GetMessageW(&raw mut message, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
        });
        making.recv().unwrap()
    }

    fn client_size(window: isize) -> (i32, i32) {
        let mut rect = RECT::default();
        let _ = unsafe { GetClientRect(HWND(window as *mut _), &raw mut rect) };
        (rect.right - rect.left, rect.bottom - rect.top)
    }

    /// Capture the window as it is shown, with what the card drew in it, as raw BGRA.
    fn capture(window: isize, path: &PathBuf) -> Result<(i32, i32), String> {
        let (width, height) = client_size(window);
        unsafe {
            let screen = GetDC(None);
            let memory = CreateCompatibleDC(Some(screen));
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: u32::try_from(std::mem::size_of::<BITMAPINFOHEADER>()).unwrap(),
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..BITMAPINFOHEADER::default()
                },
                ..BITMAPINFO::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(
                Some(memory),
                &raw const info,
                DIB_RGB_COLORS,
                &raw mut bits,
                None,
                0,
            )
            .map_err(|error| error.to_string())?;
            let old = SelectObject(memory, bitmap.into());
            // The client area only (1), with what DirectX drew (2).
            let printed = PrintWindow(HWND(window as *mut _), memory, PRINT_WINDOW_FLAGS(1 | 2));
            let length = usize::try_from(width * height * 4).unwrap();
            let pixels = std::slice::from_raw_parts(bits.cast::<u8>(), length).to_vec();
            SelectObject(memory, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
            if !printed.as_bool() {
                return Err("PrintWindow failed".into());
            }
            std::fs::write(path, pixels).map_err(|error| error.to_string())?;
        }
        Ok((width, height))
    }

    #[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
    pub fn run() -> Result<(), String> {
        let options = options()?;
        columbina_view::prepare_process();
        let facts = columbina_media::probe(&options.file).map_err(|error| error.to_string())?;
        let video = facts.video.ok_or("the file has no picture")?;
        let rotation = video.rotation;
        let mut decoder = VideoDecoder::open(&options.file, options.hardware)
            .map_err(|error| error.to_string())?;
        let mut converter = Converter::new();
        let rate = decoder.rate();
        let frame_time = Duration::from_secs_f64(f64::from(rate.den) / f64::from(rate.num));

        let (told, telling) = mpsc::channel();
        TELL.set(Mutex::new(told)).ok();
        let window = open_window();
        let (width, height) = client_size(window);
        let gpu = columbina_compose::Gpu::new(columbina_compose::Preference::HighPerformance)
            .map_err(|error| error.to_string())?;
        let view = View::attach_reporting(
            RawParent::Windows(window),
            view_rect(width, height),
            gpu,
            Arc::new(|event| eprintln!("view: {event:?}")),
        )
        .map_err(|error| error.to_string())?;
        println!(
            "file {} ({}×{}, {}/{} frames a second, turned {rotation}); view drawn by {} with {}; \
             decoded with {}",
            options.file.display(),
            video.width,
            video.height,
            rate.num,
            rate.den,
            view.adapter(),
            view.backend(),
            decoder.path_used(),
        );

        let started = Instant::now();
        let mut next_at = started;
        let mut shown = 0_u64;
        let mut late = 0_u64;
        let mut shot_taken = options.shot.is_none();
        'playing: loop {
            while let Ok(told) = telling.try_recv() {
                match told {
                    Told::Sized(width, height) => view
                        .place(view_rect(width, height))
                        .map_err(|error| error.to_string())?,
                    Told::Closed => break 'playing,
                }
            }
            let elapsed = started.elapsed().as_secs_f64();
            if options.seconds.is_some_and(|seconds| elapsed >= seconds) {
                break;
            }
            if !shot_taken && elapsed >= options.seconds.unwrap_or(4.0) / 2.0 {
                shot_taken = true;
                if let Some(path) = &options.shot {
                    let (width, height) = capture(window, path)?;
                    println!("shot {} of {width}×{height}", path.display());
                }
            }
            // As the engine reads them: in the sampling of chroma of the file, saying their
            // matrix and range.
            let frame = match decoder.next_decoded().map_err(|error| error.to_string())? {
                Some(frame) => frame,
                None => decoder.decoded_at(0).map_err(|error| error.to_string())?,
            };
            let picture = converter
                .native(&frame)
                .map_err(|error| error.to_string())?;
            let now = Instant::now();
            if next_at > now {
                std::thread::sleep(next_at - now);
            } else if now - next_at > frame_time {
                late += 1;
                next_at = now;
            }
            view.present(Arc::new(picture), rotation);
            shown += 1;
            next_at += frame_time;
        }
        let elapsed = started.elapsed().as_secs_f64();
        // Let the last frames be drawn before they are counted.
        std::thread::sleep(Duration::from_millis(100));
        println!(
            "{shown} pictures presented in {elapsed:.2} s ({:.2} a second, {late} late); {} \
             frames drawn",
            shown as f64 / elapsed,
            view.presented(),
        );
        drop(view);
        let _ =
            unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod macos_main {
    use std::ffi::{c_char, c_void, CStr};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use columbina_media::{Converter, Hardware, VideoDecoder};
    use columbina_view::{RawParent, Rect, View};
    use objc2::msg_send;
    use objc2::rc::{autoreleasepool, Allocated, Retained};
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_core_foundation::{kCFRunLoopDefaultMode, CGPoint, CGRect, CGSize};
    use objc2_quartz_core::{CALayer, CATransaction, CATransform3D};

    /// Space between the view and the sides of the window, in pixels of the screen.
    const MARGIN: i32 = 24;

    /// The size of the content of the window, in pixels of the screen.
    const SIZE: (f64, f64) = (1280.0, 800.0);

    /// The dark grey of the window, that of Windows (`0x30` of each).
    const GREY: f64 = 48.0 / 255.0;

    // NSApplication, NSWindow and the others, looked up by name below.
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

    fn view_rect(width: i32, height: i32) -> Rect {
        Rect {
            x: MARGIN,
            y: MARGIN,
            width: u32::try_from(width - 2 * MARGIN).unwrap_or(0),
            height: u32::try_from(height - 2 * MARGIN).unwrap_or(0),
        }
    }

    struct Options {
        file: PathBuf,
        seconds: Option<f64>,
        shot: Option<PathBuf>,
        hardware: Hardware,
    }

    fn options() -> Result<Options, String> {
        let mut args = std::env::args_os().skip(1);
        let mut file = None;
        let mut seconds = None;
        let mut shot = None;
        let mut hardware = Hardware::Auto;
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--seconds") => {
                    let value = args.next().and_then(|value| value.into_string().ok());
                    seconds = Some(
                        value
                            .and_then(|value| value.parse().ok())
                            .ok_or("--seconds needs a number")?,
                    );
                }
                Some("--shot") => {
                    shot = Some(PathBuf::from(args.next().ok_or("--shot needs a file")?));
                }
                Some("--software") => hardware = Hardware::Off,
                _ => file = Some(PathBuf::from(arg)),
            }
        }
        Ok(Options {
            file: file.ok_or("usage: view_file <file> [--seconds N] [--shot FILE] [--software]")?,
            seconds,
            shot,
            hardware,
        })
    }

    /// The window, and what is laid over its content.
    struct AppWindow {
        app: Retained<AnyObject>,
        window: Retained<AnyObject>,
        content: Retained<AnyObject>,
        /// A layer over the whole content, its coordinates going down from its top left corner.
        cover: Retained<CALayer>,
        /// The host of the view's context, at that corner.
        host: Retained<CALayer>,
        /// The size of the content in pixels of the screen, and the backing scale factor (its
        /// bits), as last laid.
        laid: Option<(i32, i32, u64)>,
    }

    impl AppWindow {
        /// Open the window in front of the others, its content of [`SIZE`] on the main screen,
        /// with a host laid over it.
        fn open() -> AppWindow {
            // SAFETY: each message is sent to an object of its class, with the arguments that it
            // takes, on the main thread, as AppKit wants.
            unsafe {
                let app: Retained<AnyObject> =
                    msg_send![class(c"NSApplication"), sharedApplication];
                // A regular application: in the Dock, with its window in front.
                let _: bool = msg_send![&*app, setActivationPolicy: 0_isize];
                let () = msg_send![&*app, finishLaunching];
                let screen: Option<Retained<AnyObject>> = msg_send![class(c"NSScreen"), mainScreen];
                let scale: f64 =
                    screen.map_or(1.0, |screen| msg_send![&*screen, backingScaleFactor]);
                let size = CGSize::new(SIZE.0 / scale, SIZE.1 / scale);
                let window: Allocated<AnyObject> = msg_send![class(c"NSWindow"), alloc];
                // Titled, closable, miniaturizable and resizable, as an overlapped window.
                let window: Retained<AnyObject> = msg_send![
                    window,
                    initWithContentRect: CGRect::new(CGPoint::ZERO, size),
                    styleMask: 0b1111_usize,
                    backing: 2_usize,
                    defer: false
                ];
                let () = msg_send![&*window, setReleasedWhenClosed: false];
                let title: Retained<AnyObject> = msg_send![
                    class(c"NSString"),
                    stringWithUTF8String: c"columbina view_file".as_ptr()
                ];
                let () = msg_send![&*window, setTitle: &*title];
                let grey: Retained<AnyObject> = msg_send![
                    class(c"NSColor"),
                    colorWithSRGBRed: GREY,
                    green: GREY,
                    blue: GREY,
                    alpha: 1.0_f64
                ];
                let () = msg_send![&*window, setBackgroundColor: &*grey];
                let () = msg_send![&*window, center];
                let () = msg_send![&*window, makeKeyAndOrderFront: None::<&AnyObject>];
                let () = msg_send![&*app, activateIgnoringOtherApps: true];
                let content: Retained<AnyObject> = msg_send![&*window, contentView];
                let () = msg_send![&*content, setWantsLayer: true];
                let layer: Retained<CALayer> = msg_send![&*content, layer];
                let host: Retained<CALayer> = msg_send![class(c"CALayerHost"), new];
                let cover = CALayer::new();
                CATransaction::begin();
                CATransaction::setDisableActions(true);
                cover.setAnchorPoint(CGPoint::ZERO);
                cover.setPosition(CGPoint::ZERO);
                cover.setGeometryFlipped(true);
                host.setAnchorPoint(CGPoint::ZERO);
                host.setPosition(CGPoint::ZERO);
                cover.addSublayer(&host);
                layer.addSublayer(&cover);
                CATransaction::commit();
                AppWindow {
                    app,
                    window,
                    content,
                    cover,
                    host,
                    laid: None,
                }
            }
        }

        /// Whether the window is still there: not closed (it may be in the Dock, or hidden with
        /// the application).
        fn is_open(&self) -> bool {
            // SAFETY: messages that every window and the application take, on the main thread.
            unsafe {
                let docked: bool = msg_send![&*self.window, isMiniaturized];
                let hidden: bool = msg_send![&*self.app, isHidden];
                self.is_on_screen() || docked || hidden
            }
        }

        /// Whether the window is on the screen, where the window server composes it.
        fn is_on_screen(&self) -> bool {
            // SAFETY: a message that every window takes, on the main thread.
            unsafe { msg_send![&*self.window, isVisible] }
        }

        /// Lay the cover over the whole content and scale the host so that a unit of the view's
        /// is a pixel of the screen, where the size of the content or the scale of its screen
        /// changed since: the size of the content in pixels of the screen then.
        fn lay(&mut self) -> Option<(i32, i32)> {
            // SAFETY: messages that a view and a window take, on the main thread.
            let (frame, scale): (CGRect, f64) = unsafe {
                (
                    msg_send![&*self.content, frame],
                    msg_send![&*self.window, backingScaleFactor],
                )
            };
            #[allow(clippy::cast_possible_truncation, reason = "pixels of a window")]
            let pixels = |points: f64| (points * scale).round() as i32;
            let (width, height) = (pixels(frame.size.width), pixels(frame.size.height));
            let laid = (width, height, scale.to_bits());
            if self.laid == Some(laid) {
                return None;
            }
            self.laid = Some(laid);
            CATransaction::begin();
            CATransaction::setDisableActions(true);
            self.cover.setBounds(CGRect::new(CGPoint::ZERO, frame.size));
            self.host
                .setTransform(CATransform3D::new_scale(1.0 / scale, 1.0 / scale, 1.0));
            CATransaction::commit();
            Some((width, height))
        }

        /// Show the context numbered `context` in the host.
        fn host(&self, context: u32) {
            CATransaction::begin();
            CATransaction::setDisableActions(true);
            // SAFETY: a CALayerHost takes the number of a context.
            let () = unsafe { msg_send![&*self.host, setContextId: context] };
            CATransaction::commit();
        }

        /// Let `AppKit` do what is done to the window until `until`: each event of it is handled
        /// as it comes, and the first that comes once `until` is past is the last.
        fn handle_until(&self, until: Instant) {
            // SAFETY: a constant of CoreFoundation, read; the mode of the run loop that AppKit
            // knows as `NSDefaultRunLoopMode`, the same string.
            let mode = unsafe { kCFRunLoopDefaultMode }.map_or(std::ptr::null(), |mode| {
                std::ptr::from_ref(mode).cast::<AnyObject>()
            });
            loop {
                let handled = autoreleasepool(|_| {
                    let wait = until
                        .saturating_duration_since(Instant::now())
                        .as_secs_f64();
                    // SAFETY: messages that the application and the class of dates take, with
                    // the arguments that they take, on the main thread.
                    unsafe {
                        let date: Retained<AnyObject> =
                            msg_send![class(c"NSDate"), dateWithTimeIntervalSinceNow: wait];
                        let event: Option<Retained<AnyObject>> = msg_send![
                            &*self.app,
                            nextEventMatchingMask: u64::MAX,
                            untilDate: &*date,
                            inMode: mode,
                            dequeue: true
                        ];
                        let Some(event) = event else {
                            return false;
                        };
                        let () = msg_send![&*self.app, sendEvent: &*event];
                        true
                    }
                });
                if !handled || Instant::now() >= until {
                    return;
                }
            }
        }

        /// Capture the content of the window as the window server composes it, as raw BGRA:
        /// the rows of the window below its title bar. Its size in pixels.
        fn capture(&self, path: &Path) -> Result<(usize, usize), String> {
            let (content_width, content_height, _) = self.laid.ok_or("the window is not laid")?;
            let content_width = usize::try_from(content_width).unwrap_or(0);
            let content_height = usize::try_from(content_height).unwrap_or(0);
            // SAFETY: a message that every window takes.
            let number: isize = unsafe { msg_send![&*self.window, windowNumber] };
            let number = u32::try_from(number).map_err(|error| error.to_string())?;
            // SAFETY: a symbol of the system looked up by its name, of the type it has.
            let list = unsafe {
                let symbol = dlsym(
                    std::ptr::without_provenance_mut(EVERY_IMAGE.cast_unsigned()),
                    c"CGWindowListCreateImage".as_ptr(),
                );
                if symbol.is_null() {
                    return Err("there is no CGWindowListCreateImage".into());
                }
                std::mem::transmute::<*mut c_void, ListImage>(symbol)
            };
            let null = CGRect::new(CGPoint::new(f64::INFINITY, f64::INFINITY), CGSize::ZERO);
            // The window alone (kCGWindowListOptionIncludingWindow), without its shadow
            // (kCGWindowImageBoundsIgnoreFraming).
            // SAFETY: it takes a rectangle, two options and the number of a window, and returns
            // an image, or null, which is released below.
            let image = unsafe { list(null, 1 << 3, number, 1) };
            if image.is_null() {
                return Err("the window server gave no image of the window".into());
            }
            // SAFETY: the image is alive until it is released at the end; its data is copied.
            let (width, height, row, info, bytes) = unsafe {
                let width = CGImageGetWidth(image);
                let height = CGImageGetHeight(image);
                let row = CGImageGetBytesPerRow(image);
                let bits = CGImageGetBitsPerPixel(image);
                let info = CGImageGetBitmapInfo(image);
                let data = CGDataProviderCopyData(CGImageGetDataProvider(image));
                let length = usize::try_from(CFDataGetLength(data)).unwrap_or(0);
                let bytes = std::slice::from_raw_parts(CFDataGetBytePtr(data), length).to_vec();
                CFRelease(data);
                CFRelease(image);
                if bits != 32 {
                    return Err(format!("the image of the window has {bits} bits a pixel"));
                }
                (width, height, row, info, bytes)
            };
            // kCGBitmapByteOrder32Little, and whether alpha comes first (PremultipliedFirst,
            // First, NoneSkipFirst) or last: where blue, green, red and alpha are in a pixel.
            let little = info & 0x7000 == 0x2000;
            let first = matches!(info & 0x1F, 2 | 4 | 6);
            let order: [usize; 4] = match (little, first) {
                (true, true) => [0, 1, 2, 3],
                (true, false) => [1, 2, 3, 0],
                (false, true) => [3, 2, 1, 0],
                (false, false) => [2, 1, 0, 3],
            };
            let (shot_width, shot_height) = (content_width.min(width), content_height.min(height));
            let top = height - shot_height;
            let mut bgra = Vec::with_capacity(shot_width * shot_height * 4);
            for y in top..height {
                for x in 0..shot_width {
                    let pixel = &bytes[y * row + x * 4..][..4];
                    bgra.extend(order.map(|at| pixel[at]));
                }
            }
            std::fs::write(path, bgra).map_err(|error| error.to_string())?;
            Ok((shot_width, shot_height))
        }

        /// Close the window, and let `AppKit` take it away.
        fn close(&self) {
            // SAFETY: a message that every window takes, on the main thread.
            let () = unsafe { msg_send![&*self.window, close] };
            self.handle_until(Instant::now() + Duration::from_millis(100));
        }
    }

    #[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
    pub fn run() -> Result<(), String> {
        let options = options()?;
        columbina_view::prepare_process();
        let facts = columbina_media::probe(&options.file).map_err(|error| error.to_string())?;
        let video = facts.video.ok_or("the file has no picture")?;
        let rotation = video.rotation;
        let mut decoder = VideoDecoder::open(&options.file, options.hardware)
            .map_err(|error| error.to_string())?;
        let mut converter = Converter::new();
        let rate = decoder.rate();
        let frame_time = Duration::from_secs_f64(f64::from(rate.den) / f64::from(rate.num));

        let mut window = AppWindow::open();
        let (width, height) = window.lay().ok_or("the window is not laid")?;
        let gpu = columbina_compose::Gpu::new(columbina_compose::Preference::HighPerformance)
            .map_err(|error| error.to_string())?;
        let view = View::attach_reporting(
            RawParent::MacOS(Retained::as_ptr(&window.content).addr()),
            view_rect(width, height),
            gpu,
            Arc::new(|event| eprintln!("view: {event:?}")),
        )
        .map_err(|error| error.to_string())?;
        window.host(view.ca_context().ok_or("the view has no context to show")?);
        println!(
            "file {} ({}×{}, {}/{} frames a second, turned {rotation}); view drawn by {} with {}; \
             decoded with {}",
            options.file.display(),
            video.width,
            video.height,
            rate.num,
            rate.den,
            view.adapter(),
            view.backend(),
            decoder.path_used(),
        );

        let started = Instant::now();
        let mut next_at = started;
        let mut shown = 0_u64;
        let mut late = 0_u64;
        let mut shot_taken = options.shot.is_none();
        while window.is_open() {
            if let Some((width, height)) = window.lay() {
                view.place(view_rect(width, height))
                    .map_err(|error| error.to_string())?;
            }
            let elapsed = started.elapsed().as_secs_f64();
            if options.seconds.is_some_and(|seconds| elapsed >= seconds) {
                break;
            }
            // Of the window on the screen: one in the Dock or hidden is composed by nobody.
            if !shot_taken
                && elapsed >= options.seconds.unwrap_or(4.0) / 2.0
                && window.is_on_screen()
            {
                shot_taken = true;
                if let Some(path) = &options.shot {
                    let (width, height) = window.capture(path)?;
                    println!("shot {} of {width}×{height}", path.display());
                }
            }
            // As the engine reads them: in the sampling of chroma of the file, saying their
            // matrix and range.
            let frame = match decoder.next_decoded().map_err(|error| error.to_string())? {
                Some(frame) => frame,
                None => decoder.decoded_at(0).map_err(|error| error.to_string())?,
            };
            let picture = converter
                .native(&frame)
                .map_err(|error| error.to_string())?;
            let now = Instant::now();
            if now.saturating_duration_since(next_at) > frame_time {
                late += 1;
                next_at = now;
            }
            // The events of the window, until it is time for the frame.
            window.handle_until(next_at);
            view.present(Arc::new(picture), rotation);
            shown += 1;
            next_at += frame_time;
        }
        let elapsed = started.elapsed().as_secs_f64();
        // Let the last frames be drawn before they are counted.
        window.handle_until(Instant::now() + Duration::from_millis(100));
        println!(
            "{shown} pictures presented in {elapsed:.2} s ({:.2} a second, {late} late); {} \
             frames drawn",
            shown as f64 / elapsed,
            view.presented(),
        );
        drop(view);
        window.close();
        Ok(())
    }
}
