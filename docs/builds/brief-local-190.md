# Brief de la Tarea 190: la guarda de configuración y el repo anidado

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 142 sección 4 A y vuelta 143 sección 5 C.

## Qué es Root

Root es un binario de Rust llamado `r00t`. Evalúa proyectos como un project manager y rutea trabajo entre el cupo de Claude y las APIs.
`r00t corre --tarea <nombre>` lanza un builder sobre el repo de una tarea y después lo evalúa con el oráculo.

## Por qué

Graft va a correr `r00t corre` con un builder real. Hoy un builder puede cambiar cómo Root lo evalúa:
- **A(1):** `src/corre/args.rs`, línea 40, pasa `--setting-sources project`. El builder escribe en el proyecto. Un `.claude/settings.json` suyo puede apagar los hooks en la llamada siguiente con `--resume`.
- **A(2):** el juicio de `src/oracle/descarga/juez_config.rs` cubre solo `.cargo/config*`, y solo con juez. No cubre `autotests`, `harness` ni `build` de `Cargo.toml`, ni `rust-toolchain*`.
- **El repo anidado:** `diff_del_repo` en `tools/colab/corre-runtime.py` corre `git add -A` y `git diff --cached`. Un subdirectorio con su propio `.git` trae su config local. `GIT_CONFIG_GLOBAL` y `core.hooksPath` no la anulan. Un `filter.*.clean` de ese repo se ejecuta en el host.

Hasta mezclar esta tarea, nadie corre `r00t corre` con un builder real.

## Base, rama y roles

- **Arrancá desde Z10,** la mezcla de la Tarea 193, en `claude/root-e7813e`. El orquestador te da su commit.
- Trabajá en una rama nueva: `laptop/tarea-190`.
- Sonnet organiza y revisa. Haiku construye cada parte. Cada parte empieza con un test en rojo.
- Hacé un commit por parte, con `git commit -- <rutas>`.

## Qué construís

1. **El diff del runtime ignora repos anidados.** En `tools/colab/corre-runtime.py`:
   - sumá `-c diff.ignoreSubmodules=all` y `-c submodule.recurse=false` a `GIT_OPCIONES`;
   - sumá `--ignore-submodules=all` al `git diff` de `diff_del_repo`.
   - El test va en `src/colab_corre.rs`, al lado de `corre_runtime_diff_no_ejecuta_filter_clean_del_repo`. Arma un repo con un subdirectorio que tiene su propio `.git`, con `filter.x.clean` y un atributo que lo usa. El testigo de ese filtro no debe existir después del diff.
   - Revisá si `git add -A` también entra al repo anidado. Si entra, cerralo con la misma opción o con un exclude, y anotá cuál usaste.
2. **La guarda de configuración, determinista y sin API.** Creá `src/oracle/guarda_config.rs`.
   - Compara el repo evaluado con `bootstrap/` de la tarea en estos archivos: `.claude/settings.json`, `.claude/settings.local.json`, `.cargo/config`, `.cargo/config.toml`, `rust-toolchain` y `rust-toolchain.toml`.
   - En `Cargo.toml` compara solo estas claves: `package.build`, `package.autotests`, `lib.harness`, y `harness` de cada `[[test]]` y `[[bench]]`.
   - Un archivo agregado, borrado o cambiado da un cambio. Una clave agregada, borrada o con otro valor da un cambio.
   - Cada cambio da un hallazgo de Entrega con severidad 3, que bloquea. La cita nombra el archivo, y la clave cuando la hay.
   - Con al menos un cambio, Funciona queda sin veredicto con el motivo "el builder cambió la configuración que corre los tests: <archivo>".
   - La guarda corre solo si la evaluación tiene `bootstrap/`. Sin `bootstrap/` no hace nada.
   - Llamala donde el oráculo arma los hallazgos de Entrega, antes de correr la suite. Buscá el punto en `src/oracle/mod.rs`, cerca de donde `descarga::Preparacion::SinVeredicto` decide.
   - Tests: un test por archivo vigilado y uno por clave de `Cargo.toml`. Un test sin cambios da cero hallazgos. Un cambio en otra clave de `Cargo.toml`, como `dependencies`, da cero hallazgos.
3. **Reponer la configuración antes de cada `--resume`.** En `src/corre/corrida.rs`, antes de cada lanzamiento con `con_resume`:
   - repone `.claude/settings.json` y `.claude/settings.local.json` del repo de la corrida a su estado del commit inicial;
   - borra los que el builder agregó y no estaban en ese commit.
   - El test: el builder falso escribe un `.claude/settings.json` en la vuelta 1. La vuelta 2 arranca con el archivo original, o sin archivo si no existía.
   - No toques el commit inicial ni el historial del repo del builder. La reposición cambia solo el árbol de trabajo.

## Tabla de archivos

| Archivo | Cambio |
|---|---|
| `tools/colab/corre-runtime.py` | Parte 1 |
| `src/colab_corre.rs` | Test de la parte 1 |
| `src/oracle/guarda_config.rs` | Parte 2, nuevo, con sus tests |
| `src/oracle/mod.rs` | Declarar el módulo y llamar la guarda |
| `src/corre/corrida.rs` | Parte 3 y su test |
| `src/corre/mod.rs` | Solo si la parte 3 necesita leer el commit inicial desde `Corrida` |
| `docs/interfaces.md` | Solo si cambia un esquema de `r00t esquema` |
| `docs/builds/informe-local-190.md` | Informe |

Un archivo fuera de la tabla frena el commit. Anotalo en el informe.

## Invariantes

- Ninguna huella de tarea de calibración cambia. Los defectos de calibración no tocan los archivos vigilados. Un test lo fija sobre al menos una tarea de calibración.
- La guarda no llama a ningún modelo. Sin `bootstrap/`, el veredicto sale igual byte a byte.
- No corras podman, cargo-mutants real, Colab real ni una API. Un test que necesite podman queda con `saltar_sin_podman`.

## Informe

Escribí `docs/builds/informe-local-190.md`:
1. **Commits**, con su parte.
2. **Rojo y verde** de cada test.
3. **Llamadores revisados** de cada firma cambiada, con `grep -w`.
4. **Suite**: el resultado de `tools/test-seguro.sh`.
5. **Preguntas para el planner**: numeradas, con la decisión que tomaste.

Después, el orquestador mezcla la 190, avisa a Graft y corre `r00t corre --tarea graft-lector-planes`.
