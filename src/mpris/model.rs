use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::time::Instant;

use zbus::{OwnedVariant, Variant};

pub const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
pub const PLAYERCTLD_BUS_NAME: &str = "org.mpris.MediaPlayer2.playerctld";

/// Playback state reported by an MPRIS player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaybackStatus {
    Playing,
    Paused,
    #[default]
    Stopped,
}

impl PlaybackStatus {
    /// Parses the standard MPRIS `PlaybackStatus` string.
    pub fn from_mpris(value: &str) -> Self {
        match value {
            "Playing" => Self::Playing,
            "Paused" => Self::Paused,
            _ => Self::Stopped,
        }
    }

    /// Short uppercase label for the VFD status header.
    pub fn label(self) -> &'static str {
        match self {
            Self::Playing => "PLAYING",
            Self::Paused => "PAUSED",
            Self::Stopped => "STOPPED",
        }
    }
}

/// Metadata describing the current track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub length_us: u64,
    pub art_url: Option<String>,
}

impl Track {
    /// Formats `"Artist · Album"` omitting empty parts.
    pub fn subtitle(&self) -> String {
        match (self.artist.is_empty(), self.album.is_empty()) {
            (false, false) => format!("{} · {}", self.artist, self.album),
            (false, true) => self.artist.clone(),
            (true, false) => self.album.clone(),
            (true, true) => String::new(),
        }
    }
}

/// Immutable snapshot of the active MPRIS player published to the UI.
#[derive(Debug, Clone)]
pub struct PlayerSnapshot {
    pub bus_name: String,
    pub player: String,
    pub track: Option<Track>,
    pub status: PlaybackStatus,
    pub position_us: u64,
    pub position_at: Instant,
    pub rate: f64,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_go_next: bool,
    pub can_go_previous: bool,
    #[allow(dead_code)] // Used by Fase 2 seek controls.
    pub can_seek: bool,
    pub available_players: Vec<String>,
}

impl PlayerSnapshot {
    /// Estimates current playback position in microseconds using elapsed time and rate.
    pub fn interpolated_position_us(&self, now: Instant) -> u64 {
        let base = if self.status == PlaybackStatus::Playing {
            let elapsed_us = now
                .saturating_duration_since(self.position_at)
                .as_secs_f64()
                * 1_000_000.0
                * self.rate.max(0.0);
            self.position_us.saturating_add(elapsed_us as u64)
        } else {
            self.position_us
        };

        match self.track.as_ref().map(|t| t.length_us) {
            Some(len) if len > 0 => base.min(len),
            _ => base,
        }
    }
}

/// Converts a bus name like `org.mpris.MediaPlayer2.vivaldi.instance2` into `VIVALDI`.
pub fn short_player_name(bus_name: &str) -> String {
    let trimmed = bus_name.strip_prefix(MPRIS_PREFIX).unwrap_or(bus_name);
    let base = trimmed.split(".instance").next().unwrap_or(trimmed);
    base.to_ascii_uppercase()
}

/// Returns true if the D-Bus name belongs to a real MPRIS player (excluding `playerctld`).
pub fn is_valid_player_bus_name(name: &str) -> bool {
    name.starts_with(MPRIS_PREFIX) && name != PLAYERCTLD_BUS_NAME
}

/// Formats microseconds as `m:ss` (or `h:mm:ss` when >= 1 hour).
pub fn format_duration(us: u64) -> String {
    let total_secs = us / 1_000_000;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

/// Selects the active player according to preference, playing status, and last active player.
/// Returns the next player in the list, wrapping around.
/// Returns `None` if there are fewer than 2 players or if `current` is not in the list.
pub fn next_player(current: &str, players: &[String]) -> Option<String> {
    if players.len() < 2 {
        return None;
    }
    let pos = players.iter().position(|p| p == current)?;
    let next = (pos + 1) % players.len();
    Some(players[next].clone())
}

pub fn select_active_player(
    candidates: &[(String, PlaybackStatus)],
    preferred: Option<&str>,
    last_active: Option<&str>,
) -> Option<String> {
    if let Some(pref) = preferred {
        let full = if pref.starts_with(MPRIS_PREFIX) {
            pref.to_string()
        } else {
            format!("{MPRIS_PREFIX}{pref}")
        };
        if candidates.iter().any(|(name, _)| name == &full) {
            return Some(full);
        }
    }

    if let Some((playing, _)) = candidates
        .iter()
        .find(|(_, status)| *status == PlaybackStatus::Playing)
    {
        return Some(playing.clone());
    }

    if let Some(last) = last_active
        && candidates.iter().any(|(name, _)| name == last)
    {
        return Some(last.to_string());
    }

    candidates.first().map(|(name, _)| name.clone())
}

/// Parses an MPRIS `Metadata` (`a{sv}`) dictionary into a `Track`.
pub fn parse_metadata(map: &HashMap<String, OwnedVariant>) -> Option<Track> {
    let title = get_string(map.get("xesam:title")).unwrap_or_default();
    let artist = get_artist(map.get("xesam:artist"));
    let album = get_string(map.get("xesam:album")).unwrap_or_default();
    let length_us = get_u64(map.get("mpris:length")).unwrap_or(0);
    let art_url = get_string(map.get("mpris:artUrl")).filter(|s| !s.is_empty());
    let raw_id = get_track_id(map.get("mpris:trackid"));

    if title.is_empty() && artist.is_empty() && album.is_empty() && art_url.is_none() {
        return None;
    }

    let id = raw_id.unwrap_or_else(|| {
        let mut hasher = DefaultHasher::new();
        title.hash(&mut hasher);
        artist.hash(&mut hasher);
        album.hash(&mut hasher);
        length_us.hash(&mut hasher);
        format!("synth:{:016x}", hasher.finish())
    });

    Some(Track {
        id,
        title: if title.is_empty() {
            String::from("Untitled")
        } else {
            title
        },
        artist,
        album,
        length_us,
        art_url,
    })
}

fn get_string(val: Option<&OwnedVariant>) -> Option<String> {
    match val.map(|v| &**v) {
        Some(Variant::Str(s)) => Some(s.as_str().trim().to_string()),
        _ => None,
    }
}

fn get_track_id(val: Option<&OwnedVariant>) -> Option<String> {
    match val.map(|v| &**v) {
        Some(Variant::ObjectPath(p)) => Some(p.as_str().to_string()),
        Some(Variant::Str(s)) if !s.as_str().is_empty() => Some(s.as_str().to_string()),
        _ => None,
    }
}

fn get_artist(val: Option<&OwnedVariant>) -> String {
    match val.map(|v| &**v) {
        Some(Variant::Array(arr)) => arr
            .iter()
            .filter_map(|item| match item {
                Variant::Str(s) => {
                    let trimmed = s.as_str().trim();
                    (!trimmed.is_empty()).then(|| trimmed.to_string())
                }
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(", "),
        Some(Variant::Str(s)) => s.as_str().trim().to_string(),
        _ => String::new(),
    }
}

fn get_u64(val: Option<&OwnedVariant>) -> Option<u64> {
    match val.map(|v| &**v) {
        Some(Variant::I64(n)) => u64::try_from(*n).ok(),
        Some(Variant::U64(n)) => Some(*n),
        Some(Variant::I32(n)) => u64::try_from(*n).ok(),
        Some(Variant::U32(n)) => Some(u64::from(*n)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::Array;

    #[test]
    fn formats_durations_cleanly() {
        assert_eq!(format_duration(0), "0:00");
        assert_eq!(format_duration(65_000_000), "1:05");
        assert_eq!(format_duration(3_599_000_000), "59:59");
        assert_eq!(format_duration(3_661_000_000), "1:01:01");
    }

    #[test]
    fn filters_playerctld_and_formats_names() {
        assert!(!is_valid_player_bus_name(PLAYERCTLD_BUS_NAME));
        assert!(is_valid_player_bus_name(
            "org.mpris.MediaPlayer2.vivaldi.instance2"
        ));
        assert_eq!(
            short_player_name("org.mpris.MediaPlayer2.vivaldi.instance2"),
            "VIVALDI"
        );
        assert_eq!(
            short_player_name("org.mpris.MediaPlayer2.spotify"),
            "SPOTIFY"
        );
    }

    #[test]
    fn selects_playing_player_then_last_active() {
        let players = vec![
            (
                String::from("org.mpris.MediaPlayer2.mpv"),
                PlaybackStatus::Paused,
            ),
            (
                String::from("org.mpris.MediaPlayer2.vivaldi.instance2"),
                PlaybackStatus::Playing,
            ),
        ];

        assert_eq!(
            select_active_player(&players, None, None).as_deref(),
            Some("org.mpris.MediaPlayer2.vivaldi.instance2")
        );

        let paused = vec![
            (
                String::from("org.mpris.MediaPlayer2.mpv"),
                PlaybackStatus::Paused,
            ),
            (
                String::from("org.mpris.MediaPlayer2.spotify"),
                PlaybackStatus::Stopped,
            ),
        ];
        assert_eq!(
            select_active_player(&paused, None, Some("org.mpris.MediaPlayer2.spotify")).as_deref(),
            Some("org.mpris.MediaPlayer2.spotify")
        );
        assert_eq!(
            select_active_player(&paused, Some("mpv"), None).as_deref(),
            Some("org.mpris.MediaPlayer2.mpv")
        );
    }

    #[test]
    fn parses_metadata_map() {
        let mut map = HashMap::new();
        map.insert(
            String::from("xesam:title"),
            OwnedVariant::from(zbus::Str::from("Heart 80s")),
        );
        let mut artists = Array::new(<&str as zbus::Type>::SIGNATURE);
        artists.append(Variant::from("Artist A")).ok();
        artists.append(Variant::from("Artist B")).ok();
        map.insert(
            String::from("xesam:artist"),
            Variant::Array(artists).try_into().expect("owned array"),
        );
        map.insert(
            String::from("mpris:length"),
            OwnedVariant::from(185_000_000_i64),
        );
        map.insert(
            String::from("mpris:artUrl"),
            OwnedVariant::from(zbus::Str::from("file:///tmp/cover.jpg")),
        );

        let track = parse_metadata(&map).expect("track should parse");
        assert_eq!(track.title, "Heart 80s");
        assert_eq!(track.artist, "Artist A, Artist B");
        assert_eq!(track.length_us, 185_000_000);
        assert_eq!(track.art_url.as_deref(), Some("file:///tmp/cover.jpg"));
        assert!(track.id.starts_with("synth:"));
    }
}
