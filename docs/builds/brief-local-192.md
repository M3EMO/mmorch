# Brief de la Tarea 192 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 143 (secciones 4 y 5) y vuelta 146.

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Sección 0. Datos que el orquestador completa antes de lanzar

El orquestador junta estos datos a 0 USD, con el `r00t` de Z15 (`6c79f33c`). Sin ellos, esta tarea no arranca.

| Dato | Cómo | Valor |
|---|---|---|
| Base | `laptop/base-192` = Z15 (`6c79f33c`) más un commit con los fixtures de abajo | `3fbade08` |
| R4: fixture de chrono | `listado.json` y `outcomes-<n>.json` de la evidencia de `validar` sobre chrono-557bcd5f44, lado bug. Van a `tests/fixtures/mutacion/chrono-557b/`. Traen nombres de mutantes, no nombres de tests | Sí. Son `listado.json` (4770 mutantes) y `outcomes-1.json` (28 resultados). Los 343 nombres de función de los diffs existen en el repo visible |
| R4: el mutante pedido | Pedido: `src/offset/local/unix.rs:108:5: replace fallback_timezone -> Option<TimeZone> with Some(Default::default())`. Más parecido en el reporte: `src/offset/local/unix.rs:108:5: replace fallback_timezone -> Option<TimeZone> with None`. El listado trae los dos nombres exactos. El reporte trae 15 mutantes fuera de la muestra. El lado control falla igual con un mutante de `tz_info` |
| R5: lista de mutantes | `cargo mutants --list --json` en el lado bug de toml-9aacd69aa2, tracing-5cd4b57142, clap-58b0c504d8 y clap-e962ad8ce6 | *toml-9aacd69aa2 y clap-e962ad8ce6. tracing-5cd4b57142 y clap-58b0c504d8 no tienen ese mutante |
| R5: entra | Sí, si la fila anterior da 2 pares o más. Si da menos, la Parte 2 no se construye | Sí |
| R5: fixture | Las entradas de esos mutantes, con su `span` completo, en `tests/fixtures/mutacion/cuerpo/` | Sí: `toml-9aacd69aa2.json` y `clap-e962ad8ce6.json` |

## Base, rama y roles

- **Arrancá desde `laptop/base-192`.** Es Z15 más el commit de fixtures del orquestador.
- Trabajá en una rama nueva: `laptop/tarea-192`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- **La Tarea 195 puede construirse a la vez.** Toca el revisor, `validez.rs` y la CLI. Esta tarea no toca esos archivos.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- No uses `isolation: "worktree"` para tus subagentes.
- Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- La mezcla espera la orden del orquestador.
- Sonnet organiza y revisa. Haiku construye cada parte. Cada parte empieza con un test en rojo.
- **El builder arregla los defectos de Root que encuentra en esta tarea, por P121 a y P122 a.** Si un arreglo pide un archivo fuera de la tabla, se detiene y lo anota.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta de su worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de abajo. Un archivo fuera de la tabla frena el commit.
- **Temporales de subagentes.** Ningún subagente deja carpetas ni archivos fuera de su worktree, tampoco en `/tmp`.
- **Un commit por parte.**

## Por qué

Root mide su validez sobre 13 pares de D4. Z9 encuentra 5 de 13 pares sin juez.
Dos pares más pueden caer con arreglos de la mutación, sin gastar API:
- **chrono-557bcd5f44:** Pruebas sale sin veredicto con "el reporte no trae el mutante pedido". Con Z12, el mutante pedido era `delete !` en la línea 368. Con Z15, el pedido es otro mutante de `unix.rs:108`. La Sección 0 trae los dos nombres.
- **toml-9aacd69aa2 y tracing-5cd4b57142:** Pruebas da "el cambio no tiene código que mutar". cargo-mutants pone el mutante "reemplazar el cuerpo" en la línea de la firma. `dentro_del_cambio` mira solo esa línea, y el defecto está una o dos líneas abajo.
Aparte, una suspensión de la laptop entró en una corrida de Eficiencia. La mediana la absorbió, pero Root no la vio.

## Qué construís

### Parte 1. R4: el mutante pedido que falta

- **El diagnóstico va primero.** Leé los dos archivos de `tests/fixtures/mutacion/chrono-557b/`. Compará el nombre pedido con los nombres del reporte.
- **Las causas a descartar, en este orden:**
  1. el nombre del listado y el del reporte difieren en un carácter, un espacio o la columna;
  2. el filtro `-F` de `filtro_de` no calza con ese nombre, aunque `escapar_regex` lo escape;
  3. cargo-mutants no corre ese mutante en el reporte por una razón propia, por ejemplo un mutante duplicado.
- **El arreglo depende de la causa:**
  - Si es la 1 o la 2, arreglá la comparación o el filtro en `mutacion.rs`. El mutante pedido tiene que llegar a la muestra.
  - Si es la 3, Root no puede pedir ese mutante. `primer_faltante` no debe dejar sin veredicto a todo Pruebas por un mutante que cargo-mutants nunca corre. El faltante va a `fuera_de_la_muestra` con un aviso, y el resto de la muestra se mide.
- **El test en rojo sale del fixture:** `parsear_outcomes` con el reporte real y los pedidos reales da hoy "el reporte no trae el mutante pedido". Después del arreglo, da un valor.
- **Si el diagnóstico no cae en ninguna de las tres causas,** detenete en esta parte. Anotá lo que viste en el informe y seguí con las otras partes.

### Parte 2. R5: los mutantes de cuerpo de función

**Esta parte se construye solo si la Sección 0 dice "R5: entra = sí".**

- **El caso:** Pruebas da hoy `no_aplica` con `MOTIVO_SIN_CODIGO_CAMBIO`, "el cambio no tiene código que mutar".
- **Solo en ese caso,** Root busca mutantes de cuerpo de función: los que reemplazan el cuerpo entero. En el listado de cargo-mutants traen un `genre` propio. Confirmalo con el fixture.
- **Un mutante de cuerpo entra a la muestra** si su `span` cubre una línea cambiada. El `span` va de `start.line` a `end.line`.
- **La muestra de los demás casos no cambia.** Un cambio con mutantes por línea sigue igual que hoy, byte a byte.
- **El hallazgo de un mutante de cuerpo vivo** sale en la línea cambiada que cubre su `span`, no en la línea de la firma. Si cubre varias, va la primera. El detalle dice que es un mutante de cuerpo.
- **Si el listado no trae `end`,** el mutante no entra. Nunca supongas el fin de una función.
- **Los tests:**
  - con el fixture, un cambio en la línea 19 de una función que empieza en la 17 entra a la muestra;
  - un cambio fuera del `span` no entra;
  - un cambio con mutantes por línea no suma mutantes de cuerpo;
  - un mutante sin `end` no entra;
  - el hallazgo cae en la línea cambiada.

### Parte 3. D: la suspensión del host en Eficiencia

- **La regla.** Cada corrida medida lee dos relojes al inicio y al fin:
  - el monotónico, con `Instant`; en Linux es `CLOCK_MONOTONIC` y no avanza durante una suspensión;
  - el de arranque, con el primer campo de `/proc/uptime`; equivale a `CLOCK_BOOTTIME` y sí avanza durante una suspensión.
- **Si el avance del de arranque supera al del monotónico en más de 1 s,** la corrida se descarta. Su valor no entra a la serie, y el veredicto suma el aviso `"corrida descartada: el host se suspendió <n> s"`.
- **Si una serie queda con menos de la mitad de sus corridas,** esa serie da el error `"el host se suspendió"`. Si todas las series de Eficiencia quedan así, Eficiencia queda sin veredicto con ese motivo.
- **Dónde:** en `Vigilancia::correr` de `eficiencia.rs`, o en una función que la envuelve. El chequeo corre siempre, con o sin fuente de carga.
- **No uses la razón entre reloj y CPU.** Un test con E/S o con `sleep` tiene reloj mucho mayor que CPU, y esa regla lo descartaría.
- **Los relojes se inyectan.** Un trait chico, con una implementación real y una falsa para los tests.
- **Sin dependencias nuevas.** No sumes `libc` ni `nix`.
- **Los tests:**
  - una corrida sin salto entra a la serie;
  - un salto de 0,5 s no descarta;
  - un salto de 5 s descarta y da el aviso;
  - con 4 de las 10 corridas de `CORRIDAS_TESTS` válidas, la serie da el error; con 5, la serie se mide;
  - con `CORRIDAS_COMPILACION_DE_CASO = 1` y esa corrida descartada, la serie da el error;
  - con todas las series en error, Eficiencia queda sin veredicto con el motivo;
  - un `/proc/uptime` ilegible no descarta nada y da un aviso.

## Tabla de archivos

| Parte | Podés tocar |
|---|---|
| 1 | `src/oracle/mutacion.rs`; `tests/fixtures/mutacion/chrono-557b/`, solo para leer |
| 2 | `src/oracle/mutacion.rs`; `tests/fixtures/mutacion/cuerpo/`, solo para leer |
| 3 | `src/oracle/eficiencia.rs` |
| Informe | `docs/builds/informe-local-192.md` |

- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **No toques:** `src/oracle/mod.rs`, `src/oracle/revisor.rs`, `src/oracle/validez.rs`, `src/oracle/informe.rs`, `src/oracle/juez.rs`, `src/oracle/calibra.rs`, `src/oracle/calibra/`, `src/oracle/perfiles/`, `src/cli.rs`, `src/lib.rs`, `src/corre/`, `src/observe/`, `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- Antes de cambiar una firma, uní `codegraph callers <nombre>` con `grep -w <nombre>`. Corré `codegraph sync` antes. Si `codegraph` no existe, decilo en el informe y usá `grep -w` en todo el repo.

## Invariantes

- **Ninguna huella de calibración cambia.** No subas `version_de_sondas`. Si una huella sube, detenete y anotalo.
- **La Parte 2 actúa solo en el caso "el cambio no tiene código que mutar".** Toda otra muestra sale igual que en Z15.
- **La Parte 3 no cambia nada sin suspensión.** Sin salto de relojes, Eficiencia sale igual que en Z15.
- **El esquema del veredicto no cambia.** Los avisos y los motivos son texto.
- **El revisor de la Tarea 193 no cambia.** Un mutante de cuerpo no cuenta como "la mutación alcanza" una línea cambiada, porque su línea es la de la firma. Si tu cambio altera ese cálculo, detenete y anotalo.
- **Sin dependencias nuevas.**

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a cargo-mutants real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan los fixtures y los ejecutores falsos.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No leas `~/.cache/root-wt/`, `oculto/`, `con_tests/`, `junit/` ni archivos `.sellado*`.

## Informe

Al terminar, escribí `docs/builds/informe-local-192.md` con estas secciones:
1. **Commits,** con su parte.
2. **El diagnóstico de R4:** la causa, con el nombre pedido y el del reporte.
3. **Rojo y verde** de cada test.
4. **Llamadores revisados** de cada firma cambiada, con `grep -w`.
5. **Suite:** el resultado de `tools/test-seguro.sh`.
6. **Qué quedó sin probar,** con su motivo.
7. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

Después, el orquestador mezcla la 192 y corre `validar` sobre chrono, toml y tracing-5cd4, como dice la vuelta 146.
