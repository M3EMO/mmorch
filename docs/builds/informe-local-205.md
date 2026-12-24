# Informe local de la Tarea 205 (INCOMPLETO: detenida en la Parte 1)

Rama `laptop/tarea-205`, base Z20 (`29501b5c`). `ROOT_SIN_PODMAN=1` en todo el trabajo.

## 1. Commits

Ninguno. La tarea se detuvo antes del primer commit.

- **Causa:** el hook de pre-commit corre `cargo clippy --all-targets -- -D warnings`, y falla sobre la base Z20 con clippy 0.1.101 (2026-12-22). Lo comprobé con `git stash`, sin mis cambios.
  - `src/oracle/calibra.rs:3449`: `unnecessary_lazy_evaluations` (`then(||` en vez de `then_some`).
  - `src/oracle/descarga/inventario.rs:1864`: `items_after_test_module`.
- Los dos archivos están fuera de la tabla de la tarea. El brief manda detenerse si algo falla sobre la base y no permite `--no-verify`. No los toqué.
- Los tests `mcp::tests::mcp_unit_humano_por_mcp_lleva_origen_mcp` y `mcp_unit_plan_aprobado_por_mcp_lleva_origen_mcp` también fallan sobre la base ("sin ROOT_HOME fijado no se escribe eventos"). Es de entorno y no tiene relación con el revisor.
- **Parte 1 construida y sin commit** en el árbol de trabajo: `src/oracle/revisor.rs` y `src/oracle/mod.rs`. El mensaje de commit previsto es "Tarea 205 parte 1: segunda lectura del revisor para los 3 no confirmados". El orquestador puede bajar el diff y commitearlo una vez que la base pase clippy.
- **Parte 2 (`validez.rs`) no empezada.**

## 2. Rojo y verde (Parte 1)

Rojo, antes del código:

| Test | Falla |
|---|---|
| `un_tres_que_la_segunda_repite_en_la_misma_linea_queda_en_tres` | llamadas 4 contra 5: no hubo segunda lectura |
| `un_tres_que_la_segunda_no_repite_baja_a_dos_y_el_aviso_lo_cuenta` | severidad 3 contra 2 |
| `un_tres_se_confirma_a_tolerancia_de_lineas_y_no_mas_alla_ni_en_otro_archivo` | 0 contra 1 (con `bajar_sin_confirmar` en stub) |
| `la_segunda_que_marca_la_linea_con_dos_baja_el_tres_a_dos` | llamadas 4 contra 5 |
| `si_la_segunda_lectura_falla_el_tres_baja_y_el_trozo_queda_saltado_por_fallo` | llamadas 4 contra 5 |
| `el_tope_por_lado_corta_la_segunda_lectura_y_el_trozo_queda_saltado_por_tope` | severidad 3 contra 2 |
| `un_hallazgo_nuevo_de_la_segunda_lectura_no_aparece_en_el_resultado` | llamadas 4 contra 5 |
| `la_segunda_con_marca_determinista_pide_el_mismo_prompt_que_el_modo_general` | llamadas 4 contra 5 |
| `el_cupo_pide_primero_el_ruteo_luego_la_general_y_termina_sin_pendientes` | la 2.ª pasada no pidió la general |
| `huella_del_ruteo_dos_cambia_respecto_de_la_de_ruteo_uno` | `"ruteo-1"` contra `"ruteo-2"` |

Estas guardas ya pasaban antes del código, a propósito:
- `sin_ningun_tres_la_segunda_lectura_no_se_pide`
- `un_tres_previo_no_pide_segunda_lectura_y_queda_en_tres`
- `con_general_y_cuatro_un_tres_no_pide_segunda_lectura`

Verde:
- `cargo test --lib oracle::` da 2867 ok, 0 fallos.
- `cargo test --lib` completo dio 4190 ok y 4 fallos antes de ajustar `mod.rs`. Con el ajuste quedan solo los dos de `mcp`, que son de la base. No volví a correr el completo después del ajuste.
- `tests/revisor_cupo_sh`: 7 ok.

Detalle de la Parte 1:
- Funciones nuevas: `correr_grupos` y `armar_grupos`.
- `bajar_sin_confirmar` usa `validez::TOLERANCIA_LINEAS`.
- `VERSION_RUTEO` pasa a `ruteo-2`.
- `HUELLA_HAIKU_RUTEO` pasa de `35f35e78a1e458b7` a `da3e4dc7639b3a46`.
- El test `huella_con_ruteo_no_cambia_ni_un_byte` pasa a llamarse `huella_con_ruteo_2_es_la_fijada`.

## 3. Llamadores revisados

- `codegraph` no está instalado. Usé `grep -w` en todo el repo.
- `pares_con_bloque_revisor` tiene un solo llamador, `calibrar_con`, en `validez.rs:1617`. Aún no cambié su firma.

## 4. Suite

`tools/test-seguro.sh` no se corrió completo porque el hook se detiene en clippy. Se corrieron `cargo test --lib oracle::` y `cargo test --lib`, con los resultados de la sección 2.

## 5. Sin probar

- Parte 2 completa: la guarda `recall_par_severidad_3`, la CLI y `docs/interfaces.md`.
- La suite con podman, que corre el orquestador.
- `r00t esquema fila` byte a byte: no toqué su esquema, pero no lo comparé con Z20.

## 6. Preguntas para el planner

1. **Archivos fuera de la tabla.** Edité `src/oracle/mod.rs`. Los tests `con_revisor_el_hallazgo_llega_y_la_decision_no_cambia` y `solo_revisor_da_el_hallazgo_sin_correr_suites_ni_contenedores` esperaban 1 llamada. Su fixture tiene un 3 no previo, así que ahora hacen 2. Los pasé a 2.
   - Decisión: la suite tenía que quedar verde y el invariante ("sin ningún 3, las mismas llamadas") no se rompe.
   - También cambié en `revisor.rs` la aserción `hallazgo_valido_llega_con_fuente_revisor_y_dimension_funciona`, de 1 a 2 llamadas, por el mismo motivo.
2. **La base no pasa clippy** con el toolchain actual. ¿Se arreglan los dos lints en otra tarea, o el orquestador commitea con otro toolchain? No los arreglé.
3. **Plural del aviso.** Con N=1 queda "1 hallazgos de severidad 3 bajaron a 2". Lo dejé literal, como pide el brief.
4. **Costo de la segunda lectura.** Cada 3 no previo relee todos los trozos con focos, no solo el del 3. Es lo que pide el brief, y el costo sube con cualquier 3.
5. **Avisos "no cabe" duplicados** si un trozo no entra ni en la primera ni en la segunda lectura. Lo dejé así.
