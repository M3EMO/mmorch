# Informe de la Tarea 179c

## Commits

| Commit | Contenido |
|---|---|
| (ver `git log`) Tarea 179c | `gasto_usd` impreso = suma de `cost_usd` de eventos `llamada` con `via` api, igual en completa y cortada. Solo `src/colab_corre.rs`. |
| Informe de la Tarea 179c | Este informe. |

## Rojo visto

- `importar_corre_completa_imprime_el_gasto_de_las_llamadas_de_api_no_usd_api`: panic, imprimía 0 (de `usd_api`) y esperaba 0,0802.
- `importar_corre_cortada_con_reserva_y_su_llamada_imprime_solo_la_llamada`: panic, imprimía 0,314 (0,22 + 0,094) y esperaba 0,094.
- `importar_corre_el_gasto_impreso_no_cambia_lo_que_entra_al_real`: guarda, verde antes y después (completa entra con 3 eventos; cortada con llamada y reserva, sin la sesión).

## Suite

`ROOT_SIN_PODMAN=1 tools/test-seguro.sh`: 4328 pasan, 0 fallan. Clippy limpio en lib y tests. No hizo falta reintentar el hook.

## Preguntas para el planner

1. `src/lib.rs:860` imprime el gasto con `{:.2}`, así que 0,0802 sale como "0.08" y 0,094 como "0.09". El brief limita el cambio a `colab_corre.rs`, así que no lo toqué. Decisión: dejar el formato. Si el análisis de D3 necesita los 4 decimales, hay que cambiar esa línea.
2. Un test viejo no cambió: ninguno asumía `usd_api` en una completa.
