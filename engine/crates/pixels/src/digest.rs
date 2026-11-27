//! What tiles, sets and analyses are named by: the SHA-256 of what they hold, written as 64
//! lowercase hexadecimal digits. A **provisional** digest, which the store gives what it stages
//! (a stroke in progress, never on the disk), has its first 16 digits 0 and is counted by the
//! store; a SHA-256 is that by chance once in 2^64.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest as _, Sha256};

/// A digest: 32 bytes, written as 64 lowercase hexadecimal digits (also by serde).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Digest(pub [u8; 32]);

impl Digest {
    /// The SHA-256 of `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Digest {
        let mut digest = [0u8; 32];
        digest.copy_from_slice(&Sha256::digest(bytes)[..]);
        Digest(digest)
    }

    /// The SHA-256 of what a hasher was given.
    pub(crate) fn of_hasher(hasher: Sha256) -> Digest {
        let mut digest = [0u8; 32];
        digest.copy_from_slice(&hasher.finalize()[..]);
        Digest(digest)
    }

    /// It in 64 lowercase hexadecimal digits: its name in the store.
    #[must_use]
    pub fn hex(&self) -> String {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut text = String::with_capacity(64);
        for byte in self.0 {
            text.push(char::from(DIGITS[usize::from(byte >> 4)]));
            text.push(char::from(DIGITS[usize::from(byte & 15)]));
        }
        text
    }

    /// The digest that 64 lowercase hexadecimal digits are; none of any other text.
    #[must_use]
    pub fn parse(hex: &str) -> Option<Digest> {
        let digits = hex.as_bytes();
        if digits.len() != 64 {
            return None;
        }
        let mut bytes = [0u8; 32];
        for (at, byte) in bytes.iter_mut().enumerate() {
            *byte = (digit(digits[2 * at])? << 4) | digit(digits[2 * at + 1])?;
        }
        Some(Digest(bytes))
    }

    /// Whether it is provisional: its first 16 digits (8 bytes) are 0.
    #[must_use]
    pub fn is_provisional(&self) -> bool {
        self.0[..8].iter().all(|byte| *byte == 0)
    }

    /// The provisional digest `count` of the store numbered `store`.
    pub(crate) fn provisional(store: u64, count: u64) -> Digest {
        let mut bytes = [0u8; 32];
        bytes[16..24].copy_from_slice(&store.to_be_bytes());
        bytes[24..].copy_from_slice(&count.to_be_bytes());
        Digest(bytes)
    }
}

/// What a lowercase hexadecimal digit counts.
fn digit(letter: u8) -> Option<u8> {
    match letter {
        b'0'..=b'9' => Some(letter - b'0'),
        b'a'..=b'f' => Some(letter - b'a' + 10),
        _ => None,
    }
}

/// Every digest that the JSON `text` names: each string of exactly 64 lowercase hexadecimal
/// digits between quotation marks, in the order they are met, a repeated one as often as it is
/// there. What the garbage keeps is found so (photo spec §5.6): a digest of something that is no
/// file of the store (of media, say) is kept for nothing, which is harmless.
#[must_use]
pub fn named_in(text: &[u8]) -> Vec<Digest> {
    text.windows(66)
        .filter(|window| window[0] == b'"' && window[65] == b'"')
        .filter_map(|window| std::str::from_utf8(&window[1..65]).ok())
        .filter_map(Digest::parse)
        .collect()
}

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hex())
    }
}

impl fmt::Debug for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Digest({})", self.hex())
    }
}

impl Serialize for Digest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.hex())
    }
}

impl<'de> Deserialize<'de> for Digest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Digest::parse(&text).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "{text:?} is not a digest of 64 lowercase hexadecimal digits"
            ))
        })
    }
}
