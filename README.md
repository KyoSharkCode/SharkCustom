# SharkCustom

Capa de personalización ligera para Windows 11: una barra flotante propia, un pliegue con la hora y la fecha y un modo juego que la duerme cuando juegas o haces directo. Escrita en Rust, nativa, sin navegador embebido.

> **Estado:** versión 0.4 (en pruebas). Añade los iconos de la bandeja en el pliegue y oculta mejor la barra de Windows.

## Qué hace (0.4)

- **Fijar apps:** la barra y el lanzador tienen cada uno su lista. Clic derecho en una app del lanzador → «Fijar en el lanzador» / «Fijar en la barra» (o «Quitar…»); clic derecho en una app de la barra → «Fijar en la barra» / «Quitar de la barra». Se guardan en `fijadas.txt` (barra) y `fijadas_lanzador.txt` (lanzador). Al principio las dos copian las apps fijadas en la barra de Windows.
- **Lanzador:** la tecla Windows (sola) o un clic en el botón de SharkCustom abre una ventana centrada para buscar cualquier app instalada, también las de la Tienda. Busca mientras escribes, sin importar tildes ni mayúsculas, y también por iniciales («os» encuentra OBS Studio). Flechas para moverte, Intro para abrir, Esc para cerrar. Sin escribir, enseña tus apps fijadas y las últimas que abriste. Abajo: ajustes de SharkCustom, bloquear, suspender, reiniciar y apagar (estos dos piden un segundo clic). Las combinaciones (Win+E, Win+Shift+S…) siguen funcionando, y con un juego en pantalla completa la tecla Windows vuelve a ser la de siempre. Se puede desactivar en `[lanzador]`.

- **Barra «Ola»:** sale del borde de la pantalla con curvas hacia dentro. Lleva el botón de SharkCustom, tus apps fijadas con su icono y, tras una rayita, las apps abiertas que no tienes fijadas, con un indicador de las que están abiertas. Clic en una app: la abre, la trae al frente o la minimiza si ya está delante. Las apps de la Tienda (Configuración, Fotos…) también salen y se agrupan bien. Al minimizar, la ventana vuela hacia su icono en nuestra barra.
- **La ola sube:** cuando hay una ventana maximizada en ese monitor, la barra se estira a todo el borde, el pliegue se esconde y la hora pasa al pie de la barra. Al quitar la ventana, vuelve a su forma. La animación dura unos 0,2 s y no se usa en modo Ligero.
- **Un monitor, una barra:** SharkCustom mira dónde está cada monitor y se coloca solo. El principal lleva la barra visible; los demás, una barra oculta con una pestaña en el borde libre (pasa el ratón por la pestaña y aparece); las tabletas gráficas no llevan barra. Todo se puede cambiar por monitor en `config.toml`.
- **Pie de la barra** (monitor principal): altavoz (la rueda del ratón sobre él sube o baja el volumen; un clic abre el panel de audio), red (un clic abre el panel de red), botón «>» de la bandeja (abre un panel con los iconos de las apps en segundo plano; clic abre, clic derecho enseña su menú) y la hora apilada con el día y la fecha. Si la barra principal está oculta, se usa el pliegue de arriba a la derecha.
- **Pliegue** (solo sin barra visible en el monitor principal): bandeja, hora y fecha. Clic en un icono: abre la app; clic derecho: su menú. Solo se redibuja cuando algo cambia o una vez por minuto. Un clic en la hora enseña un momento la barra de Windows.
- **Panel de audio:** volumen con su barra y el botón de silenciar; debajo, la salida y el micrófono que usas ahora. Clic en uno despliega la lista (se mueve con la rueda si es larga) y al elegir otro pasa a ser el predeterminado de Windows. Clic derecho en un dispositivo lo oculta de la lista; «Mostrar ocultos» los enseña otra vez (se guardan en `audio_ocultos.txt`). Abajo, el botón para silenciar el micrófono. Se cierra con Esc o al hacer clic fuera.
- **Panel de red:** cómo estás conectada (cable o Wi-Fi) y si llega internet, la velocidad de bajada y subida en vivo (solo se mide con el panel abierto). La IP local no se enseña nunca (por los directos), pero «Copiar IP» la copia. Si el PC tiene Wi-Fi, lista de redes: las conocidas se conectan con un clic y las nuevas piden la contraseña en el mismo panel (las WPA3 nuevas abren el panel de Windows). Botones para los ajustes de red de Windows y para copiar la IP.
- **Isla** (arriba en el centro del monitor principal): en reposo enseña la canción que suena (portada, título y barritas) o la hora. Crece un par de segundos al cambiar de canción o de volumen. Con el ratón encima se estira hasta el panel de la hora y se recoge al apartarlo. Con una ventana maximizada se desliza a lo alto de la barra lateral y solo se abre con clic. Se esconde con juegos a pantalla completa. Se quita con `mostrar = false` en `[isla]`.
- **Panel de la hora:** clic en la hora de la barra. Reloj grande con la fecha y el tiempo que lleva encendido el PC; uso de CPU, GPU, RAM y temperatura de la GPU (NVIDIA); y la música que suena (Spotify, el navegador…) con su portada, progreso y botones de anterior, pausa y siguiente. Solo mide mientras está abierto.
- **Hora en 12 horas** por defecto (`reloj_12_horas` en `[apariencia]`; `false` para 24 horas).
- **Barra de Windows invisible:** en vez de esconderla, la vuelve transparente y deja pasar los clics, así no se asoma aunque Windows la saque al dejar el ratón abajo.
- **Barra de Windows oculta:** mientras SharkCustom está abierto. Al salir se restaura, y si SharkCustom se cierra de golpe, un pequeño vigilante la devuelve sola.
- **Modo juego** automático:
  - **Dormido:** con un juego a pantalla completa (exclusiva o ventana sin bordes), la barra de ese monitor desaparece y libera la memoria de la GPU.
  - **Ligero:** con OBS abierto, un juego abierto, una app pesada abierta o la GPU por encima del 70 % durante 10 segundos. Se ve como un punto ámbar en la barra principal.
  - Con OBS abierto, SharkCustom no sale en la captura de pantalla.
- **Menú** (clic derecho en el botón de arriba de la barra, o el engranaje del lanzador): recargar o editar la configuración, mostrar u ocultar la barra de Windows, iniciar con Windows, ver consumo, ver registro y salir.

## Probarlo

1. Entra en la pestaña **Actions** del repositorio, abre la última ejecución de «Compilar» y descarga **SharkCustom-Windows**.
2. Descomprime y ejecuta `SharkCustom.exe`. Si SmartScreen avisa: «Más información → Ejecutar de todas formas» (aún no tiene firma digital).
3. Para cerrarlo: clic en el botón de arriba de la barra → «Salir de SharkCustom».

**Ajustes:** en el menú del logo («Ajustes») o escribiendo «Ajustes» en el lanzador se abre una ventana con todas las opciones (general, apariencia, barra, monitores, bandeja e isla, modo juego). Cada cambio se guarda y se aplica al momento. En Apariencia se elige el icono del lanzador (cuadrícula, aleta con relieve, cristal, aleta en el agua o una imagen tuya).

La configuración y el registro están en `%APPDATA%\KyoSumiVT\SharkCustom\` (`config.toml` y `registro.log`).

### Qué conviene comprobar

- **Monitores:** el registro apunta al arrancar qué ha decidido para cada monitor (nombre, posición y modo). Si alguno no te cuadra, se cambia en `[monitores]` dentro de `config.toml`.
- **La ola:** maximiza una ventana en cada monitor y comprueba que la barra sube y baja bien.

- **Consumo:** menú → «Ver consumo» después de un rato, y el Administrador de tareas. Objetivo: menos de 60 MB de RAM y casi 0 % de CPU en reposo.
- **Modo juego:** abre una partida en ventana sin bordes y en pantalla completa; la barra debe desaparecer a los 2 segundos y volver 5 segundos después de salir. El registro apunta cada cambio de estado y el motivo.
- **OBS:** con OBS abierto, el punto de estado se vuelve ámbar y la barra no aparece en una captura de pantalla.

Si algo falla, el archivo `registro.log` es lo más útil para arreglarlo.

### Si algo se queda raro

Si la barra de Windows no vuelve o queda una franja vacía, ejecuta `SharkCustom.exe --restaurar` (o abre SharkCustom y ciérralo desde su menú). Como último recurso, reinicia el Explorador de Windows.

## Configuración

`config.toml` se crea solo la primera vez, con comentarios en cada opción: color de acento («fondo» lo saca de tu fondo de pantalla, o un #RRGGBB), tema (`oscuro`, `claro` o `windows`), opacidad, posición de la barra (`izquierda`, `derecha` o `abajo`), ocultar o no la barra de Windows, ajustes por monitor (`visible`, `oculta` o `sin_barra`), apps fijadas (vacío = las mismas que tengas fijadas en la barra de Windows), reserva de espacio y todos los ajustes del modo juego (esperas, lista de juegos, lista de «no es un juego», apps pesadas y umbral de GPU).

## Desarrollo

Requisitos: Rust estable con el toolchain MSVC.

```powershell
cargo run              # ejecutar en modo desarrollo
cargo test             # tests de la lógica (también corren en Linux)
cargo build --release  # ejecutable optimizado en target\release
```

Desde Linux se puede comprobar que compila para Windows con:

```sh
rustup target add x86_64-pc-windows-msvc
cargo clippy --target x86_64-pc-windows-msvc -- -D warnings
```

La propuesta de diseño completa está en [docs/PLAN.md](docs/PLAN.md).
