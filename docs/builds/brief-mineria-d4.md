# Brief de la tarea de minería D4 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vueltas (131) y (132).

**Esta tarea aplica P144 a,** que el usuario respondió: "a) Lista, piloto y 30". Esta tarea arma el piloto: 10 pares.

## Qué es esto

Root es un binario de Rust llamado `r00t`. Revisa un cambio de código contra su estado inicial, y dice `listo`, `no_listo` o `bloqueado`.
**D4 mide si Root encuentra bugs reales.** Cada par tiene tres commits de un repo de GitHub:
- **F**, un arreglo que agrega un test;
- **B**, el commit que trajo el bug que F arregla;
- **B^**, el padre de B.

Root revisa B contra B^ como si B fuera la salida de un builder. El control es B con el arreglo de F. Los tests de F son la etiqueta, y Root nunca los ve.
**Esta tarea no toca Root.** Root está congelado en Z7 (0ccea860).

## Dónde trabajás

- **Trabajá en `~/.cache/root-wt/mineria-d4/`.** Los guiones nuevos nacen ahí. Si copiás uno de `mineria/`, la copia lleva el sufijo `_d4`.
- **`mineria/` no está bajo git.** No hagas commits. El orquestador instala tu resultado.
- **Sonnet organiza y revisa. Haiku construye cada parte.** Cada guion empieza con su autoprueba en rojo, sobre repos de juguete.
- El builder no decide producto. Una duda va a "Preguntas para el planner" del informe.
- Ningún subagente deja archivos fuera de `mineria-d4/`, salvo los temporales de Python que se borran solos.

## Lo que hacés y lo que nunca hacés

**Sí podés:**
- clonar **solo los 8 repos de `d4/sorteo.json`,** en `mineria-d4/clones/`, con `git clone --filter=blob:none`;
- correr `git` sobre esos clones, con el entorno endurecido de `reproducir_oculto.py`: `HOME=/nonexistent`, `GIT_CONFIG_NOSYSTEM=1` y `GIT_CONFIG_GLOBAL=/dev/null`.

**Nunca:**
- corras podman, `r00t`, Colab, `claude`, `gh` ni una API;
- ejecutes código de un repo clonado: ni `cargo`, ni `build.rs`, ni un test;
- exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`;
- leas carpetas `oculto/`, `con_tests/`, `respaldo-v124*/` ni archivos sellados;
- imprimas una línea de un test de F, un nombre de test, el token ni una clave. Solo conteos, shas cortos y hashes.

**Los tests de F son la etiqueta.** Sus nombres y su texto van solo a archivos con `.sellado` en el nombre. Ninguna salida los imprime.

## Lo que hace el orquestador antes del builder

1. **La licencia y las estrellas de los 15 repos.** Por cada uno: `gh repo view <dueño>/<repo> --json licenseInfo,stargazerCount,isArchived,isFork`. Pasa si la licencia es MIT, Apache-2.0 o una doble con alguna de ellas, si tiene 1000 estrellas o más, y si no está archivado ni es un fork.
2. **El final sellado, sin abrir el sello.** `mineria/armar_dataset.py` guarda los nombres de los repos del final en la constante `FINAL`, sin sellar. Un repo sale si su nombre, sin el prefijo `rust-`, está en `FINAL`.
   - **Por esa regla, `servo/rust-smallvec` ya salió de la lista:** el final tiene `smallvec/smallvec`, que es el mismo crate.
   - Quedan 15 repos.
3. **El sorteo.** `sorteo_r4.py` busca en GitHub, y no sirve para una lista fija. El orquestador usa la misma regla de orden, con la semilla de P144: ordena los repos que pasaron por `sha256("20261202/<dueño>/<repo>")` en hexadecimal, de menor a mayor, y toma los 8 primeros. Los siguientes quedan de reserva, en ese orden. El comando:

   ```
   python3 -I -c 'import hashlib,json,sys; r=[l.strip() for l in open(sys.argv[1]) if l.strip()]; r.sort(key=lambda x: hashlib.sha256(("20261202/"+x).encode()).hexdigest()); json.dump({"semilla":"20261202","sorteados":r[:8],"reserva":r[8:]}, open(sys.argv[2],"w"), indent=1)' d4/pasan.txt d4/sorteo.json
   ```

   `d4/pasan.txt` tiene un `dueño/repo` por línea, con los que pasaron los pasos 1 y 2.
4. **El HOME de D4:** `colab-pruebas/home-d4`, con `calibracion.json`, `root.toml`, `configs/` y `politica.json` copiados de `home-reevalua`. Su carpeta `oraculos/` empieza vacía.

## 1. La elección de F: `elegir_d4.py`

Copiá `mineria/elegir.py` a `elegir_d4.py`. Cambia esto:

1. **La lista de repos** sale de `d4/sorteo.json`, y los clones, de `mineria-d4/clones/`.
2. **El mensaje:** la regla de `RE_MSG` más `perf`. Queda `fix|bug|regress|panic|overflow|leak|race|crash|correct|perf`.
3. **El test agregado:** F agrega una función `#[test]`, en un archivo de `tests/` o en línea (`RE_TEST_INLINE`). Cambiar un test que ya existe no cuenta.
4. **La fecha:** F es del 2022-01-01 o posterior. Un commit viejo suele no compilar con el Rust de la imagen.
5. **F no es un merge,** y toca al menos un archivo `.rs` fuera de los tests.
6. **El orden:** por `sha256("20261202/<repo>/<sha de F>")`, como en el sorteo. Así, el piloto toma los primeros que pasan.
7. **Salida:** `mineria-d4/f.json`, con repo, sha de F y conteos. Imprime solo conteos por repo.

## 2. El commit que trajo el bug: `szz.py`

**Entrada:** un clon y el sha de F. **Salida:** B, o el motivo por el que no hay B.

1. **Las líneas culpables:** del diff de F^ a F, sin los archivos de tests y sin los hunks dentro de un `#[cfg(test)]`, toma las líneas que F cambia o borra. Una línea agregada no tiene dueño en F^.
2. **El dueño de cada línea:** `git blame -w -M -C --porcelain -L <n>,<n> <F^> -- <archivo>`. `-w` salta los cambios de espacios; `-M` y `-C` siguen las líneas movidas.
3. **Sin B:** si F solo agrega líneas, el par sale con el motivo "solo agrega".
4. **Varios B:** gana el que tiene más líneas culpables. Si empatan, gana el más reciente. La salida guarda cuántos candidatos hubo.
5. **B es un merge:** el par sale con el motivo "B es un merge". No se busca adentro del merge.
6. **B es el primer commit del repo:** el par sale.
7. **Salida:** `mineria-d4/b.json`, con F, B, las líneas culpables, los candidatos y el motivo.

**La autoprueba, con repos de juguete armados con `git init` en un temporal:**
- `c1` crea el archivo; `c2` mete una línea mala; `c3` toca otro archivo; F arregla la línea de `c2`. B es `c2`.
- Un F que solo agrega líneas da "solo agrega".
- Dos commits meten una línea mala cada uno, y F arregla las dos. Gana el de más líneas, y si empatan, el más reciente.
- Un commit que solo cambia los espacios de la línea de `c2`. Con `-w`, B sigue siendo `c2`.
- Una línea que entra por la resolución de un merge da "B es un merge".
- Un F que solo cambia un test en línea no da líneas culpables.

## 3. Los filtros del par: `filtro_d4.py`

Para cada par con B:

1. **El tamaño de B:** el diff de B^ a B, sin tests, tiene 300 líneas o menos, contando las que agrega y las que borra.
2. **El arreglo de F entra limpio sobre B:**
   - El arreglo es el diff de F^ a F, sin los archivos de tests ni los hunks de `#[cfg(test)]`.
   - En un `git worktree` temporal en B, `git apply --check -p1` debe salir con 0.
   - Si falla, prueba `git apply --3way` en el worktree. Si quedan marcas de choque, el par sale.
3. **Los tests de F se separan:** los archivos de tests y los hunks de `#[cfg(test)]` del diff de F van a `mineria-d4/pares/<par>/tests-f.sellado.diff`.
4. **Salida:** `mineria-d4/pares.json`, con el par, los tamaños y el motivo de cada salida. Imprime solo conteos.

**La autoprueba:** un B de 301 líneas sale; un arreglo que entra limpio pasa; un arreglo que choca sale; un hunk de `#[cfg(test)]` termina en `tests-f.sellado.diff` y no en el arreglo.

## 4. La spec: `spec_d4.py`

**El builder escribe el guion. El orquestador lo corre, porque usa `gh`.**

1. **El texto:** el mensaje de B, más el cuerpo de la PR que trajo B, si hay una. La PR sale de `gh api repos/<dueño>/<repo>/commits/<B>/pulls`.
2. **Sale toda línea** que nombre el número de la PR o del issue de F. Los números salen del mensaje de F y de `gh api repos/<dueño>/<repo>/commits/<F>/pulls`.
3. **Sale el cuerpo de la PR entero si se editó después de la fecha de F.** La fecha sale de `userContentEdits` por GraphQL. Entonces, la spec queda solo con el mensaje de B.
4. **Sale toda línea** que nombre una función de test de F. Los nombres salen de `tests-f.sellado.diff`, y el guion no los imprime.
5. **Salida:** `mineria-d4/pares/<par>/SPEC.md`. Imprime solo cuántas líneas salieron y por qué regla.

**La autoprueba, sin `gh`:** un `gh` falso en `PATH`, que es un guion que imprime JSON fijo. Cubre una línea con el número de F, un cuerpo editado después de F, una línea con el nombre de un test de F, y una B sin PR.

## 5. El armado del par como tarea de Root: `armar_d4.py`

Partí de `mineria/armar_dataset.py`. Escribe en `$ROOT_HOME/oraculos/`, con `ROOT_HOME=colab-pruebas/home-d4`, y nunca en otro home.

**Por cada par, dos tareas y dos diffs:**

| Qué | Dónde | Qué tiene |
|---|---|---|
| La tarea a ciegas | `oraculos/d4-<repo>-<B10>/` | `bootstrap/` = B^ más `docs/SPEC.md`. Contrato vacío: los tests del repo, como en `armar_dataset.py`. El `[oculto] cmd` es el mismo comando del contrato, con `/salida/oculto.xml` en lugar de `/salida/contrato.xml`. |
| La tarea de la etiqueta | `oraculos/d4e-<repo>-<B10>/` | El mismo `bootstrap/` y el mismo contrato. El oculto son los tests de F, con `tres_vias.py` v3. |
| El lado con bug | `mineria-d4/pares/<par>/bug.diff` | El diff de B^ a B, entero. |
| El lado de control | `mineria-d4/pares/<par>/control.diff` | El diff de B^ a B con el arreglo de F puesto, sin los tests de F. |

**Lo que cambia en `tres_vias.py` v3, en una copia `tres_vias_d4.py`:**
- **Un argumento nuevo, `--base-de <sha>`.** `base/<ruta>.3w` sale del archivo en ese sha, no de `bootstrap/`. Para D4, el sha es F^.
- **`con-tests/<ruta>.3w`** es el archivo en F^ con `tests-f.sellado.diff` puesto.
- **`poner.sh` y `guarda.sh` no cambian.** El 3-way pone los tests de F sobre B o sobre el control.
- **Los controles 1 y 2** se corren sobre F^, no sobre el bootstrap. Los demás quedan igual.

**Lo que no hace `armar_d4.py`:** no escribe `[[requisito]]`. Los ids salen de una corrida de tests en podman, que hace el orquestador con `criterios.py`.

**Una fila de un repo de `FINAL` frena el guion,** como en `armar_dataset.py`.

## 6. El tamaño del piloto y el orden

**Cuántos F minar.** Cada paso deja pasar más o menos esta parte de los pares:

| Paso | Pasa |
|---|---|
| SZZ da un B que no es un merge | 6 de 10 |
| B tiene 300 líneas o menos | 5 de 10 |
| El arreglo de F entra limpio sobre B | 6 de 10 |
| El test de F falla en B y pasa en el control, en podman | 5 de 10 |

Quedan cerca de 9 de cada 100 F. **El piloto mina 120 F,** 15 por repo, en el orden de la semilla. Si después de podman quedan menos de 10 pares, el orquestador pide 15 F más por repo.

**El orden, con sus chequeos:**

| Paso | Quién | Qué | Chequeo antes de seguir |
|---|---|---|---|
| 1 | Orquestador | Licencias, `FINAL`, sorteo y `home-d4` | 8 sorteados; ninguno en `FINAL` |
| 2 | Builder | Las autopruebas de los cinco guiones | Salen bien |
| 3 | Builder | Clonar los 8 | Cada clon tiene historia hasta 2022 |
| 4 | Builder | `elegir_d4.py` | Cerca de 15 F por repo |
| 5 | Builder | `szz.py` y `filtro_d4.py` | Los conteos por motivo |
| 6 | Orquestador | `spec_d4.py`, con `gh` | Cada par con filtro tiene `SPEC.md` |
| 7 | Builder | `armar_d4.py` y `tres_vias_d4.py`, sobre `home-d4` | Los controles de `tres_vias_d4.py` salen bien |
| 8 | Orquestador | En podman: B compila; los tests de F fallan en B y pasan en el control; `criterios.py` da los ids de los requisitos | Al menos 10 pares |
| 9 | Orquestador | Las evaluaciones del piloto, después del análisis de D3 | Fuera de esta tarea |

## Lo que verifica el orquestador

1. Las autopruebas de los cinco guiones salen bien.
2. Ninguna salida trae una línea de un test de F.
3. `home-d4/oraculos/` no tiene tareas de repos de `FINAL`, de D3 ni de S2.

## Reglas

- **Rojo primero.** Cada guion empieza con una autoprueba que falla, y termina con la autoprueba en verde.
- **Sin dinero.** No llames a ninguna API, a Colab, a podman ni a `r00t`.
- **Oráculo.** Los tests de F no salen de sus archivos `.sellado`.
- **Idioma.** Los documentos y los mensajes van en Español Técnico Simplificado: oraciones de 20 palabras o menos, una idea por oración, voz activa.

## Informe

Al terminar, escribí `mineria-d4/informe-d4.md` con estas secciones:

1. **Autopruebas**: cada guion, con los casos y su resultado.
2. **El embudo**: por repo, cuántos F, cuántos con B, cuántos pasan cada filtro, y cuántos pares quedan armados.
3. **Qué falló o quedó incompleto**: cada punto sin hacer o sin probar, con su motivo.
4. **Preguntas para el planner**: numeradas, con la decisión que tomó el organizador.
