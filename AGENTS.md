# wayplay - AGENTS.md

## Project Overview

**wayplay** is a Linux desktop widget designed for the Sway tiling window manager. It displays music information (currently playing track, artist, etc.) as a small overlay widget on the Sway desktop.

The project is written **entirely in Rust**. There should be no TypeScript, JavaScript, or other non-Rust code in this repository unless it is part of a build tool or test infrastructure written in Rust. Any such non-Rust code that is not essential to the Rust program should be removed.

## Code Structure & Practices

- **Separation of Responsibilities**: The codebase is organized into modular components:
  - `src/app.rs` - Main application setup and iced event loop
  - `src/artwork.rs` - Visual rendering and aesthetics
  - `src/audio.rs` - Audio metadata retrieval (via MPRIS or similar)
  - `src/config.rs` - Configuration loading and validation
  - `src/error.rs` - Error types and handling
  - `src/mpris.rs` - MPRIS2 integration for music player info
  - `src/ui.rs` - UI components and layout

- **Good Practices**:
  - Follow Rust idioms and best practices
  - Use meaningful type names and clear function signatures
  - Employ proper error handling with `thiserror` and `anyhow`
  - Use `tracing` for structured logging
  - Keep functions small and focused
  - Documentation comments on public API elements

- **Testing**:
  - Unit tests should be included in relevant modules
  - Integration tests verify the widget behaves correctly in a Sway environment
  - CI/CD pipeline should run `cargo test` on every commit

- **Dependencies**:
  - All dependencies are Rust crates specified in `Cargo.toml`
  - External non-Rust tools (like `swaymsg` for output validation) are invoked via `std::process::Command` but are not part of the codebase
  - No TypeScript, JavaScript, or other interpreted language source code should reside in `src/`

## Documentation

- Project documentation is located in the `docs/` directory:
  - `docs/README.md` - High-level project overview
  - `docs/arquitectura.md` - System architecture
  - `docs/desarrollo.md` - Development workflow
  - `docs/configuracion.md` - Configuration options
  - `docs/entorno.md` - Development environment setup
  - `docs/instalacion.md` - Installation instructions
  - `docs/interfaz.md` - UI design details
  - `docs/mpris.md` - MPRIS integration details
  - `docs/prompt-fase-3.md` - Phase 3 prompts
  - `docs/visualizador.md` - Visualizer component docs
  - `docs/decisiones.md` - Design decisions
  - `docs/vid/` - Video documentation

- All Rust code should have doc comments (`///`) for public functions, structs, and methods
- The `Cargo.toml` describes project metadata and dependencies
- Consult `docs/` for detailed guidance on building, configuring, and extending the widget

## Development Workflow

1. **Build**: `cargo build` or `cargo build --release` for production
2. **Test**: `cargo test` to run all tests
3. **Format**: `cargo fmt` to maintain consistent code style
4. **Lint**: `cargo clippy` to check for idiomatic Rust issues
5. **Documentation**: `cargo doc` to generate documentation

## What This Is NOT

- This is NOT a TypeScript/JavaScript project
- This is NOT a web-based widget
- This is NOT a general-purpose application framework
- Do not add non-Rust source files to `src/` unless they serve a clear Rust-oriented purpose
- Do not add frontend frameworks, CSS, or HTML templates

## For AI Agents

When working on this project:
- Maintain Rust idioms and project conventions
- Keep the Sway/wayland desktop widget context in mind
- Preserve the modular structure and separation of concerns
- Ensure all code remains Rust-compatible
- Reference `docs/` for architectural decisions and guidelines
- Run `cargo test` before and after making changes
- If adding new dependencies, update `Cargo.toml` and ensure they align with the project's goals