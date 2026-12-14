use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use futures_util::{SinkExt, Stream};
use iced::Color;
use iced_layershell::reexport::Layer;
use serde::Deserialize;
use tracing::{debug, info, warn};

use crate::artwork::{ArtStyle, default_cache_dir};
use crate::ui::theme::{ART_RADIUS, ART_SIZE, CARD_HEIGHT, CARD_WIDTH, VfdPalette};

const MIN_CARD_DIM: u32 = 64;

/// Commented example configuration bundled into the binary for `--init-config`.
pub const DEFAULT_CONFIG_TOML: &str = include_str!("../config/config.toml");

/// Theme mode selected in `config.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Vfd,
    Waybar,
    Custom,
}

/// Validated runtime configuration resolved from `~/.config/wayplay/config.toml`.
#[derive(Debug, Clone)]
pub struct Config {
    pub output: String,
    pub width: u32,
    pub height: u32,
    /// `[right, bottom]` margins in logical pixels.
    pub margin: [i32; 2],
    pub layer: Layer,
    pub opacity: f32,
    pub theme: ThemeMode,
    /// True if any palette color key was explicitly set in `config.toml`.
    pub has_custom_colors: bool,
    pub background: Color,
    pub ghost: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub font: String,
    pub font_size: u32,
    pub title_size: u32,
    pub art_size: u32,
    pub art_radius: u32,
    pub art_style: ArtStyle,
    pub art_cache_dir: PathBuf,
    pub art_cache_max_mb: u64,
    pub controls: bool,
    pub show_visualizer: bool,
    pub show_dancers: bool,
    pub visualizer_bars: usize,
    pub visualizer_rows: usize,
    pub visualizer_fps: u32,
    pub visualizer_min_hz: f32,
    pub visualizer_max_hz: f32,
    pub visualizer_on_battery: bool,
    pub hide_on_pause: bool,
    pub show_clock_when_idle: bool,
    pub poll_position_ms: u64,
    pub player: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        let vfd = VfdPalette::default();
        let opacity = 0.90_f32;
        Self {
            output: String::from("eDP-1"),
            width: CARD_WIDTH,
            height: CARD_HEIGHT,
            margin: [24, 24],
            layer: Layer::Bottom,
            opacity,
            theme: ThemeMode::Vfd,
            has_custom_colors: false,
            background: with_alpha(Color::from_rgb8(0x00, 0x08, 0x08), opacity),
            ghost: vfd.ghost,
            text: vfd.cyan,
            muted: vfd.muted,
            accent: vfd.magenta,
            font: String::from("JetBrainsMono Nerd Font Mono"),
            font_size: 13,
            title_size: 18,
            art_size: ART_SIZE,
            art_radius: ART_RADIUS,
            art_style: ArtStyle::Vfd,
            art_cache_dir: default_cache_dir(),
            art_cache_max_mb: 50,
            controls: true,
            show_visualizer: true,
            show_dancers: true,
            visualizer_bars: 13,
            visualizer_rows: 8,
            visualizer_fps: 30,
            visualizer_min_hz: 40.0,
            visualizer_max_hz: 16_000.0,
            visualizer_on_battery: true,
            hide_on_pause: false,
            show_clock_when_idle: true,
            poll_position_ms: 1000,
            player: None,
        }
    }
}

/// Returns `~/.config/wayplay/config.toml` respecting `XDG_CONFIG_HOME`.
pub fn default_config_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("wayplay").join("config.toml");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home)
            .join(".config")
            .join("wayplay")
            .join("config.toml");
    }
    PathBuf::from("config.toml")
}

/// Writes [`DEFAULT_CONFIG_TOML`] to `path`, creating parent directories as needed.
///
/// Refuses to overwrite an existing file unless `force` is true, so running
/// `wayplay --init-config` twice never destroys user tweaks by accident.
pub fn write_default_config_to(path: &Path, force: bool) -> std::io::Result<()> {
    if path.exists() && !force {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!(
                "{} already exists (pass --force to overwrite)",
                path.display()
            ),
        ));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, DEFAULT_CONFIG_TOML)
}

/// Creates the default user config at [`default_config_path`].
///
/// Returns the path that was written so callers can print it.
pub fn init_config(force: bool) -> std::io::Result<PathBuf> {
    let path = default_config_path();
    write_default_config_to(&path, force)?;
    Ok(path)
}

/// Returns `~/.config/waybar/colors.css` respecting `XDG_CONFIG_HOME`.
pub fn default_waybar_colors_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("waybar").join("colors.css");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home)
            .join(".config")
            .join("waybar")
            .join("colors.css");
    }
    PathBuf::from("colors.css")
}

/// Parses `@define-color name #rrggbb;` declarations from a Waybar CSS file.
pub fn parse_waybar_colors(contents: &str) -> HashMap<String, Color> {
    let mut colors = HashMap::new();
    for line in contents.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("@define-color") else {
            continue;
        };
        let rest = rest
            .split_once(';')
            .map_or(rest, |(before, _)| before)
            .trim();
        let mut parts = rest.splitn(2, char::is_whitespace);
        let Some(name) = parts.next() else {
            continue;
        };
        let Some(value) = parts.next() else {
            continue;
        };
        if let Some(color) = parse_hex_color(value.trim()) {
            colors.insert(name.to_string(), color);
        }
    }
    colors
}

/// Builds a VFD palette from Waybar's `colors.css`, if the required colors exist.
pub fn parse_waybar_palette(contents: &str) -> Option<VfdPalette> {
    let colors = parse_waybar_colors(contents);
    let background = colors
        .get("background_color")
        .or_else(|| colors.get("theme_bg_color"))
        .or_else(|| colors.get("theme_base_color"))?;
    let text = colors
        .get("theme_text_color")
        .or_else(|| colors.get("theme_fg_color"))?;
    let accent = colors
        .get("theme_selected_bg_color")
        .or_else(|| colors.get("accent_color"))
        .or_else(|| colors.get("error_color"))
        .copied()
        .unwrap_or_else(|| VfdPalette::default().magenta);

    Some(VfdPalette {
        background: *background,
        ghost: blend(*background, *text, 0.10),
        muted: blend(*background, *text, 0.55),
        cyan: *text,
        magenta: accent,
    })
}

/// Loads and parses `~/.config/waybar/colors.css`.
pub fn load_waybar_palette() -> Option<VfdPalette> {
    let path = default_waybar_colors_path();
    match fs::read_to_string(&path) {
        Ok(contents) => parse_waybar_palette(&contents),
        Err(err) => {
            debug!(path = %path.display(), error = %err, "failed to read Waybar colors.css");
            None
        }
    }
}

fn blend(from: Color, to: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color {
        r: from.r + (to.r - from.r) * t,
        g: from.g + (to.g - from.g) * t,
        b: from.b + (to.b - from.b) * t,
        a: 1.0,
    }
}

impl Config {
    /// Resolves the final palette, honoring `theme = "waybar"` when no explicit colors are set.
    pub fn resolve_palette(&self) -> VfdPalette {
        let mut palette = VfdPalette {
            background: self.background,
            ghost: self.ghost,
            muted: self.muted,
            cyan: self.text,
            magenta: self.accent,
        };

        if self.theme == ThemeMode::Waybar
            && !self.has_custom_colors
            && let Some(waybar) = load_waybar_palette()
        {
            palette = waybar;
            palette.background = with_alpha(waybar.background, self.opacity);
        }

        palette
    }
}

/// Loads `~/.config/wayplay/config.toml`, falling back to defaults if missing or invalid.
pub fn load_config() -> Config {
    load_config_from_path(&default_config_path())
}

/// Loads configuration from an explicit path.
pub fn load_config_from_path(path: &Path) -> Config {
    if !path.exists() {
        debug!(path = %path.display(), "config file not found; using defaults");
        return Config::default();
    }

    match fs::read_to_string(path) {
        Ok(contents) => parse_config_str(&contents),
        Err(err) => {
            warn!(path = %path.display(), error = %err, "failed to read config.toml; using defaults");
            Config::default()
        }
    }
}

/// Snapshot of a file's existence, size, and modification timestamp for polling watches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = fs::metadata(path).ok()?;
    Some(FileStamp {
        len: meta.len(),
        modified: meta.modified().ok(),
    })
}

/// Watches `config.toml` and `~/.config/waybar/colors.css` for changes (including atomic
/// renames) and emits newly resolved `(Config, VfdPalette)` pairs.
pub fn config_watch_subscription() -> impl Stream<Item = (Config, VfdPalette)> + Send + 'static {
    iced::stream::channel(4, async move |mut output| {
        let config_path = default_config_path();
        let waybar_path = default_waybar_colors_path();

        let mut last_config_stamp = file_stamp(&config_path);
        let mut last_waybar_stamp = file_stamp(&waybar_path);

        let mut ticker = tokio::time::interval(Duration::from_secs(2));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // Consume the immediate initial tick.
        ticker.tick().await;

        loop {
            ticker.tick().await;
            let cfg_stamp = file_stamp(&config_path);
            let wb_stamp = file_stamp(&waybar_path);

            let config_changed = cfg_stamp != last_config_stamp;
            let waybar_changed = wb_stamp != last_waybar_stamp;
            if !config_changed && !waybar_changed {
                continue;
            }

            last_config_stamp = cfg_stamp;
            last_waybar_stamp = wb_stamp;

            let cfg = load_config_from_path(&config_path);
            if !config_changed && (cfg.theme != ThemeMode::Waybar || cfg.has_custom_colors) {
                continue;
            }

            let palette = cfg.resolve_palette();
            info!(
                config_changed,
                waybar_changed,
                theme = ?cfg.theme,
                "reloaded configuration"
            );
            if output.send((cfg, palette)).await.is_err() {
                break;
            }
        }
    })
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawConfig {
    output: Option<toml::Value>,
    width: Option<toml::Value>,
    height: Option<toml::Value>,
    margin: Option<toml::Value>,
    layer: Option<toml::Value>,
    opacity: Option<toml::Value>,
    theme: Option<toml::Value>,
    background: Option<toml::Value>,
    ghost: Option<toml::Value>,
    text: Option<toml::Value>,
    muted: Option<toml::Value>,
    accent: Option<toml::Value>,
    font: Option<toml::Value>,
    font_size: Option<toml::Value>,
    title_size: Option<toml::Value>,
    art_size: Option<toml::Value>,
    art_radius: Option<toml::Value>,
    art_style: Option<toml::Value>,
    art_cache_dir: Option<toml::Value>,
    art_cache_max_mb: Option<toml::Value>,
    controls: Option<toml::Value>,
    show_visualizer: Option<toml::Value>,
    show_dancers: Option<toml::Value>,
    visualizer_bars: Option<toml::Value>,
    visualizer_rows: Option<toml::Value>,
    visualizer_fps: Option<toml::Value>,
    visualizer_min_hz: Option<toml::Value>,
    visualizer_max_hz: Option<toml::Value>,
    visualizer_on_battery: Option<toml::Value>,
    hide_on_pause: Option<toml::Value>,
    show_clock_when_idle: Option<toml::Value>,
    poll_position_ms: Option<toml::Value>,
    player: Option<toml::Value>,
}

/// Parses a TOML string into a validated `Config`, logging warnings on invalid entries.
pub fn parse_config_str(contents: &str) -> Config {
    let table: toml::Table = match toml::from_str(contents) {
        Ok(t) => t,
        Err(err) => {
            warn!(error = %err, "invalid TOML syntax in config.toml; using defaults");
            return Config::default();
        }
    };

    const KNOWN_KEYS: &[&str] = &[
        "output",
        "width",
        "height",
        "margin",
        "layer",
        "opacity",
        "theme",
        "background",
        "ghost",
        "text",
        "muted",
        "accent",
        "font",
        "font_size",
        "title_size",
        "art_size",
        "art_radius",
        "art_style",
        "art_cache_dir",
        "art_cache_max_mb",
        "controls",
        "show_visualizer",
        "show_dancers",
        "visualizer_bars",
        "visualizer_rows",
        "visualizer_fps",
        "visualizer_min_hz",
        "visualizer_max_hz",
        "visualizer_on_battery",
        "hide_on_pause",
        "show_clock_when_idle",
        "poll_position_ms",
        "player",
    ];
    for key in table.keys() {
        if !KNOWN_KEYS.contains(&key.as_str()) {
            warn!(%key, "unknown key in config.toml; ignoring");
        }
    }

    let raw: RawConfig = match toml::Value::Table(table).try_into() {
        Ok(r) => r,
        Err(err) => {
            warn!(error = %err, "failed to map config.toml table; using defaults");
            return Config::default();
        }
    };

    let mut cfg = Config::default();

    if let Some(s) = take_non_empty_str(raw.output, "output") {
        cfg.output = s;
    }

    if let Some(w) = take_u32(raw.width, "width") {
        if w >= MIN_CARD_DIM {
            cfg.width = w;
        } else {
            warn!(
                width = w,
                min = MIN_CARD_DIM,
                "width below minimum; using default"
            );
        }
    }

    if let Some(h) = take_u32(raw.height, "height") {
        if h >= MIN_CARD_DIM {
            cfg.height = h;
        } else {
            warn!(
                height = h,
                min = MIN_CARD_DIM,
                "height below minimum; using default"
            );
        }
    }

    if let Some(val) = raw.margin {
        match val.try_into::<[i32; 2]>() {
            Ok(m) => cfg.margin = m,
            Err(_) => {
                warn!("invalid `margin` in config.toml (expected [right, bottom]); using default")
            }
        }
    }

    if let Some(layer_str) = take_non_empty_str(raw.layer, "layer") {
        match layer_str.to_ascii_lowercase().as_str() {
            "bottom" => cfg.layer = Layer::Bottom,
            "top" => cfg.layer = Layer::Top,
            "background" => cfg.layer = Layer::Background,
            other => warn!(layer = %other, "invalid `layer` in config.toml; using \"bottom\""),
        }
    }

    if let Some(op) = take_f32(raw.opacity, "opacity") {
        if !(0.0..=1.0).contains(&op) {
            warn!(opacity = op, "opacity out of 0.0..=1.0 range; clamping");
        }
        cfg.opacity = op.clamp(0.0, 1.0);
    }

    if let Some(theme_str) = take_non_empty_str(raw.theme, "theme") {
        match theme_str.to_ascii_lowercase().as_str() {
            "vfd" => cfg.theme = ThemeMode::Vfd,
            "waybar" => cfg.theme = ThemeMode::Waybar,
            "custom" => cfg.theme = ThemeMode::Custom,
            other => warn!(theme = %other, "invalid `theme` in config.toml; using \"vfd\""),
        }
    }

    let mut base_bg = Color::from_rgb8(0x00, 0x08, 0x08);
    if let Some(c) = take_color(raw.background, "background") {
        base_bg = c;
        cfg.has_custom_colors = true;
    }
    cfg.background = with_alpha(base_bg, cfg.opacity);

    if let Some(c) = take_color(raw.ghost, "ghost") {
        cfg.ghost = c;
        cfg.has_custom_colors = true;
    }
    if let Some(c) = take_color(raw.text, "text") {
        cfg.text = c;
        cfg.has_custom_colors = true;
    }
    if let Some(c) = take_color(raw.muted, "muted") {
        cfg.muted = c;
        cfg.has_custom_colors = true;
    }
    if let Some(c) = take_color(raw.accent, "accent") {
        cfg.accent = c;
        cfg.has_custom_colors = true;
    }

    if let Some(f) = take_non_empty_str(raw.font, "font") {
        cfg.font = f;
    }
    if let Some(fs) = take_u32(raw.font_size, "font_size")
        && fs >= 6
    {
        cfg.font_size = fs;
    }
    if let Some(ts) = take_u32(raw.title_size, "title_size")
        && ts >= 8
    {
        cfg.title_size = ts;
    }

    if let Some(asize) = take_u32(raw.art_size, "art_size") {
        if (16..=512).contains(&asize) {
            cfg.art_size = asize;
        } else {
            warn!(
                art_size = asize,
                "art_size out of 16..=512 range; using default"
            );
        }
    }
    if let Some(arad) = take_u32(raw.art_radius, "art_radius") {
        cfg.art_radius = arad.min(cfg.art_size / 2);
    }
    if let Some(style_str) = take_non_empty_str(raw.art_style, "art_style") {
        match style_str.to_ascii_lowercase().as_str() {
            "vfd" => cfg.art_style = ArtStyle::Vfd,
            "color" => cfg.art_style = ArtStyle::Color,
            other => warn!(art_style = %other, "invalid `art_style`; using \"vfd\""),
        }
    }
    if let Some(dir_str) = take_non_empty_str(raw.art_cache_dir, "art_cache_dir") {
        cfg.art_cache_dir = expand_tilde(&dir_str);
    }
    if let Some(mb) = take_u32(raw.art_cache_max_mb, "art_cache_max_mb") {
        cfg.art_cache_max_mb = u64::from(mb.max(1));
    }

    if let Some(b) = take_bool(raw.controls, "controls") {
        cfg.controls = b;
    }
    if let Some(b) = take_bool(raw.show_visualizer, "show_visualizer") {
        cfg.show_visualizer = b;
    }
    if let Some(b) = take_bool(raw.show_dancers, "show_dancers") {
        cfg.show_dancers = b;
    }

    if let Some(bars) = take_u32(raw.visualizer_bars, "visualizer_bars") {
        if (1..=64).contains(&bars) {
            cfg.visualizer_bars = bars as usize;
        } else {
            warn!(
                visualizer_bars = bars,
                "visualizer_bars out of 1..=64; using default"
            );
        }
    }
    if let Some(rows) = take_u32(raw.visualizer_rows, "visualizer_rows") {
        if (2..=32).contains(&rows) {
            cfg.visualizer_rows = rows as usize;
        } else {
            warn!(
                visualizer_rows = rows,
                "visualizer_rows out of 2..=32; using default"
            );
        }
    }
    if let Some(fps) = take_u32(raw.visualizer_fps, "visualizer_fps") {
        if (1..=120).contains(&fps) {
            cfg.visualizer_fps = fps;
        } else {
            warn!(
                visualizer_fps = fps,
                "visualizer_fps out of 1..=120; using default"
            );
        }
    }

    let min_hz =
        take_f32(raw.visualizer_min_hz, "visualizer_min_hz").unwrap_or(cfg.visualizer_min_hz);
    let max_hz =
        take_f32(raw.visualizer_max_hz, "visualizer_max_hz").unwrap_or(cfg.visualizer_max_hz);
    if min_hz >= 10.0 && max_hz > min_hz && max_hz <= 24_000.0 {
        cfg.visualizer_min_hz = min_hz;
        cfg.visualizer_max_hz = max_hz;
    } else {
        warn!(
            min_hz,
            max_hz, "invalid visualizer frequency range; using 40..16000 Hz"
        );
    }

    if let Some(b) = take_bool(raw.visualizer_on_battery, "visualizer_on_battery") {
        cfg.visualizer_on_battery = b;
    }
    if let Some(b) = take_bool(raw.hide_on_pause, "hide_on_pause") {
        cfg.hide_on_pause = b;
    }
    if let Some(b) = take_bool(raw.show_clock_when_idle, "show_clock_when_idle") {
        cfg.show_clock_when_idle = b;
    }
    if let Some(ms) = take_u32(raw.poll_position_ms, "poll_position_ms") {
        cfg.poll_position_ms = u64::from(ms.clamp(100, 60_000));
    }
    if let Some(p) = take_non_empty_str(raw.player, "player") {
        cfg.player = Some(p);
    }

    cfg
}

/// Parses `#rrggbb` or `#rrggbbaa` hex colors into `iced::Color`.
pub fn parse_hex_color(raw: &str) -> Option<Color> {
    let hex = raw.trim().strip_prefix('#')?;
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Color::from_rgb8(r, g, b))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(Color::from_rgba8(r, g, b, f32::from(a) / 255.0))
        }
        _ => None,
    }
}

pub fn with_alpha(mut color: Color, alpha: f32) -> Color {
    color.a = alpha.clamp(0.0, 1.0);
    color
}

pub fn expand_tilde(input: &str) -> PathBuf {
    if let Some(rest) = input.strip_prefix("~/")
        && let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home).join(rest);
    }
    if input == "~"
        && let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home);
    }
    PathBuf::from(input)
}

fn take_non_empty_str(val: Option<toml::Value>, key: &str) -> Option<String> {
    let val = val?;
    match val.as_str() {
        Some(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(_) => {
            warn!(%key, "empty string in config.toml; using default");
            None
        }
        None => {
            warn!(%key, "expected string in config.toml; using default");
            None
        }
    }
}

fn take_bool(val: Option<toml::Value>, key: &str) -> Option<bool> {
    let val = val?;
    match val.as_bool() {
        Some(b) => Some(b),
        None => {
            warn!(%key, "expected boolean in config.toml; using default");
            None
        }
    }
}

fn take_u32(val: Option<toml::Value>, key: &str) -> Option<u32> {
    let val = val?;
    match val.as_integer().and_then(|n| u32::try_from(n).ok()) {
        Some(n) => Some(n),
        None => {
            warn!(%key, "expected positive integer in config.toml; using default");
            None
        }
    }
}

fn take_f32(val: Option<toml::Value>, key: &str) -> Option<f32> {
    let val = val?;
    if let Some(f) = val.as_float() {
        return Some(f as f32);
    }
    if let Some(i) = val.as_integer() {
        return Some(i as f32);
    }
    warn!(%key, "expected number in config.toml; using default");
    None
}

fn take_color(val: Option<toml::Value>, key: &str) -> Option<Color> {
    let s = take_non_empty_str(val, key)?;
    match parse_hex_color(&s) {
        Some(c) => Some(c),
        None => {
            warn!(%key, value = %s, "invalid hex color (expected #rrggbb); using default");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_toml_yields_exact_defaults() {
        let cfg = parse_config_str("");
        assert_eq!(cfg.output, "eDP-1");
        assert_eq!(cfg.width, 640);
        assert_eq!(cfg.height, 172);
        assert_eq!(cfg.margin, [24, 24]);
        assert_eq!(cfg.layer, Layer::Bottom);
        assert!((cfg.opacity - 0.90).abs() < 1e-5);
        assert_eq!(cfg.theme, ThemeMode::Vfd);
        assert!(!cfg.has_custom_colors);
        assert_eq!(cfg.art_style, ArtStyle::Vfd);
        assert!(cfg.controls);
        assert!(cfg.show_visualizer);
        assert!(cfg.show_dancers);
        assert_eq!(cfg.visualizer_bars, 13);
        assert_eq!(cfg.visualizer_rows, 8);
        assert_eq!(cfg.visualizer_fps, 30);
        assert!(cfg.player.is_none());
    }

    #[test]
    fn bundled_example_config_matches_defaults() {
        let cfg = parse_config_str(include_str!("../config/config.toml"));
        let default = Config::default();
        assert_eq!(cfg.output, default.output);
        assert_eq!(cfg.width, default.width);
        assert_eq!(cfg.height, default.height);
        assert_eq!(cfg.margin, default.margin);
        assert_eq!(cfg.layer, default.layer);
        assert!((cfg.opacity - default.opacity).abs() < 1e-5);
        assert_eq!(cfg.theme, default.theme);
        assert_eq!(cfg.font, default.font);
        assert_eq!(cfg.font_size, default.font_size);
        assert_eq!(cfg.title_size, default.title_size);
        assert_eq!(cfg.art_size, default.art_size);
        assert_eq!(cfg.art_radius, default.art_radius);
        assert_eq!(cfg.art_style, default.art_style);
        assert_eq!(cfg.art_cache_max_mb, default.art_cache_max_mb);
        assert_eq!(cfg.controls, default.controls);
        assert_eq!(cfg.show_visualizer, default.show_visualizer);
        assert_eq!(cfg.show_dancers, default.show_dancers);
        assert_eq!(cfg.visualizer_bars, default.visualizer_bars);
        assert_eq!(cfg.visualizer_rows, default.visualizer_rows);
        assert_eq!(cfg.visualizer_fps, default.visualizer_fps);
        assert_eq!(cfg.visualizer_on_battery, default.visualizer_on_battery);
        assert_eq!(cfg.hide_on_pause, default.hide_on_pause);
        assert_eq!(cfg.show_clock_when_idle, default.show_clock_when_idle);
        assert_eq!(cfg.poll_position_ms, default.poll_position_ms);
    }

    #[test]
    fn malformed_syntax_falls_back_to_defaults() {
        let broken = "width = [unclosed\nlayer = ???";
        let cfg = parse_config_str(broken);
        assert_eq!(cfg.width, 640);
        assert_eq!(cfg.height, 172);
        assert_eq!(cfg.layer, Layer::Bottom);
    }

    #[test]
    fn invalid_single_keys_preserve_valid_neighbors() {
        let partial = "\
            output = \"HDMI-A-1\"\n\
            width = 32\n\
            height = 200\n\
            opacity = 1.8\n\
            layer = \"floating_invalid\"\n\
            theme = \"waybar\"\n\
            art_style = \"color\"\n\
            controls = \"not_a_bool\"\n\
            visualizer_on_battery = false\n\
            player = \"vivaldi.instance2\"\n";
        let cfg = parse_config_str(partial);
        assert_eq!(cfg.output, "HDMI-A-1");
        assert_eq!(cfg.width, 640);
        assert_eq!(cfg.height, 200);
        assert!((cfg.opacity - 1.0).abs() < 1e-5);
        assert_eq!(cfg.layer, Layer::Bottom);
        assert_eq!(cfg.theme, ThemeMode::Waybar);
        assert_eq!(cfg.art_style, ArtStyle::Color);
        assert!(cfg.controls);
        assert!(!cfg.visualizer_on_battery);
        assert_eq!(cfg.player.as_deref(), Some("vivaldi.instance2"));
    }

    #[test]
    fn custom_hex_colors_apply_and_set_flag() {
        let custom = "opacity = 0.75\nbackground = \"#112233\"\naccent = \"#ff00aa\"\n";
        let cfg = parse_config_str(custom);
        assert!(cfg.has_custom_colors);
        assert!((cfg.background.a - 0.75).abs() < 1e-5);
        assert_eq!(cfg.accent, Color::from_rgb8(0xff, 0x00, 0xaa));
    }

    #[test]
    fn parses_hex_color_formats() {
        assert_eq!(
            parse_hex_color("#70f4e4"),
            Some(Color::from_rgb8(0x70, 0xf4, 0xe4))
        );
        assert!(parse_hex_color("#70f4e480").is_some());
        assert!(parse_hex_color("70f4e4").is_none());
        assert!(parse_hex_color("#zzzzzz").is_none());
    }

    #[test]
    fn parses_waybar_palette() {
        let css = "\
            /* generated */\n\
            @define-color theme_bg_color #141a1b;\n\
            @define-color theme_text_color #eeeeee;\n\
            @define-color theme_selected_bg_color #88ad62;\n";
        let palette = parse_waybar_palette(css).expect("palette");
        assert_eq!(palette.background, Color::from_rgb8(0x14, 0x1a, 0x1b));
        assert_eq!(palette.cyan, Color::from_rgb8(0xee, 0xee, 0xee));
        assert_eq!(palette.magenta, Color::from_rgb8(0x88, 0xad, 0x62));
        assert!(palette.ghost.r > palette.background.r);
        assert!(palette.muted.r > palette.ghost.r);
    }

    #[test]
    fn waybar_palette_requires_background_and_text() {
        assert!(parse_waybar_palette("@define-color accent_color #ff00aa;").is_none());
        assert!(parse_waybar_palette("").is_none());
    }

    #[test]
    fn parses_waybar_colors_with_inline_comments() {
        let css = "\
            @define-color theme_bg_color #141a1b; /* background */\n\
            @define-color theme_text_color #eeeeee; /* foreground */\n\
            @define-color accent_color #fc40b0; /* accent */\n";
        let palette = parse_waybar_palette(css).expect("palette with inline comments");
        assert_eq!(palette.background, Color::from_rgb8(0x14, 0x1a, 0x1b));
        assert_eq!(palette.cyan, Color::from_rgb8(0xee, 0xee, 0xee));
        assert_eq!(palette.magenta, Color::from_rgb8(0xfc, 0x40, 0xb0));
    }

    #[test]
    fn writes_default_config_and_refuses_overwrite_without_force() {
        let dir = std::env::temp_dir().join(format!("wayplay-init-{}", std::process::id()));
        let path = dir.join("nested").join("config.toml");
        let _ = fs::remove_dir_all(&dir);

        write_default_config_to(&path, false).expect("initial write");
        let contents = fs::read_to_string(&path).expect("read config");
        assert!(contents.contains("visualizer_on_battery"));
        assert_eq!(
            parse_config_str(&contents).width,
            Config::default().width,
            "bundled config must match defaults"
        );

        let err = write_default_config_to(&path, false).expect_err("must not overwrite");
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);

        write_default_config_to(&path, true).expect("forced overwrite");
        let _ = fs::remove_dir_all(&dir);
    }
}
