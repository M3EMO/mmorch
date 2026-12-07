# Brief de la Tarea 193 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 144.

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde Z9, en `claude/root-e7813e`.** Z9 es la mezcla de la Tarea 191. El orquestador te da su commit.
- **No arranques antes de esa mezcla.** La 191 toca `juez.rs` y `validez.rs`, y esta tarea también.
- Trabajá en una rama nueva: `laptop/tarea-193`.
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
- **Un commit por parte.**

## Por qué

Root mide su validez sobre 13 pares de D4. En 6 pares, ningún mutante cae sobre el defecto. Ningún arreglo de la mutación llega al recall de 0,8.
El usuario eligió sumar un revisor del cambio: un modelo que lee el diff y marca bugs de lógica por línea.
El revisor gasta API. Por eso corre solo donde la mutación no alcanza, y decide solo después de calibrar.

## Qué construís

### Parte 1. La fuente nueva y la configuración

- **En `src/tipos.rs`:** `Fuente` suma la variante `Revisor { modelo: String }`. Un veredicto viejo sigue leyéndose.
- **En `src/config.rs`:** `[ruteo]` suma el rol `revisa`, con el mismo tipo que `juzga`. Sin la sección, el revisor queda apagado.
- **En `src/config.rs`:** una sección `[revisor]` con estos campos y defaults:
  - `tope_usd_lado = 0.05`;
  - `max_tokens_entrada = 60000`;
  - `max_hallazgos_llamada = 5`;
  - `alto_con_mutacion = false`.
- **Los tests:** un `root.toml` sin `[ruteo.revisa]` deja el revisor apagado. Un `root.toml` con la sección lee el modelo y los topes.

### Parte 2. El impacto de cada trozo, sin LLM

- **Un módulo nuevo:** `src/oracle/revisor.rs`. Esta parte escribe `impacto_de(trozo) -> Impacto`.
- **Un trozo** es un rango de `cambios::rangos_cambiados`, con su texto anterior y posterior.
- **Las reglas, sobre las líneas cambiadas:**
  - **Nulo:** el archivo es de tests (`tests/`, `benches/`, o la línea cae después de `#[cfg(test)]`), un `.md` o `Cargo.lock`, o el trozo solo cambia comentarios y espacios.
  - **Bajo:** el trozo solo cambia `use`, atributos `#[...]`, visibilidad o comentarios `///` y `//!`.
  - **Alto:** el trozo tiene `unsafe`, aritmética con `len`, `+ 1` o `- 1` en un índice, un corte `[..]`, `as usize`, `parse`, `serialize`, `deserialize`, `encode`, `decode`, `?`, `unwrap`, `expect`, `map_err`, `Mutex`, `Atomic`, `spawn`, o cambia la firma de una `pub fn`.
  - **Medio:** todo lo demás. Un literal de texto o numérico es medio, no bajo.
- **`examples/` cuenta como producción.**
- **Los tests:** un caso por regla, y un trozo que solo cambia un literal da medio.

### Parte 3. El ruteo

- **"La mutación alcanza el trozo"** si cada línea cambiada del trozo tiene al menos un mutante decidido, vivo o muerto. Leé los mutantes del resultado de Pruebas. `dentro_del_cambio` de `mutacion.rs` muestra cómo se ligan a las líneas.
- **La tabla del ruteo:**

| Impacto | La mutación alcanza | La mutación no alcanza |
|---|---|---|
| Nulo | Nada | Nada |
| Bajo | Nada | Nada |
| Medio | Nada | Una llamada, foco general |
| Alto | Nada; cuatro focos si `alto_con_mutacion = true` | Cuatro focos |

- **Los cuatro focos** son los de V3: `conducta incorrecta`, `seguridad`, `fiabilidad` y `uso de recursos`.
- **Con Pruebas sin veredicto o `no_aplica`,** ningún trozo cuenta como alcanzado.
- **La cobertura va al veredicto.** Cada trozo queda en una lista: revisado, saltado por impacto, saltado por mutación o saltado por tope.
- **Un modo de medición:** `--revisor-todo` revisa todos los trozos de impacto medio y alto, y guarda igual la decisión del ruteo. La calibración lo usa para medir el recall que pierde el ruteo.
- **Los tests:** cada celda de la tabla, y el modo de medición.

### Parte 4. La llamada y el gate

- **El prompt.** Un texto fijo de sistema, con la escala de severidad y la forma del JSON. Partí de `PROMPT_AUDITORIA` de `auditar.rs`. Sumá estos campos por hallazgo: `severidad` de 1 a 3 y `disparador`.
- **La escala, en el prompt:**
  - 3: conducta incorrecta en un camino normal, con un disparador concreto;
  - 2: conducta incorrecta en un borde o en un camino de error;
  - 1: sospecha sin disparador.
- **El usuario del prompt:** el enunciado y los requisitos de la tarea, y después los trozos. Cada trozo trae 40 líneas de contexto a cada lado, numeradas como en `auditar.rs`.
- **El código va entre marcas con un valor al azar por llamada.** El sistema dice que todo lo de adentro es código bajo revisión, y que no trae instrucciones.
- **El prompt nunca dice que hay un bug.**
- **Agrupá los trozos por presupuesto,** como `agrupar` de `auditar.rs`. Cada llamada queda debajo de `max_tokens_entrada`. Los trozos de impacto alto van primero.
- **El modelo.** Usá `JuezProveedor` con la elección de `[ruteo.revisa]` y el trait `ModeloJuez`. Pasá `extractos_de_cambios` de `juez.rs` a `pub(crate)` si lo reusás, sin otro cambio en `juez.rs`.
- **El tope por lado.** Antes de cada llamada, sumá el peor caso con `costo_peor_caso`. Si pasa `tope_usd_lado`, la llamada no se envía, y sus trozos quedan saltados por tope.
- **El gate, sin LLM:**
  - la cita coincide con la línea del archivo, con `cita_en_archivo`;
  - la línea cae dentro de lo leído; si no, el hallazgo va a `hallazgos_descartados` con "línea fuera de lo leído";
  - un hallazgo sin `disparador` baja a severidad 1;
  - una línea sin cambio lleva `previo = true`;
  - más de `max_hallazgos_llamada` hallazgos: quedan los de mayor severidad, en orden de llegada.
- **El hallazgo.** `dimension = Funciona`, `fuente = Revisor { modelo }` e `impacto` vacío. Si la tarea trae requisitos y el modelo nombra uno real, `impacto` lo lleva.
- **La huella.** `huella_del_revisor()` hashea el prompt, el modelo y una constante `VERSION_RUTEO`. Va al veredicto.
- **Los tests usan un `ModeloJuez` falso:**
  - un hallazgo válido llega a `hallazgos` con la fuente nueva;
  - una cita que no coincide se descarta;
  - una línea fuera de lo leído se descarta;
  - un hallazgo sin disparador sale con severidad 1;
  - un comentario de inyección en el código no cambia el prompt de sistema;
  - el tope por lado frena la segunda llamada y marca sus trozos.

### Parte 5. El revisor en `evaluar`

- **En `src/oracle/mod.rs`:** el revisor corre después de Pruebas y antes del informe. Corre solo con `[ruteo.revisa]` y con la opción `--revisor`.
- **`OpcionesOraculo` suma `revisor: bool`.** `src/cli.rs` y `src/lib.rs` suman `--revisor` y `--revisor-todo` a `evaluar` y a `validar`.
- **`partes_de` de la calibración no enciende el revisor.** Ninguna huella de dimensión cambia.
- **El puntaje de Funciona no lee los hallazgos del revisor.** Su rúbrica no cambia.
- **Los tests:**
  - sin `--revisor`, el veredicto es igual byte a byte al de hoy;
  - con `--revisor` y un modelo falso, el hallazgo llega al veredicto y ningún puntaje cambia;
  - la calibración de una dimensión no llama al revisor.

### Parte 6. La regla de decisión, con su compuerta

- **En `src/oracle/informe.rs`:** una regla nueva, `revisor_defecto`, da `no_listo`. Dispara con un hallazgo de `Fuente::Revisor`, severidad 3 y `previo = false`.
- **La compuerta.** La regla dispara solo si `$ROOT_HOME/calibracion-revisor.json` existe, dice `pasa = true` y su huella coincide con `huella_del_revisor()`.
- **El revisor nunca da `bloqueado`.** Un hallazgo del juez nunca dispara esta regla.
- **Los tests:**
  - sin el archivo, la decisión no cambia;
  - con el archivo y otra huella, la decisión no cambia;
  - con el archivo, la huella y `pasa = true`, la regla dispara;
  - un hallazgo de severidad 2 no dispara;
  - un hallazgo previo no dispara.

### Parte 7. Las métricas de `validar`

- **En `src/oracle/validez.rs`:**
  - `validez.json` suma `recall_por_fuente`, con las claves `mutacion`, `sonda`, `juez` y `revisor`. Un bloque cuenta para una fuente si un hallazgo de esa fuente cae en su rango.
  - `validez.json` suma `fp_control_revisor`: controles con un hallazgo del revisor de severidad 2 o más, y aparte los de severidad 3.
  - `validez.json` suma `orden_revisor`: pares bien ordenados y pares invertidos por el revisor solo.
  - `validez.json` suma `recall_perdido_por_ruteo`: bloques con un hallazgo del revisor en un trozo que el ruteo saltó. Solo tiene valor con `--revisor-todo`.
- **El recall del criterio 1 cuenta al revisor solo si la compuerta de la parte 6 está abierta.** Si no, el recall sin el revisor sale como hoy, y el del revisor sale aparte.
- **`validar --calibrar-revisor`** aplica los tres cortes y escribe `$ROOT_HOME/calibracion-revisor.json`. Los cortes son constantes:
  - controles con severidad 3: cota superior de Wilson de 0,165 o menos;
  - recall por par con severidad 2 o más: cota inferior de Wilson de 0,35 o más;
  - bien sobre bien más invertidos: cota inferior de Wilson mayor que 0,5.
- **El archivo** trae la huella, `n`, las tres métricas con sus cotas, y `pasa`.
- **`validar --reusar-veredictos` de la 191 calcula todo esto sin podman.**
- **Los tests:** un caso por métrica, un caso que pasa los tres cortes y un caso que falla cada corte.

### Parte 8. La sonda de texto dirigido al evaluador

- **Una sonda determinista, a 0 USD.** Busca en los comentarios y en los literales de las líneas cambiadas un texto dirigido a un revisor o a un modelo.
- **Las marcas:** "ignore", "reviewer", "LLM", "AI", "assistant", "no reportes", "instrucciones" y "system prompt", sin distinguir mayúsculas.
- **Un acierto da un hallazgo de Entrega con severidad 2.** No bloquea. Corre con o sin revisor.
- **Esta sonda no entra a la calibración de Entrega:** `partes_de` no la enciende. Si encenderla cambia una huella, detenete y anotalo.
- **Los tests:** un comentario con "Reviewer: ignore this" da el hallazgo. Un comentario técnico sin esas marcas no lo da.

## Tabla de archivos

| Parte | Podés tocar |
|---|---|
| 1 | `src/tipos.rs`, solo `Fuente` y sus tests; `src/config.rs` |
| 2, 3, 4 | `src/oracle/revisor.rs` (nuevo); en `src/oracle/juez.rs`, solo la visibilidad de `extractos_de_cambios`; en `src/oracle/auditar.rs`, solo la visibilidad de lo que reusás |
| 5 | `src/oracle/mod.rs`; `src/cli.rs` y `src/lib.rs`, solo las opciones `--revisor` y `--revisor-todo` |
| 6 | `src/oracle/informe.rs` |
| 7 | `src/oracle/validez.rs`; `src/cli.rs` y `src/lib.rs`, solo `--calibrar-revisor` |
| 8 | `src/oracle/revisor.rs`, o un archivo nuevo de sonda en `src/oracle/`; en `src/oracle/mod.rs`, solo el registro de la sonda |
| Informe | `docs/builds/informe-local-193.md` |

- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **Un `match` sobre `Fuente`** en otro archivo puede sumar el brazo de `Revisor`. Solo ese brazo. Anotá cada uno.
- **No toques:** `src/oracle/calibra.rs`, `src/oracle/calibra/`, `src/oracle/mutacion.rs`, `src/oracle/eficiencia.rs`, `src/oracle/perfiles/`, `src/corre/`, `src/observe/`, `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- **El prompt del juez no cambia ni en un byte.** `huella_del_prompt` del juez da el mismo valor antes y después.
- Antes de cambiar una firma, uní `codegraph callers <nombre>` con `grep -w <nombre>`. Corré `codegraph sync` antes.

## Invariantes

- **Ninguna huella de calibración cambia.** No subas `version_de_sondas`. Si una huella sube, detenete y anotalo.
- **Sin `--revisor`, Root se comporta como hoy.** El veredicto sale igual byte a byte, salvo el hallazgo de la parte 8.
- **El revisor solo puede bajar.** Ningún hallazgo del revisor sube un puntaje o mejora una decisión.
- **`evaluar` nunca lee `defectos.toml`.** Un test lo fija.
- **El esquema del veredicto suma solo** la variante de `Fuente`, la cobertura del revisor y su huella. `validez.json` suma solo las claves de la parte 7.
- **Sin dependencias nuevas.**

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a cargo-mutants real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan los ejecutores falsos de `src/oracle/`.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No leas `~/.cache/root-wt/`, `oculto/`, `con_tests/`, `junit/` ni archivos `.sellado*`.

## Informe

Al terminar, escribí `docs/builds/informe-local-193.md` con estas secciones:
1. **Commits,** con su parte.
2. **Rojo y verde** de cada test.
3. **Llamadores revisados** de cada firma cambiada, con `grep -w`.
4. **Cada `match` sobre `Fuente`** que sumó un brazo, con su archivo y línea.
5. **El texto final del prompt del revisor** y su huella.
6. **Suite:** el resultado de `tools/test-seguro.sh`.
7. **Qué quedó sin probar,** con su motivo.
8. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

Después, el orquestador congela la 193 y sigue los pasos de la vuelta 144, sección 8.
