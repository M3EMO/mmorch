# Brief de la Tarea 197 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 150.

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.
`r00t corre --tarea <t> --config <c>` lanza un builder sobre el repo de una tarea, lo evalúa y escribe una fila en `runs.jsonl`.

## Base, rama y roles

- **Arrancá desde Z14 = `2e53dcbc`, en `claude/root-e7813e`.** Z14 trae las Tareas 190 a 196b.
- Trabajá en una rama nueva: `laptop/tarea-197`.
- **Esta tarea tiene prioridad 1.** La medición del criterio 2 (B3 contra G28 de Graft) espera su mezcla.
- **La Tarea 192 puede construirse a la vez.** La 192 toca `mutacion.rs` y `eficiencia.rs`. Esta tarea no toca ninguno de los dos.
- Sonnet organiza y revisa. Haiku construye cada parte. Cada parte empieza con un test en rojo.
- **Un commit por parte,** con `git commit -- <rutas>`. Construí las partes en orden.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- No uses `isolation: "worktree"` para tus subagentes. Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta del worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de archivos.
- Ningún subagente deja carpetas ni archivos fuera del worktree, tampoco en `/tmp`.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- La mezcla espera la orden del orquestador.

## Por qué

**Defecto 1: el builder puede mover Eficiencia desde `Cargo.toml`.**
- `src/oracle/eficiencia.rs` mide cada lado en su propio `/repo`. El lado inicial usa el `Cargo.toml` de `bootstrap/`. El lado del repo usa el `Cargo.toml` del builder.
- `tiempo_compilacion` y `tamano_binario` salen de `cargo build --release`. Usan el `[profile.release]` de cada lado. `tiempo_tests` y `memoria_pico` usan `[profile.dev]` y `[profile.test]`.
- La guarda de la Tarea 190 (`src/oracle/guarda_config.rs`) vigila `package.build`, `package.autotests`, `lib.harness` y `harness` de `[[test]]` y `[[bench]]`. No vigila `[profile]`.
- **El caso real, B3.** La primera evaluación de cada fila marcó regresión de compilación, con razón de 7,8 a 8,2. La vuelta de eficiencia (Tarea 116) le pasó esos números al builder.
- En la vuelta, el builder sumó `[profile.release]` con `opt-level = 0`. La razón bajó a cerca de 2,8, y Eficiencia subió de cerca de 0,11 a cerca de 0,35.
- `bootstrap/Cargo.toml` de `graft-lector-planes` no tiene `[profile]`. Las tres filas de B3 lo agregaron en la vuelta.
- Un `[profile]` también cambia cómo corren los tests: `overflow-checks`, `debug-assertions` y `panic` cambian conductas que la suite mide. Por eso entra en la guarda y no en un arreglo propio de Eficiencia.

**Defecto 2: `r00t track comparar` mezcla versiones de Root.**
- `comparar_en` (`src/track/mod.rs`) filtra por tarea y config. No mira `commit_binario`.
- En `graft-lector-planes`, `ecc-sonnet` suma una fila válida de Z12 a las tres de Z13b. Da `n = 4`, y la salida no lo muestra.

## Qué construís

### Parte 1. La guarda vigila `[profile]`

En `src/oracle/guarda_config.rs`:
1. **Cada perfil de `[profile]` de `Cargo.toml` es una clave vigilada.** La etiqueta es `profile.<nombre>`, por ejemplo `profile.release`.
   - El valor es la tabla entera del perfil. Incluye sus subtablas: `package.*` y `build-override`.
   - Un perfil agregado, borrado o con otra tabla da un cambio, como cualquier clave vigilada.
   - La comparación es de `toml::Value`. Un cambio de formato o de comentario no da cambio.
2. **El comentario de cabecera del módulo** nombra `[profile]` entre las claves vigiladas.
3. **Tests.**
   - `bootstrap/` sin `[profile]`, y el repo con `[profile.release]` y `opt-level = 0`. Da un hallazgo con cita `Cargo.toml: profile.release`, agregado.
   - Los dos lados con el mismo `[profile.dev]`, con otro orden de claves y otros comentarios. Da cero hallazgos.
   - `bootstrap/` con `[profile.dev]` y `opt-level = 1`. El repo lo cambia a `3`: un hallazgo, cambiado. El repo lo quita: un hallazgo, borrado.
   - Un cambio en `[profile.release.package.foo]` da un hallazgo de `profile.release`.
   - El test `defectos_de_calibracion_no_tocan_lo_que_vigila_la_guarda` sigue verde sin cambio.

### Parte 2. La vuelta de eficiencia respeta la guarda

En `src/corre/corrida.rs`:
1. **`correr_vuelta_eficiencia` corre la guarda antes de la segunda evaluación.** Llama `guarda_config::revisar` con `bootstrap/` de la tarea y `repo_final`.
   - **Con cambios,** no evalúa. Llama `quedarse_con_la_primera` con el motivo de `guarda_config::motivo`. La fila lleva la primera evaluación.
   - **Sin cambios,** sigue como hoy.
   - Por qué no sin veredicto: una fila sin veredicto no cuenta en `n`. Un builder que ve una mala Eficiencia podría sacar su fila de la estadística con un cambio de perfil. Con la primera evaluación, el cambio no gana nada.
2. **`PROMPT_EFICIENCIA` suma una oración al final.** Dice: "No cambies `[profile]` ni las claves de build de Cargo.toml, `.cargo/`, `rust-toolchain` ni `.claude/`: si cambian, Root descarta la vuelta y deja la primera evaluación."
   - El texto sigue empezando igual. El test de la instrucción usa `starts_with` y sigue verde.
3. **Tests.**
   - El builder falso agrega `[profile.release]` en la vuelta. La fila lleva la primera evaluación. Queda un `Gate` de fase `eficiencia` cuyo motivo empieza con `PREFIJO_MOTIVO_GUARDA`. La segunda evaluación no corre.
   - El builder falso cambia solo código en la vuelta. La segunda evaluación corre y cuenta, como hoy.
   - La instrucción de la vuelta contiene la oración nueva.

### Parte 3. `track comparar` separa versiones

En `src/track/mod.rs`, `src/cli.rs` y `src/lib.rs`:
1. **Flag nuevo: `--commit-binario <prefijo>`, repetible.**
   - Con el flag, una fila entra solo si su `commit_binario` empieza con alguno de los prefijos. Una fila con `commit_binario` vacío no entra.
   - El filtro va antes del chequeo de rúbricas y vale para las dos configs.
   - Un prefijo con menos de 7 caracteres, o con un carácter que no es hexadecimal en minúscula, es error de uso.
   - Sin el flag, las filas que entran son las mismas que hoy.
2. **`StatModelo` suma el campo `commits_binario`.** Es un mapa del commit a la cantidad de filas no invalidadas de la config, después del filtro.
   - La clave es el commit cortado a 8 caracteres. Una fila sin commit usa la clave `sin-commit`.
   - Así una mezcla de versiones se ve en la salida aunque no se use el flag.
3. **Tests.**
   - Tres filas de Z13b y una de Z12 en la misma config. Sin flag: `n = 4` y `commits_binario` con dos claves. Con el prefijo de Z13b: `n = 3`.
   - Dos prefijos repetidos: entran las filas de los dos commits.
   - Una fila con `commit_binario` vacío no entra con el flag. Sin el flag cuenta en `sin-commit`.
   - Un prefijo de 6 caracteres da error de uso.
   - Los tests de `comparar_en` que siguen valiendo no cambian.

## Llamadores

Antes de cambiar una firma, uní `codegraph callers <nombre>` con `grep -w <nombre>`. Corré `codegraph sync` antes. Si `codegraph` no está inicializado, decilo en el informe y usá `grep -w` en todo el repo.
El planner ya vio con `grep -w` en Z14:
- `track::comparar`: `src/lib.rs:1713`. `comparar_en`: solo los tests de `src/track/mod.rs`.
- `guarda_config::revisar`: `src/oracle/mod.rs:918`. La Parte 2 suma un llamador.
- `quedarse_con_la_primera`: tres llamadores en `src/corre/corrida.rs`. La Parte 2 suma uno.
- `PROMPT_EFICIENCIA`: `src/corre/corrida.rs:185` y un test.

## Tabla de archivos

| Parte | Archivo |
|---|---|
| 1 | `src/oracle/guarda_config.rs` |
| 2 | `src/corre/corrida.rs` |
| 3 | `src/track/mod.rs`, `src/cli.rs`, `src/lib.rs` |
| 3 | `docs/interfaces.md`: la línea de `track comparar` (línea 83), la de `track::comparar` (línea 495) y el esquema de la comparación, si `r00t esquema` lo publica |
| Informe | `docs/builds/informe-local-197.md` |

- Un test de otro archivo que lee un literal o una firma que esta tarea cambia se puede editar. Solo el test. Anotalo en el informe.
- **No toques:** `src/oracle/eficiencia.rs`, `src/oracle/mutacion.rs`, `src/oracle/mod.rs`, `src/oracle/informe.rs`, `src/observe/`, `rubricas/`, `imagenes/`, `tools/` y `$ROOT_HOME/`.
- Un archivo fuera de la tabla frena el commit. Anotalo en el informe.

## Invariantes

- **Ninguna huella de calibración cambia.** No subas `version_de_sondas`. Si una huella sube, detenete y anotalo.
- **El veredicto de `evaluar` sale igual que en Z14, byte a byte, cuando `[profile]` del repo es igual al de `bootstrap/`.** Las rúbricas y sus hashes no cambian.
- **La guarda no llama a ningún modelo.** Sin `bootstrap/`, no hace nada, como hoy.
- **El esquema de `runs.jsonl` y de `eventos.jsonl` no cambia.** Solo la salida de `track comparar` suma un campo.
- **Sin dependencias nuevas.**

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan ejecutores falsos.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No leas `~/.cache/root-wt/`, `~/.cache/root/corridas/`, `oculto/`, `con_tests/`, `junit/` ni archivos `.sellado*`. Los tests usan nombres sintéticos.

## Informe

Al terminar, escribí `docs/builds/informe-local-197.md` con estas secciones:
1. **Commits,** con su parte.
2. **Rojo y verde** de cada test.
3. **Llamadores revisados** de cada firma cambiada.
4. **Suite:** el resultado de `tools/test-seguro.sh`.
5. **Qué quedó sin probar,** con su motivo.
6. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

Después, el orquestador corre la suite con podman, mezcla la 197 como Z15 y sigue los pasos de la vuelta 150.
