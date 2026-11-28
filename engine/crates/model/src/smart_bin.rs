/// Two numbers that a rule compares are one where they differ by less than this: a rate of
/// 24000/1001 frames a second is 23.976, and 23.98, but not 24.
const NEAR: f64 = 0.005;

/// Whether `media` falls in `bin`: every rule of the bin holds of it (Match All, `all`), or one
/// of them does (Match Any). Each rule is tested against what the project holds of the media,
/// text compared without case (Unicode lower case) and numbers parsed from `value`, which is
/// taken without the white space at its ends.
///
/// What a rule reads of media, by its field:
///
/// - `name`; the `camera`, `angle`, `scene`, `shot` and `take` of its slate; its `codec`, that of
///   its picture, else of its sound; and its `kind`, `video` (a picture that moves), `audio`
///   (sound alone) or `still`: one text, empty where it is not set.
/// - `sound_category`: the category of the class of its sound as the project writes it
///   (`dialogue`, `effect`, `music`, `silence`, `uncategorized`), empty where it has no class.
/// - `people` and `sound_label`: the names of the named people seen in it, and the labels of its
///   sound, each a text of its own; none where it has none.
/// - `transcript`: `transcript_text`, the text of its transcript as the caller read it. Without
///   it the rule fails, whatever its test.
/// - `rate` (frames a second of a picture that moves), `duration` (seconds), `width` and
///   `height` (pixels of its picture as it is held upright, turned by its rotation): a number,
///   shown as text with at most three decimals (`23.976`, `10`). Media that has none (the rate of
///   sound alone or of a still, the width of sound alone) fails the rule, whatever its test.
///
/// How a rule tests the texts that it reads:
///
/// - `is`, `contains` and `starts_with` hold where one of them is the value, holds it or begins
///   with it; `is_not` and `excludes` where none of them is or holds it. So media of no people
///   is in a bin of `people is_not Ada` and of `people excludes ""`, never in one of `people is
///   ""`.
/// - `above` and `below` hold where one of them is a number above or below the value; neither
///   holds of a value that is not a number.
///
/// And the number that it reads: `is`, `is_not`, `above` and `below` compare it with the value
/// as numbers, two numbers less than 0.005 apart being one, and none of them holds of a value
/// that is not a number; `contains`, `excludes` and `starts_with` test its text as shown.
#[must_use]
pub fn matches(
    project: &Project,
    bin: &SmartBin,
    media: &Media,
    transcript_text: Option<&str>,
) -> bool {
    let holds = |rule: &Rule| rule_holds(project, rule, media, transcript_text);
    if bin.all {
        bin.rules.iter().all(holds)
    } else {
        bin.rules.iter().any(holds)
    }
}

/// What a rule reads of media ([`matches`]).
enum Read<'a> {
    /// Texts: one of a field of one text, any number of people and of labels.
    Texts(Vec<&'a str>),
    /// A number.
    Number(f64),
    /// Nothing: the media has none of the field.
    Nothing,
}

/// Whether `rule` holds of `media` ([`matches`]).
fn rule_holds(
    project: &Project,
    rule: &Rule,
    media: &Media,
    transcript_text: Option<&str>,
) -> bool {
    let value = rule.value.trim();
    match read(project, rule.field, media, transcript_text) {
        Read::Texts(texts) => texts_hold(rule.test, &texts, value),
        Read::Number(number) => number_holds(rule.test, number, value),
        Read::Nothing => false,
    }
}

/// What a rule of `field` reads of `media` ([`matches`]).
fn read<'a>(
    project: &'a Project,
    field: RuleField,
    media: &'a Media,
    transcript_text: Option<&'a str>,
) -> Read<'a> {
    let one = |text: &'a str| Read::Texts(vec![text]);
    let slate = |text: &'a Option<String>| one(text.as_deref().unwrap_or_default());
    let picture = media.facts.video.as_ref();
    match field {
        RuleField::Name => one(&media.name),
        RuleField::Camera => slate(&media.slate.camera),
        RuleField::Angle => slate(&media.slate.angle),
        RuleField::Scene => slate(&media.slate.scene),
        RuleField::Shot => slate(&media.slate.shot),
        RuleField::Take => slate(&media.slate.take),
        RuleField::People => Read::Texts(
            media
                .ai
                .people
                .iter()
                .filter_map(|id| project.ai.people.iter().find(|person| person.id == *id))
                .map(|person| person.name.as_str())
                .filter(|name| !name.is_empty())
                .collect(),
        ),
        RuleField::SoundCategory => one(category_of(media)),
        RuleField::SoundLabel => Read::Texts(
            media
                .ai
                .sound
                .iter()
                .flat_map(|sound| &sound.labels)
                .map(String::as_str)
                .collect(),
        ),
        RuleField::Transcript => transcript_text.map_or(Read::Nothing, one),
        RuleField::Codec => one(codec_of(media)),
        RuleField::Rate => picture
            .filter(|video| !video.still && video.rate.den > 0)
            .map_or(Read::Nothing, |video| {
                Read::Number(f64::from(video.rate.num) / f64::from(video.rate.den))
            }),
        RuleField::Duration => seconds_of(media.facts.duration).map_or(Read::Nothing, Read::Number),
        RuleField::Width => picture.map_or(Read::Nothing, |video| {
            Read::Number(f64::from(upright(video).0))
        }),
        RuleField::Height => picture.map_or(Read::Nothing, |video| {
            Read::Number(f64::from(upright(video).1))
        }),
        RuleField::Kind => one(kind_text(media)),
    }
}

/// Whether the texts that a rule read pass its test against `value` ([`matches`]).
fn texts_hold(test: RuleTest, texts: &[&str], value: &str) -> bool {
    let value = value.to_lowercase();
    let mut lower = texts.iter().map(|text| text.to_lowercase());
    match test {
        RuleTest::Is => lower.any(|text| text == value),
        RuleTest::IsNot => lower.all(|text| text != value),
        RuleTest::Contains => lower.any(|text| text.contains(&value)),
        RuleTest::Excludes => lower.all(|text| !text.contains(&value)),
        RuleTest::StartsWith => lower.any(|text| text.starts_with(&value)),
        RuleTest::Above => number_in(&value).is_some_and(|given| {
            texts
                .iter()
                .filter_map(|text| number_in(text))
                .any(|number| number > given)
        }),
        RuleTest::Below => number_in(&value).is_some_and(|given| {
            texts
                .iter()
                .filter_map(|text| number_in(text))
                .any(|number| number < given)
        }),
    }
}

/// Whether the number that a rule read passes its test against `value` ([`matches`]).
fn number_holds(test: RuleTest, number: f64, value: &str) -> bool {
    let given = number_in(value);
    let value = value.to_lowercase();
    match test {
        RuleTest::Is => given.is_some_and(|given| (number - given).abs() < NEAR),
        RuleTest::IsNot => given.is_some_and(|given| (number - given).abs() >= NEAR),
        RuleTest::Above => given.is_some_and(|given| number > given),
        RuleTest::Below => given.is_some_and(|given| number < given),
        RuleTest::Contains => shown(number).contains(&value),
        RuleTest::Excludes => !shown(number).contains(&value),
        RuleTest::StartsWith => shown(number).starts_with(&value),
    }
}

/// The number that `text` is, without the white space at its ends; none where it is none, or
/// not a finite one.
fn number_in(text: &str) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())
}

/// A number as a rule shows it: at most three decimals, none that is nought (`23.976`, `29.97`,
/// `10`), as the pool shows a rate.
fn shown(number: f64) -> String {
    let text = format!("{number:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The seconds of `duration`; none of a duration of no scale.
#[allow(
    clippy::cast_precision_loss,
    reason = "the ticks of the duration of media, far within 2^53"
)]
fn seconds_of(duration: crate::time::Time) -> Option<f64> {
    (duration.scale > 0).then(|| duration.ticks as f64 / f64::from(duration.scale))
}

/// The width and the height of `video` as its picture is held upright: turned by a quarter, its
/// sides change places.
fn upright(video: &crate::project::VideoFacts) -> (u32, u32) {
    if matches!(video.rotation, 90 | 270) {
        (video.height, video.width)
    } else {
        (video.width, video.height)
    }
}

/// The codec of the picture of `media`, else of its sound; empty of media of neither.
fn codec_of(media: &Media) -> &str {
    let picture = media.facts.video.as_ref().map(|video| video.codec.as_str());
    let sound = || media.facts.audio.as_ref().map(|audio| audio.codec.as_str());
    picture.or_else(sound).unwrap_or_default()
}

/// The category of the class of the sound of `media` as the project writes it; empty of media
/// of no class.
fn category_of(media: &Media) -> &'static str {
    media
        .ai
        .sound
        .as_ref()
        .map_or("", |sound| category_text(sound.category))
}

/// What media is, as a rule of `kind` reads it and as the pool tells it: `still`, `video` or
/// `audio`.
fn kind_text(media: &Media) -> &'static str {
    match &media.facts.video {
        Some(video) if video.still => "still",
        Some(_) => "video",
        None => "audio",
    }
}

/// A category of sound as the project writes it.
fn category_text(category: crate::sound_class::SoundCategory) -> &'static str {
    use crate::sound_class::SoundCategory;
    match category {
        SoundCategory::Dialogue => "dialogue",
        SoundCategory::Effect => "effect",
        SoundCategory::Music => "music",
        SoundCategory::Silence => "silence",
        SoundCategory::Uncategorized => "uncategorized",
    }
}
