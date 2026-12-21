# Resultados de Roxi 0.1.0

Todas las cifras de este documento son mediciones reales realizadas en el
entorno de desarrollo. No se usaron valores estimados ni se validó nada que no
aparezca aquí.

## Entorno

| Elemento | Valor |
| --- | --- |
| Sistema | Debian 13 (trixie) |
| Arquitectura | `aarch64` |
| Página del kernel | 4096 bytes |
| Rust / Cargo | 1.100.1 (`stable-aarch64-unknown-linux-gnu`) |
| Python del script de medición | 3.13.5 |
| `hyperfine` | No disponible |
| `/usr/bin/time` | No disponible |
| Alternativas usadas | `perf_counter_ns`, `forkpty`/PTY, `/proc/<pid>/status`, `/proc/<pid>/stat`, `ps`, `script` |

## Validación ejecutada

| Comando | Resultado |
| --- | --- |
| `cargo fmt --check` | Correcto |
| `cargo clippy --all-targets -- -D warnings` | Correcto |
| `cargo test` (workspace) | **170 tests superados, 0 fallidos** (128 Roxi + 42 rterm) |
| `cargo build --release` | Correcto |
| `cargo bench --bench fuzzy` | Correcto |
| `python3 benchmarks/measure.py` | Correcto |

Desglose de `cargo test`:

- 100 tests unitarios de librería (`src/`), incluidos 5 tests aleatorizados
  deterministas de búsqueda: ruta ASCII rápida vs general, consistencia con
  una referencia de subsecuencia, queries ASCII sobre candidatos Unicode,
  queries ASCII largas, Unicode/case-folding, índices de resaltado, orden
  estable de `SearchEngine` y reutilización sin estado obsoleto.
- 12 tests de integración de la TUI real en PTY para `dmenu` (`tests/dmenu.rs`).
- 3 tests de integración para `run` (`tests/run.rs`).
- 3 tests de integración para `drun` (`tests/drun.rs`).
- 2 tests de integración para `/themes` y persistencia (`tests/themes.rs`).
- 4 tests de integración para ratón y hover (`tests/mouse.rs`).
- 4 tests de integración para el lanzamiento de escritorio (`tests/desktop.rs`).
- `rterm` (crate del host terminal): 30 tests unitarios + 2 de CLI + 10 de render = 42 tests.
- 0 tests de documentación.

Los tests de integración usan un arnés propio con `forkpty(3)` y `execve(2)`
sin crates externos. Verifican, entre otros: separación `stdin`/`stdout`/
`/dev/tty`, filtrado y edición UTF-8, navegación, desambiguación de `Escape`,
restauración de pantalla y termios, `SIGINT`/`SIGTERM`/`SIGHUP`/`SIGWINCH`,
redimensionado, precedencia XDG, `Terminal=true` con emulador falso, PATH con
precedencia, argumentos con comillas sin expansión de shell, `exec` real de
programas interactivos, selección por clic, rueda, persistencia de temas y
lanzamiento de la ventana de escritorio con `foot` falso.

## Tamaño del binario release

| Medida | Valor |
| --- | --- |
| `target/release/roxi` | **508 712 bytes = 496,8 KiB** |

El perfil release es el solicitado (`opt-level = 3`, `lto = true`,
`codegen-units = 1`, `strip = true`, `panic = "unwind"`). `.cargo/config.toml`
reduce la alineación de segmentos a 4 KiB solo en `aarch64-unknown-linux-gnu`,
lo que elimina ~47 KiB de relleno del enlazador. El binario resultante se
ejecutó y pasó toda la suite en este kernel Debian de páginas de 4 KiB.

## Arranque

Medido con `perf_counter_ns` en caliente.

| Escenario | Runs | Mediana | p95 | Mínimo | Máximo |
| --- | ---: | ---: | ---: | ---: | ---: |
| `roxi --version` (spawn a salida) | 100 | **0,660 ms** | 0,750 ms | 0,617 ms | 2,104 ms |
| TUI `-dmenu` con 100 elementos, primer byte | 21 | **1,721 ms** | — | — | — |
| TUI `-dmenu` con 100 elementos, primer frame completo | 21 | **1,817 ms** (p95 2,221 ms) | 2,221 ms | — | — |
| TUI `-dmenu` con 10 000 elementos, primer byte | 21 | **2,822 ms** | — | — | — |
| TUI `-dmenu` con 10 000 elementos, primer frame completo | 21 | **2,976 ms** (p95 3,589 ms) | 3,589 ms | — | — |

El tiempo de TUI incluye `forkpty`/`exec`, apertura de `/dev/tty`, lectura
completa de `stdin`, indexado inicial, búsqueda sobre la lista y escritura del
primer frame por el PTY.

## Memoria y CPU en reposo

`roxi -dmenu` en un PTY de 80×24, con lista de 10 000 elementos y esperando en
`poll(2)` sin entrada:

| Medida | Valor |
| --- | --- |
| VmRSS tras el primer frame, 100 elementos | **0,86 MiB** |
| VmRSS tras el primer frame, 10 000 elementos | **1,92 MiB** |
| VmHWM (RSS pico), 10 000 elementos | **1,92 MiB** |
| CPU ociosa durante 1 s (3 ejecuciones) | **0,00 %** (0 ticks de CPU; resolución de `CLK_TCK`) |

## Búsqueda difusa sobre 10 000 elementos

`cargo bench --bench fuzzy` genera 10 000 nombres sintéticos de aplicación y
mide la pasada completa (puntuar todos los candidatos, filtrar y ordenar) con
300 iteraciones por consulta. La media incluye el ordenamiento de los
resultados.

| Consulta | Media | Coincidencias |
| --- | ---: | ---: |
| `app1234` | **407,2 µs** | 1 |
| `tool` | **420,9 µs** | 2 000 |
| `devcon` | **441,7 µs** | 2 000 |
| `launcher 099` | **620,7 µs** | 299 |
| `zzzz` | **283,0 µs** | 0 |

Todas las consultas quedan por debajo de 1 ms. El matcher reutiliza su estado
y no asigna memoria por candidato; el camino ASCII usa máscaras de bits por
consulta y un test comparativo comprueba que produce exactamente la misma
puntuación que el camino general Unicode.

## Comparativa con dmenu y Rofi

`benchmarks/compare.py` mide el modo selector común (`-dmenu`) de Roxi, dmenu
y Rofi con 10 000 líneas de entrada. Medición real en Linux Mint 22.3
`x86_64` (Python 3.12.3) con `dmenu 5.2` y `Rofi 1.7.5`.

### Tamaño y arranque CLI

| Herramienta | Binario | Arranque CLI (mediana, 100 runs) | p95 |
| --- | ---: | ---: | ---: |
| Roxi (`roxi --version`) | **553,2 KiB** | **1,265 ms** | 1,526 ms |
| dmenu (`dmenu -v`) | 34,4 KiB | 2,865 ms | 4,160 ms |
| Rofi (`rofi -v`) | 507,6 KiB | 8,544 ms | 9,979 ms |

`rofi -v` carga su stack GTK/GIO, así que esa fila no es comparable con un
chequeo de versión puro; la comparativa de UI interactiva es la de abajo.

### TUI/X11 interactiva (`-dmenu`, 10 000 líneas)

| Herramienta | Runs | Primer frame/ventana (mediana) | p95 | RSS | PSS | Hilos | CPU ociosa |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Roxi (`roxi -dmenu`, PTY 80×24) | 15 | **5,68 ms** | 8,60 ms | **3,15 MiB** | **1,66 MiB** | 1 | **0,00 %** |
| dmenu (X11) | 15 | 49,83 ms | 64,82 ms | 9,61 MiB | 5,28 MiB | 1 | 0,00 % |
| Rofi (`rofi -dmenu`, X11) | 15 | 73,15 ms | 121,82 ms | 17,80 MiB | 9,66 MiB | 4 | 0,00 % |

El harness verifica que el primer frame de Roxi muestre los 10 000 resultados
completos: pasó en 15/15 ejecuciones (`Roxi reports 10,000 results`).

### Modo lanzador de escritorio (X11)

| Herramienta | Runs | Primera ventana | p95 | RSS | PSS | Hilos | CPU ociosa |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Roxi (`rterm` + `roxi -show drun`) | 15 | **8,29 ms** | 17,61 ms | **7,00 MiB** | **2,90 MiB** | 2 | **0,00 %** |
| dmenu (`dmenu_path \| dmenu`) | 15 | 56,20 ms | 77,50 ms | 10,50 MiB | 4,42 MiB | 2 | 0,00 % |
| Rofi (`rofi -show drun`) | 15 | 74,94 ms | 148,19 ms | 18,32 MiB | 9,68 MiB | 4 | 0,00 % |

### Búsqueda: escribir `09999` (5 teclas) + Enter sobre 10 000 líneas

Mismo query de 5 teclas para los tres, con el menú ya abierto; 7 corridas por
herramienta. El tiempo corre desde la primera tecla hasta que la línea
seleccionada se escribe en stdout e incluye búsqueda y redibujado por tecla.
Todos seleccionaron `Item 09999 — Aplicación de prueba` en 7/7.

| Herramienta | Mediana | p95 |
| --- | ---: | ---: |
| Roxi (`roxi -dmenu`, PTY) | **11,73 ms** | 14,05 ms |
| dmenu (X11) | 22,53 ms | 30,38 ms |
| Rofi (`rofi -dmenu`, X11) | 32,44 ms | 65,92 ms |

La lista de este benchmark contiene `—` y `ó` en todos los ítems. La ruta
rápida de Roxi ahora procesa una query ASCII sobre candidatos UTF-8 sin caer
al DP Unicode general, salvo caracteres especiales cuyo lowercase es ASCII
(por ejemplo `K` → `k`), y un test aleatorizado verifica que los scores
coinciden exactamente con la ruta general.

- Roxi escribe el primer frame completo en un PTY; dmenu y Rofi esperan a que
  `xwininfo -root -tree` vea su ventana X11 mapeada. Son servidores de display
  distintos, por lo que la latencia sirve como comparación de orden de
  magnitud. En búsqueda Roxi recibe la secuencia completa de 6 bytes por PTY
  y dmenu/Rofi reciben 6 eventos XTest por X11 (5 teclas + Return).
- RSS/PSS/pico e hilos se leen de `/proc/<pid>` con la lista ya visible;
  memoria y CPU ociosa son medianas de 3 ejecuciones con ventana de 1 s. En
  modo escritorio se suma el árbol de procesos completo (`rterm` + `roxi`).
- En modo escritorio `dmenu_run` lee `$PATH` y Rofi/Roxi leen aplicaciones
  `.desktop` instaladas, así que el tamaño de la lista depende de la máquina.
- Reproducir: `cargo build --release && python3 benchmarks/compare.py`.
  Se pueden fijar binarios con `ROXI_BIN`, `DMENU_BIN`, `ROFI_BIN` y
  `RTERM_BIN`.

## Host terminal `rterm`: comparativa R3 vs R4

Mediciones reales realizadas en la misma máquina (`aarch64`, Debian 13,
GNOME/mutter Wayland, escala 2×, ventana 88×22, binarios `release`):

- **R3:** `/tmp/opencode/rterm-r3` (binario release preservado antes de R4).
- **R4:** `target/release/rterm` con `--format=auto` (RGB565 en mutter),
  `--format=rgb565` y `--format=argb8888`.
- Hijo: `/usr/local/bin/roxi -show drun`; fuente DejaVuSansMono 16 px lógico
  (célula 20×38 px físicos); frame de 1760×836 px.
- Memoria: 2,5 s de calentamiento y muestra de 2 s; RSS de
  `/proc/<pid>/status`, PSS/USS de `/proc/<pid>/smaps_rollup` (USS =
  Private_Clean + Private_Dirty); CPU de los ticks de `/proc/<pid>/stat`.
- Arranque: 25 ejecuciones por configuración, tiempo desde `spawn` hasta la
  aparición del mapeo `memfd:rterm-shm` (primer frame listo para presentar).
- Render: harness Rust con un grid representativo de 88×22 y caché caliente;
  mediana de 7 muestras × 1000 frames completos o × 2000 filas. Los bytes
  indicados son las escrituras de framebuffer de las pasadas de fondo/celdas
  (el blending de glifos añade una fracción pequeña).

### Memoria y CPU ociosa

| Configuración | `rterm` RSS/PSS/USS (MiB) | `roxi` RSS/PSS/USS (MiB) | Total RSS/PSS/USS (MiB) | Buffer `wl_shm` | CPU ociosa |
| --- | ---: | ---: | ---: | ---: | ---: |
| R3 (ARGB8888) | 7,95 / 4,39 / 1,55 | 1,06 / 0,52 / 0,52 | **9,01 / 4,92 / 2,070** | 5,61 MiB | 0,00 % |
| R4 `auto` (= RGB565) | 4,90 / 2,71 / 1,27 | 1,06 / 0,52 / 0,52 | **5,96 / 3,23 / 1,785** | **2,81 MiB** | 0,00 % |
| R4 `--format=rgb565` | 4,90 / 2,71 / 1,27 | 1,06 / 0,52 / 0,52 | **5,96 / 3,23 / 1,781** | 2,81 MiB | 0,00 % |
| R4 `--format=argb8888` | 7,71 / 4,11 / 1,27 | 1,07 / 0,53 / 0,52 | **8,77 / 4,64 / 1,789** | 5,61 MiB | 0,00 % |

El objetivo de ~3,5 MiB PSS totales se cumple con **3,23 MiB PSS** en R4
auto/RGB565, manteniendo **0,00 %** de CPU ociosa. USS total baja de 2,070 a
1,785 MiB (fuente mapeada, grid compacto y heap menor).

### Latencia de arranque (mediana de 25 ejecuciones)

| Configuración | Mediana | Mínimo | p95 | Máximo |
| --- | ---: | ---: | ---: | ---: |
| R3 | 9,16 ms | 6,19 ms | 10,52 ms | 13,97 ms |
| R4 `auto` | 9,32 ms | 6,00 ms | 11,83 ms | 12,87 ms |
| R4 `--format=rgb565` | 9,21 ms | 5,88 ms | 10,92 ms | 13,04 ms |
| R4 `--format=argb8888` | 9,10 ms | 5,98 ms | 10,45 ms | 12,33 ms |

Las diferencias están dentro del ruido de arranque de `roxi` + compositor
(~9 ms); R4 no introduce regresión de arranque.

### Latencia de render y memoria escrita por frame

| Render | Latencia por frame | Bytes de fondo/celdas escritos | vs R3 |
| --- | ---: | ---: | ---: |
| R3 frame completo ARGB8888 | 560,1 µs | 11 770 880 B (2 pasadas) | — |
| R4 frame completo ARGB8888 | 452,5 µs | 5 885 440 B (1 pasada) | −19,2 % tiempo / −50,0 % bytes |
| R4 frame completo RGB565 | 408,1 µs | 2 942 720 B (1 pasada) | −27,1 % tiempo / −75,0 % bytes |
| R4 una fila sucia ARGB8888 | 17,8 µs | 267 520 B (1/22 de pantalla) | −96,8 % tiempo / −97,7 % bytes |
| R4 una fila sucia RGB565 | 16,0 µs | 133 760 B (1/22 de pantalla) | −97,1 % tiempo / −98,9 % bytes |

`--format=auto` eligió RGB565 en este compositor (`wl_shm.format` anuncia
`RG16`), con fallback automático a ARGB8888 si no se anuncia. RGB565 reduce la
precisión de color a 16 bits; ARGB8888 queda disponible con
`--format=argb8888` para comparación visual o máxima fidelidad de color. La
geometría, antialias, atributos, Unicode y temas se conservan en ambos.

## Validación cruzada x86_64 e i686 (QEMU user-mode)

Se instalaron los targets de Rust `x86_64-unknown-linux-gnu` e
`i686-unknown-linux-gnu`, los compiladores cruzados de Debian
(`x86_64-linux-gnu-gcc` / `i686-linux-gnu-gcc`), `qemu-user` y los registros
`binfmt_misc` para ejecutar binarios x86_64/i686 sobre el host `aarch64`
(con `QEMU_LD_PREFIX=/usr/x86_64-linux-gnu` o `/usr/i686-linux-gnu`).

Resultados reales:

| Validación | `x86_64-unknown-linux-gnu` | `i686-unknown-linux-gnu` |
| --- | ---: | ---: |
| `cargo test -p roxi` completo (unit + integración) | **123 passed, 0 failed** | **123 passed, 0 failed** |
| `cargo build --release -p roxi` | PASS | PASS |
| Tamaño `target/<target>/release/roxi` | 574 456 bytes | 572 472 bytes |
| `roxi --version` ejecutado bajo QEMU | `roxi 0.1.0` | `roxi 0.1.0` |
| `cargo check -p rterm --target <target>` | PASS | PASS |
| Enlazar/ejecutar `rterm` para `<target>` | No validado: falta `libxkbcommon` para la arquitectura objetivo en el sysroot cruzado (`cannot find -lxkbcommon`) | Igual que x86_64 |

Notas honestas:

- La ejecución fue con **emulación QEMU user-mode** sobre `aarch64`, no en
  hardware x86_64/i686 nativo; sirve para validar compilación, FFI, PTY/TUI y
  lógica, no para comparar rendimiento.
- El paquete `roxi` tiene cero dependencias Cargo; el workspace incluye `rterm`,
  cuyas 8 dependencias directas (`ab_glyph`, `libc`, `unicode-width`, `vte`,
  `wayland-client`, `wayland-protocols`, `xkbcommon`, `x11rb`) sí aparecen en
  `Cargo.lock` con sus transitivas.
- `rterm` solo se comprobó con `cargo check` en ambas arquitecturas; su
  backend Wayland/X11 no se ejecutó en x86_64/i686 en este entorno.

## Objetivos frente a lo medido

| Objetivo | Resultado | Estado |
| --- | --- | --- |
| RSS 1–3 MiB | 1,92 MiB con 10 000 elementos; 0,86 MiB con 100 | Cumple (por debajo del rango con listas pequeñas) |
| Arranque en caliente < 5 ms | 1,817 ms con 100 elementos; 2,976 ms con 10 000 | Cumple |
| Búsqueda sobre 10 000 elementos < 1 ms | 283–621 µs según consulta | Cumple |
| CPU en reposo ~0 % | 0,00 % medido en 1 s | Cumple |
| Binario release < 500 KiB | 496,8 KiB con `max-page-size=4096` | Cumple con el ajuste de enlazador documentado |
| Núcleo `roxi` sin dependencias Cargo | `[dependencies]` vacío en el paquete `roxi` | Cumple |
| Sin shell intermedio | `Command`/`exec` directo en `run` y `drun`; tests con `$HOME`, `$(id)` y `*.rs` literales | Cumple |
| Restauración RAII del terminal | `Drop` en `RawMode`, `SignalFd` y `Renderer`; verificado en salida normal, cancelación y señales | Cumple |

## No validado en este entorno

- Lanzamiento de aplicaciones gráficas reales bajo Wayland/X11: los tests de
  `drun` usan un script receptor falso y un emulador de terminal falso.
- Posición visual exacta de la ventana `--desktop` en una captura de pantalla:
  se verificó la invocación real de `foot` con `--app-id=roxi`, CSD desactivada
  y tamaño fijo, con `center-new-windows=true` y la regla `float` de Forge; no
  se capturó la pantalla para medir píxeles. Para `rterm` se verificó la
  ventana Wayland real y la ventana X11 bajo Xvfb (tamaño/posición/override-
  redirect), sin captura de píxeles.
- Benchmarks equivalentes contra Rofi, Dmenu y Fuzzel: pendientes (se dejan
  para una entrega posterior).
- Corpus real de `.desktop` de un escritorio completo y rendimiento de
  descubrimiento sobre él.
- Ejecución de `rterm` enlazado/ejecutado en `x86_64`/`i686` (solo `cargo
  check`; falta `libxkbcommon` objetivo) y ejecución en hardware x86 nativo
  (la validación x86_64/i686 fue con QEMU user-mode).
- Kernel `arm64` con páginas de 64 KiB (el ajuste `max-page-size=4096` está
  pensado para el kernel Debian de 4 KiB usado en las pruebas).
- `hyperfine` y `/usr/bin/time`, ausentes en la máquina; las métricas se
  obtuvieron con el script reproducible `benchmarks/measure.py`.
