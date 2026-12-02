# Integración MPRIS

MPRIS (Media Player Remote Interfacing Specification) es la interfaz D-Bus estándar que exponen Vivaldi, Spotify, mpv, VLC y la mayoría de reproductores de Linux. Wayplay la usa como única fuente de datos.

## Nombres y objetos

| Elemento | Valor |
| --- | --- |
| Bus | Sesión (`org.freedesktop.DBus`, `Connection::session()`) |
| Nombre del reproductor | `org.mpris.MediaPlayer2.<instancia>` |
| Objeto raíz | `/org/mpris/MediaPlayer2` |
| Interfaz de reproducción | `org.mpris.MediaPlayer2.Player` |
| Interfaz de la aplicación | `org.mpris.MediaPlayer2` |
| Propiedades | `org.freedesktop.DBus.Properties` |

Ejemplo real del equipo: `org.mpris.MediaPlayer2.vivaldi.instance2`.

## Descubrimiento

```rust
use zbus::Connection;

let conn = Connection::session().await?;
let dbus = zbus::fdo::DBusProxy::new(&conn).await?;

let players: Vec<String> = dbus
    .list_names()
    .await?
    .into_iter()
    .map(|name| name.to_string())
    .filter(|name| name.starts_with("org.mpris.MediaPlayer2."))
    // playerctld es un proxy que reenvía a otro reproductor: se excluye
    .filter(|name| name != "org.mpris.MediaPlayer2.playerctld")
    .collect();
```

Además de listar al arrancar, hay que escuchar `NameOwnerChanged` en `org.freedesktop.DBus` para detectar reproductores que aparecen o desaparecen.

## Proxy de reproducción

`zbus` genera el proxy a partir de un trait. El destino cambia por reproductor, así que se construye con `.destination(name)`:

```rust
use std::collections::HashMap;
use zbus::zvariant::OwnedValue;

#[zbus::proxy(
    interface = "org.mpris.MediaPlayer2.Player",
    default_path = "/org/mpris/MediaPlayer2"
)]
trait Player {
    #[zbus(property)]
    fn metadata(&self) -> zbus::Result<HashMap<String, OwnedValue>>;

    #[zbus(property)]
    fn playback_status(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn position(&self) -> zbus::Result<i64>;

    #[zbus(property)]
    fn can_play(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn can_pause(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn can_go_next(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn can_go_previous(&self) -> zbus::Result<bool>;

    fn play_pause(&self) -> zbus::Result<()>;
    fn next(&self) -> zbus::Result<()>;
    fn previous(&self) -> zbus::Result<()>;
    fn seek(&self, offset_us: i64) -> zbus::Result<()>;
}

let proxy = PlayerProxy::builder(&conn)
    .destination(name.clone())?
    .build()
    .await?;
```

`#[zbus(property)]` hace que el proxy cachee la propiedad y genere un stream `receive_<propiedad>_changed()`, por ejemplo `receive_playback_status_changed()`. El patrón está confirmado en la documentación de `zbus`.

## Propiedades relevantes

### `Metadata` (`a{sv}`)

| Clave | Tipo | Uso |
| --- | --- | --- |
| `xesam:title` | string | Título |
| `xesam:artist` | array de strings | Primer elemento como artista |
| `xesam:album` | string | Álbum |
| `mpris:length` | i64 (µs) | Duración para la barra |
| `mpris:artUrl` | string | Portada (`file://` o `http(s)://`) |
| `mpris:trackid` | object path | Identidad de la pista; descarta eventos viejos |
| `xesam:url` | string | URL de origen (diagnóstico) |

Los valores llegan como `OwnedValue`; hay que deserializar cada clave con su tipo y tolerar que falte.

### `PlaybackStatus`

`Playing`, `Paused` o `Stopped`. Se mapea a un enum propio; cualquier otro valor se trata como `Stopped`.

### `Position` y `Rate`

- `Position` está en microsegundos y **no** emite `PropertiesChanged` de forma continua.
- `Rate` suele ser `1.0`.
- Estrategia: muestrear `Position` cada `poll_position_ms` (1000 ms por defecto) mientras `Playing`, guardar `position_at = Instant::now()` y calcular en la UI:

```text
pos_actual = pos_muestreada + (ahora - position_at) * rate
```

- Reiniciar la muestra al recibir `Seeked`, al cambiar `mpris:trackid` o al pasar de pausa a reproducción.

## Señales

| Señal | Origen | Acción |
| --- | --- | --- |
| `PropertiesChanged` | `org.freedesktop.DBus.Properties` | Releer `Metadata`, `PlaybackStatus`, `Can*` |
| `Seeked(position)` | `org.mpris.MediaPlayer2.Player` | Reiniciar la posición |
| `NameOwnerChanged` | `org.freedesktop.DBus` | Añadir/quitar reproductor |

Con `zbus`, las propiedades pueden observarse con `receive_<prop>_changed()`; para un conjunto amplio es útil `zbus::fdo::PropertiesProxy::receive_properties_changed()` y filtrar por interfaz.

## Selección del reproductor

1. Si `config.player` está definido y existe, usarlo.
2. Si no, elegir el primer reproductor con `PlaybackStatus = Playing`.
3. Si ninguno suena, conservar el último que estuvo activo.
4. Si el elegido desaparece, repetir la selección.
5. Ignorar `playerctld` para no mostrar el mismo reproductor dos veces.

## Portada

- `file://`: leer el archivo y copiarlo a la caché de inmediato; Vivaldi puede usar temporales que se borran.
- `http(s)://`: descargar con `ureq` en un worker, con timeout y límite de tamaño.
- Si la URL cambia, invalidar la entrada anterior.
- Nombre de archivo: hash de la URL + extensión detectada.
- Decodificar con `image`, convertir a RGBA y pre-recortar las esquinas con el radio configurado.
- Si falla, usar un placeholder con el color de acento y la inicial del artista.

## Diagnóstico

```bash
# Listar reproductores
playerctl -l

# Ver metadatos del reproductor activo
playerctl metadata --format '{{playerName}}
{{status}}
{{title}} - {{artist}}
{{mpris:length}} / {{mpris:artUrl}}'

# Inspeccionar la interfaz D-Bus
busctl --user introspect org.mpris.MediaPlayer2.vivaldi.instance2 \
  /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2.Player

# Ver propiedades crudas
busctl --user get-property org.mpris.MediaPlayer2.vivaldi.instance2 \
  /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2.Player Metadata
```

## Casos límite

| Caso | Comportamiento esperado |
| --- | --- |
| Varios reproductores sonando | Gana el primero en `Playing`; se puede fijar uno con `player` |
| Reproductor pausado y otro sonando | Se cambia al que suena |
| `mpris:length = 0` | Barra indeterminada; mostrar solo tiempo transcurrido |
| `artUrl` ausente o rota | Placeholder, sin bloquear la UI |
| Título muy largo | Elipsis en la UI, sin cortar el modelo de datos |
| Pista cambia mientras descarga la portada | Descartar la descarga por `trackid` |
| `playerctld` presente | Excluido del listado |
| `ytm-rs`/`mpv` sin MPRIS | Se documenta; se evaluará un adaptador si hace falta |
