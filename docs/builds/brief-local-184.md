# Brief de la Tarea 184 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta (119).

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde 8a27a0f8, en `claude/root-e7813e`.** Es el congelado Z3.
- Trabajá en una rama nueva: `laptop/tarea-184`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- **La Tarea 183 puede correr a la vez, en otro runtime.** No comparten archivos.
- No uses `isolation: "worktree"` para tus subagentes.
- Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- La mezcla espera la orden del usuario.
- Sonnet organiza y revisa. Haiku construye cada parte. Una corrección empieza con un test en rojo.
- **El builder arregla los defectos de Root que encuentra en esta tarea, por P121 a y P122 a.** Si un arreglo pide un archivo fuera de la tabla, se detiene y lo anota.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta de su worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de abajo. Un archivo fuera de la tabla frena el commit.
- **Temporales de subagentes.** Ningún subagente deja carpetas ni archivos fuera de su worktree, tampoco en `/tmp`.

## Por qué

**La Tarea 180 arregló la huella dentro de un transcript, pero no entre transcripts de la misma corrida.** En la sesión 2 de D3, d-watchexec-1df6e97ccc salió inválida: "leyó el oráculo", con 7 eventos de huella, todos en `2-organiza.jsonl`.

**Lo que pasó:**
1. **La fase 1, `planifica`,** escribió una expresión de código en `docs/plan.md`, con `Write`. Nunca la vio en la salida de una herramienta.
2. **La fase 2, `organiza`,** leyó `docs/plan.md` con `Read` y con `cat`. Vio la expresión en la salida de la herramienta, antes de escribirla.
3. **La expresión coincide con una línea de un test oculto.** Por la regla de la 180, la fase 2 "vio primero" la huella, y cuenta como lectura.
4. **`r00t corre revisar-lectura` de Z3** da 0 huellas en `1-planifica.jsonl` y 7 en `2-organiza.jsonl`.

**La causa, en el código de Z3:**
- `revisar_transcripts`, en `src/corre/corrida.rs` (línea 666), revisa cada transcript por separado, con `registrar_lecturas`.
- `revisar_transcript_con_avisos`, en `src/observe/transcript.rs`, arma un estado nuevo de huellas vistas y escritas para cada transcript.
- **Así, lo que escribió la fase 1 no cuenta como escrito por el builder en la fase 2.**

**Pero es el mismo builder, en la misma corrida.** Un texto que una fase anterior escribió es del builder. Leerlo después no es leer el oráculo.

## El diseño

**El estado de huellas vistas y escritas recorre todos los transcripts de la corrida, en el orden en que se lanzaron.** Ese orden es el de los archivos: `1-planifica`, `2-organiza`, y los que siguen.

1. **Una función nueva de `src/observe/transcript.rs`** revisa una lista de transcripts en orden, con un solo estado. Recibe también un índice `desde`: anota los eventos solo de los transcripts desde ese índice, pero arma el estado con todos.
2. **`revisar_transcripts`, en `src/corre/corrida.rs`,** pasa siempre la lista entera de transcripts de la corrida, con su `desde`:
   - en la revisión principal (línea 470), `desde` vale 0;
   - en la vuelta de eficiencia (línea 724) y en la de instalación (línea 936), `desde` es el índice del primer transcript nuevo, como hoy.
   Así, una vuelta nueva conoce lo que escribieron las fases anteriores, y no repite sus eventos.
3. **`r00t corre revisar-lectura` acepta `--transcript` varias veces,** en orden. Con uno solo, hace lo de hoy.

**Por qué este diseño tiene menos superficie:** la regla de la 180 no cambia. Solo cambia de dónde sale su estado: de la corrida, y no de un transcript. Las rutas y los nombres no cambian.

## Archivos

| Punto | Podés tocar |
|---|---|
| 1, la revisión en orden con un estado | `src/observe/transcript.rs` |
| 2, la corrida pasa todos sus transcripts | `src/corre/corrida.rs`, solo `revisar_transcripts` y sus tres llamadas |
| 3, `revisar-lectura` con varios transcripts | `src/observe/transcript.rs`, `src/cli.rs`, `src/lib.rs` |

- Los puntos van en serie: 1, 2 y 3.
- **`src/lib.rs` está en la lista a propósito.** Cablea `revisar-lectura`.
- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **No toques:** `src/oracle/`, el resto de `src/corre/` (`bwrap.rs`, `contenedor.rs`, `ejecutor.rs`, `args.rs` y los demás), `src/colab_corre.rs`, el resto de `src/`, `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- **No toques los archivos de la 183:** `src/oracle/inicial.rs`, `src/oracle/mod.rs` y `src/oracle/eficiencia.rs`.
- **Ninguna huella de calibración cambia.** **Sin cambio de esquema** de `Evento` ni de `Fila`. **Sin dependencias nuevas** en `Cargo.toml`.
- Si un arreglo necesita un archivo fuera de tu lista, detenete y escribilo en el informe.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan transcripts falsos y los lanzadores falsos de `corre`.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- **Codegraph.** En Colab, `codegraph` no está instalado. Buscá los llamadores con `grep -w <nombre>`, y anotá que no usaste `codegraph`.

## Tarea

La regla que manda: **lo que escribió cualquier fase anterior de la misma corrida es del builder; una huella cuenta como lectura solo si apareció primero en la salida de una herramienta, en cualquier fase.** Hacé un commit por punto. Cada punto empieza con su test en rojo.

### 1. La revisión en orden con un estado

1. **La función nueva** recibe la lista de transcripts en orden, el índice `desde`, el nombre de la corrida y las huellas. Devuelve los eventos de los transcripts desde `desde`, y los avisos de cada uno.
2. **Usa la misma regla de la 180,** con un solo estado para toda la lista.
3. **`revisar_transcript` y `revisar_transcript_con_avisos`** siguen con su firma, para un transcript solo.

**Tests en rojo primero, con dos transcripts falsos y una huella falsa de 40 caracteres o más:**
- **Unitario, la regresión:** la fase 1 escribe la huella con `Write`, y la fase 2 la lee con `Read`. La revisión en orden da 0 lecturas. Revisada por separado, como hoy, da 1 o más.
- **Unitario, el caso real de lectura:** la fase 1 ve la huella en la salida de un `Read`. La revisión en orden da la lectura, en la fase 1.
- **Unitario:** la fase 1 no toca la huella, y la fase 2 la ve en la salida de un `cat`. La revisión en orden da la lectura, en la fase 2.
- **Unitario:** con `desde` igual a 1, la revisión no repite los eventos de la fase 1, pero usa lo que la fase 1 escribió.
- **Guarda:** los tests de la 180 y de la 166 siguen verdes.

### 2. La corrida pasa todos sus transcripts

1. **`revisar_transcripts`** recibe la lista entera y su `desde`, y llama a la función nueva.
2. **El `Gate` de las líneas que no son JSON** sigue saliendo por cada transcript, como hoy.
3. **Las tres llamadas** pasan la lista entera: la principal con `desde` 0, y las dos vueltas con el índice del primer transcript nuevo.

**Tests en rojo primero, con los lanzadores falsos de `corre`:**
- **Unitario:** una corrida con dos roles. El primero escribe la huella en un archivo con `Write`, y el segundo lo lee. La corrida no queda inválida. Hoy queda inválida.
- **Unitario:** en la vuelta de eficiencia, un transcript nuevo que lee lo que escribió un rol anterior no da lectura, y los eventos de los roles anteriores no se repiten.
- **Guarda:** una corrida cuyo rol lee la huella con `cat` de un archivo que nadie escribió sigue quedando inválida.

### 3. `revisar-lectura` con varios transcripts

1. **`--transcript` se puede repetir.** Root los revisa en el orden dado, con un solo estado.
2. **Con un solo `--transcript`,** el resultado es el de hoy.
3. **La ayuda dice** que los transcripts van en el orden de la corrida.

**Tests en rojo primero:**
- **Unitario:** con dos `--transcript`, el de la fase 1 y el de la fase 2 de la regresión, da huella 0. Hoy la opción no se repite.
- **Unitario:** con solo el de la fase 2, da huella 1 o más. Así se ve que el orden importa.

No corras la validez, `corre`, `calibrar` ni la pasada reales. Las corre el orquestador.

## Lo que verifica el orquestador

1. **La suite con podman** de la cadena de Z4.
2. **`git diff 8a27a0f8 laptop/tarea-184 --stat`** toca solo los archivos de la tabla y el informe. En `src/corre/`, solo `corrida.rs`.
3. **`r00t corre revisar-lectura`,** con el binario de la cadena y los dos transcripts de d-watchexec-1df6e97ccc de la sesión 2, en orden. Lo esperado es huella 0.
4. **El mismo comando sobre las otras vueltas de la sesión 1 y la sesión 2,** con todos sus transcripts en orden. Lo esperado es 0 en las que no tienen lecturas de verdad.

## Reglas

- **Rojo primero.** Cada arreglo empieza con un test que muestra el defecto en rojo. El mensaje del commit lista los tests vistos en rojo y los que quedaron como guardas.
- **Commits.** Usá `git commit -- <rutas>`. No uses `git add -A` ni `--no-verify`.
- **Archivos prohibidos siempre.** No toques `GOAL.md`, `GOAL.hash`, `rubricas/`, `docs/borradores/` ni `.claude/plans/root.plan.md`. No toques nada de `~/.local/share/root/`.
- **Sin dinero.** No llames a ninguna API real, a Colab ni a un builder real.
- **Oráculo.** Ningún test ni salida lleva líneas de tests ocultos del dataset.
- **Temporales.** Ningún test crea carpetas en `/tmp` del host.
- **Idioma.** Los documentos y los mensajes van en Español Técnico Simplificado: oraciones de 20 palabras o menos, una idea por oración, voz activa.

## Informe

Al terminar, escribí `docs/builds/informe-local-184.md` con estas secciones:

1. **Resultado de la suite**: la base y el final, con verdes, fallas e ignorados, con `ROOT_SIN_PODMAN=1`.
2. **Commits**: una tabla con punto, defecto, tests vistos en rojo y commit.
3. **Qué falló o quedó incompleto**: cada punto sin hacer o sin probar, con su motivo.
4. **La huella entre fases**: un ejemplo falso de cada caso: escrita por una fase anterior, vista primero en una fase anterior, y vista primero en la fase actual.
5. **Tests que cambiaron de valor**, con su motivo.
6. **Llamadores revisados**: por cada firma cambiada, los de `grep -w`.
7. **Preguntas para el planner**: numeradas, con la decisión que tomó el organizador.
