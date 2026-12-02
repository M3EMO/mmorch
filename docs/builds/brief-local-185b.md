# Brief corto de la Tarea 185b para el builder local

Este brief vale solo. Lo escribe el orquestador por la regla de la vuelta 106: arregla un defecto visto al verificar la 185, toca solo archivos de la tabla de la 185, y no agrega comportamiento nuevo. El planner lo revisa antes de la PR.

## Base, rama y roles

- **Arrancá desde la punta de `laptop/cadena-185`** (8d56b195). Trabajá en la rama nueva `laptop/tarea-185b`.
- Valen todas las reglas de `docs/builds/brief-local-185.md` (commit 47878d36 de `claude/root-e7813e`): rojo primero, `ROOT_SIN_PODMAN=1`, sin APIs reales, sin `--no-verify`, `git commit -- <rutas>`, ETS.
- **Solo podés tocar** `tools/colab/corre-runtime.py`, `src/colab_corre.rs` y `docs/builds/informe-local-185b.md`.

## Por qué

Una revisión de la 185 encontró un defecto HIGH. `diff_del_repo` corre `git` sobre el repo de la corrida. **Ese repo lo controla el builder,** y `git` corre con los permisos del runtime. Si el builder deja en `.git/config` un `core.fsmonitor`, un `filter.<x>.clean` con su `.gitattributes`, o un `diff.external`, entonces `git add -A` o `git diff` ejecutan ese comando fuera del sandbox del builder. **Ese proceso puede leer `ROOT_HOME/oraculos/` y el token.** Rompe el invariante "el builder nunca ve el oráculo oculto".

## Tarea

### 1. `git` nunca lee la configuración del repo del builder (HIGH)

1. **Todos los comandos git del diff usan un `GIT_DIR` temporal propio,** creado en el temporal que ya existe. El `GIT_DIR` del repo del builder nunca se usa.
2. **El temporal recibe copias de archivo plano** de `HEAD`, `packed-refs` y `refs/` del `.git` del builder, sin seguir enlaces simbólicos. Los objetos llegan por `GIT_ALTERNATE_OBJECT_DIRECTORIES`, como hoy. `GIT_WORK_TREE` apunta al repo.
3. **El temporal no trae `config`, `hooks` ni `info/attributes` del builder.** Si `git` necesita un `config` mínimo, lo escribe el runtime.
4. **El entorno de git suma** `GIT_CONFIG_NOSYSTEM=1` y `GIT_CONFIG_GLOBAL=/dev/null`. Los comandos suman `-c core.fsmonitor=false -c core.hooksPath=/dev/null -c core.attributesFile=/dev/null`, y `git diff` suma `--no-ext-diff --no-textconv`.
5. Un `.gitattributes` del árbol que nombra un filtro sin definir no ejecuta nada. El test lo prueba.

**Tests en rojo primero, con repos falsos en `tmp`:**
- Unitario: un repo con `core.fsmonitor` que apunta a un script que crea un archivo testigo. Después de `diff_del_repo`, el testigo no existe. Hoy existe.
- Unitario: lo mismo con `filter.x.clean` y un `.gitattributes` con `* filter=x`.
- Unitario: lo mismo con `diff.external`.
- Guarda: el diff de un repo normal sale igual que antes, con archivos nuevos y sin `target/`.
- Guarda: el repo no cambia después del diff.

### 2. Topes de tamaño (MEDIUM)

1. **Cada `.stderr` entra truncado a 1 MiB,** con una línea final que dice que se truncó y cuántos bytes tenía. La línea no trae contenido.
2. **El diff se omite si pasa 50 MiB.** La meta de la vuelta lo anota como `repo_diff: "omitido por tamaño"`, con el tamaño en bytes.
3. **Un `.stderr` cuenta como nuevo** si su nombre no estaba antes, o si cambió su par (tamaño, mtime). Hoy solo cuenta el nombre.

**Tests en rojo primero:** un `.stderr` de 2 MiB entra truncado; un diff sobre el tope no entra y la meta lo anota; un `.stderr` reescrito con el mismo nombre entra.

### 3. Dos arreglos chicos en la importación (LOW)

1. `id_de_carpeta_valido` rechaza un id con NUL. Hoy da un error de infraestructura confuso.
2. `copiar_privado` abre el destino con `O_NOFOLLOW` (por `custom_flags`), para no seguir un enlace simbólico que ya exista.

**Tests en rojo primero:** un id con NUL da error de uso; un enlace simbólico en el destino da error y no escribe donde apunta.

## Lo que verifica el orquestador

1. La suite con podman de `laptop/cadena-185` con esta tarea.
2. `git diff 8d56b195 laptop/tarea-185b --stat` toca solo los tres archivos de arriba.
3. El planner revisa este brief y el diff antes de la PR.

## Informe

Escribí `docs/builds/informe-local-185b.md`: commits, tests vistos en rojo, resultado de la suite, y "Preguntas para el planner".
