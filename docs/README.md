# Wayplay

Widget de música para el fondo de pantalla de **Manjaro Sway**, escrito en Rust.

> **Estado:** Fases 0–4 implementadas (2026-12-04). La tarjeta VFD incluye metadatos MPRIS, portada, dial de progreso interpolado, botonera interactiva y visualizador con audio real (FFT de 13 bandas × 8 filas y bailarines). La configuración `~/.config/wayplay/config.toml` se aplica al arranque (tamaño, posición, capa, tema VFD/Waybar, salida, controles y visualizador) y el repo incluye la unidad systemd y un `config.toml` de ejemplo.

## Qué es

Wayplay muestra la portada, el título, el artista, el progreso, los controles y un visualizador de la canción que se esté reproduciendo. Lo hace en una superficie **wlr-layer-shell** en la capa `bottom`: encima del wallpaper (`swaybg`) y debajo de las ventanas normales. Lee la información de **cualquier reproductor que exponga MPRIS** (Vivaldi, Spotify, mpv, etc.).

No es una TUI: no usa `ratatui` ni vive dentro de una terminal. Es una ventana Wayland sin bordes, transparente y con entrada de teclado desactivada.

## Rasgos principales

| Rasgo | Decisión |
| --- | --- |
| Interfaz | `iced` 0.14 + `iced_layershell` 0.19.1 (estética VFD estilo [radio-vfd.mp4](vid/radio/radio-vfd.mp4)) |
| Renderer | `tiny-skia` (software, sin GPU/EGL) |
| Capa | `bottom` (fondo visible, ventanas por encima) |
| Datos | MPRIS sobre D-Bus con `zbus` |
| Reproductores | Todos los que expongan MPRIS; prioriza el que esté `Playing` |
| Visualizador | Captura del monitor de PipeWire + FFT (`rustfft`) en matriz VFD |
| Configuración | TOML en `~/.config/wayplay/config.toml` |
| Arranque | Servicio `systemd --user` ligado a `sway-session.target` |

## Inicio rápido

### Desde crates.io

```bash
# 1. Toolchain (si rustc/cargo no están instalados)
rustup default stable

# 2. Instalar el binario en ~/.cargo/bin/wayplay
cargo install wayplay

# 3. Crear una configuración comentada y editarla
wayplay --init-config
$EDITOR ~/.config/wayplay/config.toml

# 4. Probarlo en primer plano dentro de Sway
wayplay
```

El binario instalado no incluye el servicio systemd; si quieres arrancarlo con la
sesión, crea `~/.config/systemd/user/wayplay.service` con
`ExecStart=%h/.cargo/bin/wayplay` y actívalo:

```bash
systemctl --user daemon-reload
systemctl --user enable --now wayplay.service
```

### Desde el repositorio

```bash
# 1. Toolchain (si rustc/cargo no están instalados)
rustup default stable

# 2. Compilar e instalar
cd ~/TGZ/source/wayplay
cargo build --release
install -Dm755 target/release/wayplay ~/.local/bin/wayplay

# 3. Configuración y unidad systemd de ejemplo
mkdir -p ~/.config/wayplay ~/.config/systemd/user
cp config/config.toml ~/.config/wayplay/config.toml
cp systemd/wayplay.service ~/.config/systemd/user/wayplay.service

# 4. Ocultar el overlay de atajos de Manjaro Sway
touch ~/.local/help_disabled

# 5. Arrancar con la sesión
systemctl --user daemon-reload
systemctl --user enable --now wayplay.service
```

## Índice de documentación

- [entorno.md](entorno.md) — estado real del equipo: Sway, salidas, Waybar, MPRIS, PipeWire, fuentes y dependencias.
- [arquitectura.md](arquitectura.md) — componentes, flujo de datos, hilos y superficie layer-shell.
- [decisiones.md](decisiones.md) — decisiones de diseño y por qué se descartaron otras opciones.
- [instalacion.md](instalacion.md) — toolchain, compilación, servicio systemd y integración en Sway.
- [configuracion.md](configuracion.md) — referencia completa de `config.toml`.
- [mpris.md](mpris.md) — descubrimiento de reproductores, propiedades, señales y portada.
- [interfaz.md](interfaz.md) — layout de la tarjeta, tema, fuentes, regiones de entrada y rendimiento.
- [visualizador.md](visualizador.md) — captura de audio, FFT, bandas y ciclo de vida.
- [desarrollo.md](desarrollo.md) — fases, criterios de aceptación, pruebas y solución de problemas.

## Convenciones

- Los documentos están en español.
- `~` se refiere al usuario `rook`; las rutas del equipo de destino se escriben literalmente cuando importan.
- Todo lo marcado como **planificado** debe confirmarse al implementar; las versiones de crates y la API de `iced_layershell` se fijaron verificando crates.io y la documentación del proyecto el 2026-12-01.
