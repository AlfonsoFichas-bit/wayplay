mod app;
mod artwork;
mod audio;
mod config;
mod error;
mod mpris;
mod ui;

use std::process::Command;

use iced::Font;
use iced_layershell::daemon;
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

fn main() -> Result<(), iced_layershell::Error> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("wayplay=info")),
        )
        .init();

    // No text input is used; skip spawning the background clipboard worker thread.
    iced_layershell::disable_clipboard();

    let mut config = config::load_config();
    if let Some(output) = std::env::args().nth(1) {
        info!(%output, "output overridden from CLI");
        config.output = output;
    }
    validate_output(&config.output);

    let start_mode = if config.output.eq_ignore_ascii_case("all") {
        StartMode::AllScreens
    } else {
        StartMode::TargetScreen(config.output.clone())
    };

    info!(
        output = %config.output,
        width = config.width,
        height = config.height,
        layer = ?config.layer,
        theme = ?config.theme,
        "starting wayplay"
    );

    let font_name: &'static str = Box::leak(config.font.clone().into_boxed_str());
    let font = Font::with_name(font_name);
    let boot_config = config.clone();

    daemon(
        move || {
            (
                app::WayplayApp::new(boot_config.clone()),
                iced::Task::none(),
            )
        },
        app::namespace,
        app::update,
        app::view,
    )
    .style(app::style)
    .subscription(app::subscription)
    .settings(Settings {
        default_font: font,
        default_text_size: iced::Pixels(config.font_size as f32),
        layer_settings: LayerShellSettings {
            layer: config.layer,
            anchor: Anchor::Bottom | Anchor::Right,
            size: Some((config.width, config.height)),
            margin: (0, config.margin[0], config.margin[1], 0),
            exclusive_zone: 0,
            keyboard_interactivity: KeyboardInteractivity::None,
            start_mode,
            events_transparent: false,
        },
        ..Default::default()
    })
    .run()
}

/// Warns when the configured output is not present in Sway. `all` is always valid.
fn validate_output(output: &str) {
    if output.eq_ignore_ascii_case("all") {
        return;
    }

    let result = Command::new("swaymsg")
        .args(["-t", "get_outputs", "-r"])
        .output();
    match result {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let needle = format!("\"name\": \"{output}\"");
            if !stdout.contains(&needle) {
                warn!(%output, "configured output not found in Sway; the surface may not appear");
            }
        }
        Ok(out) => warn!(
            %output,
            status = ?out.status,
            "swaymsg get_outputs failed; cannot validate output"
        ),
        Err(err) => warn!(%output, error = %err, "swaymsg not available; cannot validate output"),
    }
}
