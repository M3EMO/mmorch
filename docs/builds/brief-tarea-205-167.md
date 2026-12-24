# Brief de la Tarea 205 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 167 (secciones 1, 2, 4 y 8).

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.
`r00t oraculo evaluar` juzga un repo contra una tarea. El revisor del cambio lee el diff con un modelo y anota hallazgos con severidad de 1 a 3.

## Base, rama y roles

- **Arrancá desde Z20, el commit `29501b5c`.** Los commits posteriores de `claude/root-e7813e` solo cambian documentos.
- Trabajá en una rama nueva: `laptop/tarea-205`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- Sonnet organiza y revisa. Haiku construye cada parte. Cada parte empieza con un test en rojo.
- **Un commit por parte,** con `git commit -- <rutas>`. Construí las partes en orden.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- No uses `isolation: "worktree"` para tus subagentes. Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta del worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de archivos.
- Ningún subagente deja carpetas ni archivos fuera del worktree, tampoco en `/tmp`.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- La mezcla espera la orden del orquestador.

## Qué construís: la segunda lectura del revisor

**Base y reglas:**
- La base es Z20, el commit `29501b5c`. La rama es `laptop/tarea-205`.
- Se construye en Colab, con `builder-colab.sh`, como la 204. No usa podman ni una API.
- Cada parte empieza con un test en rojo y termina en un commit, con `git commit -- <rutas>`.
- No uses `--no-verify`. No cambies `PROMPT_REVISOR`, `rutear`, `impacto_de` ni ningún corte de `validez.rs`.
- Una duda de producto va a "Preguntas para el planner" del informe.

**Por qué:** el revisor pone severidad 3 con una sola lectura. En el ajuste, la mitad de los controles marcados no se repite en otra lectura.

**Parte 1. La segunda lectura, en `src/oracle/revisor.rs`:**
1. Sacá el cuerpo del bucle de llamadas de `revisar` a una función propia. Las dos lecturas la usan. La conducta de hoy no cambia.
2. Después de la primera lectura, mirá si hay un hallazgo no previo con severidad 3.
   - Si no hay, no mandes ninguna llamada más.
   - Si hay, y `entrada.focos` es `FocosRevisor::Ruteo`, corré la segunda lectura.
   - Con `General` o `Cuatro`, no hay segunda lectura. Esos modos son brazos de medición.
3. La segunda lectura revisa con `Foco::General` todos los trozos cuya decisión tiene focos.
   - El orden y el empaquetado son los del modo `General`. Así el prompt sale igual, byte a byte, con marca determinista.
4. Escribí `bajar_sin_confirmar(hallazgos: &mut [Hallazgo], segunda: &[Hallazgo]) -> usize`.
   - Un hallazgo no previo con severidad 3 baja a 2 si la segunda lectura no lo confirma.
   - Lo confirma un hallazgo no previo con severidad 3, en el mismo archivo y a `TOLERANCIA_LINEAS` líneas o menos.
   - Usá la constante de `validez.rs`. No la copies.
   - La función devuelve cuántos bajó.
5. Los hallazgos y los descartes de la segunda lectura no entran al resultado. Su costo y sus llamadas sí se suman.
6. Si bajó alguno, sumá un aviso: "N hallazgos de severidad 3 bajaron a 2: la segunda lectura no los confirmó".
7. **Una segunda lectura incompleta no confirma.** El hallazgo sin confirmar baja a 2.
   - Sus trozos quedan `SaltadoPorFallo` o `SaltadoPorTope`, con la regla que ya existe. Así la calibración no pasa en silencio.
8. Subí `VERSION_RUTEO` a `ruteo-2`. La huella cambia, y una calibración vieja no abre la compuerta.

**Parte 2. La guarda, en `src/oracle/validez.rs`:**
1. `pares_con_bloque_revisor` recibe la severidad mínima. Revisá sus llamadores con `codegraph callers` y `grep -w`.
2. `CalibracionRevisor` suma `recall_par_severidad_3: CotaMedida`, con el corte `CORTE_RECALL_PAR_INFERIOR`.
3. `calibrar_con` suma un motivo si esa cota no cumple. Entonces `pasa` queda en `false`.
4. Actualizá la salida de la CLI y el esquema, si muestran las otras medidas.

**Tests en rojo, con `ModeloFalso`:**
- Un 3 que la segunda lectura repite en la misma línea queda en 3.
- Un 3 que la segunda lectura no repite baja a 2, y el aviso lo cuenta.
- Un 3 repetido a 3 líneas queda en 3. A 4 líneas, o en otro archivo, baja a 2.
- La segunda lectura marca la línea con severidad 2. El hallazgo baja a 2.
- Sin ningún 3, el modelo recibe las mismas llamadas que hoy.
- Un 3 con `previo` no pide segunda lectura y no cambia.
- La segunda lectura falla. El hallazgo baja, y el trozo queda `SaltadoPorFallo`.
- El tope por lado corta la segunda lectura. El hallazgo baja, y el trozo queda `SaltadoPorTope`.
- Un hallazgo nuevo de la segunda lectura no aparece en el resultado.
- Con marca determinista, los prompts de la segunda lectura son iguales a los del modo `General`.
- Con `General` y `Cuatro`, el número de llamadas no cambia.
- La huella del ruteo cambia. Reemplazá el valor fijo de `HUELLA_HAIKU_RUTEO` y el nombre de su test.
- Con cupo, la primera pasada pide solo el ruteo. La segunda pide la lectura general. La tercera termina.
- Un revisor que solo da severidad 2 en los bloques no pasa la calibración, y el motivo nombra la guarda.
- Un caso que cumple los cuatro cortes pasa.

**Qué significa terminado:**
1. Cada test se vio en rojo antes del código, y el informe muestra ese rojo.
2. La suite sin podman queda en verde. La suite con podman la corre el orquestador el 25, de día.
3. El diff toca solo `revisor.rs`, `validez.rs`, sus tests y, si hace falta, la CLI y el esquema.
4. El informe queda en `docs/builds/informe-local-205.md`, con las decisiones y las preguntas.

## Llamadores

Antes de cambiar una firma, uní `codegraph callers <nombre>` con `grep -w <nombre>`. Corré `codegraph sync` antes. Si `codegraph` no está instalado, decilo en el informe y usá `grep -w` en todo el repo.

## Tabla de archivos

| Parte | Archivo |
|---|---|
| 1 | `src/oracle/revisor.rs` y los tests que ya existen de `src/oracle/revisor_cupo.rs` |
| 2 | `src/oracle/validez.rs`, y si hace falta la CLI (`src/main.rs`) y `docs/interfaces.md` |
| Informe | `docs/builds/informe-local-205.md` |

- Un archivo fuera de la tabla frena el commit. Anotalo en el informe.

## Invariantes

- **Sin ningún hallazgo de severidad 3, el revisor hace las mismas llamadas que en Z20.**
- El revisor sigue informativo. No cambies qué decide un veredicto.
- Ningún corte cambia de valor. No subas `version_de_sondas`.
- **`r00t esquema fila` sale igual que en Z20, byte a byte.**
- **Sin dependencias nuevas.**

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan ejecutores y modelos falsos.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No leas `~/.cache/root-wt/`, `~/.cache/root/corridas/`, `oculto/`, `con_tests/`, `junit/` ni archivos `.sellado*`. Los tests usan nombres sintéticos.
- **No pidas ni leas las notas del usuario, las corridas del set gold ni nada de D5.** El informe no las necesita.

## Informe

Al terminar, escribí `docs/builds/informe-local-205.md` con estas secciones:
1. **Commits.**
2. **Rojo y verde** de cada test.
3. **Llamadores revisados.**
4. **Suite:** el resultado de `tools/test-seguro.sh`.
5. **Qué quedó sin probar,** con su motivo.
6. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

Después, el orquestador corre la suite con podman y mezcla la 205 como Z21.
