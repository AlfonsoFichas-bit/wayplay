# Arquitectura

## Visión general

Wayplay es un proceso único con tres orígenes de eventos y un bucle de interfaz:

1. **D-Bus/MPRIS:** estado del reproductor y metadatos.
2. **Audio:** muestras del monitor del sink para el visualizador.
3. **Wayland:** eventos de la superficie layer-shell y de iced.

```mermaid
flowchart LR
    P[Reproductor MPRIS\nVivaldi, Spotify, mpv...] -->|D-Bus PropertiesChanged / Seeked| Z[zbus async\nTokio task]
    Z -->|Snapshot por canal| S[AppState en iced]
    A[Monitor PipeWire\nparec] -->|PCM float32le| F[FFT / bandas\nhilo workers]
    F -->|Vec de bandas @30 fps| S
    C[config.toml\ncolors.css] -->|inicio / recarga| S
    S -->|view| I[iced + tiny-skia]
    I -->|wl_shm buffer| L[zwlr_layer_surface\ncapa bottom]
    L --> W[Sway compositor]
    W --> D[swaybg\ncapa background]
    W --> V[Ventanas normales]
```

## Orden de capas en Sway

```text
overlay   ← ventanas de ayuda/HUD (no usado)
top       ← barras y avisos
────────── ventanas normales ──────────
bottom    ← WAYPLAY (sobre el fondo, bajo las ventanas)
background ← swaybg / wallpaper
```

Wayplay elige `bottom` en lugar de `background` porque así queda por encima de `swaybg` con independencia del orden en que se creen las superficies.

Ver el fundamento en [decisiones.md](decisiones.md#adr-004-capa-bottom).

## Componentes

| Módulo | Responsabilidad |
| --- | --- |
| `main.rs` | Arranca logging, carga `Config`, valida la salida contra Sway y lanza `iced_layershell::daemon` con los ajustes de la superficie. |
| `app.rs` | `State`, `Message`, `update`, `view` de iced. Es el único sitio que muta el estado de la UI. |
| `config.rs` | Parser TOML, valores por defecto, validación, paleta Waybar (`colors.css`) y resolución de tema. |
| `mpris/client.rs` | Enumera nombres en D-Bus, crea proxies y decide el reproductor activo. |
| `mpris/model.rs` | `Track`, `PlaybackStatus`, `PlayerSnapshot`; conversiones desde `a{sv}`. |
| `mpris/service.rs` | Tarea `tokio` que suscribe a cambios y envía `Snapshot` a iced por canal. |
| `artwork.rs` | Resuelve `mpris:artUrl`, descarga (`spawn_blocking`)/copia, decodifica, aplica estilo VFD/recorte y cachea. |
| `audio/capture.rs` | Lanza `parec`, lee PCM en un hilo, limita la emisión a ~30 fps y publica bandas. |
| `audio/spectrum.rs` | Ventana Hann, FFT y mapeo logarítmico a columnas VFD. |
| `ui/card.rs` | Composición de la tarjeta VFD: portada mini, texto, dial de progreso, botonera inferior, ecualizador y bailarines. |
| `ui/theme.rs` | Paleta VFD por defecto y constantes de layout. La paleta Waybar se resuelve en `config.rs`. |

## Modelo de datos

```rust
struct Track {
    id: String,          // mpris:trackid
    title: String,       // xesam:title
    artist: String,      // xesam:artist[0]
    album: String,       // xesam:album
    length_us: u64,      // mpris:length en microsegundos
    art_url: Option<String>,
}

enum PlaybackStatus { Playing, Paused, Stopped }

struct PlayerSnapshot {
    player: String,      // nombre bus sin el prefijo org.mpris.MediaPlayer2.
    track: Option<Track>,
    status: PlaybackStatus,
    position_us: u64,
    position_at: Instant, // para interpolar hasta el siguiente sondeo
    can_play: bool,
    can_pause: bool,
    can_go_next: bool,
    can_go_previous: bool,
    can_seek: bool,
}
```

La posición de MPRIS no notifica cambios de forma continua: se sondea a 1 Hz mientras el estado es `Playing`, se interpola localmente con `position_at` y se reinicia al recibir `Seeked` o al cambiar `trackid`.

## Hilos y canales

```mermaid
flowchart TB
    M[Main / iced event loop] --- C1[tokio::sync::watch Snapshot]
    M --- C2[mpsc Vec de bandas]
    M --- C3[mpsc Handle de portada]
    T[Tokio runtime: zbus] --- C1
    T --- W1[Worker de portada: ureq / image]
    W1 --- C3
    W2[Worker de audio: parec] --- C2
    W3[Worker FFT] --- C2
```

- El bucle de iced nunca bloquea en D-Bus, HTTP ni lectura de PCM.
- Los workers terminan al pausar o al cerrar el reproductor.
- Los mensajes que llegan tarde (por ejemplo, una portada de una pista anterior) se descartan comparando `trackid`.

## Estructura de ficheros actual

```text
wayplay/
├── Cargo.toml
├── config/config.toml     # plantilla comentada
├── systemd/wayplay.service
├── docs/                  # esta carpeta
└── src/
    ├── main.rs
    ├── app.rs
    ├── config.rs
    ├── artwork.rs
    ├── error.rs
    ├── mpris/{mod.rs, client.rs, model.rs, service.rs}
    ├── audio/{mod.rs, capture.rs, spectrum.rs}
    └── ui/{mod.rs, card.rs, theme.rs}
```

La unidad `wayplay.service` vive en `systemd/wayplay.service` y se instala en `~/.config/systemd/user/`; ver [instalacion.md](instalacion.md).

## Ciclo de repintado

| Disparador | Frecuencia | Acción |
| --- | --- | --- |
| `PropertiesChanged` / `Seeked` / `NameOwnerChanged` | Por evento | Actualizar texto, estado y portada |
| Progreso mientras suena | 1 Hz de sondeo, interpolado | Repintar barra y tiempos |
| Visualizador mientras suena | 30 fps | Repintar solo las barras |
| Pausa / sin reproductor | Ninguna | La tarjeta queda estática o se desvanece |

La superficie es pequeña (640×172 a escala 1), así que `tiny-skia` puede repintar el buffer completo sin coste apreciable. El objetivo es ~0 % de CPU en reposo y <5 % reproduciendo.

## Manejo de errores

| Situación | Comportamiento |
| --- | --- |
| No hay reproductores | Tarjeta atenuada o reloj, según config |
| El reproductor desaparece | Limpiar metadatos y liberar workers |
| `artUrl` roto o no descargable | Placeholder; se reintenta al cambiar de pista |
| Config inválida | Aviso en log y valores por defecto |
| D-Bus desconectado | Reconectar con retroceso exponencial |
| Bus visualizador lleno | Descartar las muestras más antiguas |

## Detalles de layer-shell

La ventana se configura con `LayerShellSettings`: `anchor = Bottom | Right`, `size = Some((width, height))` según `config.toml`, `exclusive_zone = 0`, `layer` según configuración, `keyboard_interactivity = None`, márgenes `[right, bottom]` y salida `TargetScreen(output)` o `AllScreens` cuando `output = "all"`. El crate expone acciones `#[to_layer_message]` como `LayerChange`, `ExclusiveZoneChange`, `KeyboardInteractivityChange` y `SetInputRegion`. La región de entrada de los controles se aplica a la primera superficie; con `output = "all"` las demás permanecen click-through.
