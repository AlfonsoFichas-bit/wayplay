//! Audio capture and spectrum analysis for the VFD visualizer.
//!
//! This module handles:
//! - Capturing audio from the default monitor sink via `parec`
//! - FFT-based spectrum analysis with 13 logarithmic bands
//! - Smoothing and quantization for the VFD 13×8 matrix
//! - Integration with iced via subscriptions

pub mod capture;
pub mod spectrum;

pub use capture::{AudioEvent, audio_subscription};
#[allow(unused_imports)] // Re-exported for public API
pub use spectrum::{ATTACK, BANDS, DECAY, F_MAX, F_MIN, FFT_SIZE, HOP, ROWS, SAMPLE_RATE};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_exported() {
        // Verify constants are accessible
        assert_eq!(BANDS, 13);
        assert_eq!(ROWS, 8);
        assert_eq!(SAMPLE_RATE, 48_000);
        assert_eq!(FFT_SIZE, 2048);
        assert_eq!(HOP, 1024);
        assert_eq!(F_MIN, 40.0);
        assert_eq!(F_MAX, 16_000.0);
        assert_eq!(ATTACK, 0.50);
        assert_eq!(DECAY, 0.12);
    }
}
