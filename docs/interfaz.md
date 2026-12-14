# Interfaz

El diseño visual toma como referencia la estética de pantalla VFD de [vid/radio/radio-vfd.mp4](vid/radio/radio-vfd.mp4), adaptada a un reproductor MPRIS con portada en versión mini.

## Layout de la tarjeta

Superficie de 640×172 píxeles lógicos, anclada abajo a la derecha con 24 px de margen:

```text
┌────────────────────────────────────────────────────────────────────────────┐
│ ┌────────┐  VIVALDI · PLAYING                      MPRIS [STEREO]   15:54  │
│ │  MINI  │  TÍTULO EN MATRIZ DE PUNTOS····     ╭──╮  ▅ ▅ ▆ ▇ ▇ ▆ ▅ ▅ ▄ ▄  │
│ │  ART   │  Artista · Álbum                    │💃│  ▆ ▇ ▇ █ █ ▇ ▆ ▆ ▅ ▅  │
│ │ 72×72  │                                     │🕺│  ▆ ▇ ▇ █ █ ▇ ▆ ▆ ▅ ▅  │
│ │  VFD   │  | | | | | ┃ | | | | |   1:23/3:45  ╰──╯  ▃ ▄ ▅ ▆ ▆ ▅ ▄ ▄ ▃ ▃  │
│ └────────┘  [ ⏮ PREV ]   [ ⏯ PLAY/PAUSE ]   [ ⏭ NEXT ]   [ ⟳ PLAYER ]    │
└────────────────────────────────────────────────────────────────────────────┘
```

- **Fondo:** `#000808` con opacidad `0.90` y sutil retícula de puntos VFD; borde fino en `#081c1c` / `#70f4e4`.
- **Portada mini (izquierda):** `72×72` px, procesada en duotono/pixelado VFD (`#000808` → `#70f4e4`) con marco fino y esquinas suaves (radio `4` px). Opcionalmente en color original vía configuración.
- **Zona de metadatos y dial (centro-izquierda):**
  - Cabecera superior con reproductor y estado (`VIVALDI · PLAYING`).
  - Título en tipografía estilo matriz de puntos / pixel monoespaciada (`18` px) sobre celdas apagadas fantasma (`#081c1c`).
  - Subtítulo (`Artista · Álbum`, `13` px) en tono cian atenuado (`#2d7a72`).
  - **Barra de progreso tipo dial:** regla graduada con marcas verticales y cursor magenta (`#fc40b0`) que avanza según el progreso, acompañada de `mm:ss / mm:ss`.
- **Zona visual animada (centro-derecha):**
  - Cabecera superior derecha con etiqueta `MPRIS` / `STEREO` en magenta (`#fc40b0`) y reloj `HH:MM` en cian.
  - **Bailarines dot-matrix:** pareja pixelada en fósforo cian (`#70f4e4`) que anima sus pasos mientras `PlaybackStatus == Playing` y queda fija en pausa.
  - **Ecualizador de bloques discretos:** matriz de celdas (`13` columnas × `8` filas por defecto) con segmentos apagados visibles (`#081c1c`), bloques activos en `#70f4e4` y acentos/picos en `#fc40b0`.
- **Botonera inferior:** botones rectangulares de estilo hardware con borde fino; el botón activo/pulsado resalta en cian brillante `#70f4e4`, los demás en tono tenue `#2d7a72`.
- **Sin reproductor:** tarjeta VFD atenuada o reloj segmentado/dot-matrix en grande según `show_clock_when_idle`.

## Superficie layer-shell

La ventana se crea con `iced_layershell::daemon` y `LayerShellSettings` a partir de `config.toml`:

```rust
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};

let start_mode = if config.output.eq_ignore_ascii_case("all") {
    StartMode::AllScreens
} else {
    StartMode::TargetScreen(config.output.clone())
};

Settings {
    default_font: Font::with_name(font_name),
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
}
```

Notas:

- `exclusive_zone = 0`: no reserva espacio; las ventanas pueden ocupar toda la pantalla.
- `KeyboardInteractivity::None`: el widget nunca roba el teclado.
- `Layer::Bottom` por defecto: por encima de `swaybg`, por debajo de las ventanas. `layer = "top"` lo sube a HUD.
- El margen `[derecha, abajo]` se mapea a `(top, right, bottom, left) = (0, right, bottom, 0)`.
- `output = "all"` usa `StartMode::AllScreens`; el nombre de una salida usa `StartMode::TargetScreen` y se valida con `swaymsg -t get_outputs -r`.

## Región de entrada y controles

Por defecto la superficie es *click-through*: no debe interceptar clics en el escritorio.

Si `controls = true`:

- Definir la región de entrada solo sobre la fila inferior de botones con `SetInputRegion` (inyectado por `#[to_layer_message]`).
- Cada botón envía un `Message` que llama al método MPRIS correspondiente (`Previous`, `PlayPause`, `Next`) o cicla el reproductor activo si hay varios.
- El resto de la tarjeta sigue siendo transparente a los clics.

Limitación de la capa `bottom`: si una ventana cubre la tarjeta, los clics van a la ventana. Es el comportamiento esperado de un widget de fondo. Los atajos de teclado de Sway (`playerctl`) siguen funcionando siempre.

## Composición en iced

```rust
fn view(state: &State) -> Element<Message> {
    column![
        row![
            artwork_vfd(state),
            metadata_and_dial(state),
            dancers_and_eq(state),
        ]
        .spacing(12)
        .height(Length::Fill),
        hardware_controls(state),
    ]
    .spacing(8)
    .padding(12)
    .into()
}
```

- `artwork_vfd`: `image` con la portada `72×72` ya procesada en duotono VFD (o color si se configura) con marco fino; placeholder geométrico VFD si no hay portada.
- `metadata_and_dial`: cabecera `PLAYER · STATUS`, título (`18` px) con celdas fantasma o elipsis, subtítulo (`13` px) y `canvas` de dial graduado + `mm:ss / mm:ss`.
- `dancers_and_eq`: cabecera `MPRIS` + reloj `HH:MM`, `canvas` de bailarines en matriz de puntos y `canvas` del ecualizador VFD de bloques discretos.
- `hardware_controls`: fila inferior de botones rectangulares con borde fino, deshabilitados visualmente según `Can*` (`can_play`, `can_pause`, `can_go_next`, `can_go_previous`).

## Tema y tipografía

- Fuente base: `JetBrainsMono Nerd Font Mono` (instalada en el equipo), complementada con dibujo dot-matrix/pixel en `canvas` para el título principal, reloj, bailarines y segmentos VFD.
- Paleta VFD por defecto:
  - Fondo (`background`): `#000808`
  - Celdas apagadas / ghost (`ghost`): `#081c1c`
  - Texto atenuado / bordes inactivos (`muted`): `#2d7a72`
  - Fósforo principal (`text` / VFD): `#70f4e4`
  - Acento secundario (`accent`): `#fc40b0`
- Si `theme = "waybar"` en `config.toml`, se leen los colores desde `~/.config/waybar/colors.css` como tema alternativo.
- El texto se renderiza con la base de fuentes del sistema; no se empaqueta una fuente en el binario en la primera versión.

## Estados visuales

| Estado | Comportamiento |
| --- | --- |
| `Playing` | Portada VFD mini, metadatos, dial animado, bailarines en movimiento y ecualizador a 30 fps |
| `Paused` | Tarjeta estática; bailarines congelados y ecualizador apagado (solo celdas ghost) |
| `Stopped` / sin reproductor | Reloj VFD o tarjeta atenuada según `show_clock_when_idle`; sin dial de progreso |
| Portada ausente | Placeholder VFD con inicial en matriz de puntos y marco `#2d7a72` |
| Título largo | Elipsis o desplazamiento suave dentro de la caja; nunca se desborda la tarjeta |
| Duración desconocida | Dial en modo indeterminado/live (similar a `LIVE` en el video) y solo tiempo transcurrido |

## Repintado y rendimiento

- La UI se redibuja por eventos: cambios de MPRIS, tick de progreso/reloj (1 Hz), frames de ecualizador/bailarines (30 fps) y eventos de puntero.
- No hay animaciones permanentes cuando está en pausa; el proceso debe quedar cerca de 0 % de CPU.
- `tiny-skia` repinta el buffer completo de `640×172` (~110k píxeles, apenas ~20 % más que `480×190`); sigue siendo muy ligero. Si hiciera falta reducir consumo, se puede bajar `visualizer_fps` a `20`.
- Objetivo: <5 % de CPU reproduciendo con visualizador en `eDP-1` a 1920×1080.

## HiDPI y multi-monitor

- El equipo está a `scale = 1.0`, así que la primera versión usa píxeles lógicos = físicos.
- Para escalas fraccionarias se usará la escala de la salida y se ajustará el tamaño del buffer.
- Multi-monitor: una superficie por salida (`output = "all"`). El visualizador se comparte entre superficies para no capturar audio dos veces; la región de entrada de los controles solo se aplica a la primera.
