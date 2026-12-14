use std::collections::HashMap;
use std::time::Instant;

use zbus::fdo::DBusProxy;
use zbus::{Connection, OwnedVariant};

use crate::error::WayplayError;
use crate::mpris::model::{
    PlaybackStatus, PlayerSnapshot, is_valid_player_bus_name, parse_metadata, short_player_name,
};

#[zbus::proxy(
    interface = "org.mpris.MediaPlayer2.Player",
    default_path = "/org/mpris/MediaPlayer2"
)]
pub trait MprisPlayer {
    #[zbus(property)]
    fn metadata(&self) -> zbus::Result<HashMap<String, OwnedVariant>>;

    #[zbus(property)]
    fn playback_status(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn position(&self) -> zbus::Result<i64>;

    #[zbus(property)]
    fn rate(&self) -> zbus::Result<f64>;

    #[zbus(property)]
    fn can_play(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn can_pause(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn can_go_next(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn can_go_previous(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn can_seek(&self) -> zbus::Result<bool>;

    fn play_pause(&self) -> zbus::Result<()>;
    fn next(&self) -> zbus::Result<()>;
    fn previous(&self) -> zbus::Result<()>;
    fn seek(&self, offset_us: i64) -> zbus::Result<()>;
}

/// Lists all active MPRIS player bus names on the session bus, excluding `playerctld`.
pub async fn list_player_names(dbus: &DBusProxy<'_>) -> Result<Vec<String>, WayplayError> {
    let mut names: Vec<String> = dbus
        .list_names()
        .await?
        .into_iter()
        .map(|name| name.to_string())
        .filter(|name| is_valid_player_bus_name(name))
        .collect();
    names.sort();
    Ok(names)
}

async fn build_player_proxy<'a>(
    conn: &'a Connection,
    bus_name: &str,
) -> Result<MprisPlayerProxy<'a>, WayplayError> {
    Ok(MprisPlayerProxy::builder(conn)
        .destination(bus_name.to_string())
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await?)
}

/// Reads only the playback status for a given MPRIS bus name.
pub async fn read_playback_status(
    conn: &Connection,
    bus_name: &str,
) -> Result<PlaybackStatus, WayplayError> {
    let proxy = build_player_proxy(conn, bus_name).await?;
    let raw = proxy.playback_status().await?;
    Ok(PlaybackStatus::from_mpris(&raw))
}

/// Reads a full `PlayerSnapshot` for the specified MPRIS bus name.
pub async fn read_player_snapshot(
    conn: &Connection,
    bus_name: &str,
    available_players: Vec<String>,
) -> Result<PlayerSnapshot, WayplayError> {
    let proxy = build_player_proxy(conn, bus_name).await?;

    let status_str = proxy.playback_status().await?;
    let status = PlaybackStatus::from_mpris(&status_str);
    let metadata_map = proxy.metadata().await.unwrap_or_default();
    let track = parse_metadata(&metadata_map);
    let position_us = proxy
        .position()
        .await
        .ok()
        .and_then(|pos| u64::try_from(pos).ok())
        .unwrap_or(0);
    let rate = proxy.rate().await.unwrap_or(1.0);
    let can_play = proxy.can_play().await.unwrap_or(false);
    let can_pause = proxy.can_pause().await.unwrap_or(false);
    let can_go_next = proxy.can_go_next().await.unwrap_or(false);
    let can_go_previous = proxy.can_go_previous().await.unwrap_or(false);
    let can_seek = proxy.can_seek().await.unwrap_or(false);

    Ok(PlayerSnapshot {
        bus_name: bus_name.to_string(),
        player: short_player_name(bus_name),
        track,
        status,
        position_us,
        position_at: Instant::now(),
        rate,
        can_play,
        can_pause,
        can_go_next,
        can_go_previous,
        can_seek,
        available_players,
    })
}

/// Reads only the current playback position in microseconds.
pub async fn read_position_us(conn: &Connection, bus_name: &str) -> Result<u64, WayplayError> {
    let proxy = build_player_proxy(conn, bus_name).await?;
    let pos = proxy.position().await?;
    Ok(u64::try_from(pos).unwrap_or(0))
}

/// Control commands that can be sent to an MPRIS player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlCommand {
    Previous,
    PlayPause,
    Next,
    /// Relative seek offset in microseconds (negative seeks backward).
    Seek(i64),
}

/// Sends a control command to the specified MPRIS player.
/// Opens a new session connection, invokes the method, and closes the connection.
pub async fn send_command(bus_name: String, cmd: ControlCommand) -> Result<(), String> {
    let conn = Connection::session()
        .await
        .map_err(|e| format!("D-Bus connection failed: {e}"))?;
    let proxy = MprisPlayerProxy::builder(&conn)
        .destination(bus_name)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .map_err(|e| format!("Failed to build MPRIS proxy: {e}"))?;

    match cmd {
        ControlCommand::Previous => proxy
            .previous()
            .await
            .map_err(|e| format!("Previous failed: {e}")),
        ControlCommand::PlayPause => proxy
            .play_pause()
            .await
            .map_err(|e| format!("PlayPause failed: {e}")),
        ControlCommand::Next => proxy.next().await.map_err(|e| format!("Next failed: {e}")),
        ControlCommand::Seek(offset_us) => proxy
            .seek(offset_us)
            .await
            .map_err(|e| format!("Seek({offset_us}) failed: {e}")),
    }
}
