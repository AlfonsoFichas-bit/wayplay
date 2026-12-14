# Tarea: implementar Fase 3 de Wayplay — visualizador VFD con audio real

> **Estado:** completada e incluida en el commit `7a8b84b`. Este documento se conserva como registro de la tarea; no es una fase pendiente.

## Contexto

Repositorio: `/home/rook/TGZ/source/wayplay`
Rust edition 2024, iced 0.14 + iced_layershell 0.19.1. Las Fases 0, 1 y 2 ya están
implementadas y commiteadas (`2ddaaa4`). Antes de tocar código, lee:

- `docs/desarrollo.md` (fases, criterios y convenciones)
- `docs/visualizador.md` (pipeline, parámetros y pruebas)
- `docs/arquitectura.md` (módulos previstos y orden de capas)
- `docs/interfaz.md` (estética y layout que NO debe cambiar)
- `docs/mpris.md` (semántica de estados)

Código relevante actual:

- `src/app.rs`: estado de iced, `Message`, `subscription`, `update`, `view`.
- `src/ui/card.rs`: tarjeta VFD, `DialProgress`, `DancersCanvas` y
  `EqualizerCanvas` (hoy ambos estáticos), `CardCaches`.
- `src/ui/theme.rs`: `VfdPalette`, `CARD_WIDTH`, `CARD_HEIGHT`, `ART_SIZE`.
- `src/mpris/service.rs`: patrón de worker async + canal + `iced::stream::channel`
  que debes imitar para el audio.
- `src/error.rs`: errores con `thiserror`.

Estado visual actual que hay que preservar:

- Tarjeta de 640×172, anclada abajo a la derecha, capa `bottom`.
- Portada mini 72×72, dial graduado, tiempos, botonera inferior.
- Ecualizador estático 13×8 con celdas fantasma, bloques cian y remates magenta.
- Bailarines dot-matrix 12×16 en un canvas de 46×76.
- Sin reproductor: reloj/placeholder VFD y tarjeta en `STANDBY`.
- Región de entrada limitada a la botonera (`add(0, 126, 640, 46)`).
- Controles PREV / PLAY-PAUSE / NEXT / PLAYER funcionando.

## Objetivo

Implementar el visualizador de la Fase 3:

1. Capturar audio real del monitor del sink por defecto con `parec`.
2. Calcular una FFT y obtener 13 bandas logarítmicas entre 40 Hz y 16 kHz.
3. Suavizar las bandas con ataque/decaimiento y pintarlas en la matriz VFD 13×8,
   simétrica desde el centro, con celdas fantasma y remates magenta.
4. Animar los bailarines mientras el estado sea `Playing`.
5. Arrancar la captura solo al reproducir y matar `parec` al pausar, parar,
   quedarse sin reproductor o cerrar Wayplay.

## Criterio de aceptación

- Reproduciendo: las barras reaccionan al audio real y los bailarines cambian de
  pose; dos capturas separadas ~0,5 s muestran diferencias en el visualizador.
- Pausado/stopped/sin reproductor: `parec` desaparece (`pgrep -af parec` vacío),
  las bandas vuelven a cero y la matriz queda en ghost + bailarín en pose base.
- `parec` ausente o muerto no tumba la app: warning una vez, bandas a cero y
  reintento con retroceso si procede.
- CPU en reposo dentro del objetivo (<1 %) y reproduciendo con visualizador
  (<5 %; mide con `top -b -n 3 -d 1 -p $(pgrep -x wayplay)`).
- La Fase 2 sigue intacta: dial, tiempos, botones, región de entrada y
  click-through no cambian de comportamiento.
- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test --all-targets` y `cargo build` en verde.

## Restricciones

- NO hagas commit ni push. Al terminar, deja los cambios en el working tree.
- NO añadas `config.toml` ni variables de entorno nuevas; sigue con constantes en
  código hasta la Fase 4. `CONTROLS_ENABLED` se queda como está.
- NO cambies la estética ni las dimensiones: mismo layout, colores, tipografía,
  tamaños de canvas y espaciados. Solo se sustituye el patrón estático por datos.
- NO uses `cava`, `cpal`, crates de PipeWire ni `pw-cat`. La captura es con
  `parec`, como especifica `docs/visualizador.md`.
- La única dependencia nueva permitida es `rustfft` (`rustfft = "6"`). No añadas
  nada más.
- Nada de `unwrap()` en rutas de ejecución. Errores con `thiserror`, logging con
  `tracing`; la UI nunca se bloquea.
- No ejecutes procesos con `sh -c`: usa `std::process::Command` con argumentos.
- No toques la lógica MPRIS de selección, pinning, comandos ni reconexión.

## Diseño propuesto

Crea el módulo `audio`:

```text
src/audio/mod.rs       -> AudioEvent, AudioFrame, audio_subscription(), mod capture/spectrum
src/audio/capture.rs   -> proceso parec, ring buffer, hilo de captura, guard de limpieza
src/audio/spectrum.rs  -> Hann, FFT, bandas, normalización, suavizado y cuantización
```

Añade `mod audio;` en `src/main.rs`.

### Flujo

```text
parec (stdout float32le) -> hilo dedicado -> ring buffer 4096
   -> ventana Hann 2048 -> rustfft -> 13 bandas -> suavizado
   -> tokio mpsc (último frame gana) -> iced stream -> Message::Audio
   -> AppState.bands + frame -> invalidación de caches -> repintado
```

### Captura

Comando exacto:

```text
parec --device=@DEFAULT_MONITOR@ --format=float32le --rate=48000 --channels=1 --latency-msec=20
```

- `stdout` piped, `stderr` a `Stdio::null()` para que no bloquee.
- Leer bloques de 1024 muestras (4096 bytes) con `read_exact`; convertir con
  `f32::from_le_bytes`.
- Ring buffer de 4096 muestras; FFT sobre las últimas 2048; hop 1024.
- Publicar como máximo a 30 fps (a 48 kHz el hop de 1024 produce ~47/s; limita
  por tiempo o usa hop 1600). El frame debe llevar ya bandas resueltas.
- Usa un canal `tokio::sync::mpsc` con capacidad 1–2 y `try_send`: si la UI va
  lenta, descarta el frame viejo; nunca bloquees el hilo de captura.
- Si `parec` termina (sink cambiado, error), reintenta con retroceso exponencial
  y límite; si no existe el binario, un único `warn!` y bandas a cero.
- Silencio o fallo de captura: publica bandas a cero.

### Ciclo de vida

Preferencia: suscripción condicional en `app::subscription`:

```rust
let audio = if is_playing {
    Subscription::run(audio_subscription)
} else {
    Subscription::none()
};
```

Cuando el estado deja de ser `Playing`, iced elimina la suscripción y el stream
debe limpiar el proceso. Implementa un guard (`Drop`) que:

1. Marque una bandera de parada.
2. Mate el `Child` de `parec` (SIGKILL) para desbloquear el `read`.
3. Una el hilo de captura y haga `wait` del hijo.

El `Drop` no debe bloquear la UI de forma perceptible: mata primero y une después.
Si el join pudiera tardar, mueve la limpieza a un hilo corto. Al cambiar de
pista o de reproductor NO reinicies la captura: el audio es global y la
suscripción solo depende de `Playing`.

### FFT y bandas

Constantes iniciales (nómbralas y documéntalas):

- `SAMPLE_RATE = 48_000`, `FFT_SIZE = 2048`, `HOP = 1024`, `BANDS = 13`, `ROWS = 8`
- `F_MIN = 40.0`, `F_MAX = 16_000.0`
- `ATTACK = 0.50`, `DECAY = 0.12`
- Ventana Hann: `0.5 * (1.0 - cos(2πn/(N-1)))`
- `FftPlanner::<f32>::new().plan_fft_forward(FFT_SIZE)`

Mapeo logarítmico:

```text
f(i) = F_MIN * (F_MAX / F_MIN)^(i / (BANDS - 1))
```

Para cada banda toma el máximo de los bins dentro de su rango (asegura al menos
un bin por banda), pasa la magnitud a dB y normaliza a `0.0..=1.0` con un rango
fijo tipo `-70 dB..-10 dB`, con clamp. No uses AGC por frame.

Suavizado por banda:

```text
si objetivo > actual: actual += ATTACK  * (objetivo - actual)
si no:                actual -= DECAY   * (actual - objetivo)
```

Cuantización a 8 filas simétricas: `span = round(nivel * 4)`, filas activas
`4 - span ..= 3 + span` (misma geometría que el patrón estático actual).
Celdas fuera del span: `palette.ghost`. Celdas exteriores activas: `palette.magenta`.
Interior: `palette.cyan`. El peak-hold real es opcional; si lo añades, sin
estado global ni asignaciones por frame y con decaimiento documentado.

### Integración con iced

- `AudioEvent` y `AudioFrame` deben ser `Debug + Clone` (los mensajes de iced lo
  requieren). Lleva datos resueltos: `bands: Vec<f32>` y, si aplica, `peaks`.
- Añade `Message::Audio(AudioEvent)` y estado en `WayplayApp`:
  `audio: AudioFrame`, `dance_frame: u64`.
- En `Message::Audio`: actualiza bandas, incrementa `dance_frame`, invalida solo
  los caches de bailarines y ecualizador. Añade
  `CardCaches::invalidate_visualizer()`; no limpies el cache del dial por frame.
- En `Message::Mpris(Snapshot)`: si el nuevo estado no es `Playing`, pon bandas a
  cero, `dance_frame = 0` e invalida el visualizador. Mantén el resto igual.
- Conserva el ticker actual de 1 s/15 s para reloj y dial. El repintado a 30 fps
  lo provocan los propios `Message::Audio`.
- No cambies la firma de `update` ni el macro `to_layer_message`; solo añade la
  variante nueva y sus imports.

### UI

- Extiende `card::view` con las bandas y el contador de frames (o un struct
  `VisualizerState`), manteniendo el resto de parámetros.
- `EqualizerCanvas`: usa las 13 bandas reales con el dibujo simétrico descrito;
  conserva tamaño, gaps, colores y celdas fantasma. En pausa debe seguir
  mostrando la matriz ghost, no desaparecer.
- `DancersCanvas`: añade poses. La pose 0 debe ser EXACTAMENTE el sprite actual de
  Fase 1; añade 2–3 variantes pequeñas (brazos/piernas) sin cambiar el footprint
  12×16 ni el tamaño de punto. Cambia de pose cada ~8 frames de audio (≈267 ms);
  en pausa muestra la pose 0 con `palette.muted`. El frame debe ser determinista
  (contador), no `SystemTime`.
- No modifiques la botonera, `DialProgress`, `ArtworkPlaceholder` ni el layout.

## Pruebas

Unitarias en `src/audio/spectrum.rs`, con PCM sintético (sin audio real):

- Una senoide de 1 kHz a 48 kHz debe tener su máximo en la banda cuyo rango
  contiene 1 kHz.
- Silencio -> todas las bandas a cero.
- Escalón hacia arriba y hacia abajo -> crecimiento/decrecimiento según
  `ATTACK`/`DECAY`.
- `band_edges` monótonas, dentro de 40..16 kHz y sin rangos vacíos.
- Cuantización: `0.0 -> 0`, `1.0 -> 4`, monótona.

Comprobaciones obligatorias:

```bash
cargo fmt
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo build
```

Integración manual:

1. Usa un reproductor MPRIS falso si no hay Vivaldi/YouTube activo. Si existe
   `/tmp/fake_mpris_gio.py`, reutilízalo; si no, crea un fake mínimo fuera del
   repo que exponga MPRIS en estado `Playing` y permita `PlayPause`.
2. Genera un tono y reprodúcelo en el sink por defecto:

   ```bash
   ffmpeg -y -f lavfi -i sine=frequency=1000:duration=30 -ac 1 -ar 48000 /tmp/tone.wav
   pw-play /tmp/tone.wav
   ```

3. Arranca `./target/debug/wayplay eDP-1`, cambia a un workspace vacío y captura
   con `grim` dos veces separadas ~0,5 s. Recorta la tarjeta en `1256,884` con
   `ffmpeg` y comprueba que el ecualizador y/o los bailarines cambian.
4. Pausa desde el reproductor o con `playerctl play-pause`. En ~1 s,
   `pgrep -af parec` debe estar vacío y las barras a cero.
5. Reanuda y comprueba que la captura vuelve.
6. Cierra Wayplay y verifica que no queda ningún `parec` vivo.
7. Repite la prueba de la Fase 2: clic en PLAY/PAUSE y NEXT con reproductor
   lento; la tarjeta no debe volver a `STANDBY`. Confirma que la región de
   entrada sigue siendo `add(0, 126, 640, 46)` si usas `WAYLAND_DEBUG=1`.
8. Mide CPU en pausa y reproduciendo.

Si el entorno no tiene servidor de audio o monitor disponible, documenta el
bloqueo, valida igualmente las funciones puras con tests y no inventes resultados.

## Documentación

- No marques la Fase 3 como implementada hasta haber validado la integración real.
- Cuando pase, actualiza `docs/desarrollo.md` (estado y tabla de fases) y, si
  cambiaste parámetros respecto a `docs/visualizador.md`, sincroniza ese documento.
- No reescribas documentación de fases anteriores.

## Entrega

Al terminar, responde en español con:

- Archivos creados/modificados y por qué.
- Cómo funciona el ciclo de vida de `parec` (arranque, pausa, cierre, errores).
- Parámetros finales de FFT/bandas/suavizado y cómo se mapean a la matriz 13×8.
- Salida de `fmt`, `clippy`, `tests` y `build`.
- Evidencia de la prueba real: capturas, `pgrep -af parec`, CPU.
- Diferencias visuales respecto a Fase 1/2 y confirmación de que no hay
  regresiones en controles, dial ni región de entrada.
- Limitaciones conocidas y qué queda para la Fase 4.
- Confirmación explícita de que NO has hecho commit ni push.
