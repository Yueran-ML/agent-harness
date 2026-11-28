//! Captions as the timeline monitor draws them (AI Animated Subtitles): a track of subtitles with
//! a style draws its subtitle where its style puts it, its words as they are said at the frames
//! of the timeline; a track without one draws its subtitles as it did, to the bit, whatever the
//! other tracks hold; and Highlight BW shows no caption, as it shows no subtitle.
//!
//! The bounds below of counts of pixels are guesses until the tests run (the letters are those
//! of the fonts of the system):
//!
//! | bound | what |
//! |---|---|
//! | 20 | the fewest pixels, nearly whole, of a word of four letters 18 pixels high |

use std::hash::{DefaultHasher, Hash, Hasher};

use columbina_model::captions::{CaptionAnimation, CaptionStyle, CueWord};
use columbina_model::{Cue, Rgba, TextAlign};

use super::grades::{colour, grey, monitor, pixel, shown, timeline_of, ORANGE, TEAL};
use super::*;

/// The fewest pixels, nearly whole, of a word of four letters 18 pixels high (a guess).
const LETTERS: usize = 20;

/// White letters a tenth of the height of the picture high, the word being said red, the middle
/// of the block in the middle across and at `y` of the height down, its words come by
/// `animation`.
fn style(animation: CaptionAnimation, y: f64) -> CaptionStyle {
    CaptionStyle {
        font: String::new(),
        size: 0.1,
        color: Rgba([255, 255, 255, 255]),
        highlight: Rgba([255, 0, 0, 255]),
        outline: None,
        background: None,
        x: 0.5,
        y,
        align: TextAlign::Center,
        animation,
    }
}

/// A track of subtitles `id` of style `style` (none: drawn plainly), with one subtitle saying
/// "HHHH HHHH" from frame `start` for 20 frames, its two words said from frames 0 and 10 of it
/// for 10 frames each.
fn subtitled(id: &str, style: Option<CaptionStyle>, start: i64) -> Track {
    let mut track = Track::new(id, TrackKind::Subtitle);
    track.caption_style = style;
    track.cues = vec![Cue {
        id: format!("q{id}"),
        start,
        length: 20,
        text: "HHHH HHHH".into(),
        words: vec![
            CueWord {
                from: 0,
                to: 4,
                at: 0,
                length: 10,
            },
            CueWord {
                from: 5,
                to: 9,
                at: 10,
                length: 10,
            },
        ],
    }];
    track
}

/// What the pixels of a frame hash to.
fn hash(pixels: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    pixels.hash(&mut hasher);
    hasher.finish()
}

/// Of the rows `rows` of a frame 320 pixels wide: how many pixels are red and how many white, of
/// its left half, and then of its right half.
fn halves(frame: &[u8], rows: std::ops::Range<u32>) -> [usize; 4] {
    let mut found = [0; 4];
    for y in rows {
        for x in 0..320 {
            let [red, green, blue, _] = pixel(frame, 320, x, y);
            let side = if x < 160 { 0 } else { 2 };
            if red > 180 && green < 80 && blue < 80 {
                found[side] += 1;
            }
            if red > 180 && green > 180 && blue > 180 {
                found[side + 1] += 1;
            }
        }
    }
    found
}

#[test]
fn a_track_without_a_style_draws_its_subtitles_to_the_bit_whatever_the_other_tracks_hold() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut monitor = monitor(dir.path());
    let mut plain = timeline_of(vec![colour("c1", ORANGE, 0, 100)], 320, 180);
    plain.timelines[0]
        .tracks
        .push(subtitled("S1", None, 0).into());
    let alone = hash(&shown(&mut monitor, &plain, 5));
    // Beside it, a track with a style whose subtitle comes later, and one hidden whose subtitle
    // is at the frame.
    let mut beside = plain.clone();
    let mut hidden = subtitled("S3", Some(style(CaptionAnimation::Karaoke, 0.2)), 0);
    hidden.enabled = false;
    let timeline = &mut beside.timelines[0];
    timeline
        .tracks
        .push(subtitled("S2", Some(style(CaptionAnimation::Karaoke, 0.2)), 40).into());
    timeline.tracks.push(hidden.into());
    assert_eq!(hash(&shown(&mut monitor, &beside, 5)), alone);
    // Once a frame with a caption is drawn, the frame is drawn again as it was.
    let captioned = shown(&mut monitor, &beside, 45);
    assert_ne!(hash(&captioned), alone);
    assert_eq!(hash(&shown(&mut monitor, &beside, 5)), alone);
    assert_eq!(hash(&shown(&mut monitor, &plain, 5)), alone);
}

#[test]
fn a_track_with_a_style_draws_its_subtitle_where_the_style_puts_it_and_its_words_as_said() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut monitor = monitor(dir.path());
    let mut project = timeline_of(vec![], 320, 180);
    project.timelines[0]
        .tracks
        .push(subtitled("S1", Some(style(CaptionAnimation::WordHighlight, 0.2)), 100).into());
    // Frame 5 of the subtitle: the first word is being said. The block lies about row 36, its
    // letters 18 pixels high; nothing is at the bottom, where subtitles without a style are.
    let first = shown(&mut monitor, &project, 105);
    let [red_left, white_left, red_right, white_right] = halves(&first, 0..72);
    assert!(
        red_left > LETTERS && white_left == 0,
        "{:?}",
        halves(&first, 0..72)
    );
    assert!(
        red_right == 0 && white_right > LETTERS,
        "{:?}",
        halves(&first, 0..72)
    );
    assert_eq!(halves(&first, 120..180), [0; 4]);
    // Frame 15: the second.
    let second = shown(&mut monitor, &project, 115);
    let [red_left, white_left, red_right, white_right] = halves(&second, 0..72);
    assert!(
        red_left == 0 && white_left > LETTERS,
        "{:?}",
        halves(&second, 0..72)
    );
    assert!(
        red_right > LETTERS && white_right == 0,
        "{:?}",
        halves(&second, 0..72)
    );
    // Nothing before the subtitle, nor after it.
    assert_eq!(halves(&shown(&mut monitor, &project, 99), 0..180), [0; 4]);
    assert_eq!(halves(&shown(&mut monitor, &project, 120), 0..180), [0; 4]);
}

#[test]
fn highlight_bw_shows_the_key_of_a_node_without_captions_as_without_subtitles() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut monitor = monitor(dir.path());
    // A clip graded by one node, half as large, in the middle; a caption at the top, above it.
    let mut graded = colour("c1", TEAL, 0, 200);
    graded.grade = grey();
    graded.transform.scale = 0.5.into();
    let mut project = timeline_of(vec![graded], 320, 180);
    project.timelines[0]
        .tracks
        .push(subtitled("S1", Some(style(CaptionAnimation::WordHighlight, 0.1)), 100).into());
    let shown_plainly = shown(&mut monitor, &project, 105);
    assert_ne!(halves(&shown_plainly, 0..30), [0; 4]);
    // The key of the node, white where the clip is, and nothing above it.
    monitor.status.highlight = Some(Highlight {
        mode: crate::highlight::Mode::Bw,
        grade: columbina_model::grade::Target::Clip {
            timeline: "t1".into(),
            clip: "c1".into(),
        },
        node: "n1".into(),
    });
    let keyed = shown(&mut monitor, &project, 105);
    assert_eq!(halves(&keyed, 0..30), [0; 4]);
    assert_ne!(halves(&keyed, 60..120), [0; 4], "the key of the clip");
}
