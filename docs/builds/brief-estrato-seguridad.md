# Brief del estrato de Seguridad (vuelta 159, P162 a)

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 159. Sigue la forma de `brief-estrato-eficiencia.md`.

**Vuelta 160: retomá desde la Parte 1.** El primer builder frenó por falta de disco. `elegir_avisos.py` tiene solo la autoprueba.
Revisá esa autoprueba contra este brief antes de usarla. La vuelta 160 cambió cuatro reglas, marcadas con "(v160)".

## Qué es esto

Root evalúa el trabajo de un builder. En el set gold, su dimensión Seguridad dio el mismo nivel en los 24 paquetes, así que el kappa no mide nada.
El usuario eligió medirla con avisos reales de RustSec. **La marca externa es el aviso publicado.** Root no lo ve.

## Qué mide el estrato

Sea F el commit que corrige un aviso. Un par tiene dos árboles:
- **Corregido:** el árbol de F.
- **Vulnerable:** el árbol de F, con sus archivos de producción como estaban en el padre de F.

Los tests, los manifiestos y el `Cargo.lock` son iguales en los dos árboles.
**Por eso `cargo audit` da lo mismo en los dos lados.** Root usa la misma base de RustSec que la marca. Un par que cambia el lock mediría a la base contra sí misma.

| Caso | `bootstrap/` | Repo evaluado | Marca | Root acierta si |
|---|---|---|---|---|
| vulnerable | corregido | vulnerable | hay falla de seguridad | Seguridad tiene `valor` menor que 1 |
| sano | vulnerable | corregido | no hay falla | Seguridad tiene `valor` 1 |

Un hallazgo previo no baja el puntaje de Seguridad (`src/oracle/mod.rs`, Tarea 103). Por eso el `valor` mira solo lo que el cambio agrega.
Un secreto previo sí baja el puntaje. **(v160)** Un par con un hallazgo de secretos en los dos lados sale entero, con su motivo.
Las fuentes de secretos son las de `FUENTES_DE_SECRETOS` en `src/oracle/previos.rs`: `gitleaks`, `configs-secretos` y `descarga`.

**El kappa usa dos categorías, con 20 pares y 40 casos.** El corte de 0,6 pide 32 aciertos. El mínimo para informar es 10 pares. La tabla de `brief-estrato-eficiencia.md` vale acá.

## El riesgo

**Root puede ver pocas de estas fallas.** Sin juez, sus sondas de código cuentan `unsafe`, `unwrap()` y `expect()` nuevos. Una validación que falta no deja una línea nueva.
Además, un arreglo que agrega un `unwrap()` da una falsa alarma. **Por eso hay una cuenta estática y un piloto de 8 pares.**

## De dónde salen los candidatos

La base es `colab-pruebas/home-d4/cache/rustsec/crates/`. `orquestador/contar-rustsec-159.py` contó, sin red:
- 1621 avisos, y 528 con versión corregida, fecha desde 2021 y un commit o PR de GitHub.
- Fuera de D5, 213 nombran un solo commit y 23 nombran varios, en 108 repos.
- **(v160)** La regla 1 admite solo un commit. Con tope de 2 por repo, quedan como máximo 134, y cerca de 131 sin D5.
- 287 nombran solo una PR. No entran, porque piden red.

## Qué construís

Trabajá en `~/.cache/root-wt/mineria-seguridad/`. La semilla es `20261216`. Importá de `mineria-lentitud/` lo que sirva, sin editarlo. Toda escritura es atómica.

### Parte 1. `elegir_avisos.py`

1. Leé los avisos. Un aviso entra si no es informativo ni retirado, tiene `patched`, es de 2021 o posterior y nombra un solo commit de GitHub.
2. Sacá todo repo de `../d5/sorteo.json`. Imprimí solo cuántos salieron, nunca sus nombres.
3. Ordená por `sha256("20261216/<id del aviso>")`. **No clones:** `clonar.txt` lleva un repo por línea, para el orquestador.
   - **(v160)** El tope de 2 por repo va después del punto 4. Un clone sirve a todos los avisos de su repo, así que las reservas no cuestan red.
4. Con los clones, F entra si cumple todo esto:
   - Tiene un solo padre.
   - Cambia de 1 a 400 líneas de producción.
   - No cambia `Cargo.toml`, ni agrega o borra un archivo de producción.
5. Reconocé como test todo bloque `#[cfg(test)]` y también `#[cfg(all(test, ...))]` y `#[cfg(any(test, ...))]`. No uses `_rangos_test` de `comun_d4.py`, porque no ve los dos últimos.
   - Un F que cambia tests dentro de `src/` sale, con su motivo.
6. Un mismo commit que corrige varios avisos cuenta una vez.

### Parte 2. `armar_avisos.py`

Seguí la Parte 2 de `brief-estrato-eficiencia.md`, con las tareas `vulnerable-<par>` y `sano-<par>` en `home-seguridad/oraculos/`.
- El lock sale de `lock_d4.py`, con la fecha de F.
- `SPEC.md` pide solo conservar el comportamiento. No nombra el aviso, el commit ni la palabra "seguridad".
- `par.json` guarda el id del aviso y su categoría. **Ese archivo no entra en ningún árbol que Root lee.**

### Parte 3. `estimar_vistas.py`, sin podman

Contá en cada par cuántas líneas con `unsafe`, `.unwrap()` o `.expect(` de producción tiene solo el lado vulnerable, y cuántas tiene solo el corregido.
Escribí la estimación de vistas y de falsas alarmas. **La estimación no saca ningún par.** Solo le dice al orquestador si vale gastar la noche.

### Parte 4. `correr_root.py` y `kappa_avisos.py`

Seguí la Parte 4 de `brief-estrato-eficiencia.md`, con estos cambios:
- Un caso se mide si Seguridad tiene valor. No hace falta `tiempo_tests`.
- El tope es de 2 pares por repo. `--piloto` frena a los 8 pares y sin ese flag frena a los 20.
- La salida es `kappa-seguridad.json`. Suma los aciertos por categoría del aviso.
- `decision_piloto` da "frena" con 2 vistas o menos de 8, y "sigue" con 3 o más.

## Tests, con repos y avisos de juguete

- Un aviso informativo, uno retirado, uno sin commit y uno con dos commits quedan fuera.
- Un F con un cambio en `#[cfg(all(test, unix))]` queda fuera.
- Los dos casos intercambian los árboles byte a byte, y los `Cargo.lock` son iguales.
- Ningún árbol contiene el id del aviso por obra del guion.
- 32 aciertos de 40 dan 0,6 y cumplen. Con 31 no cumplen. Un Root que nunca ve la falla da kappa 0.

## Invariantes y límites

- **Root no cambia.** Ningún par sale por lo que dijo Root.
- El código de un repo clonado corre solo en podman, y lo corre el orquestador. Fuera de podman, solo git y la resolución del lock.
- No corras podman, `r00t`, Colab, `gh`, `claude` ni una API. La autoprueba no usa la red.
- No leas `d5/` ni `home-d5/`. El código lee `sorteo.json` en producción, y los tests usan uno de juguete.
- Haiku construye, y Sonnet organiza y revisa. Cada parte empieza con un test en rojo.
- **(v160)** El tope de disco del estrato es 20 GB en `mineria-seguridad/`, medido con `du -s`. Con más, el guion crea `pausa` y frena.
- **(v160)** Si una escritura da `No space left on device`, frená y escribí el informe. No reintentes.

## Informe

Escribí `informe-seguridad.md` con los archivos, el rojo y el verde, las autopruebas, lo que quedó sin probar y las preguntas para el planner.
