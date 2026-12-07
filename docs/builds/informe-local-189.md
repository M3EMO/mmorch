# Informe de la Tarea 189

Rama `laptop/tarea-189`, base `0ccea86` (Z7). Sin push. Todo con `ROOT_SIN_PODMAN=1`. Reintentos del hook por tiempo: ninguno.

## 1. Tests

Suite con `tools/test-seguro.sh`: lib 3803 pasan, 0 fallan, 1 ignorado. Los demás binarios, todos en verde.

Tests agregados:
- Parte 1 (`src/oracle/mod.rs`): `completitud_sin_requisitos_da_no_aplica_y_no_sin_veredicto`, `completitud_con_requisitos_sin_nivel_sigue_sin_veredicto`.
- Parte 2 (`mutacion.rs`): `base_fallida_con_cargo_test_y_verde_con_nextest_da_valor`, `base_fallida_lleva_a_nextest_los_rojos_fuera_con_e`, `base_verde_con_cargo_test_no_lanza_nextest_y_el_comando_no_cambia`, `base_fallida_con_cargo_test_y_con_nextest_da_motivo_con_cola`. En `mod.rs`: `nombres_rojos_del_contrato_son_los_estables_que_fallan`, `filtro_excluyente_arma_el_e_de_nextest_con_los_nombres`.
- Parte 3: 11 en `tarea.rs` (tabla, sin tabla, validación de paquete y feature, `todas_las_features` con `features`, argumentos), 3 en `eficiencia.rs` (los cuatro comandos con alcance, sin alcance igual a hoy, `medir_con_alcance`), 2 en `mutacion.rs` (listado y corrida con `--package`, `--features` y `--all-features`).
- Parte 4: `mutacion_nombres_con_bang_flecha_y_angulos_van_y_vuelven`. Nació en verde: no atrapó un defecto de Root (sección 3).

El test (c) de la parte 2 y los de "sin tabla" de la parte 3 son guardas: pasaban con el stub.

## 2. Por parte

**Parte 1** (`1865e7d`). `medir`, rama Completitud: con `tarea.requisito` vacío, `puntaje_no_aplica(.., MOTIVO_SIN_REQUISITOS = "la tarea no trae requisitos")`. Con requisitos y sin nivel, igual que hoy. `MOTIVO_SIN_REQUISITOS` entra en `es_no_aplica`, no en los avisos. **No cumple del todo "el veredicto puede llegar a `listo`":** ver pregunta 1.

**Parte 2** (`ebf9db5`). La sonda no recibía los tests rojos. Ahora `sonda_mutacion_con_rojos` los recibe (`sonda_mutacion_en` delega con `&[]`). `medir` los saca de `contrato` con `nombres_rojos_del_contrato`. `correr_pedidos`: si la base da `Failure` con `cargo test`, repite una vez con `--test-tool nextest`, `--profile ci --tool-config-file root:/etc/root-oraculo/nextest.toml` y `-E 'not (test(=a) | test(=b))'` (`filtro_excluyente`, con `escapar_nextest`). Si también falla: "los tests del proyecto fallan sin mutaciones, también con nextest". Con la base verde, el comando queda igual byte por byte. Condición: base que falla con `cargo test`.

**Parte 3** (`6c16587`). `tarea.rs`: `AlcanceTarea`, campo `Tarea.alcance`, `validar_alcance` (error de carga), `args_nextest` y `args_mutants`. `eficiencia.rs`: `cmd_lista`, `cmd_tests`, `cmd_memoria` y `cmd_compilar_tests` reciben `alcance: &str`; `Lado` lo lleva; `medir_con_alcance` es nueva y `medir` delega con `""`. `mutacion.rs`: `comando_de_listado(tarea)`; `comando_de_corrida_con` suma `--package/--features/--all-features` tras `--no-shuffle`; la repetición con nextest lo hereda (cargo-mutants lo pasa a sus invocaciones de cargo). Sin tabla, cada comando queda igual. La huella no cambia: `hash_de_tarea` hashea los bytes de `tarea.toml`. **La medición de Eficiencia en producción todavía no recibe el alcance:** ver pregunta 2.

**Parte 4** (`75f46aa`). Solo test de regresión. Sin cambio de código.

## 3. La parte 4

No encontré causa en Root. Evidencia: con `src/x.rs:389:8: delete ! in f`, `src/x.rs:10:5: replace g -> Option<T> with None` y un tercero normal, el `-F` queda `^(?:src/x\.rs:389:8: delete ! in f|src/x\.rs:10:5: replace g -> Option<T> with None|...)$`. `pedidos_del_comando` lo invierte a los mismos nombres, la sonda con el ejecutor falso da muestra 3 sin el motivo "el reporte no trae el mutante pedido", y `nombres_del_reporte` trae los 3. `escapar_regex` no escapa `!`, `-`, `<`, `>`, que son literales en regex de Rust (razonado a mano: `regex` no es dependencia directa).

Hipótesis sin probar, del lado de cargo-mutants: el `name` de `outcomes.json` o el texto contra el que `-F` compara difiere del de `--list --json`. La documentación dice que `-F` compara contra "the full name of the mutant, as shown by `cargo mutants --list`", y su ejemplo (`src/outcome.rs:157: replace ...`) no trae columna, a diferencia del brief (`389:8`). Falta cargo-mutants real: comparar byte a byte el `name` del listado, el de `outcomes.json` y el texto que matchea `-F` sobre chrono. Me detuve aquí, como pide el brief.

## 4. La fuente de cargo-mutants

- `--test-tool nextest`: https://mutants.rs/nextest.html ("pass `--test-tool=nextest`").
- Args tras `--` van a nextest cuando se lo usa: https://mutants.rs/cargo-args.html ("go to `cargo test` (or to nextest, if you're using that)"). Ahí van `--profile`, `--tool-config-file` y `-E`.
- `--features`, `--all-features`: mismo enlace, "se pasan a las invocaciones de cargo".
- `--package` / `-p`: https://mutants.rs/workspaces.html ("the named packages are mutated"; repetible).
- Se consultó la documentación publicada, sin fijar versión: no verifiqué que valga para la 27.1.0. Nada se corrió con cargo-mutants real.

## 5. Tests de otros archivos que edité

- `src/oracle/mod.rs`: 5 tests que llaman a `eficiencia::cmd_lista(...)` y `cmd_compilar_tests(...)` (ahora con `""`).
- `src/oracle/memo.rs`: 2 tests que llaman a `comando_de_listado` (ahora con tarea).
- `src/oracle/pendientes.rs:1164` y `src/oracle/colab.rs:2336`: literal `Tarea { .. }` en `mod tests`, con `alcance: None`. Sin eso no compila. Estos dos archivos no están en la tabla del brief.

## 6. Qué quedó sin probar

- Nada con cargo-mutants, nextest ni podman reales. Los comandos están probados como texto con el ejecutor falso. En particular, no probé que cargo-mutants 27.1.0 acepte los flags en las posiciones elegidas (tras `--no-shuffle`, y los de nextest tras `--`).
- No probé el orden `-F`/`-E` con un `cargo mutants` real.
- La parte 4, sin reproducir el síntoma de chrono.

## 7. Preguntas para el planner

1. **Completitud sin requisitos no llega a `listo`.** `src/oracle/informe.rs:598` filtra `p.dimension == Completitud && p.sin_veredicto.is_none()` sin mirar `no_aplica`. Con el puntaje `no_aplica` (valor 0), la regla `completitud_bajo_minimo` da `NoListo` (0,000 < 0,900). El arreglo es agregar `&& p.no_aplica.is_none()` en ese `find`. `informe.rs` no está en la tabla: no lo toqué. Decisión: parte 1 entregada sin ese arreglo y sin test de "llega a listo". Hace falta una vuelta para esa línea y su test.
2. **El alcance no llega a Eficiencia en producción.** `mod.rs:973` llama `eficiencia::medir(...)`. Hay que cambiarlo a `eficiencia::medir_con_alcance(ej_inicial.as_ref(), ej_del_repo.as_ref(), &home.join("tmp"), &tarea.alcance_nextest(), &mut avisos_eficiencia)`. Es código no-test de `mod.rs` fuera de lo que permiten las partes 1 y 2. Decisión: no lo hice. Hasta entonces, los cuatro comandos de nextest de Eficiencia ignoran `[alcance]` en producción; la mutación sí lo usa. Falta ver si la calibración de Eficiencia pasa por el mismo camino (no lo verifiqué).
3. **El memo puede leer el reporte equivocado.** `MemoSondas::salida_de_mutacion` (`memo.rs`) toma el primer comando de mutación en orden de `BTreeMap`. Si corrieron `cargo test` (base fallida) y nextest, gana el de `cargo test`, y `mutantes_muertos` leería el reporte fallido y daría vacío. Lo sé por lectura de código, no lo probé. No es una regresión (antes la base fallida también daba vacío). Decisión: `memo.rs` está fuera de la tabla, no lo toqué. Habría que elegir el comando con reporte medible.
4. **Edité dos tests fuera de la tabla** (`pendientes.rs`, `colab.rs`), por el literal `Tarea { .. }` con el campo nuevo. Decisión: los permití por la regla de "solo el test".
5. **La parte 4 no se cierra sin cargo-mutants real.** Decisión: dejé el test y la hipótesis (nombre con o sin columna); pido una corrida real sobre chrono.
6. **La parte 4 no empezó en rojo.** No había defecto en Root: el test de regresión nació verde.
