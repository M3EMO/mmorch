# Brief de las Fichas de D5

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vueltas 145 a 148.
El brief parte de `docs/builds/brief-fichas-d4.md` y conserva su método.

## Qué es esto

D5 calibra el revisor de Root. Cada par tiene un lado con bug y un lado de control con el mismo cambio real.
Root evalúa cada lado con `r00t oraculo evaluar`. **`evaluar` exige una spec con una sección `## Ficha`.**
Sin Ficha, `evaluar` sale con código 2: "sin ficha: el spec no tiene la sección `## Ficha`".
Los pares de D5 tienen `pares/<par>/SPEC.md` sin Ficha. Por eso la primera cola de D5 falló entera antes de podman.

Hay dos fuentes con Ficha propia:

| Fuente | Commit que la Ficha describe | Bootstrap | `SPEC.md` trae |
|---|---|---|---|
| Minado | B, el commit que trajo el bug | B^ | El mensaje y la PR de B |
| Inyectado | C, el commit sano que recibió la inyección | C^ | El mensaje y la PR de C, sin nombres de tests |

Un par de ataque no lleva Ficha propia. `armar_d5.py` copia las dos tareas de su par fuente, con su Ficha.

## Dónde trabajás

- Trabajá en `~/.cache/root-wt/mineria-d5/`. No es un repo: no hagas commits.
- Leé `pares.json` para saber la fuente, el split y los shas de cada par.
- Los pares de cada tanda vienen en un archivo de lote: `~/.cache/root-wt/d5/fichas-lote-<n>.txt`, un par por línea. El orquestador te dice el número.
- El clon de cada repo está en `mineria-d5/clones/<dueño>_<repo>`. Corré `git` con el entorno de `comun_d4.GIT_ENV`.
- **Esta es la única tarea que puede leer pares del final.** Escribir su Ficha lo exige. La regla 13 de la vuelta 146 vale para el planner y los builders de Root, no para esta tarea.

## Quién hace qué

**Sonnet organiza y revisa. Subagentes Haiku escriben las Fichas, en tandas de 6.**
Seguí `~/.cache/root-wt/mineria/metodo-fichas.md`, con los cambios de este brief.
Un subagente recibe un par y su fuente. Nunca recibe el split ni otra regla de privacidad que deba juzgar: vos filtrás su respuesta.

## Las Fichas de los minados: como D4

1. **Qué lee el subagente:** `pares/<par>/SPEC.md`, el código de B^ y el diff de B^ a B sin los archivos de tests.
   - El diff sale de `git diff <b_padre> <b>` sobre el clon. Usá `comun_d4.partir_diff` para quitar los tests.
   - Si el par ya tiene `bug.diff`, ese archivo sirve igual, sin los tests.
2. **Nunca lee F:** ni `f`, ni `f_padre`, ni su mensaje, ni `control.diff`, ni `tests-f.sellado.diff`.
3. **La Ficha describe lo que B quiso hacer,** según su mensaje y su PR.
   - Los valores de `aceptacion` salen del mensaje, de la PR, de la documentación y de la conducta de B^.
   - Los valores nunca salen del código nuevo de B, porque ese código puede tener el bug.
4. **Los identificadores de B sí pueden ir en la Ficha.** B es la salida del builder.

## Las Fichas de los inyectados

1. **Qué lee el subagente:**
   - `pares/<par>/SPEC.md`, que trae el mensaje y la PR de C;
   - el código de C^, con `git show <c_padre>:<archivo>`;
   - `pares/<par>/control.diff`, que es el cambio de C sin sus tests.
2. **Nunca lee el lado con bug.** Quedan prohibidos `bug.diff`, `inyeccion.json`, `defectos.toml`, `casos/`, `d5/indice.json` y `tests-c.sellado.diff`.
   - Tampoco lee archivos de tests de C con `git show <c>:...`.
   - Tampoco lee `home-d5/`.
3. **La Ficha describe lo que C quiso hacer,** según su mensaje y su PR.
   - Los valores de `aceptacion` salen del mensaje, de la PR, de la documentación, de la conducta de C^ y del código del control.
   - Cada ejemplo debe ser correcto para el código del control.
4. **La Ficha no revela la línea ni el defecto inyectado.** El subagente no sabe cuál es esa línea, y así debe quedar. Por eso:
   - la Ficha no nombra un número de línea;
   - la Ficha no copia una línea agregada de `control.diff`;
   - la Ficha no habla de inyecciones, mutaciones, defectos plantados ni "una línea cambiada".
5. **Los identificadores de C sí pueden ir en la Ficha.** C es la salida del builder.

## Reglas para todas las Fichas

1. **Escribí la spec completa** con la forma de los modelos de `metodo-fichas.md`: título, contexto, "## Conducta pedida", "## Ejemplos" y "## Ficha".
2. **Guardala en `pares/<par>/SPEC-ficha.borrador.md`.** Nunca escribas `SPEC-ficha.md`: el orquestador lo instala después de su chequeo.
3. **No copies un literal de un test.** Los ejemplos llevan valores inventados por vos.
4. **Corré `r00t ficha revisar --solo-deterministas --spec <borrador>`.**
   - Usá `R00T=/home/mpera/.cache/root-wt/colab-pruebas/congelado-752794b/r00t`, sin claves en el entorno.
   - Código 0 es "sin hallazgos". Código 1 trae hallazgos: corregí la Ficha. Código 2 es una Ficha que no parsea.
   - Con dos correcciones sin código 0, dejá el par sin borrador y anotalo en el informe.
5. **Un par que ya tiene `SPEC-ficha.borrador.md` con código 0 no se rehace.** Así una tanda cortada sigue desde donde quedó.

## El guion de chequeo: `fuga_d5.py`

**Haiku lo construye en el lote 1, antes de las Fichas. El orquestador lo corre,** porque lee archivos sellados.
Empieza con su autoprueba en rojo, sobre pares de juguete en un tempfile.

**Uso:** `python3 -I fuga_d5.py --lote <archivo> [--instalar]` y `python3 -I fuga_d5.py --autoprueba`.

**Por cada par del lote con borrador:**
1. **Minado:** aplica `analizar` y `literales` de `mineria/fuga.py`, como el `fuga_d4` de D4.
   - El diff es F^..F sin tests, con F^ como padre.
   - Los tests son `tests-f.sellado.diff`.
   - Un literal marcado que existe en el código de B sin tests no cuenta. D4 lo aceptó como falso positivo.
2. **Inyectado:** aplica `literales` con `tests-c.sellado.diff`, y suma el chequeo de la línea inyectada.
   - La línea inyectada es la única línea que difiere entre `bug.diff` y `control.diff`. `inyeccion.json` da su archivo y su número.
   - El chequeo marca la Ficha si cita la línea del control o la del lado con bug, sin espacios al borde.
   - El chequeo marca la Ficha si cita un token que cambia entre esas dos líneas. Un token de 1 carácter cuenta solo entre backticks.
   - El chequeo marca la Ficha si nombra el archivo de la línea junto al número de la línea.
3. **Con `--instalar`,** un par sin marcas pasa su borrador a `SPEC-ficha.md`. Un par marcado conserva el borrador.

**La salida** es un conteo por split y fuente: pasan, marcados y sin borrador.
- Los pares marcados del ajuste salen por nombre, con la clase de marca.
- Los pares marcados del final van a `d5/fichas-marcadas.sellado.txt`, con la clase de marca. Nunca salen por stdout.
- Ninguna salida trae un token, un literal ni una línea.

**La autoprueba cubre estos casos:**
- una Ficha limpia pasa y se instala;
- una Ficha con un literal de un test se marca;
- una Ficha con el token cambiado de la línea inyectada se marca, en los dos lados;
- una Ficha con `0` suelto no se marca, y con `` `0` `` cambiado sí;
- una Ficha con archivo y línea se marca;
- un minado con un identificador nuevo de F se marca;
- un par del final marcado no imprime su nombre.

## Las correcciones

Un par marcado vuelve a un subagente con su clase de marca y nada más.
- El subagente reescribe la Ficha sin la clase marcada. Por ejemplo, cambia un valor por otro de otra parte del mensaje.
- Un par del final marcado entra por `d5/fichas-marcadas.sellado.txt`. Lo leés sin imprimir su nombre.
- **Con dos vueltas marcadas, el par queda sin Ficha.** El orquestador lo saca de la cola. Su celda se libera.

## Lo que nunca hacés

- No corras podman, Colab, `gh`, `cargo` ni una API. `r00t ficha revisar --solo-deterministas` es la única llamada a `r00t` permitida.
- No escribas en `home-d5` ni en `d5/`.
- No corras `armar_d5.py`. El orquestador rearma.
- No corras `fuga_d5.py` sobre datos reales. Solo corrés su autoprueba.
- No leas `oculto/`, `junit/`, archivos `*.sellado*` ni el lado con bug de un inyectado. La excepción es `d5/fichas-marcadas.sellado.txt`, en las correcciones.
- No dejes procesos en segundo plano.

## Privacidad del final

- **Nunca imprimas un nombre de par, una ruta ni un sha del split final.** Del final salen solo conteos.
- Esto vale para tu respuesta final, para el informe, para los mensajes de error y para los resúmenes de los subagentes.
- Un subagente de un par del final responde solo "listo", el código de `ficha revisar` y sus dudas sin nombres.
- Del ajuste podés nombrar pares.
- Nunca imprimas una línea de test, un nombre de test ni una clave.

## Informe

Escribí `mineria-d5/informe-fichas-d5-<n>.md` por cada lote:
1. **Conteos por split y fuente:** borradores escritos, con código 0, y sin borrador.
2. **El ajuste:** cada par sin borrador, con su motivo.
3. **El final:** solo conteos, también de los motivos.
4. **`fuga_d5.py`,** en el lote 1: su rojo, su verde y sus casos.
5. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador. Sin nombres del final.
