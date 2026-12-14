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
    pub clock: canvas::Cache,
}

impl CardCaches {
    pub fn invalidate_all(&mut self) {
        self.art_placeholder.clear();
        self.dial.clear();
        self.dancers.clear();
        self.equalizer.clear();
        self.clock.clear();
    }

    pub fn invalidate_dial(&mut self) {
        self.dial.clear();
    }

    pub fn invalidate_visualizer(&mut self) {
        self.dancers.clear();
        self.equalizer.clear();
    }

    pub fn invalidate_clock(&mut self) {
        self.clock.clear();
    }
}

/// Step size in microseconds for the hardware seek buttons (±10 seconds).
const SEEK_STEP_US: i64 = 10_000_000;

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

/// Estimates max visible characters for `(title, subtitle)` based on card geometry and fonts.
fn metadata_char_limits(config: &Config) -> (usize, usize) {
    let has_viz_panel = config.show_dancers || config.show_visualizer;
    let inner_w = config.width.saturating_sub(24) as f32;
    let art_space = config.art_size as f32 + 12.0;
    let avail = (inner_w - art_space).max(80.0);
    let meta_w = if has_viz_panel {
        ((avail - 12.0).max(60.0)) * (6.0 / 11.0)
    } else {
        avail
    };
    let title_chars = ((meta_w / (config.title_size as f32 * 0.68)).floor() as usize).clamp(8, 80);
    let sub_chars = ((meta_w / (config.font_size as f32 * 0.63)).floor() as usize).clamp(12, 120);
    (title_chars, sub_chars)
}

/// Computes the canvas height for dancers and equalizer so compact cards never clip.
fn visualizer_canvas_height(config: &Config) -> u32 {
    let controls_h = if config.controls { 42_u32 } else { 0_u32 };
    let header_and_padding = 54_u32;
    config
        .height
        .saturating_sub(controls_h + header_and_padding)
        .clamp(28, 76)
}

/// Borrowed visualizer state for rendering a single frame.
pub struct VisualizerView<'a> {
    pub bands: &'a [f32],
    pub peaks: &'a [f32],
    pub active: bool,
    pub dance_frame: u64,
}

/// Borrowed inputs required to render the main VFD player card.
pub struct CardView<'a> {
    pub snapshot: Option<&'a PlayerSnapshot>,
    pub artwork: Option<&'a image::Handle>,
    pub clock_hhmm: &'a str,
    pub now: Instant,
    pub config: &'a Config,
    pub palette: VfdPalette,
    pub caches: &'a CardCaches,
    pub visualizer: VisualizerView<'a>,
}

/// Renders the VFD player card for the current MPRIS snapshot and artwork handle.
pub fn view<'a>(input: CardView<'a>) -> Element<'a, crate::app::Message> {
    let CardView {
        snapshot,
        artwork,
        clock_hhmm,
        now,
        config,
        palette,
        caches,
        visualizer,
    } = input;
    let audio_bands = visualizer.bands;
    let audio_peaks = visualizer.peaks;
    let visualizer_active = visualizer.active;
    let dance_frame = visualizer.dance_frame;

    let is_playing = snapshot.is_some_and(|s| s.status == PlaybackStatus::Playing);
    let art_size = config.art_size;
    let small_size = config.font_size.saturating_sub(2).max(8);
    let normal_size = config.font_size;
    let title_size = config.title_size;
    let has_viz_panel = config.show_dancers || config.show_visualizer;
    let (title_limit, subtitle_limit) = metadata_char_limits(config);

    let art_widget: Element<'a, crate::app::Message> = match artwork {
        Some(handle) => image(handle.clone())
            .width(art_size)
            .height(art_size)
            .into(),
        None => Canvas::new(ArtworkPlaceholder {
            cache: &caches.art_placeholder,
            palette,
            radius: config.art_radius,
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
                    truncate_ellipsis(&t.title, title_limit),
                    truncate_ellipsis(&t.subtitle(), subtitle_limit),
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

    let badge_text = if is_playing { "STEREO" } else { "MPRIS" };

    let header_row: Element<'a, crate::app::Message> = if has_viz_panel {
        text(header_left)
            .size(small_size)
            .color(palette.muted)
            .wrapping(Wrapping::None)
            .into()
    } else {
        // Compact/minimalist layout without visualizer: show badge and clock inline.
        row![
            text(header_left)
                .size(small_size)
                .color(palette.muted)
                .wrapping(Wrapping::None),
            container(
                row![
                    text(badge_text)
                        .size(small_size)
                        .color(if is_playing {
                            palette.magenta
                        } else {
                            palette.muted
                        })
                        .wrapping(Wrapping::None),
                    text(clock_hhmm)
                        .size(small_size)
                        .color(palette.cyan)
                        .wrapping(Wrapping::None),
                ]
                .spacing(8),
            )
            .width(Length::Fill)
            .align_x(iced::alignment::Horizontal::Right),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    };

    let metadata_and_dial = column![
        header_row,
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
    .width(if has_viz_panel {
        Length::FillPortion(6)
    } else {
        Length::Fill
    });

    let mut top_items: Vec<Element<'a, crate::app::Message>> =
        vec![art_widget, metadata_and_dial.into()];

    if has_viz_panel {
        let viz_height = visualizer_canvas_height(config);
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
                .height(viz_height)
                .into(),
            );
        }
        if config.show_visualizer {
            viz_row.push(
                Canvas::new(EqualizerCanvas {
                    cache: &caches.equalizer,
                    bands: audio_bands,
                    peaks: audio_peaks,
                    rows: config.visualizer_rows,
                    active: visualizer_active,
                    palette,
                })
                .width(Length::Fill)
                .height(viz_height)
                .into(),
            );
        }
        if !viz_row.is_empty() {
            dancers_and_eq = dancers_and_eq.push(row(viz_row).spacing(8));
        }
        top_items.push(dancers_and_eq.into());
    }

    let top_band = row(top_items)
        .spacing(12)
        .align_y(Alignment::Center)
        .height(Length::Fill);

    let mut card_content = column![top_band].spacing(8).padding([10, 12]);

    if config.controls {
        let (can_prev, can_toggle, can_next, can_seek, player_label) = control_state(snapshot);
        let player_enabled = snapshot.is_some_and(|s| s.available_players.len() > 1);
        let show_seek = config.width >= 480;

        let mut buttons: Vec<Element<'a, crate::app::Message>> = vec![hw_button(
            String::from("PREV"),
            false,
            can_prev,
            palette,
            small_size,
            Length::FillPortion(2),
            can_prev.then_some(crate::app::Message::Control(ControlCommand::Previous)),
        )];

        if show_seek {
            buttons.push(hw_button(
                String::from("-10s"),
                false,
                can_seek,
                palette,
                small_size,
                Length::FillPortion(1),
                can_seek.then_some(crate::app::Message::Control(ControlCommand::Seek(
                    -SEEK_STEP_US,
                ))),
            ));
        }

        buttons.push(hw_button(
            String::from(if is_playing { "PAUSE" } else { "PLAY" }),
            is_playing,
            can_toggle,
            palette,
            small_size,
            Length::FillPortion(2),
            can_toggle.then_some(crate::app::Message::Control(ControlCommand::PlayPause)),
        ));

        if show_seek {
            buttons.push(hw_button(
                String::from("+10s"),
                false,
                can_seek,
                palette,
                small_size,
                Length::FillPortion(1),
                can_seek.then_some(crate::app::Message::Control(ControlCommand::Seek(
                    SEEK_STEP_US,
                ))),
            ));
        }

        buttons.push(hw_button(
            String::from("NEXT"),
            false,
            can_next,
            palette,
            small_size,
            Length::FillPortion(2),
            can_next.then_some(crate::app::Message::Control(ControlCommand::Next)),
        ));

        buttons.push(hw_button(
            player_label,
            snapshot.is_some(),
            player_enabled,
            palette,
            small_size,
            Length::FillPortion(3),
            player_enabled.then_some(crate::app::Message::CyclePlayer),
        ));

        card_content = card_content.push(row(buttons).spacing(6));
    }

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

/// Renders the large VFD dot-matrix clock shown when no player is active.
pub fn clock_view<'a>(
    config: &Config,
    palette: VfdPalette,
    clock_hhmm: &'a str,
    caches: &'a CardCaches,
) -> Element<'a, crate::app::Message> {
    container(
        Canvas::new(VfdClockCanvas {
            cache: &caches.clock,
            time_str: clock_hhmm,
            palette,
        })
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(config.width)
    .height(config.height)
    .padding([10, 14])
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

/// Resolves which hardware buttons are enabled (`prev`, `toggle`, `next`, `seek`) and the player label.
fn control_state(snapshot: Option<&PlayerSnapshot>) -> (bool, bool, bool, bool, String) {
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
            (
                snap.can_go_previous,
                toggle_on,
                snap.can_go_next,
                snap.can_seek,
                label,
            )
        }
        None => (false, false, false, false, String::from("NO PLAYER")),
    }
}

/// Blends two colors linearly with an explicit output alpha.
fn mix_color(from: Color, to: Color, t: f32, alpha: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color {
        r: from.r + (to.r - from.r) * t,
        g: from.g + (to.g - from.g) * t,
        b: from.b + (to.b - from.b) * t,
        a: alpha.clamp(0.0, 1.0),
    }
}

/// Creates a hardware-style button with the given properties.
fn hw_button<'a>(
    label: String,
    active: bool,
    enabled: bool,
    palette: VfdPalette,
    font_size: u32,
    width: Length,
    on_press: Option<crate::app::Message>,
) -> Element<'a, crate::app::Message> {
    let (fg, border, bg) = if !enabled {
        (
            palette.ghost,
            palette.ghost,
            mix_color(palette.background, palette.ghost, 0.15, 0.65),
        )
    } else if active {
        (
            palette.cyan,
            palette.cyan,
            mix_color(palette.background, palette.ghost, 0.50, 0.75),
        )
    } else {
        (
            palette.muted,
            palette.muted,
            mix_color(palette.background, palette.ghost, 0.25, 0.65),
        )
    };
    let pressed_bg = mix_color(palette.background, palette.muted, 0.20, 0.85);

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
        .padding([4, 6]),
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
                base.background = Some(pressed_bg.into());
                base.border.color = palette.cyan;
                base.text_color = palette.cyan;
            }
            _ => {}
        }
        base
    })
    .width(width);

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
    radius: u32,
    initial: Option<char>,
}

fn rounded_rect_path(origin: Point, size: Size, radius: f32) -> Path {
    let r = radius.min(size.width / 2.0).min(size.height / 2.0);
    if r <= 0.0 {
        return Path::rectangle(origin, size);
    }
    let x0 = origin.x;
    let y0 = origin.y;
    let x1 = x0 + size.width;
    let y1 = y0 + size.height;
    Path::new(|b| {
        b.move_to(Point::new(x0 + r, y0));
        b.line_to(Point::new(x1 - r, y0));
        b.quadratic_curve_to(Point::new(x1, y0), Point::new(x1, y0 + r));
        b.line_to(Point::new(x1, y1 - r));
        b.quadratic_curve_to(Point::new(x1, y1), Point::new(x1 - r, y1));
        b.line_to(Point::new(x0 + r, y1));
        b.quadratic_curve_to(Point::new(x0, y1), Point::new(x0, y1 - r));
        b.line_to(Point::new(x0, y0 + r));
        b.quadratic_curve_to(Point::new(x0, y0), Point::new(x0 + r, y0));
        b.close();
    })
}

/// Normalizes common accented Latin characters to uppercase ASCII for dot-matrix glyphs.
fn normalize_initial(ch: char) -> Option<char> {
    let mapped = match ch.to_ascii_uppercase() {
        c @ ('A'..='Z' | '0'..='9') => c,
        'Á' | 'À' | 'Ä' | 'Â' | 'Ã' | 'Å' | 'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'A',
        'É' | 'È' | 'Ë' | 'Ê' | 'é' | 'è' | 'ë' | 'ê' => 'E',
        'Í' | 'Ì' | 'Ï' | 'Î' | 'í' | 'ì' | 'ï' | 'î' => 'I',
        'Ó' | 'Ò' | 'Ö' | 'Ô' | 'Õ' | 'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'O',
        'Ú' | 'Ù' | 'Ü' | 'Û' | 'ú' | 'ù' | 'ü' | 'û' => 'U',
        'Ñ' | 'ñ' => 'N',
        'Ç' | 'ç' => 'C',
        _ => return None,
    };
    Some(mapped)
}

/// Returns a 5×7 dot-matrix bitmap (5 bits per row, MSB on the left) for A–Z and 0–9.
fn dot_matrix_glyph(ch: char) -> Option<[u8; 7]> {
    let key = normalize_initial(ch)?;
    let glyph = match key {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        _ => return None,
    };
    Some(glyph)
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
            let bg_color = mix_color(self.palette.background, self.palette.ghost, 0.30, 1.0);
            let bg_path = rounded_rect_path(Point::ORIGIN, bounds.size(), self.radius as f32);
            frame.fill(&bg_path, bg_color);

            let border = rounded_rect_path(
                Point::new(0.5, 0.5),
                Size::new(
                    (bounds.width - 1.0).max(1.0),
                    (bounds.height - 1.0).max(1.0),
                ),
                (self.radius as f32 - 0.5).max(0.0),
            );
            frame.stroke(
                &border,
                Stroke::default()
                    .with_color(self.palette.muted)
                    .with_width(1.0),
            );

            let side = bounds.width.min(bounds.height);
            let inner = (side - 10.0).max(10.0);

            if let Some(glyph) = self.initial.and_then(dot_matrix_glyph) {
                // 7×9 VFD dot-matrix grid with a 1-dot ghost margin around the 5×7 initial.
                let cols = 7_usize;
                let rows = 9_usize;
                let gap = (inner * 0.03).clamp(1.0, 3.0);
                let cell = ((inner - gap * (rows as f32 - 1.0)) / rows as f32).max(1.0);
                let grid_w = cols as f32 * (cell + gap) - gap;
                let grid_h = rows as f32 * (cell + gap) - gap;
                let offset_x = (bounds.width - grid_w) / 2.0;
                let offset_y = (bounds.height - grid_h) / 2.0;

                for r in 0..rows {
                    for c in 0..cols {
                        let on = if (1..=7).contains(&r) && (1..=5).contains(&c) {
                            let bit = 1_u8 << (5 - c);
                            (glyph[r - 1] & bit) != 0
                        } else {
                            false
                        };
                        let color = if on {
                            self.palette.cyan
                        } else {
                            self.palette.ghost
                        };
                        frame.fill_rectangle(
                            Point::new(
                                offset_x + c as f32 * (cell + gap),
                                offset_y + r as f32 * (cell + gap),
                            ),
                            Size::new(cell, cell),
                            color,
                        );
                    }
                }
            } else {
                let cols = 12_usize;
                let rows = 12_usize;
                let gap = (inner * 0.024).clamp(1.0, 2.5);
                let cell = ((inner - gap * (cols as f32 - 1.0)) / cols as f32).max(1.0);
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
    peaks: &'a [f32],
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
                let peak_level = self.peaks.get(col).copied().unwrap_or(level).max(level);
                let span = if self.active {
                    quantize_span(level, rows)
                } else {
                    0
                };
                let peak_span = if self.active {
                    quantize_span(peak_level, rows)
                } else {
                    0
                };
                let (top_active, bot_active) = active_rows(span, rows);
                let (top_peak, bot_peak) = active_rows(peak_span, rows);

                for row in 0..rows {
                    let x = col as f32 * (cell_w + gap);
                    let y = row as f32 * (cell_h + gap);
                    let is_active =
                        self.active && span > 0 && row >= top_active && row <= bot_active;
                    // Peak-hold caps highlight in magenta at the outer edge of the held peak.
                    let is_peak_cap = self.active
                        && peak_span >= 1
                        && (row == top_peak || row == bot_peak)
                        && (peak_span > span || span >= 2);
                    let color = if is_peak_cap {
                        self.palette.magenta
                    } else if is_active {
                        self.palette.cyan
                    } else {
                        self.palette.ghost
                    };
                    frame.fill_rectangle(Point::new(x, y), Size::new(cell_w, cell_h), color);
                }
            }
        });
        vec![geom]
    }
}

struct VfdClockCanvas<'a> {
    cache: &'a canvas::Cache,
    time_str: &'a str,
    palette: VfdPalette,
}

impl<'a> canvas::Program<crate::app::Message> for VfdClockCanvas<'a> {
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
            // Build character slots: digits are 5 cols wide, ':' is 2 cols wide, 1-col gap between.
            let chars: Vec<char> = self.time_str.chars().collect();
            let mut total_cols = 2_usize; // 1-dot left & right ghost margin
            for (idx, &ch) in chars.iter().enumerate() {
                if idx > 0 {
                    total_cols += 1;
                }
                total_cols += if ch == ':' { 2 } else { 5 };
            }
            let total_rows = 9_usize; // 7-dot glyph height + 1-dot top/bottom ghost margin

            let gap = (bounds.height.min(bounds.width) * 0.018).clamp(1.2, 3.0);
            let cell_w = (bounds.width - gap * (total_cols as f32 - 1.0)) / total_cols as f32;
            let cell_h = (bounds.height - gap * (total_rows as f32 - 1.0)) / total_rows as f32;
            let cell = cell_w.min(cell_h).max(2.0);
            let grid_w = total_cols as f32 * (cell + gap) - gap;
            let grid_h = total_rows as f32 * (cell + gap) - gap;
            let offset_x = (bounds.width - grid_w) / 2.0;
            let offset_y = (bounds.height - grid_h) / 2.0;

            // Paint background ghost matrix.
            for r in 0..total_rows {
                for c in 0..total_cols {
                    frame.fill_rectangle(
                        Point::new(
                            offset_x + c as f32 * (cell + gap),
                            offset_y + r as f32 * (cell + gap),
                        ),
                        Size::new(cell, cell),
                        self.palette.ghost,
                    );
                }
            }

            // Paint glowing digits and magenta colon.
            let mut col_cursor = 1_usize;
            for (idx, &ch) in chars.iter().enumerate() {
                if idx > 0 {
                    col_cursor += 1;
                }
                if ch == ':' {
                    for r in [2_usize, 3, 5, 6] {
                        for dc in 0..2 {
                            frame.fill_rectangle(
                                Point::new(
                                    offset_x + (col_cursor + dc) as f32 * (cell + gap),
                                    offset_y + r as f32 * (cell + gap),
                                ),
                                Size::new(cell, cell),
                                self.palette.magenta,
                            );
                        }
                    }
                    col_cursor += 2;
                } else {
                    if let Some(glyph) = dot_matrix_glyph(ch) {
                        for (gr, &row_bits) in glyph.iter().enumerate() {
                            for gc in 0..5 {
                                let bit = 1_u8 << (4 - gc);
                                if (row_bits & bit) != 0 {
                                    frame.fill_rectangle(
                                        Point::new(
                                            offset_x + (col_cursor + gc) as f32 * (cell + gap),
                                            offset_y + (gr + 1) as f32 * (cell + gap),
                                        ),
                                        Size::new(cell, cell),
                                        self.palette.cyan,
                                    );
                                }
                            }
                        }
                    }
                    col_cursor += 5;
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

        let (prev, toggle, next, seek, _) = control_state(Some(&snap));
        assert!(!prev);
        assert!(!toggle); // can_pause = false while playing
        assert!(next);
        assert!(seek);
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

    #[test]
    fn dot_matrix_glyph_supports_alphanumeric_and_accents() {
        assert!(dot_matrix_glyph('A').is_some());
        assert!(dot_matrix_glyph('z').is_some());
        assert!(dot_matrix_glyph('7').is_some());
        assert_eq!(dot_matrix_glyph('á'), dot_matrix_glyph('A'));
        assert_eq!(dot_matrix_glyph('ñ'), dot_matrix_glyph('N'));
        assert!(dot_matrix_glyph('♪').is_none());
    }

    #[test]
    fn metadata_limits_adapt_to_card_width_and_visualizer() {
        let default_cfg = Config::default();
        let (title_def, sub_def) = metadata_char_limits(&default_cfg);
        assert!((20..=26).contains(&title_def));
        assert!((30..=38).contains(&sub_def));

        let no_viz_cfg = Config {
            show_visualizer: false,
            show_dancers: false,
            ..Config::default()
        };
        let (title_wide, sub_wide) = metadata_char_limits(&no_viz_cfg);
        assert!(title_wide > title_def);
        assert!(sub_wide > sub_def);

        let compact_cfg = Config {
            width: 360,
            height: 96,
            controls: false,
            show_visualizer: false,
            show_dancers: false,
            art_size: 64,
            ..Config::default()
        };
        assert!(visualizer_canvas_height(&compact_cfg) < visualizer_canvas_height(&default_cfg));
        let (title_compact, _) = metadata_char_limits(&compact_cfg);
        assert!(title_compact >= 16);
    }
}
