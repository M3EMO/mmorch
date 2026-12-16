# Brief de la Tarea 202 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 155 (secciones 4 y 5) y vuelta 156.

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.
`r00t oraculo validar --casos <dir>` mide si el juicio de Root coincide con el de una persona. Escribe `<dir>/validez.json`.

## Base, rama y roles

- **Arrancá desde Z17, el commit `bfb04eb5`.** Los commits posteriores de `claude/root-e7813e` solo cambian documentos.
- Trabajá en una rama nueva: `laptop/tarea-202`.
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

**El usuario califica 24 paquetes a ciegas, el set gold. Con Z17, `validar` no puede compararlos con Root.**

**Defecto 1: el kappa empareja ítems, y Root no da esos ítems.**
- `medir_kappas` busca el nivel de Root con el id exacto del ítem del formulario (`src/oracle/validez.rs:1863`).
- Las sondas de Root dan un `valor` por dimensión, sin ítems. Completitud da ítems con otros ids.
- Por eso las seis dimensiones calibradas salen "sin pares de niveles".

**Defecto 2: el acuerdo en la decisión exige exactamente 6 paquetes** (`src/oracle/validez.rs:1857`). El set gold tiene 24.

**Defecto 3: un paquete sin decisión de Root cuenta como desacuerdo.** El formulario no acepta `sin_decision`, así que nadie puede coincidir.

**El usuario decidió el arreglo en P160:** "a) Por dimensión, sin Eficiencia (Recommended)".
- El nivel del usuario en una dimensión es el promedio pesado de sus ítems.
- El nivel de Root es su `valor`, llevado a la escala de 0 a 3. El corte de 0,6 no cambia.
- Eficiencia se valida con otro dataset, fuera de este código.
- El acuerdo en la decisión pide 5 de cada 6 paquetes que Root decidió.

## Qué construís

Todo el código vive en `src/oracle/validez.rs`.

### Parte 1. El kappa por dimensión compara dimensiones

1. **`kappa_ponderado` recibe `&[(f64, f64)]`.** La fórmula no cambia: usa la diferencia al cuadrado, dividida por 9.
   - **No redondees los niveles.** Con niveles enteros, el resultado es igual al de Z17.
   - El desacuerdo esperado es el promedio sobre todas las combinaciones de un nivel del usuario y uno de Root.
   - Un valor no finito o fuera de rango da el error de hoy: "hay un nivel fuera de 0 a 3".
   - Sin pares, o con un solo nivel igual en los dos lados, da el mismo error que hoy.
2. **Función nueva: `nivel_del_usuario`.** Da `Option<f64>` para un formulario y una dimensión.
   - Los ítems y sus pesos salen de la rúbrica embebida de la dimensión, no del formulario.
   - El nivel es `Σ peso·nivel / Σ peso`, sobre los ítems con nivel. Es la fórmula de `Rubrica::puntuar`, sin dividir por 3.
   - **Los ítems con nivel deben cubrir dos tercios del peso de la rúbrica.** Usá `super::cubre_dos_tercios`, la regla que Root ya aplica al juez. Debajo de eso, el resultado es `None`.
3. **Función nueva: `nivel_de_root`.** Da `Option<f64>` para un veredicto y una dimensión.
   - El nivel es `3 · valor`. Si el puntaje falta o `sin_valor()` es verdadero, el resultado es `None`.
   - **No mires `calibrada`.** Root no calibra la tarea del set gold, así que sus dimensiones llegan con `calibrada` en falso. La validez mide justo ese valor.
4. **`medir_kappas` arma un par por paquete y por dimensión.** El par entra si los dos niveles existen.
   - Recibe las rúbricas como parámetro. `validar_nucleo` las carga con `rubrica::cargar_embebidas()`.
   - Un error al cargarlas sale como `ErrorOraculo::Infra`.
   - `casos` cuenta paquetes. `umbral` sigue en `UMBRAL_KAPPA`.
5. **Eficiencia sale siempre sin medir en `kappa_dimension`,** aunque el formulario traiga sus niveles y Root tenga valor.
   - Su motivo es: "Eficiencia se valida con commits reales, no con el set gold (P160 a)".
   - Si falta `clave.toml`, o con `--solo-revisor`, el motivo sigue siendo el de hoy.
6. **`kappa_item` sigue como diagnóstico, con un solo cambio:** los ítems de Eficiencia no entran.
   - Sus dos avisos por paquete dicen "no entran al kappa por ítem". Un ítem de Eficiencia no cuenta en ellos.
7. **Hay dos avisos nuevos. Cada uno sale como máximo una vez por dimensión:**
   - "kappa <dimensión>: N paquetes sin nivel del usuario, M sin valor de Root". Sale si algún formulario tiene un nivel en esa dimensión y N o M es mayor que 0.
   - "kappa <dimensión>: <el usuario | Root> da el mismo nivel en los N paquetes; el kappa no puede pasar de 0". Sale con 2 pares o más, si un solo lado no varía.
   - El segundo aviso no cambia `valor` ni `cumple`.

**Tests en rojo:**
- Los tres tests de `kappa_ponderado` que ya existen pasan con los mismos valores: 1,0, 0,9 y error.
- Los pares (0; 0), (1,5; 2) y (3; 3) dan 36/37, cerca de 0,973. Un redondeo del 1,5 a 2 daría 1,0.
- Un nivel 3,1 y un nivel `NaN` dan error.
- Seguridad con secretos 3, dependencias 3, pánico 0 y unsafe 3 da 21/9. Los pesos reales son 3, 3, 2 y 1.
- Sin el nivel de pánico, el mismo caso da 3,0.
- Sin el nivel de secretos, la cobertura es 6 de 9, y hay nivel. Sin secretos y sin unsafe, es 5 de 9, y no hay nivel.
- Un puntaje con `valor` 0,5 y `calibrada` en falso da nivel 1,5.
- Un puntaje con `sin_veredicto` o con `no_aplica` no entra, y el aviso lo cuenta.
- **El caso del set gold:** seis paquetes tienen los cuatro ítems de Seguridad y un veredicto sin ítems. `kappa_dimension` da valor con `casos` 6. Con Z17, ese caso da "sin pares de niveles".
- Eficiencia sale sin medir, con su motivo, aunque los dos lados tengan nivel.
- Los pares (1; 3), (2; 3) y (3; 3) dan kappa 0. Sale el aviso de variación de Root.
- `validez_formulario_a_medio_llenar_no_cuenta_y_avisa` sigue en verde: mide `kappa_item`.

### Parte 2. El formulario nuevo no pide Eficiencia

1. **`texto_formulario_items` saltea la rúbrica de Eficiencia.** Un paquete nuevo no trae sus 3 ítems.
2. **Un formulario viejo con esos ítems se sigue leyendo,** con o sin nivel. Los 24 formularios del set gold son así.
3. Las rúbricas no cambian. Arquitectura, Diseño y Entrega siguen en el formulario.

**Tests:**
- En rojo: con las rúbricas embebidas, el formulario no contiene `eficiencia.` y sí contiene `seguridad.secretos` y `pruebas.mutacion`.
- De regresión, en verde desde el principio: un formulario con `eficiencia.tiempo` en nivel 2 se lee sin error.

### Parte 3. El acuerdo en la decisión cuenta lo que Root decidió

1. **Un paquete entra si el usuario dio decisión y Root decidió.**
   - Root decidió si el informe existe y su decisión no es `SinDecision`. `Bloqueado` es una decisión.
   - Los paquetes que el usuario decidió y Root no, salen de `casos`. Un aviso dice cuántos son.
2. **`cumple` es `6 · aciertos >= 5 · casos`, con enteros.** No compares con un `f32`.
3. **El mínimo es 6 paquetes decididos.** Con menos, `cumple` es `Some(false)`, como hoy, y un aviso lo dice.
4. **Las constantes cambian de nombre.** `PAQUETES_ESPERADOS` pasa a `PAQUETES_MINIMOS`, con valor 6. `ACUERDOS_MINIMOS` pasa a dos enteros: 5 y 6.
5. Si ningún paquete entra, la métrica sale sin medir. El motivo distingue "ningún formulario tiene decisión" de "Root no decidió ningún paquete".
6. `umbral` sigue en `None`. `medir_spearman` no cambia.

**Tests en rojo:**
- 24 formularios, 4 sin decisión de Root y 17 acuerdos dan `casos` 20, `aciertos` 17 y `cumple` verdadero.
- El mismo caso con 16 acuerdos no cumple.
- 24 decididos cumplen con 20 acuerdos y no cumplen con 19.
- Un informe con `SinDecision` y un veredicto sin informe salen los dos de la cuenta.
- 5 paquetes decididos con 5 acuerdos no cumplen, y sale el aviso del mínimo.
- 6 paquetes, todos sin decisión de Root, dan la métrica sin medir con su motivo.
- `validez_decision_5_de_6_cumple` y `validez_decision_4_de_6_no_cumple` siguen en verde sin cambios.

## Llamadores

Antes de cambiar una firma, uní `codegraph callers <nombre>` con `grep -w <nombre>`. Corré `codegraph sync` antes. Si `codegraph` no está instalado, decilo en el informe y usá `grep -w` en todo el repo.
El planner ya vio con `grep -w` en Z17:
- `kappa_ponderado`: `Kappa::de_pares` y 4 llamadas en 3 tests, todo en `src/oracle/validez.rs`.
- `Kappa::de_pares`: `medir_kappas`, dos veces.
- `medir_kappas` y `medir_decision`: `validar_nucleo`.
- `PAQUETES_ESPERADOS` y `ACUERDOS_MINIMOS`: solo `medir_decision`. Son `pub`, y ningún otro archivo las usa.
- `texto_formulario_items`: `preparar_ciego_con`.
- `nivel_de`: `medir_kappas`. `src/oracle/calibra.rs` tiene otra función con el mismo nombre, y esta tarea no la toca.
- `kappa_dimension`: `imprimir_validez` en `src/lib.rs` y `tests/validez.rs`. Siguen igual, con 9 entradas.
- `cubre_dos_tercios` es privada de `src/oracle/mod.rs`. `validez` es su módulo hijo, así que la puede usar sin cambiarla.

## Tabla de archivos

| Parte | Archivo |
|---|---|
| 1 | `src/oracle/validez.rs` |
| 2 | `src/oracle/validez.rs` |
| 3 | `src/oracle/validez.rs` |
| 1 a 3 | `docs/interfaces.md`: la sección "Validez", el renglón de `formulario.toml` y el esquema `validez` regenerado |
| Informe | `docs/builds/informe-local-202.md` |

- Los comentarios de documentación de `Validez` y `Kappa` salen en el esquema. Actualizalos, y regenerá el esquema en el mismo commit. `tests/interfaces.rs` lee `docs/interfaces.md`.
- Un test de otro archivo que lee un literal o una firma que esta tarea cambia se puede editar. Solo el test. Anotalo en el informe.
- **No toques:** `src/tipos.rs`, `src/esquema.rs`, `src/lib.rs`, `src/cli.rs`, `src/track/`, `src/corre/`, `src/aprende.rs`, `src/observe/`, el resto de `src/oracle/`, `rubricas/`, `imagenes/`, `tools/` y `$ROOT_HOME/`.
- Un archivo fuera de la tabla frena el commit. Anotalo en el informe.

## Invariantes

- **Ningún veredicto cambia.** Esta tarea cambia cómo se mide el acuerdo, no cómo juzga Root. Ninguna huella de calibración cambia. No subas `version_de_sondas`.
- **El corte de 0,6 no cambia.** `UMBRAL_KAPPA`, `UMBRAL_RECALL` y `UMBRAL_ORDEN` quedan iguales.
- **El orden, el recall, el Spearman y las medidas del revisor no cambian.**
- **`r00t esquema fila` sale igual que en Z17, byte a byte.** En el esquema `validez` cambian solo descripciones. `VERSION` sigue en 1.
- **Un `validez.json` viejo se sigue leyendo.**
- **Sin dependencias nuevas.**

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan evaluadores falsos.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No leas `~/.cache/root-wt/`, `~/.cache/root/corridas/`, `oculto/`, `con_tests/`, `junit/` ni archivos `.sellado*`. Los tests usan nombres sintéticos.
- **No pidas ni leas las notas del usuario ni las corridas del set gold.** El informe no las necesita.

## Informe

Al terminar, escribí `docs/builds/informe-local-202.md` con estas secciones:
1. **Commits,** con su parte.
2. **Rojo y verde** de cada test.
3. **Llamadores revisados** de cada firma cambiada.
4. **Suite:** el resultado de `tools/test-seguro.sh`.
5. **Esquemas:** el diff de `r00t esquema fila` contra Z17, vacío, y las descripciones que cambiaron en `validez`.
6. **Qué quedó sin probar,** con su motivo.
7. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

Después, el orquestador corre la suite con podman y mezcla la 202 como Z18. Sigue los pasos de la vuelta 156.
