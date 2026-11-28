//! `YAMNet` (`yamnet`, §8.2 of the video AI spec): the 521 classes of `AudioSet` scored for each
//! window of 0.975 s of 16 kHz mono, one window every 0.48 s; what Audio Classification, the
//! subtitles' sound labels and the Audio Assistant read (§13.4).
//!
//! The model (converted by the author from `YAMNet`'s own graph) takes `waveform` `[15600]` of
//! −1..1 and gives `scores` `[1, 521]`, a share 0..1 for each class. A sound is cut as `YAMNet`
//! frames it ([`windows`], [`window`]): the first window at the first sample, one every
//! [`HOP`], as many as it takes for the last to reach the end of the sound, the samples past the
//! end zeros; a sound of no samples has none. The names of the classes are those of
//! `yamnet_class_map.csv` (`index,mid,display_name`), which the entry holds as data.

use std::ops::RangeInclusive;

use super::checked;
use crate::error::InferError;
use crate::models::{broken, floats, Run};
use crate::tensor::Input;
use crate::Cancel;

/// The samples of a window: 0.975 s at 16 kHz.
pub const WINDOW: usize = 15_600;

/// The samples from one window to the next: 0.48 s at 16 kHz.
pub const HOP: usize = 7_680;

/// The rate of the sound that the model takes.
pub const RATE: u32 = 16_000;

/// The classes scored.
pub const CLASSES: usize = 521;

/// The classes of `AudioSet` that count as speech (as `YAMNet`'s ontology numbers them; checked
/// against the class map when the file is pinned).
pub const SPEECH: RangeInclusive<usize> = 0..=6;

/// The classes of `AudioSet` that count as music.
pub const MUSIC: RangeInclusive<usize> = 132..=276;

/// The windows of a sound of `samples`: none for none, else one, and one more for each hop that
/// the sound reaches past the first window.
#[must_use]
pub fn windows(samples: usize) -> usize {
    if samples == 0 {
        0
    } else {
        1 + samples.saturating_sub(WINDOW).div_ceil(HOP)
    }
}

/// The samples of window `index` of `samples`: [`WINDOW`] of them from `index` × [`HOP`], zeros
/// past the end of the sound.
#[must_use]
pub fn window(samples: &[f32], index: usize) -> Vec<f32> {
    let mut window = vec![0.0; WINDOW];
    let start = index.saturating_mul(HOP);
    if let Some(given) = samples.get(start..) {
        let taken = given.len().min(WINDOW);
        window[..taken].copy_from_slice(&given[..taken]);
    }
    window
}

/// The scores of the 521 classes for each window of `samples` (16 kHz mono, −1..1), in the
/// order of the windows.
///
/// # Errors
/// [`InferError::Cancelled`] where `cancel` is set before a window; what a run gives; a failed
/// run where a run gives no output of 521 floats.
pub fn scores(
    samples: &[f32],
    run: Run<'_>,
    cancel: &Cancel,
) -> Result<Vec<[f32; CLASSES]>, InferError> {
    let count = windows(samples.len());
    let mut scores = Vec::with_capacity(count);
    for index in 0..count {
        checked(cancel)?;
        let outputs = run(vec![Input::F32 {
            shape: vec![WINDOW],
            data: window(samples, index),
        }])?;
        let values = floats(&outputs, CLASSES, "the scores of YAMNet")?;
        let row: [f32; CLASSES] = values
            .try_into()
            .map_err(|_| broken(format!("the scores of YAMNet are not {CLASSES}")))?;
        scores.push(row);
    }
    Ok(scores)
}

/// The names of the classes in `csv` (`yamnet_class_map.csv`: `index,mid,display_name`, a name
/// with a comma in double quotes), each at its index; a line whose first field is not an index
/// (the header) is passed over, and an index not named is an empty name.
#[must_use]
pub fn class_names(csv: &str) -> Vec<String> {
    let mut named: Vec<(usize, String)> = Vec::new();
    for line in csv.lines() {
        let fields = fields_of(line);
        let Some(index) = fields
            .first()
            .and_then(|field| field.trim().parse::<usize>().ok())
            .filter(|&index| index < MOST_INDEX)
        else {
            continue;
        };
        let name = fields.get(2).map_or("", |name| name.trim());
        named.push((index, name.to_owned()));
    }
    let count = named.iter().map(|(index, _)| index + 1).max().unwrap_or(0);
    let mut names = vec![String::new(); count];
    for (index, name) in named {
        names[index] = name;
    }
    names
}

/// The largest index of a class taken from a class map, past which a line is not a class.
const MOST_INDEX: usize = 1 << 16;

/// The fields of one line of comma-separated values: a field in double quotes may hold commas,
/// and two double quotes within it are one.
fn fields_of(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut characters = line.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '"' => {
                if quoted && characters.peek() == Some(&'"') {
                    field.push('"');
                    characters.next();
                } else {
                    quoted = !quoted;
                }
            }
            ',' if !quoted => fields.push(std::mem::take(&mut field)),
            _ => field.push(character),
        }
    }
    fields.push(field);
    fields
}
