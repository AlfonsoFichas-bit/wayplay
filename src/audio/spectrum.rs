use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex};

/// Default sample rate in Hz.
pub const SAMPLE_RATE: usize = 48_000;

/// FFT size (must be a power of 2).
pub const FFT_SIZE: usize = 2048;

/// Hop size between FFT windows.
pub const HOP: usize = 1024;

/// Ring buffer capacity in samples (tolerates capture jitter).
const RING_SIZE: usize = FFT_SIZE * 2;

/// Default number of frequency bands (columns in the VFD matrix).
pub const DEFAULT_BANDS: usize = 13;

/// Default number of rows in the VFD matrix (symmetric around center).
pub const DEFAULT_ROWS: usize = 8;

/// Default minimum frequency for the lowest band.
pub const F_MIN: f32 = 40.0;

/// Default maximum frequency for the highest band.
pub const F_MAX: f32 = 16_000.0;

/// Attack coefficient for smoothing (0.0 to 1.0).
pub const ATTACK: f32 = 0.50;

/// Decay coefficient for smoothing (0.0 to 1.0).
pub const DECAY: f32 = 0.12;

/// Number of FFT frames a peak cap holds before falling.
pub const PEAK_HOLD_FRAMES: u8 = 8;

/// Amount a peak cap drops per frame once its hold timer expires.
pub const PEAK_FALL_RATE: f32 = 0.04;

/// Fixed dBFS range for normalization: -70 dB to -10 dB.
const DB_MIN: f32 = -70.0;
const DB_MAX: f32 = -10.0;

/// Runtime spectrum parameters resolved from `config.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SpectrumConfig {
    pub bands: usize,
    pub rows: usize,
    pub min_hz: u32,
    pub max_hz: u32,
}

impl Default for SpectrumConfig {
    fn default() -> Self {
        Self {
            bands: DEFAULT_BANDS,
            rows: DEFAULT_ROWS,
            min_hz: F_MIN as u32,
            max_hz: F_MAX as u32,
        }
    }
}

impl SpectrumConfig {
    pub fn min_hz_f32(self) -> f32 {
        self.min_hz as f32
    }

    pub fn max_hz_f32(self) -> f32 {
        self.max_hz as f32
    }
}

/// Precomputed Hann window for `FFT_SIZE`.
pub fn hann_window() -> [f32; FFT_SIZE] {
    let mut window = [0.0f32; FFT_SIZE];
    for (n, w) in window.iter_mut().enumerate() {
        *w = 0.5 * (1.0 - (2.0 * std::f32::consts::PI * n as f32 / (FFT_SIZE - 1) as f32).cos());
    }
    window
}

/// Precomputed band edge frequencies (Hz) for `bands` logarithmic bands.
pub fn band_edges(bands: usize, min_hz: f32, max_hz: f32) -> Vec<f32> {
    let bands = bands.max(1);
    let mut edges = Vec::with_capacity(bands + 1);
    for i in 0..=bands {
        edges.push(min_hz * (max_hz / min_hz).powf(i as f32 / bands as f32));
    }
    edges
}

/// Precomputed FFT bin indices for each band.
pub fn band_bin_ranges(bands: usize, min_hz: f32, max_hz: f32) -> Vec<(usize, usize)> {
    let edges = band_edges(bands, min_hz, max_hz);
    let bin_width = SAMPLE_RATE as f32 / FFT_SIZE as f32;
    let mut ranges = Vec::with_capacity(bands.max(1));

    for i in 0..bands.max(1) {
        let f_low = edges[i];
        let f_high = edges[i + 1];
        let bin_low = (f_low / bin_width).floor() as usize;
        let bin_high = (f_high / bin_width).ceil() as usize;
        // Ensure at least one bin per band and clamp strictly below Nyquist
        let bin_low = bin_low.min(FFT_SIZE / 2 - 1);
        let bin_high = (bin_high.max(bin_low + 1)).min(FFT_SIZE / 2);
        ranges.push((bin_low, bin_high));
    }
    ranges
}

/// Quantizes a normalized level (0.0 to 1.0) to a symmetric span of rows.
/// Returns the half-span (number of rows from center in each direction).
pub fn quantize_span(level: f32, rows: usize) -> usize {
    let half = rows.max(2) / 2;
    (level.clamp(0.0, 1.0) * half as f32).round() as usize
}

/// Computes the active row range for a given half-span.
/// Center rows are the two middle rows, so span=0 gives an empty range
/// and a full span covers the whole matrix.
pub fn active_rows(span: usize, rows: usize) -> (usize, usize) {
    let rows = rows.max(2);
    let top = (rows / 2).saturating_sub(span);
    let bottom = ((rows - 1) / 2 + span).min(rows - 1);
    (top, bottom)
}

/// Audio spectrum analyzer with FFT, band extraction, smoothing, and hop tracking.
pub struct SpectrumAnalyzer {
    fft: Arc<dyn Fft<f32>>,
    window: [f32; FFT_SIZE],
    band_ranges: Vec<(usize, usize)>,
    fft_buffer: Vec<Complex<f32>>,
    ring_buffer: Vec<f32>,
    ring_write_pos: usize,
    total_samples: usize,
    hop_accum: usize,
    smoothed_bands: Vec<f32>,
    peak_levels: Vec<f32>,
    peak_hold_counters: Vec<u8>,
    first_frame: bool,
}

impl SpectrumAnalyzer {
    /// Creates a new spectrum analyzer with a pre-planned forward FFT.
    pub fn new(config: SpectrumConfig) -> Self {
        let mut planner = FftPlanner::new();
        let fft = planner.plan_fft_forward(FFT_SIZE);
        let bands = config.bands.max(1);

        Self {
            fft,
            window: hann_window(),
            band_ranges: band_bin_ranges(bands, config.min_hz_f32(), config.max_hz_f32()),
            fft_buffer: vec![Complex::new(0.0, 0.0); FFT_SIZE],
            ring_buffer: vec![0.0f32; RING_SIZE],
            ring_write_pos: 0,
            total_samples: 0,
            hop_accum: 0,
            smoothed_bands: vec![0.0f32; bands],
            peak_levels: vec![0.0f32; bands],
            peak_hold_counters: vec![0; bands],
            first_frame: true,
        }
    }

    /// Pushes new audio samples into the ring buffer.
    /// Returns `true` if a full `FFT_SIZE` window and at least `HOP` new samples are ready.
    pub fn push_samples(&mut self, samples: &[f32]) -> bool {
        let ring_len = self.ring_buffer.len();
        for &sample in samples {
            self.ring_buffer[self.ring_write_pos] = sample;
            self.ring_write_pos = (self.ring_write_pos + 1) % ring_len;
        }
        self.total_samples = self.total_samples.saturating_add(samples.len());
        self.hop_accum = self.hop_accum.saturating_add(samples.len());

        self.total_samples >= FFT_SIZE && self.hop_accum >= HOP
    }

    /// Computes the next FFT frame over the latest `FFT_SIZE` samples when `HOP` is reached.
    /// Returns `None` until enough new samples arrive.
    pub fn next_frame(&mut self) -> Option<Vec<f32>> {
        if self.total_samples < FFT_SIZE || self.hop_accum < HOP {
            return None;
        }
        // Latest window wins if more than one hop arrived at once; keep remainder < HOP.
        self.hop_accum %= HOP;

        let ring_len = self.ring_buffer.len();
        let start = (self.ring_write_pos + ring_len - FFT_SIZE) % ring_len;

        if start + FFT_SIZE <= ring_len {
            for (i, c) in self.fft_buffer[..FFT_SIZE].iter_mut().enumerate() {
                c.re = self.ring_buffer[start + i] * self.window[i];
                c.im = 0.0;
            }
        } else {
            let first_part = ring_len - start;
            for (i, c) in self.fft_buffer[..first_part].iter_mut().enumerate() {
                c.re = self.ring_buffer[start + i] * self.window[i];
                c.im = 0.0;
            }
            for (i, c) in self.fft_buffer[first_part..FFT_SIZE].iter_mut().enumerate() {
                c.re = self.ring_buffer[i] * self.window[first_part + i];
                c.im = 0.0;
            }
        }

        self.fft.process(&mut self.fft_buffer);

        let inv_n = 1.0 / FFT_SIZE as f32;
        let mut bands = vec![0.0f32; self.band_ranges.len()];
        for (band_out, &(bin_low, bin_high)) in bands.iter_mut().zip(&self.band_ranges) {
            let mut max_mag = 0.0f32;
            for c in &self.fft_buffer[bin_low..bin_high] {
                let mag = c.norm() * inv_n;
                if mag > max_mag {
                    max_mag = mag;
                }
            }
            let db = if max_mag > 0.0 {
                20.0 * max_mag.log10()
            } else {
                DB_MIN
            };
            *band_out = ((db - DB_MIN) / (DB_MAX - DB_MIN)).clamp(0.0, 1.0);
        }

        if self.first_frame {
            self.smoothed_bands.copy_from_slice(&bands);
            self.peak_levels.copy_from_slice(&bands);
            self.peak_hold_counters.fill(PEAK_HOLD_FRAMES);
            self.first_frame = false;
        } else {
            for ((current, &target), (peak, hold)) in
                self.smoothed_bands.iter_mut().zip(&bands).zip(
                    self.peak_levels
                        .iter_mut()
                        .zip(&mut self.peak_hold_counters),
                )
            {
                if target > *current {
                    *current += ATTACK * (target - *current);
                } else {
                    *current -= DECAY * (*current - target);
                }

                if *current >= *peak {
                    *peak = *current;
                    *hold = PEAK_HOLD_FRAMES;
                } else if *hold > 0 {
                    *hold -= 1;
                } else {
                    *peak = (*peak - PEAK_FALL_RATE).max(*current).max(0.0);
                }
            }
        }

        Some(self.smoothed_bands.clone())
    }

    /// Returns the current peak-hold levels (0.0..=1.0) for each band.
    pub fn peaks(&self) -> &[f32] {
        &self.peak_levels
    }

    /// Resets the analyzer state (e.g., on pause/stop).
    pub fn reset(&mut self) {
        self.smoothed_bands.fill(0.0);
        self.peak_levels.fill(0.0);
        self.peak_hold_counters.fill(0);
        self.first_frame = true;
        self.ring_write_pos = 0;
        self.total_samples = 0;
        self.hop_accum = 0;
        self.ring_buffer.fill(0.0);
    }
}

impl Default for SpectrumAnalyzer {
    fn default() -> Self {
        Self::new(SpectrumConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn band_edges_are_monotonic_and_in_range() {
        let config = SpectrumConfig::default();
        let edges = band_edges(config.bands, config.min_hz_f32(), config.max_hz_f32());
        assert_eq!(edges.len(), config.bands + 1);
        assert!((edges[0] - F_MIN).abs() < 1.0);
        assert!((edges[config.bands] - F_MAX).abs() < 1.0);
        for i in 1..=config.bands {
            assert!(
                edges[i] > edges[i - 1],
                "band edges must be strictly increasing"
            );
        }
    }

    #[test]
    fn band_bin_ranges_non_empty() {
        let config = SpectrumConfig::default();
        let ranges = band_bin_ranges(config.bands, config.min_hz_f32(), config.max_hz_f32());
        for (low, high) in ranges {
            assert!(high > low, "each band must have at least one bin");
            assert!(high <= FFT_SIZE / 2, "bin range must not exceed Nyquist");
        }
    }

    #[test]
    fn sine_1khz_falls_in_correct_band() {
        let mut analyzer = SpectrumAnalyzer::new(SpectrumConfig::default());
        let mut samples = vec![0.0f32; FFT_SIZE];
        for (i, s) in samples.iter_mut().enumerate() {
            *s = (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / SAMPLE_RATE as f32).sin();
        }

        assert!(analyzer.push_samples(&samples));
        let bands = analyzer.next_frame().expect("should produce frame");

        // 1 kHz sits on the boundary between band 6 (~635-1007 Hz) and band 7 (~1007-1597 Hz).
        let max_band = bands
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap()
            .0;
        assert!(
            (6..=7).contains(&max_band),
            "1 kHz should peak in band 6 or 7, got {max_band}"
        );
    }

    #[test]
    fn silence_produces_zero_bands() {
        let mut analyzer = SpectrumAnalyzer::new(SpectrumConfig::default());
        let silence = vec![0.0f32; FFT_SIZE];
        analyzer.push_samples(&silence);
        let bands = analyzer.next_frame().expect("should produce frame");
        for &band in &bands {
            assert_eq!(band, 0.0, "silence should produce zero bands");
        }
    }

    #[test]
    fn attack_and_decay_smoothing() {
        let mut analyzer = SpectrumAnalyzer::new(SpectrumConfig::default());

        let mut strong = vec![0.0f32; FFT_SIZE];
        for (i, s) in strong.iter_mut().enumerate() {
            *s = (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / SAMPLE_RATE as f32).sin();
        }
        analyzer.push_samples(&strong);
        let frame1 = analyzer.next_frame().expect("frame 1");
        let peak_band = 7; // 1 kHz peak band
        let level1 = frame1[peak_band];
        assert!(level1 > 0.8, "initial 1 kHz tone should produce high level");

        // Step down to silence
        analyzer.push_samples(&vec![0.0f32; FFT_SIZE]);
        let frame2 = analyzer.next_frame().expect("frame 2");
        let level2 = frame2[peak_band];

        assert!(level2 < level1, "level should decay");
        assert!(level2 > 0.0, "level should not drop to zero instantly");
        assert!((level2 - level1 * (1.0 - DECAY)).abs() < 1e-4);

        // Step back up to strong signal
        analyzer.push_samples(&strong);
        let frame3 = analyzer.next_frame().expect("frame 3");
        let level3 = frame3[peak_band];

        assert!(level3 > level2, "level should attack");
    }

    #[test]
    fn hop_cadence_prevents_repeated_frames() {
        let mut analyzer = SpectrumAnalyzer::new(SpectrumConfig::default());
        let chunk = vec![0.0f32; HOP];

        // First 1024 samples (< FFT_SIZE): no frame yet
        assert!(!analyzer.push_samples(&chunk));
        assert!(analyzer.next_frame().is_none());

        // Second 1024 samples (reaches 2048): exactly one frame
        assert!(analyzer.push_samples(&chunk));
        assert!(analyzer.next_frame().is_some());
        assert!(analyzer.next_frame().is_none());

        // Third 1024 samples (+HOP): exactly one frame
        assert!(analyzer.push_samples(&chunk));
        assert!(analyzer.next_frame().is_some());
        assert!(analyzer.next_frame().is_none());
    }

    #[test]
    fn quantize_span_monotonic() {
        assert_eq!(quantize_span(0.0, 8), 0);
        assert_eq!(quantize_span(1.0, 8), 4);
        for i in 1..10 {
            let a = quantize_span(i as f32 / 10.0, 8);
            let b = quantize_span((i + 1) as f32 / 10.0, 8);
            assert!(b >= a, "quantize_span must be monotonic");
        }
    }

    #[test]
    fn active_rows_symmetric() {
        let (top, bot) = active_rows(0, 8);
        assert_eq!(top, 4);
        assert_eq!(bot, 3);

        let (top, bot) = active_rows(4, 8);
        assert_eq!(top, 0);
        assert_eq!(bot, 7);

        let (top, bot) = active_rows(2, 8);
        assert_eq!(top, 2);
        assert_eq!(bot, 5);
    }

    #[test]
    fn custom_band_count_is_respected() {
        let config = SpectrumConfig {
            bands: 20,
            rows: 10,
            ..SpectrumConfig::default()
        };
        let mut analyzer = SpectrumAnalyzer::new(config);
        analyzer.push_samples(&vec![0.0f32; FFT_SIZE]);
        let bands = analyzer.next_frame().expect("frame");
        assert_eq!(bands.len(), 20);
        assert_eq!(quantize_span(1.0, 10), 5);
        assert_eq!(active_rows(5, 10), (0, 9));
    }

    #[test]
    fn band_bin_ranges_stay_non_empty_at_nyquist() {
        let ranges = band_bin_ranges(32, 20_000.0, 24_000.0);
        for (low, high) in ranges {
            assert!(high > low, "band range must remain non-empty near Nyquist");
            assert!(high <= FFT_SIZE / 2);
        }
    }

    #[test]
    fn peak_hold_suspends_then_falls_after_hold_window() {
        let mut analyzer = SpectrumAnalyzer::new(SpectrumConfig::default());
        let mut tone = vec![0.0f32; FFT_SIZE];
        for (i, s) in tone.iter_mut().enumerate() {
            *s = (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / SAMPLE_RATE as f32).sin();
        }

        analyzer.push_samples(&tone);
        let initial = analyzer.next_frame().expect("initial frame");
        let peak_band = 7;
        let initial_peak = analyzer.peaks()[peak_band];
        assert!((initial_peak - initial[peak_band]).abs() < 1e-5);
        assert!(initial_peak > 0.8);

        let silence = vec![0.0f32; FFT_SIZE];
        // During the hold window, peak stays pinned while the bar decays.
        for _ in 0..PEAK_HOLD_FRAMES {
            analyzer.push_samples(&silence);
            let _ = analyzer.next_frame();
            assert!((analyzer.peaks()[peak_band] - initial_peak).abs() < 1e-5);
        }

        // On the next frame after hold expires, peak begins falling.
        analyzer.push_samples(&silence);
        let _ = analyzer.next_frame();
        assert!(analyzer.peaks()[peak_band] < initial_peak);

        analyzer.reset();
        assert_eq!(analyzer.peaks()[peak_band], 0.0);
    }
}
