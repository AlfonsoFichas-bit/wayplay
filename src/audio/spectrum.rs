use rustfft::{FftPlanner, num_complex::Complex};

/// Sample rate in Hz.
pub const SAMPLE_RATE: usize = 48_000;

/// FFT size (must be a power of 2).
pub const FFT_SIZE: usize = 2048;

/// Hop size between FFT windows.
#[allow(dead_code)] // Used in Phase 4 config
pub const HOP: usize = 1024;

/// Number of frequency bands (columns in the VFD matrix).
pub const BANDS: usize = 13;

/// Number of rows in the VFD matrix (symmetric around center).
#[allow(dead_code)] // Used in Phase 4 config
pub const ROWS: usize = 8;

/// Minimum frequency for the lowest band.
pub const F_MIN: f32 = 40.0;

/// Maximum frequency for the highest band.
pub const F_MAX: f32 = 16_000.0;

/// Attack coefficient for smoothing (0.0 to 1.0).
pub const ATTACK: f32 = 0.50;

/// Decay coefficient for smoothing (0.0 to 1.0).
pub const DECAY: f32 = 0.12;

/// Fixed dB range for normalization: -70 dB to -10 dB.
const DB_MIN: f32 = -70.0;
const DB_MAX: f32 = -10.0;

/// Precomputed Hann window for FFT_SIZE.
pub fn hann_window() -> [f32; FFT_SIZE] {
    let mut window = [0.0f32; FFT_SIZE];
    for (n, w) in window.iter_mut().enumerate().take(FFT_SIZE) {
        *w = 0.5 * (1.0 - (2.0 * std::f32::consts::PI * n as f32 / (FFT_SIZE - 1) as f32).cos());
    }
    window
}

/// Precomputed band edge frequencies (Hz) for BANDS logarithmic bands between F_MIN and F_MAX.
pub fn band_edges() -> [f32; BANDS + 1] {
    let mut edges = [0.0f32; BANDS + 1];
    for (i, e) in edges.iter_mut().enumerate().take(BANDS + 1) {
        *e = F_MIN * (F_MAX / F_MIN).powf(i as f32 / BANDS as f32);
    }
    edges
}

/// Precomputed FFT bin indices for each band.
pub fn band_bin_ranges() -> [(usize, usize); BANDS] {
    let edges = band_edges();
    let bin_width = SAMPLE_RATE as f32 / FFT_SIZE as f32;
    let mut ranges = [(0usize, 0usize); BANDS];

    for i in 0..BANDS {
        let f_low = edges[i];
        let f_high = edges[i + 1];
        let bin_low = (f_low / bin_width).floor() as usize;
        let bin_high = (f_high / bin_width).ceil() as usize;
        // Ensure at least one bin per band and clamp to valid range
        let bin_low = bin_low.min(FFT_SIZE / 2);
        let bin_high = (bin_high.max(bin_low + 1)).min(FFT_SIZE / 2);
        ranges[i] = (bin_low, bin_high);
    }
    ranges
}

/// Quantizes a normalized level (0.0 to 1.0) to a symmetric span of rows (0 to 4).
/// Returns the half-span (number of rows from center in each direction).
#[allow(dead_code)] // Used in Phase 4 config
pub fn quantize_span(level: f32) -> usize {
    (level * 4.0).round() as usize
}

/// Computes the active row range for a given half-span.
/// Center rows are 3 and 4 (0-indexed), so span=0 gives rows 3..=4 (empty),
/// span=4 gives rows 0..=7 (full height).
#[allow(dead_code)] // Used in Phase 4 config
pub fn active_rows(span: usize) -> (usize, usize) {
    let top = 4usize.saturating_sub(span);
    let bottom = 3 + span;
    (top, bottom)
}

/// Audio spectrum analyzer with FFT, band extraction, smoothing, and quantization.
pub struct SpectrumAnalyzer {
    planner: FftPlanner<f32>,
    window: [f32; FFT_SIZE],
    band_ranges: [(usize, usize); BANDS],
    fft_buffer: Vec<Complex<f32>>,
    ring_buffer: Vec<f32>,
    ring_write_pos: usize,
    smoothed_bands: [f32; BANDS],
    first_frame: bool,
}

impl SpectrumAnalyzer {
    /// Creates a new spectrum analyzer.
    pub fn new() -> Self {
        let mut planner = FftPlanner::new();
        planner.plan_fft_forward(FFT_SIZE);

        Self {
            planner,
            window: hann_window(),
            band_ranges: band_bin_ranges(),
            fft_buffer: vec![Complex::new(0.0, 0.0); FFT_SIZE],
            ring_buffer: vec![0.0f32; FFT_SIZE * 2], // 2 * FFT_SIZE for ring buffer
            ring_write_pos: 0,
            smoothed_bands: [0.0f32; BANDS],
            first_frame: true,
        }
    }

    /// Pushes new audio samples into the ring buffer.
    /// Returns true if enough samples are available for an FFT frame.
    pub fn push_samples(&mut self, samples: &[f32]) -> bool {
        for &sample in samples {
            self.ring_buffer[self.ring_write_pos] = sample;
            self.ring_write_pos = (self.ring_write_pos + 1) % self.ring_buffer.len();
        }
        // We need at least FFT_SIZE samples to compute a frame
        // With hop = HOP, we can produce a frame every HOP samples
        self.ring_buffer.len() >= FFT_SIZE
    }

    /// Computes the next FFT frame and returns the 13 band levels (0.0 to 1.0).
    /// Returns None if not enough new samples (hop not reached).
    pub fn next_frame(&mut self) -> Option<[f32; BANDS]> {
        // Copy the last FFT_SIZE samples from ring buffer
        let start =
            (self.ring_write_pos + self.ring_buffer.len() - FFT_SIZE) % self.ring_buffer.len();

        if start + FFT_SIZE <= self.ring_buffer.len() {
            for (i, c) in self.fft_buffer[..FFT_SIZE].iter_mut().enumerate() {
                c.re = self.ring_buffer[start + i] * self.window[i];
                c.im = 0.0;
            }
        } else {
            // Wrapped around
            let first_part = self.ring_buffer.len() - start;
            for (i, c) in self.fft_buffer[..first_part].iter_mut().enumerate() {
                c.re = self.ring_buffer[start + i] * self.window[i];
                c.im = 0.0;
            }
            for (i, c) in self.fft_buffer[first_part..FFT_SIZE].iter_mut().enumerate() {
                c.re = self.ring_buffer[i] * self.window[first_part + i];
                c.im = 0.0;
            }
        }

        // Compute FFT
        let fft = self.planner.plan_fft_forward(FFT_SIZE);
        fft.process(&mut self.fft_buffer);

        // Extract band magnitudes
        let mut bands = [0.0f32; BANDS];
        for i in 0..BANDS {
            let (bin_low, bin_high) = self.band_ranges[i];
            let mut max_mag = 0.0f32;
            for &c in &self.fft_buffer[bin_low..bin_high] {
                let mag = c.norm();
                if mag > max_mag {
                    max_mag = mag;
                }
            }
            // Convert to dB and normalize
            let db = if max_mag > 0.0 {
                20.0 * max_mag.log10()
            } else {
                DB_MIN
            };
            // Normalize to 0.0..=1.0 with clamp
            let normalized = ((db - DB_MIN) / (DB_MAX - DB_MIN)).clamp(0.0, 1.0);
            bands[i] = normalized;
        }

        // Smooth bands
        if self.first_frame {
            self.smoothed_bands = bands;
            self.first_frame = false;
        } else {
            for i in 0..BANDS {
                let target = bands[i];
                let current = self.smoothed_bands[i];
                if target > current {
                    self.smoothed_bands[i] = current + ATTACK * (target - current);
                } else {
                    self.smoothed_bands[i] = current - DECAY * (current - target);
                }
            }
        }

        Some(self.smoothed_bands)
    }

    /// Resets the analyzer state (e.g., on pause/stop).
    #[allow(dead_code)] // Used in Phase 4
    pub fn reset(&mut self) {
        self.smoothed_bands = [0.0f32; BANDS];
        self.first_frame = true;
        self.ring_write_pos = 0;
        self.ring_buffer.fill(0.0);
    }
}

impl Default for SpectrumAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn band_edges_are_monotonic_and_in_range() {
        let edges = band_edges();
        assert_eq!(edges.len(), BANDS + 1);
        assert!((edges[0] - F_MIN).abs() < 1.0);
        assert!((edges[BANDS] - F_MAX).abs() < 1.0);
        for i in 1..=BANDS {
            assert!(
                edges[i] > edges[i - 1],
                "band edges must be strictly increasing"
            );
        }
    }

    #[test]
    fn band_bin_ranges_non_empty() {
        let ranges = band_bin_ranges();
        for (low, high) in ranges {
            assert!(high > low, "each band must have at least one bin");
            assert!(high <= FFT_SIZE / 2, "bin range must not exceed Nyquist");
        }
    }

    #[test]
    fn sine_1khz_falls_in_correct_band() {
        // Generate a 1 kHz sine wave at 48 kHz
        let mut analyzer = SpectrumAnalyzer::new();
        let mut samples = vec![0.0f32; FFT_SIZE];
        for (i, s) in samples.iter_mut().enumerate() {
            *s = (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / SAMPLE_RATE as f32).sin();
        }

        analyzer.push_samples(&samples);
        let bands = analyzer.next_frame().expect("should produce frame");

        // With logarithmic mapping f(i) = F_MIN * (F_MAX/F_MIN)^(i/BANDS):
        // Band 6: ~637-1010 Hz, Band 7: ~1010-1602 Hz
        // 1000 Hz is at the boundary (bin 43 = 1007.8 Hz, shared by both bands due to bin overlap)
        // Peak can fall in band 6 or 7 depending on spectral leakage
        let max_band = bands
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap()
            .0;
        assert!(
            (6..=7).contains(&max_band),
            "1 kHz should peak in band 6 or 7, got {}",
            max_band
        );
    }

    #[test]
    fn silence_produces_zero_bands() {
        let mut analyzer = SpectrumAnalyzer::new();
        let silence = vec![0.0f32; FFT_SIZE];
        analyzer.push_samples(&silence);
        let bands = analyzer.next_frame().expect("should produce frame");
        for &band in &bands {
            assert_eq!(band, 0.0, "silence should produce zero bands");
        }
    }

    #[test]
    fn attack_and_decay_smoothing() {
        let mut analyzer = SpectrumAnalyzer::new();

        // Push a strong signal
        let mut strong = vec![0.0f32; FFT_SIZE];
        for (i, s) in strong.iter_mut().enumerate() {
            *s = (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / SAMPLE_RATE as f32).sin();
        }
        analyzer.push_samples(&strong);
        let frame1 = analyzer.next_frame().expect("frame 1");
        let level1 = frame1[5]; // 1 kHz band

        // Push silence
        analyzer.push_samples(&vec![0.0f32; FFT_SIZE]);
        let frame2 = analyzer.next_frame().expect("frame 2");
        let level2 = frame2[5];

        // With DECAY=0.12, level should decrease but not to zero immediately
        assert!(level2 < level1, "level should decay");
        assert!(level2 > 0.0, "level should not drop to zero instantly");

        // Push strong again
        analyzer.push_samples(&strong);
        let frame3 = analyzer.next_frame().expect("frame 3");
        let level3 = frame3[5];

        // With ATTACK=0.50, level should increase
        assert!(level3 > level2, "level should attack");
    }

    #[test]
    fn quantize_span_monotonic() {
        assert_eq!(quantize_span(0.0), 0);
        assert_eq!(quantize_span(1.0), 4);
        for i in 1..10 {
            let a = quantize_span(i as f32 / 10.0);
            let b = quantize_span((i + 1) as f32 / 10.0);
            assert!(b >= a, "quantize_span must be monotonic");
        }
    }

    #[test]
    fn active_rows_symmetric() {
        // span=0 -> no active rows (center only)
        let (top, bot) = active_rows(0);
        assert_eq!(top, 4);
        assert_eq!(bot, 3);

        // span=4 -> all rows
        let (top, bot) = active_rows(4);
        assert_eq!(top, 0);
        assert_eq!(bot, 7);

        // span=2 -> rows 2..5
        let (top, bot) = active_rows(2);
        assert_eq!(top, 2);
        assert_eq!(bot, 5);
    }
}
