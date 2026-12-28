# SharkFiles (nombre provisional): contexto para Claude

Explorador de archivos propio de Kyo, compañero de SharkCustom. Crate independiente dentro de este repo: solo lee `../src/theme.rs`, `gfx.rs` y `wallpaper.rs`. Valen las reglas de `../CLAUDE.md` (Rust nativo, consumo mínimo, sin inyección, código en inglés y textos en español).

## Reglas
- Los archivos de Kyo son sagrados: copiar, mover, renombrar y borrar solo con `IFileOperation` (`ops.rs`), que pregunta antes de reemplazar; borrar es siempre a la papelera. Nunca `std::fs::rename` ni `remove_*`.
- El registro no escribe nombres ni contenidos de archivos.
- Zips (`zips.rs`): se extrae primero a una carpeta temporal oculta nuestra junto al zip y de ahí lo mueve `IFileOperation`, que pregunta si algo ya existe. Las rutas pasan por `safe_path` (nada sale de la carpeta elegida); enlaces y rutas con «..» se omiten y se avisa. Solo se borra lo que crea la app (la temporal o un zip a medias). Rar y 7z siguen con «Abrir».
- Video y audio en la vista rápida (`media.rs`): Media Foundation, creado al dar a reproducir y liberado al cerrar. El video va en una capa bajo la ventana (DirectComposition) y `paint.rs` deja un hueco; no se redibuja por fotograma. `mfplat.dll` se carga solo al reproducir.
- La app se instala sola (`install.rs`), sin instalador aparte: al abrirla por primera vez pregunta y deja una copia fija en `%LOCALAPPDATA%\KyoSumiVT\SharkFiles`, el acceso del menú Inicio y la entrada en las apps instaladas de Windows (`--desinstalar`). Abrir un .exe más nuevo actualiza la copia. Solo para el usuario actual.
- Abrir carpetas y Win+E (`default.rs`) es opcional, solo en HKCU y se deshace con el mismo interruptor. El registro apunta a una copia fija en `%LOCALAPPDATA%\KyoSumiVT\SharkFiles`, no al .exe descargado.
- Orden: botones en la cabecera (menú si no caben), guardado en Ajustes (`orden`, `al_reves`). Por fecha y por tipo hay secciones (`Grid::heads`); por fecha, las carpetas van mezcladas con los archivos. Ordenar nunca mueve archivos de sitio.
- Buscar y medir carpetas (`scan.rs`, `app/deep.rs`) corren en un hilo solo mientras hacen falta: soltar su `Leash` (borrar el texto, Esc, salir de la carpeta) los para. Nada de índices ni de trabajo en reposo.
- Deshacer (`ops.rs`): cada operación devuelve un `Undo` con lo que `IFileOperation` dice que hizo. Lo que se mezcló con algo que ya existía o lo reemplazó no se deshace. Una copia deshecha va a la papelera. La pila vive en memoria (50 pasos).
- Renombrar varios (`batch.rs`, `app/many.rs`): se ve antes de aplicar; por rondas, para que los nombres cruzados no choquen.
- Pestañas (`app/tabs.rs`): la que está delante vive en su `Pane`, las demás en `Pane::tabs`. Se recuerdan las del panel principal. Lo que se abre desde fuera va a su pestaña o a una nueva.
- Unidades extraíbles: aparecen con `WM_DEVICECHANGE` (sin sondeo); expulsar usa el verbo «eject» de Windows tras sacar de allí las pestañas (`leave_drive`).
- Nada se señala solo con color: los colores llevan su nombre y las carpetas, símbolo.
- Horas en formato de 12 horas.

## Estructura
- Lógica pura con tests: `batch.rs`, `scan.rs`, `model.rs`, `field.rs` (campo de texto), `icons.rs`, `settings.rs`, `zips.rs` (salvo su módulo `win`).
- `window.rs`: ventana y mensajes. `app.rs`: estado y qué hace cada clic o tecla. `paint.rs`: dibujo; rellena `hits` con lo que se puede pulsar. `kit.rs`: ayudas de dibujo en píxeles lógicos.
- Lo que abre menús, diálogos o arrastra va en `App::effects` y se ejecuta con el estado libre (`window::with`).
- `worker.rs`: hilos (carpetas, miniaturas, vista previa, avisos de cambios). `shell.rs`: portapapeles, arrastre, menú de Windows.
- `check.rs`: `--probar` (operaciones reales en una carpeta temporal) y `--captura <carpeta>` (pantallas a PNG). `tools/ventana.ps1`: usa la ventana real en GitHub con ratón y teclado.
- Datos: `%APPDATA%\KyoSumiVT\SharkFiles` (`ajustes.toml`, `registro.log`).

## Comprobar
`cargo test`; `cargo clippy --all-targets --target x86_64-pc-windows-msvc -- -D warnings`. CI: `.github/workflows/explorador.yml`; con `[capturas]` en el mensaje del commit, las capturas salen también en el registro en base64.
