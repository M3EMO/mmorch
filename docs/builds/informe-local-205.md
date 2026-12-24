# Informe local de la Tarea 205

Rama `laptop/tarea-205`, base Z20 (`29501b5c`). `ROOT_SIN_PODMAN=1` en todo el trabajo.

## 1. Commits

| Parte | Commit | Contenido |
|---|---|---|
| 1 | `5d8ccf5` | Segunda lectura del revisor (`revisor.rs`, y `oracle/mod.rs` por dos tests) |
| informe parcial | `e4bc65a` | Informe parcial |
| 2 | `12f95d7` | Guarda `recall_par_severidad_3` (`validez.rs`, `lib.rs`) |
| informe | (este) | Informe final |

- Con `RUSTUP_TOOLCHAIN=1.99.1` el hook de clippy pasa sobre la base. El freno de la corrida anterior (clippy 1.101) ya no aplica.
- El commit de la Parte 2 pasó el hook al primer intento. No hubo reintento por tests de tiempo.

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

## 2b. Rojo y verde (Parte 2)

Rojo, antes del código (con el campo y el parámetro como stub):
| Test | Falla |
|---|---|
| `calibrar_falla_la_guarda_de_recall_en_severidad_3_si_el_revisor_da_solo_dos_en_los_bloques` | `assertion failed: !cal.recall_par_severidad_3.cumple` |

`calibrar_pasa_los_cuatro_cortes_con_severidad_3_en_los_bloques` pasó ya en el rojo: con el stub la cota de severidad 3 copiaba la de 2. Es una guarda del caso que debe seguir pasando. Su verde real es con el código.

Verde: `--lib oracle::validez` 135 ok. `caso_calibrado` suma `sev_bloque`. Los 9 llamadores existentes pasan 3, y conservan su conducta.

## 3. Llamadores revisados

- `codegraph` no está instalado. Usé `grep -w` en todo el repo.
- `pares_con_bloque_revisor` tiene un solo llamador, `calibrar_con`. Ahora recibe `severidad_minima` y se llama con 2 y con 3.
- `recall_par_severidad_2` se usa en `lib.rs::imprimir_calibracion` (que ahora suma la línea de severidad 3) y en tests de `validez.rs`.
- `CalibracionRevisor` deriva `JsonSchema`, pero `esquema_de_cada_tipo_coincide_con_interfaces_md` pasa sin regenerar. `docs/interfaces.md` no cambió.
- La compuerta lee `calibracion-revisor.json` solo por `huella` y `pasa`: un archivo viejo sin el campo nuevo no rompe nada.

## 4. Suite

`tools/test-seguro.sh` completo, con `ROOT_SIN_PODMAN=1`: verde. Lib 4196 ok, 0 fallos, 1 ignorado. Todos los binarios de integración dan 0 fallos, incluido `interfaces` (12 ok). `cargo clippy --all-targets -- -D warnings` pasa con 1.99.1.

## 5. Qué quedó sin probar

- La suite con podman: la corre el orquestador.
- `r00t esquema fila` byte a byte contra Z20: no toqué su esquema y `interfaces` pasa, pero no hice la comparación directa.
- Una calibración real: no se llamó a ninguna API.

## 6. Preguntas para el planner

1. **Archivos fuera de la tabla.** Edité `src/oracle/mod.rs`, autorizado por el orquestador. Dos tests esperaban 1 llamada y su fixture tiene un 3 no previo, así que ahora hacen 2. Los pasé a 2. También cambié esa aserción en `revisor.rs`. El invariante "sin ningún 3, las mismas llamadas" no se rompe.
2. **Lints de la base.** Con clippy 1.101 la base Z20 falla en `calibra.rs:3449` y `descarga/inventario.rs:1864`. Con 1.99.1 no. No los toqué. Decisión: queda fijado el toolchain; ¿se arreglan en otra tarea?
3. **Plural del aviso.** Con N=1 sale "1 hallazgos de severidad 3 bajaron a 2". Lo dejé literal, como pide el brief.
4. **Costo de la segunda lectura.** Cada 3 no previo relee todos los trozos con focos, no solo el del 3. Es lo que pide el brief.
5. **Avisos "no cabe" duplicados** si un trozo no entra en ninguna de las dos lecturas. Lo dejé así.
6. **Fixture de calibración.** En los casos existentes de `caso_calibrado`, el hallazgo del peor de `A` pasó de severidad 2 a 3, también cuando cae fuera del bloque. No cambia ningún resultado. Decisión: lo dejé así por simpleza.
7. **Rustfmt.** El subagente corrió `rustfmt` sobre `validez.rs` y `lib.rs` enteros. Revisé el diff completo y solo trae los cambios de la tarea.
8. **Recall con guarda más estricta.** El corte de severidad 3 reutiliza `CORTE_RECALL_PAR_INFERIOR` (0.35), como pide el brief. Una calibración real que hoy pase puede dejar de pasar si el revisor da 2 en los bloques. Es la intención.
