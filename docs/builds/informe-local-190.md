# Informe de la Tarea 190: la guarda de configuración y el repo anidado

Rama `laptop/tarea-190`, base `1c9c161` (Z10 con la Tarea 193). Sin push.

## 1. Commits

| Commit | Parte |
|---|---|
| `3a02c35` | Parte 1: el diff del runtime ignora repos anidados |
| `d2d43ab` | Parte 2: la guarda de configuración (`src/oracle/guarda_config.rs`) y su enganche en `evaluar_con` |
| `905bc2e` | Parte 3: reponer `.claude/settings*.json` antes de cada `--resume` |
| (este) | Informe |

`docs/interfaces.md` no cambió: ningún esquema de `r00t esquema` se tocó. Ningún archivo fuera de la tabla.

## 2. Rojo y verde

- **Parte 1** `corre_runtime_diff_no_ejecuta_filter_clean_de_repo_anidado`: el test original (solo el testigo del filtro) salió verde con el código viejo, porque `git add -A` solo agrega un gitlink y no entra al repo anidado. Se le sumó la aserción de que `oculto/repo.diff` no trae `160000` ni `Subproject commit`. Con el `.py` original: rojo (el diff trae el gitlink). Con el cambio: verde. Los 37 tests `corre_runtime_` quedan verdes.
- **Parte 2** `guarda_config`: 21 tests unitarios, rojos con `todo!()` (0 pasan, 21 fallan) y verdes al implementar. Cubren los 6 archivos vigilados, cada clave de `Cargo.toml`, cero cambios, cambio en `dependencies`, sin `bootstrap/`, symlinks y el motivo.
  Integración en `mod.rs`: `guarda_config_con_cambio_corta_antes_de_correr_y_de_juzgar` salió rojo antes del enganche (se llamó a `correr`) y verde después. `guarda_config_sin_cambios_deja_el_flujo_normal` ya pasaba antes: es el control.
  Invariante de calibración: verde a la primera, sin rojo visto. Aplica los 14 defectos de `calibra::inyectar::TODOS` sobre `tests/fixtures/calibra/repo-rust` con `bootstrap/` y afirma 0 hallazgos en cada uno.
- **Parte 3** `corre_reposicion_borra_config_que_el_commit_inicial_no_tenia` y `corre_reposicion_restaura_config_del_commit_inicial`: rojos (la vuelta 2 veía `Some("mutado")`), verdes tras implementar. Afirman además que `HEAD` y `git log` no cambian y que la vuelta 1 no repone nada.

## 3. Llamadores revisados

Ninguna firma existente cambió. Solo hay funciones nuevas, revisadas con `grep -w`:
- `guarda_config::revisar` y `guarda_config::motivo`: un único llamador, `src/oracle/mod.rs:838`.
- `reponer_configuracion`: un único llamador, `lanzar_rol` en `src/corre/corrida.rs:587`.
- `commit_inicial`: solo lo llama `reponer_configuracion`.
- `GIT_OPCIONES` de `corre-runtime.py` solo la usa `_git`.

## 4. Suite

`tools/test-seguro.sh`: salida 0. 4629 tests pasados, 0 fallados. Ningún test de tiempo falló y los commits pasaron el hook a la primera, sin reintentos. Los tests de podman quedan con `saltar_sin_podman`; no se corrió podman.

## 5. Decisiones y preguntas para el planner

1. **¿La guarda deja sin veredicto solo Funciona o toda la evaluación?** El brief dice "Funciona queda sin veredicto". Decidí cortar la evaluación entera con el mismo mecanismo de `Preparacion::SinVeredicto` (`sin_veredicto` + `veredicto_de_corte(Corte::Otro)`), así que las 9 dimensiones llevan el motivo exacto. La guarda va antes de `descarga::preparar_con_juez` y no corre ninguna suite, porque la descarga usa red y un `.cargo/config` manipulado podría redirigirla. Si el planner quiere medir las otras dimensiones, hay que mover la guarda y limitar el efecto a Funciona.
2. **Presentación en el informe del oráculo.** El motivo no empieza con "descarga sin veredicto (", así que `linea_suites_no_corrieron` no lo reconoce y no dice "la descarga se cortó". No verifiqué de punta a punta cómo lo muestra el informe; el `Estado` sale de `estado_de`, como en cualquier corte.
3. **Repo anidado en `git add -A`.** No hizo falta un exclude: `git add -A` solo agrega un gitlink (`160000`) y nunca corre el filtro del anidado. Lo que cambiaba el diff era ese gitlink; `--ignore-submodules=all` más las dos opciones `-c` lo sacan. El test del brief, solo con el testigo del filtro, no demuestra la falla; por eso se agregó la aserción del gitlink.
4. **Commit inicial en la parte 3.** `Corrida.commit` viene vacío al reanudar, así que `commit_inicial` usa la única raíz de `HEAD` (`rev-list --max-parents=0`). Con más de una raíz es error (aborta la vuelta con un `gate`), no se adivina. Un builder que hiciera una rama huérfana y moviera `HEAD` cambiaría la raíz. Alternativa: guardar el commit inicial en el estado de la corrida; no lo hice por no tocar `Corrida` ni `mod.rs`. ¿Se quiere?
5. **Reposición con git hostil.** Se lee el blob con `cat-file blob` (sin filtros ni checkout) vía `comando_git`, y se escribe sin seguir symlinks (`create_new`). Sin test: `.claude` como symlink, el error de reposición, un archivo del commit inicial que sea symlink (se escribe como archivo regular) y el modo del archivo.
6. **Casos no previstos por el brief en la guarda.** Un `Cargo.toml` que no parsea o es symlink cuenta como sin claves vigiladas (si el bootstrap sí las tenía, sale como borrado). Dos rutas "otro" (ni archivo ni symlink) cuentan como cambio.
7. **Invariante de calibración.** El repo no tiene carpetas de tarea de calibración con `bootstrap/`; el test usa el fixture `repo-rust` con los 14 defectos de `inyectar::TODOS`. No se tocó ninguna huella.
8. **Restos en `/tmp`.** La prueba manual de la parte 1 dejó directorios `probe-*` en `/tmp`. El hook frenó el borrado recursivo y no los borré. No afectan al repo.
