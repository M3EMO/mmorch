# Informe de la Tarea 196 (builder local)

Base: Z12 `752794b`. Rama: `laptop/tarea-196`. Sin push. Cada parte la construyó un subagente Haiku; el organizador revisó el diff antes de cada commit.

## 1. Commits

| Parte | Commit | Qué |
|---|---|---|
| 1 | `e3bc5e1` | Un nombre que el builder introduce no es lectura (`transcript.rs`) |
| 2 | `e2efcc9` | La corrida guarda `<dir>/commit-inicial` (`corre/mod.rs`, `corre/corrida.rs`) |
| 3 | `4d0f314` | El informe reconoce el corte de la guarda (`guarda_config.rs`, `informe.rs`) |
| 5 | `57b30cb` | Imagen `root-builder:2` (Containerfile, guion, `contenedor.rs`, `colab_corre.rs`) |
| 4 | `72d7509` | Tests de reposición con git hostil (`corre/corrida.rs`) |
| 6 | `cd419e1` | Un fuente que no es UTF-8 no corta la lectura (`perfiles/rust.rs`) |
| informe | (este commit) | `docs/builds/informe-local-196.md` |

La Parte 5 se commiteó antes que la 4 y la 6 se hizo al final; el orden no importa porque no comparten archivos.
Reintento del hook: en la Parte 5 el primer `git commit` falló por `tests/red_builder.rs::con_nombre_puesto_y_sosten_muerto_recrea` (orden de llamadas de procesos, sin relación con el cambio). El reintento pasó sin tocar nada.

## 2. Rojo y verde

- **Parte 1** (19 tests `nombre_escrito_*`, 13 en rojo antes): rojos por el falso positivo buscado: `bash_con_redireccion_a_temporal`, `lectura_y_listado_posteriores_del_temporal`, `write_con_el_nombre_en_file_path`, heredoc a archivo (con y sin comillas en el delimitador), `echo`/`printf`/`tee`/`touch`/`mkdir`/`&>` introducen, `edit_introduce_el_nombre`, `huella_despues_de_introducir`, `en_orden_introducido_en_uno_y_leido_en_otro`, `caso_real_de_temporal_con_tres_nombres` (brief 12). Ya en verde con el código viejo, y fijados: `cat X 2>/dev/null`, `cat X > /tmp/copia`, `cat X > /tmp/X`, `cat X 2>&1`, `echo X >&2`, ruta bajo `oraculos/`, `ls` + `Write` (2 eventos). Después: 72 pasan en `transcript`; los 53 de Z12 pasan sin cambio.
- **Parte 2** (6 en rojo): `corre_reposicion_ignora_raiz_huerfana_del_builder`, `..._rechaza_commit_inicial_inexistente`, `..._rechaza_commit_inicial_que_no_es_hash`, `..._rechaza_commit_inicial_ilegible`, `..._sin_commit_inicial_usa_la_raiz_unica` (rojo por montaje), `corre_preparar_escribe_commit_inicial_completo`. Verde: 634 en `corre`.
- **Parte 3**: `informe_de_un_corte_de_la_guarda_dice_que_el_builder_cambio_la_configuracion`. **No corrí el rojo por separado** (lo escribí junto con el código). El test de corte de descarga existente sigue verde y fija la línea de hoy. 165 pasan en `informe`.
- **Parte 4**: `corre_reposicion_quita_enlace_claude_sin_tocar_el_destino` y `corre_reposicion_sin_permiso_de_escritura_deja_gate_de_lanzamiento`. Pasan de entrada (son de fijación): no hay defecto en `reponer_archivo` ni `quitar_entrada`. El segundo se salta si corre como root (`id -u`), porque root ignora 0o500. Limitación del primero: el destino se compara contra lo que escribe el ejecutor falso en la vuelta 1, no contra una foto posterior a esa vuelta.
- **Parte 5**: sin test nuevo. Los tests de `contenedor.rs` se actualizaron al literal `root-builder:2`.
- **Parte 6**: `rust_fuente_que_no_es_utf8_no_corta_la_lectura` y `rust_lectura_de_repo_rust_de_calibracion_no_cambia`. El rojo del primero lo da el test viejo, que fijaba el defecto (ver sección 6). Verde: 42 en `rust_`.

## 3. Llamadores revisados

No hay `codegraph` en el entorno: se usó `grep -w` en todo el repo.
- `buscar_en` (privada) se partió en `buscar_ruta` y `nombre_de_llamada`; `nombre_en_texto` pasó a `nombres_en_texto`. Sin otros llamadores. `hallazgos` mantiene su firma.
- `commit_completo`: de privada a `pub(crate)`. Llamadores: `corrida.rs` y `escribir_commit_inicial` en `mod.rs`.
- `reponer_configuracion(repo)` y `commit_inicial(repo)`: sin cambio de firma. Nuevas: `verificar_commit`, `commit_raiz_unica`, `escribir_commit_inicial`, `ARCHIVO_COMMIT_INICIAL`.
- `IMAGEN_BUILDER` de `colab_corre.rs` se borró; ahora `use crate::corre::contenedor::IMAGEN_BUILDER` (mismos usos).
- Nuevo `PREFIJO_MOTIVO_GUARDA` (pub) en `guarda_config.rs`; lo usan `motivo` e `informe.rs`.
- Test de otro archivo editado: ninguno. En `ejecutor.rs:1047` queda un literal `"root-builder:1"` en un test (no lee la constante, no falla).

## 4. La regla de escritura en `Bash`

Reconoce:
- Redirecciones a archivo `>`, `>>`, `>|`, `&>`, `&>>`, con o sin prefijo de fd (`2> f`). Ej.: `echo hola > /tmp/X.md`.
- Argumentos de `tee`, `touch`, `mkdir` (sin opciones `-`), aun sin redirección. Ej.: `tee /tmp/X.md`.
- Argumentos de `echo` y `printf` solo si el segmento redirige a archivo. Ej.: `echo X.md > /tmp/f`.
- Cuerpo de heredoc `<<` y `<<-` (delimitador con comillas simples o dobles) si su segmento redirige a archivo. Ej.: `cat > /tmp/notas <<EOF`.
- Separadores: salto de línea, `;`, `|`, `||`, `&&`, `&`. Respeta comillas.

No es escritura (el nombre cuenta como hoy): `/dev/null` (`cat X 2>/dev/null`), duplicados de fd (`2>&1`, `>&2`, `>&-`), `<` y `<<<`, y un nombre en otra posición (`cat X > /tmp/copia`, `cat X > /tmp/X`).

Fuera de alcance (escriben sin que el parser lo vea, por lo que un nombre ahí da evento): `cp`, `mv`, `sed -i`, `dd of=`, `curl -o`, `ln`, `install`, `tar -x`, `sudo tee`, `env X=1 echo` (solo mira la primera palabra), `$(...)`, backticks y process substitution. Dentro de una misma llamada se evalúa primero lo no escrito, así `cat X > /tmp/X` marca.

## 5. Suite

`tools/test-seguro.sh` con `ROOT_SIN_PODMAN=1`: **4683 pasados, 0 fallidos**. `cargo fmt --check` y `cargo clippy --all-targets -- -D warnings` limpios (los corre el hook en cada commit). Ningún esquema cambió: `docs/interfaces.md` no se tocó y no hizo falta regenerarlo.

## 6. Qué quedó sin probar

- **Imagen `root-builder:2`**: no se construyó (lo hace el orquestador). `rustup component add rustfmt clippy` va antes de `USER builder`, o sea como root: queda por ver al construir que el toolchain quede legible para `builder`.
- Tests con podman (`tests/builder_real.rs`): saltados por `ROOT_SIN_PODMAN=1`. Su comentario de cabecera y `docs/interfaces.md:85` todavía dicen `root-builder:1`; ninguno está en la tabla de archivos.
- Parte 4, test 2, no corre como root (se salta con aviso). Esta tarea se construye como `builder`, así que corre ahí.
- Parte 3: rojo no corrido por separado.
- Parte 6: el test viejo `rust_archivo_ilegible_da_sin_veredicto_y_no_puntaje` fijaba el defecto (un `.rs` con bytes inválidos daba sin veredicto). Lo reemplacé; es un test del mismo archivo de la tabla. Invariante de huellas: no se subió `version_de_sondas`; el test sobre `repo-rust` fija que la lectura da las mismas líneas que `read_to_string`. No corrí `r00t oraculo capas` sobre un bootstrap real de D5 (sin acceso a esos repos).
- La regla de nombres no se probó contra transcripts reales de B3 (prohibido leerlos); solo contra la forma sintética del brief.

## 7. Preguntas para el planner

1. Un nombre que aparece a la vez en lectura y en texto escrito dentro de la misma llamada (`cat X > /tmp/X`): el brief no lo dice. Decisión: cuenta como lectura (se evalúa antes lo no escrito).
2. Una redirección a archivo que no es `/dev/null` pero escribe a otro dispositivo (`> /dev/stderr`) cuenta como escritura de archivo. Decisión: sí, sin caso especial.
3. `commit-inicial` con contenido que no es un hash de 40 o 64 hex es `ErrorCorre::Git`. El brief no pedía esta validación; la sumé para que un contenido tipo `--exec=...` no llegue a git como opción.
4. Vale la pena que una Tarea futura reconozca `cp`, `mv` y `sed -i` como escritura (ver sección 4): hoy dan falsos positivos de `nombre` solo si el nombre aparece en ellos. No lo decidí.
