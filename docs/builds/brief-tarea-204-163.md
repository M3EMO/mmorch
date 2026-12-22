# Brief de la Tarea 204 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 162 (secciones 1 y 2).

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.
`r00t oraculo evaluar` juzga un repo contra una tarea. Mide Eficiencia contra el estado inicial de la tarea, la carpeta `bootstrap/`.

## Base, rama y roles

- **Arrancá desde Z19, el commit `5db24886`.** Los commits posteriores de `claude/root-e7813e` solo cambian documentos.
- Trabajá en una rama nueva: `laptop/tarea-204`.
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

**Con Z19, calibrar Eficiencia sobre una tarea cuyo inicial no tiene tests gasta una calibración entera y da una fila falsa.**
- La base de la calibración da Eficiencia `no_aplica`, con `sin_veredicto` vacío.
- `motivo_de_juicio_base` mira solo `sin_veredicto` (`src/oracle/calibra.rs`, cerca de la línea 3376). La base pasa, y corren todos los casos.
- Cada caso da `no_aplica`. `Puntaje::sin_valor` lo cuenta sin valor (`src/tipos.rs:282`), y `motivo_de_deteccion` da "no detecta".
- La fila no sale `no_aplica`. Sale con casos que no detectan nada.
- El mismo defecto aparece cuando el inicial no compila.

## Qué construís

Todo el código vive en `src/oracle/calibra.rs`. Es una sola parte.

1. **En `calibrar_medida_con_defectos`, después de evaluar la base y antes de las bases repetidas:** si la dimensión es Eficiencia y el puntaje de la base es `no_aplica`, la fila sale `no_aplica` con el motivo de la base. No corre ningún caso.
2. Es una señal positiva: la misma decisión de `puntaje_de_eficiencia`. No agregues una heurística de archivos.
3. **El atajo de `motivo_eficiencia_no_aplica` queda igual.** Sigue evitando la base cuando el disco ya decide.

**Tests en rojo:**
- Calibrar Eficiencia con un evaluador falso cuya base da `no_aplica` con `MOTIVO_INICIAL_SIN_TESTS`. La fila sale `no_aplica` con ese motivo, y el evaluador corre una sola vez.
- Lo mismo con el motivo de inicial que no compila, si existe una constante para él.

**Test de regresión, en verde desde el principio:** con la base con valor, la calibración corre los casos como hoy.

## Llamadores

Antes de cambiar una firma, uní `codegraph callers <nombre>` con `grep -w <nombre>`. Corré `codegraph sync` antes. Si `codegraph` no está instalado, decilo en el informe y usá `grep -w` en todo el repo.

## Tabla de archivos

| Parte | Archivo |
|---|---|
| 1 | `src/oracle/calibra.rs` |
| Informe | `docs/builds/informe-local-204.md` |

- Un archivo fuera de la tabla frena el commit. Anotalo en el informe.

## Invariantes

- **Ningún veredicto de `evaluar` cambia.** Solo cambia la calibración de Eficiencia con base `no_aplica`.
- No subas `version_de_sondas`. No toques otra dimensión. No cambies el esquema de `Fila`.
- **`r00t esquema fila` sale igual que en Z19, byte a byte.**
- **Sin dependencias nuevas.**

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan ejecutores y modelos falsos.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No leas `~/.cache/root-wt/`, `~/.cache/root/corridas/`, `oculto/`, `con_tests/`, `junit/` ni archivos `.sellado*`. Los tests usan nombres sintéticos.
- **No pidas ni leas las notas del usuario, las corridas del set gold ni nada de D5.** El informe no las necesita.

## Informe

Al terminar, escribí `docs/builds/informe-local-204.md` con estas secciones:
1. **Commits.**
2. **Rojo y verde** de cada test.
3. **Llamadores revisados.**
4. **Suite:** el resultado de `tools/test-seguro.sh`.
5. **Qué quedó sin probar,** con su motivo.
6. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

Después, el orquestador corre la suite con podman y mezcla la 204 como Z20.
