# Brief de la Tarea 194: el inyector de D5

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 145.

## Qué es Root

Root es un binario de Rust llamado `r00t`. Evalúa proyectos como un project manager y rutea trabajo entre el cupo de Claude y las APIs.
Root calibra sus dimensiones con defectos inyectados. `src/oracle/calibra/inyectar.rs` los aplica.

## Por qué

D5 calibra el revisor de la Tarea 193. La mitad de D5 son pares con un defecto inyectado en un commit real.
**El armado de D5 corre en Python, fuera de Root.** Necesita llamar al inyector de Root desde la línea de comandos.
**La mitad de esos defectos debe caer donde la mutación no llega:** literales enteros y de texto. Hoy ningún defecto cambia un literal.

## Base, rama y roles

- **Arrancá desde Z10,** la mezcla de la Tarea 193, en `claude/root-e7813e`. El orquestador te da su commit.
- **No arranques antes de esa mezcla.** La 191 y la 193 tocan `src/cli.rs` y `src/lib.rs`, y esta tarea también.
- Trabajá en una rama nueva: `laptop/tarea-194`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- Ningún otro builder corre a la vez. No uses `isolation: "worktree"` para tus subagentes.
- Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- Sonnet organiza y revisa. Haiku construye cada parte. Cada parte empieza con un test en rojo.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- **Un commit por parte.** La mezcla espera la orden del orquestador.

## Qué construís

### Parte 1. El defecto `LiteralCambiado`

- **Una variante nueva de `Defecto`:** `LiteralCambiado`. Su dimensión es Funciona. Su ítem es `funciona.correccion`.
- **`TODOS` no cambia.** Sigue con 14 defectos. Así la calibración de dimensiones nunca elige el defecto nuevo.
- **Solo aplica con `cambios` y con `inicial`.** Sin alguno de los dos, devuelve `Ok(None)`.
- **Elige una línea agregada** de un archivo de producción, con la semilla. Usa el mismo filtro de `comportamiento_con_inicial`:
  - descarta lo que el estado inicial ya tenía;
  - descarta comentarios, cadenas crudas, atributos y código de tests.
- **Las ediciones,** en este orden de preferencia por línea:
  1. Un entero decimal: `n` pasa a `n + 1` si `n` es 1 o más. `0` pasa a `1`. El sufijo de tipo se conserva.
  2. Una cadena no cruda con un separador fuera de `{...}`: borra la primera aparición del separador. Los separadores son `:`, `,`, `-`, `/`, `.`, `=` y el espacio.
- **No toca** un entero dentro de un índice de tupla (`x.0`), de un rango de versión ni de un atributo.
- **`operador`** guarda la edición, por ejemplo `"3 -> 4"` o `"borra ':'"`. `Identidad` usa ese texto como edición.
- **`en_cambio`** vale `true`, como en `ComportamientoRoto`.

**Los tests:**
- un entero en una línea agregada cambia, y uno de una línea vieja no cambia;
- una cadena con `"{}:{}"` pasa a `"{}{}"`;
- un `{:>8}` no pierde su `:`, porque está dentro de `{...}`;
- un literal en un comentario, en un `#[cfg(test)]` y en un atributo no cambia;
- la misma semilla da la misma edición;
- `TODOS` sigue con 14 defectos, y `de_dimension(Funciona)` no incluye `LiteralCambiado`.

### Parte 2. El comando `r00t oraculo inyectar`

```
r00t oraculo inyectar --defecto <comportamiento|literal> --inicial <dir> --semilla <n> <dir de la copia>
```

- **`cambios`** sale de `crate::oracle::cambios::rangos_cambiados(inicial, copia)`, como en `calibra.rs`, cerca de la línea 1976.
- **El contexto** lleva `capas`, `camino_caliente`, `muertos` y `corridas` vacíos, y `excluidos` vacío.
- **`comportamiento`** llama a `inyectar_con` con `Defecto::ComportamientoRoto`. **`literal`** lo llama con `Defecto::LiteralCambiado`.
- **La salida va a stdout:** la `Inyeccion` en JSON, con `archivo`, `linea`, `defecto`, `operador` y `en_cambio`. Sin lugar, imprime `null`.
- **El código de salida es 0** con inyección o con `null`. Un error de E/S o un argumento inválido sale con 2.
- **El comando no corre podman, no usa la red y no llama a una API.** No lee `$ROOT_HOME`.

**Los tests:**
- con el fixture `tests/fixtures/calibra/repo-rust` y un inicial que difiere en una línea, el comando cambia esa línea;
- un inicial igual a la copia da `null`;
- `--defecto` con otro valor sale con 2;
- el JSON se lee de vuelta con los mismos campos.

## Tabla de archivos

| Parte | Podés tocar |
|---|---|
| 1 | `src/oracle/calibra/inyectar.rs` |
| 2 | `src/cli.rs` y `src/lib.rs`, solo el subcomando `inyectar`; en `src/oracle/cambios.rs`, solo la visibilidad de `rangos_cambiados` si hace falta |

- **No toques:** `src/oracle/calibra.rs`, el resto de `src/oracle/calibra/`, `src/oracle/revisor.rs`, `src/oracle/juez.rs`, `src/oracle/validez.rs`, `src/corre/`, `src/observe/`, `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- **Un `match` sobre `Defecto`** fuera de `inyectar.rs` que pida un brazo nuevo frena la parte. Anotalo en el informe con su archivo y línea.

## Invariantes

- **La calibración de dimensiones no cambia.** Los tests de `calibra.rs` y de `calibra/` pasan sin editarlos.
- **Ninguna huella de calibración cambia.** Si una cambia, detenete y anotalo.
- Antes de cambiar la firma de una función, uní `codegraph callers <nombre>` con `grep -w <nombre>`.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits.
- **No llames a podman real, a cargo-mutants real, a la CLI `colab` real, a una API real ni a `claude` real.**
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No leas `~/.cache/root-wt/`, `oculto/`, `con_tests/`, `junit/` ni archivos `.sellado*`.

## Informe

Al terminar, escribí `docs/builds/informe-local-194.md` con estas secciones:
1. **Commits,** con su parte.
2. **Rojo y verde** de cada test.
3. **Llamadores revisados** de cada firma cambiada, con `grep -w`.
4. **Cada `match` sobre `Defecto`** que sumó un brazo, con su archivo y línea.
5. **Suite:** el resultado de `tools/test-seguro.sh`.
6. **Qué quedó sin probar,** con su motivo.
7. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

Después, el orquestador congela la 194 como Z11 y escribe la ruta del binario en `mineria-d5/d5/r00t-inyector.txt`.
