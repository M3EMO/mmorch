# Brief de la tarea de minería M3 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta (130).

**Esta tarea aplica P142 a,** que el usuario respondió: "a) Unión+guarda, reevaluar". Los tests ocultos entran por unión cuando el builder y el oculto solo agregan líneas en el mismo lugar. Una guarda frena los nombres repetidos. Las filas ya tomadas con `repo.diff` se reevalúan.

## Qué es esto

Root es un binario de Rust llamado `r00t`. Mide el trabajo de un builder con un oráculo: un contrato visible y una suite oculta.
D3 es la medición de Root sobre 31 tareas. Cada tarea vive en `<ROOT_HOME>/oraculos/<tarea>/`.
**Esta tarea no toca Root.** Toca tres guiones de Python del orquestador. Root está congelado en Z7 (0ccea860).

## Dónde trabajás

- **Trabajá en una copia:** `~/.cache/root-wt/mineria-m3/`. Copiá ahí `mineria/tres_vias.py` y `d3/analisis/criterio-c.py`. `reevaluar.py` nace ahí.
- **`mineria/` y `d3/` no están bajo git.** No hagas commits. El orquestador instala tu resultado y guarda las copias viejas (`tres_vias.py.v2`, `criterio-c.py.v3`).
- **Sonnet organiza y revisa. Haiku construye cada parte.** Cada parte empieza con su autoprueba en rojo.
- El builder no decide producto. Una duda va a "Preguntas para el planner" del informe.
- Ningún subagente deja archivos fuera de `mineria-m3/`, tampoco en `/tmp`, salvo los temporales de Python que se borran solos.

## Lo que nunca hacés

- **No corras podman, `r00t`, Colab, `claude` ni una API.** No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- **No apliques nada** sobre `colab-pruebas/home-dataset`, `d3/home-d3` ni `~/.local/share/root`. Lo hace el orquestador.
- **No leas** carpetas `oculto/`, `con_tests/`, `respaldo-v124*/` ni archivos sellados. Las autopruebas usan repos de juguete.
- **Ninguna salida** trae una línea de un archivo de `oculto/`, un nombre de test del dataset, el token ni una clave. Solo conteos, códigos y hashes.

## Archivos

| Parte | Archivo en `mineria-m3/` |
|---|---|
| 1 y 2 | `tres_vias.py` (v3) |
| 3 | `reevaluar.py` (nuevo) |
| 4 | `criterio-c.py` |
| Informe | `informe-m3.md` |

## 1. `tres_vias.py` v3

### 1.1 `poner.sh`: unión solo con base vacía

Hoy, `poner.sh` corre `git merge-file -p` y sale con 3 ante cualquier choque. La v3 cambia solo el caso del choque:

1. Corré `git merge-file -p --diff3 -L root-3w-builder -L root-3w-base -L root-3w-oculto "$r" "$base" "$c"`, con el mismo entorno endurecido de hoy y desde `/`.
2. **Con 0,** igual que hoy.
3. **Con un número de 1 a 127,** pasá la salida por awk. Una máquina de estados lee cada bloque:
   - empieza con la línea exacta `<<<<<<< root-3w-builder`;
   - la base empieza con la línea exacta `||||||| root-3w-base`;
   - el lado del oculto empieza con la primera línea exacta `=======` después de la base;
   - el bloque termina con la línea exacta `>>>>>>> root-3w-oculto`.
4. **Si la base del bloque está vacía,** awk escribe primero el lado del builder y después el del oculto.
5. **Si un bloque tiene base, o falta un marcador,** awk sale con 4. `poner.sh` toma eso como choque: escribe la línea fija y sale con 3.
6. **Con otro código de git,** infraestructura, como hoy.
7. La salida de awk va a otro temporal de `mktemp`, y después reemplaza el archivo, como hoy. El `trap` borra los dos temporales.

**Todo lo demás de `poner.sh` queda como en la v2:** los enlaces, los archivos nuevos, los temporales, los códigos y las líneas fijas.

### 1.2 `guarda.sh`: el nombre repetido

Un archivo nuevo en el oculto: `guarda.sh`. Su texto vive en una constante `GUARDA` del guion, como `PONER`. El texto exacto:

```sh
#!/bin/sh
# guarda.sh <repo> <temporal>: compila los tests antes de nextest (vuelta 130).
# Sale con 3 y la línea fija si rustc da un nombre repetido; con 1 si la guarda falla; si no, con 0.
R=$1; T=$2
infra() { echo 'root: la guarda del oculto falló' >&2; exit 1; }
command -v cargo > /dev/null 2>&1 || infra
log=$(mktemp "$T/root-guarda.XXXXXX") || infra
trap 'rm -f "$log"' EXIT
cd "$R" || infra
CARGO_TARGET_DIR=$T/target cargo test --no-run --offline > "$log" 2>&1 && exit 0
grep -qE 'error\[E0(428|201|252|255)\]' "$log" && { echo '__LINEA__' >&2; exit 3; }
exit 0
```

- `__LINEA__` se reemplaza por `LINEA`, como en `PONER`.
- Si la compilación falla por otro error, la guarda sale con 0. Nextest da después el 101 de siempre.
- Con `T=/salida`, `$T/target` es `/salida/target`: el mismo `CARGO_TARGET_DIR` de nextest. Cargo reusa lo compilado.

### 1.3 El `[oculto] cmd` y el `reintento`

**El fragmento de la v2, que aparece una vez en el `cmd` y otra en el `reintento`:**

```
sh /oraculo/oculto/poner.sh /salida/copia /oraculo/oculto /salida || exit $?
```

**El fragmento de la v3, en los dos lugares:**

```
sh /oraculo/oculto/poner.sh /salida/copia /oraculo/oculto /salida || exit $?; sh /oraculo/oculto/guarda.sh /salida/copia /salida || exit $?
```

- El resto del `cmd` y del `reintento` no cambia, tampoco el filtro de nextest.
- **Una comprobación por tarea:** después del fragmento, el comando debe seguir con `rm -f /salida/target/nextest/ci/junit.xml; CARGO_TARGET_DIR=/salida/target cargo nextest run --offline`. Si no, el guion marca FALLA y no cambia esa tarea. Así, la guarda compila con las mismas opciones que nextest.
- El guion compara solo esos fragmentos. Nunca imprime el comando.

### 1.4 La subida desde la v2

- **Una tarea con el fragmento v2** pasa a v3: reemplaza `poner.sh`, suma `guarda.sh`, y cambia el fragmento en los dos lugares. `base/` y `con-tests/` no cambian.
- **Una tarea con el fragmento v3** se informa como "ya tiene la v3", con su hash.
- **Una tarea con el comando viejo de `patch`** pasa a v3 por el camino entero de la v2.
- Con `--aplicar`, el respaldo va a `<oraculos>/../respaldo-v130/<tarea>/`, con `tarea.toml`, `poner.sh` y, si existe, `guarda.sh`. Si el respaldo ya existe, el guion frena esa tarea.

## 2. Autoprueba y controles

**Los 7 casos y los 6 controles de la v2 siguen, sin cambio de resultado.** El control 4, el choque de verdad, cambia líneas de la base: debe seguir saliendo con 3.

**Casos nuevos de `poner.sh`, en la autoprueba:**
1. **Unión al final:** el builder agrega un bloque al final de `src/a.rs`, y el oculto también. Sale con 0. El archivo es base, después el bloque del builder, después el del oculto.
2. **Unión en medio:** los dos agregan en la misma línea del medio. Sale con 0, en el mismo orden.
3. **Cambio real:** el builder cambia la línea que el oculto también cambia. Sale con 3 y la línea fija.
4. **Una línea `=======` en el bloque del builder:** la unión sigue correcta.
5. **Dos bloques, uno con base vacía y otro con base:** sale con 3. El archivo no cambia.
6. En cada caso, no queda ningún temporal `root-3w*`.

**Casos de `guarda.sh`, sin podman ni cargo real.** La autoprueba arma una carpeta con un `cargo` falso: un guion de shell que escribe un texto fijo y sale con un código fijo. Corre `guarda.sh` con esa carpeta primero en `PATH`.
1. El `cargo` falso sale con 0: la guarda sale con 0.
2. Escribe `error[E0428]: x` y sale con 101: la guarda sale con 3 y la línea fija.
3. Lo mismo con E0201, E0252 y E0255: sale con 3.
4. Escribe `error[E0308]: x` y sale con 101: la guarda sale con 0.
5. Sin `cargo` en `PATH`: la guarda sale con 1 y la línea de infraestructura. Usá un `PATH` que solo tenga la carpeta de `sh`, `mktemp` y `grep`, sin `cargo`.
6. En cada caso, no queda ningún temporal `root-guarda*`.

**Un control nuevo por tarea, el 7:** la unión sintética.
- Si el primer cambio de base a con-tests es una inserción pura, el control inserta 5 líneas de comentario en ese mismo lugar del repo.
- `poner.sh` debe salir con 0. El resultado debe ser con-tests más las 5 líneas, justo antes del bloque del oculto.
- Si no hay inserción pura, el control se informa como "sin caso".

**El control 5, las huellas,** acepta como nombres vigilados nuevos solo `poner.sh`, `guarda.sh` y los `*.3w`. Las líneas huella no pueden bajar. Las que suben deben venir de `poner.sh` o de `guarda.sh`.

## 3. `reevaluar.py` (nuevo)

**Uso:** `python3 -I reevaluar.py --origen <home con las filas> --home <home de evaluación> --r00t <binario> --sha <sha256> --salida <reevaluadas.jsonl> [--seco] [<id>...]`

1. **Las filas:** lee `<origen>/runs.jsonl`. Elige las filas cuyo `veredicto.avisos` trae el texto exacto `oculto sin etiqueta: los tests ocultos no entran en el repo del builder`, y que tienen `<origen>/corridas-colab/<id>/repo.diff`. Con ids en la línea de comandos, solo esas.
2. **Si una fila ya está en la salida,** con el mismo id y el mismo hash de `oculto/`, la saltea.
3. **El repo:** copia `<home>/oraculos/<tarea>/bootstrap/` sin `.git` ni `target` a un temporal, y aplica el `repo.diff` con `git apply`, con el entorno endurecido de `reproducir_oculto.py`. Si no entra, informa "el repo.diff no entra" y sigue con la próxima.
4. **La evaluación:** `<r00t> oraculo evaluar --json --tarea <tarea> --repo <temporal>`, con `ROOT_HOME=<home>`. Pasa el entorno sin cambios: la clave del juez llega desde afuera, si el orquestador la exporta.
5. **La salida:** una línea JSON por fila: `id_viejo`, `tarea`, `ts`, `sha_r00t` (sha256 del binario), `hash_oculto` (como `hash_carpeta`), `codigo` (el código de salida de `r00t`) y `veredicto` (el JSON entero).
6. **Con `--seco`,** hace todo menos escribir la salida.
7. **Imprime solo:** el sufijo del id, la tarea, el estado, el oculto en pasa y total, la decisión, y si el veredicto trae avisos de juez sin armar. Nunca `ocultos_fallidos` ni `contrato_fallidos`.
8. **Antes de evaluar,** compara el sha256 del binario con `--sha`. Si no coincide, frena.

**La autoprueba de `reevaluar.py`, sin `r00t`:** un `r00t` falso, que es un guion que imprime un veredicto JSON fijo. La autoprueba cubre la elección de filas, el salto de una fila ya hecha, un `repo.diff` que no entra, `--seco` y el freno por sha.

## 4. `criterio-c.py`

1. **Un argumento nuevo:** `--reevaluadas <archivo>`. Sin él, el guion da lo mismo que hoy.
2. **Con el archivo,** para cada fila viva de la pasada 1 con una reevaluada del mismo id, usa el veredicto reevaluado para D, para A y para la decisión. Si hay varias reevaluadas de un id, usa la última.
3. **La marca:** cada fila reevaluada sale con `R` en su línea, y el resumen dice cuántas son.
4. **El criterio de c sale dos veces:** sin reevaluadas, como hoy, y con reevaluadas. Cada salida lleva su título.
5. **Las reevaluadas de la pasada 9** no entran en c. Salen aparte, solo contadas por tarea.
6. **Una reevaluada que sigue sin etiqueta,** por ejemplo por un cambio real o por la guarda, sigue fuera de c, y se nombra.

**La autoprueba de `criterio-c.py`:** un registro y un `runs.jsonl` de juguete con dos filas, una reevaluada que pasa de sin etiqueta a D igual a 1. El conteo con reevaluadas cambia, y el de sin reevaluadas no.

## Lo que verifica el orquestador

1. Las autopruebas de los tres guiones salen bien.
2. `tres_vias.py` v3 en seco sobre una copia de `home-d3`: 28 de 28 controles, y el control 7 en cada tarea con inserción pura.
3. La autoprueba de `poner.sh` y de `guarda.sh` dentro de la imagen del oráculo, con `sh` de dash.

## Reglas

- **Rojo primero.** Cada parte empieza con una autoprueba que falla, y termina con la autoprueba en verde.
- **Sin dinero ni red.** No llames a ninguna API, a Colab, a podman ni a `r00t`.
- **Oráculo.** Ningún caso de prueba lleva líneas de tests ocultos del dataset.
- **Idioma.** Los documentos y los mensajes van en Español Técnico Simplificado: oraciones de 20 palabras o menos, una idea por oración, voz activa.

## Informe

Al terminar, escribí `mineria-m3/informe-m3.md` con estas secciones:

1. **Autopruebas**: cada guion, con los casos y su resultado.
2. **Qué falló o quedó incompleto**: cada punto sin hacer o sin probar, con su motivo.
3. **Los cambios en `poner.sh` y `guarda.sh`**: qué código da cada caso.
4. **Preguntas para el planner**: numeradas, con la decisión que tomó el organizador.
