# Brief de la Tarea 191 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 143.

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde 4024c892, en `claude/root-e7813e`.** Es la mezcla de la PR #12: Z8 más las Tareas 189 y 189b.
- Trabajá en una rama nueva: `laptop/tarea-191`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- Ningún otro builder corre a la vez.
- No uses `isolation: "worktree"` para tus subagentes.
- Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- La mezcla espera la orden del orquestador.
- Sonnet organiza y revisa. Haiku construye cada parte. Cada parte empieza con un test en rojo.
- **El builder arregla los defectos de Root que encuentra en esta tarea, por P121 a y P122 a.** Si un arreglo pide un archivo fuera de la tabla, se detiene y lo anota.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta de su worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de abajo. Un archivo fuera de la tabla frena el commit.
- **Temporales de subagentes.** Ningún subagente deja carpetas ni archivos fuera de su worktree, tampoco en `/tmp`.
- **Un commit por parte.** El formato de `informe.rs` va en un commit propio.

## Por qué

Root mide su validez sobre 13 pares de D4. Cada par es un repo con un bug real y su control. En Z8, Root encuentra el defecto en 4 de 13 pares. La vuelta 143 encontró tres defectos de Root que esconden hallazgos:
- **El juez no puede dar hallazgos en una tarea sin requisitos.** En un par, el juez marcó la línea exacta del bug. Root lo descartó con "R1 no existe".
- **`validar` mide contra la línea central del bloque.** En otro par, un mutante vivo cae dentro del bloque del bug, a 5 líneas del centro. No cuenta.
- **Root no guarda los reportes de cargo-mutants.** Tres causas de la vuelta 143 piden esos reportes, y hoy cada pregunta cuesta otra corrida.

## Qué construís

### Parte 1. El contrato en el veredicto con el oculto sin veredicto (Tarea 188)

- En `src/oracle/mod.rs`, cerca de la línea 876, la rama `Suite::SinVeredicto` de la suite oculta arma el veredicto con `sin_veredicto(...)`.
- Esa función usa `..Veredicto::default()`. Así se pierden `contrato`, `contrato_fallidos` e `inestables_contrato`.
- Copiá esos tres campos al veredicto de esa rama, como hace el camino normal.
- **El test:** el contrato con dos tests que pasan y la suite oculta con un junit sin tests. Hoy el veredicto trae 0 de 0. Después trae 2 de 2.
- **Las guardas:** el estado, los puntajes y la decisión de ese veredicto no cambian.

### Parte 2. El juez da hallazgos en una tarea sin requisitos (R6)

- En `src/oracle/juez.rs`, `procesar_hallazgo` (cerca de la línea 1379) descarta un hallazgo con `impacto` vacío, o con un id que no existe.
- **Con `cx.requisitos` vacío:** aceptá el hallazgo y dejá su `impacto` vacío. Un id inventado tampoco lo descarta: se borra del `impacto`.
- **El prompt:** la línea 61 dice "Un hallazgo exige impacto con ids de requisitos reales". Con la lista vacía, el prompt dice que la tarea no trae requisitos y que `impacto` va vacío.
- **Con requisitos, el prompt no cambia ni en un byte.** Toda tarea de calibración trae requisitos. Un test compara el prompt de una tarea con requisitos contra el texto de la base.
- **Revisá quién lee `impacto` de un hallazgo** en `informe.rs` y en las reglas de decisión. Un hallazgo con `impacto` vacío no puede disparar una regla que cite un requisito. Si una regla lo hace, anotalo y no la cambies.
- **Los tests:**
  - una tarea sin requisitos y un hallazgo con `impacto` vacío: el hallazgo llega a `hallazgos`;
  - una tarea sin requisitos y un hallazgo con `"R1"`: el hallazgo llega, con `impacto` vacío;
  - una tarea con requisitos y un hallazgo con `impacto` vacío: se descarta, como hoy.

### Parte 3. `validar` mide contra el rango del bloque (V1)

- En `src/oracle/validez.rs`, `DefectoReal` (cerca de la línea 1459) suma dos campos opcionales: `desde` y `hasta`. Sin ellos, valen `linea`.
- **Una sola función de distancia:** da 0 si la línea cae entre `desde` y `hasta`. Si no, da la distancia al borde más cercano.
- La usan `encuentra`, `descartado_cerca`, `en_evidencia` y `hallazgo_mas_cercano` (líneas 577 a 641). `TOLERANCIA_LINEAS` sigue en 3.
- **Un `defectos.toml` viejo da los mismos números que hoy.** Un test lo fija.
- **Los tests:**
  - un bloque de 535 a 544, con `linea` 539, y un hallazgo en 544: cuenta;
  - el mismo hallazgo sin `desde` ni `hasta`: no cuenta, como hoy;
  - con el rango, un hallazgo en 547 cuenta y uno en 548 no cuenta;
  - `desde` mayor que `hasta`, o `linea` fuera del rango: error con su motivo.

### Parte 4. `validar` reusa los veredictos guardados

- Hoy `validar` evalúa cada repo y guarda el veredicto en `casos/veredictos/`. Para medir un cambio de `validez.rs`, hay que evaluar todo de nuevo. Eso cuesta horas de podman.
- **Sumá una opción a `oraculo validar`:** `--reusar-veredictos`. Con ella, si `veredictos/<nombre>.json` existe, `Evaluaciones::veredicto` lo lee y no evalúa.
- Sin la opción, la conducta no cambia.
- Un veredicto ilegible da un error con su ruta. No evalúa en su lugar.
- **Los tests:** con la opción y un veredicto guardado, el evaluador falso no se llama. Sin la opción, se llama como hoy.

### Parte 5. La exactitud de orden sobre dimensiones comunes (L8)

- Hoy el orden compara el global de cada lado. El global promedia las dimensiones que aplican. Si un lado tiene Pruebas `no_aplica` y el otro no, los globales no son comparables.
- **Sumá una métrica a `Validez`:** `exactitud_orden_comun`. Compara el promedio de los puntajes con veredicto en los dos lados, con los mismos pesos del global.
- La métrica actual no cambia. La nueva sale en `validez.json` y en una línea del resumen, sin umbral.
- **El test:** un par con Pruebas 0,8 en el control y `no_aplica` en el bug, y lo demás igual. El orden actual da acierto. El orden común da empate, y un empate no es acierto.

### Parte 6. Root guarda los reportes de cargo-mutants (V2)

- Hoy el listado y el `outcomes.json` de cargo-mutants se leen en memoria y se pierden.
- **Guardalos** en la carpeta de evidencia del caso: `ROOT_HOME/evidencia/<tarea>/<hash>/mutacion/`. `historial.rs` ya arma esa carpeta.
- Guardá `listado.json` y un `outcomes-<n>.json` por corrida, en orden. La repetición con nextest es otra corrida.
- **No guardes `tests-fallidos.txt` ni los logs.** Traen nombres de test.
- Un error al guardar da un aviso. No cambia el puntaje ni el estado.
- **Ningún puntaje cambia.** Un test compara el veredicto con y sin la carpeta de evidencia.
- **Los tests:** un ejecutor falso con listado y reporte deja los dos archivos. Un ejecutor sin reporte deja solo el listado.

### Parte 7. Las tres preguntas de la 189b

1. En `src/oracle/informe.rs`, cerca de la línea 623, el filtro de `minimo_de_dimension` suma `&& p.no_aplica.is_none()`. El test: un puntaje `no_aplica` con `calibrada = true` y valor 0 no dispara la regla.
2. En `src/oracle/memo.rs`, el comentario de `salida_de_mutacion` dice que `correr_pedidos` repite con nextest una sola vez. Sin cambio de código.
3. `cargo fmt` sobre `src/oracle/informe.rs` solo, en un commit propio, después de la parte 7.1.

## Tabla de archivos

| Parte | Podés tocar |
|---|---|
| 1 | `src/oracle/mod.rs`, solo la rama `Suite::SinVeredicto` del oculto y sus tests |
| 2 | `src/oracle/juez.rs` |
| 3, 4, 5 | `src/oracle/validez.rs`; `src/lib.rs` y `src/cli.rs`, solo la opción de `validar` y el resumen |
| 6 | `src/oracle/mutacion.rs`, `src/oracle/historial.rs`; en `src/oracle/mod.rs`, solo el paso de la carpeta a la sonda |
| 7 | `src/oracle/informe.rs`, `src/oracle/memo.rs` |
| Informe | `docs/builds/informe-local-191.md` |

- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **No toques:** `src/oracle/calibra.rs`, `src/oracle/calibra/`, `src/oracle/eficiencia.rs`, `src/oracle/perfiles/`, el resto de `src/oracle/`, `src/corre/`, `src/observe/`, el resto de `src/`, `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- Antes de cambiar una firma, uní `codegraph callers <nombre>` con `grep -w <nombre>`. Corré `codegraph sync` antes.

## Invariantes

- **Ninguna huella de calibración cambia.** No subas `version_de_sondas`.
  - La parte 2 actúa solo sin requisitos.
  - Las partes 3, 4 y 5 son de `validar`, que la calibración no lee.
  - La parte 6 escribe archivos nuevos y no cambia puntajes.
  - Si una huella sube, detenete y anotalo.
- El esquema del veredicto no cambia. `defectos.toml` suma solo `desde` y `hasta`, opcionales. `validez.json` suma solo `exactitud_orden_comun`.
- **Sin dependencias nuevas.**

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a cargo-mutants real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan los ejecutores falsos de `src/oracle/`.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No leas `~/.cache/root-wt/`, `oculto/`, `con_tests/`, `junit/` ni archivos `.sellado*`.

## Informe

Al terminar, escribí `docs/builds/informe-local-191.md` con estas secciones:
1. **Commits,** con su parte.
2. **Rojo y verde** de cada test.
3. **Llamadores revisados** de cada firma cambiada, con `grep -w`.
4. **Quién lee `impacto`** (parte 2), con su archivo y línea.
5. **Suite:** el resultado de `tools/test-seguro.sh`.
6. **Qué quedó sin probar,** con su motivo.
7. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

Después, el orquestador congela Z9, agrega `desde` y `hasta` a los 13 `defectos.toml` y corre `validar`.
