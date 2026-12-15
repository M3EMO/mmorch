# Informe de la Tarea 198

Base: `laptop/base-198` = 7698e16 (Z16 con la Tarea 192). Rama: `laptop/tarea-198`. Sin push.

## 1. Commits

| Commit | Parte |
|---|---|
| 0ff19b7 | Parte 1: `track::brecha`, `track::filas_con_brecha` y `track listar` con la clave `brecha` |
| d9d8e7c | Parte 2: `StatModelo.brecha_mediana` y `n_brecha` |
| 9f06bd0 | Parte 3: `--commit-binario-a` y `--commit-binario-b`, `comparar_por_lado(_en)`, `Comparacion.lado_mejor` |
| (este) | Informe |

Cada commit incluye su línea de `docs/interfaces.md`. Ninguna parte toca un esquema de `r00t esquema`, así que no se regeneró el snapshot.

## 2. Rojo y verde

Cada parte la hizo un subagente Haiku con el test primero.

- **Parte 1.** Rojo: `cargo test --lib track::` no compilaba (E0425, faltaban `brecha` y `filas_con_brecha`). Verde: 8 tests nuevos (0,25; -0,2; contrato 0 y oculto 0 dan `None`; sin mirar `invalida` ni estado; claves de la fila más `brecha`; ida y vuelta como `Fila`; `null` con oculto 0).
- **Parte 2.** Rojo: no compilaba (E0609, faltaban los campos). Con los campos en vacío, 6 tests fallaron por aserción. Verde: 6 tests (mediana impar 0,2 con `n_brecha` 3; par 0,3; invalidada y sin veredicto no cuentan; oculto 0 cuenta en `n` y no en `n_brecha`; config sin filas; filtro de commit antes de la mediana).
- **Parte 3.** Rojo: no compilaba (faltaban `comparar_por_lado_en`, `validar_prefijos_de` y `lado_mejor`). Verde: tests de `track` para el filtro por lado con la misma config (3 y 2), lado sin flag (3 y 5), rúbricas tras el filtro (error y no error) y `lado_mejor` `"a"`, `"b"` y `None`. Dos tests de `src/lib.rs`: `--commit-binario` con `-a` o `-b` da `Error::Uso` con código 2 sin leer `runs.jsonl`, y un prefijo de 6 caracteres en `-b` da código 2.

Los tests de `comparar_en` y de `comparar_con_commits_en` no cambiaron.

## 3. Llamadores revisados

`codegraph` no está instalado en este entorno. Usé `grep -w` en todo el repo.

- `validar_prefijos`: no cambia su firma. Delega en `validar_prefijos_de(flag, ..)`, nueva. `lib.rs` ahora llama a `validar_prefijos_de` para los tres flags.
- `comparar_con_commits_en`: su firma no cambia. Delega en `comparar_por_lado_en`.
- `comparar_con_commits`: ya no la llama `track_accion`, que usa `comparar_por_lado`. Queda pública y sin cambios.
- `stat_de`: sigue con la misma firma. Solo crece `StatModelo`. `StatModelo` y `Comparacion` de `track` se construyen solo en `src/track/mod.rs`. No toqué `src/oracle/eficiencia.rs`.
- `TrackAccion::Comparar` sumó dos campos. Solo lo usan `src/cli.rs` y `track_accion`.

## 4. Suite

- `tools/test-seguro.sh` con `ROOT_SIN_PODMAN=1`: 4795 passed, 0 failed. El hook de pre-commit corrió la suite entera en los tres commits.
- `r00t esquema fila` sale byte a byte igual que en 7698e16 (`cmp`).
- `cargo clippy --all-targets -- -D warnings` y `cargo fmt --check` limpios.
- El hook no tuvo fallas de tiempo, así que no hubo reintentos.

## 5. Qué quedó sin probar

- La suite con podman: la corre el orquestador.
- No corrí `track comparar` ni `track listar` contra un `runs.jsonl` real. Los tests usan archivos temporales y filas sintéticas.

## 6. Preguntas para el planner

1. Un subagente agregó dos tests de CLI en `tests/track.rs`, que no está en la tabla de archivos. Los descarté y escribí los mismos casos en el módulo de tests de `src/lib.rs`, que sí está en la tabla. Decisión: no tocar archivos fuera de la tabla. Si querés cobertura de proceso completo (código de salida del binario), `tests/track.rs` pide una tarea que lo autorice.
2. El mensaje de uso por mezclar flags nombra `--commit-binario` y el flag de lado que se usó (`-a` o `-b`). Si se usan los dos, nombra solo `-a`. Decisión: un solo flag en el mensaje alcanza para corregir el uso.
3. `track listar` sigue ignorando `--json`: imprime JSON siempre, como pedía el brief.
