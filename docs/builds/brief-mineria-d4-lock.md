# Brief de las dependencias de D4 (vuelta 135)

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 135, y los briefs `docs/builds/brief-mineria-d4.md` y `brief-mineria-d4-verif.md`.

## Qué es esto

D4 mide si Root encuentra bugs reales sin builder. Cada par tiene un commit B que trajo un bug y un commit F que lo arregló.
`armar_d4.py` armó 17 pares en `~/.cache/root-wt/colab-pruebas/home-d4/oraculos/`. Cada par tiene dos tareas:
- `d4-<par>` es la tarea a ciegas: su oculto corre la misma suite que el contrato.
- `d4e-<par>` es la tarea de etiqueta: su oculto son los tests de F, puestos con `poner.sh` de `tres_vias_d4.py`.

El `bootstrap/` de las dos tareas es B^. `bug.diff` (B^ a B) y `control.diff` (B^ a B más el arreglo de F) viven en `mineria-d4/pares/<par>/`.

**El problema.** En los dos pares verificados, el contrato compila en los dos lados, y el oculto no compila. 16 de 17 bootstraps no traen `Cargo.lock`. Root genera uno con las versiones de hoy, y la imagen trae rustc 1.99. Las causas posibles son cuatro:
1. la deriva: los tests de F usan código que apareció entre B y F^;
2. nombres repetidos al poner el oculto;
3. una dependencia de hoy que rompe los tests;
4. un lint con `deny` que rustc 1.99 dispara.

Este trabajo arma el diagnóstico y los dos arreglos posibles. El orquestador decide cuál aplicar con el resultado del diagnóstico.

## Base y roles

- Trabajá en `~/.cache/root-wt/mineria-d4/`. No es un repo de Root, y no hay commits.
- Sonnet organiza y revisa. Un subagente Haiku construye cada parte, con su autoprueba en rojo primero.
- El builder no decide el diseño de D4. Una duda de diseño va a "Preguntas para el planner".
- Ningún subagente deja archivos fuera de `mineria-d4/`, tampoco en `/tmp`. Usá `tempfile` con `dir=` dentro de `mineria-d4/tmp/`, y borralo al terminar.

## Qué construís

### 1. `diagnostico_d4.py`, nuevo

**Uso:**
- `python3 -I diagnostico_d4.py --deriva [<par>...]`: no usa podman.
- `ROOT_HOME=<home-d4> python3 -I diagnostico_d4.py --compilar <salida.jsonl> [<par>...]`: usa podman, y lo corre el orquestador.
- `python3 -I diagnostico_d4.py --autoprueba`.

Sin pares, toma todos los de `pares.json` que tengan `d4e-<par>` en `oraculos/`.

**`--deriva`, por par:**
- cuántos commits hay entre B y F^, con `git rev-list --count B..F^`, y cuántos días separan las dos fechas de committer;
- cuántos archivos de producción cambiaron entre B y F^;
- cuántos de esos archivos toca también el oculto. Leé las rutas del oculto con `tres_vias_d4.archivos_del_parche` sobre `pares/<par>/tests-f.sellado.diff`, dentro del guion, sin imprimir rutas.

Imprime una línea por par, solo con conteos: `<par> commits <n> dias <n> archivos <n> del_oculto <n>`.

**`--compilar`, por par y por lado (`bug` y `control`):**
1. Arma el repo en un temporal, como `verificar_d4.py`: `bootstrap/` más el diff del lado.
2. **El lock:** si el repo no trae `Cargo.lock`, lo genera como Root. Corre `cargo generate-lockfile` en un contenedor de la imagen `localhost/root-oraculo-rust:4`, con red y un `CARGO_HOME` temporal. Es el mismo comando que `COMANDO_LOCK` de `src/oracle/descarga.rs`.
3. Baja las dependencias con `cargo fetch`, con red, en el mismo contenedor.
4. **Etapa contrato:** corre `cargo test --no-run --offline` sin red.
5. **Etapa oculto:** sobre una copia, corre `poner.sh` de `oraculos/d4e-<par>/oculto/`, igual que el cmd del oculto. Después corre `cargo test --no-run --offline`.
6. **Por etapa, guarda solo esto:**
   - el código de salida;
   - los códigos `E####`, con su conteo;
   - los lints, leídos con una expresión regular sobre `#[deny(<lint>)]`, `#![deny(<lint>)]` y `-D <lint>`; solo el nombre del lint;
   - los mensajes sin código, tapados con `mensaje_sin_codigo` de `mineria/reproducir_oculto.py`;
   - cuántos errores apuntan, en su línea `-->`, a una ruta del repo, a una ruta de dependencia (`vendor/`, `registry/` o `CARGO_HOME`), o a un archivo del oculto. Solo los conteos.
7. Escribe una línea JSON por par y lado. Imprime una línea corta por par, con la clase dominante: `dependencia`, `deriva`, `repetidos`, `lint` u `ok`.

**La clase dominante,** solo con lo que falla en la etapa oculto:
- `repetidos`: hay E0428, E0201, E0252 o E0255.
- `dependencia`: la mayoría de los errores apunta a una dependencia.
- `lint`: hay un lint con `deny` y ningún `E####`.
- `deriva`: hay E0425, E0432, E0433, E0412 o E0599 en un archivo del repo.
- En otro caso, la clase es `otra`.

**Reanuda:** un par con sus dos lados en la salida no corre otra vez.

**Copiá los fragmentos que necesites,** sin importar `armar_d4.py` ni `reproducir_oculto.py`: así el guion queda solo. Anotá cada fragmento copiado.

### 2. `armar_d4.py --lock-fechado`

Sin el flag, `armar_d4.py` hace lo mismo que hoy. Con el flag, por par:

1. **La fecha T** es la fecha de committer de B, en UTC.
2. **Si B^ ya trae `Cargo.lock`, no cambia nada.**
3. **El lock de B^:**
   - **Método principal:** `cargo +nightly generate-lockfile --publish-time <T> -Zunstable-options`, en una copia del árbol de B^ y con un `CARGO_HOME` temporal.
   - **Método de respaldo,** si no hay nightly o si la opción falla:
     1. corré `cargo generate-lockfile` con el cargo estable;
     2. por cada paquete del registro, buscá en la API la última versión publicada antes de T y compatible con su requisito;
     3. fijala con `cargo update -p <crate>@<actual> --precise <vieja>`;
     4. repetí hasta que nada cambie, con un tope de 3 rondas.
   - Anotá qué método usó cada par.
4. **La regla de `time`:** si el lock trae `time` 0.3 en una versión menor a 0.3.35, subila a 0.3.36 con `cargo update --precise`. Esas versiones no compilan con rustc 1.80 o posterior. Anotá la excepción.
5. **Los lados:** si B o el control cambian un `Cargo.toml`, regenerá el lock de ese lado con la misma T. Si el control no resuelve con T, usá la fecha de F y anotalo. El cambio del lock entra en `bug.diff` o en `control.diff`.
6. **Dónde va:** el lock de B^ va en `bootstrap/` de `d4-<par>` y de `d4e-<par>`.
7. **El control de `armar_d4.py` sigue igual:** `bug.diff` aplicado sobre B^ reproduce el árbol de B. Con el lock, compará los árboles sin `Cargo.lock`.

**La verificación del lock, sin podman:** por cada paquete del registro, la fecha de publicación de su versión es anterior a T. Si no, queda como excepción con su motivo: un yank, `time`, o la fecha de F. Imprime por par: `<par> metodo <principal|respaldo> paquetes <n> excepciones <n>`.

**Antes de correr cargo sobre un árbol,** revisá si trae `.cargo/config.toml` o `.cargo/config` con `[source]`, `[registries]`, `[net]` o `paths`. Si los trae, el par sale con el motivo "config de cargo propia". `generate-lockfile` no corre `build.rs`, pero sí lee esa configuración.

### 3. `armar_d4.py --tope-lints`

Con el flag, el cmd del contrato y del oculto llevan `RUSTFLAGS=--cap-lints=warn` delante de `cargo nextest run`. Va en los dos tipos de tarea y en los dos campos, `cmd` y `reintento`. Sin el flag, el cmd queda como hoy.

Los dos flags se pueden combinar. Ninguno toca `tres_vias_d4.py`.

## La red

- **Podés usar:**
  - `index.crates.io`, el índice ralo, para resolver locks;
  - `crates.io/api/v1/crates/<crate>/versions`, para las fechas;
  - `static.rust-lang.org`, solo para `rustup toolchain install nightly --profile minimal`, si falta el nightly.
- **Con la API de crates.io:** una consulta por segundo como máximo. Usá el User-Agent `root-mineria-d4`, sin correo ni nombre. Guardá cada respuesta en `mineria-d4/fechas/<crate>.json`, y no la pidas otra vez.
- **No bajes crates** de `static.crates.io`: `generate-lockfile` solo lee el índice.
- **No uses GitHub ni `gh`.**

## Lo que nunca hacés

- No corras podman, `r00t`, Colab, `claude` ni una API de modelos. `diagnostico_d4.py --compilar` lo corre el orquestador.
- No compiles los repos de D4. Las autopruebas usan repos de juguete y un `podman` falso: un guion de shell que escribe una salida fija.
- No leas `oculto/`, `con_tests/`, `tests-f.sellado.diff` ni archivos `.sellado*`. Los guiones los leen al correr, y nunca imprimen una ruta, una línea ni un nombre de test.
- No imprimas una línea de `tarea.toml` con un filtro de nextest o con `pruebas =`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No escribas en `home-d4` desde una autoprueba: usá un `ROOT_HOME` temporal.
- No corras `armar_d4.py` real sobre `home-d4`: lo corre el orquestador.
- No dejes procesos en segundo plano.

## Las autopruebas

`python3 -I diagnostico_d4.py --autoprueba` cubre:
- la deriva sobre un repo de juguete con commits entre B y F^;
- cada clase dominante, con salidas fijas de cargo;
- que los mensajes sin código salgan tapados;
- que la salida no traiga una ruta del oculto;
- la reanudación.

`python3 -I armar_d4.py --autoprueba` suma:
- sin flags, el resultado es igual al de hoy;
- con `--lock-fechado` y un índice local de juguete, el lock elige la versión anterior a T;
- la regla de `time`;
- un `Cargo.toml` que cambia en B regenera el lock del lado;
- una config de cargo propia saca al par;
- con `--tope-lints`, los cuatro cmd llevan el tope, y sin el flag no lo llevan.

## Informe

Al terminar, escribí `mineria-d4/informe-d4-lock.md` con estas secciones:
1. **Autopruebas:** cuáles pasan.
2. **El nightly:** si estaba instalado, si lo instalaste, y si `--publish-time` funcionó sobre un árbol de juguete.
3. **Qué quedó sin probar,** con su motivo.
4. **Los fragmentos copiados,** con su origen.
5. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

El orquestador corre los guiones reales.
