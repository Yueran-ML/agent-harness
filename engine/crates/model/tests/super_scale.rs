//! The Super Scale in force for media (spec §3.6): its own, else the Output Scaling of the
//! project, whose Auto takes the factor that makes the media as large as the largest timeline
//! that shows it; and `in_force_all`, which gives the same of every media in one pass.
use std::collections::BTreeMap;

use columbina_model::super_scale::{
    in_force, in_force_all, OutputScale, OutputSuperScale, SuperScale,
};
use columbina_model::{Clip, Media, Project, Rate, Shared, Time, Timeline, Track, TrackKind};

/// The project's Output Scaling of `mode`, with settings that no new one has.
fn output(mode: OutputScale) -> OutputSuperScale {
    OutputSuperScale {
        mode,
        enhanced: true,
        sharpness: 0.25,
        noise: 0.75,
    }
}

/// The Super Scale that the Output Scaling of [`output`] gives media at `factor`.
fn of_output(factor: u8) -> SuperScale {
    SuperScale {
        factor,
        enhanced: true,
        sharpness: 0.25,
        noise: 0.75,
    }
}

/// Media `index` of `project` made `width` × `height`.
fn sized(project: &mut Project, index: usize, width: u32, height: u32) {
    let video = project.media[index].facts.video.as_mut().unwrap();
    video.width = width;
    video.height = height;
}

/// The factor in force for the first media of `project`.
fn factor_of(project: &Project) -> Option<u8> {
    in_force(project, &project.media[0]).map(|scale| scale.factor)
}

/// A copy of the first media of `project`, of the id `id`, added to it.
fn added_media(project: &mut Project, id: &str) {
    let mut media = Media::clone(&project.media[0]);
    media.id = id.into();
    project.media.push(Shared::new(media));
}

/// A timeline `id` of `width` × `height`, with a track of picture and one of sound, each with
/// the clips of `video` and of `audio` (by their ids and media).
fn timeline(
    id: &str,
    (width, height): (u32, u32),
    video: &[(&str, &str)],
    audio: &[(&str, &str)],
) -> Timeline {
    let clips = |of: &[(&str, &str)]| -> Vec<Clip> {
        of.iter()
            .enumerate()
            .map(|(at, (clip, media))| {
                let start = i64::try_from(at).unwrap() * 100;
                Clip::of_media(
                    *clip,
                    *media,
                    Time {
                        ticks: 0,
                        scale: 15360,
                    },
                    start,
                    50,
                )
            })
            .collect()
    };
    let mut timeline = Timeline::new(id, id, Rate { num: 25, den: 1 });
    timeline.width = width;
    timeline.height = height;
    timeline.tracks = columbina_model::shared::shared([
        Track::new("V1", TrackKind::Video).with_clips(clips(video)),
        Track::new("A1", TrackKind::Audio).with_clips(clips(audio)),
    ]);
    timeline
}

/// `in_force` of each media of `project` that has one, by its id.
fn each_in_force(project: &Project) -> BTreeMap<String, SuperScale> {
    project
        .media
        .iter()
        .filter_map(|media| Some((media.id.clone(), in_force(project, media)?)))
        .collect()
}

#[test]
fn media_of_a_project_that_sets_no_super_scale_has_none_in_force() {
    let project = Project::sample();
    assert_eq!(in_force(&project, &project.media[0]), None);
    assert_eq!(in_force_all(&project), BTreeMap::new());
}

#[test]
fn the_media_s_own_super_scale_is_in_force_over_the_project_s() {
    let mut project = Project::sample();
    let own = SuperScale {
        factor: 2,
        enhanced: false,
        sharpness: 1.0,
        noise: 0.0,
    };
    project.media[0].ai.super_scale = Some(own.clone());
    assert_eq!(in_force(&project, &project.media[0]), Some(own.clone()));
    project.ai.output_super_scale = Some(output(OutputScale::X4));
    assert_eq!(in_force(&project, &project.media[0]), Some(own));
}

#[test]
fn the_project_s_output_scaling_of_a_factor_is_in_force_for_media_of_none_of_its_own() {
    let mut project = Project::sample();
    for (mode, factor) in [
        (OutputScale::X2, 2),
        (OutputScale::X3, 3),
        (OutputScale::X4, 4),
    ] {
        project.ai.output_super_scale = Some(output(mode));
        assert_eq!(
            in_force(&project, &project.media[0]),
            Some(of_output(factor)),
            "{mode:?}"
        );
    }
}

#[test]
fn auto_takes_the_least_factor_at_which_the_media_is_as_large_as_its_timeline() {
    let mut project = Project::sample();
    project.ai.output_super_scale = Some(output(OutputScale::Auto));
    // On the timeline of the sample, 1920 × 1080; 4 where not even 4 makes it as large.
    for ((width, height), factor) in [
        ((960, 540), 2),
        ((640, 360), 3),
        ((480, 270), 4),
        ((320, 180), 4),
        ((900, 540), 3),
    ] {
        sized(&mut project, 0, width, height);
        assert_eq!(factor_of(&project), Some(factor), "{width} × {height}");
    }
    let made = in_force(&project, &project.media[0]).unwrap();
    assert_eq!(made, of_output(3));
}

#[test]
fn auto_gives_none_where_the_media_is_more_than_half_as_wide_or_as_high_as_its_timeline() {
    let mut project = Project::sample();
    project.ai.output_super_scale = Some(output(OutputScale::Auto));
    for (width, height) in [
        (1920, 1080),
        (1280, 720),
        (961, 540),
        (960, 541),
        (480, 600),
    ] {
        sized(&mut project, 0, width, height);
        assert_eq!(factor_of(&project), None, "{width} × {height}");
    }
}

#[test]
fn auto_measures_the_largest_timeline_that_holds_a_clip_of_the_media_on_a_track_of_picture() {
    let mut project = Project::sample();
    project.ai.output_super_scale = Some(output(OutputScale::Auto));
    sized(&mut project, 0, 960, 540);
    assert_eq!(factor_of(&project), Some(2));
    // A larger timeline that shows other media does not count, nor one that only plays its
    // sound.
    added_media(&mut project, "m2");
    let big = timeline("t2", (3840, 2160), &[("c10", "m2")], &[("c11", "m1")]);
    project.timelines.push(Shared::new(big));
    assert_eq!(factor_of(&project), Some(2));
    // Shown on it, it is that timeline that the media is made as large as.
    let big = timeline("t3", (3840, 2160), &[("c12", "m1")], &[]);
    project.timelines.push(Shared::new(big));
    assert_eq!(factor_of(&project), Some(4));
    // A clip on a track that is off is held all the same.
    project.timelines[2].tracks[0].enabled = false;
    assert_eq!(factor_of(&project), Some(4));
    // The other media is shown on the larger timeline alone; media that no timeline shows has
    // no Auto.
    assert_eq!(
        in_force(&project, &project.media[1]).map(|scale| scale.factor),
        Some(4)
    );
    added_media(&mut project, "m9");
    assert_eq!(in_force(&project, &project.media[2]), None);
}

#[test]
fn of_timelines_of_one_area_auto_measures_the_first() {
    let mut project = Project::sample();
    project.ai.output_super_scale = Some(output(OutputScale::Auto));
    sized(&mut project, 0, 480, 480);
    // The sample's 1920 × 1080 holds it first; a 1080 × 1920 of the same area comes after.
    let tall = timeline("t2", (1080, 1920), &[("c10", "m1")], &[]);
    project.timelines.push(Shared::new(tall));
    assert_eq!(factor_of(&project), Some(4));
    project.timelines.swap(0, 1);
    // 480 × 480 against 1080 × 1920: 3 is as wide, and only 4 as high.
    assert_eq!(factor_of(&project), Some(4));
    sized(&mut project, 0, 540, 640);
    assert_eq!(factor_of(&project), Some(3));
    project.timelines.swap(0, 1);
    assert_eq!(factor_of(&project), None);
}

#[test]
fn auto_measures_the_media_upright() {
    let mut project = Project::sample();
    project.ai.output_super_scale = Some(output(OutputScale::Auto));
    sized(&mut project, 0, 960, 540);
    assert_eq!(factor_of(&project), Some(2));
    // Turned by a quarter, it is 540 wide and 960 high: more than half as high as 1080.
    for rotation in [90, 270] {
        project.media[0].facts.video.as_mut().unwrap().rotation = rotation;
        assert_eq!(factor_of(&project), None, "{rotation}");
    }
    project.media[0].facts.video.as_mut().unwrap().rotation = 180;
    assert_eq!(factor_of(&project), Some(2));
}

#[test]
fn a_still_sound_alone_and_camera_raw_have_no_super_scale_in_force() {
    let own = SuperScale {
        factor: 2,
        enhanced: false,
        sharpness: 0.5,
        noise: 0.5,
    };
    let mut project = Project::sample();
    project.media[0].ai.super_scale = Some(own.clone());
    project.ai.output_super_scale = Some(output(OutputScale::X2));
    assert_eq!(in_force(&project, &project.media[0]), Some(own));

    let mut still = project.clone();
    still.media[0].facts.video.as_mut().unwrap().still = true;
    assert_eq!(in_force(&still, &still.media[0]), None);

    let mut sound = project.clone();
    sound.media[0].facts.video = None;
    assert_eq!(in_force(&sound, &sound.media[0]), None);

    let mut raw = project.clone();
    raw.media[0].read_by = Some("acme-raw".into());
    assert_eq!(in_force(&raw, &raw.media[0]), None);
    assert_eq!(in_force_all(&raw), BTreeMap::new());
}

#[test]
fn in_force_all_is_in_force_of_each_media_in_every_mode() {
    let mut project = Project::sample();
    for id in ["m2", "m3", "m4", "m5"] {
        added_media(&mut project, id);
    }
    sized(&mut project, 1, 640, 360);
    sized(&mut project, 2, 480, 270);
    sized(&mut project, 3, 1280, 720);
    project.media[4].facts.video.as_mut().unwrap().still = true;
    project.media[2].ai.super_scale = Some(SuperScale {
        factor: 3,
        enhanced: true,
        sharpness: 0.3,
        noise: 0.6,
    });
    let big = timeline(
        "t2",
        (3840, 2160),
        &[("c10", "m2"), ("c11", "m4"), ("c12", "m5")],
        &[("c13", "m3")],
    );
    project.timelines.push(Shared::new(big));
    let small = timeline("t3", (1280, 720), &[("c14", "m3"), ("c15", "m1")], &[]);
    project.timelines.push(Shared::new(small));
    for mode in [
        None,
        Some(OutputScale::X2),
        Some(OutputScale::X3),
        Some(OutputScale::X4),
        Some(OutputScale::Auto),
    ] {
        project.ai.output_super_scale = mode.map(output);
        let all = in_force_all(&project);
        assert_eq!(all, each_in_force(&project), "{mode:?}");
        // A still has none; the third keeps its own whatever the project says.
        assert!(!all.contains_key("m5"), "{mode:?}");
        assert_eq!(all.get("m3").map(|scale| scale.factor), Some(3), "{mode:?}");
    }
    // Under Auto: m2 (640 × 360) on 3840 × 2160 takes 4, m4 (1280 × 720) 3, m1 on its own
    // timeline of 1920 × 1080 is no smaller than half, and m3 keeps its own.
    project.ai.output_super_scale = Some(output(OutputScale::Auto));
    let factors: Vec<(String, u8)> = in_force_all(&project)
        .into_iter()
        .map(|(media, scale)| (media, scale.factor))
        .collect();
    assert_eq!(
        factors,
        [
            ("m2".to_owned(), 4),
            ("m3".to_owned(), 3),
            ("m4".to_owned(), 3)
        ]
    );
}
