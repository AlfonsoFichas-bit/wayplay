//! Audio capture and spectrum analysis for the VFD visualizer.
//!
//! This module handles:
//! - Capturing audio from the default monitor sink via `parec`
//! - FFT-based spectrum analysis with configurable logarithmic bands
//! - Smoothing and quantization for the VFD matrix
//! - Integration with iced via subscriptions

pub mod capture;
pub mod spectrum;

pub use capture::{AudioEvent, CaptureConfig, audio_subscription};
#[allow(unused_imports)] // Re-exported for public API and tests
pub use spectrum::{
    ATTACK, DECAY, DEFAULT_BANDS, DEFAULT_ROWS, F_MAX, F_MIN, FFT_SIZE, HOP, SAMPLE_RATE,
    SpectrumConfig,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_exported() {
        assert_eq!(DEFAULT_BANDS, 13);
        assert_eq!(DEFAULT_ROWS, 8);
        assert_eq!(SAMPLE_RATE, 48_000);
        assert_eq!(FFT_SIZE, 2048);
        assert_eq!(HOP, 1024);
        assert_eq!(F_MIN, 40.0);
        assert_eq!(F_MAX, 16_000.0);
        assert_eq!(ATTACK, 0.50);
        assert_eq!(DECAY, 0.12);
    }
}
