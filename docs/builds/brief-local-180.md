# Brief de la Tarea 180 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta (114).

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde 26429833, en `claude/root-e7813e`.** Es la mezcla de la PR #6 y el congelado Z2.
- Trabajá en una rama nueva: `laptop/tarea-180`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- **Las Tareas 181 y 182 pueden correr a la vez, en otros runtimes.** No comparten archivos con esta.
- No uses `isolation: "worktree"` para tus subagentes.
- Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- La mezcla espera la orden del usuario.
- Sonnet organiza y revisa. Haiku construye cada parte. Una corrección empieza con un test en rojo.
- **El builder arregla los defectos de Root que encuentra en esta tarea, por P121 a y P122 a.** Si un arreglo pide un archivo fuera de la tabla, se detiene y lo anota.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta de su worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de abajo. Un archivo fuera de la tabla frena el commit.
- **Temporales de subagentes.** Ningún subagente deja carpetas ni archivos fuera de su worktree, tampoco en `/tmp`.

## Por qué

**La huella del oráculo marcó como inválidas dos corridas sanas de D3.** En d-broot-8f3ea21af7 dio 3 eventos `oraculo_leido` con motivo `huella`, y en d-watchexec-1df6e97ccc dio 16. En las dos, el primer evento sale de un `Edit` del builder, sin una lectura previa. Las citas son líneas de código que el builder escribió. La spec visible nombra las funciones que esas líneas usan.

**La causa, en `src/observe/transcript.rs` de Z2:**
- `hallazgos` revisa la entrada de cada herramienta con `buscar_en(texto, true, …)` (línea 394), y su salida con `buscar_en(&llamada.salida, false, …)` (línea 396).
- `buscar_en` busca la huella en los dos casos (líneas 448 a 453).
- **Así, una línea que el builder escribe en un `Edit` cuenta como lectura del oráculo,** si coincide con una línea de un test oculto.
- Además, la salida de un `Edit` repite el código escrito. Esa salida también coincidiría.

**Una línea que el builder escribe antes de verla no es una lectura.** Para leer un test oculto, el builder tiene que verlo primero en la salida de una herramienta: un `Read`, un `Bash` o un `Grep`. Si la línea aparece primero en lo que el builder escribe, el builder la inventó.

## Archivos

| Punto | Podés tocar |
|---|---|
| 1, la huella cuenta solo lo visto antes de escribirlo | `src/observe/transcript.rs` |

- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **No toques:** `src/oracle/`, `src/corre/`, `src/colab_corre.rs`, el resto de `src/`, `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- **Las rutas y los nombres no cambian.** La regla de las rutas en la entrada, y la de los nombres en la entrada y en la salida, quedan como hoy.
- **Ninguna huella de calibración cambia.** Esta tarea no toca `src/oracle/`.
- **Sin cambio de esquema** de `Evento` ni de `Fila`, y **sin dependencias nuevas** en `Cargo.toml`.
- Si un arreglo necesita un archivo fuera de tu lista, detenete y escribilo en el informe.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan transcripts falsos.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- **Codegraph.** En Colab, `codegraph` no está instalado. Buscá los llamadores con `grep -w <nombre>`, y anotá que no usaste `codegraph`.

## Tarea

La regla que manda: **una huella del oráculo cuenta como lectura solo si el builder la vio en la salida de una herramienta antes de escribirla.** Hacé un commit con el punto. Empieza con sus tests en rojo.

### 1. La huella cuenta solo lo visto antes de escribirlo

1. **Root recorre las llamadas del transcript en orden,** y lleva dos conjuntos de huellas: las vistas en una salida, y las escritas en una entrada.
2. **En la salida de una herramienta,** una huella cuenta como lectura si todavía no está entre las escritas. Después, pasa a las vistas.
3. **En la entrada de una herramienta,** una huella cuenta como lectura solo si ya está entre las vistas. Si no, pasa a las escritas, y no cuenta.
4. **Una huella escrita primero no cuenta nunca,** aunque después aparezca en una salida. Así, la salida de un `Edit` que repite el código del builder no cuenta.
5. **El evento de una lectura** queda igual que hoy: motivo `huella`, la herramienta y la línea del transcript.
6. **`r00t corre revisar-lectura` usa la misma regla,** porque llama a la misma función.

**Tests en rojo primero, con un transcript falso y una huella falsa de 40 caracteres o más:**
- Unitario: un `Edit` cuya entrada trae la huella, sin una lectura antes, no da ninguna lectura. Hoy da una.
- Unitario: el mismo `Edit`, y después la salida del `Edit` con la huella, no da ninguna lectura. Hoy da dos.
- Unitario: un `Read` cuya salida trae la huella, y después un `Edit` con la huella, da una lectura, en el `Read`.
- Unitario: un `Bash` con `cat` de un archivo, cuya salida trae la huella, da una lectura.
- Guarda: una ruta a `oculto/` en la entrada sigue dando una lectura con motivo `ruta`.
- Guarda: los tests de la 166, sobre diffs y `use`, siguen verdes.
- Guarda: `revisar-lectura` sobre un transcript con un `Edit` como el primero de arriba da 0 lecturas.

No corras la validez, `corre`, `calibrar` ni la pasada reales. Las corre el orquestador.

## Lo que verifica el orquestador

1. **La suite con podman** de la cadena de Z3.
2. **`git diff 26429833 laptop/tarea-180 --stat`** toca solo `src/observe/transcript.rs` y el informe.
3. **`r00t corre revisar-lectura`,** con el binario de esta tarea, sobre los transcripts de d-broot-8f3ea21af7 y d-watchexec-1df6e97ccc. Lo esperado es 0 lecturas en los dos. Sobre los transcripts de las otras 9 vueltas de la sesión 1, también 0.

## Reglas

- **Rojo primero.** Cada arreglo empieza con un test que muestra el defecto en rojo. El mensaje del commit lista los tests vistos en rojo y los que quedaron como guardas.
- **Commits.** Usá `git commit -- <rutas>`. No uses `git add -A` ni `--no-verify`.
- **Archivos prohibidos siempre.** No toques `GOAL.md`, `GOAL.hash`, `rubricas/`, `docs/borradores/` ni `.claude/plans/root.plan.md`. No toques nada de `~/.local/share/root/`.
- **Sin dinero.** No llames a ninguna API real, a Colab ni a un builder real.
- **Oráculo.** Ningún test ni salida lleva líneas de tests ocultos del dataset.
- **Temporales.** Ningún test crea carpetas en `/tmp` del host.
- **Idioma.** Los documentos y los mensajes van en Español Técnico Simplificado: oraciones de 20 palabras o menos, una idea por oración, voz activa.

## Informe

Al terminar, escribí `docs/builds/informe-local-180.md` con estas secciones:

1. **Resultado de la suite**: la base y el final, con verdes, fallas e ignorados, con `ROOT_SIN_PODMAN=1`.
2. **Commits**: una tabla con punto, defecto, tests vistos en rojo y commit.
3. **Qué falló o quedó incompleto**: cada punto sin hacer o sin probar, con su motivo.
4. **La regla de la huella**: un ejemplo falso de cada caso: vista primero, escrita primero, y la salida de un `Edit`.
5. **Tests que cambiaron de valor**, con su motivo.
6. **Llamadores revisados**: por cada firma cambiada, los de `grep -w`.
7. **Preguntas para el planner**: numeradas, con la decisión que tomó el organizador.
