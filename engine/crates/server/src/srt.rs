//! The subtitles of an export: written beside the film as SRT or as `WebVTT`, or as tracks of
//! the film itself. The export range is half-open and becomes time zero in each.

use std::collections::BTreeSet;
use std::fmt::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};

use columbina_media::{TextCue, TextTrack};
use columbina_model::{Rate, Timeline, TrackKind};

/// How subtitles are written beside a film.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sidecar {
    /// `SubRip`, in a `.srt`.
    Srt,
    /// `WebVTT`, in a `.vtt`.
    Vtt,
}

/// What is written beside the film at `path` for the tracks of subtitles of `timeline` that
/// `chosen` names: for each of `formats` in turn, a file for each track ([`files`],
/// [`vtt_files`]).
pub fn sidecars(
    timeline: &Timeline,
    chosen: &[String],
    path: &Path,
    range: Range<i64>,
    formats: &[Sidecar],
) -> Vec<(PathBuf, String)> {
    formats
        .iter()
        .flat_map(|format| match format {
            Sidecar::Srt => files(timeline, chosen, path, range.clone()),
            Sidecar::Vtt => vtt_files(timeline, chosen, path, range.clone()),
        })
        .collect()
}

/// The `WebVTT` of each track of subtitles of `timeline` that `chosen` names, as [`files`]
/// gives its SRT: named as its SRT is, but `.vtt`; the same cues, clipped to the range and
/// timed from its start, each numbered; its lines end with a line feed, and `&`, `<` and `>`
/// are written as the entities that `WebVTT` reads them from (so that no text is read as a
/// tag, and none holds the arrow of a cue). A track without a cue in the range is its header
/// alone.
pub fn vtt_files(
    timeline: &Timeline,
    chosen: &[String],
    path: &Path,
    range: Range<i64>,
) -> Vec<(PathBuf, String)> {
    let tracks = timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Subtitle && chosen.contains(&track.id));
    files(timeline, chosen, path, range.clone())
        .into_iter()
        .zip(tracks)
        .map(|((named, _), track)| {
            let mut text = String::from("WEBVTT\n\n");
            let mut number = 0;
            for cue in &track.cues {
                let from = cue.start.max(range.start);
                let to = cue.start.saturating_add(cue.length).min(range.end);
                if from >= to {
                    continue;
                }
                number += 1;
                let from = timestamp(from - range.start, timeline.rate).replace(',', ".");
                let to = timestamp(to - range.start, timeline.rate).replace(',', ".");
                writeln!(&mut text, "{number}\n{from} --> {to}").expect("writing a String");
                let normalized = cue.text.replace("\r\n", "\n").replace('\r', "\n");
                for line in normalized.split('\n') {
                    if line.trim().is_empty() {
                        text.push(' ');
                    } else {
                        for ch in line.chars() {
                            match ch {
                                '&' => text.push_str("&amp;"),
                                '<' => text.push_str("&lt;"),
                                '>' => text.push_str("&gt;"),
                                other => text.push(other),
                            }
                        }
                    }
                    text.push('\n');
                }
                text.push('\n');
            }
            (named.with_extension("vtt"), text)
        })
        .collect()
}

/// The texts of the cues of the tracks of subtitles of `timeline` that `chosen` names, shown
/// or hidden, that cover `frame`: what is burned into the picture of that frame, a track at a
/// time in their order, as [`columbina_model::resolve::cues_at`] gives those of the tracks that
/// are on for a preview.
pub fn burned(timeline: &Timeline, chosen: &[String], frame: i64) -> Vec<String> {
    timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Subtitle && chosen.contains(&track.id))
        .flat_map(|track| &track.cues)
        .filter(|cue| cue.start <= frame && frame < cue.start.saturating_add(cue.length))
        .map(|cue| cue.text.clone())
        .collect()
}

/// The tracks of subtitles of `timeline` that `chosen` names, as a film holds them, in the
/// order of the tracks of the timeline: each with its language and its name, its cues clipped
/// to the range and counted in frames from its start, their text as it is.
pub fn embedded(timeline: &Timeline, chosen: &[String], range: &Range<i64>) -> Vec<TextTrack> {
    timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Subtitle && chosen.contains(&track.id))
        .map(|track| TextTrack {
            language: (!track.language.is_empty()).then(|| track.language.clone()),
            title: (!track.name.is_empty()).then(|| track.name.clone()),
            cues: track
                .cues
                .iter()
                .filter_map(|cue| {
                    let from = cue.start.max(range.start);
                    let to = cue.start.saturating_add(cue.length).min(range.end);
                    (from < to).then(|| TextCue {
                        start: from - range.start,
                        length: to - from,
                        text: cue.text.clone(),
                    })
                })
                .collect(),
        })
        .collect()
}

/// The SRT of each track of subtitles of `timeline` that `chosen` names, shown or hidden, in the
/// order of the tracks of the timeline, and where it is written beside the film at `path`: one
/// is `<stem>.srt`, and more are `<stem>.<language or name>.srt`.
pub fn files(
    timeline: &Timeline,
    chosen: &[String],
    path: &Path,
    range: Range<i64>,
) -> Vec<(PathBuf, String)> {
    let tracks: Vec<_> = timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Subtitle && chosen.contains(&track.id))
        .collect();
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut names = BTreeSet::new();
    tracks
        .iter()
        .map(|track| {
            let path = if tracks.len() == 1 {
                path.with_extension("srt")
            } else {
                let label = if track.language.is_empty() {
                    &track.name
                } else {
                    &track.language
                };
                let label = safe_name(label);
                let mut name = label.clone();
                let mut suffix = 2;
                while !names.insert(name.to_lowercase()) {
                    name = format!("{label}-{suffix}");
                    suffix += 1;
                }
                path.with_file_name(format!("{stem}.{name}.srt"))
            };
            let mut text = String::new();
            let mut number = 0;
            for cue in &track.cues {
                let from = cue.start.max(range.start);
                let to = cue.start.saturating_add(cue.length).min(range.end);
                if from >= to {
                    continue;
                }
                number += 1;
                let from = timestamp(from - range.start, timeline.rate);
                let to = timestamp(to - range.start, timeline.rate);
                write!(&mut text, "{number}{CRLF}{from} --> {to}{CRLF}").expect("writing a String");
                let normalized = cue.text.replace("\r\n", "\n").replace('\r', "\n");
                for line in normalized.split('\n') {
                    if line.trim().is_empty() {
                        text.push(' ');
                    } else {
                        text.push_str(&untagged(line));
                    }
                    text.push_str(CRLF);
                }
                text.push_str(CRLF);
            }
            (path, text)
        })
        .collect()
}

/// Each line of an SRT ends with CR LF, as the program `SubRip` wrote it; the text is UTF-8
/// without a BOM.
const CRLF: &str = "\r\n";

/// A word joiner (U+2060): it has no width and does not break the line.
const JOINER: char = '\u{2060}';

/// A line of a subtitle as it is written to SRT: as it is, but that a player, which reads `<`
/// up to the next `>` on the line as a tag (`<i>`, `</b>`, `<font color=…>`, and any other that
/// it drops), sees no tag. A word joiner goes after each `<` that a `>` follows on the line, so
/// the line is shown as it was written. `&` and a `<` that no `>` follows are left alone, as
/// players show them as they are.
fn untagged(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for (at, ch) in line.char_indices() {
        out.push(ch);
        if ch == '<' && line[at + 1..].contains('>') {
            out.push(JOINER);
        }
    }
    out
}

fn timestamp(frame: i64, rate: Rate) -> String {
    let ms = i128::from(frame) * 1000 * i128::from(rate.den) / i128::from(rate.num);
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

fn safe_name(label: &str) -> String {
    let name: String = label
        .chars()
        .take(80)
        .map(|ch| {
            if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let name = name.trim_matches(['.', ' ']);
    if name.is_empty() {
        "subtitles".into()
    } else {
        name.into()
    }
}

#[cfg(test)]
mod tests {
    use columbina_model::{Cue, Project, Track, TrackKind};

    use super::*;

    #[test]
    fn frame_times_use_the_rational_rate_without_timecode_drop_frame_rules() {
        assert_eq!(timestamp(25, Rate { num: 25, den: 1 }), "00:00:01,000");
        assert_eq!(
            timestamp(
                24,
                Rate {
                    num: 24000,
                    den: 1001
                }
            ),
            "00:00:01,001"
        );
        assert_eq!(
            timestamp(
                30,
                Rate {
                    num: 30000,
                    den: 1001
                }
            ),
            "00:00:01,001"
        );
        assert_eq!(
            timestamp(
                1,
                Rate {
                    num: 30000,
                    den: 1001
                }
            ),
            "00:00:00,033"
        );
        assert_eq!(timestamp(90025, Rate { num: 25, den: 1 }), "01:00:01,000");
    }

    fn cue(start: i64, length: i64, text: &str) -> Cue {
        Cue {
            id: format!("q{start}"),
            start,
            length,
            text: text.into(),
            words: Vec::new(),
        }
    }

    #[test]
    fn cues_are_clipped_rebased_and_escaped_without_creating_false_cue_blocks() {
        let mut timeline = Project::sample().timelines.remove(0);
        timeline.rate = Rate { num: 25, den: 1 };
        let mut track = Track::new("S1", TrackKind::Subtitle);
        track.cues = vec![
            cue(0, 10, "outside"),
            cue(20, 30, "<b>&\r\n第二行\n\n最后"),
            cue(60, 50, "tail"),
            cue(100, 10, "outside"),
        ];
        timeline.tracks = columbina_model::shared::shared(vec![track]);
        let got = files(&timeline, &["S1".into()], Path::new("cut.mp4"), 25..100);
        assert_eq!(got, vec![(PathBuf::from("cut.srt"),
            "1\r\n00:00:00,000 --> 00:00:01,000\r\n<\u{2060}b>&\r\n第二行\r\n \r\n最后\r\n\r\n2\r\n00:00:01,400 --> 00:00:03,000\r\ntail\r\n\r\n".into())]);
    }

    #[test]
    fn only_what_a_player_would_read_as_a_tag_is_broken_up() {
        let j = JOINER;
        for (line, written) in [
            ("Tom & Jerry <3 a<b", "Tom & Jerry <3 a<b".to_owned()),
            ("&amp; &lt; x>y", "&amp; &lt; x>y".to_owned()),
            ("<i>it</i>", format!("<{j}i>it<{j}/i>")),
            ("<FONT color=\"red\">r", format!("<{j}FONT color=\"red\">r")),
            ("1<2 && 3>2", format!("1<{j}2 && 3>2")),
            ("a<b<c>", format!("a<{j}b<{j}c>")),
        ] {
            assert_eq!(untagged(line), written, "{line}");
        }
    }

    /// The text of each cue of an SRT as ffmpeg reads it and writes it as `extension`.
    fn read_back(srt: &Path, extension: &str) -> Option<String> {
        let program = std::env::var("COLUMBINA_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
        let out = srt.with_extension(extension);
        let ran = std::process::Command::new(program)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(srt)
            .arg(&out)
            .status();
        if !ran.is_ok_and(|status| status.success()) {
            assert!(
                std::env::var("COLUMBINA_REQUIRE_FFMPEG").as_deref() != Ok("1"),
                "COLUMBINA_REQUIRE_FFMPEG is 1, and ffmpeg could not read {}",
                srt.display()
            );
            return None;
        }
        Some(std::fs::read_to_string(out).unwrap().replace(JOINER, ""))
    }

    #[test]
    fn ffmpeg_reads_the_text_of_a_subtitle_back_as_it_was_written() {
        let mut timeline = Project::sample().timelines.remove(0);
        let mut track = Track::new("S1", TrackKind::Subtitle);
        let lines = [
            "Tom & Jerry <3 a<b",
            "<i>not italic</i> &amp; <font color=\"red\">x</font>",
            "1<2 && 3>2",
        ];
        track.cues = vec![
            cue(0, 25, lines[0]),
            cue(25, 25, lines[1]),
            cue(50, 25, lines[2]),
        ];
        timeline.tracks = columbina_model::shared::shared(vec![track]);
        let dir = tempfile::tempdir().unwrap();
        let (path, text) = files(
            &timeline,
            &["S1".into()],
            &dir.path().join("cut.mp4"),
            0..100,
        )
        .remove(0);
        std::fs::write(&path, text).unwrap();
        for extension in ["vtt", "ass"] {
            let Some(read) = read_back(&path, extension) else {
                return;
            };
            for line in lines {
                assert!(read.contains(line), "{line} in the {extension}:\n{read}");
            }
        }
    }

    /// `WebVTT` beside the film: named as the SRT is, its cues those of the SRT, clipped and
    /// timed alike, with a point before the milliseconds; `&`, `<` and `>` are entities, and a
    /// line that is empty is a space, so that it does not end its cue.
    #[test]
    fn webvtt_is_written_with_the_cues_of_the_srt_and_its_own_escapes() {
        let mut timeline = Project::sample().timelines.remove(0);
        timeline.rate = Rate { num: 25, den: 1 };
        let mut track = Track::new("S1", TrackKind::Subtitle);
        track.cues = vec![
            cue(0, 10, "outside"),
            cue(20, 30, "<b>&\r\n第二行\n\n最后"),
            cue(60, 50, "a --> b"),
            cue(100, 10, "outside"),
        ];
        let mut second = Track::new("S2", TrackKind::Subtitle);
        second.language = "fr".into();
        timeline.tracks = columbina_model::shared::shared(vec![track, second]);
        let chosen = ["S1".to_owned()];
        let got = vtt_files(&timeline, &chosen, Path::new("cut.mp4"), 25..100);
        assert_eq!(
            got,
            vec![(
                PathBuf::from("cut.vtt"),
                "WEBVTT\n\n1\n00:00:00.000 --> 00:00:01.000\n&lt;b&gt;&amp;\n第二行\n \n最后\n\n\
                 2\n00:00:01.400 --> 00:00:03.000\na --&gt; b\n\n"
                    .to_owned()
            )]
        );
        // Each format in turn, each track of it named as its SRT is; a track without a cue in
        // the range is its header alone, as its SRT is empty.
        let both = ["S2".to_owned(), "S1".to_owned()];
        let formats = [Sidecar::Srt, Sidecar::Vtt];
        let got = sidecars(
            &timeline,
            &both,
            Path::new("out/cut.mov"),
            25..100,
            &formats,
        );
        let named: Vec<&Path> = got.iter().map(|(path, _)| path.as_path()).collect();
        assert_eq!(
            named,
            [
                "out/cut.S1.srt",
                "out/cut.fr.srt",
                "out/cut.S1.vtt",
                "out/cut.fr.vtt"
            ]
            .map(Path::new)
        );
        assert_eq!((got[1].1.as_str(), got[3].1.as_str()), ("", "WEBVTT\n\n"));
        // As it always was where SRT alone is asked for, and nothing where no format is.
        let srt = sidecars(
            &timeline,
            &both,
            Path::new("out/cut.mov"),
            25..100,
            &[Sidecar::Srt],
        );
        assert_eq!(
            srt,
            files(&timeline, &both, Path::new("out/cut.mov"), 25..100)
        );
        assert_eq!(
            sidecars(&timeline, &both, Path::new("out/cut.mov"), 25..100, &[]),
            [] as [(std::path::PathBuf, std::string::String); 0]
        );
    }

    /// The tracks that a film holds: each with its language and its name, its cues clipped to
    /// the range and counted in frames from its start, their text as it is.
    #[test]
    fn the_tracks_that_a_film_holds_have_their_cues_in_frames_of_the_range() {
        let mut timeline = Project::sample().timelines.remove(0);
        let mut first = Track::new("S1", TrackKind::Subtitle);
        first.language = "en-GB".into();
        first.name = "English".into();
        first.cues = vec![
            cue(0, 10, "outside"),
            cue(20, 30, "<b>&\r\nsecond"),
            cue(60, 50, "tail"),
            cue(100, 10, "outside"),
        ];
        let mut second = Track::new("S2", TrackKind::Subtitle);
        second.name = String::new();
        let mut third = Track::new("S3", TrackKind::Subtitle);
        third.cues = vec![cue(30, 5, "not chosen")];
        timeline.tracks = columbina_model::shared::shared(vec![first, second, third]);
        let chosen = ["S2".to_owned(), "S1".to_owned()];
        let got = embedded(&timeline, &chosen, &(25..100));
        assert_eq!(
            got,
            [
                TextTrack {
                    language: Some("en-GB".into()),
                    title: Some("English".into()),
                    cues: vec![
                        TextCue {
                            start: 0,
                            length: 25,
                            text: "<b>&\r\nsecond".into()
                        },
                        TextCue {
                            start: 35,
                            length: 40,
                            text: "tail".into()
                        },
                    ],
                },
                TextTrack::default(),
            ]
        );
        assert_eq!(
            embedded(&timeline, &[], &(0..100)),
            [] as [columbina_media::TextTrack; 0]
        );
    }

    #[test]
    fn frames_of_a_rate_of_29_97_are_rounded_down_to_the_millisecond() {
        let rate = Rate {
            num: 30000,
            den: 1001,
        };
        // 2 frames are 66.733 ms, 5 are 166.833 ms and 299 are 9976.633 ms: never rounded up.
        assert_eq!(timestamp(2, rate), "00:00:00,066");
        assert_eq!(timestamp(5, rate), "00:00:00,166");
        assert_eq!(timestamp(299, rate), "00:00:09,976");
        assert_eq!(timestamp(107_892, rate), "00:59:59,996");
    }

    #[test]
    fn chosen_tracks_shown_or_hidden_get_distinct_safe_language_or_track_names() {
        let mut timeline = Project::sample().timelines.remove(0);
        let subtitles = |id: &str, language: &str| {
            let mut track = Track::new(id, TrackKind::Subtitle);
            track.language = language.into();
            // One track of subtitles is shown at a time.
            track.enabled = id == "S1";
            track
        };
        let mut third = subtitles("S3", "");
        third.name = "../中文:字幕\\..".into();
        timeline.tracks = columbina_model::shared::shared(vec![
            subtitles("S1", "en"),
            subtitles("S2", "EN"),
            third,
            subtitles("S4", "fr"),
            subtitles("S5", "de"),
            subtitles("S6", "en"),
        ]);
        // In the order of the tracks, whatever the order they are chosen in; S5 is not chosen.
        let chosen = ["S4", "S3", "S1", "S2", "S6", "V1"].map(String::from);
        let got = files(&timeline, &chosen, Path::new("out/cut.mov"), 0..100);
        assert_eq!(
            got.iter().map(|(path, _)| path.clone()).collect::<Vec<_>>(),
            [
                "out/cut.en.srt",
                "out/cut.EN-2.srt",
                "out/cut._中文_字幕_.srt",
                "out/cut.fr.srt",
                "out/cut.en-3.srt"
            ]
            .map(PathBuf::from)
        );
        assert!(got.iter().all(|(_, text)| text.is_empty()));
        // One chosen track, shown or hidden, is written as the film is named.
        for one in ["S1", "S4"] {
            let got = files(&timeline, &[one.into()], Path::new("out/cut.mov"), 0..100);
            assert_eq!(got.len(), 1);
            assert_eq!(got[0].0, PathBuf::from("out/cut.srt"));
        }
        let none: Vec<(PathBuf, String)> = vec![];
        assert_eq!(
            files(&timeline, &[], Path::new("out/cut.mov"), 0..100),
            none
        );
    }
}
