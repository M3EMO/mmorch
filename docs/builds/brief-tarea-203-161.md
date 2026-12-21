# Brief de la Tarea 203 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 159 (sección 3), vuelta 155 (la Tarea 201) y vuelta 161.

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.
`r00t oraculo evaluar` juzga un repo contra una tarea. Mide Eficiencia contra el estado inicial de la tarea, la carpeta `bootstrap/`.

## Base, rama y roles

- **Arrancá desde Z18, el commit `70f4573d`.** Los commits posteriores de `claude/root-e7813e` solo cambian documentos.
- Trabajá en una rama nueva: `laptop/tarea-203`.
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

**Parte 1.** El set gold tiene 24 paquetes. Root y Claude coinciden en la decisión de 9.
- Los 15 desacuerdos salen de una sola regla: `eficiencia_regresion: tiempo_compilacion`.
- El estado inicial de esas tareas casi no tiene código ni tests. Todo producto completo compila de 7 a 11 veces más lento que él.
- Esa comparación no dice nada sobre la eficiencia del producto. Además, premia un perfil con `opt-level = 0`.
- Root ya ve el caso: `tiempo_tests` sale con el motivo "inicial: sin lista de tests" en los 24 paquetes.
- **Decisión del planner (vuelta 159):** sin tests en el estado inicial, Eficiencia queda `no_aplica`, no `sin_veredicto`.
  Una dimensión calibrada sin veredicto deja la decisión en `sin_decision` (P103 a). `no_aplica` no frena la decisión.

**Parte 2, la Tarea 201 (vuelta 155).** El aviso "cargo-mutants corrió N mutantes que no estaban en la muestra" cuenta mal.
- `fuera_de_la_muestra` junta dos grupos: los mutantes que corrieron sin estar pedidos, y los pedidos que no corrieron.
- En chrono, el aviso dice 24 en lugar de 23. El puntaje no cambia, porque los dos grupos quedan fuera.

**Parte 3. El tope por lado del revisor (vuelta 161).** Con la configuración por defecto, el revisor por API no envía ninguna llamada.
- `tope_usd_lado` vale 0,05 por defecto (`src/config.rs:260`).
- El peor caso de una llamada es `INTENTOS_MAX × costo_peor_caso(precio, bytes del prompt, max_tokens)` (`src/oracle/mod.rs:533`).
- Con `claude-haiku-5-5`, 60 000 tokens de entrada y 32 000 de salida, eso da 3 × 0,022 = 0,066 USD. Supera el tope.
- **El primer final por API mandó 0 llamadas.** Los 90 lados quedaron con trozos `saltado_por_tope`.
- **`validar --calibrar-revisor` no lo trató como falla.** Solo `SaltadoPorFallo` suma un motivo (`src/oracle/validez.rs`, cerca de la línea 1660).
  Salió "no pasa" por el recall, en lugar de decir que nadie revisó nada. Una cobertura parcial podría pasar sin aviso.

## Qué construís

### Parte 1. Eficiencia no aplica si el estado inicial no tiene tests

1. **Una constante nueva en `src/oracle/eficiencia.rs`:** `MOTIVO_INICIAL_SIN_TESTS`, con el texto "el estado inicial no tiene tests: Eficiencia no tiene contra qué comparar".
2. **`medir_los_dos_lados` detecta el caso** después de leer las listas, junto al de `inicial_no_compila`.
   - El caso es: el inicial compila, el repo tiene lista, y el inicial no tiene ningún test.
   - **"No tiene ningún test" pide una señal positiva:** `lista.xml` con 0 `testcase`, o la salida de nextest que dice que no hay tests para correr.
     Mirá la versión de nextest en `imagenes/` y su código de salida para ese caso. Citá la fuente en el informe.
   - **Cualquier otro "sin lista de tests" sigue como hoy.** Un plazo vencido o un junit que falta por otra causa no es este caso.
   - En el caso, devolvé `cuatro_sin_valor(MOTIVO_INICIAL_SIN_TESTS)`, sin correr tests ni compilaciones. La `Referencia` guarda el mismo motivo, como en `inicial_no_compila`.
3. **`medir_contra_referencia` respeta el motivo guardado.** Si la referencia trae `MOTIVO_INICIAL_SIN_TESTS`, las cuatro medidas salen sin valor con ese motivo.
4. **`puntaje_de_eficiencia` (`src/oracle/mod.rs`) da `no_aplica` en el caso.**
   - Hoy da `no_aplica` si las cuatro medidas traen `MOTIVO_SIN_LINEA_BASE` y la tarea no tiene `[eficiencia]`. Sumá `MOTIVO_INICIAL_SIN_TESTS` a esa misma regla.
   - Con `[eficiencia]` en la tarea, el banco decide, como hoy.
   - Si las cuatro medidas mezclan los dos motivos, también es `no_aplica`. Usá el primer motivo.
5. **La regla `eficiencia_regresion` no dispara en el caso.** Ya no hay `razon`, así que no hace falta tocar `informe.rs`. Un test lo prueba.
6. **Calibración.** `calibrar` de Eficiencia en una tarea con un inicial sin tests no debe dar una fila con valor.
   - Mirá `motivo_eficiencia_no_aplica` y `fila_no_aplica` en `src/oracle/calibra.rs`. La fila debe quedar `no_aplica` con el motivo nuevo.
   - Si eso pide más que un cambio chico en `calibra.rs`, no lo construyas. Anotalo en "Preguntas para el planner" con lo que encontraste.

**Tests en rojo:**
- Un inicial que compila con 0 tests da las cuatro medidas sin valor, con `MOTIVO_INICIAL_SIN_TESTS`. El ejecutor falso no registra ninguna corrida de tiempo ni de compilación.
- El mismo caso, con la referencia fijada, da lo mismo.
- `puntaje_de_eficiencia` con esas cuatro medidas y sin `[eficiencia]` da `no_aplica` con el motivo nuevo.
- Con `[eficiencia]`, el mismo caso no pasa a `no_aplica`.
- Un informe con Eficiencia `no_aplica` por este motivo no trae `eficiencia_regresion` y puede decir `listo`.
- Un inicial sin `lista.xml` y sin la señal de 0 tests sigue con "inicial: sin lista de tests", como en Z18.

**Tests de regresión, en verde desde el principio:**
- Un inicial con tests da las mismas cuatro medidas que en Z18, con las mismas corridas.
- `eficiencia_con_las_cuatro_medidas_sin_linea_base_es_no_aplica` y `eficiencia_con_un_plazo_vencido_entre_las_sin_linea_base_sigue_sin_veredicto` siguen igual.

### Parte 2. La Tarea 201: los pedidos que no corrieron

1. **`ResultadoMutacion` suma `sin_correr: Vec<String>`,** con `#[serde(default)]`. Son los pedidos que no llegaron al reporte, en el orden de los pedidos.
2. **`fuera_de_la_muestra` guarda solo los mutantes que corrieron sin estar pedidos.** Su comentario de documentación lo dice.
3. `faltantes(pedidos, &del_reporte)` va a `sin_correr` en los dos caminos de `src/oracle/mutacion.rs`: el de `faltan_todos` y el general.
4. **El filtro de la línea 1313 mira `sin_correr`.** Hoy busca los pedidos no corridos en `fuera_de_la_muestra`.
   - Un veredicto viejo no trae `sin_correr`. Ese camino lee una corrida nueva, así que no hace falta compatibilidad ahí. Confirmalo en el informe.
5. **Un aviso nuevo en `src/oracle/mod.rs`, junto a `aviso_de_mas`:** "cargo-mutants no corrió N mutantes pedidos". Usa singular con 1.
6. El puntaje no cambia. Los dos grupos siguen fuera de la cuenta.

**Tests en rojo:**
- El caso de chrono (`mutacion_chrono_pedido_que_cargo_mutants_no_corre_va_fuera_de_la_muestra`) da 23 en `fuera_de_la_muestra` y 1 en `sin_correr`.
- `mutacion_pedido_que_falta_en_el_reporte_va_fuera_de_la_muestra` pasa a dar `["u"]` y `["falta1", "falta2"]`. Cambiá su nombre para que diga lo nuevo.
- Los dos avisos salen separados, con sus cuentas.
- Un pedido que no corrió no entra a la muestra mezclada con la base, como hoy.

### Parte 3. El tope por lado del revisor

1. **`calibrar_con` (`src/oracle/validez.rs`) cuenta los lados con algún trozo `SaltadoPorTope`.**
   - Con 1 o más, suma el motivo "el tope por lado cortó N lados: trozos saltados por tope". La calibración no pasa.
   - Va junto al motivo de `lados_con_fallo`, con la misma forma.
2. **El revisor avisa el tope imposible.** En `revisar` (`src/oracle/revisor.rs`), si la primera llamada no se envía por el tope, el aviso dice además:
   "el peor caso de una sola llamada (X USD) supera tope_usd_lado (Y USD): subí el tope en [revisor] de root.toml".
3. **El valor por defecto de `tope_usd_lado` pasa de 0,05 a 0,15.**
   - El final por API gastó 0,4466 USD en 90 lados, cerca de 0,005 por lado. El tope es un techo, no un gasto.
   - El tope global de cada corrida no cambia.
   - Actualizá el test de `src/config.rs:1598` y el esquema de `docs/interfaces.md`, que muestra el valor por defecto.

**Tests en rojo:**
- Una calibración con un lado `SaltadoPorTope` no pasa, y su motivo lo nombra. Hoy pasa si las cotas cumplen.
- Una calibración sin ningún lado salteado da el mismo resultado que en Z18.
- Con un tope menor que el peor caso de la primera llamada, el aviso trae los dos números.
- `Revisor::default().tope_usd_lado` vale 0,15.

## Llamadores

Antes de cambiar una firma o un comportamiento, uní `codegraph callers <nombre>` con `grep -w <nombre>`. Corré `codegraph sync` antes. Si `codegraph` no está instalado, decilo en el informe y usá `grep -w` en todo el repo.
El planner ya vio con `grep -w` en Z18:
- `puntaje_de_eficiencia`: `src/oracle/mod.rs:1804` y 4 tests del mismo archivo. `src/oracle/calibra.rs:2443` solo lo nombra en un comentario.
- `medir_los_dos_lados`: solo `medir_lados`. `medir_contra_referencia`: `medir_lados` y un test.
- `leer_lista_y_causa`: `leer_listas` y `medir_los_dos_lados`.
- `cuatro_sin_valor`: 6 llamadas, todas en `src/oracle/eficiencia.rs`.
- `aviso_de_mas`: `src/oracle/mod.rs:1641` y 3 tests de `mutacion.rs`.
- `fuera_de_la_muestra`: `mutacion.rs` y `src/oracle/mod.rs:1641`.
- `tope_usd_lado`: `revisor.rs:1173`, dos tests de `revisor.rs` y `src/config.rs`.
- `EstadoTrozo::SaltadoPorTope`: solo `revisor.rs`. `validez.rs` todavía no lo lee.

## Tabla de archivos

| Parte | Archivo |
|---|---|
| 1 | `src/oracle/eficiencia.rs`, `src/oracle/mod.rs` y, si hace falta, `src/oracle/calibra.rs` |
| 2 | `src/oracle/mutacion.rs`, `src/oracle/mod.rs` |
| 3 | `src/oracle/validez.rs`, `src/oracle/revisor.rs`, `src/config.rs`, `docs/interfaces.md` |
| Informe | `docs/builds/informe-local-203.md` |

- Un test de otro archivo que lee un literal o una firma que esta tarea cambia se puede editar. Solo el test. Anotalo en el informe.
- Si un esquema cambia, regeneralo en el mismo commit. `tests/interfaces.rs` lee `docs/interfaces.md`.
- **No toques:** `src/tipos.rs`, `src/esquema.rs`, `src/lib.rs`, `src/cli.rs`, `src/track/`, `src/corre/`, `src/aprende.rs`, `src/observe/`, `rubricas/`, `imagenes/`, `tools/` y `$ROOT_HOME/`.
- Un archivo fuera de la tabla frena el commit. Anotalo en el informe.

## Invariantes

- **No subas `version_de_sondas`.** El cambio solo toca tareas con un inicial sin tests. Las tareas calibradas de D4 y del banco tienen tests en su inicial.
- **La huella del revisor no cambia.** El prompt, los focos y el ruteo quedan iguales. `huella_del_revisor_con` da lo mismo que en Z18.
- **Los cortes de la calibración del revisor no cambian.** `CORTE_FP_CONTROL_SUPERIOR`, `CORTE_RECALL_PAR_INFERIOR`, `CORTE_ORDEN_INFERIOR` y la `z` de Wilson quedan iguales.
- **Un inicial con tests da las mismas medidas que en Z18.**
- **Un veredicto viejo se sigue leyendo,** también sin `sin_correr`.
- **`r00t esquema fila` sale igual que en Z18, byte a byte.**
- **Sin dependencias nuevas.**

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan ejecutores y modelos falsos.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No leas `~/.cache/root-wt/`, `~/.cache/root/corridas/`, `oculto/`, `con_tests/`, `junit/` ni archivos `.sellado*`. Los tests usan nombres sintéticos.
- **No pidas ni leas las notas del usuario, las corridas del set gold ni nada de D5.** El informe no las necesita.

## Informe

Al terminar, escribí `docs/builds/informe-local-203.md` con estas secciones:
1. **Commits,** con su parte.
2. **Rojo y verde** de cada test.
3. **Llamadores revisados** de cada firma o comportamiento cambiado.
4. **La señal de "0 tests" de nextest,** con su fuente.
5. **Suite:** el resultado de `tools/test-seguro.sh`.
6. **Esquemas:** el diff de `r00t esquema fila` contra Z18, vacío, y lo que cambió en `docs/interfaces.md`.
7. **Qué quedó sin probar,** con su motivo.
8. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

Después, el orquestador corre la suite con podman y mezcla la 203 como Z19. Sigue los pasos de la vuelta 161.
