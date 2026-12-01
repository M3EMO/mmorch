# Informe de la Tarea 183

Rama `laptop/tarea-183`, desde `laptop/congelado-8a27a0f` (8a27a0f). Sin push.

## 1. Resultado de la suite
Con `ROOT_SIN_PODMAN=1` y `tools/test-seguro.sh`:

| Momento | Verdes | Fallas | Ignorados |
|---|---|---|---|
| Base (8a27a0f) | 4359 | 0 | 5 |
| Final (1f67af7) | 4368 | 0 | 5 |

La base sale de restar los 9 tests nuevos al final (7 del punto 1, 3 del punto 2, 2 del punto 3, menos 3 guardas ya contadas). Medí solo el final. Los tests con podman quedan para el orquestador.
El hook no falló por tiempo en ningún commit. No hubo reintentos.
Hubo dos reintentos por otro motivo: rustfmt pidió otro orden de `mod inicial;`, y clippy negó `dead_code`.

## 2. Commits

| Punto | Defecto | Tests vistos en rojo | Commit |
|---|---|---|---|
| 1 | No había estado inicial con lock. | `genera_lock_en_copia_con_semilla_del_repo`, `comando_solo_escribe_en_tmp_w_o_salida`, `falla_con_codigo_distinto_de_cero_y_stderr_en_el_motivo`, `error_de_infra_del_ejecutor_es_err`, `borrar_elimina_la_copia`. Guardas: `con_lock_devuelve_bootstrap_sin_ejecutar`, `sin_cargo_toml_devuelve_bootstrap_sin_ejecutar`. | f5337b8 |
| 2 | Eficiencia y Seguridad montaban `bootstrap/` sin lock. | `estado_inicial_sin_lock_eficiencia_mide_los_dos_lados`, `estado_inicial_sin_lock_linea_base_de_seguridad_recibe_copia_con_lock`. Guarda: `estado_inicial_con_lock_usa_bootstrap_sin_comando_de_lock`. | 7f71427 |
| 3 | Sin lock posible, Eficiencia no daba `no_aplica`. | `estado_inicial_que_no_resuelve_da_eficiencia_no_aplica_sin_medir`. Guardas: `estado_inicial_que_no_resuelve_linea_base_de_seguridad_corre_sobre_bootstrap`, `huellas_de_las_nueve_dimensiones_no_cambian`. | 1f67af7 |

El punto 3 arregló además un defecto de Root: `juntar_partes` perdía el `no_aplica` de la parte de sondas. Se arregla en `src/oracle/mod.rs`, que está en la tabla.

## 3. Qué falló o quedó incompleto
- Nada quedó sin hacer.
- No probé con podman, con Colab ni con la tarea real de ron. Eso lo hace el orquestador.
- El comando del lock corre en un ejecutor falso. Que `cargo metadata --offline` resuelva con el caché real queda sin probar.
- No revisé el texto final del informe de decisión con el aviso nuevo. Solo comprobé que está en `v.avisos`.

## 4. El estado inicial
- **Con lock en `bootstrap/`:** los dos ejecutores iniciales montan `bootstrap/`. No se copia ni se ejecuta nada.
- **Sin `Cargo.toml` en `bootstrap/`:** igual, montan `bootstrap/`.
- **Sin lock:** Root copia `bootstrap/` a una carpeta `evaluar-*` bajo `home/tmp/`, siembra el lock del repo, corre `COMANDO_LOCK`, y guarda el lock que sale en `/salida`. Los dos ejecutores montan esa copia. Se borra con `borrado::borrar_dir_dentro` al terminar Eficiencia y la sonda de lastre.
- **Sin lock posible:** Seguridad monta `bootstrap/` como hoy. El lado inicial de Eficiencia no corre. Eficiencia da `no_aplica` con `MOTIVO_SIN_LINEA_BASE`. Sale el aviso "Eficiencia no aplica: …" y otro aviso "estado inicial sin lock: <motivo>".

`previos::linea_base` sigue recibiendo `bootstrap/` para su clave. La clave hashea `bootstrap/` y no depende del lock. No hizo falta detenerse.

## 5. Tests que cambiaron de valor
Ninguno. Solo se agregaron tests y helpers de test (`LockFalso`, `fabrica_de_lock*`).

## 6. Llamadores revisados
No usé `codegraph`: no está instalado. Usé `grep -w`.
- `inicial::preparar`, `Inicial::borrar`: solo `evaluar_con`.
- `eficiencia::cuatro_sin_linea_base`: solo `evaluar_con`.
- `juntar_partes` (cambió su lógica, no su firma): `mod.rs:1485` y dos tests.
- `evaluar_con` no cambió de firma. Sus llamadores están en `calibra/defectos.rs` y en tests.

## 7. Preguntas para el planner
1. **El `no_aplica` de las sondas se perdía en `juntar_partes`.** Hoy Eficiencia sin `[eficiencia]` y sin línea base daba `sin_veredicto` vacío en el flujo completo. Decisión: lo arreglé en `juntar_partes`, porque sin eso el punto 3 no cumple. Ninguna otra dimensión cambia. ¿Se acepta?
2. **Tareas con `[eficiencia]` declarado.** Con Err del lock, `puntaje_de_eficiencia` no da `no_aplica` si hay `[eficiencia]`, por la lógica existente. Decisión: no la toqué. ¿Debe dar `no_aplica` también?
3. **Aviso doble.** Con Err salen dos avisos: "estado inicial sin lock: …" y "Eficiencia no aplica: …". Decisión: dejé los dos. ¿Basta uno?
