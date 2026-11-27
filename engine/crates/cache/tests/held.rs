//! The keys of a clip that may be drawn through an intermediate picture of its source (RC16,
//! `columbina_model::render_cache::held`): they change with the mode of the render cache and
//! the mark of the clip exactly where that route does, and with nothing else of either; and the
//! keys made again from what was made before follow the mode as the keys made from nothing do.

use columbina_cache::key::Memo;
use columbina_cache::{Engine, Key, Keys, Outside};
use columbina_model::project::{Clip, Project};
use columbina_model::render_cache::{held, CacheMode, Mark};
use columbina_model::retime::RetimeProcess;

/// A frame of the sample's clip `c1`, which lies over the frames 0 to 99 of its timeline.
const FRAME: i64 = 10;

/// Every mode of the cache with every mark of a clip.
const SETTINGS: [(CacheMode, Mark); 9] = [
    (CacheMode::Off, Mark::Auto),
    (CacheMode::Off, Mark::On),
    (CacheMode::Off, Mark::Off),
    (CacheMode::Smart, Mark::Auto),
    (CacheMode::Smart, Mark::On),
    (CacheMode::Smart, Mark::Off),
    (CacheMode::User, Mark::Auto),
    (CacheMode::User, Mark::On),
    (CacheMode::User, Mark::Off),
];

fn c1(project: &mut Project) -> &mut Clip {
    &mut project.timelines[0].tracks[0].clips[0]
}

/// Whether `c1` of `project` is drawn through an intermediate picture.
fn c1_held(project: &Project) -> bool {
    held(project, &project.timelines[0].tracks[0].clips[0])
}

/// The sample with `c1` retimed by `process`, its media read by a plugin of camera raw where
/// `raw`, the cache of the project in `mode` and `c1` marked `mark`.
fn sample(process: RetimeProcess, raw: bool, (mode, mark): (CacheMode, Mark)) -> Project {
    let mut project = Project::sample();
    c1(&mut project).retime_process = process;
    c1(&mut project).cache.fusion_output = mark;
    if raw {
        project.media[0].read_by = Some("blackmagic-raw".into());
    }
    project.cache.mode = mode;
    project
}

/// The keys of the timeline of `project`, made with what `memo` holds.
fn keys_of(project: &Project, memo: &mut Memo) -> Keys {
    Keys::of_memo(
        project,
        &project.timelines[0],
        Engine::of_this_build(false),
        &Outside::default(),
        memo,
    )
}

/// The key of the source side of `c1` at [`FRAME`], and the key of the span there.
fn pair(project: &Project) -> (Key, Key) {
    let keys = keys_of(project, &mut Memo::default());
    (
        keys.clip_frame("c1", FRAME).unwrap(),
        keys.span_frame(FRAME),
    )
}

#[test]
fn the_keys_of_a_clip_change_with_the_mode_and_its_mark_exactly_where_it_is_held() {
    // Optical Flow and camera raw are held in some of the settings and not in others; a clip
    // that plays its media as it is, or by Frame Blend, in none.
    let cases = [
        (RetimeProcess::OpticalFlow, false),
        (RetimeProcess::Nearest, true),
        (RetimeProcess::Nearest, false),
        (RetimeProcess::FrameBlend, false),
    ];
    for (process, raw) in cases {
        let in_each: Vec<bool> = SETTINGS
            .iter()
            .map(|settings| c1_held(&sample(process, raw, *settings)))
            .collect();
        let heavy = process == RetimeProcess::OpticalFlow || raw;
        assert_eq!(in_each.contains(&true), heavy, "{process:?}, raw {raw}");
        assert!(in_each.contains(&false), "{process:?}, raw {raw}");
        for one in SETTINGS {
            for other in SETTINGS {
                let (first, second) = (sample(process, raw, one), sample(process, raw, other));
                let (of_first, of_second) = (pair(&first), pair(&second));
                let same = c1_held(&first) == c1_held(&second);
                assert_eq!(
                    of_first.0 == of_second.0,
                    same,
                    "{process:?}, raw {raw}: the source side, {one:?} and {other:?}"
                );
                assert_eq!(
                    of_first.1 == of_second.1,
                    same,
                    "{process:?}, raw {raw}: the span, {one:?} and {other:?}"
                );
            }
        }
    }
}

#[test]
fn keys_made_from_what_was_made_before_follow_the_mode_of_the_cache_as_keys_made_from_nothing() {
    let mut memo = Memo::default();
    let mut project = sample(
        RetimeProcess::OpticalFlow,
        false,
        (CacheMode::Smart, Mark::Auto),
    );
    let routed = keys_of(&project, &mut memo).clip_frame("c1", FRAME);
    // The mode is no part of the clip nor of its media: the clip is made again all the same.
    project.cache.mode = CacheMode::Off;
    let direct = keys_of(&project, &mut memo).clip_frame("c1", FRAME);
    assert_eq!(memo.made(), 1);
    assert_eq!(direct, Some(pair(&project).0));
    assert_ne!(direct, routed);
    // And back, the keys of before.
    project.cache.mode = CacheMode::Smart;
    assert_eq!(keys_of(&project, &mut memo).clip_frame("c1", FRAME), routed);
    assert_eq!(memo.made(), 1);
    // A change that keeps the route makes nothing again.
    project.cache.user_fusion_effects = false;
    assert_eq!(keys_of(&project, &mut memo).clip_frame("c1", FRAME), routed);
    assert_eq!(memo.made(), 0);
}
