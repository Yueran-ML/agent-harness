//! A plugin as a source of camera raw ([`crate::raw::RawSource`]): what the engine asks of it,
//! and what it believes of the answers.
//!
//! Nothing that a plugin answers is taken as it is. What it says of a file is checked as it is
//! read ([`super::message::Probed::facts`]). A frame is asked for at the size that the plugin
//! said its tier has, so its payload may be of that many bytes and no more; an answer that
//! says another frame, another size or other pixels than were asked, or whose payload is not
//! of that size, is the answer of a plugin that cannot be believed any more, and its process
//! is ended. So is one that answers sound with other samples than were asked.
//!
//! A clip is opened in one process of its plugin. When that process has ended and another was
//! started, the clip is opened again in it by the next frame that is asked of it; a file that
//! is then no longer what it was (another size, other frames) is refused.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::client::lock;
use super::message::{request, Framed, Probed, Sidecar, Sounded};
use super::process::{Plugin, Process, Slot};
use crate::probe::checked;
use crate::raw::{
    picture_of, Cancel, RawAudio, RawClip, RawFacts, RawFrame, RawPixels, RawRequest, RawSettings,
    RawSource,
};
use crate::MediaError;

/// The most bytes of the sidecar's settings that are sent or read as JSON.
const LONGEST_SETTINGS: usize = 256 * 1024;

/// The most samples of a channel that are asked for at once: more is asked for in pieces.
const MOST_SAMPLES: u32 = 1 << 20;

/// A plugin as a source of camera raw.
pub struct PluginSource {
    plugin: Arc<Plugin>,
}

impl PluginSource {
    /// The source that a plugin is.
    #[must_use]
    pub fn new(plugin: Arc<Plugin>) -> PluginSource {
        PluginSource { plugin }
    }

    /// The plugin.
    #[must_use]
    pub fn plugin(&self) -> &Arc<Plugin> {
        &self.plugin
    }
}

/// The path of a file as a plugin is told it: absolute, as text.
fn told(path: &Path) -> Result<String, MediaError> {
    checked(path)?;
    let full = std::path::absolute(path)?;
    Ok(checked(&full)?.to_owned())
}

/// Read the facts of a file from the answer to `probe` or `open`.
fn facts_of(
    plugin: &Plugin,
    process: &Process,
    body: &[u8],
) -> Result<(Probed, RawFacts), MediaError> {
    let read = Probed::read(body).and_then(|probed| {
        let facts = probed.facts(process.hello())?;
        Ok((probed, facts))
    });
    read.map_err(|what| plugin.distrust(process, &what))
}

impl RawSource for PluginSource {
    fn id(&self) -> &str {
        &self.plugin.launch().id
    }

    fn name(&self) -> &str {
        &self.plugin.launch().name
    }

    fn extensions(&self) -> Vec<String> {
        self.plugin.launch().extensions.clone()
    }

    fn probe(&self, path: &Path) -> Result<RawFacts, MediaError> {
        let path = told(path)?;
        let slot = self.plugin.slot();
        let process = self.plugin.process(&slot)?;
        let answer = self.plugin.call(
            &slot,
            &process,
            request::PROBE,
            &json!({ "path": path }),
            &[],
            0,
            process.timeouts().probe,
            0,
            None,
        )?;
        Ok(facts_of(&self.plugin, &process, &answer.body)?.1)
    }

    fn open(&self, path: &Path) -> Result<Box<dyn RawClip>, MediaError> {
        let slot = self.plugin.slot();
        let path = PathBuf::from(told(path)?);
        let (opened, facts) = open_in(&self.plugin, &slot, &path)?;
        Ok(Box::new(PluginClip {
            plugin: Arc::clone(&self.plugin),
            slot,
            path,
            facts,
            opened: Mutex::new(Some(opened)),
        }))
    }

    fn sidecar(&self, path: &Path) -> Result<Option<RawSettings>, MediaError> {
        let path = told(path)?;
        let slot = self.plugin.slot();
        let process = self.plugin.process(&slot)?;
        if !process.hello().answers(request::SIDECAR_READ) {
            return Err(MediaError::Unsupported(format!(
                "{} reads no sidecars",
                self.name()
            )));
        }
        let answer = self.plugin.call(
            &slot,
            &process,
            request::SIDECAR_READ,
            &json!({ "path": path }),
            &[],
            0,
            process.timeouts().probe,
            0,
            None,
        )?;
        let sidecar: Sidecar = serde_json::from_slice(&answer.body)
            .map_err(|error| self.plugin.distrust(&process, &error.to_string()))?;
        Ok(sidecar
            .exists
            .then(|| RawSettings::of_json(&sidecar.settings)))
    }

    fn write_sidecar(&self, path: &Path, settings: &RawSettings) -> Result<(), MediaError> {
        let path = told(path)?;
        let slot = self.plugin.slot();
        let process = self.plugin.process(&slot)?;
        if !process.hello().answers(request::SIDECAR_WRITE) {
            return Err(MediaError::Unsupported(format!(
                "{} writes no sidecars",
                self.name()
            )));
        }
        let settings = settings.to_json();
        if settings.to_string().len() > LONGEST_SETTINGS {
            return Err(MediaError::Unsupported(
                "the settings are more than a sidecar holds".into(),
            ));
        }
        self.plugin.call(
            &slot,
            &process,
            request::SIDECAR_WRITE,
            &json!({ "path": path, "settings": settings }),
            &[],
            0,
            process.timeouts().probe,
            0,
            None,
        )?;
        Ok(())
    }
}

/// A clip as it is open in a process.
struct Opened {
    process: Arc<Process>,
    /// What the process knows it by.
    clip: u64,
}

/// Open a file in the process of a slot.
fn open_in(plugin: &Plugin, slot: &Slot, path: &Path) -> Result<(Opened, RawFacts), MediaError> {
    let process = plugin.process(slot)?;
    let answer = plugin.call(
        slot,
        &process,
        request::OPEN,
        &json!({ "path": path.to_string_lossy() }),
        &[],
        0,
        process.timeouts().probe,
        0,
        None,
    )?;
    let (probed, facts) = facts_of(plugin, &process, &answer.body)?;
    let Some(clip) = probed.clip else {
        return Err(plugin.distrust(&process, "a clip that is opened and not named"));
    };
    Ok((Opened { process, clip }, facts))
}

/// A clip of a plugin, open.
struct PluginClip {
    plugin: Arc<Plugin>,
    /// The slot whose process it is opened in.
    slot: Arc<Slot>,
    path: PathBuf,
    /// What the plugin said of it when it was first opened.
    facts: RawFacts,
    /// It as it is open in the process that runs; none once that process was found ended.
    opened: Mutex<Option<Opened>>,
}

impl PluginClip {
    /// The process that it is open in, and what that process knows it by: opened again where
    /// the process that it was open in has ended.
    fn opened(&self) -> Result<(Arc<Process>, u64), MediaError> {
        let mut opened = lock(&self.opened);
        if let Some(open) = opened.as_ref().filter(|open| open.process.alive()) {
            return Ok((Arc::clone(&open.process), open.clip));
        }
        *opened = None;
        let (again, facts) = open_in(&self.plugin, &self.slot, &self.path)?;
        if facts.sizes != self.facts.sizes || facts.frames != self.facts.frames {
            again
                .process
                .tell(request::CLOSE, &json!({ "clip": again.clip }));
            return Err(MediaError::Read(
                "the file is no longer what it was when it was opened".into(),
            ));
        }
        let found = (Arc::clone(&again.process), again.clip);
        *opened = Some(again);
        Ok(found)
    }
}

/// The samples that a payload of little-endian floats of 32 bits holds.
fn samples_of(payload: &[u8]) -> Vec<f32> {
    payload
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect()
}

impl RawClip for PluginClip {
    fn facts(&self) -> &RawFacts {
        &self.facts
    }

    fn frame(&self, request: &RawRequest<'_>) -> Result<RawFrame, MediaError> {
        if !(0..self.facts.frames).contains(&request.frame) {
            return Err(MediaError::OutOfRange {
                frame: request.frame,
                last: Some(self.facts.frames - 1),
            });
        }
        let Some((width, height)) = self.facts.size(request.tier) else {
            return Err(MediaError::Unsupported(format!(
                "the clip is not developed at {}",
                request.tier.name()
            )));
        };
        if !self.facts.pixels.contains(&request.pixels) {
            return Err(MediaError::Unsupported(format!(
                "the clip is not developed in {}",
                request.pixels.name()
            )));
        }
        if let Some(target) = request.target {
            if self.facts.targets.iter().all(|known| known.id != target) {
                return Err(MediaError::Unsupported(format!(
                    "the clip is not developed to {target}"
                )));
            }
        }
        let (process, clip) = self.opened()?;
        let mut params = json!({
            "clip": clip,
            "frame": request.frame,
            "tier": request.tier.name(),
            "pixel_format": request.pixels.name(),
            "settings": request.settings.to_json(),
        });
        if let Some(target) = request.target {
            params["target"] = Value::String(target.to_owned());
        }
        let size = u64::from(width) * u64::from(height) * RawPixels::BYTES;
        let answer = self.plugin.call(
            &self.slot,
            &process,
            request::FRAME,
            &params,
            &[],
            size,
            process.timeouts().frame,
            request.frame,
            request.cancel,
        )?;
        let framed: Framed = serde_json::from_slice(&answer.body)
            .map_err(|error| self.plugin.distrust(&process, &error.to_string()))?;
        let asked = (request.frame, width, height, request.pixels.name());
        let given = (
            framed.frame,
            framed.width,
            framed.height,
            framed.pixel_format.as_str(),
        );
        if given != asked || answer.payload.len() as u64 != size {
            return Err(self.plugin.distrust(
                &process,
                &format!(
                    "the frame {} of {}x{} in {}, of {} bytes, where the frame {} of {width}x\
                     {height} in {} was asked",
                    framed.frame,
                    framed.width,
                    framed.height,
                    framed.pixel_format,
                    answer.payload.len(),
                    request.frame,
                    request.pixels.name()
                ),
            ));
        }
        Ok(RawFrame {
            picture: picture_of(request.frame, width, height, request.pixels, answer.payload)?,
            tier: request.tier,
            color: framed.color,
        })
    }

    fn audio(
        &self,
        start: i64,
        frames: u32,
        cancel: Option<&Cancel>,
    ) -> Result<RawAudio, MediaError> {
        let Some(sound) = self.facts.sound else {
            return Err(MediaError::Unsupported(
                "the clip has no sound that its plugin reads".into(),
            ));
        };
        let (process, clip) = self.opened()?;
        if !process.hello().answers(request::AUDIO) {
            return Err(MediaError::Unsupported(
                "the plugin of the clip reads no sound".into(),
            ));
        }
        if start < 0 || start > sound.frames {
            return Err(MediaError::OutOfRange {
                frame: start,
                last: Some(sound.frames - 1),
            });
        }
        let channels = u64::from(sound.channels);
        let mut samples = Vec::new();
        let mut at = start;
        let end = start.saturating_add(i64::from(frames)).min(sound.frames);
        // A piece at a time, each of a size that is known before it is read.
        while at < end {
            let piece = u32::try_from(end - at).map_or(MOST_SAMPLES, |left| left.min(MOST_SAMPLES));
            let answer = self.plugin.call(
                &self.slot,
                &process,
                request::AUDIO,
                &json!({ "clip": clip, "start": at, "frames": piece, "format": "f32" }),
                &[],
                u64::from(piece) * channels * 4,
                process.timeouts().audio,
                at,
                cancel,
            )?;
            let sounded: Sounded = serde_json::from_slice(&answer.body)
                .map_err(|error| self.plugin.distrust(&process, &error.to_string()))?;
            let size = u64::from(sounded.frames) * channels * 4;
            let as_asked = sounded.start == at
                && (1..=piece).contains(&sounded.frames)
                && sounded.rate == sound.rate
                && sounded.channels == sound.channels
                && answer.payload.len() as u64 == size;
            if !as_asked {
                return Err(self.plugin.distrust(
                    &process,
                    &format!(
                        "{} samples from {} of {} channels at {} Hz, of {} bytes, where {piece} \
                         samples from {at} were asked",
                        sounded.frames,
                        sounded.start,
                        sounded.channels,
                        sounded.rate,
                        answer.payload.len()
                    ),
                ));
            }
            samples.extend(samples_of(&answer.payload));
            at += i64::from(sounded.frames);
        }
        Ok(RawAudio {
            start,
            rate: sound.rate,
            channels: sound.channels,
            samples,
        })
    }
}

impl Drop for PluginClip {
    fn drop(&mut self) {
        // Closed in the process that still holds it; one that has ended holds nothing.
        let opened = lock(&self.opened).take();
        if let Some(open) = opened.filter(|open| open.process.alive()) {
            open.process
                .tell(request::CLOSE, &json!({ "clip": open.clip }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_are_little_endian_floats_and_a_piece_of_one_is_none() {
        let mut payload = Vec::new();
        for sample in [0.0_f32, 0.5, -1.0] {
            payload.extend_from_slice(&sample.to_le_bytes());
        }
        payload.extend_from_slice(&[1, 2]);
        let bits: Vec<u32> = samples_of(&payload).into_iter().map(f32::to_bits).collect();
        assert_eq!(bits, [0.0_f32, 0.5, -1.0].map(f32::to_bits));
    }

    #[test]
    fn the_path_that_a_plugin_is_told_is_absolute_and_text() {
        let path = told(Path::new("clips/A001.braw")).unwrap();
        assert!(Path::new(&path).is_absolute(), "{path}");
        assert!(path.ends_with("A001.braw"), "{path}");
        assert_eq!(
            told(Path::new("a\0b.braw")).unwrap_err().reason(),
            "not_utf8"
        );
    }
}
