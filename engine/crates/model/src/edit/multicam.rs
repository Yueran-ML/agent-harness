//! The edits of the clips of a multicam clip on a timeline (Reference Manual 20, pp. 896–899):
//! switching their angle, cutting and switching at a frame, and flattening them into the clips
//! of media that their angle shows.
//!
//! A clip of a multicam clip is a clip of a track of it (`Source::Nested`); its angle is the
//! track that it names, of the table of angles of the multicam clip. The picture and the sound
//! of a clip that was put with both are two clips, linked: an edit of one takes the other along
//! (where `linked`), and which of them changes angle is said by [`Which`], as the three states
//! of the Multicam Viewer say (Video and Audio, Video Only, Audio Only, p. 896).

use serde::{Deserialize, Serialize};

use super::audio::set_clip;
use super::work::{missing, Work};
use super::EditError;
use crate::multicam::Multicam;
use crate::ops::OpError;
use crate::project::{Clip, Id, Source, TrackKind};
use crate::span::source_tick;
use crate::time::{Speed, Time};

/// Which of the clips of a multicam clip an edit switches: those of picture, of sound, or both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    /// Picture and sound.
    #[default]
    Both,
    /// Picture alone.
    Video,
    /// Sound alone.
    Audio,
}

impl Which {
    /// Whether a clip on a track of `kind` is switched.
    fn takes(self, kind: TrackKind) -> bool {
        matches!(
            (self, kind),
            (Which::Both, TrackKind::Video | TrackKind::Audio)
                | (Which::Video, TrackKind::Video)
                | (Which::Audio, TrackKind::Audio)
        )
    }
}

/// A clip of a multicam clip that an edit works on: its id, the id of its track, the kind of
/// that track, and the multicam clip, by its id, with its table.
struct OfMulticam {
    id: Id,
    track: Id,
    kind: TrackKind,
    timeline: Id,
    multicam: Multicam,
}

/// The clips of `clips`, with those linked to them where `linked`, that are cut from a
/// multicam clip: one that is cut from anything else is refused, as `source`.
fn of_multicam(work: &Work, clips: &[Id], linked: bool) -> Result<Vec<OfMulticam>, EditError> {
    let mut found = Vec::new();
    for id in work.group(clips, linked)? {
        let (track, clip) = work.owned(&id)?;
        let kind = work.open(&track)?.kind;
        let Some((timeline, _)) = clip.nested() else {
            if clips.contains(&id) {
                return Err(EditError::Op(OpError::Source { clip: id }));
            }
            // A clip linked to one of them that is not of a multicam clip stays as it is.
            continue;
        };
        let other = work
            .project()
            .timelines
            .iter()
            .find(|t| t.id == *timeline)
            .ok_or_else(|| missing("timeline", timeline))?;
        let Some(multicam) = other.multicam.clone() else {
            return Err(EditError::Op(OpError::OneLevel {
                clip: id,
                timeline: timeline.clone(),
            }));
        };
        found.push(OfMulticam {
            id,
            track,
            kind,
            timeline: timeline.clone(),
            multicam,
        });
    }
    Ok(found)
}

/// Give each of `clips` that `which` takes the track of angle `angle` (by its place in the
/// table, from 0) of its kind, from the place in the multicam clip that it is at: a clip whose
/// angle has no track of its kind stays as it is. Refused as `out_of_range` for a missing
/// angle (`angle`), no track of the requested kind (`angle_track`), or no change
/// to the selected tracks (`angle_unchanged`).
fn switch_each(
    work: &mut Work,
    clips: &[OfMulticam],
    angle: usize,
    which: Which,
) -> Result<(), EditError> {
    let mut changed = false;
    let mut available = false;
    for one in clips.iter().filter(|one| which.takes(one.kind)) {
        let to = one
            .multicam
            .angles
            .get(angle)
            .ok_or(EditError::Op(OpError::OutOfRange { what: "angle" }))?;
        let track = match one.kind {
            TrackKind::Video => to.video.clone(),
            TrackKind::Audio => to.audio.clone(),
            TrackKind::Subtitle => None,
        };
        let Some(track) = track else {
            continue;
        };
        let (_, clip) = work.owned(&one.id)?;
        let Source::Nested {
            track: was,
            source_in,
            ..
        } = &clip.source
        else {
            continue;
        };
        available = true;
        if *was == track {
            continue;
        }
        let mut op = set_clip(work.timeline_id(), &one.id);
        if let crate::ops::Op::SetClip { source, .. } = &mut op {
            *source = Some(Source::Nested {
                timeline: one.timeline.clone(),
                track,
                source_in: *source_in,
            });
        }
        work.op(op)?;
        changed = true;
    }
    if changed {
        Ok(())
    } else {
        Err(EditError::Op(OpError::OutOfRange {
            what: if available {
                "angle_unchanged"
            } else {
                "angle_track"
            },
        }))
    }
}

/// Switch the angle of `clips`, and with `linked` of the clips linked to them, to `angle`, of
/// those that `which` takes (Switch Multicam Clip Angle, p. 899).
pub(super) fn switch_angle(
    work: &mut Work,
    clips: &[Id],
    angle: usize,
    which: Which,
    linked: bool,
) -> Result<(), EditError> {
    let found = of_multicam(work, clips, linked)?;
    switch_each(work, &found, angle, which)
}

/// Cut `clips`, and with `linked` the clips linked to them, at frame `at`, and switch the part
/// from `at` on to `angle`, as a click on an angle of the Multicam Viewer does (p. 897): the
/// cut is a through edit, which a delete of it takes away. A clip that starts at `at` is
/// switched whole; one that `at` is not in is refused as `nothing_at`.
pub(super) fn cut_angle(
    work: &mut Work,
    clips: &[Id],
    at: i64,
    angle: usize,
    (which, linked): (Which, bool),
) -> Result<(), EditError> {
    let found = of_multicam(work, clips, linked)?;
    let mut active = Vec::new();
    let mut cut: Vec<Id> = Vec::new();
    for one in found {
        let (_, clip) = work.owned(&one.id)?;
        if !(clip.start <= at && at < clip.end()) {
            if !clips.contains(&one.id) {
                continue;
            }
            return Err(EditError::NothingAt {
                track: Some(one.track.clone()),
                frame: at,
            });
        }
        if clip.start < at {
            cut.push(one.id.clone());
        }
        active.push(one);
    }
    work.blade(&cut, at)?;
    // The parts from `at` on: each clip that started there, and the second half of each cut.
    let mut after = Vec::with_capacity(active.len());
    for one in active {
        let track = work.track(&one.track)?;
        let Some(part) = track.clips.iter().find(|c| c.start == at) else {
            continue;
        };
        after.push(OfMulticam {
            id: part.id.clone(),
            ..one
        });
    }
    switch_each(work, &after, angle, which)
}

/// Put in place of each of `clips`, and with `linked` of the clips linked to them, the clips of
/// media that its angle shows where it lies, as Flatten Multicam Clip does (p. 899): a clip of
/// media for each clip of the track of its angle that it shows, as long as it shows it, so a
/// part of it that shows nothing of its angle is left empty. Each keeps the settings of the
/// clip that it is part of and its link, but not its markers, which lie in the multicam clip.
/// A clip that plays at a speed other than its own, or along speed points, or from a multicam
/// clip of another rate, is refused as `out_of_range` (`flatten`).
pub(super) fn flatten(work: &mut Work, clips: &[Id], linked: bool) -> Result<(), EditError> {
    let found = of_multicam(work, clips, linked)?;
    for one in found {
        let (track, clip) = work.owned(&one.id)?;
        let pieces = pieces_of(work, &clip, &one)?;
        work.remove_alone(&clip.id)?;
        let mut added = Vec::with_capacity(pieces.len());
        for piece in pieces {
            added.push(work.insert(&track, piece)?);
        }
        work.reattach_pieces(&clip, added.first(), added.last());
    }
    Ok(())
}

/// The clips of media that `clip`, a clip of a multicam clip, shows on its timeline.
fn pieces_of(work: &Work, clip: &Clip, of: &OfMulticam) -> Result<Vec<Clip>, EditError> {
    use crate::keyframes::{self, Align, KeyBase};
    let refused = || EditError::Op(OpError::OutOfRange { what: "flatten" });
    let (Some((_, angle)), Some(begins)) = (clip.nested(), clip.source_in()) else {
        return Err(refused());
    };
    let other = work
        .project()
        .timelines
        .iter()
        .find(|t| t.id == of.timeline)
        .map(|t| &**t)
        .ok_or_else(|| missing("timeline", &of.timeline))?;
    let plain = clip.speed == Speed::ONE && !clip.reverse && clip.retime.is_none();
    if !plain || other.rate != work.rate() {
        return Err(refused());
    }
    let rate = other.rate;
    // The frame of the multicam clip that the clip begins at, to the frame below.
    let whole = i128::from(begins.ticks) * i128::from(rate.num);
    let per = i128::from(begins.scale.max(1)) * i128::from(rate.den);
    let first = i64::try_from(whole.div_euclid(per)).map_err(|_| refused())?;
    let last = first + clip.length;
    let Some(inner) = other.tracks.iter().find(|t| t.id == *angle) else {
        return Err(missing("track", angle));
    };
    let mut pieces = Vec::new();
    for shown in &inner.clips {
        let (from, to) = (shown.start.max(first), shown.end().min(last));
        if from >= to {
            continue;
        }
        let Some(within) = shown.source_in() else {
            return Err(refused());
        };
        let Source::Media { media, .. } = &shown.source else {
            return Err(refused());
        };
        if shown.speed != Speed::ONE || shown.reverse || shown.retime.is_some() {
            return Err(refused());
        }
        let tick = source_tick(shown, from - shown.start, rate, within.scale);
        let source = Source::Media {
            media: media.clone(),
            source_in: Time {
                ticks: tick,
                scale: within.scale,
            },
        };
        let mut piece = Clip {
            id: Id::new(),
            source,
            start: clip.start + (from - first),
            length: to - from,
            markers: Vec::new(),
            ..clip.clone()
        };
        let old = KeyBase::of_clip(clip, work.project(), work.timeline());
        let new = KeyBase::of_clip(&piece, work.project(), work.timeline());
        piece.shift_keys(first - from);
        let align = Align::StartFrame;
        piece.transform = keyframes::aligned_transform(&piece.transform, old, new, align);
        piece.crop = keyframes::aligned_crop(&piece.crop, old, new, align);
        piece.grade = keyframes::aligned(&piece.grade, Some(old), Some(new), align);
        piece.fusion = piece
            .fusion
            .as_ref()
            .map(|f| keyframes::aligned_fusion(f, old, new, align));
        #[allow(
            clippy::cast_precision_loss,
            reason = "timeline offsets fit within 53 bits"
        )]
        let shift = crate::audio::param::seconds(Time {
            ticks: tick,
            scale: within.scale,
        }) - crate::audio::param::seconds(begins)
            - (from - first) as f64 * f64::from(rate.den) / f64::from(rate.num);
        for param in [&mut piece.gain_db, &mut piece.pan] {
            if let crate::audio::AudioParam::Keys(keys) = param {
                for key in keys {
                    #[allow(
                        clippy::cast_possible_truncation,
                        reason = "round to a whole key tick and saturate like the addition below"
                    )]
                    let delta = (shift * f64::from(key.at.scale)).round() as i64;
                    key.at.ticks = key.at.ticks.saturating_add(delta);
                }
            }
        }
        if from != first {
            piece.fade_in = 0;
            piece.audio_fade_in = None;
        }
        if to != last {
            piece.fade_out = 0;
            piece.audio_fade_out = None;
        }
        piece.fade_in = piece.fade_in.min(piece.length);
        piece.fade_out = piece.fade_out.min(piece.length - piece.fade_in);
        pieces.push(piece);
    }
    Ok(pieces)
}
