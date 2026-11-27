//! Smart bins of the media pool (Reference Manual 20, p. 115): collections of the media that
//! match rules, shown beside the bins, and which collections the engine makes by themselves
//! (Automatic Smart Bins: one for each named person, each sound category and each sound label).
//! A smart bin holds no media: which media falls in it is worked out from its rules each time
//! ([`matches`]).

use serde::{Deserialize, Serialize};

use crate::ai::{chars_within, check_id, is_false, is_true, range, yes};
use crate::ops::OpError;
use crate::project::{Id, Media, Project};

/// The most characters of the name of a smart bin.
pub const LONGEST_NAME: usize = 100;

/// The most rules of a smart bin.
pub const MOST_RULES: usize = 32;

/// The most characters of the value of a rule.
pub const LONGEST_VALUE: usize = 200;

/// A smart bin: a name and the rules that its media match.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmartBin {
    /// `f` and a number where the engine made it (the letter `f` joins the letters of the ids
    /// that the engine makes); else 1 to [`crate::ai::LONGEST_ID`] characters, as given.
    pub id: Id,
    /// 1 to [`LONGEST_NAME`] characters.
    pub name: String,
    /// Whether every rule must hold (Match All), else any (Match Any).
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub all: bool,
    /// 1 to [`MOST_RULES`] rules.
    pub rules: Vec<Rule>,
}

/// A rule of a smart bin: a field of media, a test, and the value that it is tested against.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// What of media is tested.
    pub field: RuleField,
    /// How it is tested.
    pub test: RuleTest,
    /// What it is tested against: 0 to [`LONGEST_VALUE`] characters, a number for a test of
    /// `above` or `below`.
    pub value: String,
}

/// What of media a rule tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleField {
    /// Its name.
    Name,
    /// The camera of its slate.
    Camera,
    /// The angle of its slate.
    Angle,
    /// The scene of its slate.
    Scene,
    /// The shot of its slate.
    Shot,
    /// The take of its slate.
    Take,
    /// The names of the people seen in it.
    People,
    /// The category of its sound.
    SoundCategory,
    /// The labels of its sound.
    SoundLabel,
    /// The text of its transcript.
    Transcript,
    /// The codec of its picture, else of its sound.
    Codec,
    /// The rate of its picture, in frames a second.
    Rate,
    /// How long it lasts, in seconds.
    Duration,
    /// The width of its picture, in pixels.
    Width,
    /// The height of its picture, in pixels.
    Height,
    /// What it is: `video`, `audio` or `still`.
    Kind,
}

/// How a rule tests a field of media.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleTest {
    /// It is the value.
    Is,
    /// It is not the value.
    IsNot,
    /// It holds the value.
    Contains,
    /// It does not hold the value.
    Excludes,
    /// It begins with the value.
    StartsWith,
    /// It is a number above the value.
    Above,
    /// It is a number below the value.
    Below,
}

/// Which collections are made by themselves (Automatic Smart Bins, p. 115).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutoBins {
    /// One for each named person (p. 414).
    #[serde(default, skip_serializing_if = "is_false")]
    pub people: bool,
    /// One for each sound category and each sound label held (p. 415).
    #[serde(default, skip_serializing_if = "is_false")]
    pub sound: bool,
}

impl AutoBins {
    /// Whether none is made: such is not written.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's skip_serializing_if passes the field by reference"
    )]
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl SmartBin {
    /// Check it: an id of 1 to [`crate::ai::LONGEST_ID`] characters that does not start with
    /// `$`, a name of 1 to [`LONGEST_NAME`] characters, and 1 to [`MOST_RULES`] rules, each of a
    /// value of at most [`LONGEST_VALUE`] characters. That no two smart bins have one id is
    /// checked of the project's ([`crate::ai::check_project`]).
    ///
    /// # Errors
    /// [`OpError::Dollar`] of an id that starts with `$`, else [`OpError::OutOfRange`] of
    /// `smart_bin`.
    pub fn check(&self) -> Result<(), OpError> {
        check_id("smart_bin", &self.id)?;
        let fits = chars_within(&self.name, 1, LONGEST_NAME)
            && (1..=MOST_RULES).contains(&self.rules.len())
            && self
                .rules
                .iter()
                .all(|rule| chars_within(&rule.value, 0, LONGEST_VALUE));
        if fits {
            Ok(())
        } else {
            Err(range("smart_bin"))
        }
    }
}

/// Whether `media` falls in `bin`: each rule tested against what the project holds of it, text
/// compared without case (Unicode lower case), numbers parsed from `value` (`Rate` in frames a
/// second, `Duration` in seconds); `Transcript` against `transcript_text` (none: the rule fails).
///
/// A stub of this signature until smart bins are worked out: no media falls in any bin.
#[must_use]
pub fn matches(
    project: &Project,
    bin: &SmartBin,
    media: &Media,
    transcript_text: Option<&str>,
) -> bool {
    let _ = (project, bin, media, transcript_text);
    false
}
