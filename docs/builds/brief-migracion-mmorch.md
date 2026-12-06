# Brief de la migración de mmorch (vuelta 138)

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vueltas 137 y 138.

## Qué es esto

mmorch es el sistema viejo de orquestación, en `~/.claude/orchestration/`. Root lo reemplaza. El usuario decidió qué migra y qué se retira:
- **La bóveda** ya vive en `~/Proyectos/boveda`: tiene notas, CLI, un MCP con `vault_write` y `vault_search`, y tests.
- **El hook de impacto** hoy corre desde mmorch, en `scripts/impacto_hook.py` y `mmorch/impacto*.py`. Pasa a `~/.claude/hooks/impacto/`, sin mmorch.
- **El criterio 3 de "perfecto"** pide que ninguna capacidad en uso dependa de mmorch. Un guion lo mide.

Este trabajo construye las piezas con autoprueba. **El orquestador** registra el MCP y cambia `settings.json`, el CLAUDE.md global y las skills, con el diff a la vista.

## Base y roles

- **mmorch es de solo lectura.** No escribas nada en `~/.claude/orchestration/`, ni siquiera en `logs/` o en su venv.
- Trabajás en tres lugares: `~/Proyectos/boveda/` (con commits, `git commit -- <rutas>`), `~/.claude/hooks/impacto/` (nuevo, sin git) y `~/.claude/scripts/sin_mmorch.py` (nuevo).
- Sonnet organiza y revisa. Un subagente Haiku construye cada parte, con su autoprueba en rojo primero.
- El builder no decide qué migra. Una duda va a "Preguntas para el planner".
- Ningún subagente deja archivos fuera de esos tres lugares, tampoco en `/tmp`.

## Qué construís

### 1. El hook de impacto autónomo, en `~/.claude/hooks/impacto/`

1. **Copiá** `mmorch/impacto.py`, `impacto_costo.py`, `impacto_indirecto.py` e `impacto_externo.py` al paquete `impacto/`. Anotá el commit de mmorch del que salen.
2. **Cambiá solo las ataduras:**
   - `from mmorch import X` pasa a `from . import X`;
   - `_log` escribe en `~/.claude/logs/impacto.jsonl` y crea la carpeta si falta. Ya no usa `mmorch.paths.logs_dir`;
   - el temporal pasa de `$TMPDIR/mmorch_impacto/` a `$TMPDIR/impacto/`.

   **Nada más cambia en la lógica.**
3. **`__main__.py`** reemplaza a `scripts/impacto_hook.py`. Llama a `main(sys.argv[1:] or ["hook"])` y conserva el fail-open: ante cualquier excepción, silencio y código 0.
4. **El venv:** `~/.claude/hooks/impacto/.venv`, con `uv venv` y `uv pip install` de `tree-sitter==0.26.0`, `tree-sitter-java==0.23.5` y `tree-sitter-typescript==0.23.2`. Son las versiones del venv de mmorch. Si no se puede instalar, `.py` debe seguir andando, y TS y Java callan.
5. **Los tests:** portá `tests/test_impacto.py`, `test_impacto_costo.py`, `test_impacto_indirecto.py` y `test_impacto_externo.py` de mmorch a `impacto/tests/`, con los imports nuevos. Ningún test escribe en `~/.claude/logs/`: usá una variable `IMPACTO_LOGS` para apuntar a un temporal.
6. **La prueba de equivalencia,** `impacto/tests/test_equivalencia.py`:
   - arma un repo de juguete con dos `.py` que comparten un literal;
   - manda el mismo evento de hook, en JSON por stdin, a la copia nueva y a `scripts/impacto_hook.py` de mmorch, con `MMORCH_HOME` en un temporal;
   - compara los dos informes línea por línea. Repetí la prueba con `post`.
   - Correr mmorch así es solo lectura de su código.
7. **El tiempo:** el hook corre en menos de 2 s sobre el repo de juguete. El corte de Claude Code es de 15 s.

**Autoprueba:** `cd ~/.claude/hooks && .venv/bin/python -m pytest impacto/tests` sale verde. Si el venv no quedó, usá `python3 -m pytest` con los tests de TS y Java saltados, y anotalo.

### 2. Las notas nuevas de la bóveda

1. **`boveda/sincronizar.py`, nuevo:** `python -m boveda.sincronizar <vault de mmorch> [--aplicar]`.
   - Sin `--aplicar`, lista las notas que faltan, las iguales y los choques. Un choque es la misma ruta con otro contenido.
   - Con `--aplicar`, copia solo las que faltan. Nunca pisa una nota, y nunca borra.
   - Lee el vault de mmorch en solo lectura.
2. **Después de copiar,** regenerá el MOC de cada proyecto tocado, con la función que ya usa `escribir`.
3. **Tests en `tests/test_boveda.py`:** una nota que falta se copia; una nota igual se saltea; un choque se lista y no se pisa; sin `--aplicar`, nada se escribe.
4. **No corras `--aplicar` sobre el vault real.** Lo corre el orquestador. Vos corré el modo de lista y anotá los conteos en el informe.

### 3. `~/.claude/scripts/sin_mmorch.py`

**Uso:** `python3 -I ~/.claude/scripts/sin_mmorch.py [--desde AAAA-MM-DD] [--autoprueba]`. Sale con 0 solo si no queda ninguna dependencia de mmorch fuera de las excepciones, y si pasan los tres chequeos de función.

**Busca** las cadenas `mmorch`, `.claude/orchestration` y `MMORCH_` en:
1. los `command` de todos los hooks de `~/.claude/settings.json`;
2. los nombres de servidores MCP de `~/.claude.json` y de `settings.json`. Lee solo las claves de `mcpServers`, nunca sus valores;
3. `~/.claude/CLAUDE.md`;
4. `~/.claude/skills/*/SKILL.md`;
5. los archivos de `~/.claude/hooks/`, salvo `impacto/tests/`;
6. las units de `~/.config/systemd/user/` y la salida de `crontab -l`.

**Excepciones permitidas:**
- la skill `autoresearch`;
- las entradas de `permissions.deny`;
- `never-edit.txt`, que no se revisa.

**Los tres chequeos de función:**
- `boveda` figura entre los servidores MCP;
- `~/Proyectos/boveda/notas/uso.jsonl` tiene al menos una línea `escribir` y una `buscar` con fecha igual o posterior a `--desde`;
- `~/.claude/hooks/impacto/.venv/bin/python -m impacto hook` responde con código 0 a un evento de prueba.

**Salida:** una línea por chequeo, `ok` o `falla: <archivo>`. Nunca imprime un valor de configuración, un comando entero, una clave ni un token.

**Autoprueba:** con un `HOME` de juguete, en un temporal dentro de `~/.claude/scripts/tmp/`, cubre:
- un hook de mmorch, que falla;
- un MCP `mmorch`, que falla;
- la skill `autoresearch` sola, que pasa;
- un `deny` con la ruta de mmorch, que pasa;
- un `uso.jsonl` sin búsquedas, que falla;
- todo limpio, que sale con 0.

## Lo que nunca hacés

- No escribas en `~/.claude/orchestration/`.
- No edites `~/.claude/settings.json`, `~/.claude.json`, `~/.claude/CLAUDE.md`, `~/.claude/skills/` ni `~/.claude/never-edit.txt`. Esos cambios los hace el orquestador.
- No corras `claude mcp add` ni `claude mcp remove`.
- No corras podman, `r00t`, Colab, `claude` ni una API.
- No imprimas el contenido de `.env`, una clave ni un token.
- La red solo para `uv pip install` desde PyPI.
- No dejes procesos en segundo plano.

## Informe

Al terminar, escribí `~/Proyectos/boveda/docs/informe-migracion-mmorch.md` con estas secciones:
1. **Autopruebas:** cuáles pasan, y el tiempo del hook.
2. **El venv del hook:** si quedó, y con qué versiones.
3. **La sincronización:** cuántas notas faltan, cuántas son iguales y cuántos choques hay, solo conteos.
4. **`sin_mmorch.py` sobre la máquina real:** qué chequeos fallan hoy, solo por nombre de archivo.
5. **Qué quedó sin probar,** con su motivo.
6. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

El orquestador aplica los cambios de configuración y corre las pruebas reales.
