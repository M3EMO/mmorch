# Brief de la Tarea 183b para el builder local

Este brief vale solo. No necesita otra conversación. Es un brief corto del orquestador, por la regla de la vuelta 106. El planner lo revisa antes de la PR.

## El defecto

La Tarea 183 genera el `Cargo.lock` del estado inicial con `COMANDO_LOCK`, en `src/oracle/inicial.rs`. El orquestador lo probó con podman y un caché real, y falló.

- La reproducción local de ron dio el aviso "estado inicial sin lock: cargo metadata falló con código 101".
- El error dice que cargo buscó un crate en el índice de crates.io, en modo offline, y no lo halló.
- El caché sí trae ese crate en `/cache/vendor`.
- La causa: `COMANDO_LOCK` no lleva el `PRELUDIO` de `src/oracle/descarga.rs`.
- Sin el preludio, cargo no exporta `CARGO_HOME` ni copia `/cache/config.toml`. Entonces cargo no ve el reemplazo de fuente hacia el vendor.
- Todos los otros comandos de cargo en el contenedor empiezan con `PRELUDIO`. Por ejemplo, los de `src/oracle/eficiencia.rs` y `comando_clippy` en `src/oracle/perfiles/herramientas.rs`.

## Qué hacer

1. Hacé que el comando que corre `preparar` empiece con `PRELUDIO`. Elegí la forma con menos superficie. Por ejemplo, una función `comando_lock()` que devuelve `[PRELUDIO, "..."].concat()`, como `comando_clippy`.
2. El resto del comando no cambia: copia a `/tmp/w`, `cargo metadata --offline` y la copia del lock a `/salida`.
3. Ajustá los tests de `inicial.rs` que comparan el comando con `COMANDO_LOCK`.
4. Agregá un test de regresión sin podman: el comando que recibe el ejecutor empieza con `PRELUDIO` y contiene `cp /cache/config.toml`.
5. Agregá un comentario de una línea con el porqué.

No cambies otro comportamiento. No toques `src/oracle/descarga.rs`.

## Base, rama y límites

- Arrancá desde la punta de `laptop/tarea-183` (faea45c5). Trabajá en la rama nueva `laptop/tarea-183b`.
- Tocá solo `src/oracle/inicial.rs` y el informe `docs/builds/informe-local-183b.md`.
- Si el arreglo pide otro archivo, detenete y anotalo en el informe.
- No corras nada con podman. Exportá `ROOT_SIN_PODMAN=1`. El orquestador repite la prueba real con podman al mezclar.
- No uses `--no-verify` ni saltees tests.
- Ningún subagente deja archivos ni carpetas fuera de su worktree, ni siquiera en `/tmp`.

## El informe

El informe trae la tabla de commits, la suite completa con `tools/test-seguro.sh` y las "Preguntas para el planner".
