# Plan de SharkCustom

## Principios

- Que no se note que la capa existe: colores sobrios, nada de paletas de marca, oscuro por defecto y claro opcional.
- Consumo mínimo. Objetivos: 60 MB de RAM o menos en reposo, menos de 0,5 % de CPU de media, 0 % de GPU cuando nada cambia, y 30 MB o menos con el monitor dormido.
- Rust nativo, todo propio: Direct3D 11 + Direct2D + DirectComposition. Sin motores web.
- Nunca se inyecta código en otros procesos ni se lee su memoria (compatibilidad con antitrampas como Vanguard).

## Funciones aprobadas

Barra propia, lanzador (sustituye al menú Inicio con la tecla Windows), colores personalizables o sacados del fondo, modo juego, dashboard, cambio rápido de audio, widgets, centro de notificaciones y app de ajustes. Descartadas: panel de LoL y panel de botones de OBS. La mascota queda para el futuro.

## Diseño

- Barra principal flotante, vertical, a la izquierda, con lanzador y apps (sin reloj ni bandeja).
- Pliegue redondeado arriba a la derecha con bandeja, audio, hora, fecha y notificaciones.
- Por monitor: barra visible, oculta con pestaña en el borde o sin barra; a la izquierda o abajo. Por defecto: principal visible, secundarios ocultos con pestaña.

## Modo juego

| Estado | Qué hace | Cuándo |
|---|---|---|
| Normal | Todo activo | Sin juego ni OBS |
| Ligero | Sin animaciones, widgets congelados | OBS abierto, juego abierto, app pesada abierta o GPU > 70 % durante 10 s |
| Dormido (por monitor) | Nada visible ni dibujándose | Pantalla completa exclusiva o ventana sin bordes que cubre el monitor |
| En directo (se suma) | Notificaciones en silencio, fuera de la captura | OBS emitiendo o grabando |

Una ventana sin bordes cuenta como juego si cubre el monitor, no tiene bordes y su programa está en una carpeta de juegos (Steam, Riot, Epic, Xbox, GOG, EA, Ubisoft) o en la lista de juegos del usuario, y no está en la lista de «no es un juego». Una pantalla completa que no es juego (video) solo oculta la barra de ese monitor. Entrar: 2 s; salir: 5 s.

## Hitos

1. **Prototipo 0.1 (hecho):** barra flotante y pliegue en el monitor principal, detector del modo juego, configuración, registro, inicio con Windows. Medir el consumo real.
2. **0.2 (hecho):** diseño «Ola» (la barra sube a todo el borde con una ventana maximizada), colocación automática por monitor con ajustes por monitor, barras ocultas con pestaña, ocultar la barra de tareas de Windows con restauración automática. La bandeja del sistema propia pasa a 0.3; mientras, un clic en el pliegue enseña la de Windows.
3. **0.3 (hecho):** lanzador centrado con la tecla Windows, apps fijadas distintas en barra y lanzador.
4. **0.4 (en pruebas):** bandeja propia en el pliegue (ventana `Shell_TrayWnd` oculta que anota los iconos y lo reenvía todo a Explorer) y barra de Windows «fantasma» (transparente y sin clics). Pendiente: animación de minimizar, apps de la Tienda en la barra, colores desde el fondo, tema claro, iconos del sistema (volumen, red).
4. **0.4:** dashboard, cambio rápido de audio, estado «en directo» por WebSocket de OBS.
5. **0.5:** centro de notificaciones, widgets, app de ajustes, iconos propios.
