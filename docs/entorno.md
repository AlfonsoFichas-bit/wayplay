# Entorno de destino

Inventario del equipo donde se ejecutará Wayplay. Se recogió el 2026-12-01 de la sesión real de Manjaro Sway.

## Sesión y pantalla

| Elemento | Valor observado |
| --- | --- |
| Sistema | Manjaro, sesión Wayland `sway` |
| Sway | `sway version 1.12` |
| `WAYLAND_DISPLAY` | `wayland-1` |
| Salida | `eDP-1`, 1920×1080 @ 60 Hz, `scale = 1.0`, enfocada |
| Consecuencia | Una sola superficie layer-shell al inicio; HiDPI no complica la primera versión |

Verificar con:

```bash
swaymsg -t get_outputs -r | jq -r '.[] | "\(.name) \(.current_mode.width)x\(.current_mode.height) scale=\(.scale)"'
```

## Fondo y barra

- `swaybg` está activo: `swaybg -o * -i /home/rook/Imágenes/wallpaper/wall11.png -m fill`.
- `~/.config/sway/definitions.d/wallpaper.conf` sustituye `$apply_background` por `~/.config/sway/scripts/session-wallpaper.sh`, que elige un wallpaper aleatorio de `~/Imágenes/wallpaper` en cada sesión y conserva el último en recargas.
- Waybar se inicia como `waybar.service` con `-c /usr/share/sway/templates/waybar/config.jsonc` y `-s /home/rook/.config/waybar/style.css`. Esa plantilla ya trae el módulo `custom/playerctl` (título/tooltip, clic = play/pausa, clic derecho = siguiente, scroll = ±10 s).
- `watch-playerctl.service` ejecuta `playerctl -a metadata --format '{{status}} {{title}}' --follow` y avisa a Waybar.

Consecuencia: ya existe un indicador de música en la barra; Wayplay añade el widget sobre el fondo, no sustituye a Waybar.

## Overlay de atajos

Lo que en la conversación se describió como «una serie de comandos en pantalla» es el overlay de ayuda de Manjaro Sway:

- `/etc/sway/config.d/99-autostart-applications.conf` ejecuta `$help_menu` en cada recarga.
- `$help_menu` lanza `/usr/share/sway/scripts/help.sh`, que monta `nwg-wrapper` por salida con el script `~/.config/nwg-wrapper/help.sh`.
- Ese script usa `/usr/share/sway/scripts/sbdp.py` para extraer los atajos de la configuración y mostrarlos como «acción: **tecla**».
- `$mod+question` alterna su visibilidad borrando/creando `~/.local/help_disabled`.

Para Wayplay se decide ocultarlo de forma persistente; ver [instalacion.md](instalacion.md).

## MPRIS

- `busctl --user list` muestra `org.mpris.MediaPlayer2.playerctld` (activable) y `org.mpris.MediaPlayer2.vivaldi.instance2`.
- `playerctl -l` detectó `vivaldi.instance2` reproduciendo un vídeo de YouTube.
- `playerctl metadata` devolvió `mpris:artUrl` como `file:///tmp/...Vivaldi.prvlOi`, es decir, un fichero temporal local.

Consecuencias: descubrir los nombres `org.mpris.MediaPlayer2.*` directamente en D-Bus, excluir `playerctld` para no duplicar, y copiar la portada a caché inmediatamente porque el archivo temporal puede desaparecer.

## Audio

| Elemento | Valor |
| --- | --- |
| Servidor | PulseAudio sobre **PipeWire 1.6.12** |
| Versión Pulse | 15.0.0 |
| Sink por defecto | `alsa_output.pci-0000_03_00.6.HiFi__Headphones__sink` |
| Utilidades | `pw-cat`, `parec`, `pactl`, `wpctl` disponibles |
| `cava` | No instalado |

La captura del visualizador se hará con `parec` sobre `<sink>.monitor`, sin instalar nada adicional.

## Fuentes

JetBrainsMono Nerd Font está instalada, por ejemplo:

- `/usr/share/fonts/TTF/JetBrainsMonoNerdFontMono-Bold.ttf`
- `/usr/share/fonts/TTF/JetBrainsMonoNLNerdFont-Bold.ttf`

Se usará `JetBrainsMono Nerd Font Mono` para texto y glifos de control.

## Toolchain y dependencias de compilación

| Dependencia | Estado |
| --- | --- |
| `cargo` / `rustc` | **No instalados** → instalar con `rustup` |
| `cc` | `/usr/bin/cc` |
| `pkg-config` | `/usr/bin/pkg-config` |
| `cmake` | No instalado (no necesario con renderer `tiny-skia`) |
| `wayland-client` | 1.26.0 |
| `xkbcommon` | 1.13.2 |

## Versiones de crates verificadas

| Crate | Versión | Nota |
| --- | --- | --- |
| `iced_layershell` | 0.19.1 | Actualizada 2026-07-12; depende de `iced` 0.14 |
| `smithay-client-toolkit` | 0.21.1 | Alternativa descartada; actualizada 2026-07-23 |
| `zbus` | 6.5.0 / 5.19.0 | Se fijará la compatible con la API usada |
| `iced` | 0.14 | Requerida por `iced_layershell` 0.19.1 |

La documentación de `zbus` confirmó el patrón `#[proxy]`, propiedades en caché y streams `receive_<prop>_changed()`.

> **Nota de compilación (`Cargo.lock`):** `iced_exdevtools 0.19.1` (dependencia transitiva de `iced_layershell 0.19.1`) requiere `winit-core`/`winit-common` `0.31.0-beta.2`; `0.31.0-beta.4` introduce `#[non_exhaustive]` en `NativeKeyCode` y rompe la compilación, por lo que `Cargo.lock` los fija en `0.31.0-beta.2`.

## Comandos de comprobación rápida

```bash
swaymsg -t get_outputs -r
busctl --user list | grep -i mpris
playerctl -l
playerctl metadata --format '{{playerName}} | {{status}} | {{title}} - {{artist}} | {{mpris:artUrl}}'
pactl info | grep -E 'Server Name|Default Sink'
fc-list | grep -i 'nerd font' | head
```
