# Decisiones de diseño (ADR)

Registro de las decisiones acordadas. Cada una indica contexto, decisión, alternativas y consecuencias. Las marcadas como **aceptada** guían la implementación; las marcadas como **a revisar** se validan en el spike.

---

## ADR-001: No usar `ratatui`

- **Fecha:** 2026-12-01
- **Estado:** aceptada

**Contexto:** se preguntó si la interfaz se construiría con `ratatui`.

**Decisión:** no. `ratatui` dibuja celdas de texto en una terminal; Wayplay necesita una superficie Wayland con píxeles para mostrar portada, tipografía real, transparencia y visualizador.

**Alternativas descartadas:**

- TUI en una ventana de `foot`/`wezterm`: quedaría como ventana normal, no como fondo, y la portada dependería de protocolos de imagen del terminal.
- Usar `ratatui` como motor de layout y volcar su buffer a píxeles: complejidad extra sin ventajas frente a `iced`/`cosmic-text`.

**Consecuencias:** se descarta también un modo `--tui` de depuración; el proyecto se centra solo en el widget gráfico.

---

## ADR-002: `iced` + `iced_layershell` para la interfaz

- **Fecha:** 2026-12-01
- **Estado:** aceptada

**Contexto:** hay que elegir cómo construir la UI dentro de una superficie layer-shell.

**Decisión:** `iced` 0.14 con `iced_layershell` 0.19.1. El crate se encarga de registrar la superficie, anclaje, capa, tamaño y eventos; `iced` aporta widgets, imágenes, texto y animaciones.

**Alternativas:**

- `smithay-client-toolkit` 0.21 + `tiny-skia` + `cosmic-text`: control total y menos dependencias, pero mucha plomería de layout.
- GTK4 + `gtk4-layer-shell`: CSS y layout fáciles, pero runtime más pesado.
- `egui` con integración layer-shell: menos maduro.

**Consecuencias:** se fija la versión para evitar rupturas de API; `iced_layershell` 0.19.1 depende de `iced` 0.14.

---

## ADR-003: Renderer `tiny-skia` (software)

- **Fecha:** 2026-12-01
- **Estado:** aceptada, a validar en el spike

**Contexto:** `iced` puede renderizar con `wgpu` (GPU) o `tiny-skia` (software).

**Decisión:** empezar con `tiny-skia`.

**Motivo:** la superficie es pequeña (`640×172`), el visualizador se limita a 30 fps y se evita depender de EGL/Vulkan y de drivers gráficos. El equipo no tiene `cmake`, y esta ruta mantiene el build simple.

**Consecuencias:** si el rendimiento no alcanza, se puede cambiar a `wgpu` sin rehacer la UI. Medir CPU en el spike.

---

## ADR-004: Capa `bottom`

- **Fecha:** 2026-12-01
- **Estado:** aceptada

**Contexto:** el widget debe verse como parte del fondo, pero `swaybg` ya ocupa la capa `background`.

**Decisión:** usar `Layer::Bottom` con `exclusive_zone = 0`.

**Motivo:** `bottom` está por encima de `background` y por debajo de las ventanas normales, que es exactamente el comportamiento pedido. Depender de `background` obligaría a competir con `swaybg` por el orden de creación.

**Alternativas:**

- `overlay`: HUD siempre visible, pero tapa las ventanas.
- Generar un PNG y cambiar el wallpaper: no permite progreso ni visualizador fluidos.

**Consecuencias:** los clics solo llegan al widget cuando ninguna ventana lo cubre. Los controles por teclado de Sway (`playerctl`) siguen disponibles siempre.

---

## ADR-005: MPRIS directo con `zbus`

- **Fecha:** 2026-12-01
- **Estado:** aceptada

**Contexto:** se puede leer el estado con `playerctl` como subproceso o hablar D-Bus directamente.

**Decisión:** `zbus` y proxies tipados de `org.mpris.MediaPlayer2.Player`.

**Motivo:** evita parsear texto, permite suscribirse a `PropertiesChanged` y `Seeked`, y da acceso a `Position`, `Can*` y métodos de control. `playerctl` ya está instalado, pero se usa solo para diagnóstico.

**Consecuencias:** hay que gestionar reconexión, nombres que aparecen/desaparecen y la diferencia entre `playerctld` y los reproductores reales (se excluye el proxy).

---

## ADR-006: `zbus` async sobre Tokio, puente a iced

- **Fecha:** 2026-12-01
- **Estado:** aceptada

**Contexto:** `zbus` ofrece API async y, según su roadmap, la API bloqueante está en retirada.

**Decisión:** ejecutar zbus en una tarea Tokio y enviar `Snapshot` a iced mediante un canal; iced lo consume con una `Subscription`.

**Consecuencias:** el hilo de UI no se bloquea. Se añaden `tokio`, `futures-util` y un pequeño adaptador de suscripción.

---

## ADR-007: Caché de portada mini con pre-procesado VFD

- **Fecha:** 2026-12-01 (actualizado 2026-12-02)
- **Estado:** aceptada

**Contexto:** `mpris:artUrl` puede ser `file://` (Vivaldi usa temporales) o `http(s)`, y el tamaño/formato varía. Con el rediseño VFD, la portada es una miniatura (`72×72`) a la izquierda integrada con el display.

**Decisión:** copiar/descargar a `~/.cache/wayplay/art/` con nombre derivado de un hash de la URL, decodificar con `image` (ejecutando `ureq` en `spawn_blocking`), pre-recortar las esquinas y convertirla a duotono/pixelado VFD (`#000808` → `#70f4e4`) por defecto (con opción `"color"` en `config.toml`) antes de subir la textura a iced.

**Consecuencias:** se evita depender de archivos temporales del reproductor y el procesado de portada se hace una sola vez por pista, sin coste por frame. Se necesita invalidación por URL/estilo y límite de tamaño de caché.

---

## ADR-008: Visualizador con `parec` + `rustfft`

- **Fecha:** 2026-12-01
- **Estado:** aceptada, a validar en el spike

**Contexto:** el equipo usa PipeWire 1.6.12 con compatibilidad Pulse; `cava` no está instalado.

**Decisión:** capturar el monitor del sink por defecto con `parec` (`float32le`, 48 kHz, mono) y calcular la FFT en Rust con `rustfft`.

**Alternativas:**

- Instalar `cava` y parsear su salida: añade una dependencia externa y un formato que mantener.
- Visualizador simulado con la posición de MPRIS: no representa el audio real.

**Consecuencias:** la captura es global (todo el audio del sistema), no por reproductor. El proceso se detiene al pausar para no consumir CPU.

---

## ADR-009: Ocultar el overlay de atajos de Manjaro Sway

- **Fecha:** 2026-12-01
- **Estado:** aceptada

**Contexto:** `nwg-wrapper` se lanza en cada recarga y muestra una lista de atajos que puede solaparse con el widget.

**Decisión:** crear `~/.local/help_disabled` para que arranque invisible y, opcionalmente, matarlo desde `~/.config/sway/config.d/`.

**Consecuencias:** `$mod+question` vuelve a mostrarlo (borra el lockfile); es el comportamiento esperado del sistema.

---

## ADR-010: Configuración TOML + paleta VFD por defecto y Waybar opcional

- **Fecha:** 2026-12-01 (actualizado 2026-12-02)
- **Estado:** aceptada

**Contexto:** aunque el equipo tiene `~/.config/waybar/colors.css` administrado por el theme switcher, se decidió dar al widget la estética retro VFD de `docs/vid/radio/radio-vfd.mp4` (`#000808`, `#081c1c`, `#70f4e4`, `#fc40b0`).

**Decisión:** `~/.config/wayplay/config.toml` usa `theme = "vfd"` por defecto; si el usuario configura `theme = "waybar"`, lee `@define-color` de `colors.css`; también permite `theme = "custom"` con colores explícitos.

**Consecuencias:** la identidad visual VFD se conserva por defecto independientemente del tema global de Waybar, manteniendo compatibilidad opcional con `colors.css`.

---

## ADR-011: Servicio `systemd --user`

- **Fecha:** 2026-12-01
- **Estado:** aceptada

**Contexto:** Waybar ya se gestiona con `waybar.service`, `PartOf=sway-session.target` y `WantedBy=sway-session.target`.

**Decisión:** replicar ese patrón en `wayplay.service`.

**Consecuencias:** arranca y muere con la sesión Sway, se reinicia si falla y los logs quedan en `journalctl --user -u wayplay`.

---

## ADR-012: Una superficie por salida, empezando por `eDP-1`

- **Fecha:** 2026-12-01
- **Estado:** aceptada (Fase 4)

**Contexto:** el equipo tiene una sola salida, pero el diseño debe contemplar multi-monitor.

**Decisión:** se acepta `output = "eDP-1"` para una salida concreta y `output = "all"` para crear una superficie por salida. El valor por defecto sigue siendo una sola superficie.

**Consecuencias:** `iced_layershell`/`layershellev` crean una superficie por salida con `StartMode::AllScreens`. La región de entrada de los controles se aplica a la primera superficie; las demás son click-through. El visualizador se comparte entre superficies, así que no se captura audio dos veces.

---

## ADR-013: Estética VFD (`640×172`) con portada mini

- **Fecha:** 2026-12-02
- **Estado:** aceptada

**Contexto:** se eligió adaptar el diseño del reproductor de radio VFD observado en `docs/vid/radio/radio-vfd.mp4` manteniendo una portada de pista en versión mini.

**Decisión:** adoptar dimensiones lógicas `640×172` (proporción fiel al diseño de referencia), portada mini `72×72` a la izquierda en duotono VFD, progreso tipo dial graduado con cursor magenta, pareja de bailarines dot-matrix animada al reproducir, ecualizador VFD de bloques discretos (`13×8`) con segmentos fantasma y botonera rectangular inferior.

**Consecuencias:** obliga a dibujar varios elementos en `canvas` (`tiny-skia`) con estilo pixel/VFD, lo que sigue siendo ligero en `640×172` y permite controlar exactamente las celdas apagadas y picos.
