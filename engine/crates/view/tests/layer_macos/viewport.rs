//! Navigation and the viewport of a view on macOS, as `window/viewport.rs` has them of the window
//! of a view on Windows: what is navigated is checked against the frame that was presented, and
//! the pointer is laid on that frame until the next one is shown. Nothing here reads a pixel: the
//! presentation that the view tells is enough, and the pointer is the one that the page tells
//! ([`View::input`]), where Windows posts it to the window of the view.

use super::*;
use columbina_view::{Navigation, Pointer, Presentation, Viewport};

pub(super) fn until_presentation(
    view: &View,
    wanted: impl Fn(Presentation) -> bool,
) -> Presentation {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(presented) = view.presentation() {
            if wanted(presented) {
                return presented;
            }
        }
        assert!(
            Instant::now() < deadline,
            "presentation: {:?}",
            view.presentation()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// What the view reports of the pointer that the page tells it moved to `(40, 50)` of the view,
/// as Windows tells it of the mouse moved there.
fn pointer(view: &View, events: &Mutex<Vec<Event>>) -> Pointer {
    events.lock().unwrap().clear();
    let moved = Input {
        kind: PointerKind::Move,
        button: None,
        buttons: 0,
        window: (40, 50),
        delta: 0,
        clicks: 0,
        shift: false,
        ctrl: false,
        alt: false,
        pen: None,
    };
    assert_eq!(view.input(&moved), Ok(true), "the view takes the pointer");
    events
        .lock()
        .unwrap()
        .iter()
        .find_map(|event| match event {
            Event::Pointer(pointer) => Some(*pointer),
            _ => None,
        })
        .expect("the pointer is reported")
}

/// Another device of the card that the view was made on, as the engine makes one in place of a
/// device that was lost.
pub(super) fn another_gpu() -> Arc<Gpu> {
    columbina_compose::gpu_for_tests().expect("the card that the view was made on")
}

fn reject_unpresented_picture_dimensions(in_flight: bool) {
    let (events, report) = recorded();
    let rect = Rect {
        x: 20,
        y: 20,
        width: 256,
        height: 144,
    };
    let Some((view, _gpu)) = attach(rect, report) else {
        return;
    };
    let base = Viewport::Scale {
        scale: 2.0,
        center: [0.5, 0.5],
    };
    view.set_viewport(base).unwrap();
    view.take_pointer(Some(Cursor::Arrow)).unwrap();
    view.present_tagged(solid(128, 72, [120, 80, 190]), 0, 41);
    let first = until_presentation(&view, |p| p.tag == Some(41));
    let (_, shown) = view.navigate(None).unwrap();
    let pan = Navigation::Pan {
        base,
        surface: shown.surface,
        picture: shown.picture,
        offset: (12.0, 0.0),
    };
    view.show(false).unwrap(); // Keeps the submitted frame in Pending until explicitly shown.
    events.lock().unwrap().clear();
    view.stall_for(Duration::from_millis(1800));
    view.present_tagged(solid(256, 144, [80, 120, 190]), 0, 42);
    if in_flight {
        view.show(true).unwrap();
        until("the drawer in the held job", || {
            events
                .lock()
                .unwrap()
                .iter()
                .any(|event| matches!(event, Event::Stalled))
        });
    }
    let actual = view.navigate(Some(pan));
    assert!(actual.is_err(), "new dimensions must reject old pan before presentation (in_flight={in_flight}): {actual:?}");
    assert!(
        view.navigate(None).is_err(),
        "prepare cannot return old dimensions"
    );
    assert_eq!(pointer(&view, &events).presentation, Some(first));
    view.show(true).unwrap();
    let next = until_presentation(&view, |p| p.tag == Some(42));
    assert_eq!(
        next.map,
        base.map(shown.surface, (256, 144), 0),
        "refused pan leaves requested center unchanged"
    );
    assert_eq!(view.navigate(None).unwrap().0, base);
}

#[test]
fn a_pending_new_picture_size_rejects_navigation_before_presentation() {
    reject_unpresented_picture_dimensions(false);
}

#[test]
fn an_in_flight_new_picture_size_rejects_navigation_before_presentation() {
    reject_unpresented_picture_dimensions(true);
}

#[test]
fn same_size_submissions_allow_navigation_and_clear_retires_it() {
    let (events, report) = recorded();
    let rect = Rect {
        x: 20,
        y: 20,
        width: 256,
        height: 144,
    };
    let Some((view, _gpu)) = attach(rect, report) else {
        return;
    };
    let base = Viewport::Scale {
        scale: 2.0,
        center: [0.5, 0.5],
    };
    view.set_viewport(base).unwrap();
    view.take_pointer(Some(Cursor::Arrow)).unwrap();
    view.present_tagged(solid(128, 72, [120, 80, 190]), 0, 41);
    let first = until_presentation(&view, |p| p.tag == Some(41));
    let (_, shown) = view.navigate(None).unwrap();
    let pan = Navigation::Pan {
        base,
        surface: shown.surface,
        picture: shown.picture,
        offset: (12.0, 0.0),
    };
    view.show(false).unwrap();
    view.stall_for(Duration::from_millis(1800));
    // Stored dimensions change but the metadata-oriented picture size does not.
    view.present_tagged(solid(72, 128, [80, 120, 190]), 90, 42);
    let (panned, _) = view.navigate(Some(pan)).unwrap();
    assert_eq!(
        panned,
        Viewport::Scale {
            scale: 2.0,
            center: [0.453_125, 0.5]
        }
    );
    view.set_viewport(base).unwrap();
    events.lock().unwrap().clear();
    view.show(true).unwrap();
    until("the drawer in the held job", || {
        events
            .lock()
            .unwrap()
            .iter()
            .any(|event| matches!(event, Event::Stalled))
    });
    assert_eq!(
        view.navigate(None).unwrap().0,
        base,
        "normal same-size in-flight frame is allowed"
    );
    assert_eq!(view.navigate(Some(pan)).unwrap().0, panned);
    assert_eq!(pointer(&view, &events).presentation, Some(first));
    let next = until_presentation(&view, |p| {
        p.tag == Some(42) && p.map == panned.map(shown.surface, shown.picture, 0)
    });

    // Every RGB entry shares the submission path, including overlay-bearing timeline frames.
    let card = view.gpu();
    let original = columbina_compose::Target::preview(&card, 128, 72).unwrap();
    let larger = columbina_compose::Target::preview(&card, 256, 144).unwrap();
    view.show(false).unwrap();
    view.present_texture_overlay(Arc::clone(larger.texture()), Arc::clone(&card), 43, None)
        .unwrap();
    assert!(view.navigate(None).is_err());
    view.present_texture_tagged(Arc::clone(original.texture()), Arc::clone(&card), 44)
        .unwrap();
    assert!(
        view.navigate(None).is_ok(),
        "latest same-size submission supersedes the queued larger one"
    );
    view.present_texture(Arc::clone(larger.texture()), Arc::clone(&card))
        .unwrap();
    assert!(view.navigate(None).is_err());
    view.clear();
    assert!(view.navigate(None).is_err());
    assert_eq!(
        pointer(&view, &events).presentation,
        Some(next),
        "clear does not rewrite the actual pointer map before presentation"
    );
    view.show(true).unwrap();
    until_presentation(&view, |p| p.map.is_none());
    view.present(solid(128, 72, [120, 80, 190]), 17); // Unsupported rotation uses the existing unturned path.
    until_presentation(&view, |p| p.map.is_some_and(|map| map.picture == (128, 72)));
    assert!(view.navigate(None).is_ok());
    // On another device the surface is made again on the same layer, and the picture of the
    // processor drawn again on it.
    view.use_gpu(another_gpu());
    until_presentation(&view, |p| p.map.is_some_and(|map| map.picture == (128, 72)));
    assert!(
        view.navigate(None).is_ok(),
        "CPU recovery reuses its submitted dimensions without requiring another submit"
    );
}

#[test]
fn pending_navigation_composes_while_pointer_geometry_stays_successfully_presented() {
    let (events, report) = recorded();
    let rect = Rect {
        x: 20,
        y: 20,
        width: 101,
        height: 73,
    };
    let Some((view, _gpu)) = attach(rect, report) else {
        return;
    };
    view.take_pointer(Some(Cursor::Arrow)).unwrap();
    assert!(
        view.navigate(None).is_err(),
        "no picture cannot prepare navigation"
    );
    view.present_tagged(solid(37, 19, [120, 80, 190]), 90, 41);
    let first = until_presentation(&view, |p| p.tag == Some(41));
    let shown = first.map.unwrap();
    view.stall_for(Duration::from_millis(650));
    let zoom = Navigation::Zoom {
        factor: 1.1,
        at: Some((0.5, 10.5)),
    };
    let (once, _) = view.navigate(Some(zoom)).unwrap();
    let (twice, _) = view.navigate(Some(zoom)).unwrap();
    let Viewport::Scale { scale: s1, .. } = once else {
        panic!("zoom")
    };
    let Viewport::Scale { scale: s2, .. } = twice else {
        panic!("zoom")
    };
    assert!((s2 - s1 * 1.1).abs() < 1e-12);
    let pan = Navigation::Pan {
        base: twice,
        surface: shown.surface,
        picture: shown.picture,
        offset: (14.0, -9.0),
    };
    let (panned, _) = view.navigate(Some(pan)).unwrap();
    let pending = pointer(&view, &events);
    assert_eq!(pending.presentation, Some(first));
    assert_eq!(pending.picture, Some(shown.on_picture((40, 50)).0));
    assert_eq!(pending.pen, None, "the mouse is told with no pen");
    let painted = until_presentation(&view, |p| {
        p.map == panned.map(shown.surface, shown.picture, 0)
    });
    assert!(painted.serial > first.serial);
    view.stall_for(Duration::from_millis(650));
    view.navigate(Some(Navigation::Fit)).unwrap();
    let (again, _) = view.navigate(Some(zoom)).unwrap();
    assert_eq!(
        again, once,
        "pending Fit then wheel uses Fit requested geometry"
    );
    assert_eq!(pointer(&view, &events).presentation, Some(painted));
    until_presentation(&view, |p| {
        p.map == once.map(shown.surface, shown.picture, 0)
    });
    view.place(Rect { width: 103, ..rect }).unwrap();
    assert!(
        view.navigate(Some(pan)).is_err(),
        "requested resize invalidates old geometry before the native size changes"
    );
    until_presentation(&view, |p| p.map.is_some_and(|map| map.surface == (103, 73)));
    assert!(
        view.navigate(Some(pan)).is_err(),
        "successful resize cannot reinterpret old pan displacement"
    );
    view.present_tagged(solid(38, 19, [80, 120, 190]), 90, 42);
    until_presentation(&view, |p| p.tag == Some(42));
    assert!(
        view.navigate(Some(pan)).is_err(),
        "new oriented picture size ends old pan"
    );
}

#[test]
fn a_pointer_uses_the_last_presented_frame_until_a_queued_frame_or_viewport_is_shown() {
    let (events, report) = recorded();
    let rect = Rect {
        x: 20,
        y: 20,
        width: 200,
        height: 150,
    };
    let Some((view, _gpu)) = attach(rect, report) else {
        return;
    };
    view.take_pointer(Some(Cursor::Crosshair)).unwrap();
    view.present_tagged(solid(64, 32, [120, 80, 190]), 0, 41);
    let first = until_presentation(&view, |p| p.tag == Some(41));
    assert_eq!(
        pointer(&view, &events).picture,
        Some(first.map.unwrap().on_picture((40, 50)).0)
    );

    view.stall_for(Duration::from_millis(650));
    view.present_tagged(solid(30, 80, [180, 60, 140]), 90, 42);
    let viewport = Viewport::Scale {
        scale: 2.0,
        center: [0.25, 0.75],
    };
    view.set_viewport(viewport).unwrap();
    let pending = pointer(&view, &events);
    assert_eq!(pending.presentation.unwrap().tag, Some(41));
    assert_eq!(
        pending.picture,
        Some(first.map.unwrap().on_picture((40, 50)).0)
    );
    let second = until_presentation(&view, |p| {
        p.tag == Some(42) && p.map == viewport.map((200, 150), (30, 80), 90)
    });
    let shown = pointer(&view, &events);
    assert_eq!(shown.presentation.unwrap().tag, Some(42));
    assert_eq!(
        shown.picture,
        Some(second.map.unwrap().on_picture((40, 50)).0)
    );

    view.set_viewport(Viewport::Fit).unwrap();
    let fitted = until_presentation(&view, |p| {
        p.serial > second.serial && p.map == Viewport::Fit.map((200, 150), (30, 80), 90)
    });
    assert_eq!(
        fitted.tag,
        Some(42),
        "a viewport redraw keeps the producer identity"
    );
    view.stall_for(Duration::from_millis(650));
    // The layer is laid at once, where the window of a view on Windows is sized by its thread.
    view.place(Rect { width: 180, ..rect }).unwrap();
    assert_eq!(view.laid(), Some((Rect { width: 180, ..rect }, true)));
    let resizing = pointer(&view, &events);
    assert!(resizing.picture.is_none());
    assert!(!resizing.inside);
    let resized = until_presentation(&view, |p| {
        p.map.is_some_and(|map| map.surface == (180, 150))
    });
    assert_eq!(resized.tag, Some(42));
    assert!(pointer(&view, &events).picture.is_some());

    view.stall_for(Duration::from_millis(650));
    view.clear();
    assert_eq!(pointer(&view, &events).presentation.unwrap().tag, Some(42));
    let cleared = until_presentation(&view, |p| p.serial > resized.serial && p.map.is_none());
    assert_eq!(cleared.tag, None);
    assert!(pointer(&view, &events).picture.is_none());
    view.present_tagged(Arc::new(NativePicture::default()), 0, 99);
    let bad = until_presentation(&view, |p| p.serial > cleared.serial);
    assert!(bad.map.is_none());
    assert_eq!(
        bad.tag, None,
        "an upload that failed is not the displayed frame"
    );
}
