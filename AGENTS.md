# AGENTS.md — mmorch

Standard cross-agent entry point (Codex, OpenCode, Cursor, etc.). Claude Code reads
`CLAUDE.md`; this is the portable pointer so ANY agent gets the invariants before editing.
**This file is an INDEX, not a duplicate.** Mapa de dueños: `docs/SOURCES.md`.
Contrato: `GOAL.md`. Vocabulario: `CONTEXT.md`. Catálogo: `docs/generated/catalog.md`.

## What mmorch is
Deterministic Python orchestration **library** (package `mmorch/`) + MCP server. Offloads
bulk generation and verification to cheap external model APIs to conserve
**Claude plan quota ("cupo")**. The orchestrator (Opus/Fable) conducts and tie-breaks;
it is never an external node.

## Hard invariants
Read `GOAL.md` before any change. Violating an invariant rejects the change. Do not
restate the list here — it will drift. In one line: red zone is never autonomous;
OneFlow on subjective work; anti-sycophancy; no scope without a measured metric;
reversibility × blast-radius + fitness + budget.

## Where to look (don't re-derive)
- `GOAL.md` — north-star contract. **Authoritative for invariants.**
- `CLAUDE.md` — routing (cupo vs API) for Claude Code.
- `docs/capabilities.md` — when to pick a pattern.
- `docs/coding-principles.md` — how to write code here.
- `docs/generated/catalog.md` — what exists (generated).
- `mmorch/config.py` — models, families, prices.
- `mmorch/evolve.py` / `mmorch/checkers.py` / `mmorch/nodes.py` — engines, not essays.
- Research: `vault/`. Snapshots: `docs/production-readiness/` (dated, not SSOT).

## Editing rules
- Tests live in `tests/`; run `.venv/bin/python -m pytest tests/ -q` before committing. `python -m mmorch.docgen --check` is the docs ratchet.
- Don't commit/push unless asked.
- After a meaningful edit, update the **owner** named in `docs/SOURCES.md`. Never
  copy a catalog into a contract file. Module docstring stays one line.

## Handoff entre agentes (Cursor <-> Claude Code)
Mismo MCP, mismo `MMORCH_HOME`. Nadie despierta al otro: el usuario cambia de
ventana. El hilo ordenado es `logs/canal.jsonl` (`mmorch.canal`), no la memoria
destilada (un turno destilado pierde "que falta probar").

- **Al arrancar**: leer los ultimos turnos del canal antes de tocar codigo a medias.
- **Al cortar**: post `kind=handoff` con comando de verificacion + valor esperado.
- **Pedir juicio al otro**: post `kind=ask` y esperar a que el usuario abra ese cliente.
- Bulk / verify / checkers: mmorch, no el otro agente.
- Nombres de tools: `docs/generated/catalog.md`.

<!-- BEGIN BEADS INTEGRATION v:1 profile:minimal hash:0c28e67c -->
## Beads Issue Tracker

This project uses **bd (beads)** for issue tracking. Run `bd prime` for workflow context.

- `bd ready` - Find unblocked work
- `bd create "Title" --type task --priority 2` - Create issue
- `bd close <id>` - Complete work

"Reglas propias de bd", below, override this block.
<!-- END BEADS INTEGRATION -->

## SDLC (pipeline de 6 etapas)

Este repo construye features con el paquete `sdlc` (skill `/project`). Contrato del repo en `sdlc.toml`; artefactos de cada corrida en `docs/sdlc/` de la review branch.

Gates que bloquean en la etapa 5: suite total sin fallos nuevos (el baseline se mide SIN los tests de aceptacion), lint
y tipos sin hallazgos nuevos por archivo contra la base, codigo muerto en un `.py` nuevo (`cobertura_min`, default 0.8),
mutacion solo sobre las lineas cambiadas (`mutation_min`; sin la clave, observa), y assets si el repo declara `[sprites]`.
La revision de Claude bloquea dejando un test, que tambien se corre en repos que no son Python. `reviewer_cmd` cambia el
agente que revisa y corrige (prompt por stdin, `{modo}` = plan|edit). El juez visual de sprites solo observa hasta tener
50 assets etiquetados con kappa 0.6. El veredicto humano del test de aceptacion no se registra en nombre del usuario.

<!-- BEGIN SDLC bd-propias v:1 hash:39a2efef -->
## Reglas propias de bd

- Estas reglas mandan sobre el bloque de bd.
- TodoWrite y TaskCreate valen para planes efímeros de una sesión; bd guarda el backlog durable.
- La memoria vive en MEMORY.md y en la memoria semántica de mmorch; nunca en `bd remember`.
- Push = ASK: proponé el commit, el push o el PR y esperá el OK explícito del usuario.
- Un trabajo commiteado localmente y reportado al usuario es un final válido.
<!-- END SDLC bd-propias -->

## Particion bd vs `.scratch/`

- bd guarda el backlog durable entre sesiones.
- `.scratch/<esfuerzo>/` guarda los mapas wayfinder y los tickets de ese esfuerzo.
- Un item que sobrevive a su esfuerzo pasa a bd como un issue con puntero al archivo.
- Un item nunca vive en los dos lados. Detalle operativo: `docs/agents/issue-tracker.md`.
