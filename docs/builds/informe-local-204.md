# Informe local de la Tarea 204

## 1. Commits

| Parte | Commit | Archivo |
|---|---|---|
| 1 | `37a2519` Tarea 204: calibrar Eficiencia con base no_aplica da fila no_aplica sin correr casos | `src/oracle/calibra.rs` |
| Informe | este commit | `docs/builds/informe-local-204.md` |

Base: `5db24886` (Z19). Rama `laptop/tarea-204`, sin push. El hook pasó a la primera, sin reintentos.

## 2. Rojo y verde

| Test | Rojo (antes del cambio) | Verde |
|---|---|---|
| `calibra_eficiencia_con_base_no_aplica_por_inicial_sin_tests_sale_no_aplica` | falla: `fila.no_aplica` era `None`, se esperaba `MOTIVO_INICIAL_SIN_TESTS` | ok |
| `calibra_eficiencia_con_base_no_aplica_por_sin_linea_base_sale_no_aplica` | falla: `None` en vez de `MOTIVO_SIN_LINEA_BASE` | ok |
| `calibra_eficiencia_con_base_con_valor_corre_los_casos` (regresión) | ok desde el principio | ok |

Los dos primeros afirman también casos y no_aplicables vacíos y que el evaluador corre una sola vez.
"Inicial que no compila" usa `MOTIVO_SIN_LINEA_BASE`.

## 3. Llamadores revisados

No cambié ninguna firma. `codegraph` no está instalado, así que usé `grep -w`:
`calibrar_medida_con_defectos` tiene dos llamadores en `src/oracle/calibra.rs` (`calibrar_medida_con_hilos` y un test).
`motivo_eficiencia_no_aplica` queda igual.

## 4. Suite

`tools/test-seguro.sh` con `ROOT_SIN_PODMAN=1`: salida 0, 4838 tests pasan y 0 fallan en todos los binarios.
El cambio no toca esquemas: no regeneré `docs/interfaces.md`. `Fila` no cambió.

## 5. Qué quedó sin probar

- No verifiqué `r00t esquema fila` byte a byte contra Z19 con un comando aparte. Solo corrió el test de interfaces de la suite, y `Fila` no se tocó.
- Los tests que necesitan podman los corre el orquestador al mezclar.
- Solo probé con evaluadores falsos. No hubo calibración real de una tarea sin tests iniciales.

## 6. Preguntas para el planner

1. La fila `no_aplica` lleva `sonda_lastre` de la base y no `juicios_base` ni `extractos_base`. El brief no lo fija. Decisión: sonda sí, el resto vacío, como `fila_no_aplica`.
