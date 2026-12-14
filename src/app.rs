use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::Local;
use iced::widget::image;
use iced::{Color, Element, Subscription, Task, Theme};
use iced_layershell::{actions::ActionCallback, to_layer_message};
use tracing::{debug, warn};

use crate::artwork::{ArtStyle, load_artwork};
use crate::audio::{AudioEvent, CaptureConfig, audio_subscription};
use crate::config::Config;
use crate::mpris::{
    ControlCommand, MprisConfig, MprisEvent, PlaybackStatus, PlayerSnapshot, ServiceCommand,
    mpris_subscription,
};
use crate::ui::card::{self, CardCaches};
use crate::ui::theme::VfdPalette;

/// Application state managed exclusively by the iced update loop.
pub struct WayplayApp {
    config: Config,
    snapshot: Option<PlayerSnapshot>,
    artwork: Option<image::Handle>,
    requested_art: Option<(String, String)>,
    cache_dir: PathBuf,
    art_style: ArtStyle,
    palette: VfdPalette,
    clock_hhmm: String,
    now: Instant,
    caches: CardCaches,
    /// Current audio bands for the visualizer (0.0..=1.0)
    audio_bands: Vec<f32>,
    /// Frame counter for dancer animation
    dance_frame: u64,
}

impl WayplayApp {
    pub fn new(config: Config) -> Self {
        let palette = config.resolve_palette();
        let bands = config.visualizer_bars;
        Self {
            cache_dir: config.art_cache_dir.clone(),
            art_style: config.art_style,
            config,
            snapshot: None,
            artwork: None,
            requested_art: None,
            palette,
            clock_hhmm: Local::now().format("%H:%M").to_string(),
            now: Instant::now(),
            caches: CardCaches::default(),
            audio_bands: vec![0.0; bands],
            dance_frame: 0,
        }
    }
}

impl Default for WayplayApp {
    fn default() -> Self {
        Self::new(Config::default())
    }
}

#[to_layer_message]
#[derive(Debug, Clone)]
pub enum Message {
    Mpris(MprisEvent),
    ArtworkLoaded {
        track_id: String,
        art_url: String,
        result: Result<image::Handle, String>,
    },
    Tick(Instant),
    Control(ControlCommand),
    CyclePlayer,
    Audio(AudioEvent),
}

pub fn namespace() -> String {
    String::from("wayplay")
}

pub fn style(state: &WayplayApp, _theme: &Theme) -> iced::theme::Style {
    iced::theme::Style {
        background_color: Color::TRANSPARENT,
        text_color: state.palette.cyan,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct RegionConfig {
    enabled: bool,
    width: u32,
    height: u32,
}

fn region_subscription(config: RegionConfig) -> impl futures_util::Stream<Item = Message> + Send {
    iced::stream::channel(1, async move |mut out| {
        use futures_util::SinkExt;
        let _ = out
            .send(Message::SetInputRegion(ActionCallback::new(
                move |region| {
                    if config.enabled {
                        region.add(0, config.height as i32 - 46, config.width as i32, 46);
                    }
                },
            )))
            .await;
    })
}

type BoxStream<T> = std::pin::Pin<Box<dyn futures_util::Stream<Item = T> + Send>>;

fn boxed_region_stream(config: &RegionConfig) -> BoxStream<Message> {
    Box::pin(region_subscription(config.clone()))
}

fn boxed_mpris_stream(config: &MprisConfig) -> BoxStream<MprisEvent> {
    Box::pin(mpris_subscription(config.clone()))
}

fn boxed_audio_stream(config: &CaptureConfig) -> BoxStream<AudioEvent> {
    Box::pin(audio_subscription(*config))
}

fn is_hidden(state: &WayplayApp) -> bool {
    state.config.hide_on_pause
        && state
            .snapshot
            .as_ref()
            .is_some_and(|s| s.status == PlaybackStatus::Paused)
}

pub fn subscription(state: &WayplayApp) -> Subscription<Message> {
    let mpris = Subscription::run_with(
        MprisConfig {
            poll_position_ms: state.config.poll_position_ms,
            preferred_player: state.config.player.clone(),
        },
        boxed_mpris_stream,
    )
    .map(Message::Mpris);

    let tick_period = if state
        .snapshot
        .as_ref()
        .is_some_and(|s| s.status == PlaybackStatus::Playing)
    {
        Duration::from_secs(1)
    } else {
        Duration::from_secs(15)
    };
    let ticker = iced::time::every(tick_period).map(Message::Tick);

    // Audio subscription: only active while playing and the visualizer is enabled.
    let audio = if state.config.show_visualizer
        && state
            .snapshot
            .as_ref()
            .is_some_and(|s| s.status == PlaybackStatus::Playing)
    {
        Subscription::run_with(
            CaptureConfig {
                fps: state.config.visualizer_fps,
                spectrum: crate::audio::SpectrumConfig {
                    bands: state.config.visualizer_bars,
                    rows: state.config.visualizer_rows,
                    min_hz: state.config.visualizer_min_hz.max(10.0) as u32,
                    max_hz: state.config.visualizer_max_hz.min(24_000.0) as u32,
                },
                ..CaptureConfig::default()
            },
            boxed_audio_stream,
        )
        .map(Message::Audio)
    } else {
        Subscription::none()
    };

    // One-shot subscription: restrict input to the bottom button bar (46px) and
    // leave the rest of the card click-through. Disabled when the card is hidden
    // or when only the idle clock is shown.
    let region = Subscription::run_with(
        RegionConfig {
            enabled: state.config.controls && state.snapshot.is_some() && !is_hidden(state),
            width: state.config.width,
            height: state.config.height,
        },
        boxed_region_stream,
    );

    Subscription::batch([mpris, ticker, audio, region])
}

pub fn update(state: &mut WayplayApp, message: Message) -> Task<Message> {
    match message {
        Message::Mpris(MprisEvent::Snapshot(new_snapshot)) => {
            state.now = Instant::now();
            let art_request = next_artwork_request(state, new_snapshot.as_ref());

            // Check if playback status changed to/from Playing
            let was_playing = state
                .snapshot
                .as_ref()
                .is_some_and(|s| s.status == PlaybackStatus::Playing);
            let is_playing = new_snapshot
                .as_ref()
                .is_some_and(|s| s.status == PlaybackStatus::Playing);

            state.snapshot = new_snapshot;
            state.caches.invalidate_all();

            if !is_playing {
                // Stopped or paused: reset audio visualizer
                state.audio_bands = vec![0.0; state.config.visualizer_bars];
                state.dance_frame = 0;
                state.caches.invalidate_visualizer();
            } else if !was_playing && is_playing {
                // Started playing: invalidate visualizer to start fresh
                state.caches.invalidate_visualizer();
            }

            if let Some((track_id, art_url)) = art_request {
                state.requested_art = Some((track_id.clone(), art_url.clone()));
                let cache_dir = state.cache_dir.clone();
                let style = state.art_style;
                let art_size = state.config.art_size;
                let art_radius = state.config.art_radius;
                let cache_max_mb = state.config.art_cache_max_mb;
                return Task::perform(
                    load_artwork(
                        art_url.clone(),
                        cache_dir,
                        art_size,
                        art_radius,
                        style,
                        cache_max_mb,
                    ),
                    move |res| Message::ArtworkLoaded {
                        track_id,
                        art_url,
                        result: res.map_err(|err| err.to_string()),
                    },
                );
            }
            Task::none()
        }
        Message::ArtworkLoaded {
            track_id,
            art_url,
            result,
        } => {
            let matches_current = state
                .snapshot
                .as_ref()
                .and_then(|s| s.track.as_ref())
                .is_some_and(|t| t.id == track_id && t.art_url.as_deref() == Some(&art_url));

            if !matches_current {
                debug!(%track_id, "discarding stale artwork result");
                return Task::none();
            }

            match result {
                Ok(handle) => {
                    state.artwork = Some(handle);
                }
                Err(err) => {
                    warn!(%track_id, %art_url, error = %err, "failed to load artwork");
                    state.artwork = None;
                }
            }
            Task::none()
        }
        Message::Tick(now) => {
            state.now = now;
            let hhmm = Local::now().format("%H:%M").to_string();
            if hhmm != state.clock_hhmm {
                state.clock_hhmm = hhmm;
            }
            if state
                .snapshot
                .as_ref()
                .is_some_and(|s| s.status == PlaybackStatus::Playing)
            {
                state.caches.invalidate_dial();
            }
            Task::none()
        }
        Message::Control(cmd) => {
            if state.snapshot.is_some() && !crate::mpris::dispatch(ServiceCommand::Control(cmd)) {
                warn!("MPRIS control channel is not ready; command dropped");
            }
            // The service waits for PropertiesChanged from the player instead of
            // clearing or optimistically rewriting the current snapshot.
            Task::none()
        }
        Message::CyclePlayer => {
            if let Some(snap) = state.snapshot.as_ref()
                && snap.available_players.len() > 1
                && let Some(next) =
                    crate::mpris::next_player(&snap.bus_name, &snap.available_players)
            {
                let _ = crate::mpris::dispatch(crate::mpris::ServiceCommand::PinPlayer(next));
            }
            Task::none()
        }
        Message::Audio(AudioEvent::Frame(frame)) => {
            state.audio_bands = frame.bands;
            state.dance_frame = frame.frame_count;
            // Invalidate only visualizer caches (dancers + equalizer), not dial
            state.caches.invalidate_visualizer();
            Task::none()
        }
        Message::Audio(AudioEvent::Stopped) => {
            // Capture stopped (parec died or paused)
            state.audio_bands = vec![0.0; state.config.visualizer_bars];
            state.dance_frame = 0;
            state.caches.invalidate_visualizer();
            Task::none()
        }
        _ => Task::none(),
    }
}

pub fn view(state: &WayplayApp, _window: iced::window::Id) -> Element<'_, Message> {
    if is_hidden(state) {
        return card::hidden_view(&state.config);
    }

    if state.snapshot.is_none() && state.config.show_clock_when_idle {
        return card::clock_view(&state.config, state.palette, &state.clock_hhmm);
    }

    card::view(
        state.snapshot.as_ref(),
        state.artwork.as_ref(),
        &state.clock_hhmm,
        state.now,
        &state.config,
        state.palette,
        &state.caches,
        &state.audio_bands,
        state.dance_frame,
    )
}

fn next_artwork_request(
    state: &mut WayplayApp,
    new_snapshot: Option<&PlayerSnapshot>,
) -> Option<(String, String)> {
    let Some(track) = new_snapshot.and_then(|s| s.track.as_ref()) else {
        state.artwork = None;
        state.requested_art = None;
        return None;
    };

    let Some(art_url) = track.art_url.as_ref() else {
        state.artwork = None;
        state.requested_art = None;
        return None;
    };

    let key = (track.id.clone(), art_url.clone());
    if state.requested_art.as_ref() == Some(&key) {
        return None;
    }

    // Clear previous cover while loading only when switching tracks.
    let same_track = state
        .snapshot
        .as_ref()
        .and_then(|s| s.track.as_ref())
        .is_some_and(|prev| prev.id == track.id);
    if !same_track {
        state.artwork = None;
    }

    Some(key)
}
