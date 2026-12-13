# SharkCustom

Capa de personalización ligera para Windows 11: una barra flotante propia, un pliegue con la hora y la fecha y un modo juego que la duerme cuando juegas o haces directo. Escrita en Rust, nativa, sin navegador embebido.

> **Estado:** prototipo 0.1. Convive con la barra de tareas de Windows (no la oculta todavía).

## Qué hace (prototipo 0.1)

- **Barra flotante** vertical a la izquierda (o abajo): botón de SharkCustom, tus apps fijadas con su icono y un indicador de las que están abiertas. Clic en una app: la abre, la trae al frente o la minimiza si ya está delante.
- **Pliegue** arriba a la derecha con la hora y la fecha. Solo se redibuja una vez por minuto.
- **Modo juego** automático:
  - **Dormido:** con un juego a pantalla completa (exclusiva o ventana sin bordes) en el monitor principal, la barra y el pliegue desaparecen y liberan la memoria de la GPU.
  - **Ligero:** con OBS abierto, un juego abierto, una app pesada abierta o la GPU por encima del 70 % durante 10 segundos. Se ve como un punto ámbar al final de la barra.
  - Con OBS abierto, SharkCustom no sale en la captura de pantalla.
- **Reserva de espacio:** las ventanas maximizadas no se meten debajo de la barra ni del pliegue.
- **Menú** (clic en el botón de arriba de la barra): recargar o editar la configuración, iniciar con Windows, ver consumo, ver registro y salir.

## Probarlo

1. Entra en la pestaña **Actions** del repositorio, abre la última ejecución de «Compilar» y descarga **SharkCustom-Windows**.
2. Descomprime y ejecuta `SharkCustom.exe`. Si SmartScreen avisa: «Más información → Ejecutar de todas formas» (aún no tiene firma digital).
3. Para cerrarlo: clic en el botón de arriba de la barra → «Salir de SharkCustom».

La configuración y el registro están en `%APPDATA%\KyoSumiVT\SharkCustom\` (`config.toml` y `registro.log`).

### Qué conviene comprobar

- **Consumo:** menú → «Ver consumo» después de un rato, y el Administrador de tareas. Objetivo: menos de 60 MB de RAM y casi 0 % de CPU en reposo.
- **Modo juego:** abre una partida en ventana sin bordes y en pantalla completa; la barra debe desaparecer a los 2 segundos y volver 5 segundos después de salir. El registro apunta cada cambio de estado y el motivo.
- **OBS:** con OBS abierto, el punto de estado se vuelve ámbar y la barra no aparece en una captura de pantalla.

Si algo falla, el archivo `registro.log` es lo más útil para arreglarlo.

### Si algo se queda raro

Si SharkCustom se cierra de golpe y queda una franja vacía a la izquierda o arriba, ábrelo y ciérralo desde su menú, o reinicia el Explorador de Windows.

## Configuración

`config.toml` se crea solo la primera vez, con comentarios en cada opción: color de acento, opacidad, posición de la barra (`izquierda` o `abajo`), apps fijadas (vacío = las mismas que tengas fijadas en la barra de Windows), reserva de espacio y todos los ajustes del modo juego (esperas, lista de juegos, lista de «no es un juego», apps pesadas y umbral de GPU).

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
