# Informe de la Tarea 206 (builder local)

Estado: **código sin commit**. La suite sin podman tiene 1 test en rojo fuera de la tabla de archivos (ver "Preguntas para el planner", 1). El brief dice que un archivo fuera de la tabla frena el commit, así que dejé el cambio de código en el árbol de trabajo, sin commit, y el orquestador decide.

## 1. Commits

| Commit | Contenido |
|---|---|
| (sin commit) | `src/oracle/revisor.rs` y `src/oracle/revisor_cupo.rs`: `FASE_SEGUNDA`, fase en `prompt_de` y `correr_grupos`, `clave_de`, tests |
| este informe | `docs/builds/informe-local-206.md` |

Los subagentes Haiku escribieron los tests. La producción (unas 15 líneas) la escribí yo directamente, no un Haiku, porque el cambio es mínimo; el orquestador debe saberlo.

## 2. Rojo y verde

Rojo verificado con shims provisionales (ya revertidos) sobre el comportamiento de la base; sin shims, los símbolos nuevos no compilaban.

| Test | Rojo | Verde |
|---|---|---|
| `tres_de_medio_con_segunda_lectura_pide_una_clave_nueva` | `assert_ne!(clave1, clave2)`: claves iguales | ok |
| `si_la_segunda_no_repite_el_tres_de_medio_baja_a_dos_sin_pendientes` | la respuesta sin 3 pisaba al 3: ningún hallazgo | ok |
| `si_la_segunda_repite_el_tres_de_medio_queda_en_tres_sin_pendientes` | pasa en la base (guarda) | ok |
| `la_segunda_de_medio_repite_sistema_y_usuario_del_general_y_la_huella_no_cambia` | falla el assert de fase; sistema, usuario y huella pasan en la base | ok |
| `con_fase_revisor_la_clave_es_la_de_hoy_y_el_literal_fijo` (literal `729b7c94ffa5f8f3`) | pasa en la base (guarda) | ok |
| `con_fase_segunda_la_clave_difiere_y_lleva_lectura_2` | clave igual | ok |
| `con_fase_segunda_consultar_pide_la_clave_nueva_y_no_lee_la_vieja` | leía la respuesta vieja | ok |
| `el_cupo_pide_primero_el_ruteo_luego_la_general_y_termina_sin_pendientes` | espera la clave nueva; solo discrimina con la fórmula nueva | ok |

Huella fija: `huella_del_revisor("m") == "b57d37f2b3d5af52"`. Desviación de los tests: `hallazgo_json` fija `src/a.rs`, y un 3 sobre `src/m.rs` se descartaba; se agregó `hallazgo_medio`.

## 3. Llamadores revisados

`codegraph` no está instalado; usé `grep -w` en todo `src`. `prompt_de` y `correr_grupos` tienen un solo llamador cada uno, ambos en `revisor.rs` (`correr_grupos` desde dos sitios, la primera y la segunda lectura). `FASE` de `revisor.rs` no se usa fuera de ese archivo. Ningún código compara el texto de fase `revisor` para costos, topes o informes: el tope por lado se cuenta en memoria (`estado.costo_usd`), así que la segunda lectura sigue contando. `validez.rs` usa "revisor" como fuente de recall, no como fase. `RevisorCupo::consultar` es el único llamador de la clave.

## 4. Suite

`tools/test-seguro.sh` con `ROOT_SIN_PODMAN=1`: 4202 pasan, **1 falla**, 1 ignorado.
Falla: `oracle::tests::cupo_segunda_pasada_con_respuestas_da_el_hallazgo` (`src/oracle/mod.rs:14892`). Los 92 tests de `oracle::revisor` pasan.

## 5. Qué quedó sin probar

La suite con podman (la corre el orquestador). Nada contra API ni `colab` real.

## 6. Preguntas para el planner

1. `cupo_segunda_pasada_con_respuestas_da_el_hallazgo` (en `src/oracle/mod.rs`, fuera de la tabla) asume que una sola tanda de respuestas cierra la evaluación. Con la clave nueva, el 3 de esa tanda dispara una segunda lectura con otra clave, que queda pendiente. Es el efecto buscado, no un defecto del código. **Decisión del organizador:** no toqué `mod.rs` y no hice commit del código. Arreglo propuesto: tras `responder_pedidos` llamar otra vez a `evaluar_con_cupo` y volver a `responder_pedidos` con la respuesta que corresponda (la segunda debe repetir el 3 para que la aserción de severidad 3 siga valiendo), luego pedir el veredicto. Habría que autorizar `src/oracle/mod.rs` para esa Tarea.
2. Un tercer test del mismo archivo con 2 pasadas podría comportarse igual con otros datos; solo este falló.

## 7. Cierre del orquestador (2026-12-24)

- Autoricé `src/oracle/mod.rs` para un solo test. Pasa a tres pasadas y comprueba que la segunda lectura deja un pedido propio.
- El test se llama ahora `cupo_con_las_dos_lecturas_respondidas_da_el_hallazgo`.
- El código se commiteó con la suite sin podman en verde.
