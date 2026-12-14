# Visualizador

> **Estado:** implementado (Fases 3–4). La captura vive en `src/audio/capture.rs`, el análisis espectral en `src/audio/spectrum.rs` y el dibujo de la matriz y los bailarines en `src/ui/card.rs`. Bandas, filas, FPS y rango de frecuencias se leen de `config.toml` (`visualizer_bars`, `visualizer_rows`, `visualizer_fps`, `visualizer_min_hz`, `visualizer_max_hz`). La emisión se limita por defecto a ~30 fps y `parec` se reintenta con retroceso de 1 a 30 s si falla.

## Objetivo

Mostrar un ecualizador VFD de bloques discretos (con celdas fantasma y simetría vertical al estilo [vid/radio/radio-vfd.mp4](vid/radio/radio-vfd.mp4)) que reaccione al audio real mientras el reproductor está en `Playing`, sin depender de `cava` y sin consumir CPU en pausa.

## Pipeline

```mermaid
flowchart LR
    S[Sink por defecto\nPipeWire] -->|monitor| P[parec\nfloat32le 48 kHz mono]
    P -->|bloques PCM| R[Ring buffer]
    R -->|ventana Hann 2048| F[rustfft]
    F -->|magnitud| B[13 bandas logarítmicas]
    B -->|suavizado ataque/decay| U[Matriz VFD 13×8 @ 30 fps]
```

## Captura

Obtener el monitor del sink por defecto:

```bash
parec --device=@DEFAULT_MONITOR@ \
      --format=float32le \
      --rate=48000 \
      --channels=1 \
      --latency-msec=20
```

`parec` acepta los nombres especiales `@DEFAULT_SINK@`, `@DEFAULT_SOURCE@` y `@DEFAULT_MONITOR@`.
Alternativa con PipeWire nativo, usando el nombre del monitor del sink:

```bash
pw-cat --record \
       --target="$(pactl get-default-sink).monitor" \
       --format=f32 --rate=48000 --channels=1 -
```

Se prefiere `parec` porque el equipo ya lo tiene y la compatibilidad Pulse de PipeWire está activa.

- Leer bloques de 1024 muestras en un hilo dedicado.
- Ring buffer de 4096 muestras para tolerar jitter.
- Si el proceso muere, reiniciarlo con retroceso; si no hay audio, publicar bandas a cero.
- El proceso se mata al pausar o al cerrar Wayplay (RAII: guardar el `Child` y hacer `kill` en `Drop`).

## FFT y bandas

| Parámetro | Valor inicial |
| --- | --- |
| Frecuencia de muestreo | 48 000 Hz |
| Canales | 1 (mono, mezcla del monitor) |
| Formato | `f32` little-endian |
| Tamaño FFT | 2048 |
| Ventana | Hann |
| Hop | 1024 |
| Bandas (columnas VFD) | 13 (configurable) |
| Filas discretas por banda | 8 (simétricas desde el centro) |
| Rango | 40 Hz – 16 000 Hz |
| FPS | 30 |
| Ataque | 0.50 |
| Decaimiento | 0.12 |

Mapeo logarítmico de bandas:

```text
f(i) = f_min * (f_max / f_min)^(i / (n - 1))
```

Para cada banda se toma el máximo (o la media) de los bins FFT dentro de su rango, se convierte a escala logarítmica, se normaliza a `0.0..=1.0` y se cuantiza al número de filas discretas de la matriz VFD:

- **Celdas apagadas (ghost):** siempre visibles en `#081c1c`.
- **Bloques activos:** simétricos arriba/abajo desde el centro en fósforo cian `#70f4e4`.
- **Picos / extremos:** los bloques de máxima excursión o de sostén de pico (*peak hold*) destacan en magenta `#fc40b0`.
- **Bailarines dot-matrix:** avanzan de fotograma sincronizados con el reloj de refresco (por ejemplo cada 6–8 ticks o al ritmo de la energía de graves) mientras el estado es `Playing`.

Suavizado por banda:

```text
nuevo = si objetivo > actual:
            actual + ataque * (objetivo - actual)
        si no:
            actual - decaimiento * (actual - objetivo)
```

Esto evita parpadeo y da la sensación de caída natural.

## Ciclo de vida

| Evento | Acción |
| --- | --- |
| `PlaybackStatus = Playing` | Arrancar `parec` si no está corriendo |
| `Paused` / `Stopped` | Matar `parec`, limpiar bandas, pedir un último repintado |
| Cambio de reproductor | Mantener la captura (es global) |
| Sin reproductor | Igual que `Stopped` |
| Cierre de Wayplay | Matar el proceso hijo |

La captura es del sistema completo, no aislada por reproductor. Si en el futuro se quiere solo la pista activa, habría que enrutar el audio o usar un nodo PipeWire específico; queda fuera del alcance inicial.

## Rendimiento

- 48 kHz × 4 bytes = 192 KB/s de lectura; trivial.
- FFT de 2048 puntos a 30 fps: ~30 transformadas/s; `rustfft` lo maneja sin problema.
- Repintar una matriz VFD de `13×8` bloques en una superficie de `640×172` con `tiny-skia` es barato.
- Si se detecta consumo alto: bajar `visualizer_fps` a 20 o desactivar los bailarines (`show_dancers = false`).
- En batería se puede apagar el visualizador automáticamente con `visualizer_on_battery = false` (detectado vía `/sys/class/power_supply/`).

## Pruebas

- **Unitaria:** mapeo de frecuencias a bandas; una onda seno de 1 kHz debe caer en la banda esperada.
- **Unitaria:** suavizado; un escalón debe crecer y decrecer según ataque/decaimiento.
- **Integración:** reproducir un tono con `pw-play`/`paplay` y comprobar que las barras se mueven; silencio debe dejar las barras a cero.
- **Integración:** pausar y verificar con `pgrep -f parec` que el proceso desaparece.
- **Rendimiento:** `pidstat -p $(pgrep wayplay) 1` en pausa y reproduciendo.

## Problemas frecuentes

| Síntoma | Causa | Solución |
| --- | --- | --- |
| Barras siempre a cero | Monitor equivocado o sink muteado | `pactl get-default-sink`, probar `parec` a mano |
| Barras saturadas | Normalización agresiva | Ajustar escala logarítmica o limitar picos |
| `parec: command not found` | Falta `pulseaudio-utils`/PipeWire Pulse | Instalar el paquete correspondiente |
| CPU alta | FPS o bandas excesivas | Bajar `visualizer_fps`/`visualizer_bars` |
| El proceso queda vivo | No se mató el hijo al pausar | Revisar el `Drop`/ciclo de vida |
