//! Subtitle halves made by the blade, with each word in the half that contains its start.

use super::work::Work;
use super::EditError;
use crate::captions::{check_words, CueWord};
use crate::ops::Op;
use crate::project::{Cue, Id};

pub(super) fn cut(work: &mut Work, tracks: &[Id], at: i64) -> Result<bool, EditError> {
    let mut cut = false;
    for track in tracks {
        let cues: Vec<_> = work
            .track(track)?
            .cues
            .iter()
            .filter(|cue| cue.start < at && at < cue.start + cue.length)
            .cloned()
            .collect();
        for cue in cues {
            let (first, second) = halves(&cue, at);
            work.op(Op::SetCue {
                timeline: work.timeline_id(),
                id: first.id,
                start: None,
                length: Some(first.length),
                text: Some(first.text),
                words: Some(first.words),
            })?;
            work.op(Op::AddCue {
                timeline: work.timeline_id(),
                track: track.clone(),
                cue: second,
            })?;
            cut = true;
        }
    }
    Ok(cut)
}

fn halves(cue: &Cue, at: i64) -> (Cue, Cue) {
    let offset = at - cue.start;
    let mut first = cue.clone();
    first.length = offset;
    first.words.retain(|word| word.at < offset);
    for word in &mut first.words {
        word.length = word.length.min(offset - word.at);
    }
    let mut second = cue.clone();
    second.id.clear();
    second.start = at;
    second.length -= offset;
    second.words.retain(|word| word.at >= offset);
    for word in &mut second.words {
        word.at -= offset;
    }
    if first.words.is_empty() || second.words.is_empty() {
        return (first, second);
    }
    let boundary = second.words[0].from;
    let character = usize::try_from(boundary).expect("a cue's character index fits in memory");
    let byte = cue
        .text
        .char_indices()
        .nth(character)
        .map_or(cue.text.len(), |(byte, _)| byte);
    let left = cue.text[..byte].trim_end();
    let tail = &cue.text[byte..];
    let right = tail.trim_start();
    let trimmed = u32::try_from(tail.chars().count() - right.chars().count())
        .expect("a cue's text is bounded");
    let shifted: Option<Vec<_>> = second
        .words
        .iter()
        .map(|word| {
            Some(CueWord {
                from: word.from.checked_sub(boundary + trimmed)?,
                to: word.to.checked_sub(boundary + trimmed)?,
                ..*word
            })
        })
        .collect();
    // Manually supplied timings need not follow text order. Keep all text where no single
    // boundary can preserve every annotated word, just as for a half without words.
    if let Some(words) = shifted {
        if !left.is_empty()
            && !right.is_empty()
            && check_words(&first.words, left, first.length).is_ok()
            && check_words(&words, right, second.length).is_ok()
        {
            first.text = left.into();
            second.text = right.into();
            second.words = words;
        }
    }
    (first, second)
}

#[cfg(test)]
mod tests {
    use super::super::fixture::{lock, project, with};
    use super::super::{Edit, EditError};
    use super::*;
    use crate::captions::{CaptionAnimation, CaptionStyle};
    use crate::project::{Rgba, TextAlign};
    use crate::{History, Project};

    fn word(from: u32, to: u32, at: i64, length: i64) -> CueWord {
        CueWord {
            from,
            to,
            at,
            length,
        }
    }

    fn captioned() -> Project {
        let mut project = project();
        let track = project.timelines[0]
            .tracks
            .iter_mut()
            .find(|t| t.id == "S1")
            .unwrap();
        track.cues[0].text = "你好   世界  再见".into();
        track.cues[0].words = vec![word(0, 2, 0, 12), word(5, 7, 12, 8), word(9, 11, 22, 6)];
        track.caption_style = Some(CaptionStyle {
            font: "Caption Test".into(),
            size: 0.06,
            color: Rgba([255; 4]),
            highlight: Rgba([255, 255, 0, 255]),
            outline: None,
            background: None,
            x: 0.5,
            y: 0.9,
            align: TextAlign::Center,
            animation: CaptionAnimation::default(),
        });
        project.validate().unwrap();
        project
    }

    fn blade(at: i64, tracks: Option<&[&str]>) -> Edit {
        Edit::Blade {
            timeline: "t1".into(),
            at,
            tracks: tracks.map(|tracks| tracks.iter().map(|id| (*id).into()).collect()),
            linked: true,
            grouped: false,
        }
    }

    fn undone(before: &Project, edit: Edit) -> Project {
        let mut history = History::new(before.clone());
        history.edit(vec![edit], "test").unwrap();
        let mut after = history.project().clone();
        after.validate().unwrap();
        history.undo("test").unwrap().unwrap();
        let mut expected = before.clone();
        expected.next_id = after.next_id;
        assert_eq!(history.project(), &expected);
        history.redo("test").unwrap().unwrap();
        assert_eq!(history.project(), &after);
        after
    }

    fn cues(project: &Project) -> &[Cue] {
        &project.timelines[0]
            .tracks
            .iter()
            .find(|t| t.id == "S1")
            .unwrap()
            .cues
    }

    #[test]
    fn a_word_crossing_the_blade_stays_with_its_start_and_undo_restores_it() {
        let before = captioned();
        let after = undone(&before, blade(20, Some(&["S1"])));
        let halves = cues(&after);
        assert_eq!(halves.len(), 3);
        assert_eq!(
            (halves[0].id.as_str(), halves[0].start, halves[0].length),
            ("q6", 10, 10)
        );
        assert_eq!((halves[1].start, halves[1].length), (20, 20));
        assert_ne!(halves[0].id, halves[1].id);
        assert_eq!(halves[0].text, "你好");
        assert_eq!(halves[1].text, "世界  再见");
        assert_eq!(halves[0].words, [word(0, 2, 0, 10)]);
        assert_eq!(halves[1].words, [word(0, 2, 2, 8), word(4, 6, 12, 6)]);
        assert_eq!(halves[2], cues(&before)[1]);
        assert_eq!(
            after.timelines[0].tracks[4].caption_style,
            before.timelines[0].tracks[4].caption_style
        );
    }

    #[test]
    fn a_word_starting_at_the_blade_is_in_the_second_half() {
        let after = undone(&captioned(), blade(22, Some(&["S1"])));
        let halves = cues(&after);
        assert_eq!(halves[0].words, [word(0, 2, 0, 12)]);
        assert_eq!(halves[1].words, [word(0, 2, 0, 8), word(4, 6, 10, 6)]);
    }

    #[test]
    fn a_caption_without_words_keeps_its_text_on_both_halves() {
        let after = undone(&project(), blade(20, Some(&["S1"])));
        assert_eq!(cues(&after)[0].text, "hello");
        assert_eq!(cues(&after)[1].text, "hello");
        assert_eq!(cues(&after)[0].words, [] as [CueWord; 0]);
        assert_eq!(cues(&after)[1].words, [] as [CueWord; 0]);
    }

    #[test]
    fn a_half_without_a_word_keeps_nonempty_text_and_every_word_stays_in_the_other() {
        let mut before = captioned();
        before.timelines[0].tracks[4].cues[0].words[0] = word(0, 2, 5, 7);
        for (at, empty) in [(12, 0), (39, 1)] {
            let after = undone(&before, blade(at, Some(&["S1"])));
            let halves = cues(&after);
            assert_eq!(halves[empty].text, cues(&before)[0].text);
            assert_eq!(halves[empty].words, [] as [CueWord; 0]);
            assert_eq!(halves[1 - empty].words.len(), 3);
        }
    }

    #[test]
    fn the_blade_cuts_picture_subtitles_and_linked_sound_in_one_undo_step() {
        let before = captioned();
        for tracks in [None, Some(&["V1", "S1"][..])] {
            let after = undone(&before, blade(20, tracks));
            for track in [0, 2] {
                let clips = &after.timelines[0].tracks[track].clips;
                assert_eq!((clips[0].length, clips[1].start), (20, 20));
            }
            assert_eq!(cues(&after).len(), 3);
        }
    }

    #[test]
    fn a_locked_subtitle_track_is_left_whole_when_all_tracks_are_bladed() {
        let before = with(captioned(), vec![lock("S1")]);
        let after = undone(&before, blade(20, None));
        assert_eq!(cues(&after), cues(&before));
    }

    #[test]
    fn a_blade_of_sound_and_subtitles_keeps_the_sound_groups_lock_rules() {
        let mut before = captioned();
        before.timelines[0].tracks[3]
            .clips
            .push(super::super::fixture::clip("c8", 0, 100, 0, None).into());
        before.timelines[0].track_groups.push(crate::TrackGroup {
            id: "TG1".into(),
            name: "Sound".into(),
            color: Rgba([255; 4]),
            members: vec!["A1".into(), "A2".into()],
            all_tracks: false,
            linked: vec![crate::audio::GroupControl::Editing],
            active: true,
        });
        for locked in [false, true] {
            let mut input = before.clone();
            input.timelines[0].tracks[3].locked = locked;
            let mut edit = blade(20, Some(&["A1", "S1"]));
            if let Edit::Blade { grouped, .. } = &mut edit {
                *grouped = true;
            }
            let after = undone(&input, edit);
            assert_eq!(cues(&after).len(), 3);
            assert_eq!(
                after.timelines[0].tracks[3].clips.len(),
                if locked { 1 } else { 2 }
            );
            if locked {
                assert_eq!(after.timelines[0].tracks[3], input.timelines[0].tracks[3]);
            }
        }
    }

    #[test]
    fn a_blade_at_a_captions_edge_changes_nothing() {
        for at in [10, 40] {
            let mut before = captioned();
            let expected = before.clone();
            assert_eq!(
                crate::expand(&mut before, blade(at, Some(&["S1"]))).unwrap_err(),
                EditError::NothingAt {
                    track: Some("S1".into()),
                    frame: at
                }
            );
            assert_eq!(before, expected);
        }
    }

    #[test]
    fn manual_word_timings_without_one_text_boundary_preserve_the_words_and_text() {
        let mut before = captioned();
        before.timelines[0].tracks[4].cues[0].words = vec![word(0, 2, 20, 2), word(5, 7, 0, 2)];
        let after = undone(&before, blade(20, Some(&["S1"])));
        let halves = cues(&after);
        assert_eq!(halves[0].text, cues(&before)[0].text);
        assert_eq!(halves[1].text, cues(&before)[0].text);
        assert_eq!(halves[0].words, [word(5, 7, 0, 2)]);
        assert_eq!(halves[1].words, [word(0, 2, 10, 2)]);
    }
}
