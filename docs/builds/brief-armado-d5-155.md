# Brief del armado de D5: índices de fechas y configuración vigilada (vuelta 155)

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 155.

## Qué es esto

Root es un binario de Rust que evalúa el trabajo de un builder. D5 es el dataset que mide si Root encuentra bugs reales.
Cada par de D5 tiene un lado con un bug y un lado de control. Los dos salen de un repo público.
- `armar_d5.py --lock-fechado` arma las tareas `d5-<par>` y `d5e-<par>`, con un `bootstrap/` y dos diffs.
- `lock_d4.py` arma el `Cargo.lock` con versiones publicadas antes de una fecha T.
- `verificar_d5.py` aplica cada diff sobre el bootstrap, corre `r00t oraculo evaluar` y guarda una fila por lado.

## Por qué

**Defecto 1: un índice de fechas viejo hace fallar el lock.**
- `versiones_de` guarda el índice de cada crate en `fechas/<crate>.json` y no lo vuelve a bajar.
- `autocfg` 1.5.2 salió el 2026-12-14. El índice guardado era del 13.
- `fecha_de` da `None` para esa versión. `_bajar_rondas` saltea un paquete sin fecha, y `verificar` lo cuenta como pendiente.
- Dos pares del ajuste fallaron solo por eso. Cada versión nueva en crates.io puede repetir la falla.

**Defecto 2: la guarda de configuración de Root frena pares sanos.**
- La guarda compara `bootstrap/` con el repo evaluado. Con un cambio vigilado, Root da `sin_veredicto` y no corre tests.
- La regla supone que el cambio es de un builder. En D5, el cambio es del commit real.
- De 43 pares armados del ajuste, la guarda frena 3. En 2, los dos lados agregan el mismo `[profile.test]`. En 1, solo el control cambia.

**Defecto 3: `verificar_d5.py` anota ese freno como "no compila".** El conteo de causas queda mal.

## Base y roles

- Trabajá en `~/.cache/root-wt/mineria-d5/`, en la laptop. No es un repo de git, y no hay commits.
- Leé antes `REGLAS_BUILDER.md` y `CONTRATO.md` de esa carpeta. Este brief manda si choca con ellos.
- Sonnet organiza y revisa. Haiku construye cada parte. Cada parte empieza con un test en rojo.
- Respaldá antes `lock_d4.py`, `armar_d5.py` y `verificar_d5.py`, con el sufijo `.v-antes-155`.
- El builder no decide producto. Una duda va a "Preguntas para el planner" del informe.
- Corré todo en primer plano. Ningún subagente deja archivos fuera de `mineria-d5/`, tampoco en `/tmp`.

## Qué construís

### Parte 1. `fecha_de` refresca un índice que no conoce la versión

En `lock_d4.py`:
1. **Con la versión en el índice guardado,** `fecha_de` responde igual que hoy y no usa la red.
2. **Sin la versión en el índice guardado,** baja el índice del crate una vez. Después lo reemplaza con `_escribe_atomico` y busca de nuevo.
3. **Cada crate se baja como máximo una vez por proceso.** Un índice que el proceso acaba de bajar no se baja otra vez. La marca distingue la carpeta `fechas` de cada `Config`.
4. **Si la versión tampoco está en el índice nuevo,** la fecha es `None`, y el par falla como hoy.
5. **Si la red falla,** sale `ErrorPar("sin fecha de la API")`, y el índice viejo queda intacto.
6. Las firmas de `fecha_de`, `versiones_de` y `verificar` no cambian.

**Tests, en la autoprueba de `armar_d5.py`,** con una descarga falsa que cuenta sus llamadas:
- Un índice guardado sin la versión nueva da su fecha después de 1 descarga. El archivo guardado queda al día.
- Dos consultas de una versión que no existe dan `None` con 1 sola descarga.
- Una versión conocida no descarga nada.
- Una descarga que falla da `ErrorPar`, y los bytes del índice viejo no cambian.
- Un par cuyo crate trae la versión de hoy fuera del índice guardado se arma. En rojo, falla con "lock posterior a la fecha sin motivo: 1".

### Parte 2. El bootstrap comparte el perfil que los dos lados agregan

**La regla de la guarda vive en `src/oracle/guarda_config.rs` de Root.** `~/.cache/root-wt/orquestador/contar-guarda-d5.py` ya la copia en Python, en las funciones `claves` y `guarda`.

Módulo nuevo: `config_d5.py`. `procesar_par` lo llama después del lock y antes de escribir cualquier archivo.
1. **Armá tres árboles en un temporal:** la base (B^ con su lock), el lado bug y el lado control. Los lados salen de aplicar los diffs sobre la base.
2. **Calculá los cambios vigilados de cada lado** contra la base.
3. **Decidí con esta tabla:**

| Cambios del bug | Cambios del control | Qué hace |
|---|---|---|
| ninguno | ninguno | Nada. Los bytes que salen son los de hoy. |
| iguales, y todos agregan un `profile.<nombre>` que la base no tiene | iguales | Agrega esos perfiles a la base |
| iguales, con cualquier otro cambio | iguales | `Excluido("configuración vigilada: cambio sin arreglo")` |
| distintos | distintos | `Excluido("configuración vigilada: distinta entre lados")` |

4. **Para agregar un perfil,** sumá su tabla al final del `Cargo.toml` de la base. No cambies las líneas que ya existen.
   - Escribí solo textos, enteros, booleanos y subtablas. Con otro tipo de valor, el par sale como "cambio sin arreglo".
   - Después, leé el archivo nuevo y volvé a calcular los cambios de los dos lados. Si queda alguno, el par sale igual.
5. **Los diffs se recalculan** de la base nueva a cada lado, con `lock_d4.diff_de_arboles`.
6. **Los árboles finales de los dos lados no cambian ni un byte.** Solo cambia la base.
7. **Las dos tareas, `d5-` y `d5e-`, reciben el `Cargo.toml` nuevo en su bootstrap.** `escribir_tarea` suma un parámetro con valor por defecto `None`.
8. **`pares/<par>/config.json`** guarda la lista de claves agregadas a la base. Un par sin cambios no lo tiene.

**El rearmado de un par inyectado necesita los diffs originales.**
- `diffs_de` lee `bug.diff` y `control.diff`, y `procesar_par` los reescribe. Un diff contra la base nueva no sirve para rearmar sobre C^.
- Antes de reescribirlos, guardá los de antes de esta parte como `bug.sin-config.diff` y `control.sin-config.diff`.
- `diffs_de` lee esos dos archivos cuando existen los dos.
- Un par minado no los necesita, porque sus diffs salen del clon.

**Tests, con repos de juguete:**
- Los dos lados agregan `[profile.test] debug = 2`. El bootstrap lo trae, y los cambios vigilados de los dos lados quedan vacíos.
- En ese caso, los árboles finales de los dos lados son iguales a los de antes, byte a byte.
- Un par inyectado con ese cambio, armado dos veces, da los mismos bytes las dos veces.
- Solo el control agrega `[[bench]]` con `harness = false`. El par sale excluido, y no se escribe ninguna tarea ni ningún diff.
- Los dos lados cambian un `[profile.release]` que la base ya tiene. El par sale excluido con "cambio sin arreglo".
- Un par sin cambios vigilados da los mismos bytes que antes de esta tarea.

### Parte 3. `verificar_d5.py` nombra el freno de la guarda

1. **Detectalo en `desde_veredicto`:** el estado es `sin_veredicto` y un aviso contiene "el builder cambió la configuración que corre los tests".
2. **Esa fila lleva** `motivo = "guarda de configuración"` y `contrato_compila = None`.
3. **`repartir_d5.py` no cambia.** Un par con esa fila sigue sin aprobar.

**Tests:**
- Un veredicto con ese aviso da el motivo y `contrato_compila` en `None`.
- Un veredicto `sin_veredicto` por otra causa sale como hoy.
- `repartir_d5.veredicto` da "falla" con esa fila.

## Llamadores

Antes de cambiar una función, corré `grep -nw <nombre> *.py` en `mineria-d5/`. El planner ya vio:
- `fecha_de`: `_bajar_rondas`, `_regla_time`, `verificar` y `_falla_pendientes`, todas en `lock_d4.py`.
- `escribir_tarea`: `procesar_par`, dos veces, y dos casos de la autoprueba de `armar_d5.py`.
- `diffs_de`: `copiar_ataque` y `procesar_par`. Un par de ataque no pasa por `config_d5.py`.
- `bug.diff` y `control.diff`: `verificar_d5.py`, `entra_d5.py` y `ataque_d5.py` también los leen.

## Archivos

| Parte | Archivo |
|---|---|
| 1 | `lock_d4.py`, `armar_d5.py` (solo la autoprueba) |
| 2 | `config_d5.py` (nuevo), `armar_d5.py` |
| 3 | `verificar_d5.py` |
| Informe | `informe-armado-d5-155.md`, en `mineria-d5/` |

## Invariantes

- **Un paquete posterior a T sin motivo sigue haciendo fallar el par.** El chequeo no se afloja.
- **Root no cambia.** Esta tarea no toca `src/`, y la guarda sigue igual.
- **Ningún par real se rearma en esta tarea.**
- **No edites guiones mientras corre un armado o una verificación.** Verificá antes con `pgrep -af '(armar|verificar)_d5[.]py'`. Si hay uno, detenete y anotalo.
- **El split final no sale en pantalla:** ni nombres, ni rutas, ni shas, ni crates.

## Límites

- No corras `armar_d5.py` ni `verificar_d5.py` sobre datos reales. Corré solo `--autoprueba`.
- No corras podman, `r00t`, Colab, `gh`, `claude` ni una API. La autoprueba no usa la red.
- No leas `oculto/`, `con_tests/`, archivos `*.sellado*`, `d5/` ni `home-d5/`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.

## Informe

Escribí `informe-armado-d5-155.md` con estas secciones:
1. **Cambios,** por parte.
2. **Rojo y verde** de cada test.
3. **Autopruebas:** `--autoprueba` de `armar_d5.py`, `verificar_d5.py`, `entra_d5.py` y `repartir_d5.py` sale con 0.
4. **Qué quedó sin probar,** con su motivo.
5. **Preguntas para el planner,** numeradas, con la decisión que tomó el organizador.

Después, el orquestador rearma los pares afectados y sigue los pasos de la vuelta 155.
