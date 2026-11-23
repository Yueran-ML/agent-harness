//! What a client is told of the sound of camera raw (plan R8).
//!
//! The sound of a file that a source of camera raw claims is read through that source, by the
//! same readers as the sound of every other file ([`columbina_media::AudioDecoder`]): the
//! mixer of the playback and of an export, the waveforms and the analyses. Where it cannot be
//! read, why is kept by the file ([`columbina_media::unheard`]) until it is read again, and
//! `raw.status` tells it of the media of that file as its `sound`:
//!
//! - `plugin`: the plugin failed as the sound was read (it could not be started, it ended, it
//!   did not answer in time). It is started again when the sound is next read.
//! - `unsupported`: the plugin reads no sound (it does not answer `audio`), as a plugin
//!   written before sound was read: its pictures are developed, and its sound is silent.
//! - any other reason of a file that cannot be read.
//!
//! What a clip that cannot be heard is then is the matter of whoever reads it: the playback
//! plays it as silence and goes on, a waveform is refused with why, and an export of a clip
//! that is heard fails, naming the plugin, since no sound of such a clip is ever written as
//! silence (as no picture of one is written as nothing); a clip that is muted is exported as
//! the silence that it is.

use std::path::Path;

use columbina_media::Unheard;
use columbina_model::Media;
use serde_json::{json, Value};

/// What is told of the sound of `media`, where it could not be read when it was last read:
/// `{"state": "silent", "reason", "plugin", "message"}`; none where it was read, or was not
/// read yet.
#[must_use]
pub fn told(media: &Media, unheard: &[Unheard]) -> Option<Value> {
    let path = Path::new(&media.path);
    let found = unheard.iter().find(|unheard| unheard.path == path)?;
    Some(json!({
        "state": "silent",
        "reason": found.reason,
        "plugin": found.plugin,
        "message": found.message,
    }))
}

/// Add what is told of the sound of `media` to its state in `raw.status`, as its `sound`: of
/// media whose plugin claims its file (`available` or `plugin_failed`), and of no other, whose
/// sound is not read at all.
pub fn tell(state: &mut Value, media: &Media, unheard: &[Unheard]) {
    let read = state["state"] == "available" || state["state"] == "plugin_failed";
    if !read {
        return;
    }
    if let (Some(sound), Some(members)) = (told(media, unheard), state.as_object_mut()) {
        members.insert("sound".to_owned(), sound);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use columbina_model::Project;

    fn media(path: &str) -> Media {
        let mut media = columbina_model::Shared::into_inner(Project::sample().media.remove(0));
        path.clone_into(&mut media.path);
        media
    }

    fn unheard(path: &str, reason: &'static str) -> Unheard {
        Unheard {
            path: PathBuf::from(path),
            reason,
            plugin: Some("fake-raw".to_owned()),
            message: "the plugin fake-raw failed: its process ended".to_owned(),
        }
    }

    #[test]
    fn the_sound_of_media_is_told_of_only_where_it_could_not_be_read() {
        let noted = [unheard("C:\\clips\\A001.fraw", "plugin")];
        let mut state = json!({"id": "m1", "state": "available"});
        tell(&mut state, &media("C:\\clips\\A001.fraw"), &noted);
        assert_eq!(
            state["sound"],
            json!({"state": "silent", "reason": "plugin", "plugin": "fake-raw",
                   "message": "the plugin fake-raw failed: its process ended"})
        );
        // Another file was read, or was not read yet: nothing is said of its sound.
        let mut other = json!({"id": "m2", "state": "available"});
        tell(&mut other, &media("C:\\clips\\A002.fraw"), &noted);
        assert_eq!(other.get("sound"), None);
        // Of media whose plugin is not there, its sound is not read at all.
        let mut needs = json!({"id": "m1", "state": "needs_plugin"});
        tell(&mut needs, &media("C:\\clips\\A001.fraw"), &noted);
        assert_eq!(needs.get("sound"), None);
    }
}
