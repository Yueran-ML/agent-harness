//! Sound written alone, into WAV and MPEG-4 audio, and as PCM beside a picture in `QuickTime`
//! (plan of phase 3, T6), and read back: PCM of floats to the bit, of 24 bits to its step, the
//! speakers of the channels as the mask says, and AAC at its pitch and its rate of bits; FLAC,
//! MP3 and Opus, each alone in its own file and beside a picture in MP4; and several tracks of
//! sound in one film, each with its name.

use std::path::Path;

use columbina_media::{
    probe, sounds, AudioCodec, AudioDecoder, AudioSettings, Codec, ColorTags, EncoderPath, Picture,
    Quality, Rate, Samples, SoundTrack, SoundWriter, Tracks, VideoOptions, VideoSettings, Writer,
};

/// Every sample of the first stream of sound of `path`, in its own channels and order.
fn read_back(path: &Path) -> Vec<f32> {
    let facts = probe(path).unwrap();
    let stream = facts.audio.as_ref().unwrap().streams.as_ref().unwrap()[0].index;
    let mut decoder = AudioDecoder::open_unmixed(path, stream as usize, None).unwrap();
    let mut data = Vec::new();
    while let Some(Samples { data: run, .. }) = decoder.next().unwrap() {
        data.extend(run);
    }
    data
}

/// `frames` instants of `channels` channels, each channel its own tone, louder than 1 in places
/// where `hot`.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn tones(frames: usize, channels: usize, hot: bool) -> Vec<f32> {
    (0..frames)
        .flat_map(|n| {
            (0..channels).map(move |channel| {
                let phase =
                    2.0 * std::f64::consts::PI * (200.0 + 100.0 * channel as f64) * n as f64
                        / 48000.0;
                let size = if hot { 1.5 } else { 0.7 };
                (size * phase.sin()) as f32 + 1e-7 * channel as f32
            })
        })
        .collect()
}

/// `count` samples of white noise of −0.5 to 0.5, the same each time.
#[allow(clippy::cast_precision_loss)]
fn noise(count: usize) -> Vec<f32> {
    let mut state = 0x2545_f491_u32;
    (0..count)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as f32 / u32::MAX as f32 - 0.5
        })
        .collect()
}

#[test]
fn floats_written_into_a_wav_are_read_back_to_the_bit_hot_ones_too() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("mix.wav.part");
    // 5.1 as SMPTE keeps it and WAV says it: FL FR FC LFE BL BR.
    let settings = AudioSettings {
        rate: 96000,
        channels: 6,
        mask: 0x3F,
        codec: AudioCodec::PcmF32,
    };
    let mut writer = SoundWriter::create(&file, settings).unwrap();
    assert_eq!(writer.encoder(), "pcm_f32le");
    let given = tones(10_007, 6, true);
    for run in given.chunks(6 * 777) {
        writer.audio(run).unwrap();
    }
    writer.finish().unwrap();
    let facts = probe(&file).unwrap();
    let audio = facts.audio.as_ref().unwrap();
    assert_eq!((audio.rate, audio.channels), (96000, 6));
    assert_eq!(audio.codec, "pcm_f32le");
    assert_eq!(audio.layout.as_deref(), Some("5.1"), "{audio:?}");
    let read = read_back(&file);
    assert_eq!(read.len(), given.len());
    assert!(
        read.iter()
            .zip(&given)
            .all(|(a, b)| a.to_bits() == b.to_bits()),
        "floats are written as they are, over 1 too"
    );
    // The surrounds at the sides, as the mask says, and not libav's default for six.
    let side = directory.path().join("side.wav");
    let mut writer = SoundWriter::create(
        &side,
        AudioSettings {
            mask: 0x60F,
            ..settings
        },
    )
    .unwrap();
    writer.audio(&given).unwrap();
    writer.finish().unwrap();
    let audio = probe(&side).unwrap().audio.unwrap();
    assert_eq!(audio.layout.as_deref(), Some("5.1(side)"), "{audio:?}");
}

#[test]
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn samples_of_24_bits_are_rounded_to_their_step_and_clipped() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("mix.wav");
    let settings = AudioSettings {
        channels: 1,
        codec: AudioCodec::PcmS24,
        ..AudioSettings::default()
    };
    let mut writer = SoundWriter::create(&file, settings).unwrap();
    let step = 1.0 / 8_388_608.0_f64;
    let given: Vec<f32> = vec![
        0.0,
        0.5,
        -0.5,
        1.0,
        -1.0,
        1.5,
        -1.5,
        // Below half a step, and above it.
        (0.4 * step) as f32,
        (0.6 * step) as f32,
        f32::NAN,
    ];
    writer.audio(&given).unwrap();
    writer.finish().unwrap();
    let audio = probe(&file).unwrap().audio.unwrap();
    assert_eq!((audio.codec.as_str(), audio.channels), ("pcm_s24le", 1));
    let read: Vec<f64> = read_back(&file).into_iter().map(f64::from).collect();
    let largest = 1.0 - step;
    let wanted = [0.0, 0.5, -0.5, largest, -1.0, largest, -1.0, 0.0, step, 0.0];
    assert_eq!(read.len(), wanted.len());
    for (got, want) in read.iter().zip(wanted) {
        assert!((got - want).abs() < step / 4.0, "{got} is not {want}");
    }
}

#[test]
fn aac_alone_is_written_into_m4a_at_its_rate_of_bits() {
    let directory = tempfile::tempdir().unwrap();
    let mut sizes = vec![];
    for bitrate in [128_000, 320_000] {
        let file = directory.path().join(format!("mix-{bitrate}.m4a"));
        let settings = AudioSettings {
            codec: AudioCodec::Aac { bitrate },
            ..AudioSettings::default()
        };
        let mut writer = SoundWriter::create(&file, settings).unwrap();
        assert_eq!(writer.encoder(), "aac");
        // 4 s of noise, which AAC spends all its bits on.
        let given = noise(192_000 * 2);
        writer.audio(&given).unwrap();
        writer.finish().unwrap();
        let audio = probe(&file).unwrap().audio.unwrap();
        assert_eq!((audio.codec.as_str(), audio.rate), ("aac", 48000));
        let read = read_back(&file);
        assert!(read.len() >= given.len(), "{}", read.len());
        sizes.push(std::fs::metadata(&file).unwrap().len());
    }
    assert!(sizes[1] > sizes[0] * 3 / 2, "{sizes:?}");
}

#[test]
fn pcm_is_written_beside_a_picture_in_quicktime() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("cut.mov");
    let video = VideoSettings {
        codec: Codec::ProRes,
        width: 64,
        height: 36,
        rate: Rate { num: 25, den: 1 },
        bits: 10,
        quality: Quality::Small,
    };
    let audio = AudioSettings {
        codec: AudioCodec::PcmS24,
        ..AudioSettings::default()
    };
    let mut writer = Writer::create(&file, video, Some(audio)).unwrap();
    let picture = Picture {
        width: 64,
        height: 36,
        bits: 8,
        luma: vec![16; 64 * 36],
        chroma: vec![128; 64 * 18],
        luma_stride: 64,
        chroma_stride: 64,
        ..Picture::default()
    };
    let given = tones(1920 * 5, 2, false);
    for frame in 0..5 {
        writer.video(&picture).unwrap();
        writer
            .audio(&given[frame * 3840..(frame + 1) * 3840])
            .unwrap();
    }
    writer.finish().unwrap();
    let facts = probe(&file).unwrap();
    assert_eq!(facts.audio.as_ref().unwrap().codec, "pcm_s24le");
    let read = read_back(&file);
    assert_eq!(read.len(), given.len());
    let step = 1.0 / 8_388_608.0;
    assert!(read
        .iter()
        .zip(&given)
        .all(|(a, b)| (f64::from(*a) - f64::from(*b)).abs() <= step));
}

#[test]
fn sound_that_cannot_be_written_so_is_refused() {
    let directory = tempfile::tempdir().unwrap();
    let refused = |name: &str, settings: AudioSettings| {
        SoundWriter::create(&directory.path().join(name), settings)
            .err()
            .unwrap()
    };
    let pcm = AudioSettings {
        codec: AudioCodec::PcmS24,
        ..AudioSettings::default()
    };
    let aac = AudioSettings::default();
    // PCM in MPEG-4 audio, AAC in WAV, sound alone in a container of pictures.
    assert_eq!(refused("a.m4a", pcm).reason(), "unsupported");
    assert_eq!(refused("a.wav", aac).reason(), "unsupported");
    assert_eq!(refused("a.mov", pcm).reason(), "unsupported");
    assert_eq!(refused("a.flac", pcm).reason(), "unsupported");
    // Nine channels of AAC, 25 of PCM, a mask of two speakers for six channels.
    let nine = AudioSettings { channels: 9, ..aac };
    assert_eq!(refused("b.m4a", nine).reason(), "unsupported");
    let many = AudioSettings {
        channels: 25,
        ..pcm
    };
    assert_eq!(refused("b.wav", many).reason(), "unsupported");
    let masked = AudioSettings {
        channels: 6,
        mask: 0x3,
        ..pcm
    };
    assert_eq!(refused("c.wav", masked).reason(), "unsupported");
    // PCM in MP4 beside a picture.
    let video = VideoSettings {
        codec: Codec::ProRes,
        width: 64,
        height: 36,
        rate: Rate { num: 25, den: 1 },
        bits: 10,
        quality: Quality::Small,
    };
    let h264 = VideoSettings {
        codec: Codec::H264,
        bits: 8,
        ..video
    };
    let error = Writer::create(&directory.path().join("d.mp4"), h264, Some(pcm))
        .err()
        .unwrap();
    assert_eq!(error.reason(), "unsupported", "{error}");
    // A picture into WAV.
    let error = Writer::create(&directory.path().join("e.wav"), video, Some(pcm))
        .err()
        .unwrap();
    assert_eq!(error.reason(), "unsupported", "{error}");
}

#[test]
fn eight_channels_of_aac_and_twenty_four_of_pcm_are_written() {
    let directory = tempfile::tempdir().unwrap();
    // 7.1 as libav keeps it: FL FR FC LFE BL BR SL SR.
    let aac = AudioSettings {
        channels: 8,
        mask: 0x63F,
        ..AudioSettings::default()
    };
    let file = directory.path().join("71.m4a");
    let mut writer = SoundWriter::create(&file, aac).unwrap();
    writer.audio(&tones(48_000, 8, false)).unwrap();
    writer.finish().unwrap();
    assert_eq!(probe(&file).unwrap().audio.unwrap().channels, 8);
    let pcm = AudioSettings {
        channels: 24,
        codec: AudioCodec::PcmF32,
        ..AudioSettings::default()
    };
    let file = directory.path().join("24.wav");
    let mut writer = SoundWriter::create(&file, pcm).unwrap();
    let given = tones(4800, 24, false);
    writer.audio(&given).unwrap();
    writer.finish().unwrap();
    assert_eq!(probe(&file).unwrap().audio.unwrap().channels, 24);
    assert_eq!(read_back(&file), given);
}

/// Every sample of stream `stream` of `path`, in its own channels and order.
fn read_stream(path: &Path, stream: usize) -> Vec<f32> {
    let mut decoder = AudioDecoder::open_unmixed(path, stream, None).unwrap();
    let mut data = Vec::new();
    while let Some(Samples { data: run, .. }) = decoder.next().unwrap() {
        data.extend(run);
    }
    data
}

/// A black picture of `width` x `height` in 8 bits.
fn black(width: u32, height: u32) -> Picture {
    let (across, down) = (width as usize, height as usize);
    Picture {
        width,
        height,
        bits: 8,
        luma: vec![16; across * down],
        chroma: vec![128; across * (down / 2)],
        luma_stride: across,
        chroma_stride: across,
        ..Picture::default()
    }
}

/// Whether the bytes of a file hold `name` somewhere, as the name of a track.
fn names(path: &Path, name: &str) -> bool {
    let bytes = std::fs::read(path).unwrap();
    bytes
        .windows(name.len())
        .any(|window| window == name.as_bytes())
}

#[test]
#[allow(clippy::too_many_lines, reason = "each codec, then each refusal")]
fn flac_mp3_and_opus_are_written_alone_each_into_its_own_file() {
    let directory = tempfile::tempdir().unwrap();
    let of = |codec| AudioSettings {
        codec,
        ..AudioSettings::default()
    };
    // FLAC keeps every sample, to the step of its 24 bits.
    let file = directory.path().join("mix.flac");
    let mut writer = SoundWriter::create(&file, of(AudioCodec::Flac)).unwrap();
    assert_eq!(writer.encoder(), "flac");
    let given = tones(10_007, 2, false);
    for run in given.chunks(2 * 777) {
        writer.audio(run).unwrap();
    }
    writer.finish().unwrap();
    let audio = probe(&file).unwrap().audio.unwrap();
    assert_eq!(
        (audio.codec.as_str(), audio.rate, audio.channels),
        ("flac", 48000, 2)
    );
    let read = read_back(&file);
    assert_eq!(read.len(), given.len());
    let step = 1.0 / 8_388_608.0;
    assert!(read
        .iter()
        .zip(&given)
        .all(|(a, b)| (f64::from(*a) - f64::from(*b)).abs() <= step));
    // MP3 and Opus keep the pitch: 2 s of 200 Hz on the left.
    let mp3 = AudioCodec::Mp3 { bitrate: 192_000 };
    let opus = AudioCodec::Opus { bitrate: 192_000 };
    for (leaf, codec, encoder, name) in [
        ("mix.mp3", mp3, "libmp3lame", "mp3"),
        ("mix.opus", opus, "libopus", "opus"),
    ] {
        let file = directory.path().join(leaf);
        let mut writer = SoundWriter::create(&file, of(codec)).unwrap();
        assert_eq!(writer.encoder(), encoder);
        let given = tones(96_000, 2, false);
        for run in given.chunks(2 * 777) {
            writer.audio(run).unwrap();
        }
        writer.finish().unwrap();
        let audio = probe(&file).unwrap().audio.unwrap();
        assert_eq!(
            (audio.codec.as_str(), audio.rate, audio.channels),
            (name, 48000, 2),
            "{leaf}"
        );
        // As long as it was given, to the frames of the codec: their delay and their padding.
        let read = read_back(&file);
        let instants = read.len() / 2;
        assert!(
            (96_000 - 2_400..=96_000 + 4_800).contains(&instants),
            "{leaf}: {instants}"
        );
        // Rising crossings of zero in the second in the middle: two hundred.
        let left: Vec<f32> = read.iter().step_by(2).copied().collect();
        let crossings = left[24_000..72_000]
            .windows(2)
            .filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0)
            .count();
        assert!(crossings.abs_diff(200) <= 2, "{leaf}: {crossings}");
    }
    // What they are not: MP3 and Opus of more than two channels, or at a rate that they have
    // not; and each in the file of another.
    let refused = |name: &str, settings: AudioSettings| {
        SoundWriter::create(&directory.path().join(name), settings)
            .err()
            .unwrap_or_else(|| panic!("{name} is written"))
            .reason()
    };
    let (flac, mp3, opus) = (of(AudioCodec::Flac), of(mp3), of(opus));
    let six = AudioSettings {
        channels: 6,
        mask: 0x3F,
        ..mp3
    };
    assert_eq!(refused("a.mp3", six), "unsupported");
    let fast = AudioSettings {
        rate: 96_000,
        ..mp3
    };
    assert_eq!(refused("b.mp3", fast), "unsupported");
    let cd = AudioSettings {
        rate: 44_100,
        ..opus
    };
    assert_eq!(refused("c.opus", cd), "unsupported");
    assert_eq!(refused("d.opus", mp3), "unsupported");
    assert_eq!(refused("e.mp3", flac), "unsupported");
    assert_eq!(refused("f.flac", opus), "unsupported");
    assert_eq!(refused("g.wav", flac), "unsupported");
    assert_eq!(refused("h.m4a", mp3), "unsupported");
    // Only the three that were written are there.
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 3);
}

/// A film holds several tracks of sound, each of its own channels and codec and with its own
/// name, each given its samples by its place and read back as it was given.
#[test]
fn a_film_holds_several_tracks_of_sound_each_with_its_name() {
    let directory = tempfile::tempdir().unwrap();
    let video = VideoSettings {
        codec: Codec::ProRes,
        width: 64,
        height: 36,
        rate: Rate { num: 25, den: 1 },
        bits: 10,
        quality: Quality::Small,
    };
    let pcm = |channels| AudioSettings {
        channels,
        codec: AudioCodec::PcmS24,
        ..AudioSettings::default()
    };
    let tracks = Tracks {
        sounds: vec![
            SoundTrack {
                settings: pcm(2),
                title: Some("Main mix".into()),
            },
            SoundTrack {
                settings: pcm(1),
                title: Some("Dialogue only".into()),
            },
            SoundTrack {
                settings: AudioSettings::default(),
                title: None,
            },
        ],
        ..Tracks::default()
    };
    let file = directory.path().join("tracks.mov");
    let (tags, plain) = (ColorTags::default(), VideoOptions::default());
    let mut writer = Writer::create_with_tracks(&file, video, &tracks, &tags, &plain).unwrap();
    assert_eq!(writer.sound_tracks(), 3);
    let picture = black(64, 36);
    let stereo = tones(1920 * 5, 2, false);
    let mono = tones(1920 * 5, 1, false);
    for frame in 0..5 {
        writer.video(&picture).unwrap();
        let both = &stereo[frame * 3840..(frame + 1) * 3840];
        writer.audio_of(0, both).unwrap();
        writer
            .audio_of(1, &mono[frame * 1920..(frame + 1) * 1920])
            .unwrap();
        writer.audio_of(2, both).unwrap();
    }
    // A track that the file has not.
    assert_eq!(writer.audio_of(3, &mono).unwrap_err().reason(), "encode");
    writer.finish().unwrap();

    let found = sounds(&file).unwrap();
    let said: Vec<(u16, &str)> = found
        .streams
        .iter()
        .map(|stream| (stream.channels, stream.codec.as_str()))
        .collect();
    assert_eq!(said, [(2, "pcm_s24le"), (1, "pcm_s24le"), (2, "aac")]);
    let step = 1.0 / 8_388_608.0;
    for (at, given) in [(0, &stereo), (1, &mono)] {
        let read = read_stream(&file, found.streams[at].index);
        assert_eq!(read.len(), given.len(), "track {at}");
        assert!(
            read.iter()
                .zip(given)
                .all(|(a, b)| (f64::from(*a) - f64::from(*b)).abs() <= step),
            "track {at}"
        );
    }
    assert!(names(&file, "Main mix") && names(&file, "Dialogue only"));
    // One track without a name is the film that was always written, byte for byte.
    let one = directory.path().join("one.mov");
    let same = directory.path().join("same.mov");
    for (path, tracks) in [(&one, None), (&same, Some(Tracks::of(Some(pcm(2)))))] {
        let mut writer = match tracks {
            None => Writer::create(path, video, Some(pcm(2))).unwrap(),
            Some(tracks) => {
                Writer::create_with_tracks(path, video, &tracks, &tags, &plain).unwrap()
            }
        };
        for frame in 0..5 {
            writer.video(&picture).unwrap();
            writer
                .audio(&stereo[frame * 3840..(frame + 1) * 3840])
                .unwrap();
        }
        writer.finish().unwrap();
    }
    assert_eq!(std::fs::read(&one).unwrap(), std::fs::read(&same).unwrap());
}

/// MP4 holds FLAC, MP3 and Opus beside AAC, each a track of its own beside a picture of AV1
/// (which the processor encodes on any machine); `QuickTime` holds neither FLAC nor Opus.
#[test]
fn mp4_holds_flac_mp3_and_opus_beside_aac() {
    let directory = tempfile::tempdir().unwrap();
    let video = VideoSettings {
        codec: Codec::Av1,
        width: 320,
        height: 180,
        rate: Rate { num: 25, den: 1 },
        bits: 8,
        quality: Quality::Small,
    };
    let of = |codec, title: &str| SoundTrack {
        settings: AudioSettings {
            codec,
            ..AudioSettings::default()
        },
        title: Some(title.into()),
    };
    let rated = 192_000;
    let titles = ["In AAC", "In FLAC", "In MP3", "In Opus"];
    let tracks = Tracks {
        sounds: vec![
            of(AudioCodec::Aac { bitrate: rated }, titles[0]),
            of(AudioCodec::Flac, titles[1]),
            of(AudioCodec::Mp3 { bitrate: rated }, titles[2]),
            of(AudioCodec::Opus { bitrate: rated }, titles[3]),
        ],
        ..Tracks::default()
    };
    let file = directory.path().join("tracks.mp4");
    let (tags, plain) = (ColorTags::default(), VideoOptions::default());
    let svt = EncoderPath::SvtAv1;
    let mut writer =
        Writer::create_on_with_tracks(&file, svt, video, &tracks, &tags, &plain).unwrap();
    let picture = black(320, 180);
    // 2 s: fifty frames, each with its 1920 instants of every track.
    let given = tones(96_000, 2, false);
    for frame in 0..50 {
        writer.video(&picture).unwrap();
        for track in 0..4 {
            writer
                .audio_of(track, &given[frame * 3840..(frame + 1) * 3840])
                .unwrap();
        }
    }
    writer.finish().unwrap();
    let found = sounds(&file).unwrap();
    let said: Vec<&str> = found
        .streams
        .iter()
        .map(|stream| stream.codec.as_str())
        .collect();
    assert_eq!(said, ["aac", "flac", "mp3", "opus"]);
    for (stream, title) in found.streams.iter().zip(titles) {
        assert_eq!((stream.channels, stream.rate), (2, 48000), "{title}");
        assert!(names(&file, title), "{title}");
        // Each at its pitch: two hundred rising crossings in the second in the middle.
        let read = read_stream(&file, stream.index);
        let left: Vec<f32> = read.iter().step_by(2).copied().collect();
        assert!(left.len() >= 72_000, "{title}: {}", left.len());
        let crossings = left[24_000..72_000]
            .windows(2)
            .filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0)
            .count();
        assert!(crossings.abs_diff(200) <= 2, "{title}: {crossings}");
    }
    // FLAC to the step of its 24 bits.
    let read = read_stream(&file, found.streams[1].index);
    assert_eq!(read.len(), given.len());
    let step = 1.0 / 8_388_608.0;
    assert!(read
        .iter()
        .zip(&given)
        .all(|(a, b)| (f64::from(*a) - f64::from(*b)).abs() <= step));
    // QuickTime holds neither FLAC nor Opus, and nothing is written of them.
    let prores = VideoSettings {
        codec: Codec::ProRes,
        bits: 10,
        ..video
    };
    for codec in [AudioCodec::Flac, AudioCodec::Opus { bitrate: rated }] {
        let tracks = Tracks {
            sounds: vec![of(codec, "refused")],
            ..Tracks::default()
        };
        let path = directory.path().join("refused.mov");
        let error = Writer::create_with_tracks(&path, prores, &tracks, &tags, &plain)
            .err()
            .unwrap();
        assert_eq!(error.reason(), "unsupported", "{error}");
        assert!(!path.exists());
    }
}
