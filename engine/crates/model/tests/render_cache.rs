//! What the render cache is asked to keep, as a project keeps it: the two marks of a clip and
//! the settings of the project.

use columbina_model::render_cache::{CacheFormat, CacheMode, CacheSettings, ClipCache, Mark};
use columbina_model::{apply, Op, Project};
use serde_json::{json, Value};

/// The sample, and the ids of its first timeline and of the first clip of it.
fn sample() -> (Project, String, String) {
    let project = Project::sample();
    let timeline = project.timelines[0].id.clone();
    let clip = project.timelines[0]
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .next()
        .expect("the sample has a clip")
        .id
        .clone();
    (project, timeline, clip)
}

fn clip_cache(project: &Project, clip: &str) -> ClipCache {
    project
        .timelines
        .iter()
        .flat_map(|timeline| &timeline.tracks)
        .flat_map(|track| &track.clips)
        .find(|each| each.id == clip)
        .expect("the clip is there")
        .cache
}

fn set_clip(timeline: &str, clip: &str, cache: ClipCache) -> Op {
    Op::SetClipCache {
        timeline: timeline.into(),
        clip: clip.into(),
        cache,
    }
}

const MARKED: ClipCache = ClipCache {
    fusion_output: Mark::On,
    color_output: true,
};

const SET: CacheSettings = CacheSettings {
    mode: CacheMode::User,
    format: CacheFormat::Lossy,
    user_transitions: true,
    user_composites: false,
    user_fusion_effects: false,
};

#[test]
fn a_project_that_marks_nothing_and_keeps_the_defaults_is_written_without_them() {
    let (project, _, _) = sample();
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(written.get("cache"), None);
    for timeline in written["timelines"].as_array().unwrap() {
        for track in timeline["tracks"].as_array().unwrap() {
            for clip in track["clips"].as_array().unwrap() {
                assert_eq!(clip.get("cache"), None, "{}", clip["id"]);
            }
        }
    }
    let read = Project::from_value(written.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), written);
}

#[test]
fn the_marks_of_a_clip_and_the_settings_of_the_project_are_read_back_as_they_were_written() {
    let (mut project, timeline, clip) = sample();
    apply(&mut project, set_clip(&timeline, &clip, MARKED)).unwrap();
    apply(&mut project, Op::SetCacheSettings { settings: SET }).unwrap();
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(
        written["cache"],
        json!({"mode": "user", "format": "lossy", "user_transitions": true,
               "user_fusion_effects": false})
    );
    let read = Project::from_value(written).unwrap();
    assert_eq!(clip_cache(&read, &clip), MARKED);
    assert_eq!(read.cache, SET);
    assert_eq!(read, project);
}

#[test]
fn a_mark_that_is_its_default_is_not_written_and_a_clip_with_one_mark_writes_that_one() {
    let only_color = ClipCache {
        fusion_output: Mark::Auto,
        color_output: true,
    };
    assert_eq!(
        serde_json::to_value(only_color).unwrap(),
        json!({"color_output": true})
    );
    let only_off = ClipCache {
        fusion_output: Mark::Off,
        color_output: false,
    };
    assert_eq!(
        serde_json::to_value(only_off).unwrap(),
        json!({"fusion_output": "off"})
    );
    assert!(ClipCache::default().is_unmarked());
    assert!(CacheSettings::default().is_default());
}

#[test]
fn the_settings_left_out_where_they_are_read_are_the_defaults_and_an_unknown_one_is_refused() {
    let read: CacheSettings = serde_json::from_value(json!({})).unwrap();
    assert_eq!(read, CacheSettings::default());
    assert_eq!(read.mode, CacheMode::Smart);
    assert_eq!(read.format, CacheFormat::Lossless);
    assert!(read.user_fusion_effects);
    let refused = serde_json::from_value::<CacheSettings>(json!({"budget": 1}));
    assert_ne!(refused.map_err(|_| ()), Ok(CacheSettings::default()));
    let refused = serde_json::from_value::<ClipCache>(json!({"node_cache": "on"}));
    assert_ne!(refused.map_err(|_| ()), Ok(ClipCache::default()));
    let refused = serde_json::from_value::<ClipCache>(json!({"fusion_output": "always"}));
    assert_ne!(refused.map_err(|_| ()), Ok(ClipCache::default()));
}

#[test]
fn setting_the_marks_of_a_clip_is_undone_by_its_inverse() {
    let (mut project, timeline, clip) = sample();
    let before = project.clone();
    let inverse = apply(&mut project, set_clip(&timeline, &clip, MARKED)).unwrap();
    assert_eq!(clip_cache(&project, &clip), MARKED);
    assert_eq!(inverse, set_clip(&timeline, &clip, ClipCache::default()));
    apply(&mut project, inverse).unwrap();
    assert_eq!(project, before);
}

#[test]
fn setting_the_settings_of_the_cache_is_undone_by_its_inverse() {
    let (mut project, _, _) = sample();
    let before = project.clone();
    let inverse = apply(&mut project, Op::SetCacheSettings { settings: SET }).unwrap();
    assert_eq!(project.cache, SET);
    assert_eq!(
        inverse,
        Op::SetCacheSettings {
            settings: CacheSettings::default()
        }
    );
    apply(&mut project, inverse).unwrap();
    assert_eq!(project, before);
}

#[test]
fn the_marks_of_a_clip_that_is_not_there_are_refused() {
    let (mut project, timeline, _) = sample();
    let refused = apply(&mut project, set_clip(&timeline, "no-such-clip", MARKED));
    assert_ne!(refused.map(|_| ()), Ok(()));
    let refused = apply(&mut project, set_clip("no-such-timeline", "c1", MARKED));
    assert_ne!(refused.map(|_| ()), Ok(()));
}

#[test]
fn the_operations_are_read_as_a_client_writes_them() {
    let op: Op = serde_json::from_value(json!({
        "op": "set_clip_cache", "timeline": "t1", "clip": "c1",
        "cache": {"fusion_output": "on"},
    }))
    .unwrap();
    assert_eq!(
        op,
        set_clip(
            "t1",
            "c1",
            ClipCache {
                fusion_output: Mark::On,
                color_output: false,
            }
        )
    );
    let op: Op =
        serde_json::from_value(json!({"op": "set_cache_settings", "settings": {"mode": "off"}}))
            .unwrap();
    assert_eq!(
        op,
        Op::SetCacheSettings {
            settings: CacheSettings {
                mode: CacheMode::Off,
                ..CacheSettings::default()
            }
        }
    );
    let written: Value = serde_json::to_value(&op).unwrap();
    assert_eq!(
        written,
        json!({"op": "set_cache_settings", "settings": {"mode": "off"}})
    );
}

#[test]
fn a_clip_is_cached_before_its_grade_as_its_mark_and_the_mode_of_the_project_say() {
    let smart = CacheSettings::default();
    let user = CacheSettings {
        mode: CacheMode::User,
        ..CacheSettings::default()
    };
    let user_without_fusion = CacheSettings {
        mode: CacheMode::User,
        user_fusion_effects: false,
        ..CacheSettings::default()
    };
    let off = CacheSettings {
        mode: CacheMode::Off,
        ..CacheSettings::default()
    };
    // (settings, mark, composed, heavy) → cached
    let table = [
        (smart, Mark::Auto, false, true, true),
        (smart, Mark::Auto, true, false, false),
        (smart, Mark::On, false, false, true),
        (smart, Mark::Off, true, true, false),
        (user, Mark::Auto, true, false, true),
        (user, Mark::Auto, false, true, false),
        (user, Mark::On, false, false, true),
        (user_without_fusion, Mark::Auto, true, true, false),
        (off, Mark::On, true, true, false),
    ];
    for (settings, mark, composed, heavy, cached) in table {
        assert_eq!(
            settings.caches_fusion_output(mark, composed, heavy),
            cached,
            "{settings:?} {mark:?} composed {composed} heavy {heavy}"
        );
    }
}
