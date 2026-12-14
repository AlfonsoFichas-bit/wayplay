# Instalación

Pasos para compilar e instalar Wayplay en Manjaro Sway. El crate compila y las fases 0–4 están implementadas: configuración TOML integrada, tema VFD/Waybar, multi-monitor, unidad systemd en el repo y `config.toml` de ejemplo.

## 1. Requisitos

| Requisito | Estado en el equipo | Acción |
| --- | --- | --- |
| Sway/Wayland | Sway 1.12 | Nada |
| `wayland-client` | 1.26.0 | Nada |
| `xkbcommon` | 1.13.2 | Nada |
| `cc`, `pkg-config` | Presentes | Nada |
| `rustc`/`cargo` | Instalados con rustup (1.100.1) | Nada |
| `parec` | Presente (PipeWire) | Nada |
| Nerd Font | JetBrainsMono Nerd Font | Nada |

## 2. Instalar Rust

Opción recomendada, sin tocar paquetes del sistema:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
rustup default stable
rustc --version
cargo --version
```

Alternativa con pacman:

```bash
sudo pacman -S rustup
rustup default stable
```

`iced` 0.14 usa edición 2024; se necesita un stable reciente. No se requiere `cmake` con el renderer `tiny-skia`.

## 3. Compilar e instalar

### Desde crates.io (recomendado para usuarios)

```bash
cargo install wayplay
# binario en ~/.cargo/bin/wayplay (asegúrate de que esté en PATH)
```

`cargo install` compila el crate con las mismas dependencias de compilación que
la compilación local. No instala la configuración ni el servicio systemd; para
eso usa `wayplay --init-config` (ver paso 4) y crea la unidad a mano.

### Desde el repositorio

```bash
cd ~/TGZ/source/wayplay
cargo build --release
mkdir -p ~/.local/bin
install -Dm755 target/release/wayplay ~/.local/bin/wayplay
```

Comprobación rápida en primer plano (sin servicio):

```bash
~/.local/bin/wayplay
```

Si falla por no encontrar la sesión Wayland, ejecutarlo desde una terminal dentro de Sway (no desde una TTY).

## 4. Directorios de usuario

Con el binario ya instalado (crates.io o repositorio):

```bash
wayplay --init-config            # escribe ~/.config/wayplay/config.toml
# o, si prefieres hacerlo a mano desde el repo:
# mkdir -p ~/.config/wayplay ~/.cache/wayplay/art
# cp config/config.toml ~/.config/wayplay/config.toml
```

`--init-config` no sobrescribe una configuración existente; añade `--force`
para reemplazarla. El archivo generado es la plantilla comentada del repo.

- Configuración: `~/.config/wayplay/config.toml` (ver [configuracion.md](configuracion.md)). La plantilla comentada vive en `config/config.toml`.
- Caché de portadas: `~/.cache/wayplay/art/`.
- Logs: `journalctl --user -u wayplay` cuando corre como servicio.

Si no se copia la plantilla, Wayplay arranca con los valores por defecto y no falla.

## 5. Servicio systemd de usuario

La unidad vive en el repo: [`systemd/wayplay.service`](../systemd/wayplay.service).

```ini
[Unit]
Description=Wayplay - music widget for the Sway wallpaper
Documentation=file://%h/TGZ/source/wayplay/docs/README.md
PartOf=sway-session.target
After=sway-session.target

[Service]
Type=simple
ExecStart=%h/.local/bin/wayplay
Restart=on-failure
RestartSec=1
Environment=RUST_LOG=wayplay=info

[Install]
WantedBy=sway-session.target
```

Si instalaste con `cargo install`, cambia `ExecStart` por
`%h/.cargo/bin/wayplay` (el servicio no hereda el `PATH` de tu shell).

Instalar y activar:

```bash
mkdir -p ~/.config/systemd/user
cp systemd/wayplay.service ~/.config/systemd/user/wayplay.service
systemctl --user daemon-reload
systemctl --user enable --now wayplay.service
systemctl --user status wayplay.service
```

Operaciones habituales:

```bash
systemctl --user restart wayplay
systemctl --user stop wayplay
journalctl --user -u wayplay -f
```

El patrón es el mismo que usa `waybar.service` en este equipo: `PartOf` y `WantedBy=sway-session.target`.

## 6. Integración con Sway

### Ocultar el overlay de atajos

El overlay de Manjaro Sway (`nwg-wrapper` + `help.sh`) se lanza en cada recarga. Para dejarlo invisible:

```bash
touch ~/.local/help_disabled
```

Si además se quiere eliminar el proceso aunque esté en modo invisible, crear `~/.config/sway/config.d/wayplay.conf`:

```text
# Wayplay: el overlay de ayuda no debe tapar el widget
exec_always pkill -U $USER -f 'nwg-wrapper.*help.sh'
```

Recargar Sway:

```bash
swaymsg reload
```

Nota: `$mod+question` sigue alternando el overlay porque `help.sh --toggle` borra el lockfile.

### Wallpaper

No hay que cambiar `swaybg`: Wayplay se dibuja en la capa `bottom`, por encima del fondo. El script de wallpaper aleatorio puede seguir funcionando igual.

## 7. Verificar que se ve

Las superficies layer-shell no aparecen en `swaymsg -t get_tree` como ventanas normales. La comprobación visual es una captura:

```bash
grim /tmp/wayplay.png
```

Abrir la imagen y confirmar:

1. La tarjeta está abajo a la derecha.
2. Se ve sobre el wallpaper.
3. Al abrir una ventana encima, la ventana tapa la tarjeta (capa `bottom`).
4. La tarjeta no roba el foco del teclado.

## 8. Desinstalar

```bash
systemctl --user disable --now wayplay.service
rm ~/.config/systemd/user/wayplay.service
cargo uninstall wayplay          # si se instaló desde crates.io
rm ~/.local/bin/wayplay          # si se instaló desde el repositorio
rm -rf ~/.config/wayplay ~/.cache/wayplay
swaymsg reload
```

Si se creó `~/.config/sway/config.d/wayplay.conf`, borrarlo también.

## Problemas frecuentes

| Síntoma | Causa probable | Solución |
| --- | --- | --- |
| `failed to connect to Wayland` | Servicio sin entorno de sesión | Revisar `PartOf/After=sway-session.target`; probar el binario desde una terminal en Sway |
| No se ve la tarjeta | Capa incorrecta o tamaño 0 | Revisar config; probar `layer = "top"` temporalmente con `grim` |
| La tarjeta aparece bajo `swaybg` | Orden de superficies | Usar `bottom` (no `background`) y confirmar que `swaybg` está en `background` |
| No detecta música | MPRIS no expuesto o reproductor pausado | `playerctl -l`, `busctl --user list \| grep -i mpris` |
| El overlay tapa el widget | `nwg-wrapper` visible | `touch ~/.local/help_disabled` y recargar |
| CPU alta en pausa | Visualizador no se detuvo | Revisar el ciclo de vida en [visualizador.md](visualizador.md) |
