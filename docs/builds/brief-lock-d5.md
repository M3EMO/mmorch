# Brief del lock de D5 con versiones retiradas (vuelta 154)

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 154.

## Qué es esto

Root es un binario de Rust que evalúa el trabajo de un builder. D5 es el dataset que mide si Root encuentra bugs reales.
Cada par de D5 tiene un lado con un bug y un lado de control, sobre el historial de un repo público.
`armar_d5.py --lock-fechado` arma el `Cargo.lock` de cada par con `lock_d4.py`. El lock usa versiones publicadas antes de una fecha T.
T es la fecha de committer de B en un par minado, y la de C en un par inyectado.

## Por qué

**38 pares fallan con "lock posterior a la fecha sin motivo":** 20 del ajuste y 18 del final.

**La causa probable es una versión retirada (yanked) de crates.io.**
- `futures-util` tiene retiradas todas las versiones de 0.3.1 a 0.3.30. La primera versión sana es 0.3.31, del 2024-10-05.
- `ahash` tiene retiradas las versiones de 0.8.0 a 0.8.3. `serde` tiene retirada la 1.0.229.

**La falla ocurre en tres pasos:**
1. El método principal (`cargo generate-lockfile --publish-time`) rechaza las versiones retiradas. No queda ninguna versión anterior a T, y cargo falla.
2. El respaldo arma el lock con las versiones de hoy y baja paquete por paquete. `_candidatas` descarta las versiones retiradas, así que `futures-util` queda en la versión de hoy.
3. Esa versión arrastra dependencias nuevas. `verificar` las cuenta como pendientes sin motivo, y el par falla.

**`cargo update --precise` acepta una versión retirada.**
El planner lo probó en un registro de juguete con cargo 1.99.1: hoy quedan 2 pendientes, y con el arreglo quedan 0.
Una versión retirada también es fiel a la época, porque estaba publicada antes de T.

## Base y roles

- Trabajá en `~/.cache/root-wt/mineria-d5/`, en la laptop. No es un repo de git, y no hay commits.
- Leé antes `REGLAS_BUILDER.md` y `CONTRATO.md` de esa carpeta. Este brief manda si choca con ellos.
- Sonnet organiza y revisa. Haiku construye cada parte. Cada parte empieza con un test en rojo.
- Respaldá antes `lock_d4.py` como `lock_d4.py.v-antes-154` y `armar_d5.py` como `armar_d5.py.v-antes-154`.
- El builder no decide producto. Una duda va a "Preguntas para el planner" del informe.
- Corré todo en primer plano. Ningún subagente deja archivos fuera de `mineria-d5/`, tampoco en `/tmp`.

## Qué construís

### Parte 1. El respaldo acepta una versión retirada

En `lock_d4.py`, en `_candidatas`:
1. **Con una versión no retirada, compatible y anterior a la fecha,** la lista sale igual que hoy.
2. **Sin ninguna versión así,** la lista trae las retiradas, compatibles y anteriores a la fecha. Van de la más nueva a la más vieja, hasta 10.
3. La firma no cambia. `_bajar_rondas`, `_paso` y `verificar` no cambian.

**Tests, en `autoprueba_lock` de `armar_d5.py`.** El registro de juguete necesita dos cosas nuevas:
- una marca de versión retirada, que va a la fila del índice y al archivo de `fechas/`;
- un requisito propio por dependencia, como `=0.3.0`. Hoy todo requisito es `^1`.

Sumá estas filas. V es `2024-01-05T00:00:00Z` y N es `2024-09-01T00:00:00Z`. El T de juguete es 2024-06-01.

| Crate | Versión | Fecha | Retirada | Dependencias |
|---|---|---|---|---|
| `futa` | 0.3.0 | V | no | `utila ^0.3.0` |
| `futa` | 0.3.9 | N | no | `utila ^0.3.9` |
| `utila` | 0.3.0 | V | sí | `macra =0.3.0` |
| `utila` | 0.3.9 | N | no | `macra =0.3.9`, `nueva ^1` |
| `macra` | 0.3.0 | V | no | ninguna |
| `macra` | 0.3.9 | N | no | ninguna |
| `nueva` | 1.0.0 | N | no | ninguna |

- **Caso nuevo a:** un par con `futa = "0.3"` se arma. El método es `respaldo`. El lock trae `futa`, `utila` y `macra` en 0.3.0, y no trae `nueva`.
- **En rojo, el caso a falla** con "lock posterior a la fecha sin motivo: 2".
- **Caso nuevo b:** `_candidatas` de un crate con una versión sana y una retirada más nueva, las dos anteriores a T, devuelve solo la sana.
- **El caso 8a no cambia:** un paquete nuevo sin ninguna versión anterior a T sigue haciendo fallar el par.

### Parte 2. El registro de las versiones retiradas

1. **Función nueva en `lock_d4.py`: `retiradas_de(cfg, texto, T)`.** Da las parejas (crate, versión) del lock que están retiradas y son anteriores a T, en orden.
2. **`lock.json` suma la clave `retiradas`.** Es la unión de las retiradas de los tres locks: base, bug y control.
3. **En un par con método `propio`, `retiradas` vale `[]`.** Esa rama no consulta fechas hoy, y sigue sin consultarlas.
4. La línea que imprime el guion no cambia.

**Tests:** el caso a da `[["utila", "0.3.0"]]`. Un par sin retiradas da `[]`. Una segunda corrida da los mismos bytes.

### Parte 3. La lista de pendientes de un par que falla

Hoy el guion guarda solo el número de pendientes. Sin la lista, la causa se tiene que deducir.
1. **`ErrorPar` lleva un atributo `pendientes`,** con valor `None` por defecto. `preparar` lo llena en sus dos fallas de "lock posterior a la fecha sin motivo".
2. **`procesar` escribe `pares/<par>/lock-falla.json`** cuando el atributo trae una lista. Cada elemento es `[crate, versión, fecha de publicación o null]`.
3. **Un par que se arma borra su `lock-falla.json` viejo.**
4. **El mensaje de la falla no cambia, ni su fila de `descartados.jsonl`.** El orquestador los cuenta por texto.
5. **El guion no imprime la lista.** En el split final, un nombre de crate puede revelar el repo.

**Tests:** el caso 8a deja un `lock-falla.json` con `tcuatro`. Un par que falla y después se arma ya no lo tiene.

## Llamadores

Antes de cambiar una función, corré `grep -nw <nombre> *.py` en `mineria-d5/`. El planner ya vio:
- `_candidatas`: solo `_bajar_rondas`, dos veces. `_bajar_rondas` sirve a `_respaldo` y a `_regla_time`.
- `preparar`: `lock_del_par` de `armar_d5.py`.
- `mineria-d4/` es otra carpeta. No la toques.

## Archivos

| Parte | Archivo |
|---|---|
| 1 | `lock_d4.py`, `armar_d5.py` (solo la autoprueba) |
| 2 | `lock_d4.py`, `armar_d5.py` (solo la autoprueba) |
| 3 | `lock_d4.py`, `armar_d5.py` |
| Informe | `informe-lock-d5-retiradas.md`, en `mineria-d5/` |

`informe-lock-d5.md` ya existe y es de otro trabajo. No lo sobrescribas.

## Invariantes

- **Un paquete posterior a T sin motivo sigue haciendo fallar el par.** El chequeo no se afloja.
- **Ningún par real se rearma en esta tarea.** Los oráculos y los diffs que existen no cambian.
- **No edites guiones mientras corre un armado.** Verificá antes con `pgrep -af '^python3.*armar_d5[.]py'`. Si hay uno, detenete y anotalo.
- **El split final no sale en pantalla:** ni nombres, ni rutas, ni shas, ni crates.

## Límites

- No corras `armar_d5.py` sobre datos reales. Corré solo `--autoprueba`.
- No corras podman, `r00t`, Colab, `gh`, `claude` ni una API. La autoprueba no usa la red.
- No leas `oculto/`, `con_tests/`, archivos `*.sellado*`, `d5/` ni `home-d5/`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.

## Informe

Escribí `informe-lock-d5-retiradas.md` con estas secciones:
1. **Cambios,** por parte.
2. **Rojo y verde** de cada test.
3. **Autoprueba:** `python3 -I armar_d5.py --autoprueba` sale con 0.
4. **Qué quedó sin probar,** con su motivo.
5. **Preguntas para el planner,** numeradas, con la decisión que tomó el organizador.

Después, el orquestador rearma los pares del ajuste que fallaron y cuenta cuántos salen. Sigue los pasos de la vuelta 154.
