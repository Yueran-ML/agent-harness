//! The presets that come with the studio: 24 looks in six groups, each made of the sliders of
//! the Photo tab and, for the looks of film and of times past, a corrector or two of the studio's
//! own (custom curves, the Log wheels of a split tone, HSL curves), so that no LUT, and no one
//! else's look, is needed. They cannot be changed; a user who wants one otherwise saves a copy of
//! it as a preset of their own.
//!
//! Each is known by its id, `builtin:` and its name ([`PREFIX`]); a client says its name in its
//! own language from that name, and [`BuiltIn::name`] is its name in English.
//!
//! The values are the studio's, set by eye against a picture of people, of a landscape and of a
//! grey ramp, to be set against Lightroom's and `DaVinci Resolve`'s on the real machine.

use serde::{Deserialize, Serialize};

use super::PresetLook;
use crate::grade::{fixed_points, BasicChange, Corrector, Grade, Link, Node, NodeKind, Param, Rgb};

/// What the id of a preset that comes with the studio begins with.
pub const PREFIX: &str = "builtin:";

/// The group that a preset of the studio is shown in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// Portraits: skin softened, warmed or cleared.
    Portrait,
    /// Landscapes: colour, sky and depth.
    Landscape,
    /// The colours and the soft ends of the tones of film.
    Film,
    /// The light, airy and soft looks that are called Japanese.
    Japanese,
    /// Black and white, and toned.
    Bw,
    /// The looks of old prints.
    Vintage,
}

impl Category {
    /// Every group, in the order that a client shows them.
    pub const ALL: [Category; 6] = [
        Category::Portrait,
        Category::Landscape,
        Category::Film,
        Category::Japanese,
        Category::Bw,
        Category::Vintage,
    ];
}

/// A preset of the studio.
#[derive(Clone, Debug, PartialEq)]
pub struct BuiltIn {
    /// Its name, after [`PREFIX`] in its id: `portrait_soft`.
    pub key: &'static str,
    /// Its group.
    pub category: Category,
    /// Its name in English.
    pub name: &'static str,
    /// What it sets.
    pub look: PresetLook,
}

impl BuiltIn {
    /// Its id: [`PREFIX`] and its name.
    #[must_use]
    pub fn id(&self) -> String {
        format!("{PREFIX}{}", self.key)
    }
}

/// The preset of the studio of id `id`, if there is one.
#[must_use]
pub fn find(id: &str) -> Option<BuiltIn> {
    let key = id.strip_prefix(PREFIX)?;
    all().into_iter().find(|preset| preset.key == key)
}

/// The sliders `values`, by their names as they are written.
fn sliders(values: &[(&str, f64)]) -> BasicChange {
    let mut change = BasicChange::default();
    for (name, value) in values {
        let setting = change
            .setting_mut(name)
            .unwrap_or_else(|| panic!("{name} is a slider of the Photo tab"));
        *setting = Some(*value);
    }
    change
}

/// R, G and B of a wheel, fixed.
fn rgb([r, g, b]: [f64; 3]) -> Rgb {
    Rgb {
        r: Param::Fixed(r),
        g: Param::Fixed(g),
        b: Param::Fixed(b),
    }
}

/// What a corrector of a look is set to, each part that is given.
#[derive(Default)]
struct Tone {
    /// The custom curve of Y, ganged to R, G and B: its points.
    curve: Option<&'static [[f64; 2]]>,
    /// The Log wheels: Shadow, Midtone and Highlight, R, G and B (each moves its zone by a
    /// quarter of its value).
    shadow: Option<[f64; 3]>,
    midtone: Option<[f64; 3]>,
    highlight: Option<[f64; 3]>,
    /// Hue vs Hue, Hue vs Sat and Hue vs Lum: their points.
    hue_vs_hue: Option<&'static [[f64; 2]]>,
    hue_vs_sat: Option<&'static [[f64; 2]]>,
    hue_vs_lum: Option<&'static [[f64; 2]]>,
}

/// A corrector set as `tone` says, the rest as a new one is.
fn corrector(id: &str, tone: &Tone) -> Node {
    let mut c = Corrector::default();
    if let Some(points) = tone.curve {
        c.curves.y.points = fixed_points(points);
    }
    if let Some(shadow) = tone.shadow {
        c.log.shadow = rgb(shadow);
    }
    if let Some(midtone) = tone.midtone {
        c.log.midtone = rgb(midtone);
    }
    if let Some(highlight) = tone.highlight {
        c.log.highlight = rgb(highlight);
    }
    if let Some(points) = tone.hue_vs_hue {
        c.hsl.hue_vs_hue = fixed_points(points);
    }
    if let Some(points) = tone.hue_vs_sat {
        c.hsl.hue_vs_sat = fixed_points(points);
    }
    if let Some(points) = tone.hue_vs_lum {
        c.hsl.hue_vs_lum = fixed_points(points);
    }
    let mut node = Node::corrector(id);
    node.kind = NodeKind::Corrector(Box::new(c));
    node
}

/// A look of sliders alone.
fn plain(values: &[(&str, f64)]) -> PresetLook {
    PresetLook {
        basic: Some(sliders(values)),
        grade: None,
    }
}

/// A look of sliders and one corrector, between the source and the output.
fn toned(values: &[(&str, f64)], tone: &Tone) -> PresetLook {
    let node = corrector("n1", tone);
    let mut grade = Grade {
        nodes: vec![node],
        links: vec![Link::rgb("source", "n1"), Link::rgb("n1", "output")],
    };
    grade.sort_links();
    PresetLook {
        basic: Some(sliders(values)),
        grade: Some(grade),
    }
}

/// Curves of Y, ganged, that lift black and bring white down, their middles kept: the soft ends
/// of a print, from the slightest (`LIFT_MORNING`) to the deepest (`FADE_DEEP`).
const FADE_SOFT: &[[f64; 2]] = &[[0.0, 0.05], [0.25, 0.27], [0.75, 0.76], [1.0, 0.96]];
const FADE_MATTE: &[[f64; 2]] = &[[0.0, 0.07], [0.3, 0.31], [0.75, 0.76], [1.0, 0.96]];
const FADE_DEEP: &[[f64; 2]] = &[[0.0, 0.12], [0.5, 0.5], [1.0, 0.9]];
const FADE_PRINT: &[[f64; 2]] = &[[0.0, 0.08], [0.5, 0.5], [1.0, 0.92]];
const FADE_LIGHT: &[[f64; 2]] = &[[0.0, 0.06], [1.0, 0.96]];
const FADE_INSTANT: &[[f64; 2]] = &[[0.0, 0.07], [0.5, 0.52], [1.0, 0.94]];
const FADE_JAPANESE: &[[f64; 2]] = &[[0.0, 0.08], [0.3, 0.32], [1.0, 0.95]];
const LIFT_MORNING: &[[f64; 2]] = &[[0.0, 0.04], [1.0, 1.0]];
/// A gentle S: the contrast of a print of cinema.
const S_CINEMA: &[[f64; 2]] = &[[0.0, 0.0], [0.25, 0.22], [0.75, 0.78], [1.0, 1.0]];
/// The saturation of blues and cyans raised, and their lightness brought down: a deeper sky.
const SKY_SAT: &[[f64; 2]] = &[[0.0, 0.0], [0.42, 0.0], [0.6, 0.25], [0.75, 0.0]];
const SKY_LUM: &[[f64; 2]] = &[[0.0, 0.0], [0.42, 0.0], [0.6, -0.12], [0.75, 0.0]];
/// Greens turned a little towards cyan.
const GREEN_TO_CYAN: &[[f64; 2]] = &[[0.0, 0.0], [0.2, 0.0], [0.33, 0.04], [0.45, 0.0]];
const GREEN_TO_MINT: &[[f64; 2]] = &[[0.0, 0.0], [0.2, 0.0], [0.33, 0.06], [0.5, 0.0]];

/// Every preset of the studio, by group, in the order that a client shows them.
#[allow(
    clippy::too_many_lines,
    reason = "the values of 24 looks, one after another"
)]
#[must_use]
pub fn all() -> Vec<BuiltIn> {
    use Category::{Bw, Film, Japanese, Landscape, Portrait, Vintage};
    let preset = |key, category, name, look| BuiltIn {
        key,
        category,
        name,
        look,
    };
    vec![
        // People: skin smoothed by Texture below 0, the tones opened, colour kept natural.
        preset(
            "portrait_soft",
            Portrait,
            "Soft Light",
            plain(&[
                ("temperature", 4.0),
                ("exposure", 0.15),
                ("contrast", -10.0),
                ("highlights", -20.0),
                ("shadows", 15.0),
                ("texture", -25.0),
                ("clarity", -10.0),
                ("vibrance", 10.0),
                ("saturation", -5.0),
            ]),
        ),
        preset(
            "portrait_clear",
            Portrait,
            "Clear Skin",
            plain(&[
                ("temperature", -3.0),
                ("exposure", 0.2),
                ("contrast", 5.0),
                ("highlights", -15.0),
                ("shadows", 20.0),
                ("whites", 10.0),
                ("blacks", -5.0),
                ("texture", -15.0),
                ("clarity", 5.0),
                ("dehaze", 5.0),
                ("vibrance", 12.0),
                ("saturation", -3.0),
            ]),
        ),
        preset(
            "portrait_warm",
            Portrait,
            "Warm Glow",
            toned(
                &[
                    ("temperature", 15.0),
                    ("tint", 4.0),
                    ("exposure", 0.1),
                    ("contrast", -5.0),
                    ("highlights", -15.0),
                    ("shadows", 10.0),
                    ("texture", -10.0),
                    ("vibrance", 8.0),
                ],
                &Tone {
                    highlight: Some([0.12, 0.06, -0.04]),
                    ..Tone::default()
                },
            ),
        ),
        preset(
            "portrait_matte",
            Portrait,
            "Matte",
            toned(
                &[
                    ("contrast", -15.0),
                    ("highlights", -15.0),
                    ("shadows", 15.0),
                    ("texture", -15.0),
                    ("vibrance", 5.0),
                    ("saturation", -10.0),
                ],
                &Tone {
                    curve: Some(FADE_MATTE),
                    ..Tone::default()
                },
            ),
        ),
        // Landscapes: depth, colour and sky.
        preset(
            "landscape_vivid",
            Landscape,
            "Vivid",
            plain(&[
                ("contrast", 20.0),
                ("highlights", -30.0),
                ("shadows", 25.0),
                ("whites", 10.0),
                ("blacks", -10.0),
                ("clarity", 15.0),
                ("dehaze", 10.0),
                ("vibrance", 30.0),
                ("saturation", 5.0),
            ]),
        ),
        preset(
            "landscape_golden",
            Landscape,
            "Golden Hour",
            toned(
                &[
                    ("temperature", 25.0),
                    ("tint", 5.0),
                    ("exposure", 0.1),
                    ("contrast", 10.0),
                    ("highlights", -25.0),
                    ("shadows", 15.0),
                    ("vibrance", 20.0),
                    ("saturation", 5.0),
                ],
                &Tone {
                    midtone: Some([0.06, 0.03, -0.03]),
                    highlight: Some([0.16, 0.08, -0.1]),
                    ..Tone::default()
                },
            ),
        ),
        preset(
            "landscape_sky",
            Landscape,
            "Clear Sky",
            toned(
                &[
                    ("temperature", -10.0),
                    ("contrast", 12.0),
                    ("highlights", -25.0),
                    ("shadows", 10.0),
                    ("clarity", 10.0),
                    ("dehaze", 20.0),
                    ("vibrance", 20.0),
                ],
                &Tone {
                    hue_vs_sat: Some(SKY_SAT),
                    hue_vs_lum: Some(SKY_LUM),
                    ..Tone::default()
                },
            ),
        ),
        preset(
            "landscape_moody",
            Landscape,
            "Moody",
            toned(
                &[
                    ("exposure", -0.3),
                    ("contrast", 15.0),
                    ("highlights", -40.0),
                    ("shadows", -10.0),
                    ("whites", -10.0),
                    ("blacks", -15.0),
                    ("clarity", 20.0),
                    ("dehaze", 10.0),
                    ("vibrance", -10.0),
                    ("saturation", -15.0),
                ],
                &Tone {
                    shadow: Some([-0.15, 0.0, 0.1]),
                    highlight: Some([0.06, 0.03, -0.02]),
                    ..Tone::default()
                },
            ),
        ),
        // Film: the soft ends of a print, and the colours of its shadows and highlights.
        preset(
            "film_warm",
            Film,
            "Warm Film",
            toned(
                &[
                    ("temperature", 10.0),
                    ("tint", 3.0),
                    ("contrast", -10.0),
                    ("highlights", -20.0),
                    ("shadows", 10.0),
                    ("saturation", -8.0),
                ],
                &Tone {
                    curve: Some(FADE_SOFT),
                    shadow: Some([-0.02, 0.02, 0.03]),
                    highlight: Some([0.1, 0.05, -0.04]),
                    ..Tone::default()
                },
            ),
        ),
        preset(
            "film_fresh",
            Film,
            "Fresh Film",
            toned(
                &[
                    ("temperature", -5.0),
                    ("tint", -4.0),
                    ("contrast", 5.0),
                    ("highlights", -15.0),
                    ("shadows", 10.0),
                    ("saturation", -5.0),
                ],
                &Tone {
                    shadow: Some([-0.1, 0.06, 0.04]),
                    highlight: Some([0.04, 0.06, -0.02]),
                    hue_vs_hue: Some(GREEN_TO_CYAN),
                    ..Tone::default()
                },
            ),
        ),
        preset(
            "film_cinema",
            Film,
            "Cinematic",
            toned(
                &[
                    ("contrast", 10.0),
                    ("highlights", -20.0),
                    ("shadows", 5.0),
                    ("blacks", -5.0),
                    ("saturation", -5.0),
                ],
                &Tone {
                    curve: Some(S_CINEMA),
                    shadow: Some([-0.24, 0.0, 0.18]),
                    highlight: Some([0.16, 0.06, -0.12]),
                    ..Tone::default()
                },
            ),
        ),
        preset(
            "film_faded",
            Film,
            "Faded Film",
            toned(
                &[
                    ("contrast", -20.0),
                    ("highlights", -10.0),
                    ("shadows", 10.0),
                    ("saturation", -22.0),
                ],
                &Tone {
                    curve: Some(FADE_DEEP),
                    shadow: Some([0.0, 0.0, 0.08]),
                    ..Tone::default()
                },
            ),
        ),
        // Japanese: bright, low in contrast and in colour, the blacks lifted.
        preset(
            "japanese_airy",
            Japanese,
            "Airy",
            toned(
                &[
                    ("temperature", -8.0),
                    ("tint", 3.0),
                    ("exposure", 0.4),
                    ("contrast", -20.0),
                    ("highlights", -20.0),
                    ("shadows", 30.0),
                    ("whites", -10.0),
                    ("blacks", 15.0),
                    ("clarity", -10.0),
                    ("saturation", -15.0),
                ],
                &Tone {
                    shadow: Some([-0.04, 0.0, 0.06]),
                    ..Tone::default()
                },
            ),
        ),
        preset(
            "japanese_morning",
            Japanese,
            "Morning Light",
            toned(
                &[
                    ("temperature", 6.0),
                    ("tint", 4.0),
                    ("exposure", 0.3),
                    ("contrast", -10.0),
                    ("highlights", -15.0),
                    ("shadows", 20.0),
                    ("blacks", 10.0),
                    ("saturation", -10.0),
                ],
                &Tone {
                    curve: Some(LIFT_MORNING),
                    highlight: Some([0.08, 0.04, 0.02]),
                    ..Tone::default()
                },
            ),
        ),
        preset(
            "japanese_mint",
            Japanese,
            "Mint",
            toned(
                &[
                    ("temperature", -10.0),
                    ("tint", -8.0),
                    ("exposure", 0.25),
                    ("contrast", -15.0),
                    ("shadows", 20.0),
                    ("blacks", 10.0),
                    ("vibrance", 5.0),
                    ("saturation", -12.0),
                ],
                &Tone {
                    shadow: Some([-0.08, 0.04, 0.04]),
                    hue_vs_hue: Some(GREEN_TO_MINT),
                    ..Tone::default()
                },
            ),
        ),
        preset(
            "japanese_film",
            Japanese,
            "Soft Film",
            toned(
                &[
                    ("temperature", 4.0),
                    ("tint", -3.0),
                    ("exposure", 0.2),
                    ("contrast", -12.0),
                    ("highlights", -20.0),
                    ("shadows", 15.0),
                    ("saturation", -18.0),
                ],
                &Tone {
                    curve: Some(FADE_JAPANESE),
                    shadow: Some([0.0, 0.06, 0.02]),
                    ..Tone::default()
                },
            ),
        ),
        // Black and white: Saturation at -100 takes the colour away; a corrector after the node
        // of the Photo tab tones the grey.
        preset(
            "bw_classic",
            Bw,
            "Classic B&W",
            plain(&[
                ("contrast", 15.0),
                ("highlights", -10.0),
                ("shadows", 10.0),
                ("clarity", 10.0),
                ("saturation", -100.0),
            ]),
        ),
        preset(
            "bw_contrast",
            Bw,
            "High Contrast B&W",
            plain(&[
                ("contrast", 50.0),
                ("whites", 20.0),
                ("blacks", -25.0),
                ("clarity", 25.0),
                ("saturation", -100.0),
            ]),
        ),
        preset(
            "bw_soft",
            Bw,
            "Soft B&W",
            toned(
                &[
                    ("contrast", -15.0),
                    ("highlights", -20.0),
                    ("shadows", 20.0),
                    ("texture", -10.0),
                    ("saturation", -100.0),
                ],
                &Tone {
                    curve: Some(FADE_LIGHT),
                    ..Tone::default()
                },
            ),
        ),
        preset(
            "bw_selenium",
            Bw,
            "Selenium",
            toned(
                &[
                    ("contrast", 20.0),
                    ("blacks", -5.0),
                    ("saturation", -100.0),
                ],
                &Tone {
                    shadow: Some([0.08, 0.0, 0.22]),
                    highlight: Some([0.05, 0.04, 0.0]),
                    ..Tone::default()
                },
            ),
        ),
        // Times past: warm and faded prints, sepia, instant film, cross processing.
        preset(
            "vintage_seventies",
            Vintage,
            "Seventies",
            toned(
                &[
                    ("temperature", 20.0),
                    ("tint", 8.0),
                    ("contrast", -10.0),
                    ("highlights", -15.0),
                    ("saturation", -10.0),
                ],
                &Tone {
                    curve: Some(FADE_PRINT),
                    shadow: Some([0.04, 0.0, -0.06]),
                    highlight: Some([0.12, 0.06, -0.08]),
                    ..Tone::default()
                },
            ),
        ),
        preset(
            "vintage_sepia",
            Vintage,
            "Sepia",
            toned(
                &[("contrast", 5.0), ("saturation", -100.0)],
                &Tone {
                    curve: Some(FADE_SOFT),
                    shadow: Some([0.12, 0.04, -0.12]),
                    midtone: Some([0.2, 0.08, -0.16]),
                    highlight: Some([0.08, 0.05, -0.06]),
                    ..Tone::default()
                },
            ),
        ),
        preset(
            "vintage_instant",
            Vintage,
            "Instant Film",
            toned(
                &[
                    ("temperature", 5.0),
                    ("exposure", 0.15),
                    ("contrast", -15.0),
                    ("highlights", -25.0),
                    ("shadows", 15.0),
                    ("saturation", -15.0),
                ],
                &Tone {
                    curve: Some(FADE_INSTANT),
                    shadow: Some([-0.04, 0.04, 0.1]),
                    highlight: Some([0.08, 0.06, 0.0]),
                    ..Tone::default()
                },
            ),
        ),
        preset(
            "vintage_cross",
            Vintage,
            "Cross Process",
            toned(
                &[("contrast", 20.0), ("vibrance", 10.0)],
                &Tone {
                    shadow: Some([-0.06, 0.0, 0.16]),
                    highlight: Some([0.08, 0.12, -0.16]),
                    ..Tone::default()
                },
            ),
        ),
    ]
}
