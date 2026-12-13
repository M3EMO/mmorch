# Informe de la Tarea 197

Base Z14 = `2e53dcb`, rama `laptop/tarea-197`. Sin push.

## 1. Commits

| Parte | Commit | Qué |
|---|---|---|
| 1 | `e628ce9` | `guarda_config` vigila cada perfil de `[profile]` (`profile.<nombre>`, tabla entera). |
| 2 | `331dbc4` | `correr_vuelta_eficiencia` corre la guarda antes de la segunda evaluación. `PROMPT_EFICIENCIA` suma la oración. |
| 3 | `ec4eb8e` | `track comparar --commit-binario` (repetible) y `StatModelo.commits_binario`. |
| Informe | este commit | `docs/builds/informe-local-197.md`. |

## 2. Rojo y verde

- **Parte 1.** Rojo: `perfil_release_agregado_es_un_cambio`, `perfil_dev_cambiado_es_un_cambio`, `perfil_dev_borrado_es_un_cambio` y `perfil_release_package_foo_cambiado_cita_profile_release` daban 0 hallazgos. `perfil_dev_con_otro_orden_y_comentarios_no_es_cambio` pasó en rojo, como era esperable, porque afirma cero hallazgos. Verde: 29 tests de `guarda_config`. `defectos_de_calibracion_no_tocan_lo_que_vigila_la_guarda` sigue verde sin cambio.
- **Parte 2.** Rojo: `corre_eficiencia_vuelta_que_cambia_el_perfil_de_cargo_deja_la_primera_y_no_evalua_otra_vez` y `prompt_de_eficiencia_pide_no_tocar_perfil_ni_configuracion_de_build`. `corre_eficiencia_vuelta_que_cambia_solo_codigo_evalua_la_segunda_como_hoy` pasó en rojo, porque describe la conducta actual. Verde: 147 tests de `corre::corrida`.
- **Parte 3.** Rojo: compilación (faltaban `comparar_con_commits_en`, `validar_prefijos` y el campo `commits_binario`), no de aserción. Verde: 10 tests nuevos en `track/mod.rs` y 1 en `lib.rs` (prefijo de 6 caracteres da `Error::Uso`, código 2). Los tests de `comparar_en` no cambiaron.

## 3. Llamadores revisados

`codegraph` no está instalado en este entorno. Usé `grep -w` en todo el repo.

- `guarda_config::revisar`: `src/oracle/mod.rs:918` y, nuevo, `corrida.rs` en `correr_vuelta_eficiencia`. La firma no cambió.
- `quedarse_con_la_primera`: sin cambio de firma. La guarda entra por el `match` que ya la llamaba con el `Err(motivo)` de `segunda`.
- `PROMPT_EFICIENCIA`: `prompt_de_eficiencia` y el test con `starts_with`. Ningún otro test compara el literal exacto.
- `track::comparar` (`src/lib.rs`): ahora lo reemplaza `comparar_con_commits`. `comparar` y `comparar_en` conservan su firma y delegan con `&[]`.

## 4. Suite

`ROOT_SIN_PODMAN=1 tools/test-seguro.sh`: 4755 passed, 0 failed. La corrida con podman queda para el orquestador.

El hook falló una vez en el commit del informe, en `--test red_builder`. Pasó al reintentar sin cambios. Es el reintento único que pide el pedido; no lo investigué.

## 5. Qué quedó sin probar

- La guarda de `oracle/mod.rs` no corre en los tests de la Parte 2, porque `evaluar` es falso. Solo se prueba la guarda del lado de `corrida.rs`.
- Nada con podman. No hay `saltar_sin_podman` nuevo.
- No se midió B3 contra G28. Eso lo hace el orquestador después de la mezcla.

## 6. Preguntas para el planner

1. **Dónde va la oración nueva en `PROMPT_EFICIENCIA`.** La constante terminaba en `:` y le siguen las líneas de medidas. Decisión: `...hacé commit. <oración> Medidas:`. El texto sigue empezando igual. Si se prefiere la oración después de las medidas, hay que moverla a `prompt_de_eficiencia`.
2. **Cómo se valida el prefijo.** Decisión: `track::validar_prefijos` se llama desde `lib.rs` y da `Error::Uso` (código 2). `comparar_con_commits_en` no valida, porque quien la llama ya lo hizo.
3. **`commits_binario` cuenta filas sin veredicto.** Decisión: cuenta todas las filas no invalidadas, también las sin veredicto, aunque no entren en `n`.
4. **`r00t esquema` no publica `Comparacion` ni `StatModelo`.** Por eso `docs/interfaces.md` solo cambió en dos líneas de tablas más una fila nueva (`track::comparar_con_commits`). No hizo falta `ROOT_ACTUALIZAR_SNAPSHOT`.
