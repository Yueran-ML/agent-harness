use clavilux_model::color_management::{Preset as ColorPreset, Science};
use clavilux_model::{ColorSettings, Rate};

use super::*;

#[test]
fn desktop_requests_use_preset_parameters_and_render_settings() {
    use crate::session::desktop_requests::read;

    let _: Nothing = read("render.presets.list");
    let apply: Apply = read("render.presets.apply");
    let save: Save = read("render.presets.save");
    as_asked(&save.settings, &save.extension, &apply.timeline).unwrap();
    let _: Import = read("render.presets.import");
    let _: Export = read("render.presets.export");
}

/// The presets of the studio as the clients are tested against them.
const FILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/data/render-presets.json"
);

fn reason(fault: &Fault) -> String {
    fault.data.as_ref().unwrap()["reason"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn object(value: Value) -> Map<String, Value> {
    serde_json::from_value(value).unwrap()
}

/// A preset of the user's named `name`: HEVC at a medium quality, into an MP4.
fn mine(name: &str) -> Preset {
    Preset {
        name: name.to_owned(),
        note: String::new(),
        extension: "mp4".to_owned(),
        settings: object(json!({"codec": "hevc", "quality": "medium"})),
        high_rate_bitrate: None,
        keyframe_seconds: None,
        quick_export: false,
    }
}

fn studio(id: &str) -> Preset {
    builtin::find(id).expect("a preset of the studio").preset
}

#[test]
fn the_presets_of_the_studio_are_the_table_that_the_clients_are_tested_against() {
    let presets: Vec<Value> = builtin::all()
        .into_iter()
        .map(|preset| Listed::of_studio(preset).json())
        .collect();
    let table = json!({"presets": presets});
    if std::env::var("CLAVILUX_WRITE_EXAMPLES").as_deref() == Ok("1") {
        let mut text = serde_json::to_string_pretty(&table).unwrap();
        text.push('\n');
        std::fs::write(FILE, text).unwrap();
        return;
    }
    let kept: Option<Value> = std::fs::read_to_string(FILE)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok());
    assert!(
        kept.as_ref() == Some(&table),
        "{FILE} is not the table of the presets of the studio as it is now: run the tests of \
         clavilux-server with CLAVILUX_WRITE_EXAMPLES=1 to write it anew"
    );
}

#[test]
#[allow(clippy::too_many_lines, reason = "one case after another")]
fn every_preset_of_the_studio_is_one_that_render_start_takes() {
    let all = builtin::all();
    assert_eq!(all.len(), 15);
    let project = Project::sample();
    for (at, preset) in all.iter().enumerate() {
        let key = &preset.key;
        assert!(
            all[..at]
                .iter()
                .all(|other| other.key != *key && other.preset.name != preset.preset.name),
            "{key} is named once"
        );
        assert_eq!(builtin::find(&preset.id()).as_ref(), Some(preset));
        let settings = &preset.preset.settings;
        let codec = settings.get("codec").and_then(Value::as_str);
        let asked = preset.preset.clone();
        let kept =
            checked(asked.clone()).unwrap_or_else(|fault| panic!("{key}: {}", fault.message));
        assert_eq!(kept, asked, "{key} is kept as it is written");
        // Every one of them is applied, the AV1 ones too.
        let applied = apply(&preset.preset, &project, "t1")
            .unwrap_or_else(|fault| panic!("{key}: {}", fault.message));
        assert_eq!(applied["settings"]["timeline"], "t1", "{key}");
        if let Some(codec) = codec {
            assert_eq!(applied["settings"]["codec"], codec, "{key}");
        }
        // What the encoders take, which a shape does not say.
        match codec {
            Some("prores") => {
                assert_eq!(preset.preset.extension, "mov", "{key}");
                for none in ["bitrate", "keyframe_interval", "b_frames"] {
                    assert!(
                        !settings.contains_key(none),
                        "{key}: prores takes no {none}"
                    );
                }
                assert_eq!(preset.preset.keyframe_seconds, None, "{key}");
            }
            // Main or Main 10 is as the bits of the project say.
            Some("hevc") => assert!(!settings.contains_key("profile"), "{key}"),
            Some("h264") => assert_eq!(settings["profile"], "high", "{key}"),
            // It has the one profile, and is written into an MP4.
            Some("av1") => {
                assert!(!settings.contains_key("profile"), "{key}");
                assert_eq!(preset.preset.extension, "mp4", "{key}");
                assert_eq!(preset.preset.keyframe_seconds, Some(0.5), "{key}");
            }
            Some(other) => panic!("{key}: {other}"),
            None => {
                assert_eq!(settings["video"], Value::Null, "{key}");
                assert_eq!(preset.preset.extension, "wav", "{key}");
            }
        }
        if let Some(rate) = settings.get("bitrate") {
            let low: Bitrate = serde_json::from_value(rate.clone()).unwrap();
            let high = preset.preset.high_rate_bitrate.expect("a higher rate");
            for rate in [low, high] {
                assert!((100_000..=800_000_000).contains(&rate.average), "{key}");
                assert!(rate.max.is_some_and(|max| max >= rate.average), "{key}");
            }
            assert!(high.average > low.average, "{key}");
        }
        let sound = &settings["audio"];
        if sound["codec"] == "aac" {
            let bits = sound["bitrate"].as_u64().unwrap();
            assert!(
                [128_000, 192_000, 256_000, 320_000].contains(&bits),
                "{key}"
            );
        } else {
            assert_eq!(sound["codec"], "pcm_s24le", "{key}");
            assert!(
                ["mov", "wav"].contains(&preset.preset.extension.as_str()),
                "{key}"
            );
        }
        assert!(
            !preset.preset.note.is_empty(),
            "{key} says where its numbers are from"
        );
    }
    // The platforms of Q3, the three masters and the sound alone; no Instagram, no Vimeo.
    let groups: Vec<&str> = all.iter().map(|preset| preset.group).collect();
    for group in ["bilibili", "douyin", "youtube", "master", "audio"] {
        assert!(groups.contains(&group), "{group}");
    }
    assert!(groups
        .iter()
        .all(|group| ["bilibili", "douyin", "youtube", "master", "audio"].contains(group)));
    // What no platform publishes is marked so.
    for preset in &all {
        let published = matches!(preset.group, "master" | "audio")
            || (preset.group == "youtube" && !preset.key.ends_with("_av1"));
        assert_eq!(preset.official, published, "{}", preset.key);
    }
    let vertical = studio("builtin:douyin_vertical");
    assert_eq!(
        vertical.settings["size"],
        json!({"width": 1080, "height": 1920, "scaling": "fill"})
    );
    let master = studio("builtin:prores_master");
    assert_eq!(master.settings["profile"], "hq");
    assert!(!master.settings.contains_key("size"), "as the timeline");
    assert_eq!(builtin::find("builtin:vimeo_1080p"), None);
    assert_eq!(builtin::find("youtube_1080p"), None);
}

#[test]
#[allow(clippy::too_many_lines, reason = "one case after another")]
fn the_user_s_presets_are_kept_one_file_each_and_updated_renamed_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("render-presets");
    // A library that is not there yet has the presets of the studio.
    let (listed, unusable) = list(&root).unwrap();
    assert_eq!(listed.len(), 15);
    assert!(listed.iter().all(|preset| preset.builtin));
    assert_eq!(listed[0].id, "builtin:bilibili_1080p");
    assert_eq!(unusable, [] as [serde_json::Value; 0]);
    assert!(!root.exists(), "listing makes no folder");

    let saved = save(&root, mine("  Mine  "), None).unwrap();
    assert_eq!(
        (
            saved.id.as_str(),
            saved.preset.name.as_str(),
            saved.group.as_str()
        ),
        ("Mine", "Mine", "user")
    );
    assert!(!saved.builtin);
    assert_eq!(saved.official, None);
    let file: Value = serde_json::from_slice(&fs::read(root.join("Mine.json")).unwrap()).unwrap();
    assert_eq!(file["format"], PRESET_FORMAT);
    assert_eq!(file["version"], VERSION);
    assert_eq!(file["name"], "Mine");
    assert_eq!(
        file["settings"],
        json!({"codec": "hevc", "quality": "medium"})
    );
    assert_eq!(saved.json()["id"], "Mine");
    assert_eq!(saved.json()["group"], "user");
    assert_eq!(saved.json()["builtin"], false);
    assert_eq!(saved.json()["official"], Value::Null);
    // Each is known by its name, among the user's and the studio's.
    assert_eq!(
        reason(&save(&root, mine("Mine"), None).unwrap_err()),
        "name_taken"
    );
    assert_eq!(
        reason(&save(&root, mine("YouTube 1080p"), None).unwrap_err()),
        "name_taken"
    );
    // An id is the name of a file: of the name made safe, and numbered where that is taken.
    assert_eq!(save(&root, mine("a:b"), None).unwrap().id, "a_b");
    assert_eq!(save(&root, mine("a_b"), None).unwrap().id, "a_b (2)");
    let (listed, unusable) = list(&root).unwrap();
    assert_eq!(unusable, [] as [serde_json::Value; 0]);
    assert_eq!(
        listed[15..]
            .iter()
            .map(|preset| preset.preset.name.as_str())
            .collect::<Vec<_>>(),
        ["a:b", "a_b", "Mine"],
        "the user's after the studio's, by their names"
    );
    assert!(listed[15..].iter().all(|preset| preset.group == "user"));
    // Update: in place, under the same id.
    let mut changed = mine("Mine");
    changed
        .settings
        .insert("quality".to_owned(), json!("small"));
    changed.quick_export = true;
    let updated = save(&root, changed.clone(), Some("Mine")).unwrap();
    assert_eq!((updated.id.as_str(), &updated.preset), ("Mine", &changed));
    assert_eq!(get(&root, "Mine").unwrap(), updated);
    assert_eq!(
        reason(&save(&root, mine("None"), Some("Nowhere")).unwrap_err()),
        "missing"
    );
    assert_eq!(
        reason(&save(&root, mine("None"), Some("builtin:h264_master")).unwrap_err()),
        "builtin"
    );
    // Renamed, it keeps its id and its file.
    let renamed = rename(&root, "Mine", "Theirs").unwrap();
    assert_eq!(
        (renamed.id.as_str(), renamed.preset.name.as_str()),
        ("Mine", "Theirs")
    );
    assert_eq!(get(&root, "Mine").unwrap().preset.name, "Theirs");
    assert_eq!(
        reason(&rename(&root, "Mine", "a:b").unwrap_err()),
        "name_taken"
    );
    assert_eq!(
        reason(&rename(&root, "Mine", " ").unwrap_err()),
        "out_of_range"
    );
    assert_eq!(
        reason(&rename(&root, "Nowhere", "x").unwrap_err()),
        "missing"
    );
    assert_eq!(
        reason(&rename(&root, "builtin:h264_master", "x").unwrap_err()),
        "builtin"
    );
    // Removed for good; those of the studio stay.
    remove(&root, "Mine").unwrap();
    assert_eq!(reason(&get(&root, "Mine").unwrap_err()), "missing");
    assert_eq!(reason(&remove(&root, "Mine").unwrap_err()), "missing");
    assert_eq!(
        reason(&remove(&root, "builtin:h264_master").unwrap_err()),
        "builtin"
    );
    assert_eq!(
        get(&root, "builtin:h264_master").unwrap().preset.name,
        "H.264 Master"
    );
    assert_eq!(reason(&get(&root, "builtin:none").unwrap_err()), "missing");
    // An id leads nowhere out of the folder.
    fs::write(dir.path().join("outside.json"), b"{}").unwrap();
    for id in ["../outside", "..\\outside", "", "a/b"] {
        assert_eq!(reason(&get(&root, id).unwrap_err()), "missing", "{id}");
        assert_eq!(reason(&remove(&root, id).unwrap_err()), "missing", "{id}");
    }
    assert!(dir.path().join("outside.json").is_file());
    // Nothing is left beside the files of the presets.
    let mut names: Vec<String> = fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["a_b (2).json", "a_b.json"]);
}

#[test]
fn presets_that_an_older_version_wrote_under_its_former_name_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("render-presets");
    save(&root, mine("Mine"), None).unwrap();
    // A preset of the library.
    let mut file: Value =
        serde_json::from_slice(&fs::read(root.join("Mine.json")).unwrap()).unwrap();
    file["format"] = json!(legacy::RENDER_PRESET_FORMAT);
    file["name"] = json!("Older");
    fs::write(root.join("Older.json"), file.to_string()).unwrap();
    let (listed, unusable) = list(&root).unwrap();
    assert_eq!(unusable, [] as [serde_json::Value; 0]);
    assert!(listed.iter().any(|preset| preset.id == "Older"));
    // A file of presets, exported.
    let path = dir.path().join("presets.json");
    export(&root, &["Mine".to_owned()], &path, false).unwrap();
    let mut exported: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    exported["format"] = json!(legacy::RENDER_PRESETS_FORMAT);
    fs::write(&path, exported.to_string()).unwrap();
    let kept = import(&dir.path().join("other-library"), &path).unwrap();
    assert_eq!(kept.len(), 1);
}

#[test]
fn a_file_that_is_no_preset_is_listed_as_unusable_and_the_others_are_listed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("render-presets");
    save(&root, mine("Mine"), None).unwrap();
    let good = fs::read(root.join("Mine.json")).unwrap();
    let with = |change: &dyn Fn(&mut Value)| {
        let mut file: Value = serde_json::from_slice(&good).unwrap();
        change(&mut file);
        file.to_string()
    };
    fs::write(root.join("broken.json"), "not json").unwrap();
    fs::write(
        root.join("other.json"),
        with(&|file| file["format"] = json!("a.theme")),
    )
    .unwrap();
    fs::write(
        root.join("newer.json"),
        with(&|file| file["version"] = json!(2)),
    )
    .unwrap();
    fs::write(
        root.join("bound.json"),
        with(&|file| file["settings"]["timeline"] = json!("t1")),
    )
    .unwrap();
    fs::write(
        root.join("more.json"),
        with(&|file| file["unheard_of"] = json!(1)),
    )
    .unwrap();
    fs::write(root.join("list.json"), "[1, 2]").unwrap();
    // What is no file of JSON is none of the library's.
    fs::write(root.join("notes.txt"), "not a preset").unwrap();
    fs::write(root.join("Mine.json.part"), "half").unwrap();
    let (listed, unusable) = list(&root).unwrap();
    assert_eq!(listed.len(), 16);
    assert_eq!(listed[15].id, "Mine");
    assert_eq!(
        unusable
            .iter()
            .map(|file| file["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["bound", "broken", "list", "more", "newer", "other"]
    );
    for file in &unusable {
        assert!(!file["message"].as_str().unwrap().is_empty(), "{file}");
        let path = root.join(format!("{}.json", file["id"].as_str().unwrap()));
        assert_eq!(file["file"], &*path.to_string_lossy());
    }
    assert!(unusable[4]["message"]
        .as_str()
        .unwrap()
        .contains("version 2"));
    // Asked for by its id, it is refused with why; and it is not written over by a new one.
    let fault = get(&root, "broken").unwrap_err();
    assert_eq!(
        (fault.code, reason(&fault)),
        (rpc::CANNOT_READ, "render_presets".to_owned())
    );
    assert_eq!(save(&root, mine("broken"), None).unwrap().id, "broken (2)");
    assert_eq!(
        fs::read_to_string(root.join("broken.json")).unwrap(),
        "not json"
    );
}

/// Write at `path` what stands for an `AppleDouble` file of macOS in the tests: 4096 bytes that
/// look random, the same at every run.
fn write_apple_double(path: &Path) {
    use sha2::{Digest as _, Sha256};
    let bytes: Vec<u8> = (0..128_u32)
        .flat_map(|block| Sha256::digest(block.to_le_bytes()))
        .collect();
    fs::write(path, bytes).unwrap();
}

#[test]
fn the_file_that_macos_writes_beside_a_preset_is_not_listed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("render-presets");
    save(&root, mine("Mine"), None).unwrap();
    let alone = list(&root).unwrap();
    assert_eq!(alone.0.len(), 16);
    // A volume of exFAT that a Mac wrote the preset to holds one beside it.
    write_apple_double(&root.join("._Mine.json"));
    assert_eq!(list(&root).unwrap(), alone);
}

#[test]
fn a_preset_named_as_macos_names_the_files_that_it_writes_beside_others_is_listed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("render-presets");
    let saved = save(&root, mine("._Mine"), None).unwrap();
    // Its file is named otherwise, as a file of that name would not be listed.
    assert_eq!(
        (saved.id.as_str(), saved.preset.name.as_str()),
        ("__Mine", "._Mine")
    );
    assert!(root.join("__Mine.json").is_file());
    let (listed, unusable) = list(&root).unwrap();
    assert_eq!(listed.last(), Some(&saved));
    assert_eq!(unusable, [] as [Value; 0]);
}

#[test]
#[allow(clippy::too_many_lines, reason = "one case after another")]
fn a_preset_is_refused_for_what_it_cannot_be() {
    let with = |change: &dyn Fn(&mut Preset)| {
        let mut preset = mine("Mine");
        change(&mut preset);
        checked(preset)
    };
    let why = |change: &dyn Fn(&mut Preset)| reason(&with(change).unwrap_err());
    let set = |preset: &mut Preset, key: &str, value: Value| {
        preset.settings.insert(key.to_owned(), value);
    };
    assert_eq!(why(&|p| p.name = " ".into()), "out_of_range");
    assert_eq!(why(&|p| p.name = "x".repeat(101)), "out_of_range");
    assert_eq!(why(&|p| p.name = "a\nb".into()), "out_of_range");
    assert_eq!(why(&|p| p.note = "x".repeat(1001)), "out_of_range");
    for extension in ["", "m p4", "toolongext", "mp4/.."] {
        assert_eq!(why(&|p| p.extension = extension.into()), "extension");
    }
    // What is of one export.
    for key in OF_AN_EXPORT {
        assert_eq!(why(&|p| set(p, key, json!("t1"))), "settings", "{key}");
    }
    assert_eq!(why(&|p| set(p, "audio", json!({"bus": "B1"}))), "settings");
    // A picture with its codec and quality, or the sound alone.
    assert_eq!(
        why(&|p| {
            p.settings.remove("quality");
        }),
        "settings"
    );
    assert_eq!(why(&|p| p.settings.clear()), "settings");
    assert_eq!(why(&|p| set(p, "video", Value::Null)), "settings");
    // What `render.start` does not read.
    assert_eq!(why(&|p| set(p, "unheard_of", json!(1))), "settings");
    assert_eq!(why(&|p| set(p, "codec", json!("vp9"))), "settings");
    assert_eq!(
        why(&|p| set(p, "audio", json!({"codec": "opus?"}))),
        "settings"
    );
    assert_eq!(why(&|p| set(p, "size", json!({"width": 1920}))), "settings");
    assert_eq!(
        why(&|p| set(p, "size", json!({"width": 1921, "height": 1080}))),
        "size"
    );
    assert_eq!(
        why(&|p| set(p, "size", json!({"width": 0, "height": 1080}))),
        "size"
    );
    // What else an export takes, a preset may hold; but the picture of a watermark, which is
    // a file of one computer, and the tracks of clips, which are of one timeline.
    let held = with(&|p| {
        set(
            p,
            "burn_in",
            json!({
                "watermark": {"text": "Draft", "anchor": "top_right", "opacity": 0.5},
                "data": {"timecode": true, "clip_name": true},
            }),
        );
        set(p, "hdr", json!({"light": "measure"}));
        set(p, "rate", json!({"num": 30000, "den": 1001}));
        set(p, "rate_conversion", json!("blend"));
        set(p, "subtitle_formats", json!(["srt", "embedded"]));
        set(p, "mode", json!("clips"));
        set(p, "clips", json!({"name": "{clip}_{index}", "handles": 12}));
    })
    .unwrap();
    assert_eq!(held.settings["burn_in"]["watermark"]["text"], "Draft");
    assert_eq!(held.settings["clips"]["handles"], 12);
    assert_eq!(
        why(&|p| set(
            p,
            "burn_in",
            json!({"watermark": {"image": "C:/logos/mark.png"}})
        )),
        "settings"
    );
    assert_eq!(
        why(&|p| set(p, "clips", json!({"tracks": ["V1"]}))),
        "settings"
    );
    assert_eq!(
        why(&|p| set(p, "rate_conversion", json!("warp"))),
        "settings"
    );
    assert_eq!(
        why(&|p| set(p, "subtitle_formats", json!(["ass"]))),
        "settings"
    );
    assert_eq!(
        why(&|p| set(p, "hdr", json!({"light": "guess"}))),
        "settings"
    );
    // What follows the frame rate.
    let rate = |average: u64, max: Option<u64>| Some(Bitrate { average, max });
    assert_eq!(
        why(&|p| p.high_rate_bitrate = rate(12_000_000, None)),
        "video_bitrate"
    );
    assert_eq!(
        why(&|p| {
            set(p, "bitrate", json!({"average": 8_000_000}));
            p.high_rate_bitrate = rate(12_000_000, Some(9_000_000));
        }),
        "video_bitrate"
    );
    for seconds in [0.0, 61.0, f64::NAN] {
        assert_eq!(
            why(&|p| p.keyframe_seconds = Some(seconds)),
            "keyframe_interval"
        );
    }
    assert_eq!(
        why(&|p| {
            set(p, "keyframe_interval", json!(50));
            p.keyframe_seconds = Some(2.0);
        }),
        "keyframe_interval"
    );
    // One that can be is kept trimmed, its extension in lower case.
    let kept = with(&|p| {
        p.name = "  Web  ".into();
        p.note = "  for the site ".into();
        p.extension = " MP4 ".into();
        set(p, "bitrate", json!({"average": 8_000_000}));
        p.high_rate_bitrate = rate(12_000_000, None);
        p.keyframe_seconds = Some(2.0);
    })
    .unwrap();
    assert_eq!(
        (
            kept.name.as_str(),
            kept.note.as_str(),
            kept.extension.as_str()
        ),
        ("Web", "for the site", "mp4")
    );
    let alone = with(&|p| {
        p.extension = "wav".into();
        p.settings = object(json!({"video": null, "audio": {"codec": "pcm_f32le"}}));
    });
    assert!(alone.is_ok());
}

#[test]
#[allow(clippy::too_many_lines, reason = "one case after another")]
fn presets_are_exported_to_a_file_and_imported_from_one() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("render-presets");
    let ids = |names: &[&str]| -> Vec<String> { names.iter().map(|n| (*n).to_owned()).collect() };
    save(&root, mine("Mine"), None).unwrap();
    let path = dir.path().join("presets.json");
    let both = ids(&["builtin:youtube_1080p", "Mine"]);
    assert_eq!(export(&root, &both, &path, false).unwrap(), 2);
    let file: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(file["format"], FILE_FORMAT);
    assert_eq!(file["version"], VERSION);
    assert_eq!(file["presets"][0]["name"], "YouTube 1080p");
    assert_eq!(file["presets"][0]["keyframe_seconds"], 0.5);
    assert_eq!(
        file["presets"][1],
        serde_json::to_value(mine("Mine")).unwrap()
    );
    assert_eq!(file["presets"][1].get("id"), None, "a file says no id");
    // A file that is there is replaced only when that is asked.
    let fault = export(&root, &both, &path, false).unwrap_err();
    assert_eq!(
        (fault.code, reason(&fault)),
        (rpc::REFUSED, "exists".to_owned())
    );
    assert_eq!(export(&root, &ids(&["Mine"]), &path, true).unwrap(), 1);
    export(&root, &both, &path, true).unwrap();
    for (bad, why) in [
        (ids(&[]), "presets"),
        (ids(&["Mine", "Mine"]), "presets"),
        (ids(&["Nowhere"]), "missing"),
    ] {
        let fresh = dir.path().join("fresh.json");
        assert_eq!(
            reason(&export(&root, &bad, &fresh, false).unwrap_err()),
            why
        );
        assert!(!fresh.exists());
    }
    let relative = export(&root, &both, Path::new("presets.json"), true).unwrap_err();
    assert_eq!(reason(&relative), "relative");
    let nowhere = dir.path().join("nowhere").join("presets.json");
    assert_eq!(
        reason(&export(&root, &both, &nowhere, true).unwrap_err()),
        "not_a_folder"
    );
    // Imported, each is a new preset of the user's; a name that is taken is numbered.
    let other = dir.path().join("other-library");
    let kept = import(&other, &path).unwrap();
    assert_eq!(
        kept.iter()
            .map(|preset| (preset.id.as_str(), preset.preset.name.as_str()))
            .collect::<Vec<_>>(),
        [("YouTube 1080p (2)", "YouTube 1080p (2)"), ("Mine", "Mine")]
    );
    assert_eq!(
        kept[0].preset.settings,
        studio("builtin:youtube_1080p").settings
    );
    assert!(kept
        .iter()
        .all(|preset| !preset.builtin && preset.group == "user"));
    let again = import(&other, &path).unwrap();
    assert_eq!(
        again
            .iter()
            .map(|preset| preset.preset.name.as_str())
            .collect::<Vec<_>>(),
        ["YouTube 1080p (3)", "Mine (2)"]
    );
    assert_eq!(list(&other).unwrap().0.len(), 15 + 4);
    // A file one of whose presets is not one keeps none of them.
    let mut bad = file.clone();
    bad["presets"][1]["settings"]["path"] = json!("C:/film.mp4");
    let bad_path = dir.path().join("bad.json");
    fs::write(&bad_path, bad.to_string()).unwrap();
    let fault = import(&other, &bad_path).unwrap_err();
    assert_eq!(
        (fault.code, reason(&fault)),
        (rpc::CANNOT_READ, "render_presets".to_owned())
    );
    assert!(fault.message.contains("preset 2"), "{}", fault.message);
    for (text, _why) in [
        ("not json".to_owned(), "no JSON"),
        (
            json!({"format": "clavilux.photo_presets", "version": 1, "presets": []}).to_string(),
            "another format",
        ),
        (
            json!({"format": FILE_FORMAT, "version": 2, "presets": []}).to_string(),
            "another version",
        ),
        (
            json!({"format": FILE_FORMAT, "version": 1, "presets": []}).to_string(),
            "no preset",
        ),
    ] {
        fs::write(&bad_path, text).unwrap();
        assert_eq!(
            reason(&import(&other, &bad_path).unwrap_err()),
            "render_presets"
        );
    }
    assert_eq!(
        reason(&import(&other, &dir.path().join("nothing.json")).unwrap_err()),
        "render_presets"
    );
    assert_eq!(
        list(&other).unwrap().0.len(),
        15 + 4,
        "nothing more was kept"
    );
}

#[test]
#[allow(clippy::too_many_lines, reason = "one case after another")]
fn a_preset_applied_to_a_timeline_gives_the_settings_of_a_job() {
    let mut project = Project::sample();
    let youtube = studio("builtin:youtube_1080p");
    // 25 frames a second, 1920 by 1080: the lower rate, a key frame every half second.
    let applied = apply(&youtube, &project, "t1").unwrap();
    assert_eq!(applied["preset"], "YouTube 1080p");
    assert_eq!(applied["extension"], "mp4");
    assert_eq!(applied["warnings"], json!([]));
    let settings = &applied["settings"];
    assert_eq!(settings["timeline"], "t1");
    assert_eq!(settings["codec"], "h264");
    assert_eq!(
        settings["bitrate"],
        json!({"average": 8_000_000, "max": 12_000_000})
    );
    assert_eq!(settings["keyframe_interval"], 13);
    assert_eq!(settings.get("path"), None, "the file is of the one export");
    // They are what a job of the queue takes, once it has its file.
    let mut job = settings.clone();
    job["path"] = json!("C:/Exports/{timeline}.mp4");
    assert!(serde_json::from_value::<crate::render::Request>(job).is_ok());
    // Above 30 frames a second, the higher rate.
    for (rate, bits, frames) in [
        (Rate { num: 30, den: 1 }, 8_000_000, 15),
        (Rate { num: 60, den: 1 }, 12_000_000, 30),
        (
            Rate {
                num: 60000,
                den: 1001,
            },
            12_000_000,
            30,
        ),
        (
            Rate {
                num: 24000,
                den: 1001,
            },
            8_000_000,
            12,
        ),
    ] {
        project.timelines[0].rate = rate;
        let applied = apply(&youtube, &project, "t1").unwrap();
        assert_eq!(applied["settings"]["bitrate"]["average"], bits, "{rate:?}");
        assert_eq!(applied["settings"]["keyframe_interval"], frames, "{rate:?}");
    }
    // A preset of a frame rate of its own chooses its rate of bits and its key frames by that
    // rate, whatever the timeline's.
    let mut fast = youtube.clone();
    fast.settings
        .insert("rate".to_owned(), json!({"num": 60, "den": 1}));
    let applied = apply(&fast, &project, "t1").unwrap();
    assert_eq!(applied["settings"]["bitrate"]["average"], 12_000_000);
    assert_eq!(applied["settings"]["keyframe_interval"], 30);
    assert_eq!(applied["settings"]["rate"], json!({"num": 60, "den": 1}));
    // A vertical preset on a landscape timeline: the middle of it, and the page is told.
    let vertical = studio("builtin:douyin_vertical");
    let applied = apply(&vertical, &project, "t1").unwrap();
    assert_eq!(applied["settings"]["size"]["scaling"], "fill");
    let warnings: Vec<&str> = applied["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|warning| warning["warning"].as_str().unwrap())
        .collect();
    assert_eq!(warnings, ["crop", "enlarged"]);
    assert_eq!(
        applied["warnings"][0]["timeline"],
        json!({"width": 1920, "height": 1080})
    );
    assert_eq!(
        applied["warnings"][0]["size"],
        json!({"width": 1080, "height": 1920})
    );
    assert_ne!(applied["warnings"][0]["message"].as_str().unwrap(), "");
    // On a vertical timeline of its size it warns of nothing.
    (project.timelines[0].width, project.timelines[0].height) = (1080, 1920);
    assert_eq!(
        apply(&vertical, &project, "t1").unwrap()["warnings"],
        json!([])
    );
    (project.timelines[0].width, project.timelines[0].height) = (1920, 1080);
    // A larger picture of the same shape is enlarged, a smaller one is not told of.
    let warned = |id: &str, project: &Project| {
        apply(&studio(id), project, "t1").unwrap()["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|warning| warning["warning"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(warned("builtin:youtube_4k", &project), ["enlarged"]);
    assert_eq!(
        warned("builtin:youtube_720p", &project),
        Vec::<String>::new()
    );
    // A master is of the size of the timeline, at a constant quality.
    let master = apply(&studio("builtin:prores_master"), &project, "t1").unwrap();
    assert_eq!(
        master["settings"],
        json!({
            "timeline": "t1", "codec": "prores", "quality": "high", "profile": "hq",
            "audio": {"codec": "pcm_s24le"},
        })
    );
    assert_eq!(master["extension"], "mov");
    let sound = apply(&studio("builtin:audio_only"), &project, "t1").unwrap();
    assert_eq!(sound["settings"]["video"], Value::Null);
    assert!(sound["settings"].as_object().unwrap().contains_key("video"));
    assert_eq!(sound["extension"], "wav");
    // What cannot be.
    let fault = apply(&youtube, &project, "t9").unwrap_err();
    assert_eq!(
        (fault.code, reason(&fault)),
        (rpc::INVALID_PARAMS, "missing".to_owned())
    );
    // An output of HDR is not written as H.264.
    project.color = ColorSettings {
        science: Science::YrgbManaged,
        preset: ColorPreset::HdrRec2020,
        output: "Rec.2100 ST2084".into(),
        ..ColorSettings::default()
    };
    let fault = apply(&youtube, &project, "t1").unwrap_err();
    assert_eq!(
        (fault.code, reason(&fault)),
        (rpc::INVALID_PARAMS, "hdr_codec".to_owned())
    );
    assert!(apply(&studio("builtin:bilibili_4k"), &project, "t1").is_ok());
    assert!(apply(&studio("builtin:prores_master"), &project, "t1").is_ok());
    // A codec that this engine does not write.
    let mut unknown = mine("Unknown");
    unknown.settings.insert("codec".to_owned(), json!("vp9"));
    let fault = apply(&unknown, &Project::sample(), "t1").unwrap_err();
    assert_eq!(
        (fault.code, reason(&fault)),
        (rpc::REFUSED, "unsupported".to_owned())
    );
}
