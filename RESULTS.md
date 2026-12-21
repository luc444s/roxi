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
| `cargo test` (Roxi) | **128 tests superados, 0 fallidos** (42 adicionales en el proyecto independiente `rterm`) |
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

## Host terminal `rterm`

`rterm` se separó como proyecto independiente con su propio repositorio,
`Cargo.lock` y `RESULTS.md` (comparativa R3 vs R4, RSS/PSS/USS, render y
memoria por frame). Consultar el repositorio `rterm` para esas mediciones.

## Validación cruzada x86_64 e i686 (QEMU user-mode)

Se instalaron los targets de Rust `x86_64-unknown-linux-gnu` e
`i686-unknown-linux-gnu`, los compiladores cruzados de Debian
(`x86_64-linux-gnu-gcc` / `i686-linux-gnu-gcc`), `qemu-user` y los registros
`binfmt_misc` para ejecutar binarios x86_64/i686 sobre el host `aarch64`
(con `QEMU_LD_PREFIX=/usr/x86_64-linux-gnu` o `/usr/i686-linux-gnu`).

Resultados reales:

| Validación | `x86_64-unknown-linux-gnu` | `i686-unknown-linux-gnu` |
| --- | ---: | ---: |
| `cargo test -p roxi` completo (unit + integración) | **128 passed, 0 failed** | **128 passed, 0 failed** |
| `cargo build --release -p roxi` | PASS | PASS |
| Tamaño `target/<target>/release/roxi` | 574 456 bytes | 576 568 bytes |
| `roxi --version` ejecutado bajo QEMU | `roxi 0.1.0` | `roxi 0.1.0` |

Notas honestas:

- La ejecución fue con **emulación QEMU user-mode** sobre `aarch64`, no en
  hardware x86_64/i686 nativo; sirve para validar compilación, FFI, PTY/TUI y
  lógica, no para comparar rendimiento.
- El paquete `roxi` tiene cero dependencias Cargo y su `Cargo.lock` solo
  contiene `roxi`; `rterm` mantiene su propio proyecto y `Cargo.lock`.
- `rterm` no se enlazó/ejecutó en x86_64/i686 en este entorno; su validación
  cruzada (`cargo check`) y sus mediciones viven en el repositorio `rterm`.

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
  se capturó la pantalla para medir píxeles.
- Benchmarks equivalentes contra Rofi, Dmenu y Fuzzel: pendientes (se dejan
  para una entrega posterior).
- Corpus real de `.desktop` de un escritorio completo y rendimiento de
  descubrimiento sobre él.
- Ejecución en hardware x86 nativo (la validación x86_64/i686 de Roxi fue con
  QEMU user-mode).
- Kernel `arm64` con páginas de 64 KiB (el ajuste `max-page-size=4096` está
  pensado para el kernel Debian de 4 KiB usado en las pruebas).
- `hyperfine` y `/usr/bin/time`, ausentes en la máquina; las métricas se
  obtuvieron con el script reproducible `benchmarks/measure.py`.
