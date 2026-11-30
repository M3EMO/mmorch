# Brief de la Tarea 179c para el builder local

Este brief vale solo. No necesita otra conversación. La Tarea 179c arregla el gasto que imprime `colab importar --corre`. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta (113), sección 2.

## El defecto

La importación imprime un gasto de API por vuelta. Ese número está mal en los dos casos.

- **En una completa,** imprime `resumen.usd_api`. Ese campo cuenta solo la API del builder, que va por cupo, así que da 0.
- En el piloto repetido de D3, la fila traía `usd_api` en 0. Sus eventos traían llamadas con `via` igual a `api` por 0,0802 USD.
- **En una cortada,** desde la Tarea 179, suma las llamadas y también las reservas. Una reserva es el peor caso que Root aparta antes de llamar.
- Sumar la reserva junto con su llamada cuenta dos veces. En el primer piloto, imprimiría cerca de 0,314 USD en lugar de 0,094.

El gasto de S2 ya está bien. `gasto_api_desde`, en `src/observe/uso.rs`, suma las llamadas de API y las reservas abiertas. Este defecto toca solo el número impreso, que el orquestador anota y que el análisis de D3 usa.

## Qué hacer

1. **Tests en rojo primero,** en `src/colab_corre.rs`:
   - una completa con `resumen.usd_api` en 0 y llamadas de API por 0,0802 USD imprime 0,0802;
   - una cortada con una reserva de 0,22 USD y su llamada de 0,094 USD imprime 0,094;
   - una guarda: los eventos que entran al real son los mismos que hoy, en la completa y en la cortada.
2. **El gasto impreso** es la suma de los eventos de la vuelta con tipo `llamada` y `via` igual a `api`.
3. Esa suma vale igual para una completa y para una cortada. No suma las reservas, y no usa `resumen.usd_api`.
4. **Lo que entra al real no cambia.** La completa entra con todos sus eventos, y la cortada con sus llamadas y sus reservas.

No cambies `resumen.usd_api` ni el gasto de S2.

## Base, rama y límites

- Arrancá desde la punta de `laptop/cadena-179` (6f2c5827). Trabajá en la rama nueva `laptop/tarea-179c`.
- Tocá solo `src/colab_corre.rs` y el informe `docs/builds/informe-local-179c.md`.
- Si el arreglo pide otro archivo, detenete y anotalo en el informe.
- No corras nada con podman. Exportá `ROOT_SIN_PODMAN=1`.
- No uses `--no-verify` ni saltees tests.
- Ningún subagente deja archivos ni carpetas fuera de su worktree, ni siquiera en `/tmp`.

## El informe

El informe trae la tabla de commits, el rojo visto de cada test, la suite completa con `tools/test-seguro.sh` y las "Preguntas para el planner".
