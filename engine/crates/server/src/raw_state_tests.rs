//! What is told of the camera raw of a project whose plugin is not there, is there, or fails;
//! and the export that is refused by the clip and by the plugin.

use std::sync::Arc;

use columbina_media::raw::{RawClip, RawSource};
use columbina_model::{apply, Op};

use super::*;

/// A source that claims the files of Blackmagic RAW, and reads none: it fails as a plugin
/// whose process does not answer, or says that the file is not there.
struct Claims {
    fails: bool,
}

impl Claims {
    fn error(&self) -> MediaError {
        if self.fails {
            MediaError::Plugin {
                plugin: "blackmagic-raw".to_owned(),
                message: "it did not answer in 20 s".to_owned(),
            }
        } else {
            MediaError::Io(std::io::Error::from(std::io::ErrorKind::NotFound))
        }
    }
}

impl RawSource for Claims {
    fn id(&self) -> &'static str {
        "blackmagic-raw"
    }

    fn name(&self) -> &'static str {
        "Blackmagic RAW"
    }

    fn extensions(&self) -> Vec<String> {
        vec!["braw".to_owned()]
    }

    fn probe(&self, _: &Path) -> Result<RawFacts, MediaError> {
        Err(self.error())
    }

    fn open(&self, _: &Path) -> Result<Box<dyn RawClip>, MediaError> {
        Err(self.error())
    }
}

const NOT_INSTALLED: &str = "it is Blackmagic RAW, which the plugin Blackmagic RAW \
                             (blackmagic-raw) reads, and that plugin is not installed";

/// The sample, its media a file of Blackmagic RAW; the id of that media, of its timeline, of
/// its track of picture, and of the first clip of that track.
fn shot() -> (Project, String, String, String, String) {
    let mut project = Project::sample();
    "D:/shots/A001_C003.braw".clone_into(&mut project.media[0].path);
    "A001_C003.braw".clone_into(&mut project.media[0].name);
    let media = project.media[0].id.clone();
    let timeline = project.timelines[0].id.clone();
    let track = project.timelines[0]
        .tracks
        .iter()
        .find(|track| track.kind == TrackKind::Video)
        .expect("the sample has a track of picture");
    let clip = track.clips[0].id.clone();
    let track = track.id.clone();
    (project, media, timeline, track, clip)
}

fn installed(fails: bool) -> Registry {
    let registry = Registry::new();
    registry.set(vec![Arc::new(Claims { fails })], Vec::new());
    registry
}

#[test]
fn an_export_whose_range_holds_a_clip_of_a_plugin_that_is_not_installed_is_refused_by_both() {
    let (mut project, media, timeline, track, clip) = shot();
    let registry = Registry::new();
    let first = columbina_model::raw::clip_of(&project, &clip).expect("the clip is there");
    let (start, last) = (first.start, first.end() - 1);
    let fault = exportable_in(&registry, &project, &timeline, None).unwrap_err();
    assert_eq!(fault.code, rpc::CANNOT_READ);
    assert_eq!(
        fault.message,
        format!(
            "the clip {clip} (A001_C003.braw) of track {track}, at frames {start} to {last}, \
             cannot be exported: {NOT_INSTALLED}"
        )
    );
    let data = fault.data.unwrap();
    assert_eq!(data["reason"], "needs_plugin");
    assert_eq!(data["clip"], clip.as_str());
    assert_eq!(data["media"], media.as_str());
    assert_eq!(data["plugin"], "blackmagic-raw");
    assert_eq!(data["name"], "Blackmagic RAW");
    // A plugin that is installed and cannot be used is named with why.
    registry.set(
        Vec::new(),
        vec![(
            "blackmagic-raw".to_owned(),
            "its manifest is no JSON".to_owned(),
        )],
    );
    let fault = exportable_in(&registry, &project, &timeline, Some((start, start))).unwrap_err();
    assert!(
        fault
            .message
            .ends_with("and that plugin cannot be used: its manifest is no JSON"),
        "{}",
        fault.message
    );
    // Frames that hold no such clip are exported, and so is a timeline whose plugin is there.
    let beyond = Some((1_000_000, 1_000_010));
    assert_eq!(
        exportable_in(&registry, &project, &timeline, beyond),
        Ok(())
    );
    assert_eq!(
        exportable_in(&installed(false), &project, &timeline, None),
        Ok(())
    );
    // A clip that is off shows nothing, and keeps nothing from being exported.
    for track in &mut project.timelines[0].tracks {
        for clip in &mut track.clips {
            clip.enabled = false;
        }
    }
    assert_eq!(exportable_in(&registry, &project, &timeline, None), Ok(()));
    // Media that libav reads is nothing of this.
    let plain = Project::sample();
    let timeline = plain.timelines[0].id.clone();
    assert_eq!(
        exportable_in(&Registry::new(), &plain, &timeline, None),
        Ok(())
    );
}

#[test]
fn the_status_tells_each_media_of_camera_raw_as_its_plugin_is_now_without_the_project_opened_again()
{
    let (project, media, ..) = shot();
    let registry = Registry::new();
    assert_eq!(
        status_in(&registry, &project, false),
        json!({"media": [{
            "id": media,
            "state": "needs_plugin",
            "plugin": {"id": "blackmagic-raw", "name": "Blackmagic RAW"},
            "format": "Blackmagic RAW",
            "message": NOT_INSTALLED,
        }]})
    );
    // The plugin is installed and found: the same project is told of as available.
    registry.set(vec![Arc::new(Claims { fails: false })], Vec::new());
    let plugin = json!({"id": "blackmagic-raw", "name": "Blackmagic RAW"});
    assert_eq!(
        status_in(&registry, &project, false),
        json!({"media": [{"id": media, "state": "available", "plugin": plugin}]})
    );
    // Asked with a probe, a plugin that does not answer is told of as failed, by what it failed
    // with, and a file that is not there as not to be read.
    assert_eq!(
        status_in(&installed(true), &project, true),
        json!({"media": [{
            "id": media,
            "state": "plugin_failed",
            "plugin": plugin,
            "reason": "plugin",
            "message": "the plugin blackmagic-raw failed: it did not answer in 20 s",
        }]})
    );
    let unreadable = status_in(&installed(false), &project, true);
    assert_eq!(unreadable["media"][0]["state"], "unreadable");
    assert_eq!(unreadable["media"][0]["reason"], "not_found");
    // A project of no camera raw has none to tell of.
    assert_eq!(
        status_in(&registry, &Project::sample(), false),
        json!({"media": []})
    );
}

#[test]
fn what_is_set_of_a_clip_is_told_with_where_each_setting_in_force_was_set() {
    let (mut project, media, timeline, _, clip) = shot();
    for op in [
        json!({"op": "set_raw_default", "source": "blackmagic-raw",
               "raw": {"iso": 400, "gamma": "film"}}),
        json!({"op": "set_media_raw", "id": media, "raw": {"iso": 800}}),
        json!({"op": "set_clip_raw", "timeline": timeline, "clip": clip,
               "raw": {"exposure": 0.5}}),
    ] {
        apply(&mut project, serde_json::from_value::<Op>(op).unwrap()).unwrap();
    }
    // The plugin is not there: what is set is told all the same, by the plugin that the format
    // is known to be read by, and nothing of what the plugin would say.
    let got = got_in(&Registry::new(), &project, &project.media[0], Some(&clip));
    assert_eq!(got["media"], media.as_str());
    assert_eq!(got["clip"], clip.as_str());
    assert_eq!(got["raw"], true);
    assert_eq!(got["source"], "blackmagic-raw");
    assert_eq!(got["state"]["state"], "needs_plugin");
    assert_eq!(got["said"], Value::Null);
    assert_eq!(
        got["settings"],
        json!({
            "clip": {"exposure": 0.5},
            "media": {"iso": 800.0},
            "project": {"iso": 400.0, "gamma": "film"},
            "in_force": {"exposure": 0.5, "iso": 800.0, "gamma": "film"},
            "levels": {"exposure": "clip", "iso": "media", "gamma": "project"},
        })
    );
    // Of the media itself, the clip sets nothing.
    let got = got_in(&Registry::new(), &project, &project.media[0], None);
    assert_eq!(got["clip"], Value::Null);
    assert_eq!(got["settings"]["clip"], Value::Null);
    assert_eq!(
        got["settings"]["in_force"],
        json!({"iso": 800.0, "gamma": "film"})
    );
}

#[test]
fn an_error_of_a_plugin_is_told_with_the_clip_that_it_kept_from_being_read() {
    let (project, ..) = shot();
    let media = &project.media[0];
    let failed = MediaError::Plugin {
        plugin: "blackmagic-raw".to_owned(),
        message: "its process ended".to_owned(),
    };
    assert_eq!(
        named("c7", media, &failed),
        "the clip c7 (A001_C003.braw) cannot be read: the plugin blackmagic-raw failed: its \
         process ended"
    );
    // Any other error is as it was.
    assert_eq!(
        named("c7", media, &MediaError::NoVideo),
        "it has no picture"
    );
}
