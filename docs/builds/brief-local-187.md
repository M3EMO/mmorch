# Brief de la Tarea 187 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta (124).

**Esta tarea aplica P136 b,** que el usuario ya respondió: "b) No si es estructural". Una dimensión sin nada que medir pasa a `no_aplica`, con un aviso, y no frena la decisión.

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde `laptop/tarea-186` (c2bb7f02), en `local121`.** Es Z6 más la Tarea 186. Las dos tareas van juntas en la PR de Z7.
- Trabajá en una rama nueva: `laptop/tarea-187`.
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

**Pruebas frena la decisión cuando ningún mutante del cambio compila.**
- Pruebas corre `cargo-mutants` sobre el cambio del builder. `leer_viables`, en `src/oracle/mutacion.rs`, descarta cada mutante `Unviable`: el mutante no compila.
- Si la línea base pasa y todos los mutantes de la muestra son `Unviable`, `parsear_outcomes` da el motivo "sin mutantes para medir: ningún mutante es viable". Ese motivo hoy es sin veredicto.
- Pruebas está calibrada. Por P103 a, la corrida queda en `sin_decision`.
- En D3, una tarea dio eso en dos corridas, con dos builders distintos. El contrato y el oculto pasaron enteros. El cambio cae en código cuyos mutantes no compilan.
- **Es una ausencia estructural:** no hay un mutante que medir. Es el mismo caso que "el cambio no tiene código que mutar", que la Tarea 181 ya pasó a `no_aplica`.

## Archivos

| Punto | Podés tocar |
|---|---|
| 1, Pruebas sin mutantes que compilen | `src/oracle/mutacion.rs` y `src/oracle/mod.rs` |

- **En `src/oracle/mod.rs`, solo** `es_no_aplica`, `sumar_avisos_de_no_aplica` y tests nuevos.
- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **No toques:** `src/oracle/calibra.rs`, `src/oracle/calibra/`, `src/oracle/juez.rs`, `src/oracle/informe.rs`, `src/oracle/perfiles/`, el resto de `src/oracle/`, `src/corre/`, `src/observe/`, el resto de `src/`, `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- **Ninguna huella cambia.** **Sin cambio de esquema. Sin dependencias nuevas.**
- Si un arreglo necesita un archivo fuera de tu lista, detenete y escribilo en el informe.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan reportes de `cargo-mutants` falsos y el ejecutor falso de `src/oracle/mod.rs`.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- **Codegraph.** En Colab, `codegraph` no está instalado. Buscá los llamadores con `grep -w <nombre>`, y anotá que no usaste `codegraph`.

## Tarea

Hacé un commit. Empieza con su test en rojo.

### 1. Pruebas sin mutantes que compilen

1. **Una constante nueva en `src/oracle/mutacion.rs`,** junto a `MOTIVO_SIN_CODIGO_CAMBIO`: `MOTIVO_SIN_VIABLES`, con el texto "ningún mutante del cambio compila".
2. **`parsear_outcomes` usa esa constante** cuando la línea base pasa y la muestra no tiene mutantes viables. Hoy usa el texto "sin mutantes para medir: ningún mutante es viable".
3. **`es_no_aplica` y `sumar_avisos_de_no_aplica`,** en `src/oracle/mod.rs`, suman `MOTIVO_SIN_VIABLES`. El aviso sale con el formato de siempre: "Pruebas no aplica: ningún mutante del cambio compila".
4. **Lo demás sigue sin veredicto, como hoy:**
   - la línea base falla;
   - el reporte viene truncado, o no trae un mutante pedido;
   - un plazo, un error del ejecutor, o un resumen desconocido.
5. **Un mutante `Timeout` sigue contando como viable,** como hoy.

**Tests en rojo primero, con reportes falsos:**
- Unitario: un reporte con la línea base en `Success` y todos los mutantes del cambio en `Unviable` da `no_aplica` con `MOTIVO_SIN_VIABLES`. Hoy da sin veredicto.
- Unitario: con el ejecutor falso, ese caso da un veredicto con el aviso "Pruebas no aplica: ningún mutante del cambio compila", y Pruebas no frena la decisión.
- Guarda: la línea base en `Failure` sigue sin veredicto.
- Guarda: un mutante `Unviable` y uno `CaughtMutant` miden como hoy, con un viable.
- Guarda: un mutante `Unviable` y uno `Timeout` miden como hoy.
- Guarda: los motivos de la 181 siguen dando `no_aplica`.
- Guarda: las nueve huellas son las de Z6.
- Guarda: ningún test de calibración cambia de valor. Si uno cambia, detenete y anotalo.

No corras la validez, `corre`, `calibrar` ni la pasada reales. Las corre el orquestador.

## Lo que verifica el orquestador

1. **La suite con podman** de `laptop/tarea-187`.
2. **`git diff c2bb7f02 laptop/tarea-187 --stat`** toca solo `src/oracle/mutacion.rs`, `src/oracle/mod.rs` y el informe.
3. **El estado** con el binario nuevo calibra las mismas seis dimensiones que Z6.

## Reglas

- **Rojo primero.** El arreglo empieza con un test que muestra el defecto en rojo. El mensaje del commit lista los tests vistos en rojo y los que quedaron como guardas.
- **Commits.** Usá `git commit -- <rutas>`. No uses `git add -A` ni `--no-verify`.
- **Archivos prohibidos siempre.** No toques `GOAL.md`, `GOAL.hash`, `rubricas/`, `docs/borradores/` ni `.claude/plans/root.plan.md`. No toques nada de `~/.local/share/root/`.
- **Sin dinero.** No llames a ninguna API real, a Colab ni a un builder real.
- **Oráculo.** Ningún test ni salida lleva líneas de tests ocultos del dataset.
- **Borrados.** Todo borrado de archivos de Root pasa por `src/borrado.rs`.
- **Temporales.** Ningún test crea carpetas en `/tmp` del host.
- **Idioma.** Los documentos y los mensajes van en Español Técnico Simplificado: oraciones de 20 palabras o menos, una idea por oración, voz activa.

## Informe

Al terminar, escribí `docs/builds/informe-local-187.md` con estas secciones:

1. **Resultado de la suite**: la base y el final, con verdes, fallas e ignorados, con `ROOT_SIN_PODMAN=1`.
2. **Commits**: una tabla con punto, defecto, tests vistos en rojo y commit.
3. **Qué falló o quedó incompleto**: cada punto sin hacer o sin probar, con su motivo.
4. **Pruebas sin veredicto y no aplica**: qué da Root con cada forma del reporte.
5. **Tests que cambiaron de valor**, con su motivo.
6. **Llamadores revisados**: por cada firma cambiada, los de `grep -w`.
7. **Preguntas para el planner**: numeradas, con la decisión que tomó el organizador.
