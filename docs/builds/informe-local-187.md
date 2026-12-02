# Informe de la Tarea 187

## 1. Resultado de la suite

Todo con `ROOT_SIN_PODMAN=1`.

- Base (c2bb7f0): no la corrí aparte. El conteo sale de restar los 8 tests nuevos: 3770 verdes en la suite de la biblioteca, 1 ignorado.
- Final: 3778 verdes, 0 fallas, 1 ignorado en la biblioteca. Los demás binarios de test dan 0 fallas.
- El hook de pre-commit corrió la suite entera y pasó al primer intento. Ningún test de tiempo falló.

## 2. Commits

| Punto | Defecto | Tests vistos en rojo | Commit |
|---|---|---|---|
| 1 | Pruebas daba sin veredicto cuando ningún mutante compila | `mutacion_todos_unviable_da_motivo_sin_viables`, `mutacion_sin_viables_con_listado_y_corrida_da_motivo_sin_viables`, `mutacion_sin_viables_da_valor_none`, `es_no_aplica_da_verdadero_cuando_ningun_mutante_compila`, `pruebas_sonda_sin_viables_da_no_aplica`, `no_aplica_pruebas_sin_viables_suma_aviso_y_deja_listo`, `pruebas_sin_viables_de_punta_a_punta_da_no_aplica` | 4e46af2 |

Guardas verdes antes y después: `mutacion_unviable_y_cazado_cuenta_solo_el_cazado`, `mutacion_unviable_y_timeout_cuenta_el_timeout`, base en Failure, reporte truncado, pedido que falta, motivos de la 181, huellas de las nueve dimensiones.

El subagente declaró la constante antes del rojo. Así el rojo falla por aserción y no por compilación.

## 3. Qué falló o quedó incompleto

Nada. Todo el punto 1 está hecho. Un test de punta a punta usa un ejecutor falso propio en `mod.rs` y no necesita podman.

## 4. Pruebas sin veredicto y no aplica

| Forma del reporte | Resultado |
|---|---|
| Base Success y todos los mutantes de la muestra Unviable | `no_aplica`: "ningún mutante del cambio compila". Aviso "Pruebas no aplica: ningún mutante del cambio compila". No frena la decisión. |
| Reporte sin mutantes | Sin veredicto, "sin mutantes para medir: ningún mutante es viable" (texto de antes) |
| Base Failure | Sin veredicto |
| Reporte truncado, o sin el mutante pedido | Sin veredicto |
| Plazo, error del ejecutor, resumen desconocido | Sin veredicto o error, como antes |
| Un Unviable y un Timeout | Mide: el Timeout cuenta como viable |
| Motivos de la 181 | `no_aplica`, sin cambio |

## 5. Tests que cambiaron de valor

- `mutacion_sin_viables_da_valor_none` (`src/oracle/mutacion.rs`): leía el prefijo "sin mutantes para medir". Ahora compara con `MOTIVO_SIN_VIABLES`. Es el literal que esta tarea cambia.
- Ningún test de calibración cambió de valor.

## 6. Llamadores revisados

Ninguna firma cambió. Se sumó la constante `MOTIVO_SIN_VIABLES`. No usé `codegraph`: no está instalado.
`parsear_outcomes` conserva su firma. Solo cambia el motivo de una rama.

## 7. Preguntas para el planner

1. Un reporte con cero mutantes ("sin mutantes para medir") sigue sin veredicto. El brief pide `no_aplica` solo cuando los mutantes existen y ninguno compila. Decisión: lo dejé como estaba. ¿Debe pasar también a `no_aplica`?
