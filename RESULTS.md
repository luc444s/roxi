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
| `cargo test` | **123 tests superados, 0 fallidos** |
| `cargo build --release` | Correcto |
| `cargo bench --bench fuzzy` | Correcto |
| `python3 benchmarks/measure.py` | Correcto |

Desglose de `cargo test`:

- 95 tests unitarios de librería (`src/`).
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

## Objetivos frente a lo medido

| Objetivo | Resultado | Estado |
| --- | --- | --- |
| RSS 1–3 MiB | 1,92 MiB con 10 000 elementos; 0,86 MiB con 100 | Cumple (por debajo del rango con listas pequeñas) |
| Arranque en caliente < 5 ms | 1,817 ms con 100 elementos; 2,976 ms con 10 000 | Cumple |
| Búsqueda sobre 10 000 elementos < 1 ms | 283–621 µs según consulta | Cumple |
| CPU en reposo ~0 % | 0,00 % medido en 1 s | Cumple |
| Binario release < 500 KiB | 496,8 KiB con `max-page-size=4096` | Cumple con el ajuste de enlazador documentado |
| Cero dependencias Cargo | `[dependencies]` vacío; `Cargo.lock` sin paquetes externos | Cumple |
| Sin shell intermedio | `Command`/`exec` directo en `run` y `drun`; tests con `$HOME`, `$(id)` y `*.rs` literales | Cumple |
| Restauración RAII del terminal | `Drop` en `RawMode`, `SignalFd` y `Renderer`; verificado en salida normal, cancelación y señales | Cumple |

## No validado en este entorno

- Lanzamiento de aplicaciones gráficas reales bajo Wayland/X11: los tests de
  `drun` usan un script receptor falso y un emulador de terminal falso.
- Posición visual exacta de la ventana `--desktop` en una captura de pantalla:
  se verificó la invocación real de `foot` con `--app-id=roxi`, CSD desactivada
  y tamaño fijo, con `center-new-windows=true` y la regla `float` de Forge; no
  se capturó la pantalla para medir píxeles.
- Corpus real de `.desktop` de un escritorio completo y rendimiento de
  descubrimiento sobre él.
- Compilación y ejecución en `x86_64` (el código es portable en lo relativo a
  FFI de Linux 64 bits, pero no se compiló aquí).
- Kernel `arm64` con páginas de 64 KiB (el ajuste `max-page-size=4096` está
  pensado para el kernel Debian de 4 KiB usado en las pruebas).
- `hyperfine` y `/usr/bin/time`, ausentes en la máquina; las métricas se
  obtuvieron con el script reproducible `benchmarks/measure.py`.
