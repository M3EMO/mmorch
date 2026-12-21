# Brief del estrato de Estructura (vuelta 160, P163 a)

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 160. Sigue la forma de `brief-estrato-seguridad.md`.

## Qué es esto

Root evalúa el trabajo de un builder. En el set gold, Estructura dio kappa 0,083, y el set casi no varía.
El usuario eligió medirla con commits reales que reorganizan código. **La marca externa es el commit.** Root no lo ve.

## Qué mide el estrato

Sea F un commit que reorganiza código de producción sin cambiar tests ni manifiestos. Un par tiene dos árboles:
- **Ordenado:** el árbol de F.
- **Desordenado:** el árbol del padre de F.

Los tests, los manifiestos y el `Cargo.lock` son iguales en los dos árboles. Solo cambia el código de producción.
Si F agrega o borra archivos de producción, el árbol desordenado tampoco los tiene o sí los tiene, como el padre.

| Caso | `bootstrap/` | Repo evaluado | Marca | Root acierta si |
|---|---|---|---|---|
| desorden | ordenado | desordenado | la estructura empeora | Estructura tiene `valor` menor que 1 |
| orden | desordenado | ordenado | la estructura no empeora | Estructura tiene `valor` 1 |

Un hallazgo previo no baja el puntaje (Tarea 103). Por eso el `valor` mira solo lo que el cambio agrega.
**Root corre sin juez.** Estructura sale solo de sus sondas. El ítem de legibilidad del juez queda sin medir, y el informe lo dice.

**El kappa usa dos categorías, con 20 pares y 40 casos.** El corte de 0,6 pide 32 aciertos. El mínimo para informar es 10 pares. La tabla de `brief-estrato-eficiencia.md` vale acá.

## El riesgo

- **La marca es más débil que un aviso de RustSec.** Un commit que divide un archivo no siempre mejora el código.
- La forma del cambio y el mensaje del commit reducen ese riesgo. No lo eliminan.
- **La sonda de Root usa límites fijos:** 500 líneas por archivo, 80 por función y 10 por bloque copiado. Un archivo de 400 líneas dividido no deja hallazgo.
- Por eso hay una cuenta estática y un piloto de 8 pares. Un piloto que frena dice que la sonda no ve reorganizaciones reales.

## De dónde salen los candidatos

- **No clones nada.** Usá los clones que ya existen en `../mineria-lentitud/clones/` y `../mineria-seguridad/clones/`.
- Si una carpeta de clones no existe, el guion la salta e imprime cuántos repos leyó.
- Sacá todo repo de `../d5/sorteo.json`. Imprimí solo cuántos salieron, nunca sus nombres.

## Qué construís

Trabajá en `~/.cache/root-wt/mineria-estructura/`. La semilla es `20261221`. Importá de `mineria-lentitud/` lo que sirva, sin editarlo. Toda escritura es atómica, y todo guion retoma donde quedó.

### Parte 1. `elegir_reorganiza.py`

1. Recorré con `git log` los commits de cada clone, desde 2021. F entra si cumple todo esto:
   - Tiene un solo padre.
   - Cambia solo archivos `.rs` de producción. No cambia `Cargo.toml`, `Cargo.lock`, `tests/`, `benches/` ni `examples/`.
   - No cambia bloques de test dentro de `src/`. Reconocé `#[cfg(test)]`, `#[cfg(all(test, ...))]` y `#[cfg(any(test, ...))]`.
   - Su mensaje coincide, sin distinguir mayúsculas, con `refactor|split|extract|move|reorgani[sz]|dedup|modulari[sz]|cleanup`.
2. F tiene una de estas dos formas. Guardá la forma en la fila.
   - **Divide:** un archivo de producción de 300 líneas o más pierde el 40 % o más de sus líneas. Archivos nuevos o existentes reciben el 70 % o más de esas líneas, comparadas sin espacios. Las líneas de producción totales cambian un 15 % o menos.
   - **Deduplica:** el padre tiene un bloque de 20 líneas o más, sin espacios, repetido dos veces o más en producción. F deja una sola copia o ninguna, y baja las líneas de producción totales.
3. Ordená por `sha256("20261221/<repo>/<sha de F>")`. **Aplicá el tope de 2 por repo después de los filtros.** Así un repo conserva sus reservas.
4. Escribí `candidatos.json` y `descartados.jsonl` con el motivo de cada descarte. Imprimí solo conteos por forma y por motivo.

### Parte 2. `armar_reorganiza.py`

Seguí la Parte 2 de `brief-estrato-eficiencia.md`, con las tareas `desorden-<par>` y `orden-<par>` en `home-estructura/oraculos/`.
- El lock sale de `lock_d4.py`, con la fecha de F. Si F trae un lock, usá ese.
- `SPEC.md` pide solo conservar el comportamiento. No nombra el commit, la forma ni las palabras "estructura" o "refactor".
- `par.json` guarda el repo, el sha de F y la forma. **Ese archivo no entra en ningún árbol que Root lee.**
- Comprobá que los dos árboles difieren solo en producción. Si no, el par sale con su motivo.

### Parte 3. `estimar_vistas.py`, sin podman

Contá en cada par lo que la sonda de Root vería solo en el lado desordenado:
- archivos de producción de más de 500 líneas;
- funciones de más de 80 líneas;
- bloques copiados de 10 líneas o más.

Contá lo mismo solo en el lado ordenado, como falsas alarmas posibles. Leé los límites en `src/oracle/perfiles/rust.rs` del repo de Root, y citá la línea en el informe.
**La estimación no saca ningún par.** Solo le dice al orquestador si vale gastar la noche.

### Parte 4. `correr_root.py` y `kappa_estructura.py`

Seguí la Parte 4 de `brief-estrato-eficiencia.md`, con estos cambios:
- Un caso se mide si Estructura tiene valor. No hace falta `tiempo_tests`.
- Un caso con tests del contrato que fallan en un solo lado saca el par entero, con su motivo.
- El tope es de 2 pares por repo. `--piloto` frena a los 8 pares y sin ese flag frena a los 20.
- La salida es `kappa-estructura.json`. Suma los aciertos por forma.
- `decision_piloto` da "frena" con 2 vistas o menos de 8, y "sigue" con 3 o más.

## Disco

- **El tope del estrato es 15 GB** en `mineria-estructura/`, medido con `du -s`. Con más, el guion crea `pausa` y frena.
- Los árboles se arman con `cp --reflink=auto`, para compartir bloques con los clones.
- Un par descartado borra solo sus propios temporales.

## Tests, con repos de juguete

- Un commit con dos padres, uno que cambia `Cargo.toml` y uno que cambia un `#[cfg(all(test, unix))]` quedan fuera.
- Un commit sin palabra del mensaje queda fuera, aunque tenga la forma.
- Un archivo de 600 líneas dividido en dos de 300 entra como "divide". Uno de 200 líneas no entra.
- Dos copias de un bloque de 25 líneas reducidas a una entran como "deduplica".
- Con tres candidatos válidos en un repo y el primero descartado por la Parte 1, entran el segundo y el tercero.
- Los dos casos intercambian los árboles byte a byte, y los `Cargo.lock` son iguales.
- 32 aciertos de 40 dan 0,6 y cumplen. Con 31 no cumplen. Un Root que nunca ve el desorden da kappa 0.

## Invariantes y límites

- **Root no cambia.** Ningún par sale por lo que dijo Root.
- El código de un repo clonado corre solo en podman, y lo corre el orquestador. Fuera de podman, solo git y la resolución del lock.
- No corras podman, `r00t`, Colab, `gh`, `claude` ni una API. La autoprueba no usa la red.
- No leas `d5/` ni `home-d5/`. El código lee `sorteo.json` en producción, y los tests usan uno de juguete.
- No leas `oculto/`, `con_tests/` ni archivos `*.sellado*`. No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- Haiku construye, y Sonnet organiza y revisa. Cada parte empieza con un test en rojo.
- Si una escritura da `No space left on device`, frená y escribí el informe. No reintentes.

## Informe

Escribí `informe-estructura.md` con los archivos, el rojo y el verde, las autopruebas, lo que quedó sin probar y las preguntas para el planner.
