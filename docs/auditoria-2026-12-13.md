# Auditoría de Muster — 13 de diciembre de 2026

## E-2 — Shutdown paths checked at `ad7aa10`

The original E-2 finding below conflates two saves. On a normal window close, `TerminalWindow::finish_window_close` runs `SessionOwner::stop` on the background executor. `StateWriter::drop` joins the workspace writer there. Window removal waits for it, but the UI thread does not perform that join. Application quit (`install_quit_path`) and the fallback in `TerminalWindow::drop` can still wait synchronously for shutdown.

A separate synchronous write remains: `request_close` calls `WindowFrame::save_window_geometry` before the busy-terminal confirmation. `core/src/window.rs::save` syncs both file and directory, so even a cancelled close can incur disk latency. Keep the final workspace flush guaranteed. If slow storage is a problem, measure the geometry write separately from shutdown before changing either path.

All 22 focused writer, close and quit tests passed. They cover final snapshots and cancellation, not slow-disk UI latency.

## R-4 — Native performance baseline

`bash scripts/perf-native.sh --debug` on Apple M1 Pro, 32 GiB, Darwin 27.2.0 arm64, Rust 1.100.1 (optimized test profile with debug info). Mean time for diff preparation and headless rendering over 2,000 iterations per fixture, excluding fixture construction:

| Files | Diff data rows (removals + additions) | Mean per iteration |
| ---: | ---: | ---: |
| 1 | 100 | 1.848 ms |
| 1 | 1,000 | 2.129 ms |
| 1 | 5,000 | 2.928 ms |
| 48 | 3,840 | 2.897 ms |

The single-file series varies only the row count. The last row preserves the original multi-file case. CI records measurements on pushes to `main` without timing thresholds. These figures do not measure interactive frame latency or idle CPU and disk usage (R-1/R-2).

## Follow-up at `061fe62`

The original report below is unchanged. Its 39 finding IDs are tracked here against 37 commits since `40ffe7a`. At `061fe62`, 950 Rust tests passed, none failed and 5 were ignored. Formatting and Clippy passed. Interactive behavior and performance were not measured.

### Remaining work

- **A-1 — Partial.** Direct fields on `TerminalWindow` fell from 97 to 13 across eight state extractions (`4e5736f`, `44b59f6`, `ab9ebe5`, `70a8a8a`, `9d04f68`, `4f3b30a`, `833283f`, `0621c57`). Frame, terminal and Git cache logic followed (`50912a6`, `4956e46`, `344bb87`). Review which remaining methods need the window.
- **A-2 / M-4 — Partial.** Five UI builders were split (`bfd49e7`, `2c3bca1`, `e8388ca`, `076f064`, `82125e8`), then diff and sidebar sections were extracted further (`a615d99`, `061fe62`). Long functions remain. Section 16's awk command counts to the next function, not the closing brace: `aria_selected` was a false positive. Use syntax-aware measurements before further splits.
- **A-3 — Partial.** `ReviewDelivery` centralizes snapshot queries (`34b080a`). Uncertain deliveries can be checked without resending (`35a5d10`, `cfd3757`). Queue claims, recovery and the UI still have distinct responsibilities.
- **R-1 / R-2 / R-4 — Verify performance.** Maintenance skips unchanged repaints (`065a2b1`); inactive worktrees are counted once a minute rather than every ten seconds (`58e36dc`). Measure CPU and disk use; performance checks are still missing from CI.
- **T-2 — Partial.** Two session tests wait for readable output (`8008a88`, `f251328`). Other timing-sensitive tests have not been reassessed.
- **S-2 — Manual remediation.** Startup rejects unsafe permissions and explains the fix (`87a622c`). It does not change permissions automatically.
- **S-4 / T-4 / U-3 / L-1 / L-2 — Product decisions.** Notarization, platform coverage, localization, distribution and updates, and the initial home workdir remain unchanged.

### Implemented or clarified

- **D-1:** The [vendor maintenance guide](../vendor/README.md) lists all six dependencies, their patches, hash checks and criteria for returning to upstream. No dependency was replaced.

- **S-3:** The Format tooltip names `prettierd` and `prettier` and explains that they come from PATH outside the checkout. Regression coverage includes directory and executable symlinks back into the checkout. The user still needs to trust their PATH.
- **C-2:** The first-line drift anchor is intentional. Delivery keys cover the full captured range (`3f38f59`).
- **R-3:** Workspace saves wait for 250 ms of inactivity and flush on close (`d49026c`).
- **P-2:** Recovery requires confirmation and preserves the unreadable workspace in a private backup (`f816011`).
- **T-3 / M-1 / M-2:** Older audits are marked historical, agent guidance is split, and Windows is documented as unsupported (`0552dc2`).
- **M-3:** Both crate versions match and the release script updates them together (`85b68fa`, `14baac0`).
- **U-1 / U-2 / U-4:** Contextual commands and shortcut help (`c2e3cbd`, `f384ac0`), local Git exclusions for review exports (`f5511ce`) and repeat counts without extending error lifetimes (`d3269f3`).
- **O-1 / O-2:** Private rotating diagnostics and startup lock alerts (`ac3ef96`). Verify native dialogs on both platforms.

**Historical observations:** C-1, A-4, S-1, E-1, P-1, P-3, T-1, U-5, O-3 and D-2 were positive findings or intentional exceptions, not outstanding fixes. The checks above do not constitute a new audit.

## 1. Alcance, método y límites

**Objeto:** el árbol de `main` en `/Users/matiasmarani/Trabajo/Marvis`, versión `app 1.8.2` / `core 0.2.0`, commit `f17ac53` (*release: prepare v1.8.1*) con el árbol de trabajo limpio.

**Método:** lectura dirigida del código fuente, con verificación de cada afirmación en el fichero y la línea que se citan. Se comprobaron las invariantes que el propio `AGENTS.md` declara, no solo las que el código parece cumplir.

**Lo que no se hizo, y por qué importa:**

- **No se ejecutó `cargo test`, `cargo clippy`, `cargo fmt` ni ningún build.** La suite completa compite por el lock de `target/` y es lenta; además había agentes en paralelo que iban a lanzarla. Todas las afirmaciones sobre tests y CI salen de leer los scripts y los workflows, no de verlos pasar.
- **No se ejecutó la app.** Nada de lo que sigue afirma cómo se comporta la interfaz en vivo. Las conclusiones de UX son deducciones del código de UI.
- **No hubo fuzzing, ni pruebas de concurrencia, ni revisión exhaustiva de los 91 703 líneas.** Se cubrieron las rutas de mayor riesgo: ficheros, persistencia, Git, OpenCode, opener, PTY, estado de la ventana, render, toasts, logging, arranque, paleta, atajos y almacenamiento de reviews.
- **Los 12 auditores en paralelo que se lanzaron por área fallaron con un `429` (límite de tokens)** antes de entregar resultado. No se recuperó nada de sus transcripciones: solo contienen llamadas a herramientas, sin síntesis. Esta auditoría es, por tanto, el trabajo de una sola pasada.

**Ficheros leídos en detalle:** `AGENTS.md`, `README.md`, `CHANGELOG.md`, `Cargo.toml` (raíz, `app`, `core`), `.github/workflows/ci.yml`, `.github/workflows/linux-release.yml`, `scripts/release.sh`, `rust-toolchain.toml`, `.cargo/config.toml`, `app/src/{main.rs, app.rs, state_writer.rs, toast.rs, logging.rs, command_palette.rs, opener-adjacent, sidebar.rs, titlebar.rs, inspector.rs, diff.rs, document.rs, review.rs, theme.rs, terminal/{view.rs, session.rs, core.rs, graphics.rs}}`, `core/src/{files.rs, opener.rs, opencode.rs, opencode/rounds.rs, navigation/{persistence.rs, git.rs, worktrees.rs, changes.rs}, review.rs, settings.rs, csv.rs, pty/mod.rs}`, `core/tests/instance_lock.rs`, `docs/main-code-review.md`, `docs/native-app-audit.md`.

## 2. Veredicto

Muster es un código de calidad unusualmente alta para una app de escritorio propia. Tres cosas lo sostienen y se verificaron:

1. **Las invariantes de seguridad y persistencia se cumplen de verdad**, no solo en el documento: `O_NOFOLLOW` en las lecturas y escrituras de estado, comparación contra el texto original antes de renombrar, `save()` que rehúsa sobrescribir un fichero ilegible, HTTP solo loopback y sin redirects, opener sin shell y solo `http`/`https`, payloads acotados en el terminal.
2. **La disciplina de asincronía es consistente:** cada lectura lleva su generación y se descarta si llega tarde (peticiones de fichero, estado de Git, sesiones del terminal, `follow.rs`).
3. **La base de pruebas es real:** 584 tests, 25 361 líneas de test frente a 66 200 de producción (28 %), y un CI que corre formato, clippy, tests y auditoría de dependencias en Linux y macOS.

Los dos problemas de fondo son otros:

- **Concentración de complejidad.** Una sola ventana con 100 campos y 76 métodos, y funciones de más de mil líneas que construyen la interfaz entera de un panel.
- **Deriva entre documentación y código.** `AGENTS.md` tiene 1409 líneas, afirma cosas que el código no hace (Windows) y calla la regla que el código viola sistemáticamente (tamaño de función).

**No se encontró ninguna vulnerabilidad explotable ni ningún camino de pérdida de datos** en esta pasada. Eso es el resultado de la lectura, no una garantía: la ausencia de fuzzing y de pruebas de concurrencia es exactamente el hueco por donde podría colarse lo que no se vio.

### Tabla de severidades

| Severidad | Significado en este informe |
| --- | --- |
| **Alta** | Coste estructural o de diagnóstico que ya se paga hoy, o invariante documentada que el código no cumple |
| **Media** | Deuda con impacto real en un flujo concreto, o riesgo que se materializa en condiciones no habituales |
| **Baja** | Roce, limpieza o riesgo teórico que conviene conocer |

---

## 3. Corrección del código

### C-1 · Sin defectos de pánico ni de lógica en las rutas revisadas · —

En `core/src/files.rs`, `core/src/navigation/persistence.rs`, `core/src/navigation/git.rs`, `core/src/opener.rs`, `core/src/opencode.rs`, `core/src/opencode/rounds.rs`, `app/src/state_writer.rs`, `app/src/toast.rs` y `app/src/main.rs` no se encontró ningún `unwrap()` sobre entrada externa, ninguna indexación que pueda desbordar con salida de un proceso o contenido de un fichero, ninguna conversión `as` que trunque en una ruta de datos, ni ninguna ruta de error que se trague un fallo de E/S con consecuencias.

Los `unwrap()` del árbol (3348 coincidencias en 132 ficheros) están en tests. En los 21 ficheros de producción más grandes —`app.rs`, `sidebar.rs`, `diff.rs`, `review.rs`, `inspector.rs`, `titlebar.rs`, `document.rs`, `settings.rs`, `terminal/{view.rs, core.rs, session.rs, graphics.rs}`, `core/src/{files.rs, pty/mod.rs, opencode.rs, settings.rs, csv.rs, navigation/{changes.rs, worktrees.rs}, opencode/rounds.rs}`— **no hay ni un `unwrap()` fuera de un bloque `#[cfg(test)]`**: los 224 de `files.rs` empiezan en la línea 1169 y su módulo de pruebas en la 1159; los 40 de `document.rs` empiezan en la 2771 y sus pruebas en la 2679. Es una disciplina poco común y conviene no perderla: una regresión aquí se detecta con un `grep` y una regla de clippy.

### C-2 · `review_anchor_hash` solo cubre la primera línea · Baja

`core/src/review.rs:130-133`

```rust
/// The line's anchor hash is deliberately not a security primitive; it detects drift.
pub fn review_anchor_hash(code: &str) -> String {
    digest_text(code.split('\n').next().unwrap_or_default())
}
```

**Problema:** el hash de anclaje de una nota se calcula solo con la primera línea del fragmento. El comentario lo declara a propósito, y para detectar deriva es suficiente.

**Impacto:** dos notas sobre fragmentos distintos que comparten primera línea tienen el mismo anclaje. Hoy no se usa como clave de identidad, así que no hay bug; el riesgo es que alguien lo reutilice como si fuera una huella de contenido.

**Recomendación:** dejar el comentario donde está y, si alguna vez se usa como identidad, hashear el fragmento entero.

---

## 4. Arquitectura

### A-1 · `TerminalWindow` es un objeto dios · Alta

`app/src/app.rs:507-760` (campos) y `app/src/app.rs:774-3857` (impl)

**Problema:** el tipo que representa la ventana tiene **100 campos** y **76 métodos** en un único bloque `impl`. Navegación, terminales vivos, documento abierto, diff abierto, review y compositor, settings, drag de la barra lateral, confirmaciones, toasts, observadores de geometría, escritor de estado y contadores de peticiones viven en el mismo struct.

**Impacto:**

- Cualquier cambio en un flujo toca un fichero de 4526 líneas y un tipo que todo el mundo muta.
- No hay frontera que impida que el código de review escriba en el estado de navegación o que el de settings toque el de terminales.
- Los tests de ventana (`app_tests.rs`, `inspector_tests.rs`, `sidebar_tests.rs`, `titlebar_tests.rs`, 17 000 líneas juntas) dependen de ese único tipo, así que no se pueden probar subsistemas por separado.

**Recomendación:** extraer primero el estado que ya tiene forma propia y no necesita la ventana: `ReviewWindowState` (notas, compositor, confirmaciones), `DocumentPane` (documento, borrador, lecturas pendientes) y `PanelsState` (anchos, disposición, visibilidad). Dejar `TerminalWindow` como el coordinador que las une. Es un refactor mecánico y verificable con la suite actual, porque los tests ya pasan por la ventana.

### A-2 · Cinco funciones de más de 600 líneas · Alta

| Función | Fichero:línea | Líneas |
| --- | --- | --- |
| `sidebar()` | `app/src/sidebar.rs:786` | 1605 |
| `diff_patch_element()` | `app/src/diff.rs:794` | 1233 |
| `files_inspector()` | `app/src/inspector.rs:1375` | 739 |
| `document_element()` | `app/src/document.rs:1983` | 682 |
| `titlebar()` | `app/src/titlebar.rs:554` | 541 |
| `aria_selected()` | `app/src/app.rs:414` | 341 |

**Problema:** son constructores de elementos que mezclan, en un solo cuerpo, la lectura del estado, la decisión de qué se dibuja, el texto de cada control, los manejadores de clic y el cableado de tooltips. `sidebar()` construye a la vez la cabecera del repositorio, sus filas de worktree, los terminales, las filas de trabajo pendiente, la fila de vista fijada, el menú de acciones y el pie que añade un directorio.

**Impacto:** el coste de cada repintado (ver R-1) es el de reconstruir estos cuerpos completos, y el coste de mantenerlos es el de leer 1605 líneas para cambiar un botón.

**Recomendación:** una función por fila o por sección, con la forma `fn workdir_row(&self, repo: &Repo, cx) -> AnyElement`, y una función de ensamblado que solo las compone. No cambia el comportamiento y hace que el repintado se pueda recortar por partes.

### A-3 · La lógica de review está repartida en tres sitios · Media

`core/src/review.rs` (modelo de nota, etiqueta de línea, export Markdown), `core/src/opencode/rounds.rs` (1285 líneas: ronda, cola, huellas, tope del almacén) y `app/src/review.rs` (2699 líneas: ventana, compositor, selección, entrega).

**Problema:** el contrato más delicado del producto —«guardar un comentario no es guardar la review», con sus instantáneas, sus huellas `id:digest`, sus rondas entregadas y las que no— está descrito en `AGENTS.md` y repartido entre tres ficheros sin un tipo que lo exprese.

**Impacto:** cualquier cambio en el ciclo de vida de una nota exige entender los tres a la vez. Es la zona con más riesgo de regresión silenciosa del proyecto.

**Recomendación:** un tipo `ReviewDelivery` en `core` que sea el único que sabe qué instantánea está entregada, cuál está pendiente y cuál puede olvidarse; la ventana solo lo pinta.

### A-4 · La frontera `core` / `app` se respeta · —

`core/Cargo.toml` no depende del toolkit, y los colores solo aparecen en `app/src/theme.rs` (29 valores) y en la paleta del terminal (`app/src/terminal/view.rs`, 8 usos, todos del contrato ANSI). No hay un solo `rgb(` fuera de esos dos ficheros. Lo que `AGENTS.md` promete sobre la separación se cumple.

---

## 5. Seguridad

### S-1 · Sin hallazgos explotables en esta pasada · —

Verificado en el código:

| Invariante | Dónde | Estado |
| --- | --- | --- |
| Lectura y escritura de estado sin seguir enlaces simbólicos | `core/src/navigation/persistence.rs:165-171`, `core/src/opencode/rounds.rs:784` (`ELOOP`) | Se cumple |
| El fichero de workspace ilegible nunca se sobrescribe | `core/src/navigation/persistence.rs:207` (`load(path)?` dentro de `save`) | Se cumple |
| Escritura atómica: temporal en el mismo directorio, `sync_all`, `rename`, `sync` del directorio | `core/src/navigation/persistence.rs:225-253` | Se cumple |
| Permisos: directorio 0700, fichero 0600 | `core/src/navigation/persistence.rs:217`, `:236` | Se cumple |
| OpenCode solo en loopback y sin seguir redirects | `core/src/opencode.rs:24` | Se cumple |
| El opener no pasa por shell y solo acepta `http`/`https` | `core/src/opener.rs:44-56`, `:100-112` | Se cumple |
| Un enlace del terminal exige ctrl/cmd+clic y resuelve la ruta contra el checkout | `app/src/terminal/view.rs`, `core/src/files.rs` | Se cumple |
| Payloads del terminal acotados | `app/src/terminal/core.rs` (`MAX_OSC_PAYLOAD_BYTES` 64 KiB, `MAX_CLIPBOARD_PAYLOAD_BYTES` 64 KiB, `MAX_PACKET`) | Se cumple |
| Git se invoca con argumentos, nunca a través de shell | `core/src/navigation/git.rs:127` | Se cumple |

### S-2 · Un `~/.muster` ya existente con permisos laxos no se corrige · Media

`core/src/navigation/persistence.rs:212-221`

```rust
let mut builder = fs::DirBuilder::new();
builder.recursive(true);
#[cfg(unix)]
{
    use std::os::unix::fs::DirBuilderExt;
    builder.mode(0o700);
}
builder.create(parent)...
```

**Problema:** `mode(0o700)` solo se aplica a los directorios que se crean. Si `~/.muster` ya existe con 0755 —porque lo creó otra herramienta, una copia de seguridad restaurada o una versión anterior— `create_dir_all` no lo toca, y los ficheros que se escriben dentro sí son 0600, pero el listado del directorio no.

**Impacto:** en un equipo compartido, los nombres de los workdirs, los ids de checkout y las rutas de export son legibles por otros usuarios. No hay secretos dentro, pero sí la lista de repositorios con los que trabaja la persona.

**Recomendación:** tras `create`, comprobar el modo del directorio y, si es más laxo que 0700, ajustarlo con `set_permissions` o avisar una vez.

### S-3 · `format_document` ejecuta el `prettier` del PATH · Baja

`app/src/document.rs:1612`

**Problema:** al formatear un documento, la app ejecuta el binario `prettier` que encuentre en el PATH del usuario, con el contenido del fichero.

**Impacto:** es el entorno de la persona y no hay inyección de argumentos, pero significa que cualquier binario llamado `prettier` en el PATH se ejecuta con los permisos del usuario. Conviene que esté escrito en la ayuda del botón.

**Recomendación:** documentarlo en el tooltip del control, o buscar `prettier` en `node_modules/.bin` del checkout antes de caer al PATH.

### S-4 · La app no está notarizada · Baja (decisión de producto)

`README.md`, sección *macOS*: «The app and installer are not notarized by Apple», con instrucciones para ejecutar `Install Muster.command`, que quita la quarantine de la copia instalada.

**Impacto:** el primer contacto con la app exige un paso manual y una decisión de confianza que la mayoría de usuarios no sabe evaluar. No es un fallo del código; es el mayor freno de adopción en macOS.

---

## 6. Rendimiento

### R-1 · La ventana se repinta entera cada dos segundos · Alta

`app/src/app.rs:1721-1724`

```rust
if app.visible {
    // Status changes repaint inactive terminal rows too.
    cx.notify();
}
```

**Problema:** el tick de mantenimiento (cada 2 s, `app/src/app.rs:266`) llama a `cx.notify()` **sin comprobar si algo cambió**. Eso marca la vista como sucia y reconstruye el árbol completo de elementos: `sidebar()` (1605 líneas), `files_inspector()` (739), `diff_patch_element()` (1233) o `document_element()` (682), según lo que esté en pantalla.

**Impacto:** con un diff grande abierto, cada dos segundos se recorre y se reconstruye el diff entero aunque no haya cambiado una sola línea. El coste no se ve en reposo, se ve cuando la persona está leyendo un diff largo o escribiendo una nota, porque el trabajo se repite en mitad de la escritura.

**Recomendación:** comparar un resumen barato del estado visible antes de notificar (por ejemplo, un contador de revisión de filas, o la tupla de ids y rutas que ya se calcula en `diff_checkout_paths()`), y notificar solo cuando cambia. Los repintados que sí importan —cambios de estado de agentes en filas inactivas— se pueden notificar desde `agent_watch`, que es quien los detecta.

### R-2 · El recuento de líneas lee cada fichero cambiado cada diez segundos · Media

`app/src/app.rs:266-273` y `app/src/app.rs:1728-1737`

```rust
const TICK: Duration = Duration::from_secs(2);
const COUNT_EVERY_TICKS: u64 = 5;
```

**Problema:** cada 10 s, por cada checkout visible, `refresh_diff_totals` hace una lectura completa de cada fichero cambiado para contar líneas. El propio comentario lo dice: «a line total is a full read of every changed file».

**Impacto:** con varios worktrees y un cambio grande, hay trabajo de Git sostenido en segundo plano. Está acotado (`SWEEP_BUDGET` 20 s por pasada, `CHECKOUT_BUDGET` 5 s por checkout, y 60 s de cadencia con la ventana oculta), pero no hay refresco por evento: se pregunta a Git aunque nada haya cambiado.

**Recomendación:** contar solo el checkout activo y el que se está viendo en el diff; para los demás, basta con el estado de Git, que ya se lee. Una segunda mejora, más grande: refrescar por evento (mtime de `.git/index` y del directorio de trabajo) en lugar de por temporizador.

### R-3 · Arrastrar un divisor puede escribir el workspace decenas de veces · Media

`app/src/app.rs:3967-3981` (el `on_resize` de los paneles llama a `app.persist()`) y `app/src/state_writer.rs:59-72`

**Problema:** `StateWriter` coalesce —un estado nuevo reemplaza al que espera, y un estado igual se descarta— pero **no tiene debounce temporal**. Durante un arrastre, cada evento de resize ofrece un estado distinto, y el hilo escritor escribe cada uno en cuanto puede: cada escritura es un fichero temporal, dos `fsync` y un `rename`.

**Impacto:** la documentación del módulo explica que sustituyó a una cola sin límite, y lo hizo bien, pero el coalescimiento solo ayuda cuando el escritor es más lento que el productor. Con `fsync` de unos pocos milisegundos, el escritor alcanza a escribir decenas de estados por segundo durante un arrastre, y casi todos describen un ancho que ya no existe.

**Recomendación:** un debounce de 250 ms en el hilo escritor: al recibir un estado, esperar ese margen antes de escribir, y escribir solo el último. No cambia ninguna garantía, porque el estado final siempre se escribe.

### R-4 · Las mediciones de rendimiento no se ejecutan en CI · Baja

`app/src/perf.rs`: cinco pruebas marcadas `#[ignore = "a measurement, not a test; run it with --ignored --nocapture"]`.

**Impacto:** no hay presupuesto de frame ni regresión de rendimiento detectada por el pipeline. R-1, R-2 y R-3 son sospechas fundadas en el código, no mediciones.

**Recomendación:** ejecutar `scripts/perf-native.sh` con una serie de diffs sintéticos (100, 1000 y 5000 filas) y publicar los números de referencia junto a esta auditoría.

---

## 7. Concurrencia y estado

### E-1 · El descarte de lecturas obsoletas es consistente · —

Cada lectura asíncrona lleva la generación con la que se pidió y se descarta si llega tarde: peticiones de fichero y de estado de Git (`app/src/app.rs`, mapas `file_request` y `git_status_request` con contadores `u64`), sesiones del terminal (`app/src/terminal/session.rs:741-743`), el seguimiento de trabajo (`app/src/follow.rs`, un solo pase a la vez) y el observador de OpenCode (`app/src/agent_watch.rs`). No se encontró una lectura que se aplique sin comprobar su generación.

### E-2 · El cierre de la ventana puede bloquearse en un `fsync` · Baja

`app/src/state_writer.rs:193-201`

```rust
impl Drop for StateWriter {
    fn drop(&mut self) {
        self.slot.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
```

**Problema:** el `join()` se hace en el hilo que suelta el escritor, que es el de la ventana. Si hay una escritura en vuelo —con dos `fsync`— el cierre espera.

**Impacto:** en un disco lento o un volumen de red, la ventana tarda en cerrarse. La decisión es deliberada («the last accepted state, even if it arrived a millisecond before the process ends») y correcta; conviene saber que el coste es un bloqueo de UI.

**Recomendación:** dejarlo como está y, si alguna vez molesta, mover el `join` a una tarea con un plazo máximo y un registro del estado no escrito.

---

## 8. Persistencia e integridad de datos

### P-1 · Las invariantes de almacenamiento se cumplen · —

Verificado en `core/src/navigation/persistence.rs`:

- No hay número de versión en el fichero; `NavigationState` se deserializa sin `#[serde(default)]` y con todos los campos obligatorios.
- `load()` rechaza por nombre: «invalid native workspace {path}: {error}», «native workspace must be a regular file, not a symlink», «native workspace is not a regular file within the 1 MiB limit».
- `save()` llama a `load(path)?` **antes** de escribir (línea 207), de modo que un fichero que este build no puede leer nunca se sobrescribe. El comentario lo dice: «Invalid existing files are never silently overwritten».
- La escritura es atómica y la durabilidad se busca con `sync_all` del fichero y del directorio.

`core/src/opencode/rounds.rs` repite el mismo patrón para el almacén de rondas, incluido el rechazo de enlaces simbólicos por `ELOOP` y el tope de tamaño.

### P-2 · Un workspace corrupto deja la app en un estado sin salida · Media

`app/src/app.rs:4206-4257` y `app/src/app.rs:958-962`

**Problema:** cuando `navigation::load()` falla, `restore_navigation` anota el error y arranca con `NavigationState::default()`; después se instala un `StateWriter` para esa misma ruta y se llama a `persist()`. Como `save()` rehúsa escribir sobre un fichero ilegible, **todas las escrituras fallan para siempre**: el panel queda vacío, cada `persist()` devuelve un error y no hay ninguna acción en la interfaz para reiniciar el almacén.

**Impacto:** la persona ve un toast al arrancar («invalid native workspace …») y una app que no recuerda nada de lo que haga. La única salida es borrar `~/.muster/native-workspace.json` a mano, y eso no lo dice ningún mensaje. El diseño evita la pérdida de datos —que es lo correcto— pero no ofrece la recuperación.

**Recomendación:** cuando `load()` falla en el arranque, mostrar un diálogo con el nombre del fichero y dos acciones: «Abrir la carpeta» y «Empezar con un workspace vacío» (que es la única que escribe, y lo hace borrando el fichero ilegible a propósito, con confirmación).

### P-3 · `settings.json` es la excepción deliberada · —

`core/src/settings.rs:229`: `#[serde(default, rename_all = "camelCase")]`. Es la única tienda que lee un fichero que no conoce del todo, y `AGENTS.md` lo justifica: una preferencia no contiene trabajo y el fichero es un documento que una persona puede editar. Coherente con el resto del diseño.

---

## 9. Testing, CI y release

### T-1 · La base de pruebas es sólida · —

- 584 tests (`#[test]` y `#[gpui::test]`) repartidos en 132 ficheros con código de test.
- 25 361 líneas de test frente a 66 200 de producción (28 %). Los mayores son `app/src/inspector_tests.rs` (8944), `app/src/sidebar_tests.rs` (5955), `core/src/navigation/tests.rs` (2690), `app/src/app_tests.rs` (2424) y `core/src/opencode/rounds/tests.rs` (2120).
- `scripts/release.sh check` encadena formato, clippy, tests del workspace y auditoría de dependencias; el job de Linux lo ejecuta, de modo que la suite corre en las dos plataformas.
- `scripts/audit-rust.mjs` consulta OSV sobre el grafo bloqueado de `core` y `app`, y la lista de advisories aceptados está vacía.

### T-2 · Tests que dependen de tiempos · Media

`app/src/agent_watch.rs:1255` (`sleep(1200 ms)`), `app/src/terminal/session.rs:1325`, `:1548`, `:2410`, `:2510` (polling con `sleep`), `app/src/follow.rs:969`, `:1119`, `:1271`, `app/src/inspector_tests.rs:5453`.

**Problema:** varias pruebas duermen para dejar pasar el trabajo asíncrono en lugar de esperar una condición.

**Impacto:** en un CI lento o en una máquina cargada, fallan de forma intermitente, y un fallo intermitente en una suite de 584 pruebas es caro de diagnosticar.

**Recomendación:** donde haya una condición observable, esperar la condición (`wait_for`, un canal, un contador atómico) en lugar de dormir; dejar el `sleep` solo donde se esté midiendo una carrera de verdad.

### T-3 · Documentos de auditoría obsoletos en el árbol · Media

`docs/main-code-review.md` (referencia `865b48a`, v1.3.3) y `docs/native-app-audit.md` (fecha 2026-10-22, baseline `b256863`, toolchain 1.97.1).

**Problema:** son auditorías de versiones antiguas que siguen en `docs/` sin una nota que diga que están superadas. La versión actual es 1.8.2 y el toolchain 1.100.1.

**Impacto:** quien los lea puede tomar como vigente un hallazgo ya resuelto, o pasar por alto uno nuevo. También inflan la sensación de que el proyecto tiene más cobertura de revisión de la que tiene.

**Recomendación:** marcarlos con una cabecera «superado por …» o moverlos a `docs/historia/`. Esta auditoría (`docs/auditoria-2026-12-13.md`) es la referencia actual.

### T-4 · Sin cobertura de Windows ni de las plataformas que no se empaquetan · Baja

El pipeline cubre macOS y Ubuntu. No hay job de Windows, y `AGENTS.md` afirma que Windows existe (ver M-2). Nada en CI detecta que el código no compila allí.

---

## 10. UX, interacción y accesibilidad

### U-1 · La paleta de comandos no cubre los flujos principales · Media

`app/src/command_palette.rs:32-38`

```rust
const ACTIONS: [(PaletteAction, &str); 5] = [
    (PaletteAction::Settings, "Settings"),
    (PaletteAction::TogglePanels, "Toggle panels"),
    (PaletteAction::NewTerminal, "New terminal"),
    (PaletteAction::FocusTerminal, "Focus terminal"),
    (PaletteAction::FindFiles, "Find files…"),
];
```

Y los atajos de ventana son cuatro (`app/src/app.rs:4162-4194`): `⌘⇧P` paleta, `⌘/` paneles, `⌘N` terminal nuevo, `⌘⇧Esc` foco al terminal.

**Problema:** no hay forma de hacer con teclado nada de esto: abrir un directorio, crear un worktree, abrir los cambios, exportar una review, enviarla a OpenCode, cerrar un terminal, archivar un worktree, cambiar de workdir.

**Impacto:** la app se maneja con ratón para casi todo. Para una herramienta cuyo usuario tipo trabaja con teclado y agentes, es una limitación notable. Además, `⌘N` significa conventionally «ventana nueva» en macOS y aquí crea un terminal.

**Recomendación:** ampliar la paleta a los flujos que ya existen como funciones (`request_open_changes`, `choose_directory`, `open_worktree_dialog`, `export_review_markdown`, `dispatch_opencode_review`, `close_terminal`) y añadir atajos para los tres o cuatro más usados.

### U-2 · El almacenamiento de review por defecto ensucia el `git status` del usuario · Media

`core/src/review.rs:50-59`

```rust
pub enum ReviewStorage {
    /// `~/.muster/tmp/reviews`.
    Default,
    /// `.muster/reviews` inside the checkout.
    #[default]
    Workdir,
}
```

**Problema:** el modo por defecto escribe cada export en `.muster/reviews` **dentro del checkout del usuario**, y nada añade `.muster/` a `.git/info/exclude`. La app ya sabe hacer exactamente eso para los worktrees (`core/src/navigation/worktrees.rs:662`, `ensure_worktrees_ignored`, que escribe `/.worktrees/` en `info/exclude` con `O_NOFOLLOW` y `sync_all`).

**Impacto:** cada review exportada aparece como fichero sin seguimiento en el repositorio de la persona, y puede acabar en un commit por accidente. Es el tipo de detalle que erosiona la confianza en una herramienta que precisamente gestiona el estado de Git.

**Recomendación:** al exportar en modo workdir, asegurar la entrada `/.muster/` en `info/exclude` con el mismo helper que ya existe; o cambiar el valor por defecto a `Default` y dejar el workdir como elección explícita.

### U-3 · Sin capa de internacionalización · Baja

No hay módulo de i18n, ni catálogo, ni detección de idioma. Las cadenas de interfaz están escritas a mano en inglés en ~20 ficheros.

**Impacto:** la app solo se puede usar en inglés. Añadir un idioma después implica tocar cada fichero de UI. El proyecto es personal y de un solo usuario, así que puede ser una decisión legítima; conviene que sea una decisión y no una omisión.

**Recomendación:** si se quiere preparar sin coste, centralizar las cadenas en un módulo `strings.rs` por pantalla; si no, documentar la decisión en `AGENTS.md`.

### U-4 · Un error que se repite mantiene su toast vivo para siempre · Baja

`app/src/toast.rs:23-28` y `app/src/toast.rs:54-60`

```rust
if let Some(newest) = self.items.last_mut()
    && newest.message == message
    && newest.level == level
{
    newest.generation += 1;
    return (newest.id, newest.generation);
}
```

**Problema:** la deduplicación solo compara con el toast más nuevo y, al coincidir, renueva la generación, que es la que decide cuándo caduca (6 s para errores). Un error que se repite cada 2 s —un repositorio que ya no está, un guardado que falla— nunca caduca.

**Impacto:** un mensaje de error queda en pantalla indefinidamente aunque la persona ya lo haya leído. Se puede cerrar, pero vuelve.

**Recomendación:** limitar la renovación: mantener el toast original y su caducidad cuando el mensaje es el mismo, y solo renovar el contador de repeticiones para el texto («×3»).

### U-5 · Accesibilidad y sistema de diseño: bien · —

- 56 `accessibility_label` en controles, y tooltips en casi todos los controles con solo icono (por ejemplo `app/src/diff.rs:1839`, `app/src/titlebar.rs:1051`, `app/src/sidebar.rs:1817`).
- Contraste de la paleta oscura (`app/src/theme.rs:475-490`): texto `0xd7dae0` sobre base `0x16181d` ≈ 12:1; apagado `0x8b909c` sobre panel `0x1c1f26` ≈ 5:1; acento `0x5b97ff` y peligro `0xf07178` por encima de 5:1. Cumple AA en texto normal.
- El borde `0x2c313b` sobre panel `0x1c1f26` es ≈ 1,3:1: es una línea de separación, no información, y el tema lo justifica en un comentario.
- `reduce_motion` se activa antes de la primera ventana, y las animaciones están apagadas.
- Los colores no se escriben fuera de `theme.rs` ni de la paleta del terminal, y las variantes de botón se usan con criterio (peligro para lo irreversible, primario para confirmar).

---

## 11. Mantenibilidad y documentación

### M-1 · `AGENTS.md` es demasiado largo para ser una guía · Alta

1409 líneas. Mezcla tres cosas distintas: el contrato de producto (qué hace la app y por qué), la historia de las decisiones (por qué el scroll elástico está apagado, por qué se vendorizó el parser) y las reglas de código (dónde va cada módulo, cómo se escribe un test).

**Problema:** un documento que hay que leer entero para trabajar en el repo es un documento que nadie relee. Las reglas que el código viola sistemáticamente —tamaño de función, tamaño de fichero— no están; las decisiones históricas ocupan el mismo espacio que las reglas.

**Recomendación:** partirlo en tres ficheros con índices: `docs/reglas.md` (reglas de código, cortas y verificables), `docs/decisiones.md` (historia y porqués) y `docs/producto.md` (contrato de comportamiento). Dejar en `AGENTS.md` un índice y las diez reglas que un agente necesita sí o sí.

### M-2 · `AGENTS.md` afirma que existe Windows, y el código no puede compilar ahí · Media

`AGENTS.md:261-262`

> Windows keeps the frame the app draws, because server-side decorations would stack a caption and a set of window controls over the bar this window draws for itself.

Y `core/src/files.rs:47-50`:

```rust
os::unix::{
    ffi::OsStrExt,
    fs::{MetadataExt, PermissionsExt},
},
```

**Problema:** la importación de `std::os::unix` no está condicionada por `cfg`, y no hay un solo `cfg(windows)` ni `cfg(target_os = "windows")` en `core/src` ni en `app/src`. Los únicos `cfg` de plataforma son `unix`, `macos` y `not(unix)`.

**Impacto:** o la documentación describe una intención que nunca se implementó, o el código dejó de compilar en Windows sin que nadie lo notara. En cualquiera de los dos casos, un lector nuevo pierde tiempo siguiendo una regla que no aplica.

**Recomendación:** corregir `AGENTS.md` y decir que Windows no es un objetivo actual; o, si lo es, añadir el `cfg` que falta y un job de CI que lo compruebe.

### M-3 · `core` va seis menores por detrás de `app` · Media

`app/Cargo.toml:3` → `1.8.2`; `core/Cargo.toml:3` → `0.2.0`.

**Problema:** las dos crates del mismo workspace llevan esquemas de versión distintos y nada explica por qué. `AGENTS.md` dice que «Versions are v1._._ after the first major release», lo que sugiere que `core` debería seguir el mismo esquema.

**Impacto:** ambigüedad sobre qué significa un cambio de versión en `core` y cuál es la versión del producto. Un lector puede concluir que `core` está congelado o que su API es inestable.

**Recomendación:** unificar la versión de `core` con la de `app`, o escribir en `AGENTS.md` por qué `core` lleva su propio esquema.

### M-4 · Los ficheros más grandes · —

| Fichero | Líneas |
| --- | --- |
| `app/src/inspector_tests.rs` | 8944 |
| `app/src/sidebar_tests.rs` | 5955 |
| `app/src/terminal/view.rs` | 4805 |
| `app/src/app.rs` | 4526 |
| `app/src/document.rs` | 3574 |
| `app/src/terminal/session.rs` | 3457 |
| `app/src/review.rs` | 2699 |
| `core/src/pty/mod.rs` | 2691 |
| `app/src/sidebar.rs` | 2391 |
| `app/src/file_icons/data.rs` | 2386 (generado) |
| `core/src/files.rs` | 2292 |
| `app/src/inspector.rs` | 2260 |
| `app/src/theme.rs` | 2109 |
| `app/src/diff.rs` | 2079 |

Los ficheros de test grandes son un coste menor: se navegan por nombre de prueba. Los de producción (`app.rs`, `view.rs`, `document.rs`, `review.rs`, `sidebar.rs`) son los que hay que partir, y el orden natural es el de A-1 y A-2.

---

## 12. Errores, observabilidad y diagnóstico

### O-1 · Un panic no deja rastro y la app no tiene fichero de log · Alta

`app/src/logging.rs:19-38`

```rust
struct Stderr;
...
let _ = std::io::stderr().write_all(line.as_bytes());
```

Y `app/src/terminal/session.rs:2575`: el único `panic::set_hook` del árbol está en un test, para silenciar la salida.

**Problema:** todos los registros van a `stderr`, no hay fichero, no hay rotación y no hay hook de pánico en producción. Lanzada desde Finder o desde el DMG, la app no tiene consola a la que escribir.

**Impacto:** cuando la app se cierra de golpe, la persona no tiene nada que enviar. El comentario del módulo lo reconoce: «this is a debugging aid for a desktop app that writes to stderr, not a service». Para una app de escritorio que se distribuye como `.app`, eso significa que los fallos más graves —los que matan el proceso— son los únicos que no se pueden diagnosticar.

**Recomendación:** un hook de pánico que escriba el mensaje y la ubicación en `~/.muster/logs/muster.log`, y un sink de log que duplique a fichero con rotación simple (tamaño máximo y un fichero anterior). Es una decena de líneas y cambia por completo la capacidad de diagnosticar en campo.

### O-2 · El fallo del lock de instancia es invisible · Media

`app/src/main.rs:19-24`

```rust
let _instance = match muster_core::navigation::NativeInstanceLock::acquire() {
    Ok(instance) => instance,
    Err(error) => {
        eprintln!("muster: {error}");
        std::process::exit(1);
    }
};
```

**Problema:** cuando la app no puede tomar el lock de instancia, escribe en `stderr` y sale. Desde el bundle, `stderr` no se ve.

**Impacto:** la persona hace doble clic y «no pasa nada». El caso más común es que ya haya otra ventana abierta, y el mensaje que lo explicaría nunca llega.

**Recomendación:** un diálogo nativo antes de salir (o, al menos, llevar el mensaje al fichero de log de O-1 y mostrar un aviso del sistema).

### O-3 · Los mensajes de error son una fortaleza · —

Los textos de error dicen qué falló, sobre qué y qué hacer: «could not inspect native workspace {path}: {error}», «{opener} did not open the file (exit code 1)», «only an http or https link can be opened in the browser», «the repository's .worktrees location must be a directory, not a symbolic link». Los mensajes genéricos del tipo «Error» o «Something went wrong» no aparecen. Conviene que siga así cuando se añadan los caminos de O-1 y O-2.

---

## 13. Dependencias y cadena de suministro

### D-1 · Superficie de vendor grande y asumida · Media

`Cargo.toml` (raíz) tiene una tabla `[patch.crates-io]` y `vendor/` contiene gpui/gpui-component 0.13.0, `alacritty_terminal` 0.26.0 con un parche de seguridad (su defecto es activable de forma remota y upstream no ha publicado una versión corregida), y varias gramáticas de tree-sitter, incluida una copia de Vue con los puntos de entrada del scanner renombrados para que no colisione con el de HTML.

**Problema:** cada dependencia vendorizada es código que este proyecto mantiene a mano, con su `PATCHES.md` y su script de hash-pin (`scripts/patched-*.mjs`). El diseño es correcto —y está bien documentado— pero el coste de actualizar es alto y recae en una sola persona.

**Impacto:** actualizar gpui o el parser no es un `cargo update`: hay que reaplicar parches, rehashar y volver a validar. Con el tiempo, la diferencia con upstream crece.

**Recomendación:** mantener una lista corta de «qué habría que reaplicar» por dependencia en `vendor/README.md`, para que una actualización sea un trabajo de una tarde y no una investigación.

### D-2 · El resto de la cadena está bien · —

`Cargo.lock` está commiteado, CI usa `--locked`, el toolchain está fijado en `rust-toolchain.toml` (1.100.1) y `.cargo/config.toml` hace cumplir `LSMinimumSystemVersion 15.0`. `scripts/audit-rust.mjs` se niega a confiar en un paquete de ruta que no pueda fijar por hash, y la lista de advisories aceptados está vacía. No hay binarios externos en `build.rs` que se ejecuten en el build.

---

## 14. Producto y portabilidad

### L-1 · Distribución limitada y sin actualización automática · —

Solo macOS (Apple Silicon e Intel) y Ubuntu 24.04 (x86_64 y arm64). Sin Windows, sin AppImage, sin otras distribuciones de Linux, sin auto-update.

**Impacto:** cada versión exige una descarga manual. Con releases frecuentes —la 1.7.0, 1.7.0-rc.1, 1.8.0 y 1.8.1 están en los últimos commits— la fricción se nota.

### L-2 · La primera ejecución arranca con el home como workdir · Baja

`app/src/app.rs:4222-4231`: en el arranque se añade `$HOME` como workdir «Home», y `AGENTS.md` lo declara intención («The home workdir is where the panel starts»).

**Impacto:** es una decisión razonable para quien trabaja en muchos repositorios, pero la primera pantalla de un usuario nuevo es su carpeta personal con sus dotfiles. No hay un estado vacío que explique qué es un workdir ni cómo añadir un repositorio.

**Recomendación:** un estado vacío de primer arranque con una sola acción, «Añadir un repositorio», que se muestre mientras no haya ningún workdir además del home.

---

## 15. Acciones priorizadas

Ordenadas por relación entre valor y riesgo. Las primeras cuatro son las que más cambian la vida de quien mantiene el proyecto.

| # | Acción | Hallazgos | Esfuerzo | Riesgo |
| --- | --- | --- | --- | --- |
| 1 | Partir `TerminalWindow` en subsistemas con estado propio (`ReviewWindowState`, `DocumentPane`, `PanelsState`) | A-1 | Alto | Medio: los tests ya pasan por la ventana, así que la suite es la red |
| 2 | Extraer una función por fila o sección en las cinco funciones de más de 600 líneas | A-2 | Medio | Bajo: es una reorganización sin cambio de comportamiento |
| 3 | Repintar solo cuando algo cambió; quitar el `cx.notify()` incondicional del tick | R-1 | Bajo | Bajo: hay que acertar con la condición, y `agent_watch` ya notifica lo suyo |
| 4 | Panic hook y log a fichero en `~/.muster/logs`, y un diálogo en lugar de `eprintln!` para el lock de instancia | O-1, O-2 | Bajo | Muy bajo |
| 5 | Debounce de 250 ms en `StateWriter` | R-3 | Bajo | Muy bajo: el estado final siempre se escribe |
| 6 | `.muster/` en `.git/info/exclude` cuando el almacenamiento de review es el workdir | U-2 | Bajo | Bajo: reutiliza `ensure_worktrees_ignored` |
| 7 | Acción «Empezar con un workspace vacío» cuando el fichero de workspace es ilegible | P-2 | Bajo | Bajo, pero exige confirmación explícita antes de borrar |
| 8 | Ampliar la paleta de comandos y los atajos a los flujos principales | U-1 | Medio | Bajo |
| 9 | Contar líneas solo del checkout activo, o refrescar por evento | R-2 | Medio | Medio: toca el ritmo del panel |
| 10 | Partir `AGENTS.md` en reglas, decisiones y producto; corregir la mención a Windows; marcar los docs de auditoría antiguos | M-1, M-2, M-3, T-3 | Bajo | Muy bajo |
| 11 | Sustituir los `sleep` de los tests por espera de condición | T-2 | Bajo | Bajo |
| 12 | Endurecer el modo de un `~/.muster` ya existente | S-2 | Muy bajo | Muy bajo |

---

## 16. Cómo reproducir las mediciones

```sh
# Suite completa (lenta; compite por el lock de target/)
rustup run 1.100.1 cargo test --workspace

# Comprobaciones de CI
rustup run 1.100.1 cargo fmt --all --check
rustup run 1.100.1 cargo clippy --locked --workspace --all-targets -- -D warnings

# Funciones de más de 120 líneas, por fichero
awk -v F=app/src/sidebar.rs '
/^[[:space:]]*(pub(\([a-z]+\))? )?(async )?fn /{
  if (name != "" && (NR - start) > 120) printf "%s:%d  %s  (%d líneas)\n", F, start, name, NR - start
  start = NR; name = $0
}
END { if (name != "" && (NR - start) > 120) printf "%s:%d  %s  (%d líneas)\n", F, start, name, NR - start }' app/src/sidebar.rs

# Mediciones de rendimiento (ignoradas por defecto)
rustup run 1.100.1 cargo test -p muster -- --ignored --nocapture
```

## 17. Lo que esta auditoría no cubre

- El comportamiento interactivo real: no se ejecutó la app, así que nada de lo anterior afirma cómo se ve o se siente un flujo en pantalla.
- El resultado de la suite, de clippy y del empaquetado: no se ejecutaron.
- Los gráficos Kitty (`app/src/terminal/graphics.rs`, 729 líneas) y el parser de secuencias de escape más allá de sus constantes de límite: se leyó el contrato, no cada ruta de decodificación.
- `core/src/csv.rs`, `app/src/table.rs`, `app/src/document/media.rs` y `app/src/file_icons/data.rs` (generado): no revisados.
- La lógica interna de `core/src/pty/mod.rs` (2691 líneas) y de `app/src/terminal/session.rs` (3457 líneas) más allá de su estructura de hilos y generaciones.
- Una revisión de dependencias con herramientas externas (cargo-deny, cargo-vet) no se ejecutó; la conclusión sobre la cadena de suministro sale de leer los manifiestos y `scripts/audit-rust.mjs`.
