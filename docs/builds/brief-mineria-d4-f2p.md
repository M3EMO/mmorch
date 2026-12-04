# Brief: la regla F2P de D4 y el rearmado

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vueltas (131) a (135), `docs/builds/brief-mineria-d4-mas.md` y `mineria-d4/informe-d4-mas.md`.

## Estado

La verificación real de 8 pares dio 2 pares que pasan.
- En tracing-5cd4b57142 y tracing-37c2434f21, el control falla tests que también fallan en B. Son fallas previas al bug.
- La regla de hoy pide que el control pase el oculto entero. Esa regla descarta pares buenos.
- SWE-bench usa otra regla. FAIL_TO_PASS (F2P) son los tests que fallan en B y pasan en el control. PASS_TO_PASS (P2P) son los tests que pasan en los dos lados. Un par vale si F2P tiene al menos un test.

## Qué hacés

Trabajá en `~/.cache/root-wt/mineria-d4/`. Sonnet organiza y revisa; los subagentes Haiku construyen, con la autoprueba en rojo primero. Guardá cada guion viejo con el sufijo `.v2` antes de cambiarlo.

1. **La regla F2P en `verificar_d4.py`.**
   - El `[oculto]` copia su junit a `/salida/oculto.xml`. Buscá en el código de Root (`src/oracle/`, solo lectura) dónde queda esa carpeta después de `r00t oraculo evaluar`.
   - Guardá el junit de cada lado en `~/.cache/root-wt/d4/junit/<par>/<lado>.sellado.xml`. Solo el guion lo lee.
   - Calculá F2P y P2P por nombre de test, dentro del guion. Ninguna salida muestra un nombre.
   - La fila de cada par suma `f2p`, `p2p`, `falla_en_ambos` y `pasa_en_b_falla_en_control`, todos como conteos.
   - Un par pasa si `f2p >= 1`. Un test que falla en el control no cuenta, como en SWE-bench.
   - Sumá `--reevaluar-f2p`: recalcula la regla con los junit guardados, sin correr podman.
2. **El rearmado en `armar_d4.py`.** Leé la pregunta 1 de `informe-d4-lock.md`.
   - Sumá `--pares <lista>`: arma solo esos pares y no toca las otras tareas.
   - Si existe `pares/<par>/SPEC-ficha.md`, esa Ficha va como `bootstrap/docs/SPEC.md`.
   - Si la tarea vieja tiene una línea `capas =` en `tarea.toml`, el rearmado la conserva. No imprimas otras líneas de `tarea.toml`.
   - El `[oculto]` usa el `poner.sh` de la v4 y llama a `guarda.sh`, igual que `mineria/tres_vias.py`: `poner.sh … || exit $?; sh /oraculo/oculto/guarda.sh /salida/copia /salida || exit $?; …`.
3. **La deriva no saca un par que compila.** En `filtro_d4.py`, un par con `bug ok control ok` en `~/.cache/root-wt/d4/compilar.jsonl` queda exento del filtro de deriva. Guardá el motivo en `pares.json`.
4. **Más F.** Pedí 15 F más en clap y 10 F más en tracing con `elegir_d4.py`. Después corré `szz.py` y `filtro_d4.py`.
5. **No armes ni corras tareas reales.** El orquestador corre `spec_d4.py`, las Fichas, `armar_d4.py`, el diagnóstico y la verificación.

## Lo que nunca hacés

- No corras podman, `r00t`, Colab, `gh` ni una API. La red solo para `git fetch` de los clones.
- No leas `oculto/`, junit reales, `tests-f.sellado.diff` ni archivos sellados. No calcules huellas de archivos sellados. Las autopruebas usan junit inventados.
- Ninguna salida trae un nombre de test ni una línea `pruebas =` o un filtro `test(=…)`.
- No escribas en `colab-pruebas/home-d4`. Las autopruebas de `armar_d4.py` usan un home de prueba.
- No dejes procesos en segundo plano.

## Informe

Escribí `mineria-d4/informe-d4-f2p.md`: autopruebas con su rojo, el embudo nuevo por repo, la lista de pares que el orquestador tiene que armar, y las dudas.
