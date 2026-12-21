# rterm

`rterm` es el núcleo mínimo de terminal propio de Roxi. Incluye una librería
Rust (edición 2024) y un binario de desarrollo `rterm` que lanza un programa en
un PTY, interpreta su salida ANSI/VT y la pinta en una ventana Wayland por CPU
(`wl_shm`), sin `foot`, sin X11 y sin GPU.

## Alcance actual

- `grid`: pantalla de celdas con estilos (`Color::{Default, Indexed, Rgb}` y
  `Attrs`), cursor, caracteres anchos con celda de continuación, wrapping
  diferido, borrado, inserción/borrado de caracteres y líneas, scroll y
  `resize` preservando la región superior izquierda.
- `vt`: `Terminal` incremental sobre `vte::Parser` con `print`, controles C0,
  CSI de movimiento/edición/SGR, pantalla alternativa `?1049h/l`, visibilidad
  de cursor `?25h/l`, cursor keys `?1h/l`, modos de ratón
  `?1000/1002/1003/1006`, autowrap `?7h/l` y OSC ignorado.
- `pty`: `Pty` Linux basado en `posix_openpt`/`grantpt`/`unlockpt` y
  `fork`/`execvp`, sin shell intermedio, con tamaño inicial, `resize`,
  `write_all`, lectura del master, `try_wait`/`wait` y `kill`.
- `input`: codificación de teclas a secuencias VT (cursor normal/aplicación,
  edición, funciones, Ctrl/Alt y UTF-8).
- `mouse`: codificación de eventos a informes SGR `1006` (`ESC[<b;x;yM/m`).
- `render`: rasterizador software CPU con `ab_glyph` lazy (sin
  EGL/GL/Vulkan), render directo sobre el mmap del buffer Wayland sin `Canvas`
  intermedio ni copia, una sola pasada de fondo (sin doble fill), damage por
  filas, formatos `Argb8888` y `Rgb565`, caché de glifos por carácter y escala,
  colores `Default`/`Indexed` 0–255/`Rgb`, bold/dim aproximados, underline,
  reverse, celdas de continuación de anchos y cursor de bloque.
- `grid`: `Attrs` compacto (8 bytes) y `Cell` compacto (12 bytes) con flags y
  colores empaquetados; misma semántica ANSI/Unicode/wide/continuation.
- `font`: búsqueda de fuente monoespaciada en `--font`, `RTERM_FONT`, rutas
  comunes y fallback recursivo en `/usr/share/fonts`; la fuente se mapea con
  `mmap(PROT_READ, MAP_PRIVATE)` y `ab_glyph::FontRef` (sin copiarla al heap).
- `wayland`: backend mínimo con `wayland-client` + `wayland-protocols`
  (`xdg-shell`, `wl_shm`, `wl_seat`, `wl_output`, `wl_pointer`, `wl_keyboard`),
  un único buffer `wl_shm` por `memfd` reutilizado entre frames (se recrea al
  cambiar tamaño/escala solo cuando ya no está `busy`), render directo al mmap,
  `surface.damage()` solo por filas sucias, título `Roxi`, app_id `roxi`,
  `--format=auto|rgb565|argb8888` (auto usa RGB565 si el compositor lo anuncia;
  fallback automático a ARGB8888), sin frame callbacks en reposo y escala
  HiDPI entera por `--scale` o `wl_output`.
- `host`: reutiliza los buffers de eventos de entrada y la copia previa del
  grid entre frames sin allocaciones por frame.
- `wayland_input`: teclado con `xkbcommon` (keymap del compositor,
  modificadores, cursor/edición/función, UTF-8, Ctrl/Alt) y ratón mapeado a
  celdas.
- `host`/`cli`: parseo de argumentos, entorno del hijo (`TERM`, `COLORTERM`,
  `COLUMNS`, `LINES`), bucle `poll(2)` multiplexando PTY, Wayland y
  `signalfd` (SIGINT/SIGTERM), y limpieza del hijo al salir.

## Uso

```sh
cargo build -p rterm
target/debug/rterm --backend=wayland -e roxi -show drun
```

Opciones: `--backend=wayland` (o `--backend wayland`),
`--format=auto|rgb565|argb8888`, `-e CMD [ARGS...]`, `--cols N`, `--rows N`,
`--font PATH`, `--scale N`, `--help`, `--version`. Por defecto usa 88×22
celdas y `--format=auto` (RGB565 si el compositor lo anuncia, si no ARGB8888).
`--format=rgb565` y `--format=argb8888` fuerzan cada formato para benchmarks o
comparaciones visuales; forzar RGB565 sin soporte del compositor es error.
Backends no soportados (`x11`, `tty`, `fbdev`) y la falta de `-e` devuelven
error con código distinto de cero.

## Dependencias

Las dependencias directas son exactamente `libc`, `unicode-width`, `vte`,
`ab_glyph`, `wayland-client`, `wayland-protocols` y `xkbcommon`.

En tiempo de ejecución el binario Wayland necesita un compositor Wayland
accesible (o `$XDG_RUNTIME_DIR/wayland-0`), `libxkbcommon` y una fuente
monoespaciada (por defecto se busca una `.ttf` del sistema). Todo el render es
CPU-only sobre un único buffer `wl_shm` (sin copia intermedia); no se usan
`winit`, `wgpu`, `tokio`, `softbuffer`, EGL, Vulkan, OpenGL ni dmabuf.

## Tests

```sh
cargo test -p rterm
cargo clippy -p rterm --all-targets -- -D warnings
```

Cubren el núcleo de R1 (grid, vt, pty, input, mouse), render (colores,
relleno, atributos, caché de glifos, ARGB8888/RGB565, render por filas),
damage tracking por filas, layout compacto, CLI y los atajos de
ayuda/versión/error del binario.

## Estado y fases siguientes

Estado: binario `rterm` Wayland CPU-only optimizado (R4) para desarrollar y
probar la TUI de Roxi. No está integrado todavía en `roxi --desktop` ni
sustituye a `foot`. Resultados reales R3 vs R4 (RSS/PSS/USS, CPU, arranque,
render y bytes por frame) en [`../RESULTS.md`](../RESULTS.md).

Fuera de esta capa: backend X11/fbdev/TTY y selección automática de backend,
IME (`text-input-v3`), portapapeles, selección, scrollback persistente,
reflow, ligaduras, sixel, OSC 8, key-repeat, cursor parpadeante y configuración
de temas.
