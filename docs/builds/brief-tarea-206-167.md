# Brief de la Tarea 206 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 167 (secciones 8 y 12).

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.
`r00t oraculo evaluar` juzga un repo contra una tarea. El revisor del cambio lee el diff con un modelo y anota hallazgos con severidad de 1 a 3.

## Base, rama y roles

- **Arrancá desde `laptop/base-206`, el commit `58e3f919` (Z20 más la Tarea 205).** Los commits posteriores de `claude/root-e7813e` solo cambian documentos.
- Trabajá en una rama nueva: `laptop/tarea-206`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- Sonnet organiza y revisa. Haiku construye cada parte. Cada parte empieza con un test en rojo.
- **Un commit por parte,** con `git commit -- <rutas>`. Construí las partes en orden.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- No uses `isolation: "worktree"` para tus subagentes. Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta del worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de archivos.
- Ningún subagente deja carpetas ni archivos fuera del worktree, tampoco en `/tmp`.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- La mezcla espera la orden del orquestador.

## Qué construís: la clave de la segunda lectura


**Decisión: se arregla antes de la puerta.** El defecto está en el cupo, no en la API.
- La clave del cupo es el hash de `sistema` y `usuario` (`RevisorCupo::consultar`). Dos prompts iguales leen el mismo archivo.
- Si un lado solo tiene foco general, las dos lecturas arman el mismo prompt. El hallazgo se confirma solo.
- La API no tiene ese defecto. `JuezProveedor` llama a `proveedores::llamar_en` cada vez, y ese módulo no guarda respuestas.
- **Es un error de este planner.** La sección 8 pidió un prompt idéntico al del modo `General` y no miró la clave.
- El sesgo va en contra del revisor en los controles, y a su favor en el recall con severidad 3. Por eso no se acepta como margen.

**Base:** `58e3f919`, la punta de `laptop/tarea-205`. La rama es `laptop/tarea-206`. Rigen las reglas de la sección 8. Es un solo commit de código.
**La 205 y la 206 se mezclan juntas como Z21.** Así corre una sola suite con podman.

**Qué se construye:**
1. En `revisor.rs`, una constante `pub(crate) const FASE_SEGUNDA: &str = "revisor-segunda"`, al lado de `FASE`.
2. `prompt_de` recibe la fase. La primera lectura pasa `FASE`. La segunda pasa `FASE_SEGUNDA`, por un campo de `Contexto` o un parámetro de `correr_grupos`.
3. En `revisor_cupo.rs`, una función `clave_de(prompt)` calcula la clave. `consultar` la usa.
   - Con cualquier otra fase, la clave es la de hoy, byte a byte.
   - Con `FASE_SEGUNDA`, la clave es `calcular_hash("{sistema}\n{usuario}\nlectura=2")`.
4. El texto del prompt no cambia. `VERSION_RUTEO` sigue en `ruteo-2`, y `tools/revisor-cupo.sh` no cambia.
5. Por API, el evento de la segunda lectura sale con su propia fase. Es un efecto buscado: separa su costo.

**Tests en rojo primero:**
- Un trozo de impacto Medio con un 3 en la primera lectura deja un segundo pedido con otra clave. Hoy no deja ninguno.
- En ese caso, si la segunda respuesta no trae el 3, el hallazgo baja a 2. Hoy queda en 3.
- Si la segunda respuesta trae el 3, el hallazgo queda en 3 y no hay pendientes.

**Tests que fijan lo que no cambia:**
- La clave de un prompt con fase `revisor` es igual a un valor fijo. Ese valor sale del código de la base.
- `sistema` y `usuario` de la segunda lectura siguen iguales a los del modo `General`.
- La huella no cambia.
- `el_cupo_pide_primero_el_ruteo_luego_la_general_y_termina_sin_pendientes` pasa a esperar la clave nueva en la segunda pasada.

| Archivo | Cambio |
|---|---|
| `src/oracle/revisor.rs` | `FASE_SEGUNDA`, la fase en `prompt_de` y sus tests |
| `src/oracle/revisor_cupo.rs` | `clave_de` y sus tests |
| `docs/builds/informe-local-206.md` | El informe, con el rojo de cada test nuevo |

**Terminado:** los tests nuevos se vieron en rojo y la suite sin podman está en verde. El diff toca solo esos archivos.

## Llamadores

Antes de cambiar una firma, uní `codegraph callers <nombre>` con `grep -w <nombre>`. Corré `codegraph sync` antes. Si `codegraph` no está instalado, decilo en el informe y usá `grep -w` en todo el repo.

## Invariantes

- El texto de los prompts no cambia. La huella y `VERSION_RUTEO` no cambian.
- Las claves de la primera lectura no cambian, byte a byte.
- Buscá todo código que compare la fase `revisor` (costos, topes, eventos, informes), con `grep -w`. La segunda lectura debe seguir contando para el tope por lado.
  Si un lector cuenta solo la fase `revisor` y está fuera de la tabla, anotalo en "Preguntas para el planner" y no lo toques.
- **Sin dependencias nuevas.** Un archivo fuera de la tabla frena el commit.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan ejecutores y modelos falsos.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No leas `~/.cache/root-wt/`, `~/.cache/root/corridas/`, `oculto/`, `con_tests/`, `junit/` ni archivos `.sellado*`. Los tests usan nombres sintéticos.
- **No pidas ni leas las notas del usuario, las corridas del set gold ni nada de D5.** El informe no las necesita.

## Informe

Al terminar, escribí `docs/builds/informe-local-206.md` con estas secciones:
1. **Commits.**
2. **Rojo y verde** de cada test.
3. **Llamadores revisados.**
4. **Suite:** el resultado de `tools/test-seguro.sh`.
5. **Qué quedó sin probar,** con su motivo.
6. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

Después, el orquestador corre la suite con podman y mezcla la 205 y la 206 juntas como Z21.
