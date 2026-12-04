# Brief: más pares para el piloto de D4

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vueltas (131) a (135), y `docs/builds/brief-mineria-d4.md`.

## Estado

De 17 pares, 8 compilan el contrato y el oculto en los dos lados. El piloto pide al menos 10 pares verificados.
Los otros 9 fallan por tres causas:
- **Código 3 del oculto** (choque del 3-way): clap-67f47c5618, itertools-087be29951, rayon-1222cbeb1f y chrono-89cafd4cac. `tres_vias_d4.py` usa el `poner.sh` de la v3, sin el renombre de P145.
- **El control no compila:** el arreglo de F usa algo posterior a B.
- **Deriva:** los tests de F usan código que no existe en B. Pasa sobre todo en chrono, con cientos de commits entre B y F^.

## Qué hacés

Trabajá en `~/.cache/root-wt/mineria-d4/`. Sonnet organiza y revisa; los subagentes Haiku construyen, con la autoprueba en rojo primero.

1. **`tres_vias_d4.py` con la v4.** Tomá el `poner.sh` de `~/.cache/root-wt/mineria/tres_vias.py` (la v4, con el renombre de P145) en lugar del de la v3. La autoprueba de la v4 tiene que pasar dentro de `tres_vias_d4.py`. Guardá la copia vieja como `tres_vias_d4.py.v3`.
2. **Un filtro de deriva en `filtro_d4.py`.** Un par sale si hay más de 50 commits entre B y F^. Guardá el conteo en `pares.json`. Guardá la copia vieja como `filtro_d4.py.v1`.
3. **Más F.** Corré `elegir_d4.py` para pedir 15 F más por repo en los repos que tienen candidatos de sobra: clap, tracing, chrono y toml. Después corré `szz.py` y `filtro_d4.py` sobre los F nuevos. Los F ya elegidos no se repiten.
4. **No armes las tareas.** El orquestador corre `spec_d4.py`, las Fichas, `armar_d4.py` y el diagnóstico.

## Lo que nunca hacés

- No corras podman, `r00t`, Colab, `gh` ni una API. La red solo para `git fetch` de los 8 clones.
- No leas `oculto/`, `tests-f.sellado.diff` ni archivos sellados. Ninguna salida trae un nombre de test.
- No escribas en `colab-pruebas/home-d4`.
- No dejes procesos en segundo plano.

## Informe

Escribí `mineria-d4/informe-d4-mas.md`: autopruebas, el embudo nuevo por repo, cuántos pares nuevos pasan el filtro de deriva, y las dudas.
