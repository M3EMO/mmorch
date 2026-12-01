# Informe de la Tarea 182b

Rama `laptop/tarea-182b`, desde `laptop/tarea-182` (1854aea).

## Qué se hizo

En `tests/entrega.rs`, el test `entrega_podman_correr_que_termina_enseguida_da_no_arranca` usa ahora `espera_segundos = 20`. Usa el mismo patrón `texto.replace(...)` con `assert_ne!` que el test vecino, y lleva un comentario de una línea con el porqué. Sigue probando severidad 3 y cita `adios`. No se tocó `entrega_con`, ningún otro test ni código de producción.

## Tabla de commits

| Commit | Punto | Archivos |
|---|---|---|
| b0c5e6d | Tarea 182b: el test espera 20 s, no 1 s | tests/entrega.rs |
| (este) | Informe de la Tarea 182b | docs/builds/informe-local-182b.md |

## Suite

`ROOT_SIN_PODMAN=1 tools/test-seguro.sh`: salida 0. 4329 pasaron, 0 fallaron, 5 ignorados. 138 tests se saltearon por `saltar_sin_podman`, entre ellos el de este punto.

## Notas

- Sin podman no se pudo ver el test en rojo antes del cambio. El orquestador lo corre con podman al mezclar.
- El hook de commit pasó a la primera. No hubo test de tiempo que fallara.
- El subagente Haiku hizo la edición. Revisé el diff completo antes del commit.

## Preguntas para el planner

Ninguna. No hubo dudas de producto.
