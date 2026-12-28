# SharkCustom: contexto para Claude

Capa de personalización para Windows 11 de Kyo (KyoSumiVT). Kyo diseña y prueba; el código lo escribe Claude. Kyo no programa: las instrucciones para ella van en español, claras y sin jerga.

No forma parte de la familia SharkTools: sus reglas (GPL, Ko-fi, web, catálogo) no se aplican salvo que Kyo lo pida.

## Reglas

- Rust nativo, sin navegador embebido ni frameworks web. Gráficos: D3D11 + Direct2D + DirectWrite + DirectComposition (crate `windows` 0.61).
- El consumo manda: nada se redibuja en bucle; solo se dibuja cuando algo cambia. Cualquier sondeo periódico debe justificarse y ser barato.
- Nunca inyectar código en otros procesos ni abrir procesos con permisos de lectura de memoria (antitrampas). Solo `PROCESS_QUERY_LIMITED_INFORMATION`.
- Comentarios del código en inglés. Textos de interfaz, registro y `config.toml` en español.
- Datos en `%APPDATA%\KyoSumiVT\SharkCustom` (`config.toml`, `registro.log`).
- Sin paletas de marca de KyoSumi: estética neutra y sobria.

## Estructura

- `main.rs`: arranque, ventanas, bucle de mensajes, menú y aplicación de estados.
- `gamemode.rs`: lógica pura del modo juego (con tests). `sensors.rs`: lectura de Windows (ventana en primer plano, procesos, GPU por PDH).
- `layout.rs`: colocación por monitor (lógica pura, con tests). `monitors.rs`: lista de monitores y tabletas.
- `taskbar.rs`: ocultar (fantasma: capa transparente y sin clics + auto-ocultar) y restaurar la barra de Windows; vigilante (`--vigilante <pid>`) y `--restaurar`.
- `tray.rs`: bandeja propia (ventana oculta `Shell_TrayWnd` delante de la de Explorer; anota iconos, reenvía todo a Explorer, incluidos los `SHAppBarMessage` con su memoria compartida). `traydata.rs`: lectura de los mensajes de `Shell_NotifyIcon` (lógica pura, con tests).
- `traypanel.rs`: panel con los iconos agrupados de la bandeja.
- `bar.rs`, `pill.rs`: barra (visible = siempre a todo el borde; con avisos de atención, contador de ventanas, arrastrar para ordenar y franja de mostrar escritorio al pie) (coordenadas canónicas: x = distancia al borde, y = a lo largo) y pliegue. `gfx.rs`: dispositivo gráfico y superficies DirectComposition.
- `launcher.rs`: cajón de apps (saludo con el próximo evento y el dato del día, fijadas con grupos y nombres propios en `cajon.toml`, apps y archivos recientes de la carpeta Recent de Windows, todas las apps A-Z con la rueda, búsqueda de apps, archivos, ajustes de Windows y cuentas; lista de shell:AppsFolder en un hilo aparte, recientes en `recientes.txt`; nace del botón o, con la tecla Windows, desde abajo). `drawer.rs`: grupos y nombres del cajón (lógica pura, con tests). `quick.rs`: cuentas, ajustes de Windows, nombres en español y cortes de nombre en dos líneas (lógica pura, con tests). `search.rs`: búsqueda (lógica pura, con tests). `winkey.rs`: tecla Windows con un gancho de teclado de bajo nivel en un hilo propio (en nuestro proceso; responde aunque el hilo principal esté ocupado; se quita con juego a pantalla completa).
- `audio.rs`: volumen y dispositivos con Core Audio (avisos por callback, sin sondeo); el predeterminado se cambia con la interfaz no documentada `IPolicyConfig`. `audiopanel.rs`: panel de audio junto al altavoz. `net.rs`: conexión (`GetAdaptersAddresses`), internet (`INetworkListManager`), contadores (`GetIfEntry2`) y aviso de cambios (`NotifyIpInterfaceChange`). `wifi.rs`: Wi-Fi con la API WLAN (solo abierta con el panel). `netpanel.rs`: panel de red; la velocidad se mide cada segundo solo mientras está abierto.
- `island.rs`: isla arriba en el centro (estilo notch); se anima solo al cambiar de estado (temporizador de 15 ms únicamente durante la animación). `media.rs` sigue la música por eventos de Windows (sin sondeo salvo el progreso con el panel abierto).
- `calpanel.rs`: calendario al hacer clic en la hora: mes, agenda del día con eventos por horas, formulario y barra ✨ para pedirle cambios a Claude (`calendar.rs`: cuadrícula del mes; `events.rs`: eventos en `eventos.toml`, avisos, texto del próximo evento y lo que se manda a la IA; ambos lógica pura con tests). Los avisos salen en la isla con el temporizador de cada minuto que ya existía. La campana de la barra abre el centro de notificaciones de Windows (`ms-actioncenter:`); uno propio necesitaría identidad de paquete (`UserNotificationListener`).
- `ai.rs`: llamadas a Claude (crate `anthropic`, en un hilo con tokio de un solo hilo; solo cuando Kyo usa la barra ✨ o, una vez al día, para el dato del cajón, guardado en `dato_del_dia.txt`). `secret.rs`: la clave de Claude y la contraseña de OBS, cifradas con DPAPI en `clave_claude.bin` y `clave_obs.bin`; nunca en `config.toml`, el repo ni el registro.
- `dashpanel.rs`: panel de la isla (reloj, uso del PC, música). `sysinfo.rs`: CPU (`GetSystemTimes`), RAM y GPU/temperatura con `nvml.dll` cargada solo con el panel abierto. `media.rs`: música con `GlobalSystemMediaTransportControlsSessionManager` (WinRT) en un hilo propio, solo con el panel abierto.
- `theme.rs`: paleta (oscura/clara, acento ajustado para leerse bien, tinte suave del fondo) y elección del color más vivo de una imagen (lógica pura, con tests). Los colores se piden con `gfx::th::*`; nunca colores fijos para fondos y textos. `wallpaper.rs`: lee el fondo en miniatura en un hilo y el modo claro/oscuro de Windows; se vuelve a leer solo con `WM_SETTINGCHANGE`.
- `logo.rs`: icono del botón del lanzador (cuadrícula, relieve, cristal, agua o imagen propia), dibujado en una caja de 32×32 con el color de acento.
- `apps.rs`: apps fijadas, iconos, ventanas abiertas (varias por app, en orden Z). `previewpanel.rs`: vista previa al pasar el ratón por una app (miniaturas en vivo de DWM, título y botón de cerrar; solo el nombre si no está abierta). `jumplist.rs`: archivos recientes de una app (`IApplicationDocumentLists`), leídos solo al abrir su menú. `appbar.rs`: reserva de espacio. `autostart.rs`: inicio con Windows.
- `config.rs`: configuración TOML con valores por defecto comentados; `save_value` edita una clave con `toml_edit` sin perder comentarios.
- `switcher.rs`: Alt+Tab propio (panel con miniaturas en vivo de DWM; sale a los 110 ms si Alt sigue pulsado; flechas, Supr cierra, clic elige). `alttab.rs`: cuadrícula y movimientos (lógica pura, con tests). Las teclas llegan del gancho de `winkey.rs` (funciones WINKEY, ALTTAB, CLIPBOARD, SNIP; todo se quita con juego a pantalla completa).
- `cliphist.rs`: historial del portapapeles (textos e imágenes, fijados, días, colores con hex/RGB, no guarda lo que parece una clave; lógica pura, con tests), en `portapapeles\portapapeles.json` + PNG. `clipboard.rs`: aviso de copia (`AddClipboardFormatListener`, sin sondeo), lectura y escritura, respeta lo que los gestores de contraseñas marcan como privado. `clippanel.rs`: panel de Win+V (pegar vuelve a la ventana anterior y manda Ctrl+V). Se pausa en directo.
- `snip.rs`: Win+Mayús+T, elegir una zona de la pantalla (ventana oscura con agujero) y tarjeta con el texto leído. `ocr.rs`: OCR de Windows (`Windows.Media.Ocr`, sin internet; japonés si está instalado) para zonas, imágenes y PDF (`Windows.Data.Pdf`, hasta 60 páginas) en un hilo.
- `live.rs` + `obsws.rs` (protocolo WebSocket de OBS 5, lógica pura con tests): «En directo» cuando OBS emite; solo conecta con OBS abierto; contraseña cifrada en `clave_obs.bin`. En directo: todo lo nuestro fuera de la captura, historial en pausa, modo Ligero e icono de ondas en la barra (mando = rendimiento). También se enciende a mano desde el menú del logo.
- `settings.rs`: app de ajustes (ventana normal, solo existe abierta; cada cambio guarda y recarga). `settingsmodel.rs`: secciones y filas, y qué clave lee/escribe cada una (lógica pura, con tests).

## Comprobar

`cargo test` corre en Linux. Para la parte de Windows: `cargo clippy --target x86_64-pc-windows-msvc -- -D warnings`. El CI (`.github/workflows/build.yml`) compila en Windows y sube el ejecutable como artefacto.
