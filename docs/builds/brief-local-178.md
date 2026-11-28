# Brief de la Tarea 178 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta (110).

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde c1fe606, en `claude/root-e7813e`.** Es la mezcla de la PR #5 y el congelado Z.
- Trabajá en una rama nueva: `laptop/tarea-178`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- Ningún otro builder corre a la vez.
- No uses `isolation: "worktree"` para tus subagentes.
- Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- La mezcla espera la orden del usuario.
- Sonnet organiza y revisa. Haiku construye cada parte. Una corrección empieza con un test en rojo.
- **El builder arregla los defectos de Root que encuentra en esta tarea, por P121 a y P122 a.** Si un arreglo pide un archivo fuera de la tabla, se detiene y lo anota.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta de su worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de abajo. Un archivo fuera de la tabla frena el commit.
- **Temporales de subagentes.** Ningún subagente deja carpetas fuera de su worktree.

## El congelamiento

**El binario que mide sigue siendo el de Z, c1fe606.** Esta tarea solo cambia lo que hace la laptop: cómo arma el paquete de `corre`, y cómo importa una vuelta. El binario de esta tarea arma e importa, y el paquete lleva adentro el binario de Z con `--binario`. Es el mismo patrón de la 167 y la 168.

**Por eso esta tarea no toca nada de lo que mide:** ni `src/oracle/`, ni `src/corre/`, ni rúbricas, ni sondas.

## Por qué

**El piloto de D3 corrió s2-t1 en Colab, y Funciona y Estructura salieron sin calibrar.** En la laptop, con el mismo `calibracion.json`, las dos calibran.

**La causa, en `src/oracle/calibra.rs` y `src/colab_corre.rs` de Z:**
1. `Calibraciones::version_en` suma las filas de todas las tareas medidas. Para validar la fila de otra tarea, compara su `tarea_hash` con el hash de `home/oraculos/<tarea>/tarea.toml`. Si ese archivo no se lee, la fila no cuenta (`hash_actual`).
2. `colab empaquetar --corre` copia `oraculos/<tarea>/` solo de las tareas pedidas. Para el piloto, solo s2-t1.
3. En Colab, las filas de s2-t2 y s2-t3 no cuentan, porque falta su `tarea.toml`.
4. **Funciona:** la fila más reciente de s2-t1 tiene 0 inyecciones. Sin s2-t2 ni s2-t3, no hay ningún defecto detectado, y no calibra.
5. **Estructura:** con solo s2-t1, son 6 de 6. La cota de Wilson es 0,61, menor que 0,8, y no calibra. Con las tres tareas, son 18 de 18, y calibra.

**Así, el Root de Colab no es el Root de la laptop:** dimensiones calibradas en la laptop quedan fuera del global y de los mínimos en Colab. D3 mediría otro Root.

**Además, el piloto ya quedó en el registro `colab-corre.json` como la corrida completa de s2-t1 en la pasada 1.** Para repetirlo, hace falta anular esa entrada, con su motivo.

## Archivos

| Punto | Podés tocar |
|---|---|
| 1, los `tarea.toml` de todas las tareas | `src/colab_corre.rs` |
| 2, la paridad de la calibración | `src/colab_corre.rs` |
| 3, anular una corrida en el registro | `src/colab_corre.rs`, `src/cli.rs`, `src/lib.rs` |

- Los tres puntos comparten archivos. Van en serie: 1, 2 y 3.
- **`src/lib.rs` está en la lista a propósito.** Cablea la opción nueva.
- **Podés llamar a funciones públicas de `src/oracle/calibra.rs`,** como `Calibraciones::cargar` y `version_en`. No cambies ese archivo.
- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **No toques:** `src/oracle/`, `src/corre/`, `src/colab_calibra.rs`, `src/tipos.rs`, el resto de `src/`, `tools/`, `imagenes/`, `rubricas/` y `$ROOT_HOME/`.
- **Ninguna huella cambia.**
- **Interfaces.** Si `r00t esquema` o `docs/interfaces.md` listan las opciones de `colab importar`, regeneralos.
- **Sin dependencias nuevas** en `Cargo.toml`.
- Si un arreglo necesita un archivo fuera de tu lista, detenete y escribilo en el informe.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.**
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- **Codegraph.** En Colab, `codegraph` no está instalado. Buscá los llamadores con `grep -w <nombre>`, y anotá que no usaste `codegraph`.

## Tarea

La regla que manda: **el `ROOT_HOME` del paquete calibra cada dimensión igual que el `ROOT_HOME` de la laptop, para cada tarea pedida.** Hacé un commit por punto. Cada punto empieza con su test en rojo.

### 1. Los `tarea.toml` de todas las tareas

1. **El paquete trae `oraculos/<tarea>/tarea.toml` de cada tarea de `ROOT_HOME/oraculos/`,** no solo de las pedidas.
2. **De las tareas no pedidas, trae solo su `tarea.toml`.** Nada de `bootstrap/`, `oculto/`, `contrato/` ni otra carpeta.
3. **De las tareas pedidas, trae su carpeta entera,** como hoy.
4. **La revisión de secretos del paquete** sigue cubriendo todos los archivos, también estos.

**Tests en rojo primero:**
- Unitario: con un `ROOT_HOME` de 3 tareas y el pedido de 1, el paquete trae los 3 `tarea.toml`, y la carpeta entera solo de la pedida. Hoy trae 1 `tarea.toml`.
- Unitario: de una tarea no pedida, el paquete no trae `oculto/` ni `bootstrap/`.
- El test `corre_paquete_trae_oraculos_de_las_tareas_pedidas_y_de_ninguna_otra` cambia: la tarea no pedida trae solo su `tarea.toml`. Anotalo en el informe.

### 2. La paridad de la calibración

1. **Antes de empaquetar, Root compara la calibración de los dos `ROOT_HOME`:** el de la laptop, y el de la carpeta de trabajo del paquete.
2. **Para cada tarea pedida y cada dimensión,** calcula `version_en` en los dos, con el `tarea_hash` de la tarea. Compara la `Version` entera, y `calibrada`.
3. **Si alguna difiere,** el empaquetado falla con un error que nombra la tarea, la dimensión, y qué valor difiere. No escribe el paquete.
4. **La salida de `empaquetar --corre` suma una línea:** "calibración igual a la de la laptop en N tareas y 9 dimensiones".

**Tests en rojo primero:**
- Unitario: con 3 tareas y filas de calibración de las 3, como en S2, la `Version` del paquete es igual a la de la laptop para las 9 dimensiones. Hoy difiere, porque el paquete no trae los otros `tarea.toml`.
- Unitario: si una prueba saca a mano un `tarea.toml` de la carpeta de trabajo, el empaquetado falla, y nombra la tarea y la dimensión.
- Unitario: una tarea con 0 inyecciones en su fila más reciente, como s2-t1 en Funciona, calibra en el paquete si otra tarea tiene un defecto detectado.

### 3. Anular una corrida en el registro

1. **`r00t colab importar --corre --anular <tarea> --pasada <N> --motivo <texto>`.**
2. **Marca como `anulada` la corrida completa** de esa tarea y pasada en `colab-corre.json`, con el motivo y la hora. No borra nada: la fila de `runs.jsonl`, los transcripts y los eventos quedan.
3. **Una tarea con su corrida anulada** acepta otra corrida completa en la misma pasada.
4. **Sin corrida completa que anular,** o sin `--motivo`, es un error de uso.
5. **La salida dice** la tarea, la pasada, el id de la corrida anulada y el motivo.

**Tests en rojo primero:**
- Unitario: después de `--anular`, una vuelta completa de la misma tarea y pasada entra. Hoy no entra: "ya hay una corrida completa". 
- Unitario: la entrada anulada queda en el registro, con su motivo.
- Unitario: `--anular` sin `--motivo` es un error de uso.
- Unitario: `--anular` de una tarea sin corrida completa es un error de uso.
- Guarda: los tests `importar_corre_*` de la 172 y la 173 siguen verdes.

No corras la validez, `corre`, `calibrar` ni la pasada reales. Las corre el orquestador.

## Lo que verifica el orquestador

1. **La suite con podman** de `laptop/tarea-178`.
2. **`git diff c1fe606 laptop/tarea-178 --stat`** toca solo los archivos de la tabla, `docs/interfaces.md` si cambia, y el informe.
3. **Un paquete real del piloto,** armado por el usuario con el binario de esta tarea y `--binario` en el de Z: trae los 33 `tarea.toml`, una sola carpeta entera, y la línea de paridad.

## Reglas

- **Rojo primero.** Cada arreglo empieza con un test que muestra el defecto en rojo. El mensaje del commit lista los tests vistos en rojo y los que quedaron como guardas.
- **Commits.** Usá `git commit -- <rutas>`. Un archivo nuevo necesita `git add <ruta>` antes. No uses `git add -A` ni `--no-verify`.
- **Archivos prohibidos siempre.** No toques `GOAL.md`, `GOAL.hash`, `rubricas/`, `docs/borradores/` ni `.claude/plans/root.plan.md`. No toques nada de `~/.local/share/root/`.
- **Sin dinero.** No llames a ninguna API real, a Colab ni a un builder real.
- **Claves.** Ninguna clave ni token va en una línea impresa, en un argumento ni en un archivo del paquete.
- **Oráculo.** Ninguna salida lleva nombres de tests ni contenido de `oculto/`.
- **Borrados.** Todo borrado de archivos de Root pasa por `src/borrado.rs`.
- **Temporales.** Ningún test crea carpetas en `/tmp` del host.
- **Idioma.** Los documentos y los mensajes van en Español Técnico Simplificado: oraciones de 20 palabras o menos, una idea por oración, voz activa.

## Informe

Al terminar, escribí `docs/builds/informe-local-178.md` con estas secciones:

1. **Resultado de la suite**: la base y el final, con verdes, fallas e ignorados, con `ROOT_SIN_PODMAN=1`.
2. **Commits**: una tabla con punto, defecto, tests vistos en rojo y commit.
3. **Qué falló o quedó incompleto**: cada punto sin hacer o sin probar, con su motivo.
4. **El paquete**: qué trae de cada tarea, pedida y no pedida.
5. **Tests que cambiaron de valor**, con su motivo, y cada test de otro archivo que editaste.
6. **Llamadores revisados**: por cada firma cambiada, los de `grep -w`.
7. **Preguntas para el planner**: numeradas, con la decisión que tomó el organizador.
