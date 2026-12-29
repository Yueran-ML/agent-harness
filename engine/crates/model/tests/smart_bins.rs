//! Which media falls in a smart bin (`smart_bin::matches`, video spec §3.4): each field and test
//! of a rule against what the project holds of media, Match All and Match Any, and the text of a
//! transcript as the caller gives it.
//!
//! No bound of these tests is guessed: every answer is told exactly.

use clavilux_model::smart_bin::{matches, SmartBin};
use clavilux_model::sound_class::SoundClass;
use clavilux_model::{Project, Rate, Shared, Time};
use serde_json::{json, Value};

/// A class of sound, as the project writes it.
fn class(category: &str, labels: &[&str], model: &str) -> SoundClass {
    serde_json::from_value(json!({"category": category, "labels": labels, "model": model})).unwrap()
}

/// A smart bin of `rules`, each a field, a test and a value; of Match All where `all`.
fn bin(all: bool, rules: &[[&str; 3]]) -> SmartBin {
    let rules: Vec<Value> = rules
        .iter()
        .map(|[field, test, value]| json!({"field": field, "test": test, "value": value}))
        .collect();
    serde_json::from_value(json!({"id": "f1", "name": "Bin", "all": all, "rules": rules})).unwrap()
}

/// Three media: a talk (`m1`: the sample's, a picture of 1920 × 1080 at 25 frames a second in
/// H.264 with sound in AAC, ten seconds; camera A, take 3; Ada seen in it; its sound dialogue,
/// labelled speech in a small room), a song (`m2`: sound alone in PCM, three minutes; its sound
/// music, labelled music and guitar) and a photo (`m3`: a still of 4000 × 3000 in PNG turned a
/// quarter, ten seconds, of no sound and no class); and the people Ada and one not named.
fn project() -> Project {
    let mut project = Project::sample();
    let talk = (*project.media[0]).clone();
    let mut song = talk.clone();
    "m2".clone_into(&mut song.id);
    "song.wav".clone_into(&mut song.name);
    "C:/media/song.wav".clone_into(&mut song.path);
    song.facts.video = None;
    song.facts.duration = Time {
        ticks: 180 * 48_000,
        scale: 48_000,
    };
    if let Some(audio) = song.facts.audio.as_mut() {
        "pcm_s16le".clone_into(&mut audio.codec);
    }
    let mut photo = talk;
    "m3".clone_into(&mut photo.id);
    "photo.png".clone_into(&mut photo.name);
    "C:/media/photo.png".clone_into(&mut photo.path);
    photo.facts.audio = None;
    if let Some(video) = photo.facts.video.as_mut() {
        video.still = true;
        "png".clone_into(&mut video.codec);
        video.width = 4000;
        video.height = 3000;
        video.rotation = 90;
    }
    project.media.push(Shared::new(song));
    project.media.push(Shared::new(photo));
    project.ai.people =
        serde_json::from_value(json!([{"id": "pe-1", "name": "Ada"}, {"id": "pe-2"}])).unwrap();
    let talk = Shared::make_mut(&mut project.media[0]);
    talk.slate.camera = Some("A".to_owned());
    talk.slate.take = Some("3".to_owned());
    talk.ai.people = vec!["pe-1".to_owned()];
    talk.ai.sound = Some(class(
        "dialogue",
        &["Speech", "Inside, small room"],
        "yamnet/1",
    ));
    Shared::make_mut(&mut project.media[1]).ai.sound =
        Some(class("music", &["Music", "Guitar"], "yamnet/1"));
    project
}

/// Whether each of the media of `project` falls in a bin of the one rule `rule`, without the text
/// of any transcript.
fn matched(project: &Project, rule: [&str; 3]) -> Vec<bool> {
    let one = bin(true, &[rule]);
    project
        .media
        .iter()
        .map(|media| matches(project, &one, media, None))
        .collect()
}

#[test]
fn every_field_and_test_of_a_rule_reads_what_the_project_holds_of_media() {
    let project = project();
    let table: Vec<([&str; 3], [bool; 3])> = vec![
        (["name", "contains", "song"], [false, true, false]),
        (["name", "is", "TALK.MP4"], [true, false, false]),
        (["name", "starts_with", "pho"], [false, false, true]),
        (["name", "excludes", ".png"], [true, true, false]),
        (["name", "is_not", "song.wav"], [true, false, true]),
        (["camera", "is", "a"], [true, false, false]),
        (["camera", "is", ""], [false, true, true]),
        (["angle", "starts_with", ""], [true, true, true]),
        (["scene", "contains", "1"], [false, false, false]),
        (["shot", "is_not", "2"], [true, true, true]),
        (["take", "above", "2"], [true, false, false]),
        (["take", "below", "3"], [false, false, false]),
        (["take", "above", "two"], [false, false, false]),
        (["people", "is", "ada"], [true, false, false]),
        (["people", "is_not", "Ada"], [false, true, true]),
        (["people", "is", ""], [false, false, false]),
        (["people", "contains", ""], [true, false, false]),
        (["people", "excludes", ""], [false, true, true]),
        (["people", "starts_with", "AD"], [true, false, false]),
        (["sound_category", "is", "Dialogue"], [true, false, false]),
        (["sound_category", "is", ""], [false, false, true]),
        (["sound_category", "is_not", "music"], [true, false, true]),
        (["sound_label", "contains", "guitar"], [false, true, false]),
        (
            ["sound_label", "is", "inside, small room"],
            [true, false, false],
        ),
        (["sound_label", "excludes", "speech"], [false, true, true]),
        (["codec", "is", "h264"], [true, false, false]),
        (["codec", "is", "aac"], [false, false, false]),
        (["codec", "starts_with", "pcm"], [false, true, false]),
        (["codec", "is", "PNG"], [false, false, true]),
        (["rate", "is", "25"], [true, false, false]),
        (["rate", "is_not", "25"], [false, false, false]),
        (["rate", "is_not", "24"], [true, false, false]),
        (["rate", "above", "24"], [true, false, false]),
        (["rate", "below", "30"], [true, false, false]),
        (["rate", "contains", "2"], [true, false, false]),
        (["duration", "above", "60"], [false, true, false]),
        (["duration", "is", "10"], [true, false, true]),
        (["duration", "is_not", "10"], [false, true, false]),
        (["duration", "below", "10.5"], [true, false, true]),
        (["duration", "starts_with", "18"], [false, true, false]),
        (["width", "is", "3000"], [false, false, true]),
        (["height", "is", "4000"], [false, false, true]),
        (["height", "above", "1000"], [true, false, true]),
        (["width", "contains", "19"], [true, false, false]),
        (["width", "excludes", "19"], [false, false, true]),
        (["kind", "is", "still"], [false, false, true]),
        (["kind", "is", "VIDEO"], [true, false, false]),
        (["kind", "is_not", "video"], [false, true, true]),
        (["kind", "above", "1"], [false, false, false]),
    ];
    for (rule, expected) in table {
        assert_eq!(matched(&project, rule), expected, "{rule:?}");
    }
}

#[test]
fn approximate_frame_rate_matches_are_neither_above_nor_below() {
    let mut project = project();
    for (num, text) in [(24000, "23.976"), (30000, "29.97"), (60000, "59.94")] {
        Shared::make_mut(&mut project.media[0])
            .facts
            .video
            .as_mut()
            .unwrap()
            .rate = Rate { num, den: 1001 };
        assert!(matched(&project, ["rate", "is", text])[0]);
        assert!(!matched(&project, ["rate", "above", text])[0]);
        assert!(!matched(&project, ["rate", "below", text])[0]);
    }
}

#[test]
fn a_rate_is_compared_as_a_number_within_five_thousandths_and_as_text_as_it_is_shown() {
    let mut project = project();
    if let Some(video) = Shared::make_mut(&mut project.media[0]).facts.video.as_mut() {
        video.rate = Rate {
            num: 24_000,
            den: 1001,
        };
    }
    let talk = |rule: [&str; 3]| matched(&project, rule)[0];
    assert!(talk(["rate", "is", "23.98"]));
    assert!(talk(["rate", "is", "23.976"]));
    assert!(!talk(["rate", "is", "24"]));
    assert!(talk(["rate", "is_not", "24"]));
    assert!(talk(["rate", "below", "24"]));
    assert!(talk(["rate", "starts_with", "23.9"]));
    assert!(talk(["rate", "contains", "976"]));
    assert!(!talk(["rate", "contains", "9760"]));
    assert!(!talk(["rate", "is", "fast"]));
    assert!(!talk(["rate", "is_not", "fast"]));
}

#[test]
fn a_duration_is_read_in_seconds_of_its_own_scale() {
    let mut project = project();
    Shared::make_mut(&mut project.media[0]).facts.duration = Time {
        ticks: 150_600,
        scale: 15_000,
    };
    let talk = |rule: [&str; 3]| matched(&project, rule)[0];
    assert!(talk(["duration", "is", "10.04"]));
    assert!(talk(["duration", "starts_with", "10.04"]));
    assert!(!talk(["duration", "is", "10"]));
    assert!(talk(["duration", "above", "10"]));
}

#[test]
fn a_rule_of_a_transcript_fails_without_its_text_and_tests_it_where_it_is_given() {
    let project = project();
    let talk = &project.media[0];
    let has = bin(true, &[["transcript", "contains", "hello"]]);
    let lacks = bin(true, &[["transcript", "excludes", "bye"]]);
    assert!(!matches(&project, &has, talk, None));
    assert!(!matches(&project, &lacks, talk, None));
    assert!(matches(&project, &has, talk, Some("Hello world.")));
    assert!(matches(&project, &lacks, talk, Some("Hello world.")));
    assert!(!matches(&project, &has, talk, Some("Bye now.")));
    let whole = bin(true, &[["transcript", "is", "hello WORLD."]]);
    assert!(matches(&project, &whole, talk, Some("Hello world.")));
}

#[test]
fn match_all_needs_every_rule_and_match_any_one_of_them() {
    let project = project();
    let of = |bin: &SmartBin| -> Vec<bool> {
        project
            .media
            .iter()
            .map(|media| matches(&project, bin, media, None))
            .collect()
    };
    let all = bin(
        true,
        &[["kind", "is", "audio"], ["sound_category", "is", "music"]],
    );
    assert_eq!(of(&all), [false, true, false]);
    let any = bin(
        false,
        &[
            ["kind", "is", "still"],
            ["sound_category", "is", "dialogue"],
        ],
    );
    assert_eq!(of(&any), [true, false, true]);
    let neither = bin(true, &[["kind", "is", "audio"], ["kind", "is", "still"]]);
    assert_eq!(of(&neither), [false, false, false]);
    let either = bin(false, &[["kind", "is", "audio"], ["kind", "is", "still"]]);
    assert_eq!(of(&either), [false, true, true]);
}

#[test]
fn a_value_is_taken_without_the_white_space_at_its_ends() {
    let project = project();
    assert_eq!(
        matched(&project, ["name", "is", "  talk.mp4 "]),
        [true, false, false]
    );
    assert_eq!(
        matched(&project, ["width", "is", " 1920 "]),
        [true, false, false]
    );
}

#[test]
fn the_people_of_media_are_read_by_the_names_that_the_project_gives_them_now() {
    let mut project = project();
    project.ai.people[0].name = "Grace".to_owned();
    assert_eq!(
        matched(&project, ["people", "is", "ada"]),
        [false, false, false]
    );
    assert_eq!(
        matched(&project, ["people", "is", "grace"]),
        [true, false, false]
    );
}
