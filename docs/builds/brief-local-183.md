# Brief de la Tarea 183 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta (118).

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde 8a27a0f8, en `claude/root-e7813e`.** Es la mezcla de la PR #7 y el congelado Z3.
- Trabajá en una rama nueva: `laptop/tarea-183`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- Ningún otro builder corre a la vez.
- No uses `isolation: "worktree"` para tus subagentes.
- Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- La mezcla espera la orden del usuario.
- Sonnet organiza y revisa. Haiku construye cada parte. Una corrección empieza con un test en rojo.
- **El builder arregla los defectos de Root que encuentra en esta tarea, por P121 a y P122 a.** Si un arreglo pide un archivo fuera de la tabla, se detiene y lo anota.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta de su worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de abajo. Un archivo fuera de la tabla frena el commit.
- **Temporales de subagentes.** Ningún subagente deja carpetas ni archivos fuera de su worktree, tampoco en `/tmp`.

## Por qué

**En D3, toda tarea cuyo `bootstrap/` no trae `Cargo.lock` da `SinDecision` por Eficiencia.** Son 14 tareas: todas las de bytes, heapless y ron. El motivo es "inicial: sin lista de tests; la compilación falló; sin binarios".

**La causa, medida por el orquestador con Z3:**
1. **El lado inicial de Eficiencia es `bootstrap/`** (`src/oracle/mod.rs`, cerca de las líneas 924 a 938). El lado del repo es `repo_copia`. Los dos usan el mismo caché de dependencias, armado desde el `Cargo.lock` de `repo_copia`.
2. **El bootstrap de esas tareas no trae `Cargo.lock`:** su `.gitignore` lo ignora. La fase de descarga genera el lock solo en la copia del repo.
3. **El ejecutor monta `/repo` en solo lectura.** Sin lock, cargo quiere escribir `/repo/Cargo.lock`, y falla con "Read-only file system".
4. **Con `/repo` escribible y el mismo caché,** el mismo bootstrap da su lista de tests: 441 tests, todos verdes.
5. **La detección de la 181** no ve este error, porque no es un error de compilación. Por eso no sale `MOTIVO_SIN_LINEA_BASE`.

**La misma causa toca la línea base de Seguridad.** `previos::linea_base` corre `cargo audit` sobre el mismo `bootstrap/`, con un ejecutor propio (`src/oracle/mod.rs`, cerca de las líneas 897 a 914). Sin `Cargo.lock`, `cargo_audit` da sin veredicto: "falta Cargo.lock: cargo audit no tiene qué revisar". La base de `cargo audit` queda vacía. **Así, un aviso de RustSec que ya estaba en el bootstrap podría contar como nuevo en el repo,** y Seguridad bloquea.

## El diseño

**Root prepara un estado inicial con lock, una vez por evaluación, y lo usan los dos lados iniciales: Eficiencia y la línea base de Seguridad.**

1. **Si `bootstrap/` trae `Cargo.lock`,** nada cambia: el estado inicial es `bootstrap/`, como hoy.
2. **Si no lo trae,** Root copia `bootstrap/` a una carpeta propia bajo `home/tmp/`, sin `target/` ni `.git/`. Si `repo_copia` trae `Cargo.lock`, lo pone en la copia como semilla.
3. **Root corre un comando, una vez, con un ejecutor de herramientas sobre esa copia,** y el mismo caché:
   `mkdir -p /tmp/w && cp -a /repo/. /tmp/w/ && cd /tmp/w && cargo metadata --offline --format-version 1 > /dev/null && cp Cargo.lock /salida/Cargo.lock`
   - `--offline` usa solo el caché: no hay red.
   - La semilla conserva las versiones del repo. Cargo solo saca lo que el bootstrap no usa, y suma lo que le falta si está en el caché.
   - Todo se escribe en `/tmp/w` y en `/salida`. Nada se escribe en `/repo`.
4. **Si el comando da `Cargo.lock`,** Root lo copia a la carpeta del estado inicial. Esa carpeta es la que montan los dos ejecutores iniciales. Con un lock que cuadra, cargo no necesita escribirlo.
5. **Si el comando falla,** porque el bootstrap no resuelve con ese caché, el estado inicial queda sin lock:
   - Eficiencia da `no_aplica` con `MOTIVO_SIN_LINEA_BASE`, por P136 b;
   - la línea base de Seguridad queda como hoy, incompleta.

**Por qué este diseño:**
- **No cambia los comandos de medición** de Eficiencia ni de `cargo audit`, ni cómo se monta `/repo`. Cambia solo la carpeta que reciben los dos ejecutores iniciales.
- **Usa el ejecutor que ya existe,** en Colab con bwrap y en la laptop con podman.
- **Un arreglo en los comandos de medición,** por ejemplo copiar `/repo` en cada corrida, tocaría también el lado del repo, y la medición que se calibró.

**Las calibraciones no cambian.** Las tres tareas de S2 traen `Cargo.lock` en su bootstrap: su camino no cambia. Ninguna versión de sondas cambia, y ninguna huella cambia.

## Archivos

| Punto | Podés tocar |
|---|---|
| 1, el estado inicial con lock | un módulo nuevo `src/oracle/inicial.rs`, y `src/oracle/mod.rs` para declararlo |
| 2, los dos lados iniciales usan el estado inicial | `src/oracle/mod.rs` |
| 3, sin lock posible | `src/oracle/mod.rs`, y `src/oracle/eficiencia.rs` solo si hace falta una función para el motivo |

- Los tres puntos van en serie.
- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **No toques:** `src/oracle/perfiles/`, `src/oracle/previos.rs`, `src/oracle/calibra.rs`, `src/oracle/calibra/`, `src/oracle/juez.rs`, `src/oracle/informe.rs`, `src/oracle/mutacion.rs`, el resto de `src/oracle/`, `src/corre/`, `src/observe/`, el resto de `src/`, `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- **No cambies los comandos de medición** de Eficiencia ni de `cargo audit`, ni las opciones de montaje del ejecutor.
- **Sin cambio de esquema,** y **sin dependencias nuevas** en `Cargo.toml`.
- Si un arreglo necesita un archivo fuera de tu lista, detenete y escribilo en el informe.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan el `EjecutorHerramienta` falso que ya existe en `src/oracle/mod.rs`.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- **Codegraph.** En Colab, `codegraph` no está instalado. Buscá los llamadores con `grep -w <nombre>`, y anotá que no usaste `codegraph`.

## Tarea

La regla que manda: **el estado inicial que mide Root trae un `Cargo.lock` que cuadra con el caché, sin escribir nunca en `/repo`; y si no puede traerlo, Eficiencia no aplica.** Hacé un commit por punto. Cada punto empieza con su test en rojo.

### 1. El estado inicial con lock

1. **Una función de `src/oracle/inicial.rs`** recibe `bootstrap/`, `repo_copia`, la carpeta de temporales y un ejecutor de herramientas. Devuelve la carpeta del estado inicial, o el motivo por el que no tiene lock.
2. **Con `Cargo.lock` en `bootstrap/`,** devuelve `bootstrap/`, sin copiar ni ejecutar nada.
3. **Sin `Cargo.lock`:** copia, siembra con el lock del repo si existe, corre el comando de arriba, y copia el lock que deja en `/salida`.
4. **Sin `Cargo.toml` en `bootstrap/`,** devuelve `bootstrap/`, como hoy.
5. **La copia se borra** al terminar la evaluación, con `src/borrado.rs`, como los otros temporales de `home/tmp/`.

**Tests en rojo primero, con el ejecutor falso:**
- Unitario: con un bootstrap sin lock y un repo con lock, la función devuelve una carpeta con `Cargo.lock`, y el ejecutor recibió un comando con `--offline` y `/tmp/w`. Hoy la función no existe.
- Unitario: el comando no escribe en `/repo`: no contiene `> /repo` ni `cp` hacia `/repo`.
- Unitario: con un bootstrap con lock, devuelve `bootstrap/`, y el ejecutor no recibe ningún comando.
- Unitario: con un ejecutor que falla, devuelve el motivo, y no una carpeta con lock.

### 2. Los dos lados iniciales usan el estado inicial

1. **`evaluar_con` prepara el estado inicial una vez,** antes de la línea base de Seguridad.
2. **La línea base de Seguridad** (`previos::linea_base`) y **el lado inicial de Eficiencia** reciben esa carpeta en su `Preparada`, en lugar de `bootstrap/`.
3. **`previos::linea_base` sigue recibiendo la ruta de `bootstrap/`** como argumento para su clave de caché, como hoy. Solo cambia la carpeta que monta su ejecutor. Si la clave necesita el lock nuevo, detenete y anotalo.

**Test de regresión en rojo primero, sin podman:**
- Unitario: una tarea Rust con un `bootstrap/` sin `Cargo.lock` y un repo con `Cargo.lock`. El ejecutor falso da una lista de tests solo si la carpeta montada trae `Cargo.lock`, y si no, da "failed to write /repo/Cargo.lock: Read-only file system". Eficiencia mide los dos lados, y no queda sin veredicto. Hoy queda sin veredicto con "inicial: sin lista de tests".
- Unitario: con la misma tarea, el ejecutor de la línea base de Seguridad monta una carpeta con `Cargo.lock`.
- Guarda: con un bootstrap con lock, las dos `Preparada` reciben `bootstrap/`, como hoy.

### 3. Sin lock posible

1. **Si la función del punto 1 devuelve un motivo,** el lado inicial de Eficiencia no corre, y Eficiencia da `no_aplica` con `MOTIVO_SIN_LINEA_BASE`. El aviso de la 181b, "Eficiencia no aplica: …", sale igual.
2. **La línea base de Seguridad** corre como hoy, sobre `bootstrap/`.

**Tests en rojo primero:**
- Unitario: con un ejecutor que falla al generar el lock, Eficiencia da `no_aplica` con `MOTIVO_SIN_LINEA_BASE`, y el veredicto trae el aviso. Hoy da sin veredicto.
- Guarda: las nueve huellas son las de Z3.

No corras la validez, `corre`, `calibrar` ni la pasada reales. Las corre el orquestador.

## Lo que verifica el orquestador

1. **La suite con podman** de `laptop/tarea-183`.
2. **`git diff 8a27a0f8 laptop/tarea-183 --stat`** toca solo los archivos de la tabla y el informe.
3. **La reproducción local con podman,** como la midió: `oraculo evaluar` con el binario nuevo, sobre la tarea de ron de la sesión 2. Lo esperado es Eficiencia con valor, no sin veredicto. Y la línea base de Seguridad completa.
4. **El estado** con el binario nuevo calibra las mismas seis dimensiones que Z3.

## Reglas

- **Rojo primero.** Cada arreglo empieza con un test que muestra el defecto en rojo. El mensaje del commit lista los tests vistos en rojo y los que quedaron como guardas.
- **Commits.** Usá `git commit -- <rutas>`. Un archivo nuevo necesita `git add <ruta>` antes. No uses `git add -A` ni `--no-verify`.
- **Archivos prohibidos siempre.** No toques `GOAL.md`, `GOAL.hash`, `rubricas/`, `docs/borradores/` ni `.claude/plans/root.plan.md`. No toques nada de `~/.local/share/root/`.
- **Sin dinero.** No llames a ninguna API real, a Colab ni a un builder real.
- **Oráculo.** Ningún test ni salida lleva nombres de tests del dataset.
- **Borrados.** Todo borrado de archivos de Root pasa por `src/borrado.rs`.
- **Temporales.** Ningún test crea carpetas en `/tmp` del host.
- **Idioma.** Los documentos y los mensajes van en Español Técnico Simplificado: oraciones de 20 palabras o menos, una idea por oración, voz activa.

## Informe

Al terminar, escribí `docs/builds/informe-local-183.md` con estas secciones:

1. **Resultado de la suite**: la base y el final, con verdes, fallas e ignorados, con `ROOT_SIN_PODMAN=1`.
2. **Commits**: una tabla con punto, defecto, tests vistos en rojo y commit.
3. **Qué falló o quedó incompleto**: cada punto sin hacer o sin probar, con su motivo.
4. **El estado inicial**: qué carpeta recibe cada ejecutor inicial, con lock en el bootstrap, sin lock, y sin lock posible.
5. **Tests que cambiaron de valor**, con su motivo.
6. **Llamadores revisados**: por cada firma cambiada, los de `grep -w`.
7. **Preguntas para el planner**: numeradas, con la decisión que tomó el organizador.
