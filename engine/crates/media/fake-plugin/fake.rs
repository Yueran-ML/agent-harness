//! A fake plugin: a program that speaks the protocol of plugins (`PROTOCOL.md`, The protocol of
//! plugins) and serves clips that it makes up, for the tests of the host of plugins. It holds
//! no library of any maker, and reads no camera raw.
//!
//! # Its clips
//!
//! A file of `.fraw` is a clip. It holds an object of JSON that says the clip, every member of
//! which may be left out: `width` (64), `height` (36), `frames` (48), `num` and `den` of its rate
//! (24/1), `channels` of its sound (2; 0 for none), `timecode` (86400) and `reel` (`A001`). A
//! file that holds no object of JSON is no clip (`not_media`). A file beside it named as it is
//! with `.sidecar` added is its sidecar: an object of settings.
//!
//! The pixel at `(x, y)` of the frame `n` of a tier of `w` by `h` pixels is, in words of 16
//! bits: red `x * 65535 / (w - 1)`, green `y * 65535 / (h - 1)`, blue `n * 257` (from 0 again
//! after 255 frames), alpha 65535; but the first pixel of the frame, which is `n`, the divisor
//! of the tier, 0 and 65535. The settings change the picture so that it can be seen:
//! `exposure` (a number of stops, −5 to 5) multiplies red, green and blue by two to its power;
//! `tint` (`none` or `red`) leaves red alone of the three; `flip` mirrors the picture left to
//! right. In half floats the same values are fractions of 65535, and are not cut at 1. The
//! first pixel is not changed by any setting.
//!
//! Its sound is a sine in each channel, of 440 Hz times the number of the channel from 1, at
//! half scale, at 48 kHz, for as long as the picture lasts.
//!
//! # Misbehaving
//!
//! It misbehaves where the arguments of its command line say, which a test writes into its
//! manifest:
//!
//! - `--crash-at N`: it ends at once, with the code 3, when the frame `N` is asked for;
//! - `--crash-at-sample N`: it ends at once, with the code 3, when samples of sound that hold
//!   the sample `N` are asked for; with `N` below 0, when any samples of sound are;
//! - `--hang-at N`: it never answers the frame `N`, and answers nothing after it;
//! - `--garbage-at N`: it writes a line of text where the answer to the frame `N` is to be;
//! - `--lie-at N`: it answers the frame `N` with a picture of half the width that was asked;
//! - `--bloat-at N`: it answers the frame `N` with 16 bytes more than the picture has;
//! - `--slow-ms MS`: it takes that long over every frame (and gives it up when it is cancelled);
//! - `--hello wrong-id | major-2 | garbage | silent | refuse`: how it greets wrongly;
//! - `--serial`: it says that it answers one request at a time and may run as three processes,
//!   and does answer them so;
//! - `--no-audio`: it reads no sound, as a plugin written before sound was read: it does not
//!   name `audio` among its requests, and answers one `unsupported`, as every request that it
//!   does not know; it still says the sound of a clip as it probes it;
//! - `--once FILE`: it misbehaves at a frame only while `FILE` is not there, and makes `FILE`
//!   as it does: the process that is started after it behaves;
//! - `--linger`: it does not end when it is told to, nor when its stdin closes;
//! - `--say TEXT`: it writes `TEXT` on stderr as it starts;
//! - `--heartbeat FILE`: it adds a byte to `FILE` every 20 ms for as long as it runs, by which
//!   a test sees that it has ended;
//! - `--helper FILE`: it starts a process of its own as it starts, the fake plugin again with
//!   nothing on its stdin, which beats into `FILE` as `--heartbeat` says and lingers: what a
//!   plugin starts in turn, by which a test sees that it ends with the plugin.
//!
//! This file is a module of the tests too, which make the pictures that they expect with it.

#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use columbina_media::plugin::wire::{self, Kind};
use serde_json::{json, Value};

/// The most bytes of the body and of the payload of a request that it reads.
const MOST: u32 = 1024 * 1024;

/// How it greets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Greeting {
    Right,
    WrongId,
    Major2,
    Garbage,
    Silent,
    Refuse,
}

/// What its command line says.
#[derive(Clone, Debug)]
struct Options {
    crash_at: Option<i64>,
    crash_at_sample: Option<i64>,
    hang_at: Option<i64>,
    garbage_at: Option<i64>,
    lie_at: Option<i64>,
    bloat_at: Option<i64>,
    slow: Duration,
    greeting: Greeting,
    serial: bool,
    no_audio: bool,
    once: Option<PathBuf>,
    linger: bool,
    say: Option<String>,
    heartbeat: Option<PathBuf>,
    helper: Option<PathBuf>,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
        let mut options = Options {
            crash_at: None,
            crash_at_sample: None,
            hang_at: None,
            garbage_at: None,
            lie_at: None,
            bloat_at: None,
            slow: Duration::ZERO,
            greeting: Greeting::Right,
            serial: false,
            no_audio: false,
            once: None,
            linger: false,
            say: None,
            heartbeat: None,
            helper: None,
        };
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
            let number = |text: String| {
                text.parse::<i64>()
                    .map_err(|_| format!("{text} is no number"))
            };
            match arg.as_str() {
                "--crash-at" => options.crash_at = Some(number(value()?)?),
                "--crash-at-sample" => options.crash_at_sample = Some(number(value()?)?),
                "--hang-at" => options.hang_at = Some(number(value()?)?),
                "--garbage-at" => options.garbage_at = Some(number(value()?)?),
                "--lie-at" => options.lie_at = Some(number(value()?)?),
                "--bloat-at" => options.bloat_at = Some(number(value()?)?),
                "--slow-ms" => {
                    let millis =
                        u64::try_from(number(value()?)?).map_err(|error| error.to_string())?;
                    options.slow = Duration::from_millis(millis);
                }
                "--hello" => {
                    options.greeting = match value()?.as_str() {
                        "wrong-id" => Greeting::WrongId,
                        "major-2" => Greeting::Major2,
                        "garbage" => Greeting::Garbage,
                        "silent" => Greeting::Silent,
                        "refuse" => Greeting::Refuse,
                        other => return Err(format!("{other} is no way to greet")),
                    };
                }
                "--serial" => options.serial = true,
                "--no-audio" => options.no_audio = true,
                "--once" => options.once = Some(PathBuf::from(value()?)),
                "--linger" => options.linger = true,
                "--say" => options.say = Some(value()?),
                "--heartbeat" => options.heartbeat = Some(PathBuf::from(value()?)),
                "--helper" => options.helper = Some(PathBuf::from(value()?)),
                other => return Err(format!("{other} is no argument of the fake plugin")),
            }
        }
        Ok(options)
    }
}

/// A clip, as its file says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    pub width: u32,
    pub height: u32,
    pub frames: i64,
    pub num: u32,
    pub den: u32,
    pub channels: u16,
    pub timecode: i64,
    pub reel: String,
}

impl Default for Clip {
    fn default() -> Self {
        Self {
            width: 64,
            height: 36,
            frames: 48,
            num: 24,
            den: 1,
            channels: 2,
            timecode: 86400,
            reel: "A001".to_owned(),
        }
    }
}

/// The rate of the sound of every clip.
pub const SOUND_RATE: u32 = 48000;

impl Clip {
    /// The clip that the text of a file says; none of what is no object of JSON.
    pub fn read(text: &str) -> Option<Clip> {
        let value: Value = serde_json::from_str(text).ok()?;
        let said = value.as_object()?;
        let clip = Clip::default();
        let number = |name: &str, or: u64| said.get(name).and_then(Value::as_u64).unwrap_or(or);
        Some(Clip {
            width: u32::try_from(number("width", u64::from(clip.width))).ok()?,
            height: u32::try_from(number("height", u64::from(clip.height))).ok()?,
            frames: i64::try_from(number("frames", 48)).ok()?,
            num: u32::try_from(number("num", u64::from(clip.num))).ok()?,
            den: u32::try_from(number("den", u64::from(clip.den))).ok()?,
            channels: u16::try_from(number("channels", u64::from(clip.channels))).ok()?,
            timecode: i64::try_from(number("timecode", 86400)).ok()?,
            reel: said
                .get("reel")
                .and_then(Value::as_str)
                .map_or(clip.reel, str::to_owned),
        })
    }

    /// The width and the height of a frame of a tier that divides the size by `divisor`.
    pub fn size(&self, divisor: u32) -> (u32, u32) {
        (
            self.width.div_ceil(divisor).max(1),
            self.height.div_ceil(divisor).max(1),
        )
    }

    /// How many samples of each channel its sound has.
    pub fn samples(&self) -> i64 {
        self.frames * i64::from(SOUND_RATE) * i64::from(self.den) / i64::from(self.num.max(1))
    }
}

/// The settings of a frame that change its picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// Stops.
    pub exposure: f64,
    /// Whether green and blue are taken away.
    pub red: bool,
    /// Whether the picture is mirrored left to right.
    pub flip: bool,
}

impl Look {
    /// The look that settings say.
    pub fn of(settings: &Value) -> Look {
        Look {
            exposure: settings["exposure"].as_f64().unwrap_or(0.0),
            red: settings["tint"] == "red",
            flip: settings["flip"] == true,
        }
    }
}

/// The divisor of a tier, by its name.
pub fn divisor(tier: &str) -> Option<u32> {
    match tier {
        "full" => Some(1),
        "half" => Some(2),
        "quarter" => Some(4),
        "eighth" => Some(8),
        _ => None,
    }
}

/// The half float that a float is nearest below: 0 of one too small for a normal half, and
/// infinity of one too large.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "the bits of a float, taken apart"
)]
pub fn half(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    let mantissa = bits & 0x007f_ffff;
    if exponent <= 0 {
        return sign;
    }
    if exponent >= 31 {
        return sign | 0x7c00;
    }
    sign | ((exponent as u16) << 10) | (mantissa >> 13) as u16
}

/// A value of 0 to 65535 at an exposure, as a word of 16 bits, or as a half float where
/// `floats`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a value cut to the range of a word"
)]
fn word(value: u32, gain: f64, floats: bool) -> u16 {
    let exposed = f64::from(value) * gain;
    if floats {
        half((exposed / 65535.0) as f32)
    } else {
        exposed.round().clamp(0.0, 65535.0) as u16
    }
}

/// The pixels of the frame `frame` of a clip, at a tier that divides its size by `divisor`,
/// with a look: words of 16 bits, or half floats where `floats` (see the module).
pub fn pixels(clip: &Clip, frame: i64, divisor: u32, look: Look, floats: bool) -> Vec<u8> {
    let (width, height) = clip.size(divisor);
    let gain = 2.0_f64.powf(look.exposure);
    let along = |at: u32, of: u32| {
        if of > 1 {
            at * 65535 / (of - 1)
        } else {
            0
        }
    };
    let blue = u32::try_from(frame.rem_euclid(256)).unwrap_or(0) * 257;
    let opaque = if floats { half(1.0) } else { 65535 };
    let mut bytes = Vec::with_capacity(width as usize * height as usize * 8);
    for y in 0..height {
        for x in 0..width {
            let from = if look.flip { width - 1 - x } else { x };
            let mut rgb = [along(from, width), along(y, height), blue];
            if look.red {
                rgb[1] = 0;
                rgb[2] = 0;
            }
            let mut pixel = [
                word(rgb[0], gain, floats),
                word(rgb[1], gain, floats),
                word(rgb[2], gain, floats),
                opaque,
            ];
            if (x, y) == (0, 0) {
                let number = u16::try_from(frame.rem_euclid(65536)).unwrap_or(0);
                let tier = u16::try_from(divisor).unwrap_or(0);
                pixel = [number, tier, 0, 65535];
            }
            for value in pixel {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    bytes
}

/// The sample `at` of the channel `channel` of the sound of every clip.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "a sine, as a float"
)]
pub fn sample(at: i64, channel: u16) -> f32 {
    let turns = 440.0 * f64::from(channel + 1) * at as f64 / f64::from(SOUND_RATE);
    ((turns * std::f64::consts::TAU).sin() * 0.5) as f32
}

/// What it says of itself: its greeting, as it is when it greets rightly. `gpu` is whether it
/// was told that it may use the graphics card.
pub fn greeting(serial: bool, gpu: bool) -> Value {
    let active = if gpu {
        Value::from("fake-gpu")
    } else {
        Value::Null
    };
    let concurrency = if serial {
        json!({"requests": 1, "processes": 3})
    } else {
        json!({"requests": 4, "processes": 1})
    };
    json!({
        "protocol": {"major": 1, "minor": 0},
        "plugin": {
            "id": "fake-raw", "name": "Fake RAW", "version": "0.1.0",
            "vendor": "Columbina", "sdk": "none"
        },
        "formats": [{"id": "fraw", "name": "Fake RAW", "extensions": ["fraw"], "codec": "fraw"}],
        "requests": [
            "hello", "probe", "open", "close", "frame", "audio", "sidecar.read", "sidecar.write",
            "cancel", "bye"
        ],
        "tiers": ["full", "half", "quarter", "eighth"],
        "pixel_formats": ["rgba16", "rgbaf16"],
        "gpu": {"decodes": true, "active": active, "pipelines": ["fake-gpu"]},
        "concurrency": concurrency,
        "settings": [
            {"id": "exposure", "label": "Exposure", "type": "number", "min": -5, "max": 5,
             "step": 0.01, "default": 0, "unit": "stops", "group": "Exposure"},
            {"id": "tint", "label": "Tint", "type": "choice", "default": "none",
             "options": [{"value": "none", "label": "None"}, {"value": "red", "label": "Red"}]},
            {"id": "flip", "label": "Flip", "type": "toggle", "default": false},
            {"id": "lift", "label": "Lift", "type": "number", "min": 0, "max": 1, "default": 0,
             "when": {"tint": ["red"]}}
        ],
        "targets": [
            {"id": "linear_rec2020", "color": {"gamut": "rec2020", "gamma": "linear"},
             "pixel_format": "rgbaf16", "overrides": ["tint"]}
        ]
    })
}

/// What it says of a clip: the answer to `probe`, and to `open` with the clip.
pub fn probed(clip: &Clip, sidecar: Option<&Value>, opened: Option<u64>) -> Value {
    let sizes: Vec<Value> = [("full", 1), ("half", 2), ("quarter", 4), ("eighth", 8)]
        .into_iter()
        .map(|(tier, divisor)| {
            let (width, height) = clip.size(divisor);
            json!({"tier": tier, "width": width, "height": height})
        })
        .collect();
    let mut said = json!({
        "format": "fraw",
        "video": {
            "width": clip.width, "height": clip.height,
            "rate": {"num": clip.num, "den": clip.den},
            "frames": clip.frames, "bits": 12
        },
        "sizes": sizes,
        "timecode": {"frame": clip.timecode, "drop_frame": false},
        "reel": clip.reel,
        "metadata": {"camera_type": "Fake Cinema Camera", "iso": 800},
        "camera": {"exposure": 0, "tint": "none", "flip": false},
    });
    if clip.channels > 0 {
        said["audio"] = json!({
            "rate": SOUND_RATE, "channels": clip.channels, "frames": clip.samples(),
            "codec": "pcm_s24le"
        });
    }
    if let Some(sidecar) = sidecar {
        said["sidecar"] = sidecar.clone();
    }
    if let Some(opened) = opened {
        said["clip"] = json!(opened);
    }
    said
}

/// The path of the sidecar of a file.
pub fn sidecar_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".sidecar");
    PathBuf::from(name)
}

/// An error of the plugin: its code, and what it says.
struct Refused(&'static str, String);

fn refused(code: &'static str, message: impl Into<String>) -> Refused {
    Refused(code, message.into())
}

/// What the plugin holds as it runs.
struct Plugin {
    options: Options,
    out: Mutex<std::io::Stdout>,
    clips: Mutex<HashMap<u64, Clip>>,
    next_clip: Mutex<u64>,
    cancelled: Mutex<HashSet<u64>>,
    gpu: Mutex<bool>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sleep for good.
fn hang() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

impl Plugin {
    fn write(&self, kind: Kind, id: u64, body: &Value, payload: &[u8]) {
        let mut out = lock(&self.out);
        // Whoever read it is gone: there is no one to answer.
        if wire::write(&mut *out, kind, id, body.to_string().as_bytes(), payload).is_err() {
            std::process::exit(0);
        }
    }

    fn reply(&self, id: u64, result: Result<(Value, Vec<u8>), Refused>) {
        match result {
            Ok((body, payload)) => self.write(Kind::Reply, id, &body, &payload),
            Err(Refused(code, message)) => {
                self.write(
                    Kind::Error,
                    id,
                    &json!({"code": code, "message": message}),
                    &[],
                );
            }
        }
    }

    /// The clip of a file, and its sidecar.
    fn clip_of(params: &Value) -> Result<(Clip, Option<Value>), Refused> {
        let path = params["path"]
            .as_str()
            .map(Path::new)
            .ok_or_else(|| refused("invalid", "a path is needed"))?;
        let text = std::fs::read_to_string(path).map_err(|error| {
            let code = if error.kind() == std::io::ErrorKind::NotFound {
                "not_found"
            } else {
                "unreadable"
            };
            refused(code, format!("{}: {error}", path.display()))
        })?;
        let clip = Clip::read(&text)
            .ok_or_else(|| refused("not_media", format!("{} is no clip", path.display())))?;
        let sidecar = std::fs::read_to_string(sidecar_path(path))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .filter(Value::is_object);
        Ok((clip, sidecar))
    }

    /// Whether it misbehaves at `frame`, where `at` says a frame: not once the file of
    /// `--once` is there, which is made as it does.
    fn misbehaves(&self, at: Option<i64>, frame: i64) -> bool {
        if at != Some(frame) {
            return false;
        }
        match &self.options.once {
            Some(marker) if marker.exists() => false,
            Some(marker) => {
                let _ = std::fs::write(marker, b"once");
                true
            }
            None => true,
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "a frame, and every way that it goes wrong"
    )]
    fn frame(&self, id: u64, params: &Value) -> Result<(Value, Vec<u8>), Refused> {
        let handle = params["clip"].as_u64().unwrap_or(0);
        let clip = lock(&self.clips)
            .get(&handle)
            .cloned()
            .ok_or_else(|| refused("no_clip", format!("there is no clip {handle}")))?;
        let frame = params["frame"]
            .as_i64()
            .ok_or_else(|| refused("invalid", "a frame is needed"))?;
        if !(0..clip.frames).contains(&frame) {
            return Err(refused(
                "out_of_range",
                format!("there is no frame {frame}"),
            ));
        }
        let tier = params["tier"].as_str().unwrap_or("full");
        let divisor =
            divisor(tier).ok_or_else(|| refused("unsupported", format!("no tier {tier}")))?;
        let format = params["pixel_format"].as_str().unwrap_or("rgba16");
        let floats = match format {
            "rgba16" => false,
            "rgbaf16" => true,
            other => return Err(refused("unsupported", format!("no pixels of {other}"))),
        };
        if self.misbehaves(self.options.crash_at, frame) {
            eprintln!("the fake plugin crashes at the frame {frame}");
            std::process::exit(3);
        }
        if self.misbehaves(self.options.hang_at, frame) {
            // With the lock of what it writes held, so that nothing after it is answered.
            let _out = lock(&self.out);
            hang();
        }
        if self.misbehaves(self.options.garbage_at, frame) {
            let mut out = lock(&self.out);
            let _ = out.write_all(b"FakeRaw: decoding on device 0, this is no message at all\n");
            let _ = out.flush();
            return Err(refused("internal", "it wrote what is no message"));
        }
        // Slowly, a piece at a time, so that it is given up when it is cancelled; and by the
        // clock, since a machine that is busy makes each piece longer.
        let until = Instant::now() + self.options.slow;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            if lock(&self.cancelled).remove(&id) {
                return Err(refused("cancelled", "it was cancelled"));
            }
            std::thread::sleep(left.min(Duration::from_millis(5)));
        }
        let target = params["target"].as_str();
        if target.is_some_and(|target| target != "linear_rec2020") {
            return Err(refused("unsupported", "no such target"));
        }
        let mut look = Look::of(&params["settings"]);
        let color = if target.is_some() {
            look.red = false;
            json!({"gamut": "rec2020", "gamma": "linear"})
        } else {
            json!({"gamut": "rec709", "gamma": "rec709"})
        };
        let (mut width, height) = clip.size(divisor);
        let mut payload = pixels(&clip, frame, divisor, look, floats);
        if self.misbehaves(self.options.lie_at, frame) {
            // Half the width, with the bytes of a picture of that width.
            width = (width / 2).max(1);
            payload.truncate(width as usize * height as usize * 8);
        }
        if self.misbehaves(self.options.bloat_at, frame) {
            payload.extend_from_slice(&[0; 16]);
        }
        let gpu = *lock(&self.gpu);
        let body = json!({
            "frame": frame, "width": width, "height": height, "pixel_format": format,
            "color": color, "gpu": gpu,
        });
        Ok((body, payload))
    }

    fn audio(&self, params: &Value) -> Result<(Value, Vec<u8>), Refused> {
        let handle = params["clip"].as_u64().unwrap_or(0);
        let clip = lock(&self.clips)
            .get(&handle)
            .cloned()
            .ok_or_else(|| refused("no_clip", format!("there is no clip {handle}")))?;
        let start = params["start"].as_i64().unwrap_or(-1);
        let asked = params["frames"].as_i64().unwrap_or(0);
        if clip.channels == 0 {
            return Err(refused("unsupported", "the clip has no sound"));
        }
        if start < 0 || start >= clip.samples() || asked < 1 {
            return Err(refused(
                "out_of_range",
                format!("there is no sample {start}"),
            ));
        }
        let frames = asked.min(clip.samples() - start);
        if let Some(at) = self.options.crash_at_sample {
            let held = at < 0 || (start..start + frames).contains(&at);
            if held && self.misbehaves(Some(at), at) {
                eprintln!("the fake plugin crashes at the sample {at}");
                std::process::exit(3);
            }
        }
        let mut payload = Vec::new();
        for at in start..start + frames {
            for channel in 0..clip.channels {
                payload.extend_from_slice(&sample(at, channel).to_le_bytes());
            }
        }
        let body = json!({
            "start": start, "frames": frames, "rate": SOUND_RATE, "channels": clip.channels,
            "format": "f32",
        });
        Ok((body, payload))
    }

    fn sidecar_write(params: &Value) -> Result<(Value, Vec<u8>), Refused> {
        let path = params["path"]
            .as_str()
            .map(Path::new)
            .ok_or_else(|| refused("invalid", "a path is needed"))?;
        if !params["settings"].is_object() {
            return Err(refused("invalid", "settings are needed"));
        }
        let sidecar = sidecar_path(path);
        std::fs::write(&sidecar, params["settings"].to_string())
            .map_err(|error| refused("write", format!("{}: {error}", sidecar.display())))?;
        Ok((json!({"path": sidecar.to_string_lossy()}), Vec::new()))
    }

    /// Greet, or greet wrongly.
    fn hello(&self, id: u64, params: &Value) {
        let gpu = params["gpu"].as_bool().unwrap_or(true);
        *lock(&self.gpu) = gpu;
        let mut said = greeting(self.options.serial, gpu);
        if self.options.no_audio {
            if let Some(requests) = said["requests"].as_array_mut() {
                requests.retain(|request| request != "audio");
            }
        }
        match self.options.greeting {
            Greeting::Right => {}
            Greeting::WrongId => said["plugin"]["id"] = json!("another-raw"),
            Greeting::Major2 => said["protocol"] = json!({"major": 2, "minor": 0}),
            Greeting::Garbage => {
                let mut out = lock(&self.out);
                let _ = out.write_all(b"FakeRaw 0.1 starting up: this is no message at all\n");
                let _ = out.flush();
                return;
            }
            Greeting::Silent => return,
            Greeting::Refuse => {
                let refusal = refused("unsupported", "the fake plugin greets no engine");
                self.reply(id, Err(refusal));
                return;
            }
        }
        self.reply(id, Ok((said, Vec::new())));
    }

    /// Answer a request. Whether the plugin goes on.
    #[allow(clippy::too_many_lines, reason = "one arm for each request")]
    fn answer(self: &Arc<Plugin>, id: u64, body: &[u8]) -> bool {
        let request: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        let method = request["method"].as_str().unwrap_or("").to_owned();
        let params = request["params"].clone();
        match method.as_str() {
            "hello" => self.hello(id, &params),
            "probe" => {
                let result = Self::clip_of(&params)
                    .map(|(clip, sidecar)| (probed(&clip, sidecar.as_ref(), None), Vec::new()));
                self.reply(id, result);
            }
            "open" => {
                let result = Self::clip_of(&params).map(|(clip, sidecar)| {
                    let handle = {
                        let mut next = lock(&self.next_clip);
                        *next += 1;
                        *next
                    };
                    let said = probed(&clip, sidecar.as_ref(), Some(handle));
                    lock(&self.clips).insert(handle, clip);
                    (said, Vec::new())
                });
                self.reply(id, result);
            }
            "close" => {
                let handle = params["clip"].as_u64().unwrap_or(0);
                let result = match lock(&self.clips).remove(&handle) {
                    Some(_) => Ok((json!({}), Vec::new())),
                    None => Err(refused("no_clip", format!("there is no clip {handle}"))),
                };
                self.reply(id, result);
            }
            "frame" if self.options.serial => self.reply(id, self.frame(id, &params)),
            "frame" => {
                // On a thread of its own: several frames are developed at once.
                let plugin = Arc::clone(self);
                std::thread::spawn(move || plugin.reply(id, plugin.frame(id, &params)));
            }
            "audio" if !self.options.no_audio => self.reply(id, self.audio(&params)),
            "sidecar.read" => {
                let result = Self::clip_of(&params).map(|(_, sidecar)| {
                    let said = match sidecar {
                        Some(settings) => json!({"exists": true, "settings": settings}),
                        None => json!({"exists": false}),
                    };
                    (said, Vec::new())
                });
                self.reply(id, result);
            }
            "sidecar.write" => self.reply(id, Self::sidecar_write(&params)),
            "cancel" => {
                if let Some(cancelled) = params["id"].as_u64() {
                    lock(&self.cancelled).insert(cancelled);
                }
                self.reply(id, Ok((json!({}), Vec::new())));
            }
            "bye" => {
                self.reply(id, Ok((json!({}), Vec::new())));
                return false;
            }
            other => {
                let refusal = refused("unsupported", format!("there is no request {other:?}"));
                self.reply(id, Err(refusal));
            }
        }
        true
    }
}

/// Add a byte to a file every 20 ms, for as long as the process runs.
fn beat(file: PathBuf) {
    std::thread::spawn(move || loop {
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file)
        {
            let _ = file.write_all(b".");
        }
        std::thread::sleep(Duration::from_millis(20));
    });
}

/// Start the helper: this program again, that beats into `file` and lingers, with nothing on its
/// stdin, and none of the pipes of the plugin.
fn help(file: &Path) {
    let started = std::env::current_exe().and_then(|program| {
        std::process::Command::new(program)
            .args(["--linger", "--heartbeat"])
            .arg(file)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
    });
    match started {
        // Waited for, so that it is no zombie of the plugin once it ends.
        Ok(mut helper) => {
            std::thread::spawn(move || helper.wait());
        }
        Err(error) => {
            eprintln!("its helper cannot be started: {error}");
            std::process::exit(2);
        }
    }
}

/// Run the plugin: answer the requests of its stdin until it is told to end, or its stdin
/// closes.
pub fn run() {
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    if let Some(text) = &options.say {
        eprintln!("{text}");
    }
    if let Some(file) = options.heartbeat.clone() {
        beat(file);
    }
    if let Some(file) = &options.helper {
        help(file);
    }
    let linger = options.linger;
    let plugin = Arc::new(Plugin {
        options,
        out: Mutex::new(std::io::stdout()),
        clips: Mutex::new(HashMap::new()),
        next_clip: Mutex::new(0),
        cancelled: Mutex::new(HashSet::new()),
        gpu: Mutex::new(true),
    });
    let mut input = std::io::stdin().lock();
    // Until it is told to end, or there is nothing more to read: the engine is gone, or lets
    // it go. A request that cannot be read is the end too.
    while let Ok(message) = wire::read(&mut input, MOST, u64::from(MOST)) {
        // An answer to a request that it never made, an event, or what a later version sends,
        // is let go.
        let request = message.header.kind == Some(Kind::Request);
        if request && !plugin.answer(message.header.id, &message.body) {
            break;
        }
    }
    if linger {
        hang();
    }
    std::process::exit(0);
}
