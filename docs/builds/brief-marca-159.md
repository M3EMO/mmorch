# Brief de la marca de Eficiencia (vuelta 159)

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 159. Completa a `brief-estrato-eficiencia.md`.

## Qué falla

`medir_marca.py` corre `cargo bench -p <paquete> --bench <nombre>` dentro de podman, con `set -e`. Tres causas frenan 33 de los 60 pares:

| Causa | Pares | Qué dice cargo |
|---|---|---|
| `-p` ambiguo: el lock trae dos versiones del mismo nombre | 17 | criterion trae otro `clap`, `itertools` o `tracing` |
| El paquete del benchmark está fuera del workspace | 11 (uno también es ambiguo) | `-p` no encuentra el paquete |
| El benchmark pide `required-features` | 6 | cargo pide la feature |

Las causas salen de `orquestador/contar-causas-marca-159b.py`, que solo lee manifiestos. `simd-json` falla por otra causa, sin diagnosticar.
Además, `set -e` corta el par entero si falla un benchmark de varios. La salida de podman se pierde, así que la causa no queda escrita.

## Qué construís

Todo va en `~/.cache/root-wt/mineria-lentitud/medir_marca.py`. Antes guardá una copia `medir_marca.py.v-antes-159`.

1. **Cada benchmark se corre con `--manifest-path <ruta del Cargo.toml de su paquete>`, sin `-p`.** Así no hay nombre ambiguo.
   - `benches_de` devuelve la ruta relativa del manifiesto, el paquete, el benchmark y sus `required-features`.
2. **Un benchmark con `required-features` suma `--features` con esa lista.**
3. **Un paquete fuera del workspace sale de la lista.** Está fuera si su nombre no aparece en el `Cargo.lock` de la raíz.
   - Si no queda ningún benchmark, el motivo es "el benchmark vive fuera del workspace". Ese par no llama a podman.
4. **Un benchmark que falla no corta a los demás.** El script corre todos y termina con 0 si al menos uno salió bien.
   - `decidir` no cambia. Ya exige las tres corridas de cada lado para contar un benchmark.
   - Si un benchmark falla en la primera corrida del lado lento, no corre en las cinco siguientes.
   - Si fallan todos, el motivo es "fallan todos los benchmarks".
5. **`marca.jsonl` suma `fallan`,** con la cantidad de benchmarks que fallaron. Los demás campos no cambian.
6. **Las últimas 40 líneas de stderr de cada falla van a `logs-marca/<par>.log`.** El guion no las imprime.
7. **Primero van los benchmarks de los paquetes que F cambia.** Salen de `archivos_prod` de `par.json`. Los demás van después, en orden alfabético.
   - El plazo sigue en 30 min por par. Un par que lo pasa sale con "marca sin tiempo", como hoy.

## Invariantes

- **La regla de la marca no cambia.** Son 10 % sin cruce, al menos una mejora y ningún empeoramiento.
- Root todavía no juzgó ningún par de este estrato.
- El orden de las seis corridas no cambia. El fetch conserva `CARGO_NET_OFFLINE=false`.
- El benchmark corre con `--network none`. Un benchmark que baja datos falla, y eso es correcto.

## Tests, en la autoprueba, con el podman falso

Cada uno empieza en rojo:
1. Un lock con dos `clap` genera `--manifest-path` y ningún `-p`.
2. Un benchmark con `required-features = ["alloc"]` genera `--features alloc`.
3. Un paquete fuera del workspace da su motivo y cero llamadas a podman.
4. De dos benchmarks, uno falla y el otro mejora 1,12. El par vale, y `fallan` es 1.
5. Con todos en falla, el par no vale, y el log existe.
6. El paquete cambiado corre primero.

## Límites

- No corras podman, `r00t`, Colab, `gh`, `claude` ni una API. No corras cargo sobre un clon.
- No toques `decidir`, `armar_lentos.py`, `correr_root.py` ni los pares.
- No leas `d5/` ni `home-d5/`. Seguí `../mineria-d5/REGLAS_BUILDER.md`.

## Informe

Escribí `mineria-lentitud/informe-marca-159.md` con el rojo, el verde, lo que quedó sin probar y las preguntas para el planner.
