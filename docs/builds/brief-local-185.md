# Brief de la Tarea 185 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta (121).

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde la punta de `laptop/cadena-184`** (fb56692e). Trae Z3 y las Tareas 183, 183b y 184.
- Trabajá en una rama nueva: `laptop/tarea-185`.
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

**En la sesión 2 de D3, tres corridas terminaron sin veredicto por un error de infraestructura del oráculo:** "el comando no produjo /salida/oculto.xml (código 1)". Root guardó el stderr del contenedor en `ROOT_HOME/oraculos/<tarea>/registros/oculto-<n>.stderr` (`registrar_stderr`, en `src/oracle/mod.rs`). **Ese archivo quedó en el runtime de Colab, que ya se cerró.** La vuelta no lo trae.

**La causa probable está en el `tarea.toml` de esas tareas.** Su comando del oculto copia el repo, aplica `oculto/tests.diff` con `patch`, y termina con `|| exit 1` si el parche no entra. Es el único camino del comando que sale con 1 antes de `nextest`. Si el builder cambió las mismas líneas donde el parche agrega los tests ocultos, el parche no entra. **Sin el stderr, no se puede confirmar.**

**Tampoco se puede reproducir en la laptop:** la vuelta no trae el repo final del builder.

## La regla de seguridad

**El stderr del oráculo puede traer nombres y líneas de tests ocultos.** Por eso:
- en la vuelta, va dentro de una carpeta que se llama `oculto/`. Las reglas de lectura del planner y del orquestador ya dejan afuera toda carpeta `oculto/`;
- al importar, va a `ROOT_HOME`, que tiene modo 0700;
- **Root nunca imprime su contenido,** ni en la vuelta ni al importar.

**El diff del builder no trae tests ocultos:** es el trabajo del builder sobre el bootstrap. Igual, va dentro de la misma carpeta `oculto/` de la vuelta, para que una sola regla cubra todo.

## Archivos

| Punto | Podés tocar |
|---|---|
| 1, la vuelta trae los registros y el diff | `tools/colab/corre-runtime.py`, y sus tests en `src/colab_corre.rs` |
| 2, la importación los guarda | `src/colab_corre.rs` |

- Los dos puntos van en serie.
- **En `tools/colab/`, solo `corre-runtime.py`.** No toques `red-builder.sh`, `preparar-corre.sh` ni `preparar-runtime.sh`: son parte del aislamiento del builder.
- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **No toques:** `src/oracle/`, `src/corre/`, `src/observe/`, el resto de `src/`, el resto de `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- **Ninguna huella cambia.** **Sin cambio de esquema** de `Fila` ni de `Evento`. **Sin dependencias nuevas** en `Cargo.toml`.
- Si un arreglo necesita un archivo fuera de tu lista, detenete y escribilo en el informe.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan carpetas falsas y un `r00t` falso.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- **Codegraph.** En Colab, `codegraph` no está instalado. Buscá los llamadores con `grep -w <nombre>`, y anotá que no usaste `codegraph`.

## Tarea

La regla que manda: **la vuelta trae lo necesario para diagnosticar y reproducir la evaluación, sin que nada con tests ocultos salga de una carpeta `oculto/`.** Hacé un commit por punto. Cada punto empieza con su test en rojo.

### 1. La vuelta trae los registros y el diff

1. **`corre-runtime.py`, al armar la vuelta de una tarea,** suma:
   - **los registros nuevos:** los archivos `*.stderr` que aparecieron en `ROOT_HOME/oraculos/<tarea>/registros/` durante esa corrida. Los compara con la lista de antes de correr, como ya hace con los transcripts. Van en `oculto/registros/` de la vuelta;
   - **el diff del builder:** el cambio del repo final de la corrida contra su primer commit, el del bootstrap. Incluye los archivos nuevos sin commit, y excluye `target/`. Va en `oculto/repo.diff` de la vuelta.
2. **La carpeta del repo final** sale del id de la corrida, en la fila nueva de `runs.jsonl`: `HOME/.cache/root/corridas/<id>/repo`, con el `HOME` que recibe el `r00t` hijo.
3. **El diff se arma sin cambiar el repo:** en una copia temporal, o con comandos de solo lectura de git.
4. **Si no hay registros nuevos, o no hay repo,** la vuelta sale sin esa parte, y el estado lo anota. La corrida no falla por eso.
5. **La revisión de secretos de la vuelta** cubre también estos archivos.

**Tests en rojo primero, de Python, con carpetas falsas:**
- Unitario: con un `.stderr` nuevo en `registros/`, la vuelta lo trae en `oculto/registros/`. Hoy no lo trae.
- Unitario: un `.stderr` viejo, de antes de la corrida, no entra.
- Unitario: con un repo falso con un commit inicial y un cambio, la vuelta trae `oculto/repo.diff` con el cambio, sin `target/`.
- Unitario: un archivo nuevo sin commit entra en el diff.
- Unitario: el repo no cambia después de armar el diff.
- Unitario: sin repo, la vuelta sale igual, sin `oculto/repo.diff`.

### 2. La importación los guarda

1. **`colab importar --corre`** copia `oculto/registros/` y `oculto/repo.diff` a `ROOT_HOME/corridas-colab/<id de la corrida>/`, con modo 0700 en la carpeta.
2. **No los imprime.** La salida dice solo cuántos registros guardó, y si guardó el diff.
3. **Una vuelta vieja, sin `oculto/`,** se importa como hoy.
4. **El SHA de la vuelta** sigue cubriendo todo el tar, como hoy.

**Tests en rojo primero:**
- Unitario: una vuelta con `oculto/registros/` y `oculto/repo.diff` deja los dos en `ROOT_HOME/corridas-colab/<id>/`. Hoy no los deja.
- Unitario: la salida de la importación no trae el texto de un `.stderr` falso.
- Guarda: una vuelta sin `oculto/` se importa como hoy.

No corras la validez, `corre`, `calibrar` ni la pasada reales. Las corre el orquestador.

## Lo que verifica el orquestador

1. **La suite con podman** de `laptop/cadena-184` con esta tarea.
2. **`git diff fb56692e laptop/tarea-185 --stat`** toca solo `tools/colab/corre-runtime.py`, `src/colab_corre.rs` y el informe.
3. **En la primera sesión con Z4,** una vuelta trae `oculto/repo.diff`. El orquestador lo comprueba solo por el nombre del archivo y su tamaño.

## Reglas

- **Rojo primero.** Cada arreglo empieza con un test que muestra el defecto en rojo. El mensaje del commit lista los tests vistos en rojo y los que quedaron como guardas.
- **Commits.** Usá `git commit -- <rutas>`. No uses `git add -A` ni `--no-verify`.
- **Archivos prohibidos siempre.** No toques `GOAL.md`, `GOAL.hash`, `rubricas/`, `docs/borradores/` ni `.claude/plans/root.plan.md`. No toques nada de `~/.local/share/root/`.
- **Sin dinero.** No llames a ninguna API real, a Colab ni a un builder real.
- **Oráculo.** Ningún test ni salida lleva el contenido de un registro.
- **Claves.** Ninguna clave ni token va en una línea impresa, en un argumento ni en un archivo de la vuelta.
- **Borrados.** Todo borrado de archivos de Root pasa por `src/borrado.rs`.
- **Temporales.** Ningún test crea carpetas en `/tmp` del host.
- **Idioma.** Los documentos y los mensajes van en Español Técnico Simplificado: oraciones de 20 palabras o menos, una idea por oración, voz activa.

## Informe

Al terminar, escribí `docs/builds/informe-local-185.md` con estas secciones:

1. **Resultado de la suite**: la base y el final, con verdes, fallas e ignorados, con `ROOT_SIN_PODMAN=1`.
2. **Commits**: una tabla con punto, defecto, tests vistos en rojo y commit.
3. **Qué falló o quedó incompleto**: cada punto sin hacer o sin probar, con su motivo.
4. **La vuelta**: qué trae ahora, y dónde queda cada parte al importar.
5. **Tests que cambiaron de valor**, con su motivo.
6. **Llamadores revisados**: por cada firma cambiada, los de `grep -w`.
7. **Preguntas para el planner**: numeradas, con la decisión que tomó el organizador.
