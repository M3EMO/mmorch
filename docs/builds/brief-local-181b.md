# Brief de la Tarea 181b para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vueltas (114) y (115). Completa la Tarea 181, por P136 b.

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde la punta de `laptop/tarea-181`** (6cdf4828). Trae Z2 (26429833) y los puntos 1 y 2 de la 181.
- Trabajá en una rama nueva: `laptop/tarea-181b`.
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

**El usuario eligió P136 b:** una dimensión calibrada que no tiene qué medir en una tarea pasa a `no_aplica`, con un aviso, y no frena la decisión. Una falla de verdad sigue siendo sin veredicto, y sigue frenando.

**La 181 hizo los puntos 1 y 2:** Eficiencia y Pruebas ya dan motivos propios para sus ausencias estructurales:
- `eficiencia::MOTIVO_SIN_LINEA_BASE`: el estado inicial no compila con los tests de la tarea;
- `mutacion::MOTIVO_SIN_CODIGO_REPO`: el listado de `cargo-mutants` no trae mutantes;
- `mutacion::MOTIVO_SIN_CODIGO_CAMBIO`: ningún mutante cae dentro del cambio.

**Pero ningún puntaje pasa todavía a `no_aplica`.** Esa decisión vive en `src/oracle/mod.rs`, que la tabla de la 181 no nombraba. El builder se detuvo, como pedía el brief. El error fue del planner.

## Archivos

| Punto | Podés tocar |
|---|---|
| 1, los motivos de `no_aplica` | `src/oracle/mod.rs` |
| 2, Eficiencia | `src/oracle/mod.rs` |
| 3, Pruebas | `src/oracle/mod.rs` |
| 4, el aviso | `src/oracle/mod.rs` |
| 5, el nombre de un test viejo | `tests/mutacion.rs` |

- Los puntos 1 a 4 comparten archivo, y van en serie. El punto 5 va al final.
- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **No toques:** `src/oracle/eficiencia.rs` y `src/oracle/mutacion.rs`, que ya cambió la 181; `src/oracle/calibra.rs`, `src/oracle/calibra/`, `src/oracle/juez.rs`, `src/oracle/informe.rs`, el resto de `src/oracle/`, `src/corre/`, `src/observe/`, el resto de `src/`, `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- **No cambies la conducta de los motivos que ya están en `es_no_aplica`,** ni la de `MOTIVO_SIN_ESTADO_INICIAL`. Esta tarea solo suma los tres motivos nuevos.
- **Ninguna versión de sondas cambia, y ninguna huella cambia.** En la calibración, una fila con la base sin veredicto y una fila `no_aplica` no cuentan. Las dos dan el mismo resultado.
- **Sin cambio de esquema,** y **sin dependencias nuevas** en `Cargo.toml`.
- Si un arreglo necesita un archivo fuera de tu lista, detenete y escribilo en el informe.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan los ejecutores y las sondas falsas que ya existen.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- **Codegraph.** En Colab, `codegraph` no está instalado. Buscá los llamadores con `grep -w <nombre>`, y anotá que no usaste `codegraph`.

## Tarea

La regla que manda: **una ausencia estructural da `no_aplica` con un aviso, y no frena; una falla al medir sigue dando sin veredicto, y frena.** Hacé un commit por punto. Cada punto empieza con su test en rojo.

### 1. Los motivos de `no_aplica`

1. **`es_no_aplica`** (cerca de la línea 2246) suma los tres motivos: `eficiencia::MOTIVO_SIN_LINEA_BASE`, `mutacion::MOTIVO_SIN_CODIGO_REPO` y `mutacion::MOTIVO_SIN_CODIGO_CAMBIO`.
2. **Los otros motivos de la lista quedan igual.**

**Test en rojo primero:** `es_no_aplica` da verdadero para los tres motivos. Hoy da falso.

### 2. Eficiencia

1. **En la medición automática de `puntaje_de_eficiencia`** (cerca de la línea 2051): si todas las medidas traen `MOTIVO_SIN_LINEA_BASE` como motivo, el puntaje es `puntaje_no_aplica` con ese motivo. Hoy es `sin_veredicto_puntaje`.
2. **Si alguna medida tiene valor,** o trae otro motivo, el puntaje queda como hoy.
3. **Con `[eficiencia]` en la tarea,** el banco decide como hoy.

**Tests en rojo primero:**
- Unitario: con las cuatro medidas con `MOTIVO_SIN_LINEA_BASE`, Eficiencia da `no_aplica` con ese motivo. Hoy da sin veredicto.
- Guarda: con una medida que vence su plazo, Eficiencia sigue sin veredicto.
- Guarda: con medidas que tienen valor, Eficiencia mide como hoy.

### 3. Pruebas

1. **`juntar_partes`** (cerca de la línea 1776) ya usa `es_no_aplica` en la rama de las sondas. Con el punto 1, una sonda de Pruebas con `MOTIVO_SIN_CODIGO_REPO` o `MOTIVO_SIN_CODIGO_CAMBIO` debería dar `no_aplica`. **Probalo con un test.**
2. **Si no da `no_aplica`,** por ejemplo porque `MOTIVO_SIN_CODIGO_CAMBIO` llega como un `sin_veredicto` de la sonda y no como un motivo, arreglalo en `mod.rs`, sin tocar `mutacion.rs`. Si hace falta `mutacion.rs`, detenete y anotalo.
3. **Una sonda de Pruebas con un listado ilegible** sigue sin veredicto.

**Tests en rojo primero:**
- Unitario: una sonda de Pruebas con `MOTIVO_SIN_CODIGO_CAMBIO` da un puntaje `no_aplica`. Si ya pasa por el punto 1, queda como guarda, y el informe lo dice.
- Unitario: lo mismo con `MOTIVO_SIN_CODIGO_REPO`.
- Guarda: una sonda con un listado ilegible sigue sin veredicto.

### 4. El aviso

1. **Por cada dimensión que da `no_aplica` por uno de los tres motivos nuevos,** el veredicto suma un aviso: "<Dimensión> no aplica: <motivo>".
2. **Los otros `no_aplica`,** como el de Entrega, no suman aviso. Quedan como hoy.
3. **El aviso no se repite** si el veredicto se arma dos veces.

**Tests en rojo primero:**
- Unitario: con Eficiencia como en el punto 2, y el resto para `Listo`, la decisión es `Listo`, y el veredicto trae "Eficiencia no aplica: …". Hoy la decisión es `SinDecision`.
- Unitario: lo mismo con Pruebas y `MOTIVO_SIN_CODIGO_CAMBIO`.
- Guarda: Entrega `no_aplica` no suma aviso.
- Guarda: una fila de calibración con la base sin veredicto y la misma fila con `no_aplica` dan la misma `Version`. Si el test no puede armar esas filas desde `mod.rs` con funciones públicas, anotalo en el informe, y el orquestador lo prueba con el estado.
- Guarda: las nueve huellas son las de Z2.

### 5. El nombre de un test viejo

1. **En `tests/mutacion.rs`,** el test `mutacion_real_sin_mutantes_da_sin_mutantes_para_medir` ya pide el motivo nuevo. Su nombre dice el viejo. Cambialo a `mutacion_real_sin_mutantes_no_tiene_codigo_que_mutar`.
2. **Su contenido no cambia.**

No corras la validez, `corre`, `calibrar` ni la pasada reales. Las corre el orquestador.

## Lo que verifica el orquestador

1. **La suite con podman** de `laptop/cadena-182`, con esta tarea mezclada.
2. **`git diff laptop/tarea-181 laptop/tarea-181b --stat`** toca solo `src/oracle/mod.rs`, `tests/mutacion.rs` y el informe.
3. **El estado** con el binario de la cadena calibra las mismas seis dimensiones que Z2.

## Reglas

- **Rojo primero.** Cada arreglo empieza con un test que muestra el defecto en rojo. El mensaje del commit lista los tests vistos en rojo y los que quedaron como guardas.
- **Commits.** Usá `git commit -- <rutas>`. No uses `git add -A` ni `--no-verify`.
- **Archivos prohibidos siempre.** No toques `GOAL.md`, `GOAL.hash`, `rubricas/`, `docs/borradores/` ni `.claude/plans/root.plan.md`. No toques nada de `~/.local/share/root/`.
- **Sin dinero.** No llames a ninguna API real, a Colab ni a un builder real.
- **Temporales.** Ningún test crea carpetas en `/tmp` del host.
- **Idioma.** Los documentos y los mensajes van en Español Técnico Simplificado: oraciones de 20 palabras o menos, una idea por oración, voz activa.

## Informe

Al terminar, escribí `docs/builds/informe-local-181b.md` con estas secciones:

1. **Resultado de la suite**: la base y el final, con verdes, fallas e ignorados, con `ROOT_SIN_PODMAN=1`.
2. **Commits**: una tabla con punto, defecto, tests vistos en rojo y commit.
3. **Qué falló o quedó incompleto**: cada punto sin hacer o sin probar, con su motivo.
4. **No aplica y sin veredicto**: cada motivo de Eficiencia y de Pruebas, y lo que da ahora.
5. **Tests que cambiaron de valor o de nombre**, con su motivo.
6. **Llamadores revisados**: por cada firma cambiada, los de `grep -w`.
7. **Preguntas para el planner**: numeradas, con la decisión que tomó el organizador.
