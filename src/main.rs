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

/// Command-line options accepted by the binary.
#[derive(Debug, Default, PartialEq, Eq)]
struct CliArgs {
    /// Optional Sway output override; `all` means every monitor.
    output: Option<String>,
    /// Write the bundled example config and exit.
    init_config: bool,
    /// Allow `--init-config` to replace an existing file.
    force: bool,
}

/// What the binary should do after parsing arguments.
#[derive(Debug, PartialEq, Eq)]
enum CliAction {
    Run(CliArgs),
    Help,
    Version,
}

/// Parses CLI arguments, keeping the historical positional `OUTPUT` behavior.
fn parse_args<I, S>(args: I) -> Result<CliAction, String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut cli = CliArgs::default();
    for arg in args {
        let arg = arg.into();
        match arg.as_str() {
            "-h" | "--help" => return Ok(CliAction::Help),
            "-V" | "--version" => return Ok(CliAction::Version),
            "--init-config" => cli.init_config = true,
            "--force" => cli.force = true,
            other if other.starts_with('-') => {
                return Err(format!("unknown option `{other}`"));
            }
            other => {
                if cli.output.replace(other.to_string()).is_some() {
                    return Err(String::from("more than one OUTPUT argument"));
                }
            }
        }
    }
    Ok(CliAction::Run(cli))
}

fn print_help() {
    println!(
        "wayplay {}\n\
         Music widget for the Sway wallpaper (MPRIS + audio visualizer).\n\
         \n\
         Usage: wayplay [OUTPUT] [OPTIONS]\n\
         \n\
         Arguments:\n\
         \x20 OUTPUT  Sway output name (e.g. eDP-1, HDMI-A-1) or \"all\"\n\
         \n\
         Options:\n\
         \x20     --init-config  Write the commented default config to\n\
         \x20                    ~/.config/wayplay/config.toml and exit\n\
         \x20     --force        Overwrite an existing config created by --init-config\n\
         \x20 -h, --help         Print this help\n\
         \x20 -V, --version      Print version",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() -> Result<(), iced_layershell::Error> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("wayplay=info")),
        )
        .init();

    let cli = match parse_args(std::env::args().skip(1)) {
        Ok(CliAction::Help) => {
            print_help();
            return Ok(());
        }
        Ok(CliAction::Version) => {
            println!("wayplay {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Ok(CliAction::Run(cli)) => cli,
        Err(err) => {
            eprintln!("wayplay: {err}\n");
            print_help();
            std::process::exit(2);
        }
    };

    if cli.init_config {
        return match config::init_config(cli.force) {
            Ok(path) => {
                println!("wayplay: wrote default config to {}", path.display());
                println!("Edit it and restart wayplay (or the systemd service).");
                Ok(())
            }
            Err(err) => {
                eprintln!("wayplay: could not write config: {err}");
                std::process::exit(1);
            }
        };
    }

    // No text input is used; skip spawning the background clipboard worker thread.
    iced_layershell::disable_clipboard();

    let mut config = config::load_config();
    let cli_output = cli.output;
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
    use super::{CliAction, CliArgs, parse_args, sway_outputs_contain};

    #[test]
    fn matches_compact_and_pretty_sway_outputs_json() {
        let compact = r#"[{"id":3,"type":"output","name":"eDP-1","active":true}]"#;
        let pretty = "{\n  \"name\": \"HDMI-A-1\",\n  \"active\": true\n}";

        assert!(sway_outputs_contain(compact, "eDP-1"));
        assert!(!sway_outputs_contain(compact, "eDP-10"));
        assert!(sway_outputs_contain(pretty, "HDMI-A-1"));
        assert!(!sway_outputs_contain(pretty, "HDMI-A-2"));
    }

    #[test]
    fn parses_run_help_and_init_flags() {
        assert_eq!(
            parse_args(["HDMI-A-1"]).expect("output"),
            CliAction::Run(CliArgs {
                output: Some(String::from("HDMI-A-1")),
                ..CliArgs::default()
            })
        );
        assert_eq!(
            parse_args(["--init-config", "--force"]).expect("init"),
            CliAction::Run(CliArgs {
                init_config: true,
                force: true,
                ..CliArgs::default()
            })
        );
        assert_eq!(parse_args(["-h"]).expect("help"), CliAction::Help);
        assert_eq!(
            parse_args(["--version"]).expect("version"),
            CliAction::Version
        );
        assert!(parse_args(["--unknown"]).is_err());
        assert!(parse_args(["eDP-1", "HDMI-A-1"]).is_err());
    }
}
