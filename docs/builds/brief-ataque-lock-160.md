# Brief: `ataque_d5.py` con pares armados con `--lock-fechado` (vuelta 160)

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 160, sección 3.

## Qué falla

`ataque_d5.py` rearma cada par de ataque desde el clon, en `c_padre`, aplicando `bug.diff` y `control.diff` con `git apply`.
Un par armado con `--lock-fechado` trae en `bug.diff` un cambio sobre `Cargo.lock`. Ese `Cargo.lock` no existe en `c_padre` del clon.
`git apply` sale con "Cargo.lock: No such file or directory". Hoy falla 1 de los 8 pares del plan, y el guion no escribe nada.

## Qué construís

Todo va en `~/.cache/root-wt/mineria-d5/ataque_d5.py`. Antes guardá una copia `ataque_d5.py.v-antes-160`.

1. Al rearmar, los diffs se aplican sin las secciones de `Cargo.lock`. El ataque solo toca la línea inyectada en `inyeccion.json`.
   - Si el diff de salida debe llevar el lock, copialo tal cual desde el diff de origen. Decidí con el código y con los tests existentes.
2. El guion imprime el tipo de cada falla por número de ataque, sin nombres, rutas ni shas.

## Tests, en la autoprueba

Cada uno empieza en rojo:
1. Un par de juguete con `Cargo.lock` en `bug.diff` y sin lock en `c_padre` arma su ataque.
2. Los diffs de salida de ese par no cambian fuera de la línea inyectada y del comentario.
3. Los 14 casos de hoy siguen en verde.

## Límites

- No corras podman, `r00t`, Colab, `gh`, `claude` ni una API.
- No corras `ataque_d5.py` sobre los datos reales. Solo `--autoprueba`.
- No leas `d5/` ni `home-d5/`. Seguí `REGLAS_BUILDER.md`. No imprimas nombres de pares.

## Informe

Escribí `mineria-d5/informe-ataque-lock-160.md` con el rojo, el verde y lo que quedó sin probar.
