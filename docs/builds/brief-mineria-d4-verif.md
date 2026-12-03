# Brief de la verificación de D4 (paso 8 de la vuelta 132)

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vueltas 131 y 132, y `docs/builds/brief-mineria-d4.md`.

## Qué es esto

D4 mide si Root encuentra bugs reales sin builder. Cada par tiene un commit B que trajo un bug y un commit F que lo arregló.
`armar_d4.py` ya armó 17 pares en `~/.cache/root-wt/colab-pruebas/home-d4/oraculos/`. Cada par tiene dos tareas:
- `d4-<par>` es la tarea a ciegas: su oculto corre la misma suite que el contrato.
- `d4e-<par>` es la tarea de etiqueta: su oculto son los tests de F, puestos con `poner.sh`.

La carpeta `d4e-<par>/` trae `bug.diff` (B^ a B) y `control.diff` (B^ a B más el arreglo de F, sin sus tests). El `bootstrap/` de las dos tareas es B^.

## Qué construís

Un guion nuevo, `~/.cache/root-wt/mineria-d4/verificar_d4.py`. Sonnet organiza y revisa; un subagente Haiku lo construye, con su autoprueba en rojo primero.

**Uso:** `ROOT_HOME=<home-d4> R00T=<binario> python3 -I verificar_d4.py <salida.jsonl> [<par>...]`. Sin pares, toma todos los `d4e-*`.

**Por cada par:**
1. Arma dos repos en un temporal: `bootstrap/` más `bug.diff`, y `bootstrap/` más `control.diff`. Copia `bootstrap/` sin `.git` ni `target`, y aplica con `git apply -p1 --whitespace=nowarn`, con el entorno de git endurecido de `mineria-m3/reevaluar.py`. Si un diff no entra, la fila sale con el motivo.
2. Si `tarea.toml` de `d4e-<par>` tiene `capas = []`, corre `$R00T oraculo capas --json --repo <bootstrap>` y escribe las capas propuestas en los `tarea.toml` de `d4-<par>` y `d4e-<par>`. Guarda una copia `tarea.toml.sin-capas` antes. Si la propuesta falla, la fila sale con el motivo.
3. Corre `$R00T oraculo evaluar --json --tarea d4e-<par> --repo <repo>` sobre cada lado, con `ROOT_HOME` puesto, sin `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY` en el entorno, y con un tiempo límite de 3600 s por corrida.
4. Escribe una línea JSON por lado en la salida: `par`, `lado` (`bug` o `control`), `codigo`, `contrato` (pasa y total), `oculto` (pasa y total), `estado` y los avisos. Nunca guarda `ocultos_fallidos` ni `contrato_fallidos`.
5. Imprime una línea por par: `<par> bug oculto p/t, control oculto p/t, pasa|no pasa|motivo`.

**El par pasa** si el contrato compila en los dos lados, si el oculto del lado `bug` tiene total mayor a 0 y alguna falla, y si el oculto del lado `control` pasa entero con total mayor a 0.

**Reanuda:** un par con sus dos lados en la salida no corre otra vez.

## Lo que nunca hacés

- No corras podman, `r00t`, Colab, `claude`, `gh` ni una API. La autoprueba usa un `r00t` falso: un guion de shell que escribe un JSON fijo, como en `mineria-m3/reevaluar.py`.
- No leas `oculto/`, `tests-f.sellado.diff` ni archivos sellados. Ninguna salida trae un nombre de test.
- No escribas en `home-d4` desde la autoprueba: usá un `ROOT_HOME` temporal.
- No dejes procesos en segundo plano: esta sesión no los espera.

## La autoprueba

`python3 -I verificar_d4.py --autoprueba` cubre: un par que pasa; un lado `bug` que pasa el oculto entero (no pasa); un control con una falla (no pasa); un `bug.diff` que no entra; `capas = []` que se completa con la copia guardada; la reanudación; y que la salida no trae `ocultos_fallidos`.

## Informe

Al terminar, escribí `mineria-d4/informe-verif.md`: las autopruebas, qué quedó sin probar y las preguntas para el planner. El orquestador corre el guion real.
