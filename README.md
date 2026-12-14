# Wayplay

Widget de música para el escritorio **Sway/Wayland**, escrito en Rust. Dibuja una
tarjeta con estética de pantalla VFD (vacuum fluorescent display) en la capa
inferior del escritorio: portada, título, artista, progreso, controles y
visualizador de audio en tiempo real.

[![crates.io](https://img.shields.io/crates/v/wayplay.svg)](https://crates.io/crates/wayplay)
[![license](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#licencia)

[▶ Ver demo del widget](https://github.com/AlfonsoFichas-bit/wayplay/blob/main/docs/vid/hero/hero-readme.mp4)

## Características

- **Metadatos MPRIS**: funciona con cualquier reproductor que exponga MPRIS2
  (Vivaldi, Firefox, Spotify, mpv, etc.).
- **Portada mini** con procesado VFD en duotono/pixelado o color original.
- **Dial de progreso** interpolado con tiempo transcurrido y duración.
- **Botonera interactiva**: anterior, −10 s, play/pausa, +10 s, siguiente y
  cambio de reproductor, respetando los flags `Can*` de MPRIS.
- **Visualizador real**: captura del monitor de PipeWire con `parec` y FFT
  (`rustfft`) en una matriz VFD de 13×8 bloques, con peak-hold.
- **Bailarines dot-matrix** animados solo mientras hay reproducción.
- **Reloj VFD** cuando no hay reproductor (`show_clock_when_idle`).
- **Configuración TOML** con recarga en caliente (excepto geometría).
- **Multi-monitor** (`output = "all"` o una salida concreta).
- **Bajo consumo**: renderizado software con `tiny-skia`, sin GPU/EGL.
- **No roba teclado** (`KeyboardInteractivity::None`) ni espacio
  (`exclusive_zone = 0`).

## Requisitos

| Requisito | Uso |
| --- | --- |
| Sway / compositor wlroots con `wlr-layer-shell` | Mostrar la superficie |
| Rust **1.89+** y Cargo | Solo para compilar o `cargo install` |
| D-Bus con reproductores MPRIS2 | Metadatos y controles |
| `parec` (PipeWire/PulseAudio) | Visualizador de audio (opcional) |
| Fuente Nerd Font (p. ej. `JetBrainsMono Nerd Font Mono`) | Glifos y tipografía |
| `swaymsg` | Validar el nombre de la salida (opcional) |

En Manjaro/Arch:

```bash
sudo pacman -S --needed base-devel pkgconf wayland libxkbcommon \
  pipewire pipewire-pulse ttf-jetbrains-mono-nerd
```

El visualizador se desactiva solo si `parec` no está disponible; el resto del
widget sigue funcionando.

## Instalación

### Desde crates.io

```bash
cargo install wayplay
```

El binario queda en `~/.cargo/bin/wayplay`. Asegúrate de que ese directorio esté
en `PATH` (`rustup` lo añade por defecto).

### Desde el código fuente

```bash
git clone https://github.com/AlfonsoFichas-bit/wayplay.git
cd wayplay

# Opción A: instalar con Cargo
cargo install --path .

# Opción B: binario manual
cargo build --release
install -Dm755 target/release/wayplay ~/.local/bin/wayplay
```

### Configuración inicial

```bash
wayplay --init-config
$EDITOR ~/.config/wayplay/config.toml
```

`--init-config` escribe la plantilla comentada en
`~/.config/wayplay/config.toml` (o `$XDG_CONFIG_HOME/wayplay/config.toml`).
No sobrescribe una configuración existente; usa `--force` para reemplazarla.

Si no existe el archivo, Wayplay arranca con valores por defecto.

### Servicio systemd de usuario

Crea `~/.config/systemd/user/wayplay.service`:

```ini
[Unit]
Description=Wayplay - music widget for the Sway wallpaper
Documentation=https://crates.io/crates/wayplay
PartOf=sway-session.target
After=sway-session.target

[Service]
Type=simple
ExecStart=%h/.cargo/bin/wayplay
Restart=on-failure
RestartSec=1
Environment=RUST_LOG=wayplay=info

[Install]
WantedBy=sway-session.target
```

Si instalaste el binario en `~/.local/bin`, cambia `ExecStart` por
`%h/.local/bin/wayplay`. Actívalo con:

```bash
systemctl --user daemon-reload
systemctl --user enable --now wayplay.service
systemctl --user status wayplay.service
```

El servicio se inicia con la sesión de Sway (`sway-session.target`) y se
reinicia si falla.

### Arranque sin systemd

Si no usas `sway-session.target`, añade a tu configuración de Sway:

```text
exec wayplay
```

### Manjaro Sway: overlay de atajos

Si el overlay de ayuda (`nwg-wrapper`) tapa el widget:

```bash
touch ~/.local/help_disabled
```

## Uso

El widget se ancla abajo a la derecha (configurable). En la capa `bottom` queda
por encima del wallpaper y por debajo de las ventanas: cuando una ventana cubre
la tarjeta, los clics van a la ventana y el widget sigue visible solo si no hay
nada encima.

### Controles

Con `controls = true`, la fila inferior recibe clics (solo esa región):

| Botón | Acción |
| --- | --- |
| `PREV` | Pista anterior (`Previous`), si `can_go_previous` |
| `-10s` | Retroceder 10 s (`Seek`), si `can_seek`; visible con ancho ≥ 480 |
| `PLAY` / `PAUSE` | Alternar reproducción según el estado |
| `+10s` | Avanzar 10 s (`Seek`), si `can_seek`; visible con ancho ≥ 480 |
| `NEXT` | Pista siguiente (`Next`), si `can_go_next` |
| Nombre del reproductor | Cicla al siguiente reproductor MPRIS si hay más de uno |

Los botones se atenúan cuando MPRIS no permite la acción. El botón central
muestra `PAUSE` mientras suena y `PLAY` en pausa.

### Comandos del servicio

```bash
systemctl --user status wayplay      # estado
systemctl --user restart wayplay     # reiniciar
systemctl --user stop wayplay        # detener
systemctl --user start wayplay       # arrancar
journalctl --user -u wayplay -f      # logs en vivo
```

### Sin reproductor

Si no hay ningún reproductor activo y `show_clock_when_idle = true`, la tarjeta
muestra un reloj VFD grande. Con `hide_on_pause = true`, la tarjeta se oculta
al pausar.

## Configuración

Archivo: `~/.config/wayplay/config.toml` (o
`$XDG_CONFIG_HOME/wayplay/config.toml`). Todas las claves son opcionales; los
valores inválidos se ignoran con un aviso en el log.

### Ejemplo completo

```toml
# Salida donde se dibuja el widget: "eDP-1", "HDMI-A-1" o "all".
output = "eDP-1"

# Tamaño de la tarjeta en píxeles lógicos.
width = 640
height = 172

# Margen desde las esquinas ancladas [derecha, abajo].
margin = [24, 24]

# Capa layer-shell: "bottom" (fondo), "top" (HUD), "background" (expert).
layer = "bottom"

# Opacidad del fondo (0.0 - 1.0).
opacity = 0.90

# Tema: "vfd", "waybar" (lee ~/.config/waybar/colors.css) o "custom".
theme = "vfd"

# Colores propios (opcionales; también sirven de respaldo).
# background = "#000808"
# ghost = "#081c1c"
# text = "#70f4e4"
# muted = "#2d7a72"
# accent = "#fc40b0"

# Tipografía.
font = "JetBrainsMono Nerd Font Mono"
font_size = 13
title_size = 18

# Portada mini.
art_size = 72
art_radius = 4
art_style = "vfd"        # "vfd" (duotono/pixelado) | "color" (original)
art_cache_dir = "~/.cache/wayplay/art"
art_cache_max_mb = 50

# Controles con puntero.
controls = true

# Visualizador y bailarines.
show_visualizer = true
show_dancers = true
visualizer_bars = 13
visualizer_rows = 8
visualizer_fps = 30
visualizer_min_hz = 40
visualizer_max_hz = 16000
visualizer_on_battery = true

# Comportamiento.
hide_on_pause = false
show_clock_when_idle = true
poll_position_ms = 1000

# Reproductor preferido (opcional). Sin valor: el que esté Playing.
# player = "vivaldi.instance2"
```

### Referencia

| Clave | Tipo | Defecto | Descripción |
| --- | --- | --- | --- |
| `output` | string | `"eDP-1"` | Salida de Sway. `"all"` crea una superficie por salida. |
| `width`, `height` | entero | `640`, `172` | Tamaño lógico de la superficie (mínimo 64). |
| `margin` | `[i32; 2]` | `[24, 24]` | Margen derecho e inferior. |
| `layer` | string | `"bottom"` | `bottom`, `top` o `background`. |
| `opacity` | float | `0.90` | Opacidad del fondo; `1.0` es opaco. |
| `theme` | string | `"vfd"` | `"vfd"`, `"waybar"` o `"custom"`. |
| `background`, `ghost`, `text`, `muted`, `accent` | color | paleta VFD | Colores en `#rrggbb` (o `#rrggbbaa`). |
| `font` | string | `JetBrainsMono Nerd Font Mono` | Familia tipográfica. |
| `font_size`, `title_size` | entero | `13`, `18` | Tamaños en píxeles lógicos. |
| `art_size` | entero | `72` | Lado de la portada mini. |
| `art_radius` | entero | `4` | Radio de esquinas de la portada. |
| `art_style` | string | `"vfd"` | `"vfd"` (duotono) o `"color"`. |
| `art_cache_dir` | string | `~/.cache/wayplay/art` | Caché de portadas. |
| `art_cache_max_mb` | entero | `50` | Límite de la caché en MB. |
| `controls` | bool | `true` | Habilita la botonera inferior. |
| `show_visualizer` | bool | `true` | Dibuja el ecualizador VFD. |
| `show_dancers` | bool | `true` | Dibuja los bailarines dot-matrix. |
| `visualizer_bars` | entero | `13` | Columnas del ecualizador (1–64). |
| `visualizer_rows` | entero | `8` | Filas por columna (2–32). |
| `visualizer_fps` | entero | `30` | Repintado máximo del visualizador (1–120). |
| `visualizer_min_hz`, `visualizer_max_hz` | entero | `40`, `16000` | Rango de frecuencias. |
| `visualizer_on_battery` | bool | `true` | Si es `false`, detiene `parec` al descargar batería. |
| `hide_on_pause` | bool | `false` | Oculta la tarjeta al pausar. |
| `show_clock_when_idle` | bool | `true` | Reloj VFD si no hay reproductor. |
| `poll_position_ms` | entero | `1000` | Sondeo de posición mientras suena (100–60000). |
| `player` | string | — | Fuerza un reproductor por nombre de bus MPRIS. |

### Temas

1. **`vfd`** (defecto): paleta VFD cian/magenta.
2. **`waybar`**: lee `@define-color` de `~/.config/waybar/colors.css`
   (respeta `XDG_CONFIG_HOME`). Útil para seguir el theme switcher de Manjaro.
3. **`custom`**: usa los colores definidos en el propio `config.toml`.

Si hay cualquier color explícito en el archivo, se usan esos y se completan los
que falten con la paleta VFD.

### Multi-monitor

- `output = "eDP-1"` dibuja solo en esa salida y recibe clics allí.
- `output = "all"` dibuja una superficie por monitor, pero **los clics solo se
  registran en la primera**; en las demás la tarjeta es click-through.

Al arrancar se valida el nombre contra `swaymsg -t get_outputs -r` y se avisa si
no existe.

### Recarga en caliente

Se recargan automáticamente (cada ~2 s):

- `~/.config/wayplay/config.toml`
- `~/.config/waybar/colors.css` (si `theme = "waybar"`)

Cambios que requieren reiniciar el servicio: `width`, `height`, `margin`,
`layer`, `output` y `font`.

```bash
systemctl --user restart wayplay
```

### Ejemplos

Solo texto y progreso:

```toml
width = 360
height = 96
show_visualizer = false
art_size = 64
```

HUD siempre visible:

```toml
layer = "top"
opacity = 0.92
margin = [24, 72]
```

Ahorro en batería:

```toml
visualizer_on_battery = false
```

Forzar reproductor:

```toml
player = "vivaldi.instance2"
```

## Línea de comandos

```text
wayplay [OUTPUT] [OPTIONS]
```

| Argumento / opción | Descripción |
| --- | --- |
| `OUTPUT` | Sobrescribe `output` de la config (`eDP-1`, `HDMI-A-1`, `all`). |
| `--init-config` | Escribe la plantilla en `~/.config/wayplay/config.toml` y sale. |
| `--force` | Permite sobrescribir con `--init-config`. |
| `-h`, `--help` | Muestra la ayuda. |
| `-V`, `--version` | Muestra la versión. |

## Solución de problemas

| Síntoma | Causa probable | Solución |
| --- | --- | --- |
| `failed to connect to Wayland` | Servicio sin entorno de sesión | Ejecutar dentro de Sway; revisar `PartOf/After=sway-session.target` |
| No se ve la tarjeta | Ventana encima, capa o tamaño | Probar `layer = "top"`, revisar `width/height`; comprobar con `grim` |
| Aparece bajo `swaybg` | Orden de capas | Usar `bottom` (no `background`) |
| No detecta música | Sin reproductor MPRIS o pausado | `playerctl -l`; `busctl --user list \| grep -i mpris` |
| Sin visualizador | `parec` ausente o en pausa | Instalar `pipewire-pulse`/`pulseaudio-utils` |
| El overlay tapa el widget | `nwg-wrapper` de Manjaro | `touch ~/.local/help_disabled` y recargar |
| CPU alta en pausa | Visualizador activo | Bajar `visualizer_fps` o `show_visualizer = false` |

Comprobación visual con una captura:

```bash
grim /tmp/wayplay.png
```

## Desarrollo

```bash
cargo build            # compilar
cargo test             # pruebas
cargo fmt              # formato
cargo clippy --all-targets
cargo run              # ejecutar en primer plano dentro de Sway
```

El proyecto está organizado por responsabilidades en `src/`:

| Ruta | Responsabilidad |
| --- | --- |
| `src/main.rs` | Arranque, CLI, geometría layer-shell y validación de salida |
| `src/app.rs` | Estado, bucle iced, suscripciones y mensajes |
| `src/config.rs` | Carga/validación TOML y recarga en caliente |
| `src/mpris/` | Descubrimiento y cliente MPRIS2 |
| `src/audio/` | Captura `parec` y análisis FFT |
| `src/artwork.rs` | Descarga, caché y procesado de portadas |
| `src/ui/` | Tarjeta VFD, tema y componentes visuales |
| `src/power.rs` | Detección de batería |

## Documentación

La documentación detallada está en [`docs/`](docs/README.md):

- [Instalación](docs/instalacion.md)
- [Configuración](docs/configuracion.md)
- [Arquitectura](docs/arquitectura.md)
- [Interfaz](docs/interfaz.md)
- [MPRIS](docs/mpris.md)
- [Visualizador](docs/visualizador.md)
- [Desarrollo](docs/desarrollo.md)

## Licencia

Distribuido bajo **MIT OR Apache-2.0**. Puedes elegir cualquiera de las dos:

- [LICENSE-MIT](LICENSE-MIT)
- [LICENSE-APACHE](LICENSE-APACHE)
