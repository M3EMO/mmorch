# Informe de la Tarea 181

La tarea queda **incompleta**. Los puntos 1 y 2 están hechos. El punto 3 se detuvo, por una regla del brief.

## 1. Resultado de la suite

Con `ROOT_SIN_PODMAN=1` y `tools/test-seguro.sh`.

- **Base (26429833):** la lib dio 3685 verdes, 0 fallas, 1 ignorado. No sumé los otros binarios de test.
- **Final:** todos los binarios suman 4333 verdes, 0 fallas, 5 ignorados.
- Ningún test de tiempo falló en el hook. No hizo falta reintentar ningún commit.

## 2. Commits

| Punto | Defecto | Tests vistos en rojo | Commit |
|---|---|---|---|
| 1 | Con el inicial sin compilar, Eficiencia daba "inicial: sin lista de tests". | `inicial_que_no_compila_sin_lista_y_repo_sano_da_sin_linea_base`. Guardas: `inicial_que_vence_su_plazo_no_es_sin_linea_base`, `dos_lados_que_compilan_miden_como_hoy`, `repo_que_no_compila_no_es_sin_linea_base`. | 2f35631 |
| 2 | Pruebas daba motivos que no distinguen "nada que mutar". | `mutacion_con_cambios_sin_mutantes_dentro_da_sin_veredicto`, `mutacion_listado_vacio_es_sin_mutantes_para_medir`. Guardas: `mutacion_listado_ilegible_no_usa_motivos_de_sin_codigo`, `mutacion_con_cambios_filtra_la_corrida_a_los_mutantes_dentro`. | 7ce6830 |
| 3 | Sin hacer. | Ninguno. | Ninguno |

En el punto 1, el test en rojo se vio con la constante ya definida. Sin ella no compilaba.

## 3. Qué falló o quedó incompleto

- **Punto 3 sin hacer.** El brief dice: si el archivo del `no_aplica` no es uno de los dos, detenerse. Ese archivo es `src/oracle/mod.rs`. No lo toqué.
- **Los puntos 1 y 2 no cambian ninguna decisión todavía.** Solo dan motivos propios. Un puntaje pasa a `no_aplica` en `mod.rs`.
- **Lo que falta en `mod.rs`:**
  - agregar `eficiencia::MOTIVO_SIN_LINEA_BASE`, `mutacion::MOTIVO_SIN_CODIGO_REPO` y `mutacion::MOTIVO_SIN_CODIGO_CAMBIO` a `es_no_aplica` (línea 2246);
  - hacer que `puntaje_de_eficiencia` (línea 2051) devuelva `puntaje_no_aplica` con el motivo de las medidas, no `sin_veredicto_puntaje`;
  - hacer lo mismo en la ruta de Pruebas: `juntar_partes` ya usa `es_no_aplica` en la rama de sondas;
  - agregar el aviso "<Dimensión> no aplica: <motivo>" al veredicto;
  - agregar los tres tests del punto 3 (decisión `Listo` con el aviso, calibración igual entre base sin veredicto y `no_aplica`, nueve huellas de Z2).
- **No se probó:** el aviso, la decisión `Listo` y la guarda de calibración. Todo eso depende del punto 3.
- **No se corrió** `tests/mutacion.rs` con podman. Lo corre el orquestador al mezclar.

## 4. No aplica y sin veredicto

| Dimensión | Causa | Da ahora (rama) | Da tras el punto 3 |
|---|---|---|---|
| Eficiencia | El inicial no compila (`could not compile` o `error[E`) y el repo compila con lista. | Medidas sin valor, motivo `MOTIVO_SIN_LINEA_BASE`. Sigue sin veredicto. | `no_aplica` |
| Eficiencia | Plazo, salida ilegible o error del ejecutor en el inicial. | Sin veredicto, como en la base. | Sin veredicto |
| Eficiencia | El repo no compila. | Como en la base. | Como en la base |
| Pruebas | Ningún mutante dentro del cambio. | Sin veredicto, motivo "el cambio no tiene código que mutar". | `no_aplica` |
| Pruebas | Listado sin mutantes. | Sin veredicto, motivo "el repo no tiene código que mutar". | `no_aplica` |
| Pruebas | Listado ilegible. | Sin veredicto, como en la base. | Sin veredicto |

## 5. Tests que cambiaron de valor

- `mutacion_con_cambios_sin_mutantes_dentro_da_sin_veredicto` (`src/oracle/mutacion.rs`): ahora compara con `MOTIVO_SIN_CODIGO_CAMBIO`.
- `mutacion_listado_vacio_es_sin_mutantes_para_medir` (`src/oracle/mutacion.rs`): ahora compara con `MOTIVO_SIN_CODIGO_REPO`.
- `mutacion_real_sin_mutantes_da_sin_mutantes_para_medir` (`tests/mutacion.rs:156`): lee el literal nuevo "el repo no tiene código que mutar". Usa podman. Se saltea con `ROOT_SIN_PODMAN=1`, así que no lo vi correr.

## 6. Llamadores revisados

No usé `codegraph`. Usé `grep -w`.

- Ninguna firma cambió. `leer_listas` mantiene su firma y ahora llama a `leer_lista_y_causa`. Sus llamadores están en `eficiencia.rs` líneas 1336 y 1404, sin cambio.
- Las tres constantes nuevas no tienen llamadores fuera de su archivo.
- `mutacion::MOTIVO_SIN_*` es `pub(crate)`. `tests/mutacion.rs` es un crate aparte y usa el literal.

## 7. Preguntas para el planner

1. **¿Se amplía la tabla con `src/oracle/mod.rs` para el punto 3?** Los puntos 1 y 2 no pueden dar `no_aplica` sin ese archivo. Decisión: me detuve, como manda el brief. El brief debería nombrar `mod.rs` en los puntos 1, 2 y 3.
2. **Eficiencia con el inicial sin compilar: ¿la referencia guarda el motivo?** Decisión: sí. La `Referencia` guarda `MOTIVO_SIN_LINEA_BASE` en lista, filtro, compilación y tamaño. Así `medir_contra_referencia` da el mismo motivo y no mide contra nada.
3. **Cómo se detecta "no compila":** no hay `lista.xml` y stdout o stderr traen `could not compile` o `error[E`. Un `Err` del ejecutor nunca cuenta. Decisión tomada por el brief; lo anoto por si el planner quiere más señales.
