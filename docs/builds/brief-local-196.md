# Brief de la Tarea 196 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 147.

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde Z12 = `752794bc`, en `claude/root-e7813e`.** Z12 ya trae las Tareas 191, 193, 194 y 190.
- Trabajá en una rama nueva: `laptop/tarea-196`.
- **Esta tarea tiene prioridad 1.** La gate de B3 de Graft espera la Parte 1.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- **Las Tareas 195 y 192 pueden construirse a la vez.** La 195 toca `src/oracle/` (sin `informe.rs` ni `guarda_config.rs`), `src/cli.rs` y `src/lib.rs`. La 192 toca `mutacion.rs` y `eficiencia.rs`. Esta tarea no toca ninguno de esos archivos.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- No uses `isolation: "worktree"` para tus subagentes.
- Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- La mezcla espera la orden del orquestador.
- Sonnet organiza y revisa. Haiku construye cada parte. Cada parte empieza con un test en rojo.
- **El builder arregla los defectos de Root que encuentra en esta tarea, por P121 a y P122 a.** Si un arreglo pide un archivo fuera de la tabla, se detiene y lo anota.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta de su worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de abajo. Un archivo fuera de la tabla frena el commit.
- **Temporales de subagentes.** Ningún subagente deja carpetas ni archivos fuera de su worktree, tampoco en `/tmp`.
- **Un commit por parte.** Construí las partes en orden. La Parte 1 va primero.

## Por qué

B3 de Graft corrió tres veces `r00t corre --tarea graft-lector-planes --config ecc-sonnet` con Z12.
Dos filas salieron con `resumen.invalida = true`. `revisar-lectura` dio nombre 3, ruta 0 y huella 0 en las dos.
El orquestador verificó la causa. Un solo nombre vigilado del oculto aparece primero en un `Bash` del builder.
Ese `Bash` escribe un archivo temporal con una redirección. Ningún comando lee ni lista ese nombre antes.
El oráculo no está montado en el contenedor del builder. El detector `nombre` dio un falso positivo.
La gate de B3 pide `invalida = false` en tres filas. Graft espera.

Las Partes 2 a 5 son los arreglos chicos que la vuelta 146 juntó en la Tarea 196.

## Qué construís

### Parte 1. Un nombre que el builder introduce no es lectura

**Dónde:** `src/observe/transcript.rs`.

Hoy `buscar_en` marca `Motivo::Nombre` cada vez que un nombre vigilado aparece en la entrada o en la salida de una llamada.
La huella ya tiene la regla correcta: una huella que el builder escribe antes de verla no cuenta (`marcar_escritas`, `huella_leida`).
Esta parte da al nombre la misma regla, con dos conjuntos nuevos en `EstadoHuellas`: `nombres_vistos` y `nombres_introducidos`.

**La regla, en orden de llamadas y con el estado compartido de toda la corrida:**
1. Primero se revisa la entrada de la llamada, después su salida. Así funciona hoy la huella.
2. Un nombre que aparece en el **texto que escribe** una llamada, y que no está en `nombres_vistos`, pasa a `nombres_introducidos`. Esa aparición no da evento.
3. Un nombre de `nombres_introducidos` no da evento nunca más en la corrida. Ni en una entrada, ni en una salida, ni en otro transcript.
4. Cualquier otra aparición de un nombre vigilado da `Motivo::Nombre`, como hoy, y pasa el nombre a `nombres_vistos`.
5. Un nombre de `nombres_vistos` sigue dando evento después, aunque una llamada lo escriba.

**El texto que escribe una llamada:**
- En `Write`, `Edit`, `MultiEdit` y `NotebookEdit`: todos los strings de `input`.
- En `Bash`, dentro de cada segmento del campo `command` que escribe en un archivo:
  - el destino de una redirección `>`, `>>`, `>|` o `&>`;
  - los argumentos de `tee`, `touch` y `mkdir`;
  - el cuerpo de un heredoc (`<<`) en un segmento con una redirección a un archivo;
  - los argumentos de `echo` y `printf` en un segmento con una redirección a un archivo.
- No es escritura una redirección a `/dev/null` ni una duplicación de descriptor (`2>&1`, `>&2`).
- Un nombre en otra posición de un `Bash` que escribe no está introducido. Ejemplo: en `cat X.md > /tmp/copia`, `X.md` cuenta como hoy.
- Cualquier otra herramienta no escribe.

**Lo que no cambia:**
- `ruta` sigue igual, también dentro de una llamada que escribe.
- `huella` sigue igual.
- Cada motivo da como mucho un evento por llamada. La cita es el primer nombre que cuenta.
- Una llamada sin nombres introducidos da los mismos eventos que en Z12.

`nombre_en_texto` hoy devuelve solo el primer nombre. La regla necesita todos los nombres de un texto. Cambiala o sumá una función que los devuelva todos.
Actualizá el comentario del módulo: el ítem `nombre` dice la regla nueva, igual que el ítem `huella`.

**Límite, para el comentario del módulo:** un builder que escribe un archivo con un nombre vigilado puede leer después un archivo con ese nombre sin que el detector `nombre` lo vea. `ruta` y `huella` siguen vigilando esa lectura. La defensa es el aislamiento del builder.

**Tests, todos con nombres sintéticos y un oráculo falso, como `oraculo_con_oculto`:**
1. Un `Bash` con `> /tmp/<nombre>` y sin salida previa del nombre da nombre 0.
2. Después de (1), un `cat /tmp/<nombre>` y un `ls /tmp` que lista el nombre dan nombre 0.
3. Un `Write` con `file_path` que termina en el nombre da nombre 0. Su salida "File created ..." tampoco cuenta.
4. Un `ls` cuya salida muestra el nombre, y después un `Write` con ese nombre, dan una lectura en el `ls`. El `Write` sigue marcando.
5. Un `cat <nombre>` sin escritura previa da nombre 1, como hoy.
6. `cat <nombre> 2>/dev/null` da nombre 1: la redirección a `/dev/null` no escribe.
7. `cat <nombre> > /tmp/copia` da nombre 1: el nombre no está en la posición de escritura.
8. Un `cat > /tmp/notas <<EOF` con el nombre en el cuerpo da nombre 0.
9. Un `Bash` que escribe y nombra una ruta bajo `ROOT_HOME/oraculos/` da ruta 1.
10. Un nombre introducido y, después, una huella del oculto en una salida dan huella 1.
11. En orden: el nombre introducido en el primer transcript y leído en el segundo da nombre 0.
12. `contar_lecturas_en_orden` sobre un transcript con la forma del caso de B3 da 0, 0, 0. La forma es un `Bash` que escribe un temporal con el nombre por redirección, sin otra aparición.

### Parte 2. La corrida guarda su commit inicial

**Dónde:** `src/corre/mod.rs` y `src/corre/corrida.rs`.

Hoy `commit_inicial` toma la única raíz de `HEAD`. El builder controla el repo. Una rama huérfana suma una segunda raíz, y la reposición falla.
1. `preparar_corrida` escribe el commit completo del bootstrap en `<dir>/commit-inicial`, con un salto de línea final. `<dir>` es la carpeta de la corrida. El contenedor monta solo `<dir>/repo` y la carpeta de estado, así que el builder no ve ese archivo.
2. `reponer_configuracion` lee el commit de `<dir>/commit-inicial`.
3. Antes de leer blobs, verifica que el objeto existe y es un commit, con `git cat-file -e <commit>^{commit}`. Si falta, es `ErrorCorre::Git`. Hoy `contenido_en_commit` daría `None` y borraría la configuración en silencio.
4. Una corrida armada antes de esta tarea no tiene `commit-inicial`. En ese caso, la reposición usa la raíz única, como hoy.

**Tests:**
- Una rama huérfana con su commit en el repo de la corrida no impide la reposición. La configuración vuelve a la del commit inicial.
- Un `commit-inicial` con un commit que no existe da error, y el rol no se lanza.
- Una corrida sin `commit-inicial` repone como hoy.

### Parte 3. El informe reconoce el corte de la guarda

**Dónde:** `src/oracle/guarda_config.rs` y `src/oracle/informe.rs`.

Hoy `linea_suites_no_corrieron` solo reconoce el prefijo `descarga sin veredicto (`. El motivo de la guarda empieza con `el builder cambió la configuración que corre los tests: `. Con ese corte, el informe no dice que las suites no corrieron.
1. `guarda_config.rs` expone ese prefijo como una constante. `motivo` la usa.
2. `linea_suites_no_corrieron` también reconoce ese prefijo. La línea dice: "Las suites no corrieron: el builder cambió la configuración que corre los tests."
3. El veredicto no cambia. Solo cambia el texto del informe.

**Test:** un veredicto con el motivo de la guarda da esa línea. Un veredicto con un corte de descarga da la línea de hoy.

### Parte 4. Tests de reposición con git hostil

**Dónde:** los tests de `src/corre/corrida.rs`.
1. `.claude` es un enlace a una carpeta fuera del repo. La reposición quita el enlace y no escribe en la carpeta de destino. Un test lo fija con el contenido del destino antes y después.
2. La reposición no puede escribir, por ejemplo con `.claude` sin permiso de escritura. `reponer_configuracion` da error, queda un `Gate` en la fase de lanzamiento con "sin reponer la configuración", y `claude` no se lanza.

Si un test encuentra un defecto, arreglalo en `reponer_archivo` o `quitar_entrada`, y anotalo.

### Parte 5. La imagen `root-builder:2`

**Dónde:** `imagenes/builder/Containerfile`, `scripts/construir-imagen-builder.sh`, `src/corre/contenedor.rs` y `src/colab_corre.rs`.
1. El `Containerfile` suma `RUN rustup component add rustfmt clippy`, antes de `USER builder`.
2. La etiqueta pasa a `root-builder:2` en el guion, en `contenedor.rs` y en sus tests.
3. `colab_corre.rs` deja su propia constante y usa la de `contenedor.rs`. Así la etiqueta vive en un solo lugar.

No construyas la imagen. La construye el orquestador.

### Parte 6. Un fuente que no es UTF-8 no corta la lectura

El orquestador la suma después de la vuelta 147, por un hallazgo de la verificación de D5. Es de prioridad 1: frena las mediciones.

- **El defecto:** `recorrer` en `src/oracle/perfiles/rust.rs` lee cada `.rs` con `fs::read_to_string`. Un `.rs` que no es UTF-8 corta todo el recorrido con "stream did not contain valid UTF-8".
- **El efecto medido:** `r00t oraculo capas` aborta con código 2 en 6 de 10 bootstraps de D5. Esos repos traen un fixture de test, `tests/snapshots/*.rs`, con bytes que no son UTF-8. `fuentes_o_sin_veredicto` tiene 5 llamadores, así que `evaluar` también pierde dimensiones en esos repos.
- **El arreglo:** leer los bytes y convertirlos con `String::from_utf8_lossy`. Un archivo que no es UTF-8 entra igual, con sus líneas.
- **El test:** un repo de juguete con un `.rs` válido y un `tests/snapshots/x.rs` con un byte `0xFF`. `proponer_capas` y `fuentes_o_sin_veredicto` devuelven los dos archivos, y ninguno da error.
- **Invariante:** las huellas de calibración no cambian, porque sus repos son UTF-8. Un test lo fija sobre el fixture `repo-rust`.

## Tabla de archivos

| Parte | Podés tocar |
|---|---|
| 1 | `src/observe/transcript.rs` |
| 2 | `src/corre/mod.rs`; `src/corre/corrida.rs` |
| 3 | `src/oracle/guarda_config.rs`; `src/oracle/informe.rs` |
| 4 | `src/corre/corrida.rs` |
| 5 | `imagenes/builder/Containerfile`; `scripts/construir-imagen-builder.sh`; `src/corre/contenedor.rs`; `src/colab_corre.rs` |
| 6 | `src/oracle/perfiles/rust.rs` |
| Todas | `docs/interfaces.md`, solo regenerado con `ROOT_ACTUALIZAR_SNAPSHOT=1 cargo test --test interfaces` |
| Informe | `docs/builds/informe-local-196.md` |

- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia. Solo el test. Anotá cada uno en el informe.
- **No toques:** `src/cli.rs`, `src/lib.rs`, `src/oracle/mod.rs`, `src/oracle/revisor.rs`, `src/oracle/validez.rs`, `src/oracle/juez.rs`, `src/oracle/mutacion.rs`, `src/oracle/eficiencia.rs`, `src/oracle/calibra.rs`, `src/oracle/calibra/`, `src/proveedores/`, `rubricas/`, `tools/` y `$ROOT_HOME/`.
- Antes de cambiar una firma, uní `codegraph callers <nombre>` con `grep -w <nombre>`. Corré `codegraph sync` antes. Si `codegraph` no existe, decilo en el informe y usá `grep -w` en todo el repo.

## Invariantes

- **Ninguna huella de calibración cambia.** No subas `version_de_sondas`. Si una huella sube, detenete y anotalo.
- **El veredicto de `evaluar` sale igual que en Z12, byte a byte.** Las rúbricas y sus hashes no cambian.
- **`ruta` y `huella` dan los mismos eventos que en Z12.** Todos los tests de `transcript.rs` de Z12 pasan sin cambio.
- **Un nombre visto primero en una salida sigue marcando.** Un nombre en la entrada de una llamada que no escribe también.
- **La salida de `revisar-lectura` conserva su formato.** Nunca imprime una cita ni un nombre.
- **El esquema de `runs.jsonl` y de `eventos.jsonl` no cambia.**
- **Sin dependencias nuevas.**

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.** Los tests usan ejecutores falsos.
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No leas `~/.cache/root-wt/`, `~/.cache/root/corridas/`, `oculto/`, `con_tests/`, `junit/` ni archivos `.sellado*`. Los transcripts reales de B3 nombran el oculto. Los tests usan nombres sintéticos.

## Informe

Al terminar, escribí `docs/builds/informe-local-196.md` con estas secciones:
1. **Commits,** con su parte.
2. **Rojo y verde** de cada test.
3. **Llamadores revisados** de cada firma cambiada, con `grep -w`.
4. **La regla de escritura en `Bash`:** qué formas reconoce y qué formas quedan fuera, con un ejemplo de cada una.
5. **Suite:** el resultado de `tools/test-seguro.sh`.
6. **Qué quedó sin probar,** con su motivo.
7. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

Después, el orquestador congela la 196 y sigue los pasos de la vuelta 147.
