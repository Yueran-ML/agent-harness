//! Textures and overlays of a view on macOS through a new device, as `window/overlay.rs` has them
//! on Windows: the surface is made again on the same layer with the device that takes the place
//! of the one that was lost, and nothing of the old device is kept or drawn. What is drawn is told
//! by the presentation, and what is kept by what holds the overlays; no pixel is read.

use super::viewport::{another_gpu, until_presentation};
use super::*;
use columbina_view::window_overlay::{Affine, Shape, ShapeKind, Style, WindowOverlay};
use columbina_view::Viewport;

fn overlay(x: f64) -> Arc<WindowOverlay> {
    Arc::new(WindowOverlay {
        shapes: vec![Shape {
            curve: None,
            id: "w1".into(),
            radius: 1.0,
            kind: ShapeKind::Circular,
            feather: 0.0,
            points: vec![],
            feathers: vec![],
            to_canvas: Affine {
                xx: 10.0,
                xy: 0.0,
                yx: 0.0,
                yy: 10.0,
                tx: x,
                ty: 40.5,
            },
        }]
        .into(),
        selected: Some("w1".into()),
        style: Style::default(),
        coverage: None,
        points: vec![],
        band: None,
    })
}

fn texture(gpu: &Gpu, colour: [u8; 4]) -> Arc<wgpu::Texture> {
    let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("native overlay test frame"),
        size: wgpu::Extent3d {
            width: 120,
            height: 80,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue().write_texture(
        texture.as_image_copy(),
        &colour.repeat(120 * 80),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(120 * 4),
            rows_per_image: None,
        },
        texture.size(),
    );
    Arc::new(texture)
}

const SQUARE: Rect = Rect {
    x: 20,
    y: 20,
    width: 120,
    height: 120,
};

#[test]
fn a_single_view_releases_its_last_surface_submission_before_device_replacement() {
    let Some((view, first_gpu)) = attach(SQUARE, quiet()) else {
        return;
    };
    view.present_texture_tagged(
        texture(&first_gpu, [255, 0, 0, 255]),
        Arc::clone(&first_gpu),
        101,
    )
    .unwrap();
    until_presentation(&view, |p| p.tag == Some(101));
    view.set_viewport(Viewport::Scale {
        scale: 1.0,
        center: [1.0 / 3.0, 0.5],
    })
    .unwrap();
    until_presentation(&view, |p| p.map.is_some_and(|m| m.dest[0] > 0.0));
    let replacement = another_gpu();
    view.use_gpu(Arc::clone(&replacement));
    until_presentation(&view, |p| p.map.is_none());
    // The surface made again on the layer takes what is drawn on the new device.
    view.present_texture_tagged(
        texture(&replacement, [0, 0, 255, 255]),
        Arc::clone(&replacement),
        102,
    )
    .unwrap();
    let shown = until_presentation(&view, |p| p.tag == Some(102));
    assert!(shown.map.is_some_and(|m| m.dest[0] > 0.0));
    assert!(!first_gpu.is_lost() && !replacement.is_lost());
}

#[test]
fn overlay_and_texture_stay_in_the_same_frame_through_pending_redraw_and_device_change() {
    let Some((view, first_gpu)) = attach(SQUARE, quiet()) else {
        return;
    };
    let first = overlay(40.5);
    let first_weak = Arc::downgrade(&first);
    let red = texture(&first_gpu, [255, 0, 0, 255]);
    view.present_texture_overlay(Arc::clone(&red), Arc::clone(&first_gpu), 101, Some(first))
        .unwrap();
    let shown = until_presentation(&view, |p| p.tag == Some(101));
    assert!(
        first_weak.upgrade().is_some(),
        "view retains the submitted Arc"
    );

    view.stall_for(Duration::from_millis(650));
    let second = overlay(80.5);
    let second_weak = Arc::downgrade(&second);
    let green = texture(&first_gpu, [0, 255, 0, 255]);
    view.present_texture_overlay(green, Arc::clone(&first_gpu), 102, Some(second))
        .unwrap();
    assert_eq!(
        view.presentation().unwrap().tag,
        Some(101),
        "pending is not presented"
    );
    let second = until_presentation(&view, |p| p.serial > shown.serial && p.tag == Some(102));
    assert!(first_weak.upgrade().is_none());

    view.show(false).unwrap();
    view.show(true).unwrap();
    let exposed = until_presentation(&view, |p| p.serial > second.serial);
    assert_eq!(exposed.tag, Some(102));
    view.set_viewport(Viewport::Scale {
        scale: 1.0,
        center: [1.0 / 3.0, 0.5],
    })
    .unwrap();
    let panned = until_presentation(&view, |p| p.serial > exposed.serial);
    assert_eq!(panned.tag, Some(102));
    assert!(second_weak.upgrade().is_some());

    let replacement = another_gpu();
    assert!(view
        .present_texture_overlay(
            Arc::clone(&red),
            Arc::clone(&replacement),
            999,
            Some(overlay(60.5))
        )
        .is_err());
    assert_eq!(
        view.presentation().unwrap().tag,
        Some(102),
        "rejected submission does not publish geometry"
    );
    view.use_gpu(Arc::clone(&replacement));
    until_presentation(&view, |p| p.map.is_none());
    assert!(second_weak.upgrade().is_none());
    view.present_texture_tagged(texture(&replacement, [0, 0, 255, 255]), replacement, 103)
        .unwrap();
    until_presentation(&view, |p| p.tag == Some(103));
}

#[test]
fn two_views_on_one_card_each_present_their_own_picture() {
    let rect = |x: i32| Rect {
        x,
        y: 20,
        width: 240,
        height: 180,
    };
    let Some((left, gpu)) = attach(rect(20), quiet()) else {
        return;
    };
    let right = View::attach_with_hdr(PARENT, rect(320), Arc::clone(&gpu), quiet(), false)
        .expect("a second view on the card of the first");
    assert!(Arc::ptr_eq(&left.gpu(), &right.gpu()));
    assert_ne!(left.ca_context(), right.ca_context());
    left.present_tagged(solid(64, 48, [120, 80, 190]), 0, 1);
    right.present_tagged(solid(64, 48, [180, 60, 140]), 0, 2);
    until_presentation(&left, |p| p.tag == Some(1));
    until_presentation(&right, |p| p.tag == Some(2));
    // A new picture in one, and the other is as it was.
    let right_shown = right.presentation();
    left.present_tagged(solid(64, 48, [60, 200, 100]), 0, 3);
    until_presentation(&left, |p| p.tag == Some(3));
    assert_eq!(right.presentation(), right_shown);
    right.clear();
    until_presentation(&right, |p| p.map.is_none());
    assert_eq!(left.presentation().unwrap().tag, Some(3));
    // One dropped, the other still draws on the card that they shared.
    drop(right);
    left.present_tagged(solid(64, 48, [100, 100, 220]), 0, 4);
    until_presentation(&left, |p| p.tag == Some(4));
    assert!(!gpu.is_lost());
}

#[test]
fn composed_textures_share_the_device_and_are_replaced_after_a_device_change() {
    use columbina_compose::{Compositor, Scene, SceneLayer, Source, Target};
    let rect = |x| Rect {
        x,
        y: 20,
        width: 240,
        height: 180,
    };
    let Some((source, first_gpu)) = attach(rect(20), quiet()) else {
        return;
    };
    let timeline = View::attach_with_hdr(PARENT, rect(320), Arc::clone(&first_gpu), quiet(), false)
        .expect("a second view on the card of the first");
    source.present_tagged(solid(64, 48, [120, 80, 190]), 0, 1);
    let compose = |gpu: &Arc<Gpu>, color| {
        let target = Target::preview(gpu, 64, 36).unwrap();
        Compositor::new(Arc::clone(gpu))
            .render(
                &Scene {
                    width: 64,
                    height: 36,
                    layers: vec![SceneLayer {
                        source: Source::Color(color),
                        transform: columbina_compose::Transform::default(),
                        opacity: 1.0,
                        color: columbina_compose::LayerColor::default(),
                        crop: columbina_compose::Crop::NONE,
                        composite: columbina_compose::Composite::Normal,
                    }],
                    ..Default::default()
                },
                &target,
            )
            .unwrap();
        target
    };
    let red = compose(&first_gpu, [1.0, 0.0, 0.0, 1.0]);
    timeline
        .present_texture_tagged(Arc::clone(red.texture()), Arc::clone(red.gpu()), 2)
        .unwrap();
    until_presentation(&source, |p| p.tag == Some(1));
    until_presentation(&timeline, |p| p.tag == Some(2));
    let replacement = another_gpu();
    timeline.use_gpu(Arc::clone(&replacement));
    until_presentation(&timeline, |p| p.map.is_none());
    // The view of the source keeps its card and what it drew.
    assert!(Arc::ptr_eq(&source.gpu(), &first_gpu));
    assert_eq!(source.presentation().unwrap().tag, Some(1));
    assert!(matches!(
        timeline.present_texture(Arc::clone(red.texture()), Arc::clone(red.gpu())),
        Err(ViewError::Gpu(_))
    ));
    let green = compose(&replacement, [0.0, 1.0, 0.0, 1.0]);
    timeline
        .present_texture_tagged(Arc::clone(green.texture()), Arc::clone(green.gpu()), 3)
        .unwrap();
    until_presentation(&timeline, |p| p.tag == Some(3));
    timeline.clear();
    until_presentation(&timeline, |p| p.map.is_none());
    assert_eq!(source.presentation().unwrap().tag, Some(1));
}
