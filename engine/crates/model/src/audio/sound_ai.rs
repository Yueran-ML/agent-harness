//! The sound by models of a clip or of a track (Reference Manual 20, pp. 3937–3942): Voice
//! Isolation, the Dialogue Leveler, the Dialogue Separator and the Music Remixer; and the Track
//! Category of the AI Audio Assistant (p. 3890).
//!
//! A track's are its Track FX, in its strip ([`super::Strip::sound_ai`]); a clip's are its own,
//! in what it sets of the AI features. What a clip of a track plays is each item of its own over
//! the track's ([`in_force`]): the Track FX of models work clip by clip, each clip's media
//! processed offline, so that the thread of the mix never runs a model (D9). A bus has none.

use serde::{Deserialize, Serialize};

use super::fx::within;
use crate::ops::OpError;

/// The sound by models of a clip, or of a track (its Track FX, p. 3937): each item none where it
/// is not set, so that nothing set is written as nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundAi {
    /// Voice Isolation (p. 3942).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_isolation: Option<VoiceIsolation>,
    /// The Dialogue Leveler (pp. 3938–3939).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialogue_leveler: Option<DialogueLeveler>,
    /// The Dialogue Separator (p. 3939).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialogue_separator: Option<DialogueSeparator>,
    /// The Music Remixer (p. 3942).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music_remixer: Option<MusicRemixer>,
}

impl SoundAi {
    /// Whether it sets nothing: no item.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.voice_isolation.is_none()
            && self.dialogue_leveler.is_none()
            && self.dialogue_separator.is_none()
            && self.music_remixer.is_none()
    }

    /// Check its items: the amount of Voice Isolation from 0 to 100, the Output Gain of the
    /// Dialogue Leveler from 0 to 6 dB, and each level of the Dialogue Separator and of the stems
    /// of the Music Remixer from -60 dB (off) to 12 dB.
    ///
    /// # Errors
    /// A setting is out of its range (`out_of_range`, `sound_ai`).
    pub fn check(&self) -> Result<(), OpError> {
        let stem = |db: f64| within(db, OFF_DB, MOST_DB);
        let isolation = self
            .voice_isolation
            .as_ref()
            .is_none_or(|item| within(item.amount, 0.0, 100.0));
        let leveler = self
            .dialogue_leveler
            .as_ref()
            .is_none_or(|item| within(item.output_gain_db, 0.0, 6.0));
        let separator = self.dialogue_separator.as_ref().is_none_or(|item| {
            [item.voice_db, item.background_db, item.ambience_db]
                .into_iter()
                .all(stem)
        });
        let remixer = self.music_remixer.as_ref().is_none_or(|item| {
            [item.vocals, item.drums, item.bass, item.other]
                .iter()
                .all(|level| stem(level.gain_db))
        });
        if isolation && leveler && separator && remixer {
            Ok(())
        } else {
            Err(OpError::OutOfRange { what: "sound_ai" })
        }
    }
}

/// The lowest level of a stem, in decibels, which is off.
pub const OFF_DB: f64 = -60.0;

/// The highest level of a stem, in decibels.
pub const MOST_DB: f64 = 12.0;

/// Voice Isolation (p. 974, p. 3942): the voices kept and what is about them taken away, by
/// `amount`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VoiceIsolation {
    /// Whether it is on: on for a new one.
    pub on: bool,
    /// Amount, from 0 to 100: how much of what is not voice is taken away. 75 for a new one, as
    /// the manual finds 70 to 80 natural.
    pub amount: f64,
    /// Strong: the voices taken out of the music first (by `UVR-MDX-NET Voc_FT`), so that music
    /// under them goes too. Off for a new one.
    pub strong: bool,
}

impl Default for VoiceIsolation {
    fn default() -> Self {
        Self {
            on: true,
            amount: 75.0,
            strong: false,
        }
    }
}

/// The Dialogue Leveler (pp. 3938–3939): the dialogue brought to an even level.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the switches of the Dialogue Leveler"
)]
pub struct DialogueLeveler {
    /// Whether it is on: on for a new one.
    pub on: bool,
    /// The preset: Allow Wider Dynamics for a new one.
    pub preset: LevelerPreset,
    /// Reduce Loud Dialogue: on for a new one.
    pub reduce_loud: bool,
    /// Lift Soft Dialogue: on for a new one.
    pub lift_soft: bool,
    /// Background Reduction: off for a new one.
    pub background_reduction: bool,
    /// Output Gain, in decibels, from 0 to 6: 0 for a new one.
    pub output_gain_db: f64,
}

impl Default for DialogueLeveler {
    fn default() -> Self {
        Self {
            on: true,
            preset: LevelerPreset::AllowWiderDynamics,
            reduce_loud: true,
            lift_soft: true,
            background_reduction: false,
            output_gain_db: 0.0,
        }
    }
}

/// The Dialogue Separator (p. 3939): the voice, the background and the ambience (the reverb of
/// the room), each at its own level, in decibels from -60 (off) to 12.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DialogueSeparator {
    /// Whether it is on: on for a new one.
    pub on: bool,
    /// The level of the voice: 0 for a new one.
    pub voice_db: f64,
    /// The level of the background: 0 for a new one.
    pub background_db: f64,
    /// The level of the ambience: 0 for a new one.
    pub ambience_db: f64,
}

impl Default for DialogueSeparator {
    fn default() -> Self {
        Self {
            on: true,
            voice_db: 0.0,
            background_db: 0.0,
            ambience_db: 0.0,
        }
    }
}

/// The Music Remixer (p. 3942): the vocals, the drums, the bass and the rest of a piece of music,
/// each at its own level or muted. With every stem at 0 dB it plays the music as it is.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MusicRemixer {
    /// Whether it is on: on for a new one.
    pub on: bool,
    /// The vocals.
    pub vocals: StemLevel,
    /// The drums.
    pub drums: StemLevel,
    /// The bass.
    pub bass: StemLevel,
    /// The rest of the music, the guitar in it (no stem of its own is made).
    pub other: StemLevel,
}

impl Default for MusicRemixer {
    fn default() -> Self {
        Self {
            on: true,
            vocals: StemLevel::default(),
            drums: StemLevel::default(),
            bass: StemLevel::default(),
            other: StemLevel::default(),
        }
    }
}

/// The level of a stem of the Music Remixer: at 0 dB and not muted for a new one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StemLevel {
    /// In decibels, from -60 (off) to 12.
    pub gain_db: f64,
    /// Whether it is muted.
    pub mute: bool,
}

/// The preset of the Dialogue Leveler (p. 3938).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LevelerPreset {
    /// Allow Wider Dynamics, for a new one.
    #[default]
    AllowWiderDynamics,
    /// More Lift for Low Levels.
    MoreLift,
    /// Lift Soft Whispery Sources.
    LiftSoft,
    /// Optimize Moderate Levels.
    OptimizeModerate,
}

/// The Track Category of a track of sound (p. 3890): what the AI Audio Assistant takes it for,
/// set by hand from the track header's context menu, and read before the classes of its clips.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackCategory {
    /// Dialogue.
    Dialogue,
    /// Music.
    Music,
    /// Effects.
    Effects,
    /// Other.
    Other,
}

/// The sound by models in force for a clip on a track: of each item, the clip's where it sets
/// one, else the strip's of its track; and an item that is not `on` is none, so that a clip that
/// sets an item off plays without the track's.
#[must_use]
pub fn in_force(clip: Option<&SoundAi>, strip: Option<&SoundAi>) -> SoundAi {
    let none = SoundAi::default();
    let (clip, strip) = (clip.unwrap_or(&none), strip.unwrap_or(&none));
    SoundAi {
        voice_isolation: clip
            .voice_isolation
            .or(strip.voice_isolation)
            .filter(|item| item.on),
        dialogue_leveler: clip
            .dialogue_leveler
            .or(strip.dialogue_leveler)
            .filter(|item| item.on),
        dialogue_separator: clip
            .dialogue_separator
            .or(strip.dialogue_separator)
            .filter(|item| item.on),
        music_remixer: clip
            .music_remixer
            .or(strip.music_remixer)
            .filter(|item| item.on),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::audio::{automatable, Strip};
    use crate::ops::{apply, apply_done, Op};
    use crate::project::Project;

    /// Voice Isolation of `amount`, on.
    fn isolation(amount: f64) -> SoundAi {
        SoundAi {
            voice_isolation: Some(VoiceIsolation {
                amount,
                ..VoiceIsolation::default()
            }),
            ..SoundAi::default()
        }
    }

    #[test]
    fn a_new_item_is_as_the_palette_has_it_at_first_and_is_read_so_where_it_is_left_out() {
        let voice = VoiceIsolation::default();
        assert!(voice.on && !voice.strong);
        assert_eq!(voice.amount, 75.0);
        let leveler = DialogueLeveler::default();
        assert!(leveler.on && leveler.reduce_loud && leveler.lift_soft);
        assert!(!leveler.background_reduction);
        assert_eq!(leveler.preset, LevelerPreset::AllowWiderDynamics);
        assert_eq!(leveler.output_gain_db, 0.0);
        let separator = DialogueSeparator::default();
        assert!(separator.on);
        assert_eq!(
            [
                separator.voice_db,
                separator.background_db,
                separator.ambience_db
            ],
            [0.0; 3]
        );
        let remixer = MusicRemixer::default();
        assert!(remixer.on);
        for stem in [remixer.vocals, remixer.drums, remixer.bass, remixer.other] {
            assert_eq!(stem, StemLevel::default());
            assert!(!stem.mute);
        }
        // An item that is given without its settings is a new one.
        let read: SoundAi = serde_json::from_value(json!({
            "voice_isolation": {}, "dialogue_leveler": {}, "dialogue_separator": {},
            "music_remixer": {"drums": {"mute": true}},
        }))
        .unwrap();
        assert_eq!(read.voice_isolation, Some(voice));
        assert_eq!(read.dialogue_leveler, Some(leveler));
        assert_eq!(read.dialogue_separator, Some(separator));
        let drums = StemLevel {
            mute: true,
            ..StemLevel::default()
        };
        assert_eq!(read.music_remixer, Some(MusicRemixer { drums, ..remixer }));
        assert_eq!(
            serde_json::to_value(LevelerPreset::LiftSoft).unwrap(),
            json!("lift_soft")
        );
        assert_eq!(
            serde_json::to_value(TrackCategory::Effects).unwrap(),
            json!("effects")
        );
        // What is not a setting of an item is refused.
        assert!(serde_json::from_value::<SoundAi>(json!({"voice_convert": {}})).is_err());
        assert!(
            serde_json::from_value::<SoundAi>(json!({"voice_isolation": {"gain": 1.0}})).is_err()
        );
    }

    #[test]
    fn sound_by_models_that_sets_nothing_is_written_as_nothing() {
        assert_eq!(serde_json::to_value(SoundAi::default()).unwrap(), json!({}));
        assert!(SoundAi::default().is_empty());
        let set = isolation(60.0);
        assert!(!set.is_empty());
        assert_eq!(
            serde_json::to_value(&set).unwrap(),
            json!({"voice_isolation": {"on": true, "amount": 60.0, "strong": false}})
        );
        let read: SoundAi = serde_json::from_value(serde_json::to_value(&set).unwrap()).unwrap();
        assert_eq!(read, set);
    }

    #[test]
    fn the_item_of_a_clip_is_taken_over_the_tracks_and_an_item_that_is_off_is_none() {
        let track = SoundAi {
            dialogue_leveler: Some(DialogueLeveler::default()),
            ..isolation(80.0)
        };
        // Nothing of the clip's own: the track's.
        assert_eq!(in_force(None, Some(&track)), track);
        assert_eq!(in_force(Some(&SoundAi::default()), Some(&track)), track);
        // The clip's amount over the track's, the track's leveler kept.
        let clip = isolation(40.0);
        assert_eq!(
            in_force(Some(&clip), Some(&track)),
            SoundAi {
                dialogue_leveler: Some(DialogueLeveler::default()),
                ..isolation(40.0)
            }
        );
        // A clip that sets its item off plays without the track's.
        let off = SoundAi {
            voice_isolation: Some(VoiceIsolation {
                on: false,
                ..VoiceIsolation::default()
            }),
            ..SoundAi::default()
        };
        assert_eq!(
            in_force(Some(&off), Some(&track)),
            SoundAi {
                dialogue_leveler: Some(DialogueLeveler::default()),
                ..SoundAi::default()
            }
        );
        // An item of the track that is off is none; so is all of it without either.
        let quiet = SoundAi {
            music_remixer: Some(MusicRemixer {
                on: false,
                ..MusicRemixer::default()
            }),
            ..SoundAi::default()
        };
        assert_eq!(in_force(None, Some(&quiet)), SoundAi::default());
        assert_eq!(in_force(None, None), SoundAi::default());
        assert_eq!(in_force(Some(&clip), None), clip);
    }

    #[test]
    fn each_level_beyond_its_bounds_is_refused_as_sound_ai() {
        let refused = Err(OpError::OutOfRange { what: "sound_ai" });
        assert_eq!(isolation(0.0).check(), Ok(()));
        assert_eq!(isolation(100.0).check(), Ok(()));
        assert_eq!(isolation(100.5).check(), refused);
        assert_eq!(isolation(-1.0).check(), refused);
        assert_eq!(isolation(f64::NAN).check(), refused);
        let leveler = |output_gain_db: f64| SoundAi {
            dialogue_leveler: Some(DialogueLeveler {
                output_gain_db,
                ..DialogueLeveler::default()
            }),
            ..SoundAi::default()
        };
        assert_eq!(leveler(6.0).check(), Ok(()));
        assert_eq!(leveler(6.1).check(), refused);
        assert_eq!(leveler(-0.1).check(), refused);
        let separator = |ambience_db: f64| SoundAi {
            dialogue_separator: Some(DialogueSeparator {
                ambience_db,
                ..DialogueSeparator::default()
            }),
            ..SoundAi::default()
        };
        assert_eq!(separator(OFF_DB).check(), Ok(()));
        assert_eq!(separator(MOST_DB).check(), Ok(()));
        assert_eq!(separator(MOST_DB + 0.5).check(), refused);
        assert_eq!(separator(OFF_DB - 0.5).check(), refused);
        let remixer = |gain_db: f64| SoundAi {
            music_remixer: Some(MusicRemixer {
                bass: StemLevel {
                    gain_db,
                    mute: false,
                },
                ..MusicRemixer::default()
            }),
            ..SoundAi::default()
        };
        assert_eq!(remixer(-12.0).check(), Ok(()));
        assert_eq!(remixer(13.0).check(), refused);
        assert_eq!(remixer(f64::INFINITY).check(), refused);
        assert_eq!(SoundAi::default().check(), Ok(()));
    }

    #[test]
    fn a_bus_refuses_sound_by_models_and_the_strip_of_a_track_holds_it() {
        let strip = Strip {
            sound_ai: Some(isolation(70.0)),
            ..Strip::to_first_bus()
        };
        assert_eq!(strip.check(false), Ok(()));
        assert_eq!(
            strip.check(true),
            Err(OpError::OutOfRange { what: "sound_ai" })
        );
        let wrong = Strip {
            sound_ai: Some(isolation(170.0)),
            ..Strip::to_first_bus()
        };
        assert_eq!(
            wrong.check(false),
            Err(OpError::OutOfRange { what: "sound_ai" })
        );
        // Through the operations: a bus's strip is refused it.
        let mut project = Project::sample();
        let before = project.clone();
        let error = apply(
            &mut project,
            Op::SetBus {
                timeline: "t1".into(),
                id: "B1".into(),
                patch: json!({"strip": {"sound_ai": {"voice_isolation": {}}}}),
            },
        )
        .unwrap_err();
        assert_eq!(error, OpError::OutOfRange { what: "sound_ai" });
        assert_eq!(project, before);
    }

    #[test]
    fn a_strip_without_sound_by_models_is_written_as_before_and_one_with_it_after_its_track_fx() {
        let plain = serde_json::to_string(&Strip::to_first_bus()).unwrap();
        assert!(!plain.contains("sound_ai"), "{plain}");
        let strip = Strip {
            sound_ai: Some(isolation(70.0)),
            ..Strip::to_first_bus()
        };
        let text = serde_json::to_string(&strip).unwrap();
        let at = |key: &str| text.find(key).unwrap_or_else(|| panic!("{key} in {text}"));
        assert!(at("\"track_fx\"") < at("\"sound_ai\"") && at("\"sound_ai\"") < at("\"order\""));
        let read: Strip = serde_json::from_str(&text).unwrap();
        assert_eq!(read, strip);
        // It has no lane: the mix reads it as stems made offline, not as a lane moves a setting.
        let view = automatable(&strip);
        assert_eq!(view.get("sound_ai"), None);
        assert_eq!(view, automatable(&Strip::to_first_bus()));
    }

    #[test]
    fn the_sound_by_models_of_a_track_is_set_by_a_patch_of_its_strip_and_taken_back_by_its_inverse()
    {
        let mut project = Project::sample();
        let before = project.clone();
        let (done, inverse) = apply_done(
            &mut project,
            Op::SetTrackAudio {
                timeline: "t1".into(),
                track: "A1".into(),
                patch: json!({"strip": {"sound_ai": {"voice_isolation": {"amount": 60.0}}}}),
            },
        )
        .unwrap();
        let track = &project.timelines[0].tracks[1];
        assert_eq!(track.audio.strip.sound_ai, Some(isolation(60.0)));
        assert_eq!(
            inverse,
            Op::SetTrackAudio {
                timeline: "t1".into(),
                track: "A1".into(),
                patch: json!({"strip": {"sound_ai": null}}),
            }
        );
        let after = project.clone();
        apply(&mut project, inverse).unwrap();
        assert_eq!(project, before);
        apply(&mut project, done).unwrap();
        assert_eq!(project, after);
    }
}
