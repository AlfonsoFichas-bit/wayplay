use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::Local;
use iced::widget::image;
use iced::{Color, Element, Subscription, Task, Theme};
use iced_layershell::{actions::ActionCallback, to_layer_message};
use tracing::{debug, warn};

use crate::artwork::{ArtStyle, default_cache_dir, load_artwork};
use crate::audio::{AudioEvent, audio_subscription};
use crate::mpris::{
    ControlCommand, MprisEvent, PlaybackStatus, PlayerSnapshot, ServiceCommand, mpris_subscription,
};
use crate::ui::card::{self, CardCaches};
use crate::ui::theme::{ART_RADIUS, ART_SIZE, CARD_HEIGHT, CARD_WIDTH, VfdPalette};

const ART_CACHE_MAX_MB: u64 = 50;
/// Phase 4 will read this from `~/.config/wayplay/config.toml`.
pub(crate) const CONTROLS_ENABLED: bool = true;

/// Application state managed exclusively by the iced update loop.
pub struct WayplayApp {
    snapshot: Option<PlayerSnapshot>,
    artwork: Option<image::Handle>,
    requested_art: Option<(String, String)>,
    cache_dir: PathBuf,
    art_style: ArtStyle,
    palette: VfdPalette,
    clock_hhmm: String,
    now: Instant,
    caches: CardCaches,
    /// Current audio bands for the visualizer (13 bands, 0.0..=1.0)
    audio_bands: [f32; 13],
    /// Frame counter for dancer animation
    dance_frame: u64,
}

impl Default for WayplayApp {
    fn default() -> Self {
        Self {
            snapshot: None,
            artwork: None,
            requested_art: None,
            cache_dir: default_cache_dir(),
            art_style: ArtStyle::Vfd,
            palette: VfdPalette::default(),
            clock_hhmm: Local::now().format("%H:%M").to_string(),
            now: Instant::now(),
            caches: CardCaches::default(),
            audio_bands: [0.0; 13],
            dance_frame: 0,
        }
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

pub fn style(_state: &WayplayApp, _theme: &Theme) -> iced::theme::Style {
    iced::theme::Style {
        background_color: Color::TRANSPARENT,
        text_color: VfdPalette::default().cyan,
    }
}

pub fn subscription(state: &WayplayApp) -> Subscription<Message> {
    let mpris = Subscription::run(mpris_subscription).map(Message::Mpris);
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

    // Audio subscription: only active when playing
    let audio = if state
        .snapshot
        .as_ref()
        .is_some_and(|s| s.status == PlaybackStatus::Playing)
    {
        Subscription::run(audio_subscription).map(Message::Audio)
    } else {
        Subscription::none()
    };

    // One-shot subscription: restrict input to the bottom button bar (46px) and
    // leave the rest of the card click-through. When controls are disabled the
    // region stays empty so the whole surface remains transparent to input.
    let region = Subscription::run(|| {
        iced::stream::channel(1, async move |mut out| {
            use futures_util::SinkExt;
            let _ = out
                .send(Message::SetInputRegion(ActionCallback::new(|region| {
                    if CONTROLS_ENABLED {
                        region.add(0, CARD_HEIGHT as i32 - 46, CARD_WIDTH as i32, 46);
                    }
                })))
                .await;
        })
    });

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
                state.audio_bands = [0.0; 13];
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
                return Task::perform(
                    load_artwork(
                        art_url.clone(),
                        cache_dir,
                        ART_SIZE,
                        ART_RADIUS,
                        style,
                        ART_CACHE_MAX_MB,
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
            state.audio_bands = [0.0; 13];
            state.dance_frame = 0;
            state.caches.invalidate_visualizer();
            Task::none()
        }
        _ => Task::none(),
    }
}

pub fn view(state: &WayplayApp) -> Element<'_, Message> {
    card::view(
        state.snapshot.as_ref(),
        state.artwork.as_ref(),
        &state.clock_hhmm,
        state.now,
        state.palette,
        &state.caches,
        state.audio_bands,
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
