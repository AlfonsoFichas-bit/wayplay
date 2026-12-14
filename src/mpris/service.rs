use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use futures_util::sink::SinkExt;
use futures_util::stream::{Stream, StreamExt};
use iced::futures::channel::mpsc::Sender;
use iced::stream;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tracing::{debug, info, warn};
use zbus::fdo::DBusProxy;
use zbus::message::Type as MsgType;
use zbus::{Connection, MatchRule, MessageStream};

use crate::error::WayplayError;
use crate::mpris::client::{
    ControlCommand, list_player_names, read_playback_status, read_player_snapshot,
    read_position_us, send_command,
};
use crate::mpris::model::{
    PlaybackStatus, PlayerSnapshot, is_valid_player_bus_name, select_active_player,
};

const MAX_BACKOFF: Duration = Duration::from_secs(30);

/// Runtime MPRIS parameters resolved from `config.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MprisConfig {
    pub poll_position_ms: u64,
    pub preferred_player: Option<String>,
}

impl Default for MprisConfig {
    fn default() -> Self {
        Self {
            poll_position_ms: 1000,
            preferred_player: None,
        }
    }
}

/// Commands sent from the UI to the MPRIS service.
#[derive(Debug, Clone)]
pub enum ServiceCommand {
    Control(ControlCommand),
    PinPlayer(String),
}

static COMMANDS: OnceLock<Mutex<Option<UnboundedSender<ServiceCommand>>>> = OnceLock::new();

fn command_slot() -> &'static Mutex<Option<UnboundedSender<ServiceCommand>>> {
    COMMANDS.get_or_init(|| Mutex::new(None))
}

/// Sends a command to the MPRIS service loop.
/// Returns `false` if the command channel is not ready.
pub fn dispatch(cmd: ServiceCommand) -> bool {
    let slot = command_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    slot.as_ref().is_some_and(|tx| tx.send(cmd).is_ok())
}

/// Events emitted from the MPRIS background service to the UI.
#[derive(Debug, Clone)]
pub enum MprisEvent {
    Snapshot(Option<PlayerSnapshot>),
}

/// Iced subscription stream producing MPRIS player snapshots.
pub fn mpris_subscription(config: MprisConfig) -> impl Stream<Item = MprisEvent> + 'static {
    stream::channel(32, async move |mut output| {
        let mut backoff = Duration::from_secs(1);

        loop {
            match run_mpris_loop(&mut output, &config).await {
                Ok(()) => break,
                Err(err) => {
                    warn!(error = %err, delay_s = backoff.as_secs(), "MPRIS session loop disconnected; retrying");
                    let _ = output.send(MprisEvent::Snapshot(None)).await;
                    tokio::time::sleep(backoff).await;
                    backoff = (backoff * 2).min(MAX_BACKOFF);
                }
            }
        }
    })
}

async fn run_mpris_loop(
    output: &mut Sender<MprisEvent>,
    config: &MprisConfig,
) -> Result<(), WayplayError> {
    let conn = Connection::session().await?;
    let dbus = DBusProxy::new(&conn).await?;

    let mut name_changes = dbus.receive_name_owner_changed().await?;

    let props_rule = MatchRule::builder()
        .msg_type(MsgType::Signal)
        .interface("org.freedesktop.DBus.Properties")
        .member("PropertiesChanged")
        .path("/org/mpris/MediaPlayer2")
        .build()?;
    let mut prop_changes = MessageStream::for_match_rule(props_rule, &conn, None).await?;

    let seek_rule = MatchRule::builder()
        .msg_type(MsgType::Signal)
        .interface("org.mpris.MediaPlayer2.Player")
        .member("Seeked")
        .path("/org/mpris/MediaPlayer2")
        .build()?;
    let mut seek_changes = MessageStream::for_match_rule(seek_rule, &conn, None).await?;

    // Replace the sender on every (re)connection so the UI never keeps writing
    // into a channel whose receiver was dropped by a previous loop.
    let (cmd_tx, mut cmd_rx) = unbounded_channel::<ServiceCommand>();
    *command_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(cmd_tx);

    let mut players: BTreeMap<String, PlaybackStatus> = BTreeMap::new();
    for bus_name in list_player_names(&dbus).await? {
        let status = read_playback_status(&conn, &bus_name)
            .await
            .unwrap_or(PlaybackStatus::Stopped);
        players.insert(bus_name, status);
    }

    let mut last_active: Option<String> = None;
    let mut user_pinned: Option<String> = None;
    let mut current_snapshot = refresh_active(
        &conn,
        &players,
        effective_preferred(user_pinned.as_deref(), config.preferred_player.as_deref()),
        &mut last_active,
    )
    .await;
    info!(
        players = players.len(),
        active = ?current_snapshot.as_ref().map(|s| &s.bus_name),
        "MPRIS watcher initialized"
    );
    let _ = output
        .send(MprisEvent::Snapshot(current_snapshot.clone()))
        .await;

    let mut poll_ticker = tokio::time::interval(Duration::from_millis(
        config.poll_position_ms.clamp(100, 60_000),
    ));
    poll_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            maybe_sig = name_changes.next() => {
                let Some(sig) = maybe_sig else {
                    return Err(WayplayError::DBus(zbus::Error::Failure(
                        String::from("NameOwnerChanged stream ended"),
                    )));
                };
                if let Ok(args) = sig.args() {
                    let name = args.name().to_string();
                    if is_valid_player_bus_name(&name) {
                        if args.new_owner().is_some() {
                            let status = read_playback_status(&conn, &name)
                                .await
                                .unwrap_or(PlaybackStatus::Stopped);
                            debug!(%name, ?status, "MPRIS player appeared");
                            players.insert(name, status);
                        } else {
                            debug!(%name, "MPRIS player disappeared");
                            players.remove(&name);
                            // Clear ephemeral runtime pin if that player vanished,
                            // while preserving `config.preferred_player` for when it returns.
                            if user_pinned.as_deref() == Some(name.as_str()) {
                                user_pinned = None;
                            }
                        }
                        current_snapshot = refresh_active(
                            &conn,
                            &players,
                            effective_preferred(
                                user_pinned.as_deref(),
                                config.preferred_player.as_deref(),
                            ),
                            &mut last_active,
                        )
                        .await;
                        let _ = output.send(MprisEvent::Snapshot(current_snapshot.clone())).await;
                    }
                }
            }
            maybe_msg = prop_changes.next() => {
                if maybe_msg.is_none() {
                    return Err(WayplayError::DBus(zbus::Error::Failure(
                        String::from("PropertiesChanged stream ended"),
                    )));
                }
                for (name, status) in &mut players {
                    if let Ok(new_status) = read_playback_status(&conn, name).await {
                        *status = new_status;
                    }
                }
                current_snapshot = refresh_active(
                    &conn,
                    &players,
                    effective_preferred(
                        user_pinned.as_deref(),
                        config.preferred_player.as_deref(),
                    ),
                    &mut last_active,
                )
                .await;
                let _ = output.send(MprisEvent::Snapshot(current_snapshot.clone())).await;
            }
            maybe_seek = seek_changes.next() => {
                if maybe_seek.is_none() {
                    return Err(WayplayError::DBus(zbus::Error::Failure(
                        String::from("Seeked stream ended"),
                    )));
                }
                if let Some(snap) = current_snapshot.as_mut()
                    && let Ok(pos) = read_position_us(&conn, &snap.bus_name).await
                {
                    snap.position_us = pos;
                    snap.position_at = Instant::now();
                    let _ = output.send(MprisEvent::Snapshot(Some(snap.clone()))).await;
                }
            }
            _ = poll_ticker.tick() => {
                if let Some(snap) = current_snapshot.as_mut()
                    && snap.status == PlaybackStatus::Playing
                    && let Ok(pos) = read_position_us(&conn, &snap.bus_name).await
                {
                    snap.position_us = pos;
                    snap.position_at = Instant::now();
                    let _ = output.send(MprisEvent::Snapshot(Some(snap.clone()))).await;
                }
            }
            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    ServiceCommand::Control(ctrl) => {
                        if let Some(snap) = current_snapshot.as_ref() {
                            let bus_name = snap.bus_name.clone();
                            tokio::spawn(async move {
                                if let Err(err) = send_command(bus_name, ctrl).await {
                                    warn!(error = %err, ?ctrl, "MPRIS control command failed");
                                }
                            });
                            // Do not refresh or clear the snapshot here: the player
                            // publishes the result through PropertiesChanged, and
                            // clearing state on command completion can leave the card
                            // stuck in STANDBY while paused.
                        }
                    }
                    ServiceCommand::PinPlayer(name) => {
                        user_pinned = Some(name);
                        current_snapshot = refresh_active(
                            &conn,
                            &players,
                            effective_preferred(
                                user_pinned.as_deref(),
                                config.preferred_player.as_deref(),
                            ),
                            &mut last_active,
                        )
                        .await;
                        let _ = output.send(MprisEvent::Snapshot(current_snapshot.clone())).await;
                    }
                }
            }
        }
    }
}

fn effective_preferred<'a>(
    user_pinned: Option<&'a str>,
    configured: Option<&'a str>,
) -> Option<&'a str> {
    user_pinned.or(configured)
}

async fn refresh_active(
    conn: &Connection,
    players: &BTreeMap<String, PlaybackStatus>,
    preferred: Option<&str>,
    last_active: &mut Option<String>,
) -> Option<PlayerSnapshot> {
    let candidates: Vec<(String, PlaybackStatus)> =
        players.iter().map(|(k, v)| (k.clone(), *v)).collect();
    let available: Vec<String> = candidates.iter().map(|(k, _)| k.clone()).collect();

    let selected = select_active_player(&candidates, preferred, last_active.as_deref())?;
    *last_active = Some(selected.clone());

    match read_player_snapshot(conn, &selected, available).await {
        Ok(snap) => Some(snap),
        Err(err) => {
            debug!(player = %selected, error = %err, "failed to read MPRIS snapshot");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::effective_preferred;

    #[test]
    fn user_pin_overrides_configured_player_and_falls_back_when_cleared() {
        assert_eq!(
            effective_preferred(Some("org.mpris.MediaPlayer2.mpv"), Some("vivaldi")),
            Some("org.mpris.MediaPlayer2.mpv")
        );
        assert_eq!(effective_preferred(None, Some("vivaldi")), Some("vivaldi"));
        assert_eq!(effective_preferred(None, None), None);
    }
}
