# Informe de la Tarea 179

## 1. Resultado de la suite

Todo con `ROOT_SIN_PODMAN=1` y `tools/test-seguro.sh`.

| Momento | Verdes | Fallas | Ignorados |
|---|---|---|---|
| Base (0fd7195, la biblioteca) | 3664 | 0 | 1 |
| Base (suma de todos los binarios) | 4307 | 0 | 5 |
| Final (suma de todos los binarios) | 4325 | 0 | 5 |

La base total sale del final menos los 18 tests nuevos. El hook de pre-commit corrió la suite en los cuatro commits. Ningún test de tiempo falló. No hubo reintentos.

## 2. Commits

| Punto | Defecto | Tests vistos en rojo | Commit |
|---|---|---|---|
| 1 | Una dimensión sin calibrar y sin veredicto dejaba `SinDecision` | `informe_arquitectura_sin_calibrar_sin_veredicto_no_frena_y_da_listo` | db0fa8a |
| 2 | La abstención que no frena no quedaba visible | `aviso_arquitectura_sin_calibrar_se_abstuvo_se_suma`, `resumen_nombra_arquitectura_abstenida_que_no_frena` | 0c21efe |
| 3 | Una fila `SinVeredicto` entraba como cortada | `importar_corre_sin_veredicto_con_fila_entra_como_completa` | e62c22e |
| 4 | El gasto de una cortada con fila salía de `usd_api` | `importar_corre_cortada_con_fila_usa_el_gasto_de_los_eventos_no_usd_api` | 7819ce8 |

Guardas verdes desde el inicio:
- Punto 1: Arquitectura calibrada, Completitud sin calibrar, Seguridad sin calibrar que bloquea, `NoListo` y `Bloqueado` que ganan, y las huellas de las nueve dimensiones (`huellas_de_las_nueve_dimensiones_no_cambian`, con los valores de Z como literales).
- Punto 2: sin abstenciones no hay aviso, el aviso no se repite, y no hay aviso para una calibrada, Completitud, una inestable ni una `no_aplica`. Estos ocho tests cayeron en rojo antes por un `todo!()` de la firma. Su valor real se ve con la implementación.
- Punto 3: sin fila, plazo vencido con fila, y cupo agotado con fila (ya existía).
- Punto 4: una completa sigue entrando con todos sus eventos, y los tests de anulación de la 178 siguen verdes.

## 3. Qué falló o quedó incompleto

- Nada quedó sin hacer.
- No corrí podman, `corre`, `calibrar`, la validez ni la pasada. Los corre el orquestador.
- Ningún test usa `saltar_sin_podman`. No hizo falta.
- Revisé el orden del punto 1: `Puntaje.calibrada` ya está puesto cuando corre `decidir`. `evaluar_con` lo fija antes de `informar_con`.
- No usé `codegraph`. Busqué con `grep -w`.
- Un subagente dejó `/tmp/suite-local121.log` fuera del worktree. Lo borré con `rm`. No pasó por `src/borrado.rs`, porque no es un archivo de Root.

## 4. La regla de decisión

| Dimensión sin veredicto | Frena la decisión |
|---|---|
| Calibrada | Sí (P103 a) |
| Sin calibrar, Completitud | Sí |
| Sin calibrar, con rúbrica que bloquea (hoy Seguridad) | Sí, con `dimension_que_bloquea_sin_veredicto` |
| Sin calibrar, cualquier otra | No. Deja un aviso y una frase en el resumen (P135 b) |
| Inestable, sin calibrar | Como antes (P104 b): solo frena si es Seguridad, Completitud o bloquea |
| `no_aplica` | No cuenta |

La evidencia de `Bloqueado` y de `NoListo` gana a todo, como antes. Ninguna huella cambia.

## 5. Tests que cambiaron de valor

Estos tests probaban P103 a con una dimensión sin calibrar. Ahora marcan la dimensión como calibrada y siguen probando la regla vieja:
- `informe_diseno_sin_veredicto_da_sin_decision_y_nombra_la_regla`
- `informe_diseno_inestable_y_arquitectura_sin_juez_dan_sin_decision_con_arquitectura`
- `informe_veredicto_viejo_sin_no_aplica_con_diseno_sin_veredicto_da_sin_decision`
- `informe_eficiencia_sin_veredicto_da_sin_decision_y_la_lista_en_confianza`

Estos dos esperaban "Sin medir" para una dimensión sin calibrar:
- `informe_resumen_sin_veredicto_nombra_la_dimension_sin_medir`: marca Diseño como calibrada.
- `informe_resumen_sin_veredicto_nombra_las_dos_dimensiones_sin_medir`: pasó a llamarse `informe_resumen_nombra_las_dos_dimensiones_abstenidas_que_no_frenan`. Ahora espera la frase de abstenidas.

Todos están en `src/oracle/informe.rs`. Ningún test de otro archivo cambió.

## 6. Llamadores revisados

- `sin_veredicto_que_frena`: sin cambio de firma. Solo se llama desde `informe.rs`.
- `informar_con`: sin cambio de firma. Llamadores: `src/oracle/mod.rs:1112` y `:2297`, y los tests de `src/oracle/previos.rs:905` y `:944`.
- `sumar_avisos_de_abstencion`: función nueva en `informe.rs`. Sus llamadores son `src/oracle/mod.rs:1111` y `:2296`.
- `es_sin_veredicto`: salió del `use` de `colab_corre.rs`. Sigue en `aprende.rs` y `track/mod.rs`.
- `ClaseCorrida`: sin cambio de forma. Cambió su regla y su doc.
- El gasto de la importación se imprime en `src/lib.rs:860`. No hizo falta tocarlo.

## 7. Preguntas para el planner

1. **¿El resumen debe repetir la dimensión abstenida en "Sin medir"?** Decisión: no. Va en una frase aparte, "Sin calibrar y abstenida, no frena la decisión: X.". "Sin medir" queda solo para lo que frena.
2. **¿El aviso entra en `Veredicto.avisos` también en `veredicto_de_corte`?** Decisión: sí, con la misma función. Es idempotente.
3. **¿El gasto de una completa también debe salir de los eventos?** El brief habla solo de la cortada. Decisión: la completa sigue con `resumen.usd_api`. Un cambio ahí queda para el planner.
4. **El aviso de abstención usa el criterio con las rúbricas del llamador.** Con rúbricas vacías (algunos tests), Seguridad sin calibrar contaría como abstenida. En producción se pasan las rúbricas embebidas, así que no pasa.
