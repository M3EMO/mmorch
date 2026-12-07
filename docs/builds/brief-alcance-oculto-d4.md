# Brief: el oculto de D4 no corre los tests del arreglo

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 141, y `docs/builds/brief-mineria-d4-f2p.md`.

## Hallazgo

El orquestador contó, por par, cuántos tests nuevos de F aparecen en el junit de cada lado. El conteo salió de un guion que solo imprime números.
- En 12 pares descartados, los tests nuevos de F no aparecen en ningún lado: `vistos=0`. Esos pares salieron con `f2p 0` por armado, no por falta de bug.
- En los 7 pares donde los tests corren, 6 tienen `f2p >= 1`. El séptimo (clap-7113e46388) corre el test y pasa en B: es un `f2p 0` genuino.
- Los 12 pares son: clap-10854cd262, clap-2f93c1790f, clap-4a694f3592, clap-58b0c504d8, clap-ec4735a44e, clap-ec518e4819, json-e759c5b64e, ripgrep-43e2f08ede, ripgrep-6d17b3ed68, ripgrep-c5e744cb43, ripgrep-f34fd5c4b6, toml-9aacd69aa2.

## Causa probable

`armar_d4.py` arma el comando con `NX`: `cargo nextest run --offline --profile ci …`, sin alcance ni features.
- En ripgrep, los tests de F viven en `crates/*/src`. Sin `--workspace` o `-p`, nextest corre solo el paquete raíz.
- En clap, los tests de F viven en `tests/builder/*.rs`. Algunos archivos llevan `#![cfg(feature = …)]` o `#[cfg(feature = …)]`. Sin esas features, el test no compila dentro de la corrida.
- Verificá la causa en json-e759c5b64e y toml-9aacd69aa2. Puede ser otra.

## Qué hacés

Trabajá en `~/.cache/root-wt/mineria-d4/`. Sonnet organiza y revisa; los subagentes Haiku construyen, con la autoprueba en rojo primero. Guardá cada guion viejo con el siguiente sufijo libre (`.v3`, `.v4`…) antes de cambiarlo.

1. **El alcance por par en `armar_d4.py`.**
   - Por par, el guion lee las rutas de `pares/<par>/tests-f.sellado.diff`. Usa solo las rutas y las líneas `cfg(feature`. Nunca imprime una línea del diff ni un nombre de test.
   - Con `cargo metadata --offline --no-deps` en el clon de F, el guion mapea cada ruta a su paquete. Si algún paquete no es el raíz, el comando suma `-p <paquete>` por cada uno, o `--workspace`. Elegí la opción más chica que corre los tests de F.
   - El guion junta las features de los `cfg(feature = "x")` del archivo de test en F, incluido el `#![cfg]` de arriba del archivo. El comando suma `--features <lista>` con el paquete correcto.
   - El contrato y los dos ocultos (ciego y etiqueta) usan el mismo alcance. B y el control corren el mismo comando.
   - Guardá el alcance de cada par en `pares/<par>/alcance.json`: paquetes y features, sin nombres de test.
   - Un par sin cambio de alcance arma el mismo comando de hoy. Las tareas de los 6 pares válidos no cambian.
2. **Autoprueba.** Usá diffs inventados y un workspace de prueba con dos paquetes y una feature. El rojo primero: el comando de hoy no incluye el paquete ni la feature.
3. **Diagnóstico de json y toml.** Explicá por qué sus tests de F no entran. Usá solo rutas, conteos y `cargo metadata`.

## Lo que nunca hacés

- No corras podman, `r00t`, Colab, `gh` ni una API. La red solo para `git fetch` de los clones.
- No leas `oculto/`, junit reales ni archivos sellados con tus herramientas. Solo `armar_d4.py` lee las rutas del diff sellado, dentro del guion.
- Ninguna salida trae un nombre de test ni una línea `pruebas =` o un filtro `test(=…)`.
- No escribas en `colab-pruebas/home-d4`. El orquestador rearma los pares reales.
- No dejes procesos en segundo plano.

## Informe

Escribí `mineria-d4/informe-alcance-d4.md`: autopruebas con su rojo, el alcance de cada uno de los 12 pares (paquetes y features), la causa de json y toml, y las dudas. Cerrá con el comando exacto de `armar_d4.py --pares …` para los 12 pares.
