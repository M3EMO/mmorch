# Brief: el par repetido y 25 F más

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta (136), y `mineria-d4/informe-d4-f2p.md`.

## Estado

Pasan 4 pares con la regla F2P. El piloto pide 10. Otro builder escribe `casos_d4.py` y `resumen_validez_d4.py` en la misma carpeta: no los toques.

## Qué hacés

Trabajá en `~/.cache/root-wt/mineria-d4/`. Sonnet organiza y revisa; los subagentes Haiku construyen, con la autoprueba en rojo primero. Guardá cada guion o dato viejo con el sufijo `.v3` antes de cambiarlo.

1. **El par repetido.** `pares.json` tiene dos filas `clap-67f47c5618`: la vieja (deriva 1, motivo nulo) y una nueva (deriva 5, "nombre de par repetido"). `armar_d4.py --pares clap-67f47c5618` dice "omitido por motivo". Hacé que el id de par sea único: la fila nueva lleva un sufijo con el F, y su carpeta en `pares/` también. Hacé que `armar_d4.py` y `spec_d4.py` tomen la fila correcta. Agregá el caso a las autopruebas.
2. **Más F.** Pedí 25 F más en clap y los 14 libres de tracing con `elegir_d4.py`. Después corré `szz.py` y `filtro_d4.py`.
3. **No armes las tareas.** El orquestador corre `spec_d4.py`, las Fichas, `armar_d4.py` y la verificación.

## Lo que nunca hacés

- No corras podman, `r00t`, Colab, `gh` ni una API. La red solo para `git fetch` de los clones.
- No leas `oculto/`, `junit/`, `tests-f.sellado.diff` ni archivos sellados. No calcules huellas de archivos sellados.
- Ninguna salida trae un nombre de test, una línea `pruebas =` o un filtro `test(=…)`. No hagas `head` de `compilar.jsonl` ni de `verif*.jsonl`.
- No escribas en `colab-pruebas/home-d4`.
- No dejes procesos en segundo plano.

## Informe

Escribí `mineria-d4/informe-d4-mas2.md`: autopruebas con su rojo, el embudo nuevo por repo, la lista de pares nuevos que pasan los filtros, y las dudas.
