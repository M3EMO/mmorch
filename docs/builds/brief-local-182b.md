# Brief de la Tarea 182b para el builder local

Este brief vale solo. No necesita otra conversación. Es un brief corto del orquestador, por la regla de la vuelta 106. El planner lo revisa antes de la PR.

## El defecto

La suite con podman de `laptop/cadena-182` (e2179962) dio una falla. El test `entrega_podman_correr_que_termina_enseguida_da_no_arranca`, en `tests/entrega.rs`, falló en la línea 108.

- El test pasó 3 de 3 veces cuando corrió solo.
- Su mecanismo es el mismo que arregló la Tarea 182 en el test vecino.
- El helper `entrega_con` fija `espera_segundos = 1`.
- Root lanza `correr`, duerme ese plazo y mira si el hijo terminó.
- Con la suite cargada, el contenedor tarda más de 1 s en morir. Entonces Root no ve el hallazgo "no arranca", y el `.expect` falla.

## Qué hacer

1. En `entrega_podman_correr_que_termina_enseguida_da_no_arranca`, usá `espera_segundos = 20`, como el test `entrega_podman_correr_que_muere_tras_mucha_salida_cita_su_ultima_linea`.
2. Usá el mismo patrón: `texto.replace("espera_segundos = 1\n", "espera_segundos = 20\n")`, con un `assert_ne!` que compruebe que el reemplazo cambió el texto.
3. Agregá un comentario de una línea con el porqué.
4. El test sigue probando lo mismo: severidad 3 y cita `adios`.

No cambies `entrega_con`, ningún otro test ni código de producción.

## Base, rama y límites

- Arrancá desde la punta de `laptop/tarea-182` (1854aea4). Trabajá en la rama nueva `laptop/tarea-182b`.
- Tocá solo `tests/entrega.rs` y el informe `docs/builds/informe-local-182b.md`.
- Si el arreglo pide otro archivo, detenete y anotalo en el informe.
- No corras nada con podman. Exportá `ROOT_SIN_PODMAN=1`. El orquestador corre el test con podman al mezclar.
- No uses `--no-verify` ni saltees tests.
- Ningún subagente deja archivos ni carpetas fuera de su worktree, ni siquiera en `/tmp`.

## El informe

El informe trae la tabla de commits, la suite completa con `tools/test-seguro.sh` y las "Preguntas para el planner".
