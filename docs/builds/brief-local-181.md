# Brief de la Tarea 181 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta (114).

**Este brief vale con P136 b.** Con otra respuesta, el planner lo cambia o lo retira antes de lanzarlo.

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde 26429833, en `claude/root-e7813e`.** Es el congelado Z2.
- Trabajá en una rama nueva: `laptop/tarea-181`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- **Las Tareas 180 y 182 pueden correr a la vez, en otros runtimes.** No comparten archivos con esta.
- No uses `isolation: "worktree"` para tus subagentes.
- Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- La mezcla espera la orden del usuario.
- Sonnet organiza y revisa. Haiku construye cada parte. Una corrección empieza con un test en rojo.
- **El builder arregla los defectos de Root que encuentra en esta tarea, por P121 a y P122 a.** Si un arreglo pide un archivo fuera de la tabla, se detiene y lo anota.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta de su worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de abajo. Un archivo fuera de la tabla frena el commit.
- **Temporales de subagentes.** Ningún subagente deja carpetas ni archivos fuera de su worktree, tampoco en `/tmp`.

## Por qué

**En la sesión 1 de D3, cinco corridas sanas quedaron en `SinDecision` por una dimensión calibrada que no podía medir.** Las cinco pasaron el contrato y el oculto enteros.

1. **Eficiencia, en cuatro tareas de función nueva.** El motivo es "inicial: sin lista de tests; la compilación falló; sin binarios". `src/oracle/eficiencia.rs` compara el repo con su estado inicial, `bootstrap/` (`medir_los_dos_lados`). En una tarea de función nueva, el estado inicial no compila con los tests de la tarea, porque le falta lo que el builder tiene que hacer. Sin línea base, no hay nada que comparar.
2. **Pruebas, en una tarea.** El motivo es "ningún mutante cae dentro del cambio" (`src/oracle/mutacion.rs`, línea 1050). El cambio del builder no tiene código que `cargo-mutants` pueda mutar. Sin mutantes, no hay nada que medir.

**Las dos son ausencias estructurales, no fallas:** la tarea, o el cambio, no tiene qué medir. **El usuario eligió P136 b:** una ausencia estructural es "no aplica", y no frena la decisión. Una falla de verdad, como un plazo o un error de infraestructura, sigue siendo "sin veredicto", y sigue frenando.

## Archivos

| Punto | Podés tocar |
|---|---|
| 1, Eficiencia sin línea base | `src/oracle/eficiencia.rs` |
| 2, Pruebas sin mutantes | `src/oracle/mutacion.rs` |
| 3, el aviso | el archivo donde hoy se arma el `no_aplica` de cada dimensión. Si no es uno de los dos de arriba, detenete y anotalo |

- Los puntos 1 y 2 no comparten archivos. El punto 3 va al final.
- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **No toques:** `src/oracle/calibra.rs`, `src/oracle/calibra/`, `src/oracle/juez.rs`, `src/oracle/informe.rs`, el resto de `src/oracle/`, `src/corre/`, `src/observe/`, el resto de `src/`, `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- **Ninguna versión de sondas cambia, y ninguna huella cambia.** El motivo: en la calibración, una fila con la base sin veredicto y una fila `no_aplica` no cuentan. Las dos dan el mismo resultado de calibración. Un test lo guarda.
- **Sin cambio de esquema,** y **sin dependencias nuevas** en `Cargo.toml`.
- Si un arreglo necesita un archivo fuera de tu lista, detenete y escribilo en el informe.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan los ejecutores falsos de cada módulo.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- **Codegraph.** En Colab, `codegraph` no está instalado. Buscá los llamadores con `grep -w <nombre>`, y anotá que no usaste `codegraph`.

## Tarea

La regla que manda: **si la tarea o el cambio no tienen qué medir, la dimensión no aplica; si algo falló al medir, queda sin veredicto.** Hacé un commit por punto. Cada punto empieza con su test en rojo.

### 1. Eficiencia sin línea base

1. **Eficiencia no aplica** si se cumplen las dos condiciones:
   - el lado inicial no compila, y la salida de cargo trae `could not compile`, o un error de compilación `error[E`;
   - el lado del repo compila y da su lista de tests.
2. **El motivo de `no_aplica`:** "el estado inicial no compila con los tests de la tarea: no hay línea base".
3. **Si el lado inicial falla por otra causa,** como un plazo, una salida ilegible o un error del ejecutor, Eficiencia queda sin veredicto, como hoy.
4. **Si el lado del repo no compila,** queda como hoy.

**Tests en rojo primero, con ejecutores falsos:**
- Unitario: el lado inicial da `could not compile`, y el repo compila. Eficiencia da `no_aplica` con el motivo. Hoy da sin veredicto.
- Guarda: el lado inicial vence su plazo. Eficiencia sigue sin veredicto.
- Guarda: los dos lados compilan. Eficiencia mide como hoy.

### 2. Pruebas sin mutantes

1. **Pruebas no aplica** en dos casos:
   - ningún mutante cae dentro del cambio. El motivo: "el cambio no tiene código que mutar";
   - el listado de `cargo-mutants` no trae mutantes. El motivo: "el repo no tiene código que mutar".
2. **Si el listado no se puede leer,** Pruebas queda sin veredicto, como hoy.

**Tests en rojo primero:**
- Unitario: un listado con mutantes, ninguno dentro del cambio, da `no_aplica` con el motivo. Hoy da sin veredicto.
- Unitario: un listado vacío da `no_aplica`.
- Guarda: un listado ilegible sigue sin veredicto.
- Guarda: un listado con mutantes dentro del cambio mide como hoy.

### 3. El aviso

1. **Cada dimensión que no aplica por una de estas causas** deja un aviso en el veredicto: "<Dimensión> no aplica: <motivo>".
2. **Una dimensión `no_aplica` no frena la decisión,** por la regla que ya existe en `src/oracle/informe.rs`. Esta tarea no la cambia.

**Tests en rojo primero:**
- Unitario: con Eficiencia como en el punto 1, y el resto para `Listo`, la decisión es `Listo`, y el veredicto trae el aviso. Hoy es `SinDecision`.
- Guarda: la calibración de una fila con la base sin veredicto, y la de la misma fila con `no_aplica`, dan el mismo resultado.
- Guarda: las nueve huellas son las de Z2.

No corras la validez, `corre`, `calibrar` ni la pasada reales. Las corre el orquestador.

## Lo que verifica el orquestador

1. **La suite con podman** de la cadena de Z3.
2. **`git diff 26429833 laptop/tarea-181 --stat`** toca solo los archivos de la tabla y el informe.
3. **El estado con el binario de la cadena** calibra las mismas seis dimensiones que Z2.

## Reglas

- **Rojo primero.** Cada arreglo empieza con un test que muestra el defecto en rojo. El mensaje del commit lista los tests vistos en rojo y los que quedaron como guardas.
- **Commits.** Usá `git commit -- <rutas>`. No uses `git add -A` ni `--no-verify`.
- **Archivos prohibidos siempre.** No toques `GOAL.md`, `GOAL.hash`, `rubricas/`, `docs/borradores/` ni `.claude/plans/root.plan.md`. No toques nada de `~/.local/share/root/`.
- **Sin dinero.** No llames a ninguna API real, a Colab ni a un builder real.
- **Temporales.** Ningún test crea carpetas en `/tmp` del host.
- **Idioma.** Los documentos y los mensajes van en Español Técnico Simplificado: oraciones de 20 palabras o menos, una idea por oración, voz activa.

## Informe

Al terminar, escribí `docs/builds/informe-local-181.md` con estas secciones:

1. **Resultado de la suite**: la base y el final, con verdes, fallas e ignorados, con `ROOT_SIN_PODMAN=1`.
2. **Commits**: una tabla con punto, defecto, tests vistos en rojo y commit.
3. **Qué falló o quedó incompleto**: cada punto sin hacer o sin probar, con su motivo.
4. **No aplica y sin veredicto**: cada causa, y lo que da ahora, por dimensión.
5. **Tests que cambiaron de valor**, con su motivo.
6. **Llamadores revisados**: por cada firma cambiada, los de `grep -w`.
7. **Preguntas para el planner**: numeradas, con la decisión que tomó el organizador.
