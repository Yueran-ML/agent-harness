//! The nodes of the effects of a strip and a clip (plan of phase 3, T7–T13). What runs on the
//! thread of the mix here keeps convention 3 (`tests/rt_audit.rs` reads these files too).

pub mod biquad;
pub mod common;
pub mod deesser;
pub mod dehummer;
pub mod denoise;
pub mod ducker;
pub mod dynamics;
pub mod eq;
pub mod gain;
pub mod limiter;
pub mod pitch;
pub mod rnnoise;
pub mod soft_clip;
pub mod stretch;
pub mod true_peak;
pub mod width;

/// Peak display held for an eighth of a second regardless of mixer block size.
#[derive(Debug, Clone, Copy, Default)]
struct PeakHold {
    value: f32,
    left: usize,
}

impl PeakHold {
    fn read(&mut self, value: f32, frames: usize, rate: u32) -> f32 {
        self.left = self.left.saturating_sub(frames);
        if self.left == 0 || value >= self.value {
            self.value = value;
            self.left = rate as usize / 8;
        }
        self.value
    }
}
