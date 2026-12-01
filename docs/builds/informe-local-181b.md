# Informe de la Tarea 181b

## 1. Resultado de la suite

Con `ROOT_SIN_PODMAN=1` y `tools/test-seguro.sh`.

| Momento | Lib (`root`) | Suite entera |
|---|---|---|
| Base (6cdf4828) | 3690 verdes, 0 fallas, 1 ignorado | Todas verdes, 0 fallas |
| Final (punto 5) | 3705 verdes, 0 fallas, 1 ignorado | 4348 verdes, 0 fallas, 5 ignorados |

No medí el total de la base. Medí solo la lib. Los 15 tests nuevos están en la lib.
Ningún test de tiempo falló en el hook. No reintenté ningún commit.
Los tests con podman quedan para el orquestador.

## 2. Commits

| Punto | Defecto | Tests vistos en rojo | Commit |
|---|---|---|---|
| 1 | `es_no_aplica` no conocía los tres motivos nuevos | `es_no_aplica_da_verdadero_para_los_motivos_de_ausencia_estructural`. Guarda: `es_no_aplica_sigue_dando_verdadero_para_los_motivos_previos` | 2e10c16 |
| 2 | Eficiencia sin línea base daba sin veredicto | `eficiencia_con_las_cuatro_medidas_sin_linea_base_es_no_aplica`. Guardas: plazo vencido, medidas con valor, `[eficiencia]` declarada | f6c4d21 |
| 3 | Ninguno: Pruebas ya daba `no_aplica` con el punto 1 | Sin rojo. Tres guardas: sin código en el cambio, sin código en el repo, listado ilegible | e0f16f4 |
| 4 | El veredicto no avisaba | `no_aplica_eficiencia_sin_linea_base_suma_aviso_y_deja_listo`, `no_aplica_pruebas_sin_codigo_cambio_suma_aviso_y_deja_listo`, `no_aplica_suma_el_aviso_una_sola_vez`. Guardas: Entrega sin aviso, nueve huellas, misma `Version` | 908a586 |
| 5 | Nombre viejo de un test | No aplica: es un renombre | f55fee4 |

## 3. Qué falló o quedó incompleto

- El test del punto 5 usa podman. Se saltea con `ROOT_SIN_PODMAN=1`. Solo lo vi compilar.
- Punto 3: no fue necesario cambiar `mod.rs` ni `mutacion.rs`. Los tests de `no_aplica` de Pruebas pasaron en verde apenas existió el punto 1. Quedan como guardas.
- Punto 4: el test de `Listo` ya daba `Listo` antes del aviso. El veredicto armado a mano con `no_aplica` no frena en `informe.rs`. El rojo real es el aviso ausente.
- Punto 4: `veredicto_sano` no sirve para probar `Listo`. Da `NoListo` por un test oculto y por Completitud. Los tests arman un veredicto con las nueve dimensiones en 1.
- Punto 2: no probé la decisión `Listo` de punta a punta con la medición real. La prueba es unitaria.

## 4. No aplica y sin veredicto

| Dimensión | Motivo | Ahora |
|---|---|---|
| Eficiencia | `MOTIVO_SIN_LINEA_BASE`, en las cuatro medidas, sin `[eficiencia]` | `no_aplica` con aviso |
| Eficiencia | Misma ausencia, con `[eficiencia]` en la tarea | Sin veredicto, como antes |
| Eficiencia | Una medida con plazo vencido u otro motivo | Sin veredicto, frena |
| Eficiencia | Alguna medida con valor | Mide, como antes |
| Eficiencia | `MOTIVO_SIN_ESTADO_INICIAL`, `MOTIVO_SIN_EFICIENCIA` | `no_aplica` sin aviso, como antes |
| Pruebas | `MOTIVO_SIN_CODIGO_REPO` | `no_aplica` con aviso |
| Pruebas | `MOTIVO_SIN_CODIGO_CAMBIO` | `no_aplica` con aviso |
| Pruebas | Listado ilegible | Sin veredicto, frena |
| Entrega | `MOTIVO_SIN_ITEMS` | `no_aplica` sin aviso, como antes |

## 5. Tests que cambiaron de valor o de nombre

- `tests/mutacion.rs`: `mutacion_real_sin_mutantes_da_sin_mutantes_para_medir` pasa a `mutacion_real_sin_mutantes_no_tiene_codigo_que_mutar`. El contenido no cambia. El nombre decía el motivo viejo.
- Ningún otro test cambió de valor.
- Los informes viejos (`informe-local-181.md`, `2026-11-03-build-local-48.md`) nombran el test con el nombre viejo. No los toqué.

## 6. Llamadores revisados

No usé `codegraph`. No está instalado. Usé `grep -w`.

- `es_no_aplica`: un solo llamador, `juntar_partes` (`src/oracle/mod.rs:1777`). Solo suma motivos a la lista. La conducta de los motivos viejos no cambia.
- `puntaje_de_eficiencia`: la firma no cambió. Un llamador en `evaluar`. Los tests existentes de Eficiencia pasan.
- `sumar_avisos_de_no_aplica` y `nombre_de_dimension`: funciones nuevas, privadas. Dos llamadores: `evaluar_con` y `veredicto_de_corte`, antes de `informe::sumar_avisos_de_abstencion`.
- El nombre del test de `tests/mutacion.rs` no aparece en ningún otro `.rs`.

`git diff laptop/tarea-181 laptop/tarea-181b --stat` toca `src/oracle/mod.rs`, `tests/mutacion.rs` y este informe.
No toqué `calibra.rs`, `eficiencia.rs`, `mutacion.rs` ni `informe.rs`. Las nueve huellas son las de Z2, y un test lo fija.
No cambió ninguna versión de sondas ni el esquema. No sumé dependencias.

## 7. Preguntas para el planner

1. **`nombre_de_dimension` duplica a `informe::nombre_dimension`.** Esa es privada y `informe.rs` estaba prohibido. Decisión: dupliqué la función en `mod.rs`, con los mismos nombres. Conviene hacer pública la de `informe.rs` en otra tarea y borrar la copia.
2. **El aviso entra por `mod.rs`, no por `informe.rs`.** Decisión: lo sumé antes de `sumar_avisos_de_abstencion`. Así evité tocar `informe.rs`. El planner decide si el aviso debe vivir en `informe.rs`.
3. **Con `[eficiencia]` y sin línea base, Eficiencia sigue sin veredicto y frena.** El brief dice que el banco decide como hoy. Decisión: lo dejé así y fijé el valor con una guarda. El planner decide si ese caso también debe ser `no_aplica`.
4. **Un subagente intentó redirigir salida a `/tmp`.** El permiso lo denegó. No quedó ningún archivo. Lo anoto por la regla de temporales.
