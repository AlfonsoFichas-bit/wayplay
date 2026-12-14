use std::io::{BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, Stream};
use tokio::sync::mpsc;
use tracing::{debug, error, info, warn};

use crate::audio::spectrum::{SAMPLE_RATE, SpectrumAnalyzer, SpectrumConfig};

const SAMPLES_PER_READ: usize = 1024;
const BYTES_PER_READ: usize = SAMPLES_PER_READ * std::mem::size_of::<f32>();
const INITIAL_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(30);

/// Audio frame containing computed frequency bands and peak-hold levels.
#[derive(Debug, Clone)]
pub struct AudioFrame {
    /// Band levels normalized to 0.0..=1.0.
    pub bands: Vec<f32>,
    /// Peak-hold levels normalized to 0.0..=1.0.
    pub peaks: Vec<f32>,
    /// Frame counter for dancer animation (advances at the configured FPS).
    pub frame_count: u64,
}

impl Default for AudioFrame {
    fn default() -> Self {
        let count = SpectrumConfig::default().bands;
        Self {
            bands: vec![0.0; count],
            peaks: vec![0.0; count],
            frame_count: 0,
        }
    }
}

/// Events from the audio capture system.
#[derive(Debug, Clone)]
pub enum AudioEvent {
    /// New audio frame with band data
    Frame(AudioFrame),
    /// Capture stopped (paused, stopped, or error)
    Stopped,
}

/// Configuration for the audio capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CaptureConfig {
    /// Sample rate in Hz
    pub sample_rate: u32,
    /// Number of channels (1 for mono)
    pub channels: u32,
    /// Latency in milliseconds
    pub latency_ms: u32,
    /// Visualizer frame rate cap
    pub fps: u32,
    /// Spectrum analysis parameters
    pub spectrum: SpectrumConfig,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            sample_rate: SAMPLE_RATE as u32,
            channels: 1,
            latency_ms: 20,
            fps: 30,
            spectrum: SpectrumConfig::default(),
        }
    }
}

impl CaptureConfig {
    fn frame_interval(self) -> Duration {
        Duration::from_millis(1000 / u64::from(self.fps.max(1)))
    }
}

/// Shared lifecycle state so `Drop` can kill `parec` and interrupt backoff immediately.
struct CaptureControl {
    stopped: AtomicBool,
    backoff_lock: Mutex<bool>,
    backoff_cv: Condvar,
    child: Mutex<Option<Child>>,
}

impl CaptureControl {
    fn new() -> Self {
        Self {
            stopped: AtomicBool::new(false),
            backoff_lock: Mutex::new(false),
            backoff_cv: Condvar::new(),
            child: Mutex::new(None),
        }
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// Signals shutdown, wakes any backoff wait, and sends SIGKILL to `parec`.
    fn request_stop(&self) {
        self.stopped.store(true, Ordering::Release);

        {
            let mut stop_flag = self
                .backoff_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *stop_flag = true;
            self.backoff_cv.notify_all();
        }

        let mut slot = self
            .child
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(child) = slot.as_mut() {
            let _ = child.kill();
        }
    }

    /// Sleeps up to `duration`, returning `false` immediately if stop is requested.
    fn wait_backoff(&self, duration: Duration) -> bool {
        let guard = self
            .backoff_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (guard, _) = self
            .backoff_cv
            .wait_timeout_while(guard, duration, |stopped| !*stopped)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        !*guard && !self.is_stopped()
    }

    /// Kills and reaps the active `parec` child process if present.
    fn cleanup_child(&self) {
        let child = {
            let mut slot = self
                .child
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            slot.take()
        };
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Internal state for the capture worker thread.
struct CaptureState {
    analyzer: SpectrumAnalyzer,
    sample_buffer: Vec<f32>,
    frame_count: u64,
    min_frame_interval: Duration,
    config: CaptureConfig,
    control: Arc<CaptureControl>,
    tx: mpsc::Sender<AudioEvent>,
}

/// Runs the `parec` capture process and publishes smoothed spectrum frames.
fn capture_thread(mut state: CaptureState) {
    let mut restart_backoff = INITIAL_BACKOFF;
    let mut parec_missing_warned = false;

    while !state.control.is_stopped() {
        let mut child = match start_parec(&state.control, state.config) {
            Ok(child) => {
                info!("parec started successfully");
                restart_backoff = INITIAL_BACKOFF;
                child
            }
            Err(err) => {
                if state.control.is_stopped() {
                    break;
                }
                if err.kind() == std::io::ErrorKind::NotFound && !parec_missing_warned {
                    warn!("parec binary not found; audio visualizer disabled");
                    parec_missing_warned = true;
                } else if err.kind() != std::io::ErrorKind::NotFound {
                    error!(error = %err, "failed to start parec");
                }
                let _ = state.tx.try_send(AudioEvent::Stopped);
                if !state.control.wait_backoff(restart_backoff) {
                    break;
                }
                restart_backoff = (restart_backoff * 2).min(MAX_BACKOFF);
                continue;
            }
        };

        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            if !state.control.wait_backoff(restart_backoff) {
                break;
            }
            restart_backoff = (restart_backoff * 2).min(MAX_BACKOFF);
            continue;
        };

        // Store the child under the lock while re-checking `is_stopped` so no
        // spawned process can escape `request_stop`.
        {
            let mut slot = state
                .control
                .child
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if state.control.is_stopped() {
                drop(slot);
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            *slot = Some(child);
        }

        let mut reader = BufReader::new(stdout);
        let mut read_buffer = [0u8; BYTES_PER_READ];
        let mut last_emit: Option<Instant> = None;

        while !state.control.is_stopped() {
            if let Err(err) = reader.read_exact(&mut read_buffer) {
                if !state.control.is_stopped() {
                    match err.kind() {
                        std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::BrokenPipe => {
                            debug!(error = %err, "parec stdout closed");
                        }
                        _ => {
                            warn!(error = %err, "error reading from parec");
                        }
                    }
                }
                break;
            }

            state.sample_buffer.clear();
            for chunk in read_buffer.as_chunks::<4>().0 {
                let sample = f32::from_le_bytes(*chunk);
                state.sample_buffer.push(sample);
            }

            state.analyzer.push_samples(&state.sample_buffer);

            while let Some(bands) = state.analyzer.next_frame() {
                let now = Instant::now();
                let should_emit = last_emit.is_none_or(|prev| {
                    now.saturating_duration_since(prev) >= state.min_frame_interval
                });

                if should_emit {
                    last_emit = Some(now);
                    state.frame_count = state.frame_count.wrapping_add(1);
                    let frame = AudioFrame {
                        bands,
                        peaks: state.analyzer.peaks().to_vec(),
                        frame_count: state.frame_count,
                    };

                    if state.tx.try_send(AudioEvent::Frame(frame)).is_err() {
                        debug!("audio channel full or closed, dropping frame");
                    }
                }
            }
        }

        drop(reader);
        state.control.cleanup_child();
        state.analyzer.reset();

        if !state.control.is_stopped() {
            warn!("parec process ended, restarting in {:?}", restart_backoff);
            let _ = state.tx.try_send(AudioEvent::Stopped);
            if !state.control.wait_backoff(restart_backoff) {
                break;
            }
            restart_backoff = (restart_backoff * 2).min(MAX_BACKOFF);
        }
    }

    state.control.cleanup_child();
    let _ = state.tx.try_send(AudioEvent::Stopped);
    info!("capture thread exited");
}

/// Starts the `parec` process attached to `@DEFAULT_MONITOR@`.
fn start_parec(control: &CaptureControl, config: CaptureConfig) -> std::io::Result<Child> {
    if control.is_stopped() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "capture stopped",
        ));
    }

    let mut cmd = Command::new("parec");
    cmd.arg("--device=@DEFAULT_MONITOR@")
        .arg("--format=float32le")
        .arg(format!("--rate={}", config.sample_rate))
        .arg(format!("--channels={}", config.channels))
        .arg(format!("--latency-msec={}", config.latency_ms))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null());

    cmd.spawn()
}

/// RAII guard that stops the capture thread and kills `parec` on drop.
pub struct CaptureGuard {
    control: Arc<CaptureControl>,
    thread_handle: Option<thread::JoinHandle<()>>,
}

impl CaptureGuard {
    /// Creates a new capture guard and spawns the dedicated worker thread.
    pub fn start(tx: mpsc::Sender<AudioEvent>, config: CaptureConfig) -> Self {
        let control = Arc::new(CaptureControl::new());
        let state = CaptureState {
            analyzer: SpectrumAnalyzer::new(config.spectrum),
            sample_buffer: Vec::with_capacity(SAMPLES_PER_READ),
            frame_count: 0,
            min_frame_interval: config.frame_interval(),
            config,
            control: Arc::clone(&control),
            tx,
        };

        let thread_handle = match thread::Builder::new()
            .name(String::from("wayplay-audio-capture"))
            .spawn(move || capture_thread(state))
        {
            Ok(handle) => Some(handle),
            Err(err) => {
                error!(error = %err, "failed to spawn audio capture thread");
                None
            }
        };

        Self {
            control,
            thread_handle,
        }
    }
}

impl Drop for CaptureGuard {
    fn drop(&mut self) {
        // Kill `parec` and wake any backoff wait immediately so the capture
        // thread unblocks `read_exact` / `wait_backoff` right away.
        self.control.request_stop();

        if let Some(handle) = self.thread_handle.take() {
            // Reap the worker off the UI thread so iced never stalls on join.
            let _ = thread::Builder::new()
                .name(String::from("wayplay-audio-reap"))
                .spawn(move || {
                    let _ = handle.join();
                });
        }
    }
}

/// Creates the iced subscription stream for audio visualizer events.
pub fn audio_subscription(
    config: CaptureConfig,
) -> impl Stream<Item = AudioEvent> + Send + 'static {
    iced::stream::channel(2, async move |mut output| {
        let (tx, mut rx) = mpsc::channel::<AudioEvent>(2);
        let guard = CaptureGuard::start(tx, config);

        while let Some(event) = rx.recv().await {
            if output.send(event).await.is_err() {
                break;
            }
        }

        drop(guard);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;
    use tokio::time::timeout;

    #[tokio::test]
    async fn audio_subscription_cancels_cleanly_on_drop() {
        let stream = audio_subscription(CaptureConfig::default());
        futures_util::pin_mut!(stream);
        let _ = timeout(Duration::from_millis(80), stream.next()).await;
    }

    #[test]
    fn backoff_wakes_immediately_on_stop() {
        let control = Arc::new(CaptureControl::new());
        let control_bg = Arc::clone(&control);

        let start = Instant::now();
        let waiter = thread::spawn(move || control_bg.wait_backoff(Duration::from_secs(10)));

        thread::sleep(Duration::from_millis(20));
        control.request_stop();

        let should_continue = waiter.join().expect("waiter thread panicked");
        assert!(!should_continue);
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn audio_frame_default() {
        let frame = AudioFrame::default();
        assert_eq!(frame.bands.len(), SpectrumConfig::default().bands);
        assert_eq!(frame.peaks.len(), SpectrumConfig::default().bands);
        assert_eq!(frame.frame_count, 0);
        for (&band, &peak) in frame.bands.iter().zip(&frame.peaks) {
            assert_eq!(band, 0.0);
            assert_eq!(peak, 0.0);
        }
    }

    #[test]
    fn frame_interval_respects_fps() {
        let config = CaptureConfig {
            fps: 60,
            ..CaptureConfig::default()
        };
        assert_eq!(config.frame_interval(), Duration::from_millis(16));
    }
}
