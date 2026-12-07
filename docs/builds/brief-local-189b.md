# Brief corto de la Tarea 189b

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 142, y `docs/builds/informe-local-189.md` de la rama `laptop/tarea-189`.
Es un brief corto por la regla de la vuelta 106: el orquestador lo escribe para cerrar defectos que el builder vio y no pudo tocar.

## Base, rama y roles

- Arrancá desde `laptop/tarea-189` (7049ce45). Trabajá en la rama nueva `laptop/tarea-189b`.
- Valen todas las reglas de roles, commits y tests de `docs/builds/brief-local-189.md`.
- Sonnet organiza y revisa. Haiku construye cada parte. Cada parte empieza con un test en rojo.

## Qué construís

1. **Completitud `no_aplica` llega a la decisión.** En `src/oracle/informe.rs`, cerca de la línea 598, el `find` de Completitud no mira `no_aplica`. Una tarea sin requisitos da `NoListo` por `completitud_bajo_minimo`.
   - Sumá `&& p.no_aplica.is_none()` a ese filtro.
   - El test: una tarea sin requisitos y con las demás dimensiones sobre su mínimo no da `NoListo` por Completitud.
   - Revisá las otras reglas de `informe.rs` que lean un puntaje por dimensión. Ninguna regla trata `no_aplica` como un valor 0.
2. **El alcance llega a Eficiencia.** En `src/oracle/mod.rs`, cerca de la línea 973, la llamada de producción a Eficiencia no pasa el alcance.
   - Usá `medir_con_alcance` con `&tarea.alcance_nextest()`, como describe el punto 2 del informe de la 189.
   - Verificá si la calibración de Eficiencia pasa por el mismo camino. Si pasa por otro, pasale el alcance también.
   - El test: una tarea con `[alcance]` hace que los comandos de Eficiencia lleven `-p` y `--features`.
3. **El memo elige el reporte medible.** En `src/oracle/memo.rs`, la elección del comando de mutación toma el primero del `BTreeMap`.
   - Con una base fallida de `cargo test` y una repetición con nextest, el memo debe leer el reporte de nextest.
   - El test: dos comandos guardados, el fallido primero; `mutantes_muertos` lee el de nextest.

## Tabla de archivos

| Archivo | Cambio |
|---|---|
| `src/oracle/informe.rs` | Parte 1 y su test |
| `src/oracle/mod.rs` | Parte 2 y su test |
| `src/oracle/eficiencia.rs` | Solo si la calibración pide el alcance |
| `src/oracle/memo.rs` | Parte 3 y su test |
| `docs/builds/informe-local-189b.md` | Informe |

Un archivo fuera de la tabla frena el commit. Anotalo en el informe.

## Invariantes

- Ninguna huella de tarea de calibración cambia. Cada arreglo actúa solo con `no_aplica`, con `[alcance]` o con dos comandos de mutación guardados.
- No corras podman, cargo-mutants real, Colab real ni una API.

## Informe

Escribí `docs/builds/informe-local-189b.md`:
1. **Commits**, con su punto.
2. **Rojo y verde** de cada test.
3. **Llamadores revisados** de cada firma cambiada, con `grep -w`.
4. **Suite**: el resultado de `tools/test-seguro.sh`.
5. **Preguntas para el planner**: numeradas, con la decisión que tomaste.
