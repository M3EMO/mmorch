# Brief de la Tarea 186 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta (123).

**El punto 2 vale con P140 a.** Con otra respuesta, el planner lo cambia antes de lanzarlo. El punto 1 vale en cualquier caso.

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde 1b6c3839, en `claude/root-e7813e`.** Es la mezcla de la PR #10 y el congelado Z6.
- Trabajá en una rama nueva: `laptop/tarea-186`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- Ningún otro builder corre a la vez.
- No uses `isolation: "worktree"` para tus subagentes.
- Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- La mezcla espera la orden del orquestador.
- Sonnet organiza y revisa. Haiku construye cada parte. Una corrección empieza con un test en rojo.
- **El builder arregla los defectos de Root que encuentra en esta tarea, por P121 a y P122 a.** Si un arreglo pide un archivo fuera de la tabla, se detiene y lo anota.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta de su worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de abajo. Un archivo fuera de la tabla frena el commit.
- **Temporales de subagentes.** Ningún subagente deja carpetas ni archivos fuera de su worktree, tampoco en `/tmp`.

## Por qué

**1. `repo.diff` nunca llega en la vuelta.** `diff_del_repo`, en `tools/colab/corre-runtime.py`, pasa `:(exclude)target` y `:(exclude,glob)**/target/**` a `git add -A` (líneas 282 y 283). Si `target` está en `.gitignore`, como en casi todo repo de Rust, git sale con 1: "paths are ignored by one of your .gitignore files". La función da `None`, y la vuelta sale sin el diff.

**2. Root aborta la evaluación entera cuando los tests ocultos no entran en el repo del builder.**
- El comando del oculto de las tareas del dataset aplica `oculto/tests.diff` con `patch`, y termina con `|| exit 1`, sin escribir nada.
- En Rust, los tests ocultos viven muchas veces en el mismo archivo que el código. Si el builder cambió ese archivo, el parche no entra. El builder hizo su trabajo, y Root no puede medir el oculto.
- Hoy Root da un error de infraestructura (`sin_junit`, en `src/oracle/mod.rs`), y la corrida queda sin veredicto, sin ninguna dimensión.
- **El orquestador cambia el comando de las tareas,** en una tarea de minería aparte: un 3-way contra la versión base del archivo, y, si choca, una línea fija en stderr y el código 3. **Esta tarea hace que Root entienda ese código.**

**Por P140 a, una corrida cuyo oculto no entra queda sin etiqueta:** Root decide con el resto de la evidencia, como en producción, donde no hay tests ocultos. La corrida no cuenta para la medición de D3.

## Archivos

| Punto | Podés tocar |
|---|---|
| 1, el diff del repo con `target` ignorado | `tools/colab/corre-runtime.py`, y sus tests en `src/colab_corre.rs` |
| 2, el oculto que no entra | `src/oracle/mod.rs` |

- Los dos puntos no comparten archivos.
- **En `tools/colab/`, solo `corre-runtime.py`.** No toques `red-builder.sh`, `preparar-corre.sh` ni `preparar-runtime.sh`.
- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **No toques:** `src/oracle/calibra.rs`, `src/oracle/calibra/`, `src/oracle/juez.rs`, `src/oracle/informe.rs`, `src/oracle/perfiles/`, el resto de `src/oracle/`, `src/corre/`, `src/observe/`, el resto de `src/`, el resto de `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- **Ninguna huella cambia.** **Sin cambio de esquema:** la marca va en `Veredicto.avisos`. **Sin dependencias nuevas.**
- Si un arreglo necesita un archivo fuera de tu lista, detenete y escribilo en el informe.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan el ejecutor falso de `src/oracle/mod.rs` y repos falsos.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- **Codegraph.** En Colab, `codegraph` no está instalado. Buscá los llamadores con `grep -w <nombre>`, y anotá que no usaste `codegraph`.

## Tarea

Hacé un commit por punto. Cada punto empieza con su test en rojo.

### 1. El diff del repo con `target` ignorado

1. **`git add -A` va sin las exclusiones de `target` en la ruta.**
2. **`target/` va en `info/exclude` del `GIT_DIR` temporal,** como `/target/` y `target/`. El runtime crea `info/` y escribe ese archivo. Nada viene del `.git` del builder.
3. **Las protecciones de la 185b no cambian:** el `GIT_DIR` temporal, la configuración mínima, las opciones de cada comando y los topes.

**Tests en rojo primero, con repos falsos:**
- Unitario: un repo con `target` en `.gitignore`, un archivo cambiado y un `target/` con archivos da un diff con el cambio y sin `target/`. Hoy da `None`.
- Unitario: un repo sin `.gitignore` y con `target/` tampoco mete `target/` en el diff.
- Guarda: los tres tests de la 185b sobre fsmonitor, filtros y diff externo siguen verdes, y no se saltan.

### 2. El oculto que no entra

1. **Una constante nueva:** el texto fijo que el comando del oculto escribe en stderr cuando los tests ocultos chocan con el cambio del builder: `root: los tests ocultos no entran en el repo del builder`. Y el código de salida: 3.
2. **Si el comando del oculto sale con 3, sin junit, y su stderr trae esa línea,** Root no da un error de infraestructura. La suite oculta queda sin etiqueta:
   - la evaluación sigue con el resto: el contrato, las sondas y el juez;
   - el oculto queda con 0 de 0, sin fallados;
   - el veredicto suma el aviso: "oculto sin etiqueta: los tests ocultos no entran en el repo del builder".
3. **Cualquier otro código sin junit** sigue siendo un error de infraestructura, como hoy, con su stderr en `registros/`.
4. **La regla de decisión no cambia:** sin tests ocultos, la decisión sale del resto de la evidencia, como en producción.

**Tests en rojo primero, con el ejecutor falso:**
- Unitario: el comando del oculto sale con 3, sin junit, con la línea en stderr. El veredicto tiene estado y puntajes, el oculto da 0 de 0, y el aviso está. Hoy el veredicto sale sin veredicto, sin puntajes.
- Unitario: con código 3 y sin la línea, sigue siendo un error de infraestructura.
- Unitario: con código 1 y la línea, sigue siendo un error de infraestructura.
- Guarda: con junit, todo queda como hoy.
- Guarda: las nueve huellas son las de Z6.

No corras la validez, `corre`, `calibrar` ni la pasada reales. Las corre el orquestador.

## Lo que verifica el orquestador

1. **La suite con podman** de `laptop/tarea-186`.
2. **`git diff 1b6c3839 laptop/tarea-186 --stat`** toca solo `tools/colab/corre-runtime.py`, `src/colab_corre.rs`, `src/oracle/mod.rs` y el informe.
3. **El estado** con el binario nuevo calibra las mismas seis dimensiones que Z6.
4. **En la primera sesión con este binario,** una vuelta trae `oculto/repo.diff`, solo por el nombre y el tamaño.

## Reglas

- **Rojo primero.** Cada arreglo empieza con un test que muestra el defecto en rojo. El mensaje del commit lista los tests vistos en rojo y los que quedaron como guardas.
- **Commits.** Usá `git commit -- <rutas>`. No uses `git add -A` ni `--no-verify`.
- **Archivos prohibidos siempre.** No toques `GOAL.md`, `GOAL.hash`, `rubricas/`, `docs/borradores/` ni `.claude/plans/root.plan.md`. No toques nada de `~/.local/share/root/`.
- **Sin dinero.** No llames a ninguna API real, a Colab ni a un builder real.
- **Oráculo.** Ningún test ni salida lleva líneas de tests ocultos del dataset.
- **Borrados.** Todo borrado de archivos de Root pasa por `src/borrado.rs`.
- **Temporales.** Ningún test crea carpetas en `/tmp` del host.
- **Idioma.** Los documentos y los mensajes van en Español Técnico Simplificado: oraciones de 20 palabras o menos, una idea por oración, voz activa.

## Informe

Al terminar, escribí `docs/builds/informe-local-186.md` con estas secciones:

1. **Resultado de la suite**: la base y el final, con verdes, fallas e ignorados, con `ROOT_SIN_PODMAN=1`.
2. **Commits**: una tabla con punto, defecto, tests vistos en rojo y commit.
3. **Qué falló o quedó incompleto**: cada punto sin hacer o sin probar, con su motivo.
4. **El oculto sin etiqueta**: qué da Root con cada código de salida, con y sin la línea.
5. **Tests que cambiaron de valor**, con su motivo.
6. **Llamadores revisados**: por cada firma cambiada, los de `grep -w`.
7. **Preguntas para el planner**: numeradas, con la decisión que tomó el organizador.
