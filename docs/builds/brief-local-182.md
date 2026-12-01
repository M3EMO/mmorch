# Brief de la Tarea 182 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta (114).

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde 26429833, en `claude/root-e7813e`.** Es el congelado Z2.
- Trabajá en una rama nueva: `laptop/tarea-182`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- **Las Tareas 180 y 181 pueden correr a la vez, en otros runtimes.** No comparten archivos con esta.
- No uses `isolation: "worktree"` para tus subagentes.
- Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- La mezcla espera la orden del usuario.
- Sonnet organiza y revisa. Haiku construye cada parte. Una corrección empieza con un test en rojo.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta de su worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de abajo. Un archivo fuera de la tabla frena el commit.
- **Temporales de subagentes.** Ningún subagente deja carpetas ni archivos fuera de su worktree, tampoco en `/tmp`.

## Por qué

1. **`colab importar --corre` imprime el gasto con dos decimales** (`src/lib.rs`, línea 860: `{:.2}`). Una llamada del informe cuesta 0,0013 USD, y sale como 0,00. El análisis de D3 copia ese número.
2. **El test `entrega_podman_correr_que_muere_tras_mucha_salida_cita_su_ultima_linea`, de `tests/entrega.rs`, es inestable.** Falló una vez en la suite de la cadena 179c, y pasó 3 de 3 solo y 52 de 52 con su archivo. Falla con la suite entera, cuando la máquina está cargada. Frena el hook de pre-commit sin motivo.

## Archivos

| Punto | Podés tocar |
|---|---|
| 1, el gasto con cuatro decimales | `src/lib.rs` |
| 2, el test inestable | `tests/entrega.rs` |

- Los dos puntos no comparten archivos.
- **En `tests/entrega.rs`, solo ese test.** No cambies el código de producción de Entrega.
- **No toques:** `src/oracle/`, `src/corre/`, `src/observe/`, `src/colab_corre.rs`, el resto de `src/`, `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- **Ninguna huella cambia.** **Sin dependencias nuevas** en `Cargo.toml`.
- Si un arreglo necesita un archivo fuera de tu lista, detenete y escribilo en el informe.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits.
- **El test del punto 2 usa podman.** Con `ROOT_SIN_PODMAN=1` se salta. No lo corras con podman: lo corre el orquestador.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- **Codegraph.** En Colab, `codegraph` no está instalado. Buscá con `grep -rn`, y anotá que no usaste `codegraph`.

## Tarea

Hacé un commit por punto.

### 1. El gasto con cuatro decimales

1. **La línea `gasto:` de `colab importar --corre`** imprime cuatro decimales: `{:.4}`.
2. **La salida JSON** no cambia: ya trae el número entero.

**Test en rojo primero:** un resumen con 0,0013 USD imprime `gasto: 0.0013 USD`. Hoy imprime `gasto: 0.00 USD`. Si la impresión no tiene un punto de prueba, sacala a una función pura que arme la línea, en el mismo archivo.

### 2. El test inestable

1. **Leé el test y encontrá qué depende del tiempo:** un plazo fijo, una espera corta, o una carrera con la salida del proceso.
2. **Cambiá solo eso,** para que el test espere un evento o un plazo más largo, y no un instante.
3. **Lo que el test prueba no cambia:** el hallazgo cita la última línea de un proceso que muere después de mucha salida.
4. **Anotá en el informe** qué dependía del tiempo, y por qué el cambio lo saca.

**No hay test en rojo para el punto 2:** es un arreglo de un test inestable. El orquestador lo corre 20 veces con la suite cargada.

## Lo que verifica el orquestador

1. **La suite con podman** de la cadena de Z3.
2. **El test del punto 2, 20 veces,** mientras corre la suite entera en paralelo. Lo esperado es 20 de 20.
3. **`git diff 26429833 laptop/tarea-182 --stat`** toca solo `src/lib.rs`, `tests/entrega.rs` y el informe.

## Reglas

- **Rojo primero** en el punto 1. El mensaje del commit lista los tests vistos en rojo.
- **Commits.** Usá `git commit -- <rutas>`. No uses `git add -A` ni `--no-verify`.
- **Archivos prohibidos siempre.** No toques `GOAL.md`, `GOAL.hash`, `rubricas/`, `docs/borradores/` ni `.claude/plans/root.plan.md`. No toques nada de `~/.local/share/root/`.
- **Sin dinero.** No llames a ninguna API real, a Colab ni a un builder real.
- **Temporales.** Ningún test crea carpetas en `/tmp` del host.
- **Idioma.** Los documentos y los mensajes van en Español Técnico Simplificado: oraciones de 20 palabras o menos, una idea por oración, voz activa.

## Informe

Al terminar, escribí `docs/builds/informe-local-182.md` con estas secciones:

1. **Resultado de la suite**: la base y el final, con verdes, fallas e ignorados, con `ROOT_SIN_PODMAN=1`.
2. **Commits**: una tabla con punto, defecto, tests vistos en rojo y commit.
3. **Qué falló o quedó incompleto**: cada punto sin hacer o sin probar, con su motivo.
4. **El test inestable**: qué dependía del tiempo, y qué cambió.
5. **Preguntas para el planner**: numeradas, con la decisión que tomó el organizador.
