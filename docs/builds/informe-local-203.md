# Informe local de la Tarea 203

Base: Z18 (`70f4573d`). Rama: `laptop/tarea-203`. Sin push. Cada parte la construyó un subagente Haiku, con el test en rojo primero. El organizador revisó cada diff.

## 1. Commits

| Parte | Commit | Archivos |
|---|---|---|
| 1. Eficiencia `no_aplica` sin tests en el inicial | `6fd3cad` | `src/oracle/eficiencia.rs`, `src/oracle/mod.rs` |
| 2. Tarea 201: `sin_correr` | `6b0ba94` | `src/oracle/mutacion.rs`, `src/oracle/mod.rs` |
| 3. Tope por lado del revisor | `476f1a9` | `src/oracle/validez.rs`, `src/oracle/revisor.rs`, `src/config.rs`, `docs/interfaces.md` |
| Informe | este commit | `docs/builds/informe-local-203.md` |

El hook de pre-commit corrió la suite entera en cada commit y pasó a la primera. No hubo reintentos por tests de tiempo.

## 2. Rojo y verde

### Parte 1 (rojo por aserción)
- `eficiencia::tests::inicial_sin_tests_con_lista_vacia_da_sin_tests_sin_corridas`: rojo, daba "ningún test pasa en los dos lados". Verde después.
- `eficiencia::tests::inicial_sin_tests_con_salida_de_nextest_da_sin_tests_sin_corridas`: rojo, daba "inicial: sin lista de tests". Verde después.
- `eficiencia::tests::inicial_sin_tests_con_referencia_fijada_da_lo_mismo_sin_ejecutar_nada`: rojo. Verde después.
- `oracle::tests::eficiencia_con_las_cuatro_medidas_sin_tests_iniciales_es_no_aplica`: rojo. Verde después.
- `oracle::tests::eficiencia_con_medidas_mezcladas_de_sin_base_y_sin_tests_da_el_motivo_de_la_primera`: rojo. Verde después.
- `oracle::tests::no_aplica_eficiencia_sin_tests_iniciales_deja_listo_sin_regla_de_regresion`: rojo. Verde después.
- Verdes desde el principio (guardas y regresión):
  - `inicial_que_no_compila_con_codigo_4_no_es_sin_tests`
  - `inicial_con_codigo_4_sin_el_texto_sigue_sin_lista_de_tests`
  - `eficiencia_con_eficiencia_declarada_y_sin_tests_iniciales_no_pasa_a_no_aplica`
  - `eficiencia_con_sin_tests_iniciales_y_un_plazo_vencido_sigue_sin_veredicto`
  - `eficiencia_con_las_cuatro_medidas_sin_linea_base_es_no_aplica`
  - `eficiencia_con_un_plazo_vencido_entre_las_sin_linea_base_sigue_sin_veredicto`
- La regresión de "un inicial con tests da las mismas medidas y corridas" la cubren los tests existentes de `medir_los_dos_lados`, que no cambiaron y siguen verdes.

### Parte 2
- El rojo fue de compilación (`aviso_de_sin_correr` y el campo `sin_correr` no existían), no de aserción.
- Verdes después:
  - `mutacion_chrono_pedido_que_cargo_mutants_no_corre_va_a_sin_correr`: 23 en `fuera_de_la_muestra`, 1 en `sin_correr`, y los dos avisos con sus cuentas.
  - `mutacion_pedido_que_falta_en_el_reporte_va_a_sin_correr`: `["u"]` y `["falta1","falta2"]`.
  - `mutacion_con_muestra_de_base_pedido_que_falta_va_a_sin_correr`: el pedido no entra a la muestra mezclada con la base.
  - `mutacion_aviso_de_sin_correr_none_si_vacio`, `..._usa_singular_con_uno` y `..._cuenta_en_plural`.
  - `mutacion_resultado_sin_campo_sin_correr_se_lee_vacio`.
- Tests existentes que se editaron: los tres renombrados de arriba. Leían justo lo que cambia: los faltantes dentro de `fuera_de_la_muestra`.

### Parte 3 (rojo por aserción)
- `oracle::validez::tests::calibrar_con_trozo_saltado_por_tope_no_pasa`: rojo, la calibración pasaba. Verde después.
- `oracle::revisor::tests::el_tope_que_corta_la_primera_llamada_pide_subir_el_tope`: rojo. Verde después.
- `config::tests::config_sin_ruteo_revisa_deja_revisor_apagado_y_defaults`: rojo, 0.05 contra 0.15. Verde después. Es el test de `src/config.rs:1598`, que cubre `Revisor::default().tope_usd_lado == 0.15`.
- `el_tope_por_lado_frena_la_segunda_llamada_y_sus_trozos_quedan_saltados` suma un assert: una llamada cortada que no es la primera no trae "subí el tope".
- Las calibraciones sin lados salteados siguen con los tests de siempre, en verde.

## 3. Llamadores revisados

`codegraph` no está instalado. Se usó `grep -nw` en todo el repo.
- `leer_lista_y_causa`: `leer_listas` y `medir_los_dos_lados`. Cambió el segundo valor de `bool` a un enum privado `CausaSinLista`.
- `leer_listas`: `medir_los_dos_lados` y `medir_contra_referencia`.
- `medir_los_dos_lados`: solo `medir_lados`. `medir_contra_referencia`: `medir_lados` y un test.
- `puntaje_de_eficiencia`: `src/oracle/mod.rs:1804` y los tests del mismo archivo. `calibra.rs` solo lo nombra en un comentario.
- `cuatro_sin_valor`: sin cambio de firma.
- `fuera_de_la_muestra`: `mutacion.rs` y `src/oracle/mod.rs:1641`.
- `faltantes`: solo `parsear_outcomes`.
- `aviso_de_mas`: `src/oracle/mod.rs` y 3 tests de `mutacion.rs`.
- `ResultadoMutacion {`: solo `mutacion.rs`. `mezclar_con_base` usa `..corrida`, así que propaga `sin_correr` sola.
- `tope_usd_lado`: `config.rs`, `revisor.rs:1173` (único uso de producción) y dos tests de `revisor.rs` con valor explícito, que no se tocaron.
- `SaltadoPorTope`: `revisor.rs`, y ahora `validez.rs`.
- **Veredicto viejo sin `sin_correr`:** se lee igual por `#[serde(default)]`, con un test. El filtro de `medir_mutantes` lee una corrida nueva, no un veredicto guardado, así que no necesita compatibilidad.

## 4. La señal de "0 tests" de nextest

- Señal a: `lista.xml` presente y parseada con 0 `testcase`.
- Señal b: sin `lista.xml`, código de salida 4 y `no tests to run` en stdout o stderr.
- Fuente: cargo-nextest 0.9.100, la versión de `imagenes/oraculo-rust/Containerfile`. Sin tests, `cargo nextest run` sale con el código `NO_TESTS_RUN` (4) y escribe `error: no tests to run`.
- **No se pudo verificar contra el binario.** `cargo nextest` no está instalado en este host y no hay red. El código 4 y el texto salen del conocimiento del comportamiento de nextest, no de una corrida real. El orquestador debería confirmarlo con podman.
- Un error de compilación nunca cuenta como "sin tests", aunque traiga código 4. Un plazo vencido, un código 4 sin el texto o un junit ausente por otra causa siguen como "inicial: sin lista de tests".

## 5. Suite

`ROOT_SIN_PODMAN=1 tools/test-seguro.sh`, sobre `476f1a9`: 4178 passed, 0 failed, 1 ignored en la librería. Todos los binarios de integración en verde, incluido `tests/interfaces.rs`. No se corrió con podman.

## 6. Esquemas

- `r00t esquema fila`: ningún tipo de `Fila` cambió. Los archivos de la tabla no incluyen `src/tipos.rs`, `src/esquema.rs` ni `calibra.rs`. La salida no contiene `sin_correr` ni `tope_usd_lado`. **Quedó sin comparar byte a byte contra un binario de Z18**, porque no armé un segundo worktree. La ausencia de cambios en los tipos es la evidencia.
- `docs/interfaces.md` cambió solo en 2 líneas: el default de `tope_usd_lado`, de 0.05 a 0.15, en las dos apariciones (`"tope_usd_lado": 0.15` y `"default": 0.15`). Se regeneró con `ROOT_ACTUALIZAR_SNAPSHOT=1 cargo test --test interfaces` y entró en el commit de la Parte 3.
- `ResultadoMutacion.sin_correr` no aparece en `docs/interfaces.md`: ese tipo no está en un esquema de `r00t esquema`.

## 7. Qué quedó sin probar

- La señal de nextest contra el binario real (ver sección 4).
- La suite con podman, que corre el orquestador.
- Calibración de Eficiencia con un inicial sin tests, de punta a punta (ver pregunta 1).
- El camino de `viables.is_empty()` con `sin_correr` no tiene test propio. Lo cubre por construcción el mismo `faltantes(...)` de los otros dos caminos.
- No hay un test de `mod.rs` que arme el veredicto de mutación completo y mire los avisos. La separación de los dos avisos se prueba en `mutacion.rs` con el caso de chrono.
- El aviso del tope imposible se probó con un `peor_caso` falso. No se probó con el `costo_peor_caso` real de `mod.rs`.

## 8. Preguntas para el planner

1. **Calibración de Eficiencia con inicial sin tests (punto 6 de la Parte 1). No se construyó.**
   - `motivo_eficiencia_no_aplica` (`calibra.rs:2599`) decide mirando solo el disco: lenguaje y `bootstrap/`. Saber si el inicial tiene tests exige correr `cmd_lista` sobre `bootstrap/` por el ejecutor, y eso solo pasa dentro de la evaluación.
   - Un chequeo de archivos (`tests/` o `#[test]`) sería una heurística, no la señal positiva que pide el brief.
   - Cuando el caso corre, la base trae `MOTIVO_INICIAL_SIN_TESTS` y cada caso sale rápido, porque `medir_contra_referencia` no ejecuta nada. No se siguió hasta el final cómo agrega calibra la fila por dimensión. Si la fila sale `no_aplica` o `sin_veredicto` queda sin verificar.
   - **Decisión del organizador:** no tocar `calibra.rs`. Hace falta que el planner decida entre mover la decisión al evaluador, o un paso previo en calibra que liste el inicial.
2. **Aviso "Eficiencia no aplica: ..." con el motivo nuevo.** Se sumó `MOTIVO_INICIAL_SIN_TESTS` a `es_no_aplica` y a la lista `de_ausencia` de `sumar_avisos_de_no_aplica`, como `MOTIVO_SIN_LINEA_BASE`. El test de "puede decir listo" lo usa. **Decisión:** el aviso sale, igual que con el motivo viejo. Si el planner no lo quiere, se quita esa línea y su assert.
3. **El aviso del tope imposible va concatenado, no separado.** Se agrega al mismo aviso de "tope por lado de X USD: no se envían N llamadas...", después de un `;`. **Decisión:** concatenado, para no duplicar avisos.
4. **El motivo de la calibración por tope usa "lados" en plural siempre**, como el motivo de fallo ("cortó 1 lados"). **Decisión:** la misma forma que el de fallo, como pedía el brief.
5. **`tools/test-seguro.sh` escribe en `~/.cache/root-tests/`.** Es el comportamiento del script, no archivos del builder. El subagente de la Parte 3 dejó logs en `target/tarea203/` (ignorado por git) y el organizador los borró.
