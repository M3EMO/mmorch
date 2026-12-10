# Informe local de la Tarea 191

Rama `laptop/tarea-191c`, sobre `laptop/tarea-191`. Builder: Sonnet organiza y revisa; Haiku construye. Todo con `ROOT_SIN_PODMAN=1`.

## 1. Commits

| Parte | Commit | Qué |
|---|---|---|
| 1 | 9ac47cdd | El contrato llega al veredicto con el oculto sin veredicto |
| 2 | b39d8adc | El juez da hallazgos en una tarea sin requisitos |
| 3 | b973e4a1 | `validar` mide contra el rango del bloque |
| 4 | 925bba8e | `validar --reusar-veredictos` |
| 5 | d44942b (orquestador) | `exactitud_orden_comun`; el orquestador regeneró `docs/interfaces.md` con `ROOT_ACTUALIZAR_SNAPSHOT=1` (único cambio: esa clave) |
| 6 | e1685ea | Root guarda `listado.json` y `outcomes-<n>.json` de cargo-mutants |
| 7.1 y 7.2 | 3f8d886 | `no_aplica` no dispara `minimo_de_dimension`; comentario de `salida_de_mutacion` |
| 7.3 | sin commit | `rustfmt --check src/oracle/informe.rs` ya pasa: no hay diff que commitear |
| Informe | este commit | |

Las partes 6 y 7 no cambian ningún esquema de `r00t esquema`. No se regeneró nada.

## 2. Rojo y verde

Partes 6 y 7 (las vi correr yo y el subagente):

- Parte 6. Rojo: los 8 tests nuevos no compilaban (`E0425`: faltan `con_evidencia_de_mutacion`, `carpeta_de_mutacion`, `EVIDENCIA`). Verde: todos pasan.
  - `historial_carpeta_de_mutacion_es_hermana_del_historial`
  - `mutacion_evidencia_guarda_listado_y_reporte_y_no_guarda_tests_fallidos`
  - `mutacion_evidencia_con_listado_sin_reporte_solo_guarda_el_listado`
  - `mutacion_evidencia_base_fallida_guarda_outcomes_1_y_2_de_cada_corrida`
  - `mutacion_evidencia_sin_poder_crear_la_carpeta_da_aviso_y_mismo_resultado`
  - `mutacion_evidencia_sin_carpeta_no_escribe_nada_y_da_el_mismo_resultado`
  - `mutacion_evidencia_restaura_tras_f_y_tras_un_panico`
  - `oraculo_evidencia_de_mutacion_guarda_el_listado_y_no_cambia_el_veredicto`
- Parte 7.1. Rojo: `minimo_de_dimension_no_aplica_no_dispara` falla en `informe.rs:2194` con "minimo_de_dimension: Seguridad calibrada en 0,000 < mínimo 0,800". Verde tras sumar `&& p.no_aplica.is_none()`. El test incluye la guarda: sin `no_aplica` la regla sí dispara.

Partes 1 a 5 (construidas antes de esta sesión): **no presencié su rojo ni su verde**. Registro solo los tests que cada commit suma; el rojo previo no está documentado aquí.

- 1: `oraculo_suite_oculta_sin_veredicto_conserva_el_contrato`
- 2: `juez_sin_requisitos_hallazgo_con_impacto_vacio_llega`, `juez_sin_requisitos_id_inventado_se_borra_del_impacto`, `juez_con_requisitos_hallazgo_con_impacto_vacio_se_descarta`, `juez_prompt_con_requisitos_usa_el_sistema_base`, `juez_prompt_sin_requisitos_dice_que_no_trae_requisitos`
- 3: diez tests `validez_rango_*` y `validez_viejo_defectos_sin_rango_da_los_mismos_numeros`
- 4: `validez_reusar_*`, `validez_sin_reusar_*`, y dos de CLI
- 5: `orden_comun_*`, `ordena_comun_sin_dimensiones_comunes_no_ordena`

## 3. Llamadores revisados

- `medir` (`src/oracle/mod.rs`), parámetro nuevo `evidencia: Option<&Path>`. `grep -nw medir src/oracle/mod.rs`: la definición y un único llamador (`evaluar_con`). Ningún test lo llama. En `calibra.rs` hay un `medir(` de test sin relación.
- **`codegraph` no está instalado en esta máquina** (`command not found`). No pude correr `codegraph sync` ni `codegraph callers`, como pide el brief. Lo cubrí solo con `grep -w`.
- Funciones nuevas (`con_evidencia_de_mutacion`, `carpeta_de_mutacion`, `guardar_en_evidencia`): sin llamadores previos.
- Partes 1 a 5: revisión hecha antes de esta sesión; no la repetí.

## 4. Quién lee `impacto` (parte 2)

- `src/oracle/juez.rs:1396-1442`: `procesar_hallazgo`. Con requisitos descarta el impacto vacío. Sin requisitos deja `impacto` vacío.
- `src/oracle/informe.rs:818-845`: `impacto_real` y `peso_de`. Con `impacto` vacío el texto sale sin "(afecta …)" y el peso es 0. No cita ningún requisito.
- `src/oracle/informe.rs:~640`: la regla `minimo_de_dimension` cita hallazgos por `dimension` e `id`, no por `impacto`.
- `src/oracle/perfiles/mod.rs:115-120`: `penal`. Con `impacto` vacío y severidad menor que 2 devuelve 0. Con severidad 2 o más usa peso 1 por defecto. Esta función es de las sondas nativas, no del juez. Anotado, sin cambio.
- `src/oracle/requisitos.rs:142` y `src/oracle/entrega.rs:2042`: escriben `impacto`; no lo leen para decidir.

No encontré una regla de decisión que cite un requisito a partir de un hallazgo con `impacto` vacío.

## 5. Suite

`ROOT_SIN_PODMAN=1 tools/test-seguro.sh` (sin podman): lib 3842 passed, 0 failed, 1 ignored; los demás binarios de tests, 0 failed. El hook de pre-commit corrió la suite entera en los commits 6 y 7 y pasó, sin reintentos por tests de tiempo. La suite con podman la corre el orquestador.

## 6. Qué quedó sin probar

- Parte 6: el test de integración compara puntajes, global y estado con y sin historial, no el veredicto campo a campo.
- Ningún test corre cargo-mutants real ni podman real: por diseño del brief.
- Parte 7.3: nada que formatear.
- Las huellas de calibración no se compararon con un valor anterior. No se tocó `version_de_sondas` y la parte 6 no cambia puntajes.

## 7. Preguntas para el planner

1. `listado.json` se guarda en cuanto el archivo existe, aunque después `leer_listado` falle por JSON ilegible. Decisión: se deja así, porque sirve para diagnosticar. Cambiarlo es de una línea.
2. Reevaluar la misma versión sobrescribe `listado.json` y `outcomes-<n>.json`, no acumula. Decisión: se deja así, el brief pide una carpeta por versión.
3. `outcomes.json` trae nombres de mutantes con ruta y línea del código del repo, que queda en `ROOT_HOME/evidencia`. No trae nombres de test. Decisión: se guarda tal cual, como pide el brief.
4. Con `historial = false` (calibración) no se guarda evidencia de mutación, porque la carpeta cuelga de la ruta del historial. Decisión: se deja así, para no cambiar la calibración.
5. `ReglasDecision::default()` no fija ningún mínimo de dimensión. El test de 7.1 fija `seguridad: 0.8` explícito, como el test vecino. Decisión: se deja así.
6. `penal` en `perfiles/mod.rs` da peso 1 a un hallazgo de severidad 2 o más con `impacto` vacío. Decisión: no se cambió, está fuera de la tabla.
7. Incidente: un subagente de la parte 7 escribió un archivo en `/tmp/x` contra la instrucción. Comprobé que ya no existe.
