//! The view on macOS, without a window: its layer, in a context of Core Animation of its own, is
//! laid in device pixels where the view is asked to be, moved, hidden while the page wants it
//! hidden and while a frame hangs, drawn in, and declared in the colour space of what is drawn
//! (sRGB in SDR, extended linear sRGB in HDR); what the page tells of the pointer over it is
//! reported on its picture while it takes the pointer. That a host shows it as it is laid is checked by
//! `window_macos.rs`, which needs a desktop that can be seen.
//!
//! What the tests of the window of Windows ask of navigation, of the viewport and of a new device
//! (`window/viewport.rs`, `window/overlay.rs`, and the two views of one card of `window.rs`) is
//! asked here too, of the presentation that the view tells (`layer_macos/viewport.rs`,
//! `layer_macos/overlay.rs`): none of it reads a pixel, so it needs no window.
//!
//! A context is made on the connection of the process to the window server: a session without
//! one (no one logged in at the screen) skips these tests, unless
//! `COLUMBINA_REQUIRE_WINDOW_SERVER` is 1.
#![cfg(target_os = "macos")]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use columbina_view::{
    Button, Content, Cursor, Edr, Event, Gpu, HdrTransfer, Input, NativePicture, Output, Picture,
    PointerKind, RawParent, Rect, Report, View, ViewError,
};

#[path = "layer_macos/overlay.rs"]
mod overlay;
#[path = "layer_macos/viewport.rs"]
mod viewport;

/// How long anything that should happen soon is waited for: long enough for a frame that hangs
/// for 1.8 s on purpose and for the frame after it on a machine that is busy. A wait ends as soon
/// as what it waits for happens, so a test that passes takes no longer for it.
const WAIT: Duration = Duration::from_secs(10);

/// The handle that the desktop sends as the parent: an `NSView *` of its own process, which the
/// engine never touches.
const PARENT: RawParent = RawParent::MacOS(0x6000_0000_1000);

/// A view kept to SDR, or none where there is no card or no window server to make it with.
fn attach(rect: Rect, report: Report) -> Option<(View, Arc<Gpu>)> {
    attach_allowed(rect, report, false)
}

/// A view allowed HDR or not, or none where there is no card or no window server.
fn attach_allowed(rect: Rect, report: Report, hdr: bool) -> Option<(View, Arc<Gpu>)> {
    let gpu = columbina_compose::gpu_for_tests()?;
    match View::attach_with_hdr(PARENT, rect, Arc::clone(&gpu), report, hdr) {
        Ok(view) => Some((view, gpu)),
        Err(ViewError::Window(message))
            if std::env::var("COLUMBINA_REQUIRE_WINDOW_SERVER").as_deref() != Ok("1") =>
        {
            eprintln!("skipped: no context of Core Animation: {message}");
            None
        }
        Err(error) => panic!("the view could not be made: {error}"),
    }
}

fn quiet() -> Report {
    Arc::new(|_| {})
}

/// What the view reported, kept.
fn recorded() -> (Arc<Mutex<Vec<Event>>>, Report) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let report: Report = {
        let events = Arc::clone(&events);
        Arc::new(move |event| events.lock().unwrap().push(event))
    };
    (events, report)
}

/// Wait until `done`, for at most [`WAIT`].
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "not {what} within {WAIT:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A picture of one colour, of BT.709 of limited range.
fn solid(width: u32, height: u32, codes: [u8; 3]) -> Arc<NativePicture> {
    let [y, cb, cr] = codes;
    let stride = (width as usize).next_multiple_of(64);
    let rows = height as usize;
    let mut chroma = vec![0; stride * rows.div_ceil(2)];
    for pair in chroma.as_chunks_mut::<2>().0 {
        *pair = [cb, cr];
    }
    Arc::new(columbina_compose::yuv::native_of(Picture {
        frame: 0,
        width,
        height,
        bits: 8,
        luma: vec![y; stride * rows],
        chroma,
        luma_stride: stride,
        chroma_stride: stride,
    }))
}

const RECT: Rect = Rect {
    x: 40,
    y: 30,
    width: 320,
    height: 180,
};

#[test]
fn a_view_is_a_layer_of_its_own_context_laid_where_it_is_asked_to_be() {
    let Some((view, _gpu)) = attach(RECT, quiet()) else {
        return;
    };
    assert_eq!(view.backend(), "Metal");
    let context = view.ca_context().expect("a context to host");
    assert_ne!(context, 0);
    // Laid at its rectangle, in device pixels, seen, as the page asked.
    assert_eq!(view.laid(), Some((RECT, true)));

    // Moved and sized at once by the engine: the desktop is not asked.
    let moved = Rect {
        x: -12,
        y: 400,
        width: 641,
        height: 361,
    };
    view.place(moved).unwrap();
    assert_eq!(view.laid(), Some((moved, true)));
    // Hidden while something of the page lies over the viewer, and shown again where it was.
    view.show(false).unwrap();
    assert_eq!(view.laid(), Some((moved, false)));
    view.show(true).unwrap();
    assert_eq!(view.laid(), Some((moved, true)));
    // A view of no pixels is laid as nothing.
    let empty = Rect {
        x: 5,
        y: 6,
        width: 0,
        height: 0,
    };
    view.place(empty).unwrap();
    assert_eq!(view.laid(), Some((empty, true)));

    // Another view is a context of its own, as the desktop hosts one for each monitor.
    let Some((other, _)) = attach(RECT, quiet()) else {
        return;
    };
    assert_ne!(other.ca_context(), Some(context));
    drop(other);
    // The first is not touched by the end of the other.
    assert_eq!(view.laid(), Some((empty, true)));
    drop(view);
}

#[test]
fn a_view_draws_its_pictures_into_its_layer_at_its_size() {
    let Some((view, _gpu)) = attach(RECT, quiet()) else {
        return;
    };
    // Black at first, as on Windows: a frame of nothing.
    until("drawn black", || view.presented() >= 1);
    view.present_tagged(solid(640, 360, [120, 80, 190]), 0, 7);
    until("the picture presented", || {
        view.presentation()
            .is_some_and(|shown| shown.tag == Some(7))
    });
    let map = view.presentation().and_then(|shown| shown.map).unwrap();
    assert_eq!(map.surface, (RECT.width, RECT.height));
    assert_eq!(map.picture, (640, 360));

    // Drawn again at its new size once it is moved.
    let larger = Rect {
        width: 400,
        height: 300,
        ..RECT
    };
    view.place(larger).unwrap();
    until("drawn at the new size", || {
        view.presentation()
            .and_then(|shown| shown.map)
            .is_some_and(|map| map.surface == (400, 300))
    });
    // A hidden view draws nothing, and draws the newest picture once it is shown again.
    view.show(false).unwrap();
    let presented = view.presented();
    view.present_tagged(solid(64, 48, [180, 60, 140]), 0, 8);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(view.presented(), presented);
    view.show(true).unwrap();
    until("the newest picture drawn once shown", || {
        view.presentation()
            .is_some_and(|shown| shown.tag == Some(8))
    });
}

#[test]
fn a_frame_that_hangs_hides_the_layer_until_it_returns() {
    let (events, report) = recorded();
    let Some((view, _gpu)) = attach(RECT, report) else {
        return;
    };
    let said = |what: &str| {
        events
            .lock()
            .unwrap()
            .iter()
            .any(|event| format!("{event:?}").starts_with(what))
    };
    view.present_tagged(solid(64, 48, [120, 80, 190]), 0, 1);
    until("the first picture", || {
        view.presentation()
            .is_some_and(|shown| shown.tag == Some(1))
    });
    // The next frame hangs for 1.8 s: past 1 s the layer is hidden, so that the page shows.
    view.stall_for(Duration::from_millis(1800));
    view.present_tagged(solid(64, 48, [180, 60, 140]), 0, 2);
    until("stalled", || said("Stalled"));
    until("hidden while it hangs", || {
        view.laid() == Some((RECT, false))
    });
    // Shown again, as the page would after an overlay, while it still hangs: it stays hidden.
    view.show(false).unwrap();
    view.show(true).unwrap();
    assert_eq!(view.laid(), Some((RECT, false)));
    // Once the frame returns, it is seen, with the picture of that frame.
    until("recovered", || said("Recovered"));
    until("seen again", || view.laid() == Some((RECT, true)));
    until("the picture of the frame that hung", || {
        view.presentation()
            .is_some_and(|shown| shown.tag == Some(2))
    });
}

#[test]
fn what_the_page_tells_of_the_pointer_is_reported_on_the_picture_while_the_view_takes_it() {
    use PointerKind::{Down, Move, Up};
    let (events, report) = recorded();
    let Some((view, _gpu)) = attach(RECT, report) else {
        return;
    };
    // 1280 × 720 in 320 × 180: a pixel of the view is four of the picture, and no bars.
    view.present_tagged(solid(1280, 720, [120, 80, 190]), 0, 3);
    until("the picture presented", || {
        view.presentation()
            .is_some_and(|shown| shown.tag == Some(3))
    });
    let pointers = || {
        events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                Event::Pointer(pointer) => Some(*pointer),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let press = Input {
        kind: Down,
        button: Some(Button::Left),
        buttons: 1,
        window: (10, 20),
        delta: 0,
        clicks: 1,
        shift: true,
        ctrl: false,
        alt: false,
        pen: None,
    };
    // Passed over while the view does not take the pointer.
    assert_eq!(view.input(&press), Ok(false));
    assert_eq!(pointers(), []);
    assert_eq!(view.held_buttons(), None);

    view.take_pointer(Some(Cursor::Crosshair)).unwrap();
    assert_eq!(view.input(&press), Ok(true));
    let down = pointers()[0];
    assert_eq!(
        (down.kind, down.button, down.clicks),
        (Down, Some(Button::Left), 1)
    );
    // Read at the centre of the pixel of the view, laid on the picture that it shows.
    assert_eq!(down.picture, Some((42.0, 82.0)));
    assert!(down.inside);
    assert!(down.shift);
    assert_eq!(down.window, (10, 20));
    assert_eq!(down.presentation.and_then(|shown| shown.tag), Some(3));
    assert_eq!(view.held_buttons(), Some(1));
    // Dragged beyond the view, as a drag goes once it is captured.
    assert_eq!(
        view.input(&Input {
            kind: Move,
            button: None,
            window: (-4, 200),
            ..press
        }),
        Ok(true)
    );
    let moved = pointers()[1];
    assert_eq!(moved.picture, Some((-14.0, 802.0)));
    assert!(!moved.inside);

    // Let go mid-drag and taken again: the release that came meanwhile is reported first.
    view.take_pointer(None).unwrap();
    assert_eq!(
        view.input(&Input {
            kind: Up,
            buttons: 0,
            ..press
        }),
        Ok(false)
    );
    view.take_pointer(Some(Cursor::Arrow)).unwrap();
    view.input(&Input {
        kind: Move,
        button: None,
        buttons: 0,
        window: (11, 20),
        ..press
    })
    .unwrap();
    let kinds: Vec<_> = pointers()
        .iter()
        .map(|pointer| (pointer.kind, pointer.button))
        .collect();
    assert_eq!(
        kinds,
        [
            (Down, Some(Button::Left)),
            (Move, None),
            (Up, Some(Button::Left)),
            (Move, None)
        ]
    );
    assert_eq!(view.held_buttons(), Some(0));
}

/// The colour space that the layer of SDR declares, as Core Graphics names it.
const SRGB: &str = "kCGColorSpaceSRGB";

/// The colour space that the layer of HDR declares, as Core Graphics names it.
const EXTENDED_LINEAR_SRGB: &str = "kCGColorSpaceExtendedLinearSRGB";

#[test]
fn a_view_declares_its_pictures_of_sdr_in_srgb_each_time_its_surface_is_configured() {
    let Some((view, _gpu)) = attach(RECT, quiet()) else {
        return;
    };
    // wgpu configures a surface of SDR without a colour space, which Core Animation shows
    // unmatched: the view declares sRGB, from which the colours are matched to the screen.
    view.present_tagged(solid(64, 48, [120, 80, 190]), 0, 1);
    until("the picture presented", || {
        view.presentation()
            .is_some_and(|shown| shown.tag == Some(1))
    });
    assert_eq!(view.colour_space().as_deref(), Some(SRGB));
    // The surface is configured again at another size, and declared again.
    let larger = Rect {
        width: 400,
        height: 300,
        ..RECT
    };
    view.place(larger).unwrap();
    until("drawn at the new size", || {
        view.presentation()
            .and_then(|shown| shown.map)
            .is_some_and(|map| map.surface == (400, 300))
    });
    assert_eq!(view.colour_space().as_deref(), Some(SRGB));
}

#[test]
fn a_parent_of_windows_is_refused_on_macos() {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let error = View::attach(RawParent::Windows(0x7FFF_0001), RECT, gpu).err();
    assert!(
        matches!(error, Some(ViewError::Unsupported(_))),
        "{error:?}"
    );
}

#[test]
fn a_view_asks_for_edr_only_while_it_shows_hdr_content_on_a_screen_that_shows_it() {
    let Some((view, _gpu)) = attach_allowed(RECT, quiet(), true) else {
        return;
    };
    let output = || view.display().map(|display| display.output);
    view.present_tagged(solid(64, 48, [120, 80, 190]), 0, 1);
    until("the picture presented", || {
        view.presentation()
            .is_some_and(|shown| shown.tag == Some(1))
    });
    // Nothing told of the screen: no monitor, SDR.
    assert_eq!(view.display().map(|display| display.monitor), Some(None));
    // A screen of EDR, 4 times its white now: HDR on, but SDR content stays in SDR.
    view.tell_screen(Some(Edr {
        current: 4.0,
        potential: 16.0,
        reference: 0.0,
    }));
    until("the screen taken", || {
        view.display()
            .is_some_and(|display| display.monitor.is_some_and(|monitor| monitor.hdr))
    });
    assert_eq!(output(), Some(Output::Sdr));
    assert_eq!(view.wants_edr(), Some(false));
    assert_eq!(view.colour_space().as_deref(), Some(SRGB));
    // HDR content: shown in EDR, its 1.0 the white of SDR, rolled off to 400 nits, in the
    // extended linear sRGB that wgpu declares of it.
    view.set_content(Content::Hdr {
        transfer: HdrTransfer::Pq,
        peak_nits: 1000.0,
    });
    let edr = Output::Hdr {
        peak_nits: 400.0,
        sdr_white_nits: 100.0,
        unit_nits: 100.0,
    };
    until("shown in EDR", || output() == Some(edr));
    until("the layer asking for EDR", || {
        view.wants_edr() == Some(true)
    });
    until("the layer declared in extended linear sRGB", || {
        view.colour_space().as_deref() == Some(EXTENDED_LINEAR_SRGB)
    });
    // Kept to SDR, then allowed again on a screen of SDR: no EDR either way, and sRGB again.
    view.allow_hdr(false);
    until("kept to SDR", || output() == Some(Output::Sdr));
    until("the layer asking no more", || {
        view.wants_edr() == Some(false)
    });
    until("the layer declared in sRGB again", || {
        view.colour_space().as_deref() == Some(SRGB)
    });
    view.tell_screen(Some(Edr {
        current: 1.0,
        potential: 1.0,
        reference: 0.0,
    }));
    view.allow_hdr(true);
    until("a screen of SDR taken", || {
        view.display()
            .is_some_and(|display| display.monitor.is_some_and(|monitor| !monitor.hdr))
    });
    assert_eq!(output(), Some(Output::Sdr));
    assert_eq!(view.wants_edr(), Some(false));
}
