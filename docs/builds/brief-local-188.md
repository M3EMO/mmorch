# Brief de la Tarea 188 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta (128).

**Esta tarea no se lanza todavía.** Entra con la próxima congelación. El planner indica la base antes de lanzarla. Si la base no es Z7, el orquestador cambia la base y la rama en este brief.

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde 0ccea860, en `claude/root-e7813e`.** Es la mezcla de la PR #11 y el congelado Z7.
- Trabajá en una rama nueva: `laptop/tarea-188`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- Ningún otro builder corre a la vez.
- No uses `isolation: "worktree"` para tus subagentes.
- Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- La mezcla espera la orden del orquestador.
- Sonnet organiza y revisa. Haiku construye cada parte. Una corrección empieza con un test en rojo.
- **El builder arregla los defectos de Root que encuentra en esta tarea, por P121 a y P122 a.** Si un arreglo pide un archivo fuera de la tabla, se detiene y lo anota.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta de su worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de abajo. Un archivo fuera de la tabla frena el commit.
- **Temporales de subagentes.** Ningún subagente deja carpetas ni archivos fuera de su worktree, tampoco en `/tmp`.

## Por qué

**El veredicto pierde el contrato cuando la suite oculta queda sin veredicto.**
- En `evaluar_con` (`src/oracle/mod.rs`), el contrato corre primero, y su clasificación queda en `contrato`.
- Después corre la suite oculta. Si da `Suite::SinVeredicto`, la rama devuelve `sin_veredicto(...)` enseguida.
- `sin_veredicto` arma el veredicto con `..Veredicto::default()`. Así, `contrato` sale en 0 de 0, y `contrato_fallidos` e `inestables_contrato` salen vacíos, aunque el contrato haya corrido.
- Un lector cree que el contrato no corrió. En D3, eso llevó a un diagnóstico equivocado de una tarea.

**Las otras dos salidas tempranas no tienen este defecto:**
- con el corte de la descarga, ninguna suite corrió todavía;
- con el contrato sin veredicto, no hay conteo del contrato que guardar.

Por eso no hace falta un arreglo común. El cambio va solo en la rama del oculto.

## Archivos

| Punto | Podés tocar |
|---|---|
| 1, el contrato en el veredicto sin veredicto del oculto | `src/oracle/mod.rs` |

- **En `src/oracle/mod.rs`, solo** la rama `Suite::SinVeredicto` de la suite oculta en `evaluar_con`, y tests nuevos.
- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **No toques:** `sin_veredicto`, la rama del contrato, la rama del corte de la descarga, `src/oracle/calibra.rs`, `src/oracle/calibra/`, `src/oracle/juez.rs`, `src/oracle/informe.rs`, `src/oracle/perfiles/`, el resto de `src/oracle/`, `src/corre/`, `src/observe/`, el resto de `src/`, `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- **Ninguna huella cambia.** **Sin cambio de esquema:** los campos ya existen. **Sin dependencias nuevas.**
- Si un arreglo necesita un archivo fuera de tu lista, detenete y escribilo en el informe.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan el ejecutor falso de `src/oracle/mod.rs`.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- **Codegraph.** En Colab, `codegraph` no está instalado. Buscá los llamadores con `grep -w <nombre>`, y anotá que no usaste `codegraph`.

## Tarea

Hacé un commit. Empieza con su test en rojo.

### 1. El contrato en el veredicto sin veredicto del oculto

1. **En la rama `Suite::SinVeredicto` de la suite oculta,** después de armar `v` con `sin_veredicto(...)`, copiá los tres campos del contrato, igual que el camino normal:
   - `v.contrato = contrato.conteo.clone()`;
   - `v.inestables_contrato = contrato.inestables.clone()`;
   - `v.contrato_fallidos = fallidos_de(&contrato)`.
2. **Nada más cambia:** el estado sigue sin veredicto, los puntajes siguen sin veredicto con el mismo motivo, y los avisos son los mismos.

**Tests en rojo primero, con el ejecutor falso:**
- Unitario: el contrato deja un junit con dos tests que pasan, y la suite oculta deja un junit sin tests. El veredicto trae el contrato en 2 de 2. Hoy trae 0 de 0.
- Unitario: el mismo caso con un test del contrato que falla. `contrato_fallidos` trae ese test. Hoy sale vacío.
- Guarda: en ese caso, el estado sigue sin veredicto, y cada puntaje trae el motivo "suite oculta sin veredicto: …", como hoy.
- Guarda: con el contrato sin veredicto, el veredicto sigue con el contrato en 0 de 0.
- Guarda: con el corte de la descarga, el veredicto queda como hoy.
- Guarda: el oculto sin etiqueta de la Tarea 186 queda como hoy.
- Guarda: las nueve huellas son las de Z7.

No corras la validez, `corre`, `calibrar` ni la pasada reales. Las corre el orquestador.

## Lo que verifica el orquestador

1. **La suite con podman** de `laptop/tarea-188`.
2. **`git diff <base> laptop/tarea-188 --stat`** toca solo `src/oracle/mod.rs` y el informe.
3. **El estado** con el binario nuevo calibra las mismas seis dimensiones que Z7.

## Reglas

- **Rojo primero.** El arreglo empieza con un test que muestra el defecto en rojo. El mensaje del commit lista los tests vistos en rojo y los que quedaron como guardas.
- **Commits.** Usá `git commit -- <rutas>`. No uses `git add -A` ni `--no-verify`.
- **Archivos prohibidos siempre.** No toques `GOAL.md`, `GOAL.hash`, `rubricas/`, `docs/borradores/` ni `.claude/plans/root.plan.md`. No toques nada de `~/.local/share/root/`.
- **Sin dinero.** No llames a ninguna API real, a Colab ni a un builder real.
- **Oráculo.** Ningún test ni salida lleva líneas de tests ocultos del dataset.
- **Borrados.** Todo borrado de archivos de Root pasa por `src/borrado.rs`.
- **Temporales.** Ningún test crea carpetas en `/tmp` del host.
- **Idioma.** Los documentos y los mensajes van en Español Técnico Simplificado: oraciones de 20 palabras o menos, una idea por oración, voz activa.

## Informe

Al terminar, escribí `docs/builds/informe-local-188.md` con estas secciones:

1. **Resultado de la suite**: la base y el final, con verdes, fallas e ignorados, con `ROOT_SIN_PODMAN=1`.
2. **Commits**: una tabla con punto, defecto, tests vistos en rojo y commit.
3. **Qué falló o quedó incompleto**: cada punto sin hacer o sin probar, con su motivo.
4. **El contrato en cada salida temprana**: qué conteo trae el veredicto con el corte de la descarga, con el contrato sin veredicto y con el oculto sin veredicto.
5. **Tests que cambiaron de valor**, con su motivo.
6. **Llamadores revisados**: por cada firma cambiada, los de `grep -w`.
7. **Preguntas para el planner**: numeradas, con la decisión que tomó el organizador.
