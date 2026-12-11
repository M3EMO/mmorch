# Brief de la Tarea 195 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 146.

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde Z12 = `752794bc`, en `claude/root-e7813e`.** Z12 ya trae las Tareas 191, 193, 194 y 190.
- Trabajá en una rama nueva: `laptop/tarea-195`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- **La Tarea 192 puede construirse a la vez.** Toca `mutacion.rs` y `eficiencia.rs`. Esta tarea no toca esos archivos.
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

La Tarea 193 construyó el revisor del cambio. El revisor decide solo después de calibrar sobre D5.
D5 tiene cerca de 88 pares. `validar` corre `evaluar` entero en cada lado, con tests y mutación. Eso pide de 200 a 280 horas de podman.
El usuario eligió esto en P153: "a) Solo revisor en D5 (Recommended)". D5 mide solo al revisor. La pérdida del ruteo se mide en D4.
El usuario eligió esto en P152: el ajuste corre por cupo, y el final y D4 corren por API.
Hoy `JuezProveedor` rechaza la vía cupo. Por eso el revisor no tiene camino por cupo.
Esta tarea suma dos cosas: un modo que corre solo el revisor, y un camino por cupo que intercambia archivos.

## Qué construís

### Parte 1. El modo solo revisor

- **Una opción nueva: `--solo-revisor`,** en `r00t oraculo evaluar` y en `r00t oraculo validar`.
- **Qué corre:** solo el revisor, sobre todos los trozos de impacto medio y alto. Equivale a `--revisor-todo` sin mutación.
- **Qué no corre:** la descarga, los tests, la mutación, las sondas, el juez de rúbricas y el contenedor. El modo no llama a podman.
- **Qué lee:** `bootstrap/` de la tarea, el repo del lado sin copiarlo, el `SPEC.md` y los requisitos. Lee el repo en solo lectura.
- **El veredicto:**
  - cada dimensión queda sin veredicto con el motivo `"solo revisor: calibración del revisor"`;
  - la decisión no es `listo`; usá el camino de un corte, como `veredicto_de_corte`;
  - los hallazgos, `cobertura_revisor` y `huella_revisor` salen como con `--revisor`.
- **Sin `[ruteo.revisa]` ni `--revisor-cupo`,** el modo sale con código 2 y un mensaje claro.
- **En `validar --solo-revisor`:**
  - el orden, el recall general y los kappas salen "sin medir", con el motivo `"solo revisor"`;
  - `recall_por_fuente.revisor`, `fp_control_revisor` y `orden_revisor` se calculan como hoy;
  - `--calibrar-revisor` funciona igual.
- **Los tests:**
  - `evaluar --solo-revisor` con un `ModeloJuez` falso da el hallazgo y no llama al ejecutor de contenedores;
  - el veredicto no da `listo` y cada dimensión trae el motivo;
  - `validar --solo-revisor` sobre un `casos` de juguete da las tres métricas del revisor y el orden sin medir.

### Parte 2. Los focos del brazo

- **Una opción nueva: `--revisor-focos`,** con los valores `ruteo`, `general` y `cuatro`. El default es `ruteo`.
- **Solo vale con `--solo-revisor`.** Con otro modo, clap la rechaza.
- **`ruteo`:** la tabla de la Tarea 193. Medio pide una llamada general. Alto pide cuatro focos.
- **`general`:** todo trozo medio o alto pide una llamada con foco general. Es el brazo H1.
- **`cuatro`:** todo trozo medio o alto pide los cuatro focos. Es el brazo H4.
- **La huella.** Con `ruteo`, `huella_del_revisor` da el mismo valor que hoy, byte a byte. Con `general` o `cuatro`, la huella suma una línea `focos=<valor>`.
- **Los tests:**
  - con `ruteo`, la huella es igual a la de Z12 para el mismo modelo;
  - con `general`, un trozo alto pide una llamada;
  - con `cuatro`, un trozo medio pide cuatro llamadas;
  - las tres huellas son distintas entre sí.

### Parte 3. El camino por cupo, con archivos

- **Una opción nueva: `--revisor-cupo <dir>`.** Solo vale con `--solo-revisor`. Con otro modo, clap la rechaza.
- **Una opción nueva: `--revisor-cupo-modelo <alias>`.** El default es `haiku`.
- **Un módulo nuevo: `src/oracle/revisor_cupo.rs`.** Implementa `ModeloJuez` con archivos.
- **Cada llamada tiene una clave:** los primeros 16 caracteres hex del SHA-256 del sistema, un `\n` y el usuario.
- **`consultar` hace esto:**
  1. Si existe `<dir>/respuestas/<clave>.txt`, devuelve su texto como respuesta, con `costo_usd = 0`.
  2. Si no existe, escribe `<dir>/pedidos/<clave>.json` y devuelve un error `pendiente`.
- **El pedido** es un JSON con `clave`, `sistema`, `usuario`, `modelo` y `max_tokens`. Se escribe en un archivo temporal y después se renombra.
- **La marca de cada llamada es determinista en este modo.** Es el SHA-256 del usuario armado con una marca vacía, en hex, 16 caracteres. Así el mismo trozo da la misma clave en dos pasadas. El código revisado no puede predecir el hash de su propio texto.
- **El modelo del hallazgo** es `cupo:<alias>`, por ejemplo `cupo:haiku`. La huella usa ese nombre. Así una huella del cupo nunca coincide con la huella de la API, y la compuerta de la Tarea 193 no se abre con una calibración por cupo.
- **El tope por lado no aplica.** El peor caso de una llamada por cupo vale 0.
- **Una pasada con pedidos pendientes:**
  - `evaluar` sale con código 4 y dice cuántos pedidos faltan y en qué carpeta están;
  - `validar` evalúa todos los lados, junta los pendientes y después sale con código 4;
  - un veredicto con pendientes no se guarda en `veredictos/`. Así la pasada siguiente lo calcula de nuevo.
- **Una pasada sin pendientes** guarda los veredictos y sale como siempre.
- **Los tests:**
  - la primera pasada escribe los pedidos y sale con 4;
  - con las respuestas escritas, la segunda pasada da el veredicto con los hallazgos;
  - la misma entrada da la misma clave en dos pasadas;
  - un comentario de inyección en el código no cambia el sistema del pedido;
  - un veredicto con pendientes no aparece en `veredictos/`.

### Parte 4. El guion del orquestador

- **Un guion nuevo: `tools/revisor-cupo.sh <dir>`.** Lo corre el orquestador, no Root.
- **Para cada `pedidos/<clave>.json` sin `respuestas/<clave>.txt`,** el guion llama a `claude -p` así:
  - el usuario entra por la entrada estándar;
  - `--system-prompt` lleva el sistema del pedido;
  - `--model` lleva el modelo del pedido;
  - `--output-format json`, `--max-turns 1` y `--strict-mcp-config`;
  - sin herramientas: `--tools ""`;
  - el directorio de trabajo es `<dir>/vacio`, una carpeta vacía.
- **La respuesta** es el campo `result` del JSON de `claude`. Va a un temporal y después se renombra a `respuestas/<clave>.txt`.
- **Un fallo** se reintenta 2 veces. Si sigue, el guion pasa al pedido siguiente y lo anota en `<dir>/fallos.txt`.
- **El guion sale con 0** si no queda ningún pedido sin respuesta. Si queda alguno, sale con 1.
- **El guion lee el JSON con `python3 -I`.** No usa `jq`.
- **El guion corre los pedidos de a uno.** No corre en paralelo.
- **Los tests:** un `claude` falso en el `PATH` del test.
  - Escribe la respuesta y deja `fallos.txt` vacío.
  - Un `claude` que falla 3 veces deja el pedido en `fallos.txt` y el guion sale con 1.
  - El `claude` falso recibe `--tools ""` y `--system-prompt`, y corre en `vacio/`.

### Parte 5. El fallo del modelo en la cobertura

- **Hoy un error del modelo marca sus trozos como `SaltadoPorTope`.** El informe 193 lo dice en su pregunta 7. Ese nombre esconde el fallo.
- **`EstadoTrozo` suma la variante `SaltadoPorFallo`.** Un error del modelo, o un pendiente del cupo, marca sus trozos así.
- **El tope sigue con `SaltadoPorTope`.** Solo cambia el caso del error.
- **`validar --calibrar-revisor` da `pasa = false` en dos casos nuevos:**
  - algún veredicto trae un trozo `SaltadoPorFallo`; el motivo dice cuántos lados;
  - la huella común viene de un modelo `cupo:`; el motivo dice `"calibración por cupo: el final corre por API (P152 a)"`.
- **Los tests:**
  - un error del modelo da `SaltadoPorFallo`;
  - el tope sigue dando `SaltadoPorTope`;
  - un veredicto viejo con `SaltadoPorTope` sigue leyéndose;
  - cada caso nuevo de `pasa = false`, con su motivo.

### Parte 6. Las citas cortas

- **Hoy `cita_en_archivo` exige 8 caracteres alfanuméricos.** El informe 193 lo dice en su pregunta 8. Una línea como `x = 1;` nunca pasa el gate.
- **Los inyectados de D5 cambian literales.** Muchas de esas líneas son cortas. El gate de hoy baja el recall del revisor ahí.
- **La regla nueva, solo en `revisor.rs`:** una cita de menos de 8 caracteres alfanuméricos pasa si es igual a la línea entera sin los blancos de los bordes, y si la línea es una línea cambiada.
- **No toques `evidencia.rs`.** El juez y `auditar` siguen con la regla de hoy.
- **Los tests:**
  - `x = 1;` sobre una línea cambiada igual pasa;
  - `x = 1` sobre `let x = 1;` no pasa;
  - `x = 1;` sobre una línea sin cambio no pasa.

### Parte 7. `--calibrar-revisor` pide un revisor

- **Hoy `--calibrar-revisor` sin `--revisor` corre sin revisor y escribe `pasa = false`.** El informe 193 lo dice en su pregunta 12.
- **El cambio:** clap exige `--revisor`, `--revisor-todo` o `--solo-revisor` junto con `--calibrar-revisor`.
- **Los tests:** sin ninguno de los tres, clap sale con código 2. Con cualquiera, parsea.

## Tabla de archivos

| Parte | Podés tocar |
|---|---|
| 1 | `src/oracle/mod.rs`; `src/oracle/validez.rs`; `src/cli.rs` y `src/lib.rs`, solo `--solo-revisor` |
| 2 | `src/oracle/revisor.rs`; `src/cli.rs` y `src/lib.rs`, solo `--revisor-focos` |
| 3 | `src/oracle/revisor_cupo.rs` (nuevo); en `src/oracle/mod.rs`, solo el registro del módulo y el cableado; `src/oracle/revisor.rs`, solo la marca determinista; `src/oracle/validez.rs`, solo los pendientes; `src/cli.rs` y `src/lib.rs`, solo las dos opciones del cupo |
| 4 | `tools/revisor-cupo.sh` (nuevo); un archivo nuevo de tests en `tests/` |
| 5 | `src/oracle/revisor.rs`; `src/oracle/validez.rs` |
| 6 | `src/oracle/revisor.rs` |
| 7 | `src/cli.rs` |
| Todas | `docs/interfaces.md`, solo regenerado con `ROOT_ACTUALIZAR_SNAPSHOT=1 cargo test --test interfaces` |
| Informe | `docs/builds/informe-local-195.md` |

- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **Un `match` sobre `EstadoTrozo`** en otro archivo puede sumar el brazo de `SaltadoPorFallo`. Solo ese brazo. Anotá cada uno.
- **No toques:** `src/oracle/juez.rs`, `src/oracle/evidencia.rs`, `src/oracle/informe.rs`, `src/oracle/calibra.rs`, `src/oracle/calibra/`, `src/oracle/mutacion.rs`, `src/oracle/eficiencia.rs`, `src/oracle/perfiles/`, `src/corre/`, `src/observe/`, `src/proveedores/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`. En `tools/`, solo el guion nuevo.
- **`JuezProveedor` sigue rechazando la vía cupo.** El cupo del revisor pasa por archivos, no por `JuezProveedor`.
- **El prompt del revisor no cambia ni en un byte.** El prompt del juez tampoco.
- Antes de cambiar una firma, uní `codegraph callers <nombre>` con `grep -w <nombre>`. Corré `codegraph sync` antes. Si `codegraph` no existe, decilo en el informe y usá `grep -w` en todo el repo.

## Invariantes

- **Ninguna huella de calibración cambia.** No subas `version_de_sondas`. Si una huella sube, detenete y anotalo.
- **Sin las opciones nuevas, Root se comporta como en Z12.** El veredicto sale igual byte a byte.
- **`huella_del_revisor` con focos `ruteo` da el mismo valor que en Z12.**
- **El revisor solo puede bajar.** Ningún hallazgo del revisor sube un puntaje o mejora una decisión.
- **`evaluar` nunca lee `defectos.toml`.** El modo solo revisor tampoco.
- **El modo solo revisor nunca llama a podman.** Un test lo fija con un ejecutor falso que falla si lo llaman.
- **El esquema del veredicto suma solo** la variante `SaltadoPorFallo`. `validez.json` no suma claves.
- **Sin dependencias nuevas.**

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a cargo-mutants real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan modelos y ejecutores falsos.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No leas `~/.cache/root-wt/`, `oculto/`, `con_tests/`, `junit/` ni archivos `.sellado*`.

## Informe

Al terminar, escribí `docs/builds/informe-local-195.md` con estas secciones:
1. **Commits,** con su parte.
2. **Rojo y verde** de cada test.
3. **Llamadores revisados** de cada firma cambiada, con `grep -w`.
4. **Cada `match` sobre `EstadoTrozo`** que sumó un brazo, con su archivo y línea.
5. **La huella del revisor** con `claude-haiku-5-5` y focos `ruteo`, y la de `cupo:haiku` con focos `general` y `cuatro`.
6. **Suite:** el resultado de `tools/test-seguro.sh`.
7. **Qué quedó sin probar,** con su motivo.
8. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

Después, el orquestador congela la 195 y sigue los pasos de la vuelta 146.
