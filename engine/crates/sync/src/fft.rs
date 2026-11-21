//! The transform of Fourier of a real signal and back (`realfft` over `rustfft`), of one length,
//! with the scratch that both ways need: planned once and used for every window or block of that
//! length.
//!
//! The forward transform is the plain sum, X\[k\] = Σ x\[n\]·e^(−2πikn/N), of N/2 + 1 bins; the
//! inverse divides by N, so that the inverse of the forward is the signal again.

use std::sync::Arc;

use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

pub(crate) use rustfft::num_complex::Complex32;

/// The transforms of real signals of one length, both ways, with their scratch.
pub(crate) struct Fft {
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    scratch: Vec<Complex32>,
    size: usize,
    scale: f32,
}

impl Fft {
    /// Plans the transforms of `size` samples, which is above 0.
    pub(crate) fn new(size: usize) -> Self {
        let size = size.max(1);
        let mut planner = RealFftPlanner::<f32>::new();
        let forward = planner.plan_fft_forward(size);
        let inverse = planner.plan_fft_inverse(size);
        let scratch = forward.get_scratch_len().max(inverse.get_scratch_len());
        Fft {
            forward,
            inverse,
            scratch: vec![Complex32::default(); scratch],
            size,
            scale: 1.0 / size as f32,
        }
    }

    /// The samples of the signal.
    pub(crate) fn size(&self) -> usize {
        self.size
    }

    /// The bins of the spectrum: `size / 2 + 1`.
    pub(crate) fn bins(&self) -> usize {
        self.size / 2 + 1
    }

    /// The spectrum of `signal` into `spectrum`. `signal` is used as scratch: what it holds
    /// after is not the signal. A signal or a spectrum of another length leaves the spectrum as
    /// it was.
    pub(crate) fn forward(&mut self, signal: &mut [f32], spectrum: &mut [Complex32]) {
        let done = self
            .forward
            .process_with_scratch(signal, spectrum, &mut self.scratch);
        debug_assert!(done.is_ok(), "the lengths are those of the plan");
    }

    /// The signal of `spectrum` into `signal`, divided by the size. The imaginary parts of the
    /// first bin, and of the last when the size is even, are taken as 0, as they are in the
    /// spectrum of any real signal. `spectrum` is used as scratch.
    pub(crate) fn inverse(&mut self, spectrum: &mut [Complex32], signal: &mut [f32]) {
        if let Some(first) = spectrum.first_mut() {
            first.im = 0.0;
        }
        if self.size.is_multiple_of(2) {
            if let Some(last) = spectrum.last_mut() {
                last.im = 0.0;
            }
        }
        let done = self
            .inverse
            .process_with_scratch(spectrum, signal, &mut self.scratch);
        debug_assert!(done.is_ok(), "the lengths are those of the plan");
        for sample in signal {
            *sample *= self.scale;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inverse_of_the_forward_transform_is_the_signal_again() {
        let mut fft = Fft::new(64);
        assert_eq!((fft.size(), fft.bins()), (64, 33));
        let signal: Vec<f32> = (0..64_u8)
            .map(|n| f32::from(n % 7) - 3.0 + f32::from(n) * 0.01)
            .collect();
        let mut spectrum = vec![Complex32::default(); fft.bins()];
        let mut scratch = signal.clone();
        fft.forward(&mut scratch, &mut spectrum);
        let mut back = vec![0.0; 64];
        fft.inverse(&mut spectrum, &mut back);
        for (was, is) in signal.iter().zip(&back) {
            assert!((was - is).abs() < 1e-4, "{was} became {is}");
        }
    }
}
