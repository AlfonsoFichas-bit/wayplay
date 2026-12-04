mod app;
mod artwork;
mod audio;
mod error;
mod mpris;
mod ui;

use iced_layershell::application;
use iced_layershell::reexport::{Anchor, KeyboardInteractivity, Layer};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
use tracing::info;
use tracing_subscriber::EnvFilter;

use crate::ui::theme::{CARD_HEIGHT, CARD_WIDTH, VFD_FONT};

const MARGIN_RIGHT: i32 = 24;
const MARGIN_BOTTOM: i32 = 24;

fn main() -> Result<(), iced_layershell::Error> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("wayplay=info")),
        )
        .init();

    // No text input is used; skip spawning the background clipboard worker thread.
    iced_layershell::disable_clipboard();

    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| String::from("eDP-1"));
    info!(%output, width = CARD_WIDTH, height = CARD_HEIGHT, "starting wayplay");

    application(
        app::WayplayApp::default,
        app::namespace,
        app::update,
        app::view,
    )
    .style(app::style)
    .subscription(app::subscription)
    .settings(Settings {
        default_font: VFD_FONT,
        layer_settings: LayerShellSettings {
            layer: Layer::Bottom,
            anchor: Anchor::Bottom | Anchor::Right,
            size: Some((CARD_WIDTH, CARD_HEIGHT)),
            margin: (0, MARGIN_RIGHT, MARGIN_BOTTOM, 0),
            exclusive_zone: 0,
            keyboard_interactivity: KeyboardInteractivity::None,
            start_mode: StartMode::TargetScreen(output),
            events_transparent: false,
        },
        ..Default::default()
    })
    .run()
}
