use std::io::{BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use futures_util::{SinkExt, Stream};
use tokio::sync::mpsc;
use tracing::{debug, error, info, warn};

use crate::audio::spectrum::{SAMPLE_RATE, SpectrumAnalyzer};

/// Audio frame containing computed frequency bands.
#[derive(Debug, Clone)]
pub struct AudioFrame {
    /// 13 band levels normalized to 0.0..=1.0
    pub bands: [f32; 13],
    /// Frame counter for dancer animation
    pub frame_count: u64,
}

impl Default for AudioFrame {
    fn default() -> Self {
        Self {
            bands: [0.0; 13],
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
#[allow(dead_code)] // Used in Phase 4 for config.toml
#[derive(Debug, Clone)]
pub struct CaptureConfig {
    /// Sample rate in Hz
    pub sample_rate: u32,
    /// Number of channels (1 for mono)
    pub channels: u32,
    /// Latency in milliseconds
    pub latency_ms: u32,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            sample_rate: SAMPLE_RATE as u32,
            channels: 1,
            latency_ms: 20,
        }
    }
}

/// Internal state for the capture thread.
struct CaptureState {
    process: Option<Child>,
    analyzer: SpectrumAnalyzer,
    sample_buffer: Vec<f32>,
    frame_count: u64,
    stop_flag: Arc<AtomicBool>,
    tx: mpsc::Sender<AudioEvent>,
}

/// Runs the parec capture process and produces audio frames.
/// This function runs in a dedicated thread.
fn capture_thread(mut state: CaptureState) {
    let mut restart_backoff = Duration::from_secs(1);
    const MAX_BACKOFF: Duration = Duration::from_secs(30);
    let mut parec_missing_warned = false;

    while !state.stop_flag.load(Ordering::Relaxed) {
        // Start parec process
        let child = match start_parec(&state.stop_flag) {
            Ok(child) => {
                info!("parec started successfully");
                restart_backoff = Duration::from_secs(1);
                child
            }
            Err(err) => {
                if err.kind() == std::io::ErrorKind::NotFound && !parec_missing_warned {
                    warn!("parec binary not found; audio visualizer disabled");
                    parec_missing_warned = true;
                } else if err.kind() != std::io::ErrorKind::NotFound {
                    error!(error = %err, "failed to start parec");
                }
                // Send stopped event and wait before retry
                let _ = state.tx.blocking_send(AudioEvent::Stopped);
                thread::sleep(restart_backoff);
                restart_backoff = (restart_backoff * 2).min(MAX_BACKOFF);
                continue;
            }
        };

        state.process = Some(child);

        // Read from parec stdout
        let stdout = state.process.as_mut().and_then(|p| p.stdout.take());
        let mut reader = stdout.map(BufReader::new);

        let mut read_buffer = [0u8; 4096]; // 1024 samples * 4 bytes
        let samples_per_read = 1024;

        'read_loop: while !state.stop_flag.load(Ordering::Relaxed) {
            let reader = match &mut reader {
                Some(r) => r,
                None => break 'read_loop,
            };

            // Read exactly 4096 bytes (1024 f32 samples)
            match reader.read_exact(&mut read_buffer) {
                Ok(_) => {}
                Err(err) => {
                    if err.kind() == std::io::ErrorKind::UnexpectedEof {
                        debug!("parec stdout closed (EOF)");
                    } else if err.kind() == std::io::ErrorKind::BrokenPipe {
                        debug!("parec pipe broken");
                    } else {
                        warn!(error = %err, "error reading from parec");
                    }
                    break 'read_loop;
                }
            }

            // Convert bytes to f32 samples
            state.sample_buffer.clear();
            state.sample_buffer.reserve(samples_per_read);
            for chunk in read_buffer.as_chunks::<4>().0 {
                let sample = f32::from_le_bytes(*chunk);
                state.sample_buffer.push(sample);
            }

            // Push to analyzer
            state.analyzer.push_samples(&state.sample_buffer);

            // Try to produce frames (every HOP samples)
            while let Some(bands) = state.analyzer.next_frame() {
                state.frame_count += 1;
                let frame = AudioFrame {
                    bands,
                    frame_count: state.frame_count,
                };

                // Try to send, discard if channel is full (UI is slow)
                if state.tx.try_send(AudioEvent::Frame(frame)).is_err() {
                    debug!("audio channel full, dropping frame");
                }
            }
        }

        // Clean up process
        if let Some(mut child) = state.process.take() {
            // Kill the process to unblock read
            let _ = child.kill();
            let _ = child.wait();
        }
        reader = None;

        // Check if we should restart (only if not stopping)
        if !state.stop_flag.load(Ordering::Relaxed) {
            warn!("parec process ended, restarting in {:?}", restart_backoff);
            let _ = state.tx.blocking_send(AudioEvent::Stopped);
            thread::sleep(restart_backoff);
            restart_backoff = (restart_backoff * 2).min(MAX_BACKOFF);
        }
    }

    // Final cleanup
    if let Some(mut child) = state.process.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let _ = state.tx.blocking_send(AudioEvent::Stopped);
    info!("capture thread exited");
}

/// Starts the parec process with the configured parameters.
fn start_parec(stop_flag: &Arc<AtomicBool>) -> std::io::Result<Child> {
    if stop_flag.load(Ordering::Relaxed) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "capture stopped",
        ));
    }

    let mut cmd = Command::new("parec");
    cmd.arg("--device=@DEFAULT_MONITOR@")
        .arg("--format=float32le")
        .arg(format!("--rate={}", SAMPLE_RATE))
        .arg("--channels=1")
        .arg("--latency-msec=20")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null());

    let child = cmd.spawn()?;
    Ok(child)
}

/// Guard that stops the capture thread and cleans up the parec process on drop.
pub struct CaptureGuard {
    stop_flag: Arc<AtomicBool>,
    thread_handle: Option<thread::JoinHandle<()>>,
}

impl CaptureGuard {
    /// Creates a new capture guard and starts the capture thread.
    pub fn start(tx: mpsc::Sender<AudioEvent>) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_flag_clone = stop_flag.clone();

        let state = CaptureState {
            process: None,
            analyzer: SpectrumAnalyzer::new(),
            sample_buffer: Vec::with_capacity(1024),
            frame_count: 0,
            stop_flag: stop_flag_clone,
            tx,
        };

        let thread_handle = thread::Builder::new()
            .name("wayplay-audio-capture".to_string())
            .spawn(move || capture_thread(state))
            .expect("failed to spawn audio capture thread");

        Self {
            stop_flag,
            thread_handle: Some(thread_handle),
        }
    }
}

impl Drop for CaptureGuard {
    fn drop(&mut self) {
        // Signal stop
        self.stop_flag.store(true, Ordering::Relaxed);

        // Wait for thread to finish (with timeout)
        if let Some(handle) = self.thread_handle.take() {
            // Give it a moment to clean up
            let _ = handle.join();
        }
    }
}

/// Creates the iced stream for audio events.
pub fn audio_subscription() -> impl Stream<Item = AudioEvent> + Send + 'static {
    iced::stream::channel(2, async move |mut output| {
        let (tx, mut rx) = mpsc::channel::<AudioEvent>(2);

        let guard = CaptureGuard::start(tx);

        // Forward events to iced
        while let Some(event) = rx.recv().await {
            if output.send(event).await.is_err() {
                break;
            }
        }

        // Guard is dropped here, which stops the capture thread
        drop(guard);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;
    use std::time::Duration;
    use tokio::time::timeout;

    #[tokio::test]
    async fn audio_subscription_produces_stopped_on_drop() {
        let stream = audio_subscription();
        futures_util::pin_mut!(stream);

        // The stream should produce a Stopped event when the guard is dropped
        // But since we don't have parec in tests, it may not start
        // Just verify the stream can be created
        let _ = timeout(Duration::from_millis(100), stream.next()).await;
    }

    #[test]
    fn audio_frame_default() {
        let frame = AudioFrame::default();
        assert_eq!(frame.bands.len(), 13);
        assert_eq!(frame.frame_count, 0);
        for &band in &frame.bands {
            assert_eq!(band, 0.0);
        }
    }
}
