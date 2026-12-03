# Brief de las Fichas y las capas de D4

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vueltas (131), (132) y (133).

## Qué es esto

D4 mide si Root encuentra bugs reales sin builder. Cada par tiene un commit B que trajo un bug y un commit F que lo arregló.
Root evalúa B como si fuera la salida de un builder, con bootstrap B^. Root exige una spec con una sección `## Ficha`.
Hay 17 pares en `~/.cache/root-wt/colab-pruebas/home-d4/oraculos/`, cada uno con `d4-<par>` y `d4e-<par>`. Sus specs viven en `bootstrap/docs/SPEC.md` y no tienen Ficha.

## Qué hacés

Sonnet organiza y revisa. Subagentes Haiku escriben las Fichas, en tandas de 6. Seguí `~/.cache/root-wt/mineria/metodo-fichas.md`, con estos cambios:

1. **Qué lee el subagente:** el `SPEC.md` actual del par (`~/.cache/root-wt/mineria-d4/pares/<par>/SPEC.md`), que trae el mensaje y la PR de B; el código en B^; y `bug.diff` sin los archivos de tests.
2. **Nunca lee F:** ni su mensaje, ni su arreglo, ni `control.diff`, ni `tests-f.sellado.diff`.
3. **La Ficha describe lo que B quiso hacer,** según su mensaje y su PR. Los valores de `aceptacion` salen del mensaje, de la PR, de la documentación y de la conducta de B^. No salen de leer el código nuevo de B, porque ese código puede tener el bug.
4. **Los identificadores de B sí pueden ir en la Ficha.** B es la salida del builder.
5. **Escribí la spec completa** con la forma de los modelos de `metodo-fichas.md`: título, contexto, "## Conducta pedida", "## Ejemplos" y "## Ficha". Guardala en `pares/<par>/SPEC-ficha.md`.
6. **Corré `r00t ficha revisar --spec <archivo>`** con `R00T=/home/mpera/.cache/root-wt/colab-pruebas/congelado-0ccea86/r00t`, sin claves en el entorno. Si falla, corregí la Ficha.

## Las capas

Los pares tracing-37c2434f21, tracing-5cd4b57142, tracing-a3868af664 y toml-f3dec32b25 no tienen `src/` en la raíz. Para cada uno, decí en el informe qué crate del workspace toca `bug.diff`, como `[["tracing-subscriber"]]`. El orquestador escribe las capas en `tarea.toml`.

## Lo que nunca hacés

- No corras podman, Colab, `gh` ni una API. `r00t ficha revisar` es la única llamada a `r00t` permitida.
- No escribas en `home-d4`. El orquestador copia las specs y corre `fuga.py`.
- No leas `oculto/`, `control.diff`, `tests-f.sellado.diff` ni archivos sellados. Ninguna salida trae un nombre de test.
- No dejes procesos en segundo plano.

## Informe

Escribí `mineria-d4/informe-fichas.md`: qué pares tienen Ficha, cuáles pasan `ficha revisar`, las capas propuestas y las dudas.
