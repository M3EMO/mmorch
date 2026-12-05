# Brief de los casos de validez de D4 (vuelta 136)

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 136, y los briefs `docs/builds/brief-mineria-d4.md` y `brief-mineria-d4-verif.md`.

## Qué es esto

D4 mide si Root encuentra bugs reales sin builder. Cada par tiene un commit B que trajo un bug y un commit F que lo arregló.
- `d4-<par>` es la tarea a ciegas: su oculto corre la misma suite que el contrato. Está en `~/.cache/root-wt/colab-pruebas/home-d4/oraculos/`.
- `bug.diff` (B^ a B) y `control.diff` (B^ a B más el arreglo de F, sin sus tests) viven en `mineria-d4/pares/<par>/`. El `bootstrap/` de la tarea es B^.
- `~/.cache/root-wt/d4/verif-f2p*.jsonl` trae una fila por par y lado. Un par es válido si su fila `bug` tiene `f2p` de 1 o más.

`r00t oraculo validar --casos <dir>` mide la validez de Root (`src/oracle/validez.rs`). Este trabajo arma `<dir>` desde D4 y resume el resultado. El orquestador corre `validar`.

## Base y roles

- Trabajá en `~/.cache/root-wt/mineria-d4/`. No es un repo de Root, y no hay commits.
- Sonnet organiza y revisa. Un subagente Haiku construye cada guion, con su autoprueba en rojo primero.
- El builder no decide el diseño de la medición. Una duda va a "Preguntas para el planner".
- Ningún subagente deja archivos fuera de `mineria-d4/`, tampoco en `/tmp`. Usá `tempfile` con `dir=` dentro de `mineria-d4/tmp/`.

## Qué construís

### 1. `casos_d4.py`, nuevo

**Uso:** `python3 -I casos_d4.py <carpeta de casos> <verif.jsonl>... [--pares <par>...]`. Sin `--pares`, toma todos los pares válidos. `python3 -I casos_d4.py --autoprueba`.

Si la carpeta ya existe y no está vacía, sale con 2. Nunca borra una carpeta de casos.

**Por cada par válido:**
1. **Los repos:** arma `repos/<par>-bug` con `bootstrap/` de `d4-<par>` más `bug.diff`, y `repos/<par>-control` con `bootstrap/` más `control.diff`. Usa la misma copia de `verificar_d4.py`: sin `.git` ni `target`, con `git apply -p1 --whitespace=nowarn` y el entorno de git endurecido. Copiá el fragmento y anotalo. Si un diff no entra, el par sale con su motivo.
2. **El control de B:** `repos/<par>-bug` reproduce el árbol de B. Comparalo con `git -C <clon> archive B`, sin `Cargo.lock`. Si difiere, el par sale.
3. **Las líneas culpables:**
   - partí el diff F^..F con `comun_d4.partir_diff`, y quedate con el arreglo, sin tests;
   - tomá las líneas que el arreglo borra o cambia en F^, como `comun_d4.lineas_culpables`;
   - corré `git blame -w -M -C --porcelain F^ -- <archivo>` sobre esas líneas;
   - quedate con las líneas cuyo commit de origen es B. De la cabecera del porcelain, tomá el número de línea en B y el `filename` en B.
4. **Los bloques:** juntá las líneas culpables contiguas de un mismo archivo, con un hueco de 2 líneas como máximo. Cada bloque da un defecto en su línea central. Sin bloques, el par sale con "sin líneas de B".
5. **Escribe en `orden.toml`:**

   ```toml
   [[par]]
   tarea = "d4-<par>"
   mejor = "repos/<par>-control"
   peor = "repos/<par>-bug"
   fuente = "D4: F2P <n>; control = B más el arreglo de F"
   ```

6. **Escribe en `defectos.toml`, uno por bloque:**

   ```toml
   [[defecto]]
   tarea = "d4-<par>"
   repo = "repos/<par>-bug"
   archivo = "<ruta en B, relativa al repo>"
   linea = <línea central del bloque>
   fuente = "SZZ: líneas que borra o cambia el arreglo de F, con origen en B"
   detalle = "par <par>, bloque <k> de <m>, <l> líneas, F2P <n>"
   ```

   **Sin el campo `test`.** Con la tarea a ciegas, los tests de F no corren. Ningún nombre de test entra en la carpeta.
7. **Escribe `casos.json`,** que solo usa el resumen: por par, el `f2p`, los bloques, y los repos bug y control.

**Imprime una línea por par:** `<par> bloques <m> lineas <l> f2p <n> ok|<motivo>`.

**Valida los dos TOML** con `tomllib` antes de escribirlos. Cada tabla lleva solo los campos de arriba: `validar` rechaza un campo de más.

### 2. `resumen_validez_d4.py`, nuevo

**Uso:** `python3 -I resumen_validez_d4.py <carpeta de casos>`. Lee `validez.json` y `casos.json`. `python3 -I resumen_validez_d4.py --autoprueba`.

**Imprime:**
- la exactitud de orden, con aciertos y casos, y por par: acierto, criterio, y la decisión y el `global` de cada lado;
- **el recall por par:** un par cuenta como encontrado si algún bloque tiene `encontrado` en verdadero. Imprime también el recall por bloque de Root, y cuántos bloques tienen `en_evidencia` o `descartado_cerca`;
- cuántos lados quedaron con `sonda_sin_veredicto`;
- los avisos de `validez.json`, solo su cantidad.

No imprime rutas de archivo del defecto ni citas de hallazgos. Solo conteos y nombres de pares.

## Lo que nunca hacés

- No corras podman, `r00t`, Colab, `claude`, `gh` ni una API. Las autopruebas usan repos de juguete y un `validez.json` de juguete.
- No leas `oculto/`, `con_tests/`, `junit/`, `tests-f.sellado.diff` ni archivos `.sellado*`.
- No imprimas una línea de `tarea.toml` con un filtro de nextest o con `pruebas =`. Ninguna salida lleva un nombre de test.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No escribas en `home-d4` ni en `~/.cache/root-wt/d4/`. La carpeta de casos real la crea el orquestador.
- No dejes procesos en segundo plano.

## Las autopruebas

`python3 -I casos_d4.py --autoprueba` cubre:
- un repo de juguete con B^, B, F^ y F, donde el blame lleva cada línea culpable a B con el número de línea de B;
- una línea culpable con origen en otro commit, que no entra;
- dos bloques en un archivo, y uno en otro;
- un par con `f2p` 0, que no entra;
- un diff que no entra;
- una carpeta de casos que ya existe, que sale con 2;
- los dos TOML, que parsean y no traen campos de más ni `test`.

`python3 -I resumen_validez_d4.py --autoprueba` cubre:
- un par con un bloque encontrado de tres, que cuenta como encontrado;
- un par sin bloques encontrados;
- un par con el orden al revés;
- un `validez.json` con la métrica sin medir, que se imprime como "sin medir" y nunca como 0.

## Informe

Al terminar, escribí `mineria-d4/informe-validez-d4.md` con estas secciones:
1. **Autopruebas:** cuáles pasan.
2. **Qué quedó sin probar,** con su motivo.
3. **Los fragmentos copiados,** con su origen.
4. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

El orquestador corre los guiones reales y `validar`.
