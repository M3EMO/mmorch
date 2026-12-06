# Brief del filtro "el oculto entra" y más F de D4 (vuelta 140)

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 140, y `docs/builds/brief-mineria-d4-mas2.md`.

## Qué es esto

D4 tiene 6 pares válidos con la regla F2P. El piloto pide 10. Diez pares salieron con "sin junit del oculto".

**La causa es del armado, no de Root.** El oculto son los tests de F, escritos sobre F^. Los dos lados del par parten de B: el bug es B, y el control es B con el arreglo. `tres_vias_d4.py` prueba `poner.sh` solo sobre F^ (`controles`, línea 465). Nunca lo prueba sobre el bug ni sobre el control.

**Dos clases de falla:**
- **"no entra":** `poner.sh` o `guarda.sh` salen con 3 y la línea fija. Pasa cuando el archivo de tests falta en B, o cuando el 3-way choca, o cuando la unión deja un nombre repetido.
- **"no compila":** los tests de F usan código que B no tiene. nextest sale con 101.

Ningún par de los 10 se recupera. Hace falta un filtro previo sin podman y más F.

## Base y roles

- Trabajá en `~/.cache/root-wt/mineria-d4/`. No es un repo de Root, y no hay commits.
- Sonnet organiza y revisa. Un subagente Haiku construye cada parte, con su autoprueba en rojo primero.
- Guardá cada guion o dato viejo con el sufijo `.v5` antes de cambiarlo.
- El builder no decide el diseño de la medición. Una duda va a "Preguntas para el planner".
- Ningún subagente deja archivos fuera de `mineria-d4/`, tampoco en `/tmp`. Usá `tempfile` con `dir=` dentro de `mineria-d4/tmp/`.

## Qué construís

### 1. `entra_d4.py`, nuevo

**Uso:** `ROOT_HOME=<home-d4> python3 -I entra_d4.py <par>...`, y `python3 -I entra_d4.py --autoprueba`.

Por cada par y por cada lado, `bug` y `control`:
1. Arma la copia del lado con `preparar` de `verificar_d4.py`: el `bootstrap/` de `d4e-<par>` más `pares/<par>/<lado>.diff`. Importá la función; no la copies. Un motivo de `preparar` sale tal cual en la línea.
2. Corre `sh <d4e>/oculto/poner.sh <copia> <d4e>/oculto <temporal>`, con el entorno endurecido de `verificar_d4.py` (`GIT_ENV`). Anota el código y si el stderr trae la línea fija `tres_vias_d4.LINEA`. Nunca imprime el stderr.
3. Clasifica cada archivo de la lista de `con-tests/` sobre una copia limpia del lado, sin `poner.sh`:
   - `falta_en_lado`: el archivo existe en `base/` y falta en la copia;
   - `cambio_real`, `agregan_final` y `agregan_medio`: las clases de `clases` de `~/.cache/root-wt/mineria/choques_3w.py`. Importala por ruta, como `armar_d4.py` importa `comun_d4`;
   - `sin_choque`: el merge sale sin choques, o la copia es igual a `base/` o a `con-tests/`.
4. Imprime una línea por par y lado, solo con conteos:
   `<par> <lado> poner <código> linea_fija <sí|no> falta_en_lado <n> cambio_real <n> agregan_final <n> agregan_medio <n> sin_choque <n> => <veredicto>`.
5. **El veredicto:**
   - `no entra`, si `poner.sh` sale con 3 y la línea fija;
   - `entra, riesgo de nombre repetido`, si sale con 0 y hay algún `agregan_*`, porque `guarda.sh` puede salir con 3 en podman;
   - `entra`, si sale con 0 sin `agregan_*`;
   - `infra`, con cualquier otro código;
   - `falta la tarea`, si no existe `d4e-<par>`.
6. Sale con 0 si corrió todos los pares, y con 2 si el uso está mal.

**Lo que nunca hace:** imprimir una ruta, una línea de `oculto/`, de `con-tests/`, de `base/` o de la copia. Nunca escribe en `ROOT_HOME`. Borra sus temporales al salir.

**Autoprueba,** con un home de juguete y un `poner.sh` igual a `tres_vias_d4.PONER`:
- un archivo de tests que existe en `base/` y falta en el lado da `no entra` y `falta_en_lado 1`;
- un cambio del lado sobre las líneas del hunk da `no entra` y `cambio_real 1`;
- un lado igual a `base/` da `entra`;
- el lado y el oculto agregan cada uno un bloque al final, con base vacía, y da `entra, riesgo de nombre repetido`;
- un par sin `d4e-` da `falta la tarea`, y el siguiente par sigue;
- un `<lado>.diff` que no entra da el motivo de `preparar`;
- un test de juguete con un nombre secreto no aparece en ninguna salida;
- no queda ningún temporal en `mineria-d4/tmp/`.

### 2. Más F en clap

P144 a ya cubre este paso. Pedí los 41 F libres de clap con `elegir_d4.py --total 111 --repos clap-rs/clap`. `--total` es el total de elegidos del repo, no los nuevos: clap tiene 70 de 111 candidatos. Después corré `szz.py` y `filtro_d4.py`, como en `brief-mineria-d4-mas2.md`.

### 3. Con P150 a: ripgrep y crossbeam

**El usuario respondió P150 a:** "a) clap + ripgrep y crossbeam (Recommended)". Hacé este paso.

1. Cloná `BurntSushi/ripgrep` y `crossbeam-rs/crossbeam` en `mineria-d4/clones/`, con `git clone --filter=blob:none` y el entorno endurecido.
2. `elegir_d4.py --repos` hoy pide que el repo ya tenga su punta en `f.json`. Hacé que un repo sin entrada tome la punta de su clon, y la guarde. Agregá el caso a su autoprueba.
3. Pedí 40 F por repo, con `--total 40`. Después corré `szz.py` y `filtro_d4.py`.
4. Si `filtro_d4.py` no conoce un repo nuevo, sumalo como suma los 8 del sorteo. No cambies sus límites: B de 300 líneas y deriva de 50 commits.

## Lo que nunca hacés

- No corras podman, `r00t`, `cargo`, Colab, `claude`, `gh` ni una API. La red solo para `git clone` y `git fetch` de los clones.
- No corras `entra_d4.py` sobre los pares reales: lee `oculto/`, y lo corre el orquestador.
- No leas `oculto/`, `con-tests/`, `junit/`, `tests-f.sellado.diff` ni archivos `.sellado*`. No calcules huellas de esos archivos.
- Ninguna salida trae un nombre de test, una línea `pruebas =` o un filtro `test(=…)`. No hagas `head` de `compilar.jsonl` ni de `verif*.jsonl`.
- No armes tareas y no escribas en `colab-pruebas/home-d4`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No dejes procesos en segundo plano.

## Informe

Al terminar, escribí `mineria-d4/informe-sin-junit-d4.md` con estas secciones:
1. **Autopruebas:** cuáles pasan, con su rojo.
2. **El embudo nuevo por repo:** F, F con B, cada motivo de salida y los pares que pasan.
3. **La lista de pares nuevos** que pasan los filtros, con su deriva y su vía.
4. **Qué quedó sin probar,** con su motivo.
5. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

El orquestador corre `spec_d4.py`, `armar_d4.py --pares` y `entra_d4.py`. Solo los pares que entran en los dos lados van a `verificar_d4.py`. Las Fichas se escriben después, solo para los pares que pasan la regla F2P.
