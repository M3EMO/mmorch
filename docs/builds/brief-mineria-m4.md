# Brief de la tarea de minería M4 (P145 a)

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta (133), y `docs/builds/brief-mineria-m3.md`.

**Decisión del usuario.** P145: "a) Renombrar el del builder (Recommended)".

## El problema

`tres_vias.py` v3 arma `oculto/poner.sh`, que une el repo del builder con los tests ocultos por `git merge-file --diff3`.
Cuando la base no tiene un `mod tests` en un archivo, y el builder y el oculto agregan cada uno el suyo al final, la unión deja dos `mod tests`.
rustc da E0428, `guarda.sh` sale con 3, y la fila queda sin etiqueta. Pasó en 4 de 6 filas de D3.

## El cambio

Trabajá en `~/.cache/root-wt/mineria-m4/`. Copiá ahí `~/.cache/root-wt/mineria-m3/tres_vias.py` (la v3). La v3 queda como `tres_vias.py.v3` cuando el orquestador instale la v4.

1. **En `poner.sh`, antes del 3-way de cada archivo:** si la base del archivo no tiene una línea que empiece con `mod tests` en la columna 0, y el lado con tests sí tiene una línea `mod tests {` en la columna 0, renombrá en la copia del builder cada línea `mod tests {` de la columna 0 a `mod tests_root_builder {`.
2. **No toques** un `mod tests;` (apunta a un archivo), un `mod tests` con sangría, ni una línea con la llave en la línea siguiente.
3. **Solo cambia la copia** en `/salida/copia`. El contrato corre sobre el repo sin tocar.
4. **La subida v3 a v4** sigue el camino de la subida v2 a v3: respaldo en `respaldo-v133`, el mismo control de huellas (solo pueden bajar las líneas de `poner.sh` y `guarda.sh`), y "ya tiene la v4" con hash.
5. **Shell POSIX:** `poner.sh` corre con dash en la imagen del oráculo. Usá `sed` y `awk` POSIX.

## La autoprueba

Los casos de la v3 siguen. Sumá:
- los dos lados agregan `mod tests {` al final y la base no tiene: la unión sale con 0, y el resultado tiene `mod tests_root_builder {` y `mod tests {`;
- la base ya tiene `mod tests {`: no se renombra nada;
- el builder trae `#[cfg(test)]` en la línea anterior: el atributo queda, y el módulo se renombra;
- un `mod tests;` del builder no se toca;
- un `mod tests` con sangría no se toca.

## Lo que nunca hacés

- No corras podman, `r00t`, Colab, `claude`, `gh` ni una API.
- No apliques nada sobre ningún home. Lo hace el orquestador.
- No leas `oculto/`, `con_tests/`, `respaldo-*` ni archivos sellados. Las autopruebas usan repos de juguete.
- No dejes procesos en segundo plano.

## Informe

Escribí `mineria-m4/informe-m4.md`: autopruebas, qué quedó sin probar y preguntas para el planner.
