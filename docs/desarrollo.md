# Desarrollo

## Estado

**Fases 0, 1 y 2 implementadas.** El widget muestra la tarjeta VFD con metadatos MPRIS, portada, dial de progreso interpolado, tiempos y botonera interactiva (PREV, PLAY/PAUSE, NEXT, PLAYER) con región de entrada limitada. Las versiones de crates se verificaron el 2026-12-01.

## Fases

| Fase | Alcance | Criterio de aceptación | Estado |
| --- | --- | --- | --- |
| 0. Spike | Instalar Rust, `cargo init`, tarjeta VFD `640×172` abajo a la derecha con `iced_layershell` | Se ve sobre `swaybg`, debajo de una ventana, y `grim` confirma posición y transparencia | ✓ Implementada |
| 1. MPRIS lectura | Descubrir reproductores, metadatos, estado y portada mini VFD | Vivaldi/YouTube actualiza título, artista y portada mini; sin reproductor hay reloj/placeholder VFD | ✓ Implementada |
| 2. Progreso y controles | Posición interpolada, dial graduado, tiempos, botonera inferior | Los botones funcionan cuando la tarjeta está visible; el resto sigue click-through | ✓ Implementada |
| 3. Visualizador | `parec` + FFT + matriz VFD `13×8` + bailarines | Anima solo al reproducir; el proceso de captura se detiene en pausa | Planificada |
| 4. Pulido | Config TOML, tema VFD/Waybar opcional, multi-monitor, systemd, README, tests | Instalación reproducible y CPU dentro del objetivo | Planificada |

## Comandos de desarrollo

```bash
cd ~/TGZ/source/wayplay

cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
cargo run
cargo build --release
```

Con el servicio instalado:

```bash
systemctl --user restart wayplay
journalctl --user -u wayplay -f
grim /tmp/wayplay.png
swaymsg reload
```

Diagnóstico de datos:

```bash
playerctl -l
playerctl metadata --format '{{status}} | {{title}} - {{artist}}'
busctl --user list | grep -i mpris
pactl get-default-sink
```

## Convenciones de código

- Edición 2024, `rustfmt` y `clippy` sin warnings.
- Errores de dominio con `thiserror`; nada de `unwrap()` en rutas de ejecución.
- Logging con `tracing`; el binario acepta `RUST_LOG=wayplay=debug`.
- La UI no bloquea: todo I/O va a workers o tareas async.
- Los mensajes de iced llevan datos ya resueltos (`Snapshot`, `Vec<f32>`, `Handle`), no handles de D-Bus.
- Tests unitarios junto al módulo; integración manual documentada en los criterios de cada fase.
- Cada fase se puede probar de forma aislada; si una falla, el widget debe seguir mostrando el estado anterior.

## Pruebas mínimas

| Tipo | Caso |
| --- | --- |
| Unitaria | `format_duration(us)` → `0:00`, `1:05`, `59:59`, duraciones desconocidas |
| Unitaria | Mapeo de 40 Hz–16 kHz a 13 bandas VFD |
| Unitaria | Suavizado ataque/decaimiento |
| Unitaria | Parseo de `config.toml` inválido → defaults + aviso |
| Integración | Playing/paused/stopped, cambio de pista, seek, cierre de reproductor |
| Integración | Dos reproductores: se elige el que suena; `playerctld` excluido |
| Integración | Portada `file://` temporal y `http`; fallo de red |
| Visual | `grim` con y sin ventana encima; sin overlay de ayuda |
| Rendimiento | CPU en reposo <1 %, reproduciendo con visualizador <5 % |

## Solución de problemas

| Síntoma | Comprobación | Acción |
| --- | --- | --- |
| No arranca como servicio | `journalctl --user -u wayplay -e` | Revisar `WAYLAND_DISPLAY`, `PartOf/After` y ruta de `ExecStart` |
| No se ve la tarjeta | `grim`, `systemctl --user status wayplay` | Revisar capa, tamaño, salida y opacidad |
| Se ve debajo del wallpaper | Orden de capas | Usar `bottom` y confirmar que `swaybg` está en `background` |
| No detecta MPRIS | `playerctl -l`, `busctl --user list` | Verificar que el reproductor expone MPRIS y no está filtrado |
| Portada en blanco | `playerctl metadata ... {{mpris:artUrl}}` | Revisar ruta temporal, timeout HTTP y caché |
| Controles no responden | ¿Hay una ventana encima? | Es esperado en capa `bottom`; probar con el escritorio visible |
| CPU alta | `pidstat`, `pgrep -f parec` | Revisar FPS, bandas y que `parec` muera en pausa |
| Overlay de ayuda tapa | `ls ~/.local/help_disabled` | `touch` del lockfile y recargar Sway |

## Preguntas abiertas

1. ¿`ytm-rs` expone MPRIS? Si no, ¿se añade un adaptador o se documenta como no soportado?
2. ¿Vivaldi/YouTube mantiene `mpris:artUrl` estable entre canciones o cambia el archivo temporal?
3. ¿Merece la pena multi-monitor desde la fase 1 o se pospone?
4. ¿Se necesita recarga en caliente de config o basta reiniciar el servicio?
5. ¿El visualizador debe pausarse automáticamente con batería?

## Referencias

- Documentación interna: [arquitectura.md](arquitectura.md), [mpris.md](mpris.md), [interfaz.md](interfaz.md), [visualizador.md](visualizador.md).
- `iced_layershell` 0.19.1: binding de layer-shell para iced; depende de `iced` 0.14.
- `zbus`: proxy con `#[zbus(property)]` y streams `receive_<prop>_changed()`.
- MPRIS: `org.mpris.MediaPlayer2.Player` en `/org/mpris/MediaPlayer2`.
- Sway: `zwlr_layer_shell_v1`, capas `background < bottom < top < overlay`.
- PipeWire/Pulse: `parec`, `pactl`, monitor del sink por defecto.
