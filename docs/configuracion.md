# Configuración

El parser de `~/.config/wayplay/config.toml` está implementado en `src/config.rs` y conectado al runtime desde la Fase 4: si el archivo no existe o una clave no es válida, se usan los valores por defecto y se registra un aviso. En el repo hay una copia comentada en `config/config.toml` que sirve de plantilla.

## Archivo por defecto

```toml
# ~/.config/wayplay/config.toml

# Salida donde se dibuja el widget.
# "eDP-1" | "all" (una superficie por salida conectada)
output = "eDP-1"

# Tamaño de la tarjeta en píxeles lógicos.
width = 640
height = 172

# Margen desde las esquinas ancladas [derecha, abajo].
margin = [24, 24]

# Capa layer-shell: "bottom" (fondo), "top" (HUD), "background" (expert).
layer = "bottom"

# Opacidad del fondo de la tarjeta (0.0 - 1.0).
opacity = 0.90

# Tema visual: "vfd" (por defecto), "waybar" (lee colors.css) o "custom".
theme = "vfd"

# Paleta VFD por defecto (si theme = "vfd" o como respaldo).
background = "#000808"
ghost = "#081c1c"
text = "#70f4e4"
muted = "#2d7a72"
accent = "#fc40b0"

# Tipografía y glifos.
font = "JetBrainsMono Nerd Font Mono"
font_size = 13
title_size = 18

# Portada mini.
art_size = 72
art_radius = 4
art_style = "vfd"        # "vfd" (duotono/pixelado cian) | "color" (original)
art_cache_dir = "~/.cache/wayplay/art"
art_cache_max_mb = 50

# Controles con puntero. En capa "bottom" solo reciben clics
# cuando ninguna ventana tapa la tarjeta.
controls = true

# Visualizador VFD y bailarines.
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

## Referencia

| Clave | Tipo | Defecto | Descripción |
| --- | --- | --- | --- |
| `output` | string | `"eDP-1"` | Salida de Sway. `"all"` crea una superficie por salida conectada. |
| `width`, `height` | u32 | `640`, `172` | Tamaño lógico de la superficie VFD. |
| `margin` | `[i32; 2]` | `[24, 24]` | Derecha e inferior. |
| `layer` | string | `"bottom"` | `bottom`, `top` o `background`. |
| `opacity` | f32 | `0.90` | Transparencia del fondo; 1.0 es opaco. |
| `theme` | string | `"vfd"` | `"vfd"`, `"waybar"` o `"custom"`. |
| `background`, `ghost`, `text`, `muted`, `accent` | string `#rrggbb` | paleta VFD | Colores de la tarjeta (`#000808`, `#081c1c`, `#70f4e4`, `#2d7a72`, `#fc40b0`). |
| `font` | string | `JetBrainsMono Nerd Font Mono` | Familia para texto y glifos. |
| `font_size`, `title_size` | u32 | `13`, `18` | Tamaños en píxeles lógicos. |
| `art_size` | u32 | `72` | Lado de la portada mini. |
| `art_radius` | u32 | `4` | Radio de las esquinas de la portada. |
| `art_style` | string | `"vfd"` | `"vfd"` (duotono/pixelado cian) o `"color"`. |
| `art_cache_dir` | string | `~/.cache/wayplay/art` | Caché de portadas. |
| `art_cache_max_mb` | u32 | `50` | Límite de la caché. |
| `controls` | bool | `true` | Habilita play/pausa/siguiente/anterior con clic en la botonera inferior. |
| `show_visualizer` | bool | `true` | Dibuja el ecualizador VFD de bloques. |
| `show_dancers` | bool | `true` | Dibuja la pareja dot-matrix animada al reproducir. |
| `visualizer_bars` | u32 | `13` | Número de columnas del ecualizador VFD. |
| `visualizer_rows` | u32 | `8` | Filas discretas por columna. |
| `visualizer_fps` | u32 | `30` | Frecuencia máxima de repintado del visualizador. |
| `visualizer_min_hz`, `visualizer_max_hz` | u32 | `40`, `16000` | Rango de frecuencias. |
| `visualizer_on_battery` | bool | `true` | Si es `false`, pausa la captura `parec` mientras la batería se descarga. |
| `hide_on_pause` | bool | `false` | Oculta la tarjeta al pausar. |
| `show_clock_when_idle` | bool | `true` | Muestra reloj VFD si no hay reproductor. |
| `poll_position_ms` | u32 | `1000` | Sondeo de `Position` mientras suena. |
| `player` | string? | `nil` | Fuerza un reproductor por nombre de bus. |

## Resolución de tema

`Config::resolve_palette` aplica este orden:

1. Si hay cualquier color explícito en `config.toml` (o `theme = "custom"`), usar los colores del archivo y completar los que falten con la paleta VFD.
2. Si `theme = "waybar"` y no hay colores explícitos, leer los `@define-color` de `~/.config/waybar/colors.css`. Se usan `background_color`/`theme_bg_color`/`theme_base_color` para el fondo, `theme_text_color`/`theme_fg_color` para el texto y `theme_selected_bg_color`/`accent_color`/`error_color` para el acento; `ghost` y `muted` se derivan mezclando fondo y texto.
3. Por defecto (`theme = "vfd"`), usar la paleta VFD (`#000808`, `#081c1c`, `#70f4e4`, `#2d7a72`, `#fc40b0`).

El parser de `colors.css` ignora comentarios y variables desconocidas. El theme switcher de Manjaro puede cambiar ese archivo en caliente; cuando se usa `theme = "waybar"`, el cambio se aplica al reiniciar Wayplay.

## Multi-monitor

Con `output = "all"` se crea una superficie layer-shell por cada salida conectada. La tarjeta se dibuja igual en todas. Limitación conocida: la región de entrada que habilita los botones se aplica a la primera superficie; en las demás la tarjeta es click-through. Para controlar qué pantalla recibe clics, usar el nombre explícito de la salida (`output = "eDP-1"`, `output = "HDMI-A-1"`, etc.).

Al arrancar se valida el nombre contra `swaymsg -t get_outputs -r`; si no existe se registra un aviso y se intenta crear la superficie igualmente. `all` siempre es válido.

## Ejemplos

### Minimalista, solo texto y progreso

```toml
width = 360
height = 96
show_visualizer = false
art_size = 64
```

### HUD siempre visible

```toml
layer = "top"
opacity = 0.92
margin = [24, 72]
controls = true
```

### Visualizador apagado en batería

```toml
visualizer_on_battery = false
```

Cuando el equipo está descargando batería (sin cargador conectado), la captura de `parec` se detiene automáticamente y vuelve al enchufar la corriente.

### Forzar un reproductor

```toml
player = "vivaldi.instance2"
```

Útil cuando hay varios reproductores y se quiere ignorar la selección automática.

## Validación

El parser de `src/config.rs` aplica estas reglas:

- Rechaza `width`/`height` menores que 64 px.
- Ajusta `opacity` al rango `0.0..=1.0`.
- Valida que `layer`, `theme`, `art_style` y los colores hexadecimales sean correctos.
- Comprueba tipos y rangos del resto de claves, ignorando las desconocidas con un aviso.
- Limita `poll_position_ms` a `100..=60000`, `visualizer_bars` a `1..=64`, `visualizer_rows` a `2..=32` y `visualizer_fps` a `1..=120`.

El runtime recarga automáticamente los cambios de `config.toml` y `~/.config/waybar/colors.css` (tema, paleta, portada, controles, visualizador y comportamiento). Los cambios de geometría de superficie (`width`, `height`, `margin`, `layer`, `output`, `font`) siguen requiriendo reiniciar el servicio:

```bash
systemctl --user restart wayplay
```

## Instalar la configuración

La plantilla del repo se copia a la ruta de usuario:

```bash
mkdir -p ~/.config/wayplay
cp config/config.toml ~/.config/wayplay/config.toml
# editar y reiniciar
systemctl --user restart wayplay
```

Si `XDG_CONFIG_HOME` está definido, la ruta es `$XDG_CONFIG_HOME/wayplay/config.toml`. La caché de portadas se crea en `art_cache_dir` (`~/.cache/wayplay/art` por defecto) la primera vez que hace falta.
