use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::Local;
use iced::widget::image;
use iced::{Color, Element, Subscription, Task, Theme};
use iced_layershell::{actions::ActionCallback, to_layer_message};
use tracing::{debug, info, warn};

use crate::artwork::{ArtStyle, load_artwork};
use crate::audio::{AudioEvent, CaptureConfig, audio_subscription};
use crate::config::{Config, config_watch_subscription};
use crate::mpris::{
    ControlCommand, MprisConfig, MprisEvent, PlaybackStatus, PlayerSnapshot, ServiceCommand,
    mpris_subscription,
};
use crate::power;
use crate::ui::card::{self, CardCaches, CardView, VisualizerView};
use crate::ui::theme::VfdPalette;

const POWER_POLL_INTERVAL: Duration = Duration::from_secs(15);

/// Application state managed exclusively by the iced update loop.
pub struct WayplayApp {
    config: Config,
    cli_output: Option<String>,
    snapshot: Option<PlayerSnapshot>,
    artwork: Option<image::Handle>,
    requested_art: Option<(String, String)>,
    cache_dir: PathBuf,
    art_style: ArtStyle,
    palette: VfdPalette,
    clock_hhmm: String,
    now: Instant,
    last_power_check: Instant,
    on_battery: bool,
    caches: CardCaches,
    /// Current audio bands for the visualizer (0.0..=1.0).
    audio_bands: Vec<f32>,
    /// Current peak-hold levels for the visualizer (0.0..=1.0).
    audio_peaks: Vec<f32>,
    /// Frame counter for dancer animation.
    dance_frame: u64,
}

impl WayplayApp {
    pub fn new(config: Config, cli_output: Option<String>) -> Self {
        let palette = config.resolve_palette();
        let bands = config.visualizer_bars;
        let now = Instant::now();
        Self {
            cache_dir: config.art_cache_dir.clone(),
            art_style: config.art_style,
            config,
            cli_output,
            snapshot: None,
            artwork: None,
            requested_art: None,
            palette,
            clock_hhmm: Local::now().format("%H:%M").to_string(),
            now,
            last_power_check: now,
            on_battery: power::is_on_battery(),
            caches: CardCaches::default(),
            audio_bands: vec![0.0; bands],
            audio_peaks: vec![0.0; bands],
            dance_frame: 0,
        }
    }
}

impl Default for WayplayApp {
    fn default() -> Self {
        Self::new(Config::default(), None)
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
    ConfigReloaded(Box<(Config, VfdPalette)>),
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

fn is_visualizer_allowed(state: &WayplayApp) -> bool {
    state.config.show_visualizer && (state.config.visualizer_on_battery || !state.on_battery)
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

    let is_playing = state
        .snapshot
        .as_ref()
        .is_some_and(|s| s.status == PlaybackStatus::Playing);

    let tick_period = if is_playing {
        Duration::from_secs(1)
    } else {
        Duration::from_secs(15)
    };
    let ticker = iced::time::every(tick_period).map(Message::Tick);

    // Audio subscription: only active while playing and allowed by config/power policy.
    let audio = if is_playing && is_visualizer_allowed(state) {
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

    let config_watch = Subscription::run(config_watch_subscription).map(map_config_reloaded);

    Subscription::batch([mpris, ticker, audio, region, config_watch])
}

fn map_config_reloaded((cfg, pal): (Config, VfdPalette)) -> Message {
    Message::ConfigReloaded(Box::new((cfg, pal)))
}

pub fn update(state: &mut WayplayApp, message: Message) -> Task<Message> {
    match message {
        Message::Mpris(MprisEvent::Snapshot(new_snapshot)) => {
            state.now = Instant::now();
            let art_request = next_artwork_request(state, new_snapshot.as_ref());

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
                reset_visualizer(state);
            } else if !was_playing && is_playing {
                state.caches.invalidate_visualizer();
            }

            if let Some((track_id, art_url)) = art_request {
                return spawn_artwork_load(state, track_id, art_url);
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
                state.caches.invalidate_clock();
            }

            if now.saturating_duration_since(state.last_power_check) >= POWER_POLL_INTERVAL {
                state.last_power_check = now;
                let on_battery = power::is_on_battery();
                if on_battery != state.on_battery {
                    state.on_battery = on_battery;
                    info!(on_battery, "power supply state changed");
                    if !is_visualizer_allowed(state) {
                        reset_visualizer(state);
                    }
                }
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
            // The service waits for PropertiesChanged / Seeked from the player instead of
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
            state.audio_peaks = frame.peaks;
            state.dance_frame = frame.frame_count;
            // Invalidate only visualizer caches (dancers + equalizer), not dial.
            state.caches.invalidate_visualizer();
            Task::none()
        }
        Message::Audio(AudioEvent::Stopped) => {
            reset_visualizer(state);
            Task::none()
        }
        Message::ConfigReloaded(reloaded) => {
            let (mut new_config, new_palette) = *reloaded;
            if let Some(cli_out) = state.cli_output.as_ref() {
                new_config.output = cli_out.clone();
            }

            // Preserve surface geometry created at startup so the widget never clips
            // against its existing wl_surface; log a notice when restart is needed.
            let surface_changed = new_config.width != state.config.width
                || new_config.height != state.config.height
                || new_config.margin != state.config.margin
                || new_config.layer != state.config.layer
                || new_config.output != state.config.output
                || new_config.font != state.config.font;
            if surface_changed {
                info!("surface geometry/layer/output/font changed; restart wayplay to apply");
                new_config.width = state.config.width;
                new_config.height = state.config.height;
                new_config.margin = state.config.margin;
                new_config.layer = state.config.layer;
                new_config.output = state.config.output.clone();
                new_config.font = state.config.font.clone();
            }

            let art_changed = new_config.art_size != state.config.art_size
                || new_config.art_radius != state.config.art_radius
                || new_config.art_style != state.config.art_style
                || new_config.art_cache_dir != state.config.art_cache_dir
                || new_palette != state.palette;
            let bars_changed = new_config.visualizer_bars != state.config.visualizer_bars;

            state.cache_dir = new_config.art_cache_dir.clone();
            state.art_style = new_config.art_style;
            state.palette = new_palette;
            state.config = new_config;
            state.caches.invalidate_all();

            if bars_changed || !is_visualizer_allowed(state) {
                reset_visualizer(state);
            }

            if art_changed {
                state.requested_art = None;
                let current_art = state
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.track.as_ref())
                    .and_then(|t| t.art_url.as_ref().map(|u| (t.id.clone(), u.clone())));
                if let Some((track_id, art_url)) = current_art {
                    return spawn_artwork_load(state, track_id, art_url);
                }
            }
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
        return card::clock_view(
            &state.config,
            state.palette,
            &state.clock_hhmm,
            &state.caches,
        );
    }

    let visualizer_active = state
        .snapshot
        .as_ref()
        .is_some_and(|s| s.status == PlaybackStatus::Playing)
        && is_visualizer_allowed(state);

    card::view(CardView {
        snapshot: state.snapshot.as_ref(),
        artwork: state.artwork.as_ref(),
        clock_hhmm: &state.clock_hhmm,
        now: state.now,
        config: &state.config,
        palette: state.palette,
        caches: &state.caches,
        visualizer: VisualizerView {
            bands: &state.audio_bands,
            peaks: &state.audio_peaks,
            active: visualizer_active,
            dance_frame: state.dance_frame,
        },
    })
}

fn reset_visualizer(state: &mut WayplayApp) {
    let bars = state.config.visualizer_bars;
    state.audio_bands = vec![0.0; bars];
    state.audio_peaks = vec![0.0; bars];
    state.dance_frame = 0;
    state.caches.invalidate_visualizer();
}

fn spawn_artwork_load(state: &mut WayplayApp, track_id: String, art_url: String) -> Task<Message> {
    state.requested_art = Some((track_id.clone(), art_url.clone()));
    let cache_dir = state.cache_dir.clone();
    let style = state.art_style;
    let palette = state.palette;
    let art_size = state.config.art_size;
    let art_radius = state.config.art_radius;
    let cache_max_mb = state.config.art_cache_max_mb;
    Task::perform(
        load_artwork(
            art_url.clone(),
            cache_dir,
            art_size,
            art_radius,
            style,
            palette,
            cache_max_mb,
        ),
        move |res| Message::ArtworkLoaded {
            track_id,
            art_url,
            result: res.map_err(|err| err.to_string()),
        },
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
