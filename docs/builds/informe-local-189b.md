# Informe de la Tarea 189b

Base: `laptop/tarea-189` (7049ce45). Rama: `laptop/tarea-189b`. Sin push. Con `ROOT_SIN_PODMAN=1` en todo el trabajo.

## 1. Commits

| Commit | Punto |
|---|---|
| 3d8c2ef | 1. Completitud `no_aplica` llega a la decisión (`informe.rs`) |
| f980c6a | 2. El alcance llega a Eficiencia (`mod.rs`) |
| 95308cb | 3. El memo elige el reporte de la repetición con nextest (`memo.rs`) |
| (este) | Informe |

En el commit del informe el hook falló en un solo test de tiempo (`red_builder::con_nombre_puesto_y_sosten_muerto_recrea`). Reintenté el commit una vez y pasó.

## 2. Rojo y verde

1. `informe::tests::completitud_no_aplica_no_dispara_completitud_bajo_minimo`
   - Rojo: `assertion left != right failed: completitud_bajo_minimo: completitud 0,000 < 0,900; left: NoListo`.
   - Verde: `ok` con `&& p.no_aplica.is_none()` en el filtro. `informe::`: 140 pasan.
2. `tests::eficiencia_de_produccion_lleva_el_alcance_de_la_tarea_a_nextest` (con control `eficiencia_de_produccion_sin_alcance_no_lleva_paquete_en_nextest`)
   - Rojo: `falta el alcance de [alcance]: ... cargo nextest run --offline --profile ci ...nextest.toml; s=$?`. Control: ok.
   - Verde: los dos pasan con `medir_con_alcance(..., &tarea.alcance_nextest(), ...)`. `oracle::`: 2572 pasan.
3. `memo::tests::memo_mutantes_muertos_prefiere_el_reporte_de_la_repeticion_con_nextest`
   - Rojo: `left: []`, `right: [MutanteMuerto { archivo: "src/a.rs", linea: 7, nombre: "muerto", .. }]`. El orden del `BTreeMap` (fallido primero) se afirma en el test.
   - Verde: `ok` al preferir el comando con `--test-tool nextest`. `memo::`: 23 pasan; `calibra`: 759 pasan.

Calibración de Eficiencia: las dos llamadas a `eficiencia::medir` de `calibra.rs` (4720, 4817) son helpers de test. La calibración real usa `oracle::evaluar` como evaluador (`lib.rs:200`), así que pasa por `mod.rs` y hereda el arreglo. `eficiencia.rs` y `calibra.rs` no se tocaron.

## 3. Llamadores revisados

Ninguna firma cambió. Se revisó con `grep -w`:
- `medir_con_alcance`: solo `mod.rs:973` fuera de `eficiencia.rs` (ya existía, sin cambio de firma).
- `salida_de_mutacion` (privada): solo `memo.rs:47`.
- `no_listo` (privada): `informe.rs:306` y tests.
- `mutantes_muertos`: `calibra.rs:2537`, `calibra/defectos.rs:182`, tests de `mod.rs:12159` y `:12201`; todos pasan.

## 4. Suite

`ROOT_SIN_PODMAN=1 tools/test-seguro.sh`: todo verde, 0 fallos. Biblioteca: 3807 pasan, 0 fallan, 1 ignorado. Los tests con podman quedan para el orquestador.

## 5. Preguntas para el planner

1. El bucle de `informe.rs` (`calibrada && sin_veredicto.is_none()`, regla `minimo_de_dimension`, ~línea 623) no filtra `no_aplica`. Hoy no dispara: `mod.rs` ~1094-1096 fuerza `calibrada = false` en los puntajes `no_aplica`. Pero un `Veredicto` armado a mano o viejo con `no_aplica` y `calibrada = true` daría valor 0 contra el mínimo. El brief pide revisar, no cambiar, y esa regla no estaba en la tabla de puntos. **Decisión: no la cambié.** Propongo sumarle `&& p.no_aplica.is_none()` en una tarea futura.
2. El memo elige el reporte de nextest por la subcadena `--test-tool nextest` en el comando, y si no hay, el primero como antes. **Decisión:** no mira si la base de cada reporte fue exitosa; si hubiera varias repeticiones con nextest, toma la primera en orden del `BTreeMap`.
3. `rustfmt --check` marca diferencias previas en `informe.rs` (orden de imports, líneas 7 y 17). **Decisión:** no las toqué, están fuera de alcance.
