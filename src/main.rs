mod app;
mod artwork;
mod audio;
mod config;
mod error;
mod mpris;
mod power;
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
    let cli_output = std::env::args().nth(1);
    if let Some(output) = cli_output.as_ref() {
        info!(%output, "output overridden from CLI");
        config.output = output.clone();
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
                app::WayplayApp::new(boot_config.clone(), cli_output.clone()),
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
            if !sway_outputs_contain(&stdout, output) {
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

/// Checks whether a `swaymsg -t get_outputs -r` JSON payload contains `"name": "<output>"`
/// with or without whitespace around the colon.
fn sway_outputs_contain(json: &str, target: &str) -> bool {
    let mut rest = json;
    while let Some(idx) = rest.find("\"name\"") {
        rest = &rest[idx + "\"name\"".len()..];
        let trimmed = rest.trim_start();
        let Some(after_colon) = trimmed.strip_prefix(':') else {
            continue;
        };
        let after_colon = after_colon.trim_start();
        let Some(chars) = after_colon.strip_prefix('"').map(str::chars) else {
            continue;
        };

        let mut value = String::new();
        let mut escaped = false;
        let mut closed = false;
        for ch in chars {
            if escaped {
                value.push(ch);
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                closed = true;
                break;
            } else {
                value.push(ch);
            }
        }

        if closed && value == target {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::sway_outputs_contain;

    #[test]
    fn matches_compact_and_pretty_sway_outputs_json() {
        let compact = r#"[{"id":3,"type":"output","name":"eDP-1","active":true}]"#;
        let pretty = "{\n  \"name\": \"HDMI-A-1\",\n  \"active\": true\n}";

        assert!(sway_outputs_contain(compact, "eDP-1"));
        assert!(!sway_outputs_contain(compact, "eDP-10"));
        assert!(sway_outputs_contain(pretty, "HDMI-A-1"));
        assert!(!sway_outputs_contain(pretty, "HDMI-A-2"));
    }
}
