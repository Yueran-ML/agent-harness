//! The parts of Object Removal that need no card: what a job is asked, the key of its series,
//! the frames of a clip, its segments, its items and their seams, and the planes made of them.
//!
//! None of these has run yet: they were written without a build (2026-11-28).
//!
//! Bounds (guesses until run):
//!
//! | what | bound |
//! |---|---|
//! | a colour of a fill whose seam is corrected, against the picture about the hole | 1e-3 |
//! | a colour of the External plate laid on the frame it is of, against its own | 0.05 |

#![allow(
    clippy::float_cmp,
    reason = "values of half floats that are kept exactly, compared to the bit"
)]

use clavilux_model::grade::ai::RemovalBlend;
use clavilux_model::grade::{
    Corrector, Grade, Link, Node, NodeKind, Window, WindowShape, OUTPUT, SOURCE,
};

use super::*;

/// How far a corrected seam may be from the picture about the hole (see the table above).
const SEAM: f32 = 1e-3;

/// How far the External plate laid on its own frame may be from what it shows.
const PLATE: f32 = 0.05;

/// The sample project (c1 of m1 on V1 over frames 0 to 99, 1920 × 1080 at 25 frames a second),
/// its clip's grade of one corrector `n1` set by `set`, with Object Removal of `removal`.
fn project_with(removal: ObjectRemoval, set: impl FnOnce(&mut Corrector)) -> Project {
    let mut project = Project::sample();
    let mut node = Node::corrector("n1");
    if let NodeKind::Corrector(corrector) = &mut node.kind {
        corrector.effect = Some(NodeEffect::ObjectRemoval(removal));
        set(corrector);
    }
    let link = |from: &str, to: &str| Link {
        from: from.into(),
        to: to.into(),
        kind: Port::Rgb,
        input: 0,
    };
    let mut grade = Grade {
        nodes: vec![node],
        links: vec![link(SOURCE, "n1"), link("n1", OUTPUT)],
    };
    grade.sort_links();
    project.timelines[0].tracks[0].clips[0].grade = grade;
    project
}

/// A window of the grade, circular, at `pan`.
fn window_at(pan: f64) -> Window {
    let mut window = Window::new("w1", WindowShape::circular());
    window.transform.pan = pan.into();
    window
}

/// The params of a job on node `n1` of the grade of c1.
fn on_the_grade() -> Value {
    json!({
        "kind": "object_removal",
        "target": {"grade": {"level": "clip", "timeline": "t1", "clip": "c1"}, "node": "n1"},
    })
}

#[test]
fn a_target_is_a_node_of_a_clip_s_grade_or_of_its_composition() {
    assert_eq!(
        target_of(&on_the_grade()).unwrap(),
        Target {
            timeline: "t1".into(),
            clip: "c1".into(),
            node: "n1".into(),
            fusion: false,
        }
    );
    let fused = json!({"target": {"fusion": {"timeline": "t1", "clip": "c1", "node": "n4"}}});
    assert_eq!(
        target_of(&fused).unwrap(),
        Target {
            timeline: "t1".into(),
            clip: "c1".into(),
            node: "n4".into(),
            fusion: true,
        }
    );
    for wrong in [
        json!({"target": {"grade": {"level": "timeline", "timeline": "t1"}, "node": "n1"}}),
        json!({"target": {"grade": {"level": "clip", "timeline": "t1", "clip": "c1"}}}),
        json!({"target": {"node": "n1"}}),
        json!({"target": {"grade": {"level": "clip", "timeline": "t1", "clip": "c1"}, "node": "n1",
            "fusion": {"timeline": "t1", "clip": "c1", "node": "n4"}}}),
        json!({"target": {"fusion": {"timeline": "t1", "clip": "c1"}}}),
        json!({"target": {"fusion": {"timeline": "t1", "clip": "c1", "node": "n4"}}, "frame": 3}),
        json!({}),
    ] {
        let failure = target_of(&wrong).unwrap_err();
        assert_eq!(failure.reason, "job_fields", "{wrong}");
    }
}

#[test]
fn the_series_of_a_job_is_of_its_clip_s_media_and_a_node_without_object_removal_has_none() {
    let project = project_with(ObjectRemoval::default(), |_| {});
    let series = series_for(&project, &on_the_grade(), &inference()).unwrap();
    assert_eq!(series.len(), 1);
    let (media, id) = &series[0];
    assert_eq!(media, "m1");
    assert_eq!(id.kind, SERIES);
    assert_eq!(id.media, project.media[0].identity.digest);
    assert_eq!(id.settings["size"], json!([1280, 720]));
    // The node holds no Object Removal: refused, and so is a node that is not there.
    let plain = {
        let mut plain = project_with(ObjectRemoval::default(), |_| {});
        if let NodeKind::Corrector(corrector) =
            &mut plain.timelines[0].tracks[0].clips[0].grade.nodes[0].kind
        {
            corrector.effect = None;
        }
        plain
    };
    let refused = series_for(&plain, &on_the_grade(), &inference()).unwrap_err();
    assert_eq!(refused.code, crate::rpc::INVALID_PARAMS);
    let mut elsewhere = on_the_grade();
    elsewhere["target"]["node"] = json!("n9");
    assert!(series_for(&project, &elsewhere, &inference()).is_err());
    // A clip with a composition of its own: its grade's nodes have no plane.
    let mut composed = project_with(ObjectRemoval::default(), |_| {});
    composed.timelines[0].tracks[0].clips[0].fusion =
        Some(clavilux_model::fusion::Composition::default());
    assert!(series_for(&composed, &on_the_grade(), &inference()).is_err());
}

#[test]
fn a_fusion_fill_changes_only_when_its_matte_branch_changes() {
    use clavilux_model::fusion::{Composition, Input, Kind, Link as Wire, Node as Tool};
    let mut clip = (*Project::sample().timelines[0].tracks[0].clips[0]).clone();
    clip.fusion = Some(Composition {
        nodes: vec![
            Tool::new("hole", Kind::Ellipse),
            Tool::new("fill", Kind::ObjectRemoval),
        ],
        links: vec![Wire::new("hole", "fill", Input::Matte)],
    });
    let key = |clip: &Clip| holder_of(clip, "fill", true).unwrap().key;
    let original = key(&clip);
    let composition = clip.fusion.as_mut().unwrap();
    composition.nodes[0].label = "renamed matte".into();
    composition
        .nodes
        .push(Tool::new("elsewhere", Kind::Rectangle));
    assert_eq!(key(&clip), original);
    clip.fusion.as_mut().unwrap().nodes[0] = Tool::new("hole", Kind::Rectangle);
    assert_ne!(key(&clip), original);
}

#[test]
fn the_key_of_the_series_changes_with_what_decides_the_fill_and_not_with_blend_or_show_mask() {
    let key = |removal: ObjectRemoval, pan: f64, lift: f64| {
        let project = project_with(removal, |corrector| {
            corrector.windows.push(window_at(pan));
            corrector.primaries.lift.r = lift.into();
        });
        series_for(&project, &on_the_grade(), &inference()).unwrap()[0]
            .1
            .key
    };
    let first = key(ObjectRemoval::default(), 60.0, 0.0);
    // Drawn as it is: the same fill.
    let drawn_otherwise = ObjectRemoval {
        blend: RemovalBlend::Adaptive,
        show_mask: true,
        ..ObjectRemoval::default()
    };
    assert_eq!(key(drawn_otherwise, 60.0, 0.0), first);
    // A correction of the node that is not of its key: the same hole.
    assert_eq!(key(ObjectRemoval::default(), 60.0, 0.1), first);
    // Another analysis, or another hole: another fill.
    for other in [
        ObjectRemoval {
            search: 20,
            ..ObjectRemoval::default()
        },
        ObjectRemoval {
            grow: 9.0,
            ..ObjectRemoval::default()
        },
        ObjectRemoval {
            generation: 1,
            ..ObjectRemoval::default()
        },
        ObjectRemoval {
            assume_no_motion: true,
            ..ObjectRemoval::default()
        },
        ObjectRemoval {
            scene: SceneMode::Object,
            ..ObjectRemoval::default()
        },
        ObjectRemoval {
            clean_plate: CleanPlate::Gray,
            ..ObjectRemoval::default()
        },
    ] {
        assert_ne!(key(other.clone(), 60.0, 0.0), first, "{other:?}");
    }
    assert_ne!(key(ObjectRemoval::default(), 40.0, 0.0), first);
}

#[test]
fn the_frames_of_a_clip_are_its_source_frames_each_once_at_the_first_frame_that_shows_it() {
    let project = project_with(ObjectRemoval::default(), |_| {});
    let target = target_of(&on_the_grade()).unwrap();
    let removing = removing_of(&project, &target, &inference()).unwrap();
    let shown = shown_frames(&project, removing.timeline, removing.clip, removing.media);
    // Of the same rate as the timeline, from its first frame: frame n shows source frame n.
    assert_eq!(shown.len(), 100);
    assert_eq!(shown[0], Shown { source: 0, at: 0 });
    assert_eq!(shown[99], Shown { source: 99, at: 99 });
    assert!(shown.windows(2).all(|pair| pair[0].source < pair[1].source));
    assert_eq!(
        removing.grid,
        Grid {
            width: 1280,
            height: 720
        }
    );
}

#[test]
fn missing_frames_are_cut_into_runs_of_at_most_a_segment() {
    assert_eq!(
        segments(&[0, 1, 2, 5, 6, 9]),
        vec![vec![0, 1, 2], vec![5, 6], vec![9]]
    );
    let long: Vec<usize> = (10..10 + 2 * SEGMENT + 8).collect();
    let cut = segments(&long);
    assert_eq!(
        cut.iter().map(Vec::len).collect::<Vec<_>>(),
        [SEGMENT, SEGMENT, 8]
    );
    assert_eq!(cut[1][0], 10 + SEGMENT);
    assert_eq!(segments(&[]), Vec::<Vec<usize>>::new());
    assert_eq!(completion_of(SceneMode::Background), Completion::Background);
    assert_eq!(completion_of(SceneMode::Boundary), Completion::Boundary);
    assert_eq!(completion_of(SceneMode::Object), Completion::Measured);
}

#[test]
fn what_the_forward_sweep_found_is_kept_as_it_found_it() {
    let rect = Rect {
        x: 3,
        y: 1,
        width: 2,
        height: 2,
    };
    let found = holes::Found {
        rect,
        seen: vec![
            Some(Seen {
                colour: [0.25, 0.5, 0.75],
                age: 3,
                made: false,
            }),
            None,
            Some(Seen {
                colour: [-0.125, 2.0, 1.0],
                age: 8,
                made: true,
            }),
            // Older than a cell keeps: kept as the oldest, and made, not nothing.
            Some(Seen {
                colour: [0.0; 3],
                age: u32::MAX,
                made: true,
            }),
        ],
    };
    let back = Kept::of(&found).found();
    assert_eq!(back.rect, rect);
    assert_eq!(back.seen[..3], found.seen[..3]);
    assert_eq!(
        back.seen[3],
        Some(Seen {
            colour: [0.0; 3],
            age: u32::from(MADE - 2),
            made: true,
        })
    );
    // A colour that a half float does not hold comes back as the nearest half.
    let odd = holes::Found {
        rect: Rect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        },
        seen: vec![Some(Seen {
            colour: [0.1, 0.2, 0.3],
            age: 0,
            made: false,
        })],
    };
    let colour = Kept::of(&odd).found().seen[0].unwrap().colour;
    for (got, wanted) in colour.into_iter().zip([0.1_f32, 0.2, 0.3]) {
        assert!((got - wanted).abs() < 1e-3, "{got}");
    }
}

#[test]
fn an_item_is_read_back_as_it_was_written_and_tells_what_of_its_hole_was_not_found() {
    let item = Item {
        rect: Rect {
            x: 2,
            y: 3,
            width: 2,
            height: 1,
        },
        size: (8, 6),
        patch: vec![[0.5, 0.25, 0.125, 1.0], [GREY, GREY, GREY, 0.0]],
        hole: vec![true, true],
    };
    let bytes = item.bytes();
    assert_eq!(bytes.len(), HEAD + 2 * 9);
    assert_eq!(Item::of(&bytes), Some(item.clone()));
    assert!(item.unfilled());
    let found = Item {
        hole: vec![true, false],
        ..item.clone()
    };
    assert!(!found.unfilled());
    let empty = Item::empty(Grid {
        width: 8,
        height: 6,
    });
    assert_eq!(empty.bytes().len(), HEAD);
    assert_eq!(Item::of(&empty.bytes()), Some(empty));
    // What is not an item: too short, or not as long as its patch says.
    assert_eq!(Item::of(&bytes[..HEAD - 1]), None);
    assert_eq!(Item::of(&bytes[..bytes.len() - 1]), None);
}

/// The values of a plane of half floats, four a pixel.
fn plane_values(plane: &CardPlane) -> Vec<[f32; 4]> {
    plane
        .bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|pixel| {
            std::array::from_fn(|channel| {
                float_of_half(u16::from_le_bytes([
                    pixel[2 * channel],
                    pixel[2 * channel + 1],
                ]))
            })
        })
        .collect()
}

#[test]
fn the_plane_of_a_grade_s_node_holds_the_fill_the_picture_about_it_and_nothing_beyond() {
    let item = Item {
        rect: Rect {
            x: 1,
            y: 0,
            width: 2,
            height: 1,
        },
        size: (4, 2),
        patch: vec![[0.25, 0.5, 0.75, 1.0], [0.125, 0.125, 0.125, 1.0]],
        hole: vec![true, false],
    };
    let graded = grade_plane(&item, 5);
    assert_eq!((graded.id, graded.width, graded.height), (5, 4, 2));
    assert_eq!(graded.format, PlaneFormat::Rgba16Float);
    assert!(graded.is_whole());
    let values = plane_values(&graded);
    assert_eq!(values[1], [0.25, 0.5, 0.75, 1.0]);
    assert_eq!(values[2], [0.125, 0.125, 0.125, 0.0]);
    for beyond in [0, 3, 4, 5, 6, 7] {
        assert_eq!(values[beyond], [0.0, 0.0, 0.0, -1.0], "{beyond}");
    }
    // A composition filters RGB separately from alpha, including the transparent edge.
    let fused = plane_values(&fusion_plane(&item, 6));
    assert_eq!(fused[1], [0.25, 0.5, 0.75, 1.0]);
    assert_eq!(fused[2], [0.125, 0.125, 0.125, 0.0]);
    for elsewhere in [0, 3, 4, 5, 6, 7] {
        assert_eq!(fused[elsewhere], [0.0; 4], "{elsewhere}");
    }
}

/// A frame over `grid` of a picture of `colour`, its hole the square from `(at, at)` of `side`
/// cells, and asked the ring of `ring` cells about it.
fn square_frame(grid: Grid, colour: f32, at: u32, side: u32, ring: f32) -> Read {
    let mut hole = vec![false; grid.len()];
    for y in at..at + side {
        for x in at..at + side {
            hole[grid.at(x, y)] = true;
        }
    }
    let asked = holes::grown(&hole, grid, ring);
    Read {
        hole,
        asked,
        picture: vec![[colour; 3]; grid.len()],
    }
}

#[test]
fn the_seam_of_a_fill_brighter_than_the_picture_about_it_is_corrected_to_that_picture() {
    let grid = Grid {
        width: 16,
        height: 16,
    };
    let read = square_frame(grid, 0.2, 6, 4, 3.0);
    let rect = holes::bounds(&read.asked, grid).unwrap();
    // What the frames show, about the hole and in it, brighter by 0.3 than the frame.
    let brighter = Seen {
        colour: [0.5; 3],
        age: 2,
        made: false,
    };
    let fill: Vec<Option<Seen>> = rect
        .cells()
        .map(|(x, y)| read.asked[grid.at(x, y)].then_some(brighter))
        .collect();
    let item = item_of_fill(grid, &read, rect, &fill);
    assert_eq!(item.rect, rect);
    assert_eq!(item.size, (16, 16));
    assert!(!item.unfilled());
    for ((x, y), (pixel, &inside)) in rect.cells().zip(item.patch.iter().zip(&item.hole)) {
        assert_eq!(inside, read.hole[grid.at(x, y)]);
        assert_eq!(pixel[3], 1.0);
        for channel in &pixel[..3] {
            assert!((channel - 0.2).abs() <= SEAM, "({x}, {y}): {pixel:?}");
        }
    }
    // A part of the hole that nothing fills is grey, and told so.
    let half: Vec<Option<Seen>> = rect
        .cells()
        .map(|(x, y)| (read.asked[grid.at(x, y)] && x < 8).then_some(brighter))
        .collect();
    let partly = item_of_fill(grid, &read, rect, &half);
    assert!(partly.unfilled());
    let at = rect.index(9, 7).unwrap();
    assert_eq!(partly.patch[at], [GREY, GREY, GREY, 0.0]);
    let filled = rect.index(7, 7).unwrap();
    assert_eq!(partly.patch[filled][3], 1.0);
}

/// A picture of noise over `grid`, the same each time: what the cloud tracker finds corners in.
fn noise(grid: Grid) -> Vec<[f32; 3]> {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    (0..grid.len())
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let value = (state >> 40) as f32 / (1_u64 << 24) as f32;
            [value; 3]
        })
        .collect()
}

#[test]
fn the_external_plate_is_laid_where_it_lies_and_not_beyond_it_nor_from_its_own_hole() {
    let grid = Grid {
        width: 96,
        height: 64,
    };
    let picture = noise(grid);
    let mut read = square_frame(grid, 0.0, 40, 12, 2.0);
    read.picture = picture.clone();
    let mut plate_hole = vec![false; grid.len()];
    plate_hole[grid.at(5, 5)] = true;
    let outside = Outside {
        luma: luma_of(&picture, grid).unwrap(),
        picture,
        hole: plate_hole,
    };
    // Read between pixels where it lies; nothing beyond it, or about its own hole.
    let between = plate_at(&outside, grid, [10.5, 20.0]).unwrap();
    let wanted = f32::midpoint(
        outside.picture[grid.at(10, 20)][0],
        outside.picture[grid.at(11, 20)][0],
    );
    assert!((between.colour[0] - wanted).abs() < 1e-6);
    assert!(!between.made);
    assert_eq!(plate_at(&outside, grid, [-0.5, 3.0]), None);
    assert_eq!(plate_at(&outside, grid, [95.5, 3.0]), None);
    assert_eq!(plate_at(&outside, grid, [4.5, 4.5]), None);
    // The plate of the frame it is of is laid on it where it is.
    let rect = holes::bounds(&read.asked, grid).unwrap();
    let laid = from_plate(&outside, &read, grid, rect);
    let mut found = 0;
    for ((x, y), seen) in rect.cells().zip(&laid) {
        if let Some(seen) = seen {
            found += 1;
            let own = outside.picture[grid.at(x, y)][0];
            assert!((seen.colour[0] - own).abs() <= PLATE, "({x}, {y})");
        }
    }
    assert!(found * 2 >= rect.len(), "{found} of {}", rect.len());
}

fn inference() -> Value {
    json!({"model": MIGAN, "version": "1", "device": "cpu", "available": true})
}

#[test]
fn a_fill_is_never_reused_across_model_versions_devices_or_installation_states() {
    let project = project_with(ObjectRemoval::default(), |_| {});
    let original = inference();
    let key = |model: &Value| {
        series_for(&project, &on_the_grade(), model).unwrap()[0]
            .1
            .key
    };
    let baseline = key(&original);
    for (field, value) in [
        ("version", json!("2")),
        ("device", json!("gpu")),
        ("available", json!(false)),
    ] {
        let mut changed = original.clone();
        changed[field] = value;
        assert_ne!(key(&changed), baseline, "{field}");
    }
}
