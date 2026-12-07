# Brief de la Tarea 189 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 142.

**El planner indica la base antes de lanzarla.** Si la base no es Z7, el orquestador cambia la base y la rama en este brief.

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde 0ccea860, en `claude/root-e7813e`.** Es el congelado Z7.
- Trabajá en una rama nueva: `laptop/tarea-189`.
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

## Por qué

D4 mide si Root encuentra bugs reales sin builder. Sobre 13 pares, Root encontró el defecto en 3. Cuatro defectos de Root explican buena parte:

1. **Completitud deja todo sin decisión.** Las tareas de D4 no traen requisitos. `puntaje_completitud` da `None` con la lista vacía. La rama de Completitud en `evaluar_con` (`src/oracle/mod.rs`, cerca de la línea 1412) lo vuelve `sin_veredicto`. Así, el veredicto entero queda `sin_veredicto` y la decisión queda `sin_decision`.
2. **La base de la mutación falla.** `cargo mutants` corre la base con `cargo test`. En 4 pares, esa base falla aunque el contrato pasa con nextest. La sonda da "los tests del proyecto fallan sin mutaciones".
3. **Cargo corre sin alcance.** `eficiencia.rs` (líneas 381, 390, 399 y 477) y `mutacion.rs` (líneas 742 y 797) corren cargo sin `-p`, `--workspace` ni features. En un workspace con paquete raíz, cargo solo mira el paquete raíz. Un cambio en un miembro da "el cambio no tiene código que mutar".
4. **Falta un mutante pedido.** En chrono, la sonda da "el reporte no trae el mutante pedido". Los nombres de esos mutantes llevan `!`, `->`, `<` y `>`.

## Qué construís

### Parte 1: Completitud sin requisitos da `no_aplica`

- Si `tarea.requisito` está vacío, Completitud sale con `no_aplica = "la tarea no trae requisitos"`, sin valor y sin `sin_veredicto`.
- Si hay requisitos y ninguno tiene nivel medido, la conducta queda como hoy: `sin_veredicto` con "ningún requisito tiene nivel medido".
- Usá el mismo constructor de `no_aplica` que ya usa otra dimensión. No inventes uno nuevo.
- **Tests:** una tarea sin requisitos da `no_aplica`, y el veredicto puede llegar a `listo`. Una tarea con requisitos sin nivel sigue en `sin_veredicto`.

### Parte 2: la base de la mutación con nextest

- Si la base con `cargo test` da `Failure`, la sonda repite la corrida una vez con `--test-tool nextest`.
- Esa repetición excluye los tests que fallaron en el contrato de esta misma evaluación, con un filtro `-E 'not (test(=a) | test(=b))'`. Reusá el armado de filtros que ya existe en `src/oracle/mod.rs`.
- Usá el perfil y el archivo de config de nextest que ya usa `eficiencia.rs`.
- Si la repetición también falla, el motivo queda como hoy, con la cola "también con nextest".
- Si la base con `cargo test` pasa, el comando queda igual que hoy, byte por byte.
- **Antes de construir,** verificá que la sonda de mutación recibe la lista de tests rojos del contrato. Si no la recibe y pasarla pide un archivo fuera de la tabla, detenete y anotalo.
- **Tests,** con el ejecutor falso:
  - una base que falla con `cargo test` y pasa con nextest da un valor;
  - el filtro excluye los tests rojos del contrato;
  - una base que pasa con `cargo test` no corre nextest;
  - una base que falla en las dos da el motivo con la cola.

### Parte 3: la tabla `[alcance]` de `tarea.toml`

- `tarea.toml` acepta una tabla opcional:

  ```toml
  [alcance]
  paquetes = ["clap_complete"]
  features = ["unstable-dynamic"]
  todas_las_features = false
  ```

- **La validación,** al cargar la tarea:
  - un paquete cumple `^[A-Za-z0-9_-]+$`;
  - una feature cumple `^[A-Za-z0-9_/+-]+$`;
  - `todas_las_features` en verdadero con `features` no vacío es un error;
  - un error de validación da un error de carga claro, nunca un comando armado.
- **Dónde se usa:**
  - los cuatro comandos de nextest de `eficiencia.rs` suman `-p <paquete>` por paquete, y `--features <lista>` o `--all-features`;
  - el listado y la corrida de `cargo mutants` en `mutacion.rs` suman `--package <paquete>` por paquete, y `--features <lista>` o `--all-features`;
  - la repetición con nextest de la parte 2 suma lo mismo.
- **Sin la tabla,** cada comando queda igual que hoy, byte por byte.
- **No toques** `calibra/sonda_lastre.rs`: es una sonda de calibración.
- cargo-mutants 27.1.0 está en la imagen, según `imagenes/oraculo-rust/Containerfile`. Verificá con su documentación que acepta `--package`, `--features`, `--all-features` y `--test-tool nextest`. Citá la fuente en el informe.
- **Tests:** con la tabla, cada comando lleva el alcance. Sin la tabla, cada comando es igual al de hoy. Un paquete o una feature inválidos dan error de carga.

### Parte 4: el mutante pedido que falta

1. Escribí un test en rojo con nombres de mutantes como los de chrono: `src/x.rs:389:8: delete ! in f` y `src/x.rs:10:5: replace g -> Option<T> with None`.
2. Buscá la causa en el armado de `-F` (`filtro_de`, `escapar_regex`, `comilla_shell`) o en la lectura del reporte (`primer_faltante`, `leer_viables`).
3. Arreglala en `mutacion.rs`.
4. Si la causa está en cargo-mutants y no en Root, detenete y anotala con la evidencia.

## Archivos

| Parte | Podés tocar |
|---|---|
| 1, Completitud sin requisitos | `src/oracle/mod.rs`, solo la rama de Completitud en `evaluar_con` y sus tests |
| 2, la base con nextest | `src/oracle/mutacion.rs`; en `src/oracle/mod.rs`, solo el paso de los tests rojos del contrato a la sonda |
| 3, `[alcance]` | `src/oracle/tarea.rs`, `src/oracle/eficiencia.rs`, `src/oracle/mutacion.rs` |
| 4, el mutante pedido | `src/oracle/mutacion.rs` |

- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **No toques:** `src/oracle/calibra.rs`, `src/oracle/calibra/`, `src/oracle/juez.rs`, `src/oracle/informe.rs`, `src/oracle/validez.rs`, `src/oracle/perfiles/`, el resto de `src/oracle/`, `src/corre/`, `src/observe/`, el resto de `src/`, `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- **Ninguna huella cambia.** No subas `version_de_sondas`. Cada cambio de conducta pide una condición nueva: la tabla `[alcance]`, una base que falla o una tarea sin requisitos. Ninguna tarea de calibración cumple esas condiciones.
- **El esquema de `tarea.toml` suma solo la tabla `[alcance]`, opcional.** El esquema del veredicto no cambia. **Sin dependencias nuevas.**
- Antes de cambiar una firma, uní `codegraph callers <nombre>` con `grep -w <nombre>`. Corré `codegraph sync` antes.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan los ejecutores falsos de `src/oracle/`.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No leas `~/.cache/root-wt/`, `oculto/`, `con_tests/`, `junit/` ni archivos `.sellado*`.

## Informe

Al terminar, escribí `docs/builds/informe-local-189.md` con estas secciones:
1. **Tests:** cuáles agregaste, y el resultado de la suite.
2. **Por parte:** qué cambió, en qué funciones, y la condición que lo activa.
3. **La parte 4:** la causa encontrada, con la evidencia.
4. **La fuente de cargo-mutants,** para cada flag nuevo.
5. **Tests de otros archivos** que editaste.
6. **Qué quedó sin probar,** con su motivo.
7. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

El orquestador congela, arma las 13 tareas con `[alcance]` y corre `validar`.
