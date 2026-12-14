# Brief de la Tarea 198 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 152 (sección 6.2) y vuelta 153.

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.
`r00t corre --tarea <t> --config <c>` lanza un builder sobre el repo de una tarea, lo evalúa y escribe una fila en `runs.jsonl`.

## Base, rama y roles

- **Arrancá desde Z16, en `claude/root-e7813e`.** Z16 es la mezcla de la Tarea 192. El orquestador te da su commit.
- **No arranques antes de esa mezcla.** La rama `laptop/tarea-192` no es la base.
- Trabajá en una rama nueva: `laptop/tarea-198`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- Sonnet organiza y revisa. Haiku construye cada parte. Cada parte empieza con un test en rojo.
- **Un commit por parte,** con `git commit -- <rutas>`. Construí las partes en orden.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- No uses `isolation: "worktree"` para tus subagentes. Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta del worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de archivos.
- Ningún subagente deja carpetas ni archivos fuera del worktree, tampoco en `/tmp`.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- La mezcla espera la orden del orquestador.

## Por qué

**Pedido de Graft: la brecha visible contra oculto por fila.**
- Graft ajusta un builder contra la vara de Root con un bandit. Un optimizador así puede aprender a pasar lo que ve y no lo que no ve.
- `Veredicto` ya guarda `contrato` y `oculto` como `Conteo { pasa, total }` (`src/tipos.rs`). El builder ve el contrato. El oculto no lo ve.
- **La brecha de una fila** es `contrato.pasa / contrato.total - oculto.pasa / oculto.total`.
- Una brecha que crece a lo largo del bandit, comparada con la de B3, es la señal de manipulación. Graft lee las filas con `r00t track listar`.

**Defecto de la vuelta 151, sección 5: `track comparar` filtra igual los dos lados.**
- `--commit-binario` (Tarea 197) aplica la misma lista de prefijos a la config `a` y a la config `b`.
- Hoy no se puede comparar la misma config entre dos versiones de Root, como Z15 contra Z16.

**Un hecho del código cambia el pedido de la vuelta 152.** La vuelta pedía "`r00t track` muestra la brecha y `--json` la incluye".
`track listar` imprime JSON siempre, con `--json` o sin él (`src/lib.rs`, `track_accion`). No existe una salida de texto. Esta tarea conserva eso.

## Qué construís

### Parte 1. La brecha por fila en `track listar`

En `src/track/mod.rs` y `src/lib.rs`:
1. **Función nueva: `pub fn brecha(fila: &Fila) -> Option<f64>`.**
   - Da `contrato.pasa / contrato.total - oculto.pasa / oculto.total`, en `f64`, sin redondeo.
   - Da `None` si `contrato.total` es 0 o si `oculto.total` es 0.
   - Una brecha negativa es válida. No la cortes en 0.
   - La función no mira `invalida` ni el estado. Describe la fila tal como está.
2. **Función nueva: `pub fn filas_con_brecha(filas: &[Fila]) -> Vec<serde_json::Value>`.**
   - Cada elemento es el objeto JSON de la fila con una clave más: `brecha`. Sin brecha, la clave vale `null`.
   - La clave `brecha` va en el nivel de arriba del objeto, junto a `id` y `tarea`.
3. **`track listar` imprime `filas_con_brecha(&filas)`** con `to_string_pretty`, con `--json` o sin él.
4. **`Fila` no cambia.** La brecha no se guarda en `runs.jsonl`. Se calcula al listar.
5. **Tests.**
   - Contrato 5 de 5 y oculto 3 de 4: brecha 0,25.
   - Contrato 4 de 5 y oculto 5 de 5: brecha -0,2.
   - Contrato con total 0: `None`. Oculto con total 0: `None`.
   - `filas_con_brecha` de una fila con brecha da un objeto con `brecha` y con todas las claves de la fila.
   - Ida y vuelta: un elemento de `filas_con_brecha` se lee como `Fila` y es igual a la fila original.
   - Una fila con oculto de total 0 da `"brecha": null`.

### Parte 2. La mediana de la brecha por lado en `track comparar`

En `src/track/mod.rs`:
1. **`StatModelo` suma dos campos.**
   - `brecha_mediana: Option<f64>` es la mediana de `brecha` sobre las filas que cuentan en `n` y tienen brecha.
   - `n_brecha: u32` cuenta las filas que entraron en esa mediana.
2. **Las filas que entran son las de `n`.** Una fila invalidada no entra. Una fila sin veredicto no entra. Una fila con brecha `None` cuenta en `n` y no entra en `n_brecha`.
3. **La mediana de un número par de filas** es el promedio de las dos centrales. Sin filas, `brecha_mediana` vale `None` y `n_brecha` vale 0.
4. **El filtro por commit va antes de la mediana.** La mediana usa solo las filas que pasaron el filtro.
5. `stat_de` calcula los dos campos. `estadisticas_de` los hereda sin otro cambio.
6. **Tests.**
   - Tres filas con brechas 0, 0,2 y 0,6 dan mediana 0,2 y `n_brecha` 3.
   - Cuatro filas con brechas 0, 0,2, 0,4 y 0,6 dan mediana 0,3.
   - Una fila invalidada y una fila sin veredicto, las dos con brecha 0,9, no cambian la mediana.
   - Una fila con oculto de total 0 cuenta en `n` y no cuenta en `n_brecha`.
   - Una config sin filas da `brecha_mediana` en `None` y `n_brecha` en 0.
   - Con `--commit-binario`, una fila de otro commit con brecha 0,9 no cambia la mediana.

### Parte 3. Filtro de commit por lado en `track comparar`

En `src/track/mod.rs`, `src/cli.rs` y `src/lib.rs`:
1. **Flags nuevos: `--commit-binario-a <prefijo>` y `--commit-binario-b <prefijo>`, repetibles.**
   - `--commit-binario-a` filtra solo las filas de la config `a`. `--commit-binario-b` filtra solo las de la config `b`.
   - Un lado sin su flag no se filtra.
   - `--commit-binario` queda como atajo: aplica la misma lista a los dos lados, como hoy.
   - **`--commit-binario` junto con `--commit-binario-a` o `--commit-binario-b` es error de uso,** con código 2. El mensaje nombra los dos flags.
   - `validar_prefijos` valida los prefijos de los tres flags. La regla de 7 caracteres hexadecimales en minúscula no cambia.
2. **Funciones nuevas: `comparar_por_lado` y `comparar_por_lado_en`.**
   - `comparar_por_lado_en(ruta, a, b, tarea, prefijos_a, prefijos_b)` filtra cada lado con su lista.
   - `comparar_por_lado` usa `ruta_runs()`, como `comparar_con_commits`.
   - `comparar_con_commits_en` delega en `comparar_por_lado_en` con la misma lista en los dos lados. Su firma no cambia.
   - El filtro de cada lado va antes del chequeo de rúbricas, como en la Tarea 197.
3. **La misma config en los dos lados es el caso principal.** Un ejemplo es `--a ecc-sonnet --b ecc-sonnet` con un commit por lado.
   - Hoy `mejor` da la etiqueta de la config. Con la misma config en los dos lados, esa etiqueta no dice qué lado ganó.
   - **`Comparacion` suma `lado_mejor: Option<String>`,** con `"a"` o `"b"`. El campo sigue la misma regla de Wilson que `mejor`. `mejor` no cambia.
4. **`src/lib.rs` llama a `comparar_por_lado`** con las listas que salen de los flags.
5. **Tests.**
   - La misma config tiene 3 filas de un commit X y 2 de un commit Y. Con `-a` X y `-b` Y, el lado `a` da `n = 3` y el lado `b` da `n = 2`.
   - Con solo `--commit-binario-a`, el lado `b` cuenta todas sus filas.
   - `--commit-binario` con `--commit-binario-b` da error de uso, con código 2, sin leer `runs.jsonl`.
   - Un prefijo de 6 caracteres en `--commit-binario-b` da error de uso, con código 2.
   - Dos lados con rúbricas distintas después del filtro dan `RubricasDistintas`. Una fila con otra rúbrica que el filtro saca no da error.
   - `lado_mejor` da `"a"` cuando `a` tiene la mayor cota de Wilson, `"b"` en el caso inverso y `None` en un empate.
   - Los tests de `comparar_en` y de `comparar_con_commits_en` no cambian.

## Llamadores

Antes de cambiar una firma, uní `codegraph callers <nombre>` con `grep -w <nombre>`. Corré `codegraph sync` antes. Si `codegraph` no está instalado, decilo en el informe y usá `grep -w` en todo el repo.
El planner ya vio con `grep -w` en `laptop/tarea-192`:
- `comparar_con_commits`: `src/lib.rs`, en `track_accion`. La Parte 3 lo reemplaza ahí por `comparar_por_lado`.
- `comparar_con_commits_en`: `comparar_con_commits`, `comparar_en` y 7 tests de `src/track/mod.rs`. Su firma no cambia.
- `stat_de`: `estadisticas_de` y `comparar_con_commits_en`. Solo crece `StatModelo`.
- `StatModelo` y `Comparacion` de `track` se construyen solo en `src/track/mod.rs`. `src/oracle/eficiencia.rs` tiene otro `Comparacion`, y esta tarea no lo toca.
- `TrackAccion::Comparar` vive en `src/cli.rs` y `src/lib.rs`.

## Tabla de archivos

| Parte | Archivo |
|---|---|
| 1 | `src/track/mod.rs`, `src/lib.rs` |
| 2 | `src/track/mod.rs` |
| 3 | `src/track/mod.rs`, `src/cli.rs`, `src/lib.rs` |
| 1 a 3 | `docs/interfaces.md`: la línea de `track listar`, la de `track comparar`, la de `track::comparar_con_commits` y filas nuevas para `track::comparar_por_lado` y `track::brecha` |
| Informe | `docs/builds/informe-local-198.md` |

- Un test de otro archivo que lee un literal o una firma que esta tarea cambia se puede editar. Solo el test. Anotalo en el informe.
- **No toques:** `src/tipos.rs`, `src/esquema.rs`, todo `src/oracle/`, `src/corre/`, `src/aprende.rs`, `src/observe/`, `rubricas/`, `imagenes/`, `tools/` y `$ROOT_HOME/`.
- Un archivo fuera de la tabla frena el commit. Anotalo en el informe.

## Invariantes

- **Ningún veredicto cambia.** Esta tarea no toca la vara. Ninguna huella de calibración cambia. No subas `version_de_sondas`.
- **El esquema de `runs.jsonl` y de `eventos.jsonl` no cambia.** `r00t esquema fila` sale igual que en Z16, byte a byte.
- **`track agregar` no cambia.** Una fila de `track listar` con `brecha` se lee como `Fila`.
- **Sin los flags nuevos, `track comparar` cuenta las mismas filas que en Z16.** La salida solo suma `brecha_mediana`, `n_brecha` y `lado_mejor`.
- **Sin dependencias nuevas.** `serde_json` ya está en el crate.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan ejecutores falsos.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No leas `~/.cache/root-wt/`, `~/.cache/root/corridas/`, `oculto/`, `con_tests/`, `junit/` ni archivos `.sellado*`. Los tests usan nombres sintéticos.

## Informe

Al terminar, escribí `docs/builds/informe-local-198.md` con estas secciones:
1. **Commits,** con su parte.
2. **Rojo y verde** de cada test.
3. **Llamadores revisados** de cada firma cambiada.
4. **Suite:** el resultado de `tools/test-seguro.sh`.
5. **Qué quedó sin probar,** con su motivo.
6. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

Después, el orquestador corre la suite con podman, compara `r00t esquema fila` con Z16, mezcla la 198 como Z17 y sigue los pasos de la vuelta 153.
