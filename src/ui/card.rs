use std::time::Instant;

use iced::widget::canvas::{self, Canvas, Geometry, Path, Stroke};
use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, image, row, text};
use iced::{Alignment, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme};

use crate::config::Config;
use crate::mpris::{ControlCommand, PlaybackStatus, PlayerSnapshot, format_duration};
use crate::ui::theme::VfdPalette;

/// Shared canvas caches stored in application state.
#[derive(Default)]
pub struct CardCaches {
    pub art_placeholder: canvas::Cache,
    pub dial: canvas::Cache,
    pub dancers: canvas::Cache,
    pub equalizer: canvas::Cache,
}

impl CardCaches {
    pub fn invalidate_all(&mut self) {
        self.art_placeholder.clear();
        self.dial.clear();
        self.dancers.clear();
        self.equalizer.clear();
    }

    pub fn invalidate_dial(&mut self) {
        self.dial.clear();
    }

    pub fn invalidate_visualizer(&mut self) {
        self.dancers.clear();
        self.equalizer.clear();
    }
}

/// Dial display mode based on track state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DialMode {
    /// Determinate progress with known track length (0.0 to 1.0).
    Determinate(f32),
    /// Indeterminate for live streams (no known length).
    Indeterminate,
    /// Hidden - no dial shown (stopped or no player).
    Hidden,
}

/// Resolves the dial mode and its time label from the current snapshot.
///
/// Kept as a pure function so the `view` branch and the tests cannot drift
/// apart. A stopped player is always hidden, even if it still reports a length.
fn dial_state(snap: &PlayerSnapshot, now: Instant) -> (DialMode, String) {
    if snap.status == PlaybackStatus::Stopped {
        return (DialMode::Hidden, String::from("--:-- / --:--"));
    }

    let len_us = snap.track.as_ref().map_or(0, |t| t.length_us);
    let pos_us = snap.interpolated_position_us(now);

    if len_us > 0 {
        let progress = (pos_us as f32 / len_us as f32).clamp(0.0, 1.0);
        (
            DialMode::Determinate(progress),
            format!("{} / {}", format_duration(pos_us), format_duration(len_us)),
        )
    } else {
        (
            DialMode::Indeterminate,
            format!("LIVE · {}", format_duration(pos_us)),
        )
    }
}

/// Renders the VFD player card for the current MPRIS snapshot and artwork handle.
#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    snapshot: Option<&'a PlayerSnapshot>,
    artwork: Option<&'a image::Handle>,
    clock_hhmm: &'a str,
    now: Instant,
    config: &'a Config,
    palette: VfdPalette,
    caches: &'a CardCaches,
    audio_bands: &'a [f32],
    dance_frame: u64,
) -> Element<'a, crate::app::Message> {
    let is_playing = snapshot.is_some_and(|s| s.status == PlaybackStatus::Playing);
    let art_size = config.art_size;
    let small_size = config.font_size.saturating_sub(2).max(8);
    let normal_size = config.font_size;
    let title_size = config.title_size;

    let art_widget: Element<'a, crate::app::Message> = match artwork {
        Some(handle) => image(handle.clone())
            .width(art_size)
            .height(art_size)
            .into(),
        None => Canvas::new(ArtworkPlaceholder {
            cache: &caches.art_placeholder,
            palette,
            initial: snapshot
                .and_then(|s| s.track.as_ref())
                .and_then(|t| t.artist.chars().next().or_else(|| t.title.chars().next())),
        })
        .width(art_size)
        .height(art_size)
        .into(),
    };

    let (header_left, title_str, subtitle_str, dial_mode, time_str) = match snapshot {
        Some(snap) => {
            let header = format!("{} · {}", snap.player, snap.status.label());
            let (title, subtitle) = match &snap.track {
                Some(t) => (
                    truncate_ellipsis(&t.title, 22),
                    truncate_ellipsis(&t.subtitle(), 34),
                ),
                None => (
                    String::from("NO TRACK"),
                    String::from("Waiting for metadata"),
                ),
            };
            let (mode, t_str) = dial_state(snap, now);
            (header, title, subtitle, mode, t_str)
        }
        None => (
            String::from("MPRIS · STANDBY"),
            String::from("WAYPLAY VFD"),
            String::from("No active player"),
            DialMode::Hidden,
            String::from("--:-- / --:--"),
        ),
    };

    let metadata_and_dial = column![
        text(header_left)
            .size(small_size)
            .color(palette.muted)
            .wrapping(Wrapping::None),
        text(title_str)
            .size(title_size)
            .color(if snapshot.is_some() {
                palette.cyan
            } else {
                palette.muted
            })
            .wrapping(Wrapping::None),
        text(if subtitle_str.is_empty() {
            String::from(" ")
        } else {
            subtitle_str
        })
        .size(normal_size)
        .color(palette.muted)
        .wrapping(Wrapping::None),
        row![
            Canvas::new(DialProgress {
                cache: &caches.dial,
                mode: dial_mode,
                palette,
            })
            .width(Length::Fill)
            .height(16),
            text(time_str)
                .size(small_size)
                .color(if is_playing {
                    palette.cyan
                } else {
                    palette.muted
                })
                .wrapping(Wrapping::None),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(5)
    .width(Length::FillPortion(6));

    let badge_text = if is_playing { "STEREO" } else { "MPRIS" };
    let mut dancers_and_eq = column![row![
        text(badge_text)
            .size(small_size)
            .color(if is_playing {
                palette.magenta
            } else {
                palette.muted
            })
            .wrapping(Wrapping::None),
        container(
            text(clock_hhmm)
                .size(small_size)
                .color(palette.cyan)
                .wrapping(Wrapping::None),
        )
        .width(Length::Fill)
        .align_x(iced::alignment::Horizontal::Right),
    ]]
    .spacing(4)
    .width(Length::FillPortion(5));

    let mut viz_row: Vec<Element<'a, crate::app::Message>> = Vec::new();
    if config.show_dancers {
        viz_row.push(
            Canvas::new(DancersCanvas {
                cache: &caches.dancers,
                frame: dance_frame,
                active: is_playing,
                palette,
            })
            .width(46)
            .height(76)
            .into(),
        );
    }
    if config.show_visualizer {
        viz_row.push(
            Canvas::new(EqualizerCanvas {
                cache: &caches.equalizer,
                bands: audio_bands,
                rows: config.visualizer_rows,
                active: is_playing,
                palette,
            })
            .width(Length::Fill)
            .height(76)
            .into(),
        );
    }
    if !viz_row.is_empty() {
        dancers_and_eq = dancers_and_eq.push(row(viz_row).spacing(8));
    }

    let top_band = row![art_widget, metadata_and_dial, dancers_and_eq]
        .spacing(12)
        .align_y(Alignment::Center)
        .height(Length::Fill);

    let (can_prev, can_toggle, can_next, player_label) = control_state(snapshot);

    let controls_enabled = config.controls;
    let prev_enabled = controls_enabled && can_prev;
    let toggle_enabled = controls_enabled && can_toggle;
    let next_enabled = controls_enabled && can_next;
    let player_enabled =
        controls_enabled && snapshot.is_some_and(|s| s.available_players.len() > 1);

    let controls = row![
        hw_button(
            String::from("PREV"),
            false,
            prev_enabled,
            palette,
            small_size,
            prev_enabled.then_some(crate::app::Message::Control(ControlCommand::Previous)),
        ),
        hw_button(
            String::from(if is_playing { "PAUSE" } else { "PLAY" }),
            is_playing,
            toggle_enabled,
            palette,
            small_size,
            toggle_enabled.then_some(crate::app::Message::Control(ControlCommand::PlayPause)),
        ),
        hw_button(
            String::from("NEXT"),
            false,
            next_enabled,
            palette,
            small_size,
            next_enabled.then_some(crate::app::Message::Control(ControlCommand::Next)),
        ),
        hw_button(
            player_label,
            snapshot.is_some(),
            player_enabled,
            palette,
            small_size,
            player_enabled.then_some(crate::app::Message::CyclePlayer),
        ),
    ]
    .spacing(8);

    let card_content = column![top_band, controls].spacing(8).padding([10, 12]);

    container(card_content)
        .width(config.width)
        .height(config.height)
        .style(move |_theme| container::Style {
            background: Some(palette.background.into()),
            border: iced::Border {
                color: palette.muted,
                width: 1.0,
                radius: 4.0.into(),
            },
            ..Default::default()
        })
        .into()
}

/// Renders a transparent surface used when `hide_on_pause` is active.
pub fn hidden_view(config: &Config) -> Element<'_, crate::app::Message> {
    container(column![])
        .width(config.width)
        .height(config.height)
        .style(|_theme| container::Style {
            background: Some(Color::TRANSPARENT.into()),
            ..Default::default()
        })
        .into()
}

/// Renders the large dot-matrix clock shown when no player is active.
pub fn clock_view<'a>(
    config: &Config,
    palette: VfdPalette,
    clock_hhmm: &'a str,
) -> Element<'a, crate::app::Message> {
    let clock_size = (config.height as f32 * 0.55).clamp(24.0, 160.0) as u32;
    container(
        text(clock_hhmm)
            .size(clock_size)
            .color(palette.cyan)
            .wrapping(Wrapping::None),
    )
    .width(config.width)
    .height(config.height)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .style(move |_theme| container::Style {
        background: Some(palette.background.into()),
        border: iced::Border {
            color: palette.muted,
            width: 1.0,
            radius: 4.0.into(),
        },
        ..Default::default()
    })
    .into()
}

/// Resolves which hardware buttons are enabled and the player label.
fn control_state(snapshot: Option<&PlayerSnapshot>) -> (bool, bool, bool, String) {
    match snapshot {
        Some(snap) => {
            let toggle_on = if snap.status == PlaybackStatus::Playing {
                snap.can_pause
            } else {
                snap.can_play
            };
            let label = if snap.available_players.len() > 1 {
                format!("{} ({})", snap.player, snap.available_players.len())
            } else {
                snap.player.clone()
            };
            (snap.can_go_previous, toggle_on, snap.can_go_next, label)
        }
        None => (false, false, false, String::from("NO PLAYER")),
    }
}

/// Creates a hardware-style button with the given properties.
fn hw_button<'a>(
    label: String,
    active: bool,
    enabled: bool,
    palette: VfdPalette,
    font_size: u32,
    on_press: Option<crate::app::Message>,
) -> Element<'a, crate::app::Message> {
    let (fg, border, bg) = if !enabled {
        (
            palette.ghost,
            palette.ghost,
            Color::from_rgba(0.0, 0.03, 0.03, 0.65),
        )
    } else if active {
        (
            palette.cyan,
            palette.cyan,
            Color::from_rgba(0.0, 0.05, 0.05, 0.75),
        )
    } else {
        (
            palette.muted,
            palette.muted,
            Color::from_rgba(0.0, 0.03, 0.03, 0.65),
        )
    };

    let btn = button(
        container(
            text(truncate_ellipsis(&label, 12))
                .size(font_size)
                .color(fg)
                .wrapping(Wrapping::None)
                .width(Length::Fill)
                .align_x(iced::alignment::Horizontal::Center),
        )
        .width(Length::Fill)
        .padding([4, 8]),
    )
    .style(move |_theme: &Theme, status| {
        let mut base = button::Style {
            background: Some(bg.into()),
            border: iced::Border {
                color: border,
                width: 1.0,
                radius: 2.0.into(),
            },
            text_color: fg,
            ..button::Style::default()
        };

        match status {
            button::Status::Hovered if enabled => {
                base.border.color = palette.cyan;
                base.text_color = palette.cyan;
            }
            button::Status::Pressed if enabled => {
                base.background = Some(Color::from_rgba(0.0, 0.07, 0.07, 0.85).into());
                base.border.color = palette.cyan;
                base.text_color = palette.cyan;
            }
            _ => {}
        }
        base
    })
    .width(Length::Fill);

    if let Some(msg) = on_press {
        btn.on_press(msg).into()
    } else {
        btn.into()
    }
}

/// Truncates a string cleanly with `…` if it exceeds `max_chars`.
pub fn truncate_ellipsis(input: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = input.chars().count();
    if count <= max_chars {
        return input.to_string();
    }
    let mut out: String = input.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

struct ArtworkPlaceholder<'a> {
    cache: &'a canvas::Cache,
    palette: VfdPalette,
    initial: Option<char>,
}

impl<Message> canvas::Program<Message> for ArtworkPlaceholder<'_> {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        let geom = self.cache.draw(renderer, bounds.size(), |frame| {
            frame.fill_rectangle(
                Point::ORIGIN,
                bounds.size(),
                Color::from_rgb(0.0, 0.04, 0.04),
            );
            let border = Path::rectangle(
                Point::new(0.5, 0.5),
                Size::new(bounds.width - 1.0, bounds.height - 1.0),
            );
            frame.stroke(
                &border,
                Stroke::default()
                    .with_color(self.palette.muted)
                    .with_width(1.0),
            );

            let cols = 12;
            let rows = 12;
            let cell = 4.0;
            let gap = 1.5;
            let offset_x = (bounds.width - (cols as f32 * (cell + gap) - gap)) / 2.0;
            let offset_y = (bounds.height - (rows as f32 * (cell + gap) - gap)) / 2.0;

            #[rustfmt::skip]
            const NOTE_MASK: [[u8; 12]; 12] = [
                [0,0,0,0,0,1,1,1,1,1,0,0],
                [0,0,0,0,0,1,1,1,1,1,0,0],
                [0,0,0,0,0,1,0,0,0,1,0,0],
                [0,0,0,0,0,1,0,0,0,1,0,0],
                [0,0,0,0,0,1,0,0,0,1,0,0],
                [0,0,0,0,0,1,0,0,0,1,0,0],
                [0,0,0,0,0,1,0,0,1,1,0,0],
                [0,0,0,1,1,1,0,1,1,1,0,0],
                [0,0,1,1,1,1,0,1,1,1,0,0],
                [0,0,1,1,1,0,0,0,1,0,0,0],
                [0,0,0,1,0,0,0,0,0,0,0,0],
                [0,0,0,0,0,0,0,0,0,0,0,0],
            ];

            let fg = if self.initial.is_some() {
                self.palette.cyan
            } else {
                self.palette.muted
            };
            for (r, row_vals) in NOTE_MASK.iter().enumerate() {
                for (c, &on) in row_vals.iter().enumerate() {
                    let x = offset_x + c as f32 * (cell + gap);
                    let y = offset_y + r as f32 * (cell + gap);
                    let color = if on == 1 { fg } else { self.palette.ghost };
                    frame.fill_rectangle(Point::new(x, y), Size::new(cell, cell), color);
                }
            }
        });
        vec![geom]
    }
}

struct DialProgress<'a> {
    cache: &'a canvas::Cache,
    mode: DialMode,
    palette: VfdPalette,
}

impl<'a> canvas::Program<crate::app::Message> for DialProgress<'a> {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        if self.mode == DialMode::Hidden {
            return Vec::new();
        }

        let geom = self.cache.draw(renderer, bounds.size(), |frame| {
            let ticks = 28;
            let step = (bounds.width - 2.0) / ticks as f32;
            for i in 0..=ticks {
                let x = 1.0 + i as f32 * step;
                let h = if i % 4 == 0 { 8.0 } else { 4.0 };
                let y = bounds.height - h - 2.0;
                frame.fill_rectangle(Point::new(x, y), Size::new(1.0, h), self.palette.muted);
            }
            if let DialMode::Determinate(p) = self.mode {
                let cursor_x = 1.0 + (bounds.width - 4.0) * p.clamp(0.0, 1.0);
                frame.fill_rectangle(
                    Point::new(cursor_x, 1.0),
                    Size::new(2.0, bounds.height - 2.0),
                    self.palette.magenta,
                );
            }
        });
        vec![geom]
    }
}

struct DancersCanvas<'a> {
    cache: &'a canvas::Cache,
    frame: u64,
    active: bool,
    palette: VfdPalette,
}

impl<'a> canvas::Program<crate::app::Message> for DancersCanvas<'a> {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        let geom = self.cache.draw(renderer, bounds.size(), |frame| {
            // 4 poses for the dancer animation (0 = base pose from Phase 1)
            const POSES: [&[&str; 16]; 4] = [
                // Pose 0: Original static pose (Phase 1)
                &[
                    "..OO....OO..",
                    "..OO....OO..",
                    "...O....O...",
                    ".OOOO..OOOO.",
                    "O.OO.OO.OO.O",
                    "O.OO....OO.O",
                    "..OO....OO..",
                    "..OO...OOOO.",
                    "..OO...OOOO.",
                    "..OO...OOOO.",
                    ".O..O..O..O.",
                    ".O..O..O..O.",
                    ".O..O..O..O.",
                    "OO..OO.OO.OO",
                    "............",
                    "............",
                ],
                // Pose 1: Arms up
                &[
                    "..OO....OO..",
                    "..OO....OO..",
                    "...O....O...",
                    ".OOOO..OOOO.",
                    "O.OO.OO.OO.O",
                    "O..........O",
                    "..OO....OO..",
                    "..OO...OOOO.",
                    "..OO...OOOO.",
                    "..OO...OOOO.",
                    ".O..O..O..O.",
                    ".O..O..O..O.",
                    ".O..O..O..O.",
                    "OO..OO.OO.OO",
                    "............",
                    "............",
                ],
                // Pose 2: Legs apart
                &[
                    "..OO....OO..",
                    "..OO....OO..",
                    "...O....O...",
                    ".OOOO..OOOO.",
                    "O.OO.OO.OO.O",
                    "O.OO....OO.O",
                    "..OO....OO..",
                    "..OO..O..OO.",
                    "..OO.O....O.",
                    "..OO...OOOO.",
                    ".O..O..O..O.",
                    ".O..O..O..O.",
                    "O....O....O.",
                    "O....O....O.",
                    "............",
                    "............",
                ],
                // Pose 3: Arms down, legs together (different from pose 0)
                &[
                    "..OO....OO..",
                    "..OO....OO..",
                    "...O....O...",
                    ".OOOO..OOOO.",
                    "O.OO.OO.OO.O",
                    "O.OO....OO.O",
                    "..OO....OO..",
                    "..OO...OOOO.",
                    "..OO...OOOO.",
                    "..OO...OOOO.",
                    ".O.........O",
                    ".O.........O",
                    "OO..OO.OO.OO",
                    "............",
                    "............",
                    "............",
                ],
            ];

            // Change pose every 8 frames (~267ms at 30fps)
            let pose_idx = if self.active {
                ((self.frame / 8) % POSES.len() as u64) as usize
            } else {
                0
            };
            let sprite = POSES[pose_idx];

            let dot = 2.5;
            let gap = 1.0;
            let offset_x = (bounds.width - (12.0 * (dot + gap) - gap)) / 2.0;
            let offset_y = (bounds.height - (16.0 * (dot + gap) - gap)) / 2.0;
            let fg = if self.active {
                self.palette.cyan
            } else {
                self.palette.muted
            };
            for (r, line) in sprite.iter().enumerate() {
                for (c, ch) in line.chars().enumerate() {
                    let color = if ch == 'O' { fg } else { self.palette.ghost };
                    frame.fill_rectangle(
                        Point::new(
                            offset_x + c as f32 * (dot + gap),
                            offset_y + r as f32 * (dot + gap),
                        ),
                        Size::new(dot, dot),
                        color,
                    );
                }
            }
        });
        vec![geom]
    }
}

struct EqualizerCanvas<'a> {
    cache: &'a canvas::Cache,
    bands: &'a [f32],
    rows: usize,
    active: bool,
    palette: VfdPalette,
}

impl<'a> canvas::Program<crate::app::Message> for EqualizerCanvas<'a> {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        use crate::audio::spectrum::{active_rows, quantize_span};

        let geom = self.cache.draw(renderer, bounds.size(), |frame| {
            let cols = self.bands.len().max(1);
            let rows = self.rows.max(2);
            let gap = 2.0;
            let cell_w = (bounds.width - gap * (cols as f32 - 1.0)) / cols as f32;
            let cell_h = (bounds.height - gap * (rows as f32 - 1.0)) / rows as f32;

            for (col, &level) in self.bands.iter().enumerate() {
                let span = if self.active {
                    quantize_span(level, rows)
                } else {
                    0
                };
                let (top_active, bot_active) = active_rows(span, rows);

                for row in 0..rows {
                    let x = col as f32 * (cell_w + gap);
                    let y = row as f32 * (cell_h + gap);
                    let is_active = self.active && row >= top_active && row <= bot_active;
                    // Outer active cells highlight in magenta once the bar expands beyond center
                    let is_peak_cap =
                        is_active && span >= 2 && (row == top_active || row == bot_active);
                    let color = if !is_active {
                        self.palette.ghost
                    } else if is_peak_cap {
                        self.palette.magenta
                    } else {
                        self.palette.cyan
                    };
                    frame.fill_rectangle(Point::new(x, y), Size::new(cell_w, cell_h), color);
                }
            }
        });
        vec![geom]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mpris::model::{PlaybackStatus, Track};
    use std::time::Instant;

    #[test]
    fn truncates_with_ellipsis_only_when_needed() {
        assert_eq!(truncate_ellipsis("Short", 10), "Short");
        assert_eq!(truncate_ellipsis("Heart 80s Radio", 10), "Heart 80s…");
        assert_eq!(truncate_ellipsis("Exact", 5), "Exact");
    }

    #[test]
    fn next_player_rotation() {
        let players = vec![
            String::from("org.mpris.MediaPlayer2.vivaldi"),
            String::from("org.mpris.MediaPlayer2.spotify"),
            String::from("org.mpris.MediaPlayer2.mpv"),
        ];

        assert_eq!(
            crate::mpris::next_player("org.mpris.MediaPlayer2.vivaldi", &players),
            Some(String::from("org.mpris.MediaPlayer2.spotify"))
        );
        assert_eq!(
            crate::mpris::next_player("org.mpris.MediaPlayer2.spotify", &players),
            Some(String::from("org.mpris.MediaPlayer2.mpv"))
        );
        assert_eq!(
            crate::mpris::next_player("org.mpris.MediaPlayer2.mpv", &players),
            Some(String::from("org.mpris.MediaPlayer2.vivaldi"))
        );
    }

    #[test]
    fn next_player_wrap_around() {
        let players = vec![
            String::from("org.mpris.MediaPlayer2.a"),
            String::from("org.mpris.MediaPlayer2.b"),
        ];

        assert_eq!(
            crate::mpris::next_player("org.mpris.MediaPlayer2.a", &players),
            Some(String::from("org.mpris.MediaPlayer2.b"))
        );
        assert_eq!(
            crate::mpris::next_player("org.mpris.MediaPlayer2.b", &players),
            Some(String::from("org.mpris.MediaPlayer2.a"))
        );
    }

    #[test]
    fn next_player_less_than_two() {
        let players = vec![String::from("org.mpris.MediaPlayer2.solo")];
        assert_eq!(
            crate::mpris::next_player("org.mpris.MediaPlayer2.solo", &players),
            None
        );
    }

    #[test]
    fn next_player_not_in_list() {
        let players = vec![
            String::from("org.mpris.MediaPlayer2.a"),
            String::from("org.mpris.MediaPlayer2.b"),
        ];
        assert_eq!(
            crate::mpris::next_player("org.mpris.MediaPlayer2.c", &players),
            None
        );
    }

    #[test]
    fn snapshot() {
        let snap = PlayerSnapshot {
            bus_name: String::from("org.mpris.MediaPlayer2.test"),
            player: String::from("TEST"),
            track: Some(Track {
                id: String::from("1"),
                title: String::from("Test Title"),
                artist: String::from("Test Artist"),
                album: String::from("Test Album"),
                length_us: 180_000_000,
                art_url: None,
            }),
            status: PlaybackStatus::Playing,
            position_us: 45_000_000,
            position_at: Instant::now(),
            rate: 1.0,
            can_play: true,
            can_pause: true,
            can_go_next: true,
            can_go_previous: true,
            can_seek: true,
            available_players: vec![],
        };

        let (mode, time_str) = dial_state(&snap, Instant::now());
        assert!(matches!(mode, DialMode::Determinate(_)));
        assert!(time_str.contains("0:45"));
        assert!(time_str.contains("3:00"));
    }

    #[test]
    fn controls_follow_can_flags_and_status() {
        let snap = PlayerSnapshot {
            bus_name: String::from("org.mpris.MediaPlayer2.test"),
            player: String::from("TEST"),
            track: Some(Track {
                id: String::from("1"),
                title: String::from("Test"),
                artist: String::new(),
                album: String::new(),
                length_us: 100_000_000,
                art_url: None,
            }),
            status: PlaybackStatus::Playing,
            position_us: 0,
            position_at: Instant::now(),
            rate: 1.0,
            can_play: true,
            can_pause: false,
            can_go_next: true,
            can_go_previous: false,
            can_seek: true,
            available_players: vec![],
        };

        let (prev, toggle, next, _) = control_state(Some(&snap));
        assert!(!prev);
        assert!(!toggle); // can_pause = false while playing
        assert!(next);
    }

    #[test]
    fn dial_hidden_when_stopped_even_with_length() {
        let snap = PlayerSnapshot {
            bus_name: String::from("org.mpris.MediaPlayer2.test"),
            player: String::from("TEST"),
            track: Some(Track {
                id: String::from("1"),
                title: String::from("Test"),
                artist: String::new(),
                album: String::new(),
                length_us: 100_000_000,
                art_url: None,
            }),
            status: PlaybackStatus::Stopped,
            position_us: 0,
            position_at: Instant::now(),
            rate: 1.0,
            can_play: true,
            can_pause: true,
            can_go_next: true,
            can_go_previous: true,
            can_seek: true,
            available_players: vec![],
        };

        let (mode, _) = dial_state(&snap, Instant::now());
        assert_eq!(mode, DialMode::Hidden);
    }

    #[test]
    fn dial_determinate_with_known_length() {
        let snap = PlayerSnapshot {
            bus_name: String::from("org.mpris.MediaPlayer2.test"),
            player: String::from("TEST"),
            track: Some(Track {
                id: String::from("1"),
                title: String::from("Test"),
                artist: String::new(),
                album: String::new(),
                length_us: 100_000_000,
                art_url: None,
            }),
            status: PlaybackStatus::Playing,
            position_us: 50_000_000,
            position_at: Instant::now(),
            rate: 1.0,
            can_play: true,
            can_pause: true,
            can_go_next: true,
            can_go_previous: true,
            can_seek: true,
            available_players: vec![],
        };

        let (mode, _) = dial_state(&snap, Instant::now());
        if let DialMode::Determinate(p) = mode {
            assert!((p - 0.5).abs() < 0.01);
        } else {
            panic!("expected determinate dial");
        }
    }

    #[test]
    fn dial_indeterminate_without_length() {
        let snap = PlayerSnapshot {
            bus_name: String::from("org.mpris.MediaPlayer2.test"),
            player: String::from("TEST"),
            track: Some(Track {
                id: String::from("1"),
                title: String::from("Test"),
                artist: String::new(),
                album: String::new(),
                length_us: 0,
                art_url: None,
            }),
            status: PlaybackStatus::Playing,
            position_us: 10_000_000,
            position_at: Instant::now(),
            rate: 1.0,
            can_play: true,
            can_pause: true,
            can_go_next: true,
            can_go_previous: true,
            can_seek: true,
            available_players: vec![],
        };

        let (mode, time_str) = dial_state(&snap, Instant::now());
        assert_eq!(mode, DialMode::Indeterminate);
        assert!(time_str.starts_with("LIVE ·"));
    }

    #[test]
    fn dial_stays_indeterminate_when_paused_without_length() {
        let snap = PlayerSnapshot {
            bus_name: String::from("org.mpris.MediaPlayer2.test"),
            player: String::from("TEST"),
            track: Some(Track {
                id: String::from("1"),
                title: String::from("Test"),
                artist: String::new(),
                album: String::new(),
                length_us: 0,
                art_url: None,
            }),
            status: PlaybackStatus::Paused,
            position_us: 10_000_000,
            position_at: Instant::now(),
            rate: 1.0,
            can_play: true,
            can_pause: true,
            can_go_next: true,
            can_go_previous: true,
            can_seek: true,
            available_players: vec![],
        };

        let (mode, time_str) = dial_state(&snap, Instant::now());
        assert_eq!(mode, DialMode::Indeterminate);
        assert!(time_str.starts_with("LIVE ·"));
    }
}
