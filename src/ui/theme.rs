use iced::{Color, Font};

pub const CARD_WIDTH: u32 = 640;
pub const CARD_HEIGHT: u32 = 172;
pub const ART_SIZE: u32 = 72;
pub const ART_RADIUS: u32 = 4;

pub const VFD_FONT: Font = Font::with_name("JetBrainsMono Nerd Font Mono");

/// Color palette for the VFD display.
#[derive(Debug, Clone, Copy)]
pub struct VfdPalette {
    pub background: Color,
    pub ghost: Color,
    pub muted: Color,
    pub cyan: Color,
    pub magenta: Color,
}

impl Default for VfdPalette {
    fn default() -> Self {
        Self {
            background: Color::from_rgba(0.0, 8.0 / 255.0, 8.0 / 255.0, 0.90),
            ghost: Color::from_rgb(8.0 / 255.0, 28.0 / 255.0, 28.0 / 255.0),
            muted: Color::from_rgb(45.0 / 255.0, 122.0 / 255.0, 114.0 / 255.0),
            cyan: Color::from_rgb(112.0 / 255.0, 244.0 / 255.0, 228.0 / 255.0),
            magenta: Color::from_rgb(252.0 / 255.0, 64.0 / 255.0, 176.0 / 255.0),
        }
    }
}
