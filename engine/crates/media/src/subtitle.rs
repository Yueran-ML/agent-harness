//! The tracks of subtitles that a film holds (3GPP Timed Text, `mov_text` of libav, in MP4 and
//! `QuickTime`): their cues, the samples that the cues are written as, the description of
//! those samples, and the code that a file says a language by.

use std::collections::VecDeque;

/// A subtitle of a track of a film: what it says, from which frame of the film, and for how
/// many.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextCue {
    /// The frame of the film that it is first shown at, the first frame being 0.
    pub start: i64,
    /// How many frames it is shown for.
    pub length: i64,
    /// What it says, its lines parted by `\n` (or `\r\n`, or `\r`).
    pub text: String,
}

/// A track of subtitles of a film.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextTrack {
    /// Its language, as a short tag of BCP 47 (`zh`, `en-GB`); none, and the file says none
    /// (`und`), as it does of a language that it has no code for.
    pub language: Option<String>,
    /// Its name, which the file says as the name of the track and of its handler; none, and
    /// the file says none.
    pub title: Option<String>,
    /// Its cues, in whatever order.
    pub cues: Vec<TextCue>,
}

/// What the description of the samples of a track says after its first fields (the `tx3g` of
/// MP4), as libav's own encoder of `mov_text` has it: no flags, centred at the bottom, no
/// background, no box; a style of font 1 at 18 points in opaque white; and a table of the one
/// font, `Serif`.
pub(crate) const ENTRY: [u8; 48] = [
    0x00, 0x00, 0x00, 0x00, // The display flags.
    0x01, // Justified across: centred.
    0xFF, // Justified down: at the bottom.
    0x00, 0x00, 0x00, 0x00, // The colour of the background, R G B A.
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // The box: top, left, bottom, right.
    0x00, 0x00, 0x00, 0x00, // The style: from character 0 to 0,
    0x00, 0x01, // of font 1,
    0x00, // plain,
    0x12, // at 18 points,
    0xFF, 0xFF, 0xFF, 0xFF, // in white.
    0x00, 0x00, 0x00, 0x12, b'f', b't', b'a', b'b', // The table of fonts, of 18 bytes:
    0x00, 0x01, // one font,
    0x00, 0x01, // font 1,
    0x05, b'S', b'e', b'r', b'i', b'f', // named in five letters.
];

/// The sample that a cue is written as: the length of its text in bytes, in two bytes with the
/// greater first, and then its text in UTF-8, its lines parted by `\n`. A text of more than
/// 65535 bytes is cut at the last whole character within them.
pub(crate) fn sample(text: &str) -> Vec<u8> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut end = text.len().min(usize::from(u16::MAX));
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut bytes = Vec::with_capacity(2 + end);
    bytes.extend_from_slice(&u16::try_from(end).unwrap_or(u16::MAX).to_be_bytes());
    bytes.extend_from_slice(&text.as_bytes()[..end]);
    bytes
}

/// The cues of a track as its samples follow one another: those that are shown for a frame
/// at least, from frame 0 on, in the order of their start; cues that start at the one frame
/// made one, their texts each on lines of its own; and a cue that another starts in cut short
/// there, since a track shows one sample at a time.
pub(crate) fn laid(cues: &[TextCue]) -> VecDeque<TextCue> {
    let mut sorted: Vec<&TextCue> = cues
        .iter()
        .filter(|cue| cue.start >= 0 && cue.length > 0)
        .collect();
    sorted.sort_by_key(|cue| cue.start);
    let mut laid: VecDeque<TextCue> = VecDeque::with_capacity(sorted.len());
    for cue in sorted {
        match laid.back_mut() {
            Some(last) if last.start == cue.start => {
                last.text.push('\n');
                last.text.push_str(&cue.text);
                last.length = last.length.max(cue.length);
            }
            Some(last) => {
                last.length = last.length.min(cue.start - last.start);
                laid.push_back(cue.clone());
            }
            None => laid.push_back(cue.clone()),
        }
    }
    laid
}

/// The languages that a file has a code for: the two letters of ISO 639-1 that a tag of BCP 47
/// begins with, the three of ISO 639-2 that MP4 says the language by (the terminological
/// code), and the three that libav knows a language of `QuickTime` by (the bibliographic code,
/// where the two differ).
const LANGUAGES: &[(&str, &str, &str)] = &[
    ("en", "eng", "eng"),
    ("fr", "fra", "fra"),
    ("de", "deu", "ger"),
    ("it", "ita", "ita"),
    ("nl", "nld", "dut"),
    ("sv", "swe", "sve"),
    ("es", "spa", "spa"),
    ("da", "dan", "dan"),
    ("pt", "por", "por"),
    ("no", "nor", "nor"),
    ("nb", "nob", "nor"),
    ("he", "heb", "heb"),
    ("ja", "jpn", "jpn"),
    ("ar", "ara", "ara"),
    ("fi", "fin", "fin"),
    ("el", "ell", "gre"),
    ("is", "isl", "ice"),
    ("mt", "mlt", "mlt"),
    ("tr", "tur", "tur"),
    ("zh", "zho", "chi"),
    ("ur", "urd", "urd"),
    ("hi", "hin", "hin"),
    ("th", "tha", "tha"),
    ("ko", "kor", "kor"),
    ("lt", "lit", "lit"),
    ("pl", "pol", "pol"),
    ("hu", "hun", "hun"),
    ("et", "est", "est"),
    ("lv", "lav", "lav"),
    ("fa", "fas", "per"),
    ("ru", "rus", "rus"),
    ("ga", "gle", "iri"),
    ("sq", "sqi", "alb"),
    ("ro", "ron", "ron"),
    ("cs", "ces", "ces"),
    ("sk", "slk", "slk"),
    ("sl", "slv", "slv"),
    ("yi", "yid", "yid"),
    ("mk", "mkd", "mac"),
    ("bg", "bul", "bul"),
    ("uk", "ukr", "ukr"),
    ("be", "bel", "bel"),
    ("uz", "uzb", "uzb"),
    ("kk", "kaz", "kaz"),
    ("az", "aze", "aze"),
    ("hy", "hye", "arm"),
    ("ka", "kat", "geo"),
    ("mn", "mon", "mon"),
    ("ne", "nep", "nep"),
    ("mr", "mar", "mar"),
    ("bn", "ben", "ben"),
    ("gu", "guj", "guj"),
    ("ml", "mal", "mal"),
    ("kn", "kan", "kan"),
    ("ta", "tam", "tam"),
    ("te", "tel", "tel"),
    ("my", "mya", "bur"),
    ("km", "khm", "khm"),
    ("vi", "vie", "vie"),
    ("id", "ind", "ind"),
    ("ms", "msa", "may"),
    ("ca", "cat", "cat"),
    ("af", "afr", "afr"),
    ("bs", "bos", "bos"),
    ("hr", "hrv", "hrv"),
    ("gl", "glg", "glg"),
    ("mi", "mri", "mao"),
    ("sr", "srp", "srp"),
    ("sw", "swa", "swa"),
    ("tl", "tgl", "tgl"),
    ("cy", "cym", "wel"),
];

/// The code that a file says the language `tag` by (a short tag of BCP 47, `zh`, `en-GB`): in
/// MP4 (`mp4`) the three letters of ISO 639-2, in `QuickTime` those that libav knows one of
/// its languages by. A tag that begins with three letters is taken to be such a code already.
/// None for a language that the file has no code for: it says none (`und`).
#[must_use]
pub fn language_code(tag: &str, mp4: bool) -> Option<String> {
    let first = tag.split(['-', '_']).next().unwrap_or_default();
    let first = first.to_ascii_lowercase();
    LANGUAGES
        .iter()
        .find(|(two, three, quicktime)| first == *two || first == *three || first == *quicktime)
        .map(|(_, three, quicktime)| if mp4 { *three } else { *quicktime })
        .map(str::to_owned)
        .or_else(|| {
            (mp4 && first.len() == 3 && first.bytes().all(|b| b.is_ascii_lowercase()))
                .then_some(first)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start: i64, length: i64, text: &str) -> TextCue {
        TextCue {
            start,
            length,
            text: text.into(),
        }
    }

    #[test]
    fn a_cue_is_a_sample_of_its_length_and_its_text() {
        assert_eq!(sample(""), [0, 0]);
        assert_eq!(sample("Hi"), [0, 2, b'H', b'i']);
        // Its lines are parted by a line feed, however they were.
        assert_eq!(
            sample("a\r\nb\rc\nd"),
            [0, 7, b'a', b'\n', b'b', b'\n', b'c', b'\n', b'd']
        );
        // The length is of bytes, not of characters.
        let said = sample("第一句");
        assert_eq!(&said[..2], [0, 9]);
        assert_eq!(&said[2..], "第一句".as_bytes());
        // A text too long is cut at a whole character: 21845 of three bytes are 65535.
        let long = "句".repeat(30_000);
        let said = sample(&long);
        assert_eq!(&said[..2], [0xFF, 0xFF]);
        assert_eq!(said.len(), 2 + 65535);
        assert!(std::str::from_utf8(&said[2..]).is_ok());
        let odd = format!("a{long}");
        let said = sample(&odd);
        assert_eq!(said.len(), 2 + 65533);
        assert!(std::str::from_utf8(&said[2..]).is_ok());
    }

    #[test]
    fn the_description_of_the_samples_is_as_libav_has_it() {
        assert_eq!(ENTRY.len(), 48);
        // The table of fonts says its own length, and is the last of it.
        assert_eq!(&ENTRY[30..34], [0, 0, 0, 18]);
        assert_eq!(&ENTRY[34..38], b"ftab");
        assert_eq!(&ENTRY[43..], b"Serif");
    }

    #[test]
    fn cues_follow_one_another_one_at_a_time() {
        let cues = [
            cue(40, 10, "third"),
            cue(10, 20, "first"),
            cue(-5, 10, "before the film"),
            cue(25, 20, "second, in the first"),
            cue(60, 0, "of no length"),
            cue(40, 15, "with the third"),
        ];
        let laid: Vec<TextCue> = laid(&cues).into_iter().collect();
        assert_eq!(
            laid,
            [
                cue(10, 15, "first"),
                cue(25, 15, "second, in the first"),
                cue(40, 15, "third\nwith the third"),
            ]
        );
        assert!(super::laid(&[]).is_empty());
    }

    #[test]
    fn a_language_is_said_by_the_code_that_the_file_has_for_it() {
        for (tag, mp4, quicktime) in [
            ("en", Some("eng"), Some("eng")),
            ("en-GB", Some("eng"), Some("eng")),
            ("EN_us", Some("eng"), Some("eng")),
            ("zh", Some("zho"), Some("chi")),
            ("zh-Hans-CN", Some("zho"), Some("chi")),
            ("de", Some("deu"), Some("ger")),
            ("deu", Some("deu"), Some("ger")),
            ("ger", Some("deu"), Some("ger")),
            ("ja", Some("jpn"), Some("jpn")),
            ("tlh", Some("tlh"), None),
            ("yue", Some("yue"), None),
            ("hr", Some("hrv"), Some("hrv")),
            ("", None, None),
        ] {
            assert_eq!(language_code(tag, true).as_deref(), mp4, "{tag}");
            assert_eq!(language_code(tag, false).as_deref(), quicktime, "{tag}");
        }
        // Each language once, by codes of two and of three letters.
        for (at, (two, three, quicktime)) in LANGUAGES.iter().enumerate() {
            assert_eq!(
                (two.len(), three.len(), quicktime.len()),
                (2, 3, 3),
                "{two}"
            );
            assert!(
                LANGUAGES[..at].iter().all(|(other, ..)| other != two),
                "{two}"
            );
        }
    }
}
