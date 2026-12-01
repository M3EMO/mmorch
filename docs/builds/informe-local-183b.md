# Informe local de la Tarea 183b

## Resumen

`COMANDO_LOCK` (`src/oracle/inicial.rs`) ahora empieza con el texto de `PRELUDIO`. Así cargo exporta `CARGO_HOME` y copia `/cache/config.toml`, y ve el reemplazo de fuente hacia `/cache/vendor`. El resto del comando no cambió. No toqué `descarga.rs` ni `mod.rs`.

## Commits

| Commit | Contenido |
|---|---|
| 79b0c72 | Tarea 183b: el comando del lock empieza con PRELUDIO (`src/oracle/inicial.rs`) |
| (este) | Informe de la Tarea 183b |

El hook pasó al primer intento. No hubo test de tiempo fallido.

## Cómo se hizo

- Un subagente Haiku escribió el test `comando_lock_empieza_con_preludio` y lo corrió en rojo. Falló por la aserción `starts_with(PRELUDIO)`. Después puso el arreglo en verde.
- El test comprueba dos cosas. `COMANDO_LOCK` empieza con `PRELUDIO`. El comando que recibe el ejecutor empieza con `PRELUDIO` y contiene `cp /cache/config.toml`. No usa podman.
- `comando_solo_escribe_en_tmp_w_o_salida` ahora quita `PRELUDIO` antes de revisar los destinos de `cp`. El preludio copia a `$CARGO_HOME`.
- El comentario de una línea explica el porqué.

## Suite

`ROOT_SIN_PODMAN=1 tools/test-seguro.sh`: 3726 passed, 0 failed, 1 ignored en la lib. Todos los otros binarios de test dieron ok. `cargo fmt --check` pasó. Los tests de `mod.rs` con `LockFalso` siguen en verde.

## Lo que no se probó

No corrí podman. El orquestador debe repetir la prueba real con caché al mezclar. Ahí se ve si el aviso "estado inicial sin lock: cargo metadata falló con código 101" desaparece.

## Preguntas para el planner

1. **`COMANDO_LOCK` sigue siendo `const`, no `comando_lock()`.**
   - El brief sugería una función `comando_lock()`.
   - `src/oracle/mod.rs` usa `inicial::COMANDO_LOCK` en tres sitios (líneas 7204, 7321 y 7362). Cambiar a función obligaba a tocar `mod.rs`, que el brief no permite.
   - Decisión: dejé la `const` con el texto del preludio escrito dentro del literal. Duplica el texto de `PRELUDIO`. Dos tests vigilan que no se desfasen.
   - Si prefiere la función, hay que cambiar esos tres sitios de `mod.rs` en una tarea aparte.
2. `descarga.rs:171` tiene otra constante privada `COMANDO_LOCK` (con `cargo generate-lockfile`). No la toqué. Es otro camino, y el brief dice que no se toque `descarga.rs`.
