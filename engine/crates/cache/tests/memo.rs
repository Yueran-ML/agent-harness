//! The keys of a timeline made again as it is edited, from what was made before ([`Memo`]):
//! the same keys as made from nothing, the clips that did not change not written again.

use columbina_cache::key::Memo;
use columbina_cache::{Engine, Keys, Outside};
use columbina_model::project::{Clip, Project};

fn c1(project: &mut Project) -> &mut Clip {
    &mut project.timelines[0].tracks[0].clips[0]
}

fn made(project: &Project, memo: &mut Memo) -> Keys {
    Keys::of_memo(
        project,
        &project.timelines[0],
        Engine::of_this_build(false),
        &Outside::default(),
        memo,
    )
}

fn fresh(project: &Project) -> Keys {
    Keys::of(
        project,
        &project.timelines[0],
        Engine::of_this_build(false),
        &Outside::default(),
    )
}

/// Check that `kept` and `fresh` give every clip and every frame of the first 200 the same
/// keys.
#[track_caller]
fn assert_same_keys(kept: &Keys, fresh: &Keys, what: &str) {
    let clips: Vec<&str> = fresh.clips().collect();
    assert_eq!(kept.clips().collect::<Vec<_>>(), clips, "{what}");
    for frame in 0..200 {
        assert_eq!(kept.span_frame(frame), fresh.span_frame(frame), "{what}");
        for clip in &clips {
            assert_eq!(
                kept.clip_frame(clip, frame),
                fresh.clip_frame(clip, frame),
                "{what}: {clip} at {frame}"
            );
        }
    }
}

#[test]
fn keys_made_from_what_was_made_before_are_the_keys_made_from_nothing() {
    let mut memo = Memo::default();
    let mut project = Project::sample();
    assert_same_keys(&made(&project, &mut memo), &fresh(&project), "at first");
    c1(&mut project).reverse = true;
    assert_same_keys(&made(&project, &mut memo), &fresh(&project), "reversed");
    c1(&mut project).start = 30;
    assert_same_keys(&made(&project, &mut memo), &fresh(&project), "moved");
    c1(&mut project).reverse = false;
    assert_same_keys(&made(&project, &mut memo), &fresh(&project), "undone");
    project.timelines[0].width /= 2;
    assert_same_keys(&made(&project, &mut memo), &fresh(&project), "smaller");
}

#[test]
fn only_the_clips_that_changed_are_written_again() {
    let mut memo = Memo::default();
    let mut project = Project::sample();
    let _ = made(&project, &mut memo);
    let every = memo.made();
    assert_ne!(every, 0);
    let _ = made(&project, &mut memo);
    assert_eq!(memo.made(), 0, "nothing changed");
    c1(&mut project).reverse = true;
    let _ = made(&project, &mut memo);
    assert_eq!(memo.made(), 1, "one clip changed");
    // The settings of the timeline are in every digest: all are made again.
    project.timelines[0].width /= 2;
    let _ = made(&project, &mut memo);
    assert_eq!(memo.made(), every, "the size of the timeline changed");
}
