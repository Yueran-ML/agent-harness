//! Captions, the subtitles of a track of subtitles with a style (AI Animated Subtitles), composed
//! on the graphics card and read back: their words as their animation draws them at each frame
//! of their subtitle, a subtitle without words whole, each where its style puts it with its
//! outline and its box, and subtitles without a style drawn to the bit as they were beside them.
//! Without an adapter the tests are skipped, unless `COLUMBINA_REQUIRE_GPU` is 1.
//!
//! The bounds below of counts and lengths of pixels are guesses until the tests run (the letters
//! are those of the fonts of the system):
//!
//! | bound | what |
//! |---|---|
//! | 20 ([`LETTERS`]) | the fewest pixels, nearly whole, of a word of four letters 18 pixels high |
//! | 10 | the fewest dark pixels of an outline 2.7 pixels wide about such letters |
//! | 100 | the fewest grey pixels of the box of such a caption |
//! | 0.3 to 0.75 | how wide a word is drawn as it begins under Pop, of its width |
//! | 2 | how far, in pixels, the middle of the box of a caption lies from where its style puts it |

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use columbina_compose::captions::Caption;
use columbina_compose::{gpu_for_tests, Compositor, Gpu, Scene, Target};
use columbina_media::Picture;
use columbina_model::captions::{
    CaptionAnimation, CaptionBox, CaptionOutline, CaptionStyle, CueWord,
};
use columbina_model::project::{Cue, Rgba, TextAlign};
use columbina_model::Rate;

/// The fewest pixels, nearly whole, of a word of four letters 18 pixels high (a guess).
const LETTERS: usize = 20;

/// 25 frames a second.
const RATE: Rate = Rate { num: 25, den: 1 };

/// The canvas: letters a tenth of its height are 18 pixels high.
const SIZE: (u32, u32) = (320, 180);

/// White letters a tenth of the height of the picture high, the word being said red, the middle
/// of the block in the middle of the picture, its words come by `animation`.
fn styled(animation: CaptionAnimation) -> CaptionStyle {
    CaptionStyle {
        font: String::new(),
        size: 0.1,
        color: Rgba([255, 255, 255, 255]),
        highlight: Rgba([255, 0, 0, 255]),
        outline: None,
        background: None,
        x: 0.5,
        y: 0.5,
        align: TextAlign::Center,
        animation,
    }
}

/// A subtitle from frame 0 for 30 frames saying "HHHH HHHH", with its two words of four letters
/// said from frames 0 and 10 for 10 frames each where `worded`, and without words where not.
fn cue(worded: bool) -> Cue {
    let word = |from, to, at| CueWord {
        from,
        to,
        at,
        length: 10,
    };
    Cue {
        id: "q1".into(),
        start: 0,
        length: 30,
        text: "HHHH HHHH".into(),
        words: if worded {
            vec![word(0, 4, 0), word(5, 9, 10)]
        } else {
            Vec::new()
        },
    }
}

/// The caption of [`cue`] at frame `frame`, in `style`.
fn caption(style: &CaptionStyle, worded: bool, frame: i64) -> Caption {
    Caption::of(style, &cue(worded), frame, RATE, SIZE)
}

/// A frame of nothing but `captions`.
fn captioned(captions: Vec<Caption>) -> Scene {
    Scene {
        width: SIZE.0,
        height: SIZE.1,
        captions,
        ..Scene::default()
    }
}

/// `scene` drawn in a preview, read back: R, G, B and A of 8 bits a pixel.
fn preview(gpu: &Arc<Gpu>, compositor: &mut Compositor, scene: &Scene) -> Vec<u8> {
    let target = Target::preview(gpu, scene.width, scene.height).unwrap();
    compositor.render(scene, &target).unwrap();
    target.read_rgba().unwrap()
}

/// The pixel at `x`, `y` of a frame of [`SIZE`].
fn pixel(frame: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = 4 * (y * SIZE.0 + x) as usize;
    frame[at..at + 4].try_into().unwrap()
}

fn is_red(pixel: [u8; 4]) -> bool {
    pixel[0] > 180 && pixel[1] < 80 && pixel[2] < 80
}

fn is_white(pixel: [u8; 4]) -> bool {
    pixel[..3].iter().all(|channel| *channel > 180)
}

fn is_lit(pixel: [u8; 4]) -> bool {
    pixel[..3].iter().any(|channel| *channel > 0)
}

/// x0, y0, x1, y1 of the pixels of a frame that `keep` keeps (by their place and themselves), the
/// last beyond, and how many it keeps; x0 above x1 where it keeps none.
fn bounds(frame: &[u8], keep: impl Fn(u32, u32, [u8; 4]) -> bool) -> ([u32; 4], usize) {
    let mut found = [u32::MAX, u32::MAX, 0, 0];
    let mut count = 0;
    for y in 0..SIZE.1 {
        for x in 0..SIZE.0 {
            if keep(x, y, pixel(frame, x, y)) {
                found = [
                    found[0].min(x),
                    found[1].min(y),
                    found[2].max(x + 1),
                    found[3].max(y + 1),
                ];
                count += 1;
            }
        }
    }
    (found, count)
}

/// Whether a pixel at `x` is of the right half of a frame.
fn right(x: u32) -> bool {
    x >= SIZE.0 / 2
}

/// How many pixels are red and how many white, of the left half of a frame, and then of its
/// right half.
fn halves(frame: &[u8]) -> [usize; 4] {
    [
        bounds(frame, |x, _, pixel| !right(x) && is_red(pixel)).1,
        bounds(frame, |x, _, pixel| !right(x) && is_white(pixel)).1,
        bounds(frame, |x, _, pixel| right(x) && is_red(pixel)).1,
        bounds(frame, |x, _, pixel| right(x) && is_white(pixel)).1,
    ]
}

/// What the pixels of a frame hash to.
fn hash(frame: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    frame.hash(&mut hasher);
    hasher.finish()
}

fn assert_no_errors(gpu: &Gpu) {
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

#[test]
fn the_word_being_said_is_drawn_in_the_highlight_on_its_frames_alone() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let style = styled(CaptionAnimation::WordHighlight);
    let mut at = |frame: i64| {
        let drawn = captioned(vec![caption(&style, true, frame)]);
        halves(&preview(&gpu, &mut compositor, &drawn))
    };
    // Frame 5: the first word is being said, red; the second is white.
    let [red_left, white_left, red_right, white_right] = at(5);
    assert!(
        red_left > LETTERS && white_left == 0,
        "{red_left} {white_left}"
    );
    assert!(
        red_right == 0 && white_right > LETTERS,
        "{red_right} {white_right}"
    );
    // Frame 15: the second.
    let [red_left, white_left, red_right, white_right] = at(15);
    assert!(
        red_left == 0 && white_left > LETTERS,
        "{red_left} {white_left}"
    );
    assert!(
        red_right > LETTERS && white_right == 0,
        "{red_right} {white_right}"
    );
    // Frame 25, after its words: neither.
    let [red_left, white_left, red_right, white_right] = at(25);
    assert!(red_left == 0 && red_right == 0, "{red_left} {red_right}");
    assert!(white_left > LETTERS && white_right > LETTERS);
    assert_no_errors(&gpu);
}

#[test]
fn karaoke_fills_the_words_said_and_the_one_being_said_from_its_left() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    // Frame 15: the first word said, a little more than half of the second.
    let style = styled(CaptionAnimation::Karaoke);
    let frame = preview(
        &gpu,
        &mut compositor,
        &captioned(vec![caption(&style, true, 15)]),
    );
    let [red_left, white_left, red_right, white_right] = halves(&frame);
    assert!(
        red_left > LETTERS && white_left == 0,
        "{red_left} {white_left}"
    );
    assert!(
        red_right > 0 && white_right > 0,
        "{red_right} {white_right}"
    );
    // Of the second word, the red lies on the left of the white.
    let (red, _) = bounds(&frame, |x, _, pixel| right(x) && is_red(pixel));
    let (white, _) = bounds(&frame, |x, _, pixel| right(x) && is_white(pixel));
    assert!(red[2] <= white[0] + 1, "{red:?} {white:?}");
    assert_no_errors(&gpu);
}

#[test]
fn word_by_word_and_pop_draw_no_word_before_it_is_said() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    // Word by Word, frame 5: the first word alone.
    let by_word = styled(CaptionAnimation::WordByWord);
    let frame = preview(
        &gpu,
        &mut compositor,
        &captioned(vec![caption(&by_word, true, 5)]),
    );
    let (_, left_lit) = bounds(&frame, |x, _, pixel| !right(x) && is_white(pixel));
    let (_, right_lit) = bounds(&frame, |x, _, pixel| right(x) && is_lit(pixel));
    assert!(
        left_lit > LETTERS && right_lit == 0,
        "{left_lit} {right_lit}"
    );
    // Pop: at frame 5 the second word is not drawn either; at frame 10 it begins, smaller than
    // it is at frame 20.
    let pop = styled(CaptionAnimation::Pop);
    let mut width = |frame: i64| {
        let drawn = preview(
            &gpu,
            &mut compositor,
            &captioned(vec![caption(&pop, true, frame)]),
        );
        let (found, count) = bounds(&drawn, |x, _, pixel| right(x) && pixel[0] > 128);
        (found[2].saturating_sub(found[0]), count)
    };
    assert_eq!(width(5), (0, 0));
    let (begun, _) = width(10);
    let (grown, count) = width(20);
    assert!(count > LETTERS, "{count}");
    let share = f64::from(begun) / f64::from(grown);
    assert!((0.3..=0.75).contains(&share), "{begun} of {grown}");
    assert_no_errors(&gpu);
}

#[test]
fn a_subtitle_without_words_is_drawn_whole_and_never_highlighted() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    for animation in [
        CaptionAnimation::WordHighlight,
        CaptionAnimation::Karaoke,
        CaptionAnimation::Pop,
        CaptionAnimation::WordByWord,
    ] {
        let style = styled(animation);
        for frame in [0, 5, 15] {
            let drawn = preview(
                &gpu,
                &mut compositor,
                &captioned(vec![caption(&style, false, frame)]),
            );
            let [red_left, white_left, red_right, white_right] = halves(&drawn);
            assert!(
                red_left == 0 && red_right == 0,
                "{animation:?} at {frame}: {red_left} {red_right}"
            );
            assert!(
                white_left > LETTERS && white_right > LETTERS,
                "{animation:?} at {frame}: {white_left} {white_right}"
            );
        }
    }
    assert_no_errors(&gpu);
}

#[test]
fn a_caption_is_drawn_where_its_style_puts_it_with_its_outline_and_its_box() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let mut style = styled(CaptionAnimation::None);
    (style.x, style.y) = (0.25, 0.3);
    style.outline = Some(CaptionOutline {
        color: Rgba([0, 0, 0, 255]),
        width: 0.15,
    });
    style.background = Some(CaptionBox {
        color: Rgba([128, 128, 128, 255]),
        padding: 0.5,
        radius: 0.0,
    });
    let frame = preview(
        &gpu,
        &mut compositor,
        &captioned(vec![caption(&style, true, 5)]),
    );
    // All that is drawn, of which the box is the outermost: its middle at a quarter of the width
    // and 0.3 of the height.
    let (lit, _) = bounds(&frame, |_, _, pixel| is_lit(pixel));
    let middle = (
        f64::from(lit[0] + lit[2]) / 2.0,
        f64::from(lit[1] + lit[3]) / 2.0,
    );
    assert!(
        (middle.0 - 80.0).abs() <= 2.0 && (middle.1 - 54.0).abs() <= 2.0,
        "{lit:?}"
    );
    // Within it the box, grey; the letters, white; and their outline, dark.
    let within = |x: u32, y: u32| (lit[0]..lit[2]).contains(&x) && (lit[1]..lit[3]).contains(&y);
    let grey = |pixel: [u8; 4]| pixel[..3].iter().all(|channel| channel.abs_diff(128) <= 2);
    let (_, boxed) = bounds(&frame, |_, _, pixel| grey(pixel));
    let (_, white) = bounds(&frame, |_, _, pixel| is_white(pixel));
    let (_, dark) = bounds(&frame, |x, y, pixel| {
        within(x, y) && pixel[..3].iter().all(|channel| *channel < 40)
    });
    assert!(boxed > 100, "{boxed} grey");
    assert!(white > LETTERS && dark > 10, "{white} white, {dark} dark");
    assert_no_errors(&gpu);
}

#[test]
fn plain_subtitles_are_drawn_to_the_bit_beside_captions_and_neither_is_in_an_export() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let mut plain = captioned(Vec::new());
    plain.subtitles = vec!["Plain subtitles".into()];
    let alone = preview(&gpu, &mut compositor, &plain);
    // With a caption at the top: the subtitles at the bottom are drawn as they were.
    let mut style = styled(CaptionAnimation::Karaoke);
    style.y = 0.2;
    let mut both = plain.clone();
    both.captions = vec![caption(&style, true, 15)];
    let with = preview(&gpu, &mut compositor, &both);
    let bottom = 4 * 120 * SIZE.0 as usize;
    assert_eq!(hash(&with[bottom..]), hash(&alone[bottom..]));
    assert_ne!(hash(&with[..bottom]), hash(&alone[..bottom]));
    // And alone again, once a caption was drawn, to the bit as they were.
    assert_eq!(hash(&preview(&gpu, &mut compositor, &plain)), hash(&alone));
    // An export draws neither: black.
    let target = Target::export(&gpu, SIZE.0, SIZE.1, 8).unwrap();
    compositor.render(&both, &target).unwrap();
    let mut picture = Picture::default();
    target.read_picture(&mut picture).unwrap();
    for y in 0..SIZE.1 as usize {
        for x in 0..SIZE.0 as usize {
            assert_eq!(picture.luma[y * picture.luma_stride + x], 16, "({x}, {y})");
        }
    }
    assert_no_errors(&gpu);
}
