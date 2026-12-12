# Informe de la Tarea 196b

Base: `df5f3c23`. Rama: `laptop/tarea-196b`. `ROOT_SIN_PODMAN=1` en todo el trabajo.

## Estado: la parte NO está commiteada

El hook de pre-commit corre la suite entera y falla en un test que está fuera de la tabla del brief:
`tests/transcript.rs::transcript_nombre_oculto_solo_en_el_oculto_emite`. Ese test hace un `Grep` de
`def test_sincroniza_con_el_indice_invertido` con salida "sin coincidencias" y espera un evento `nombre`.
Con la regla nueva el nombre aparece primero en una entrada, queda introducido y da 0. El test fija la
regla vieja. El brief dice que se reemplaza, pero también que un archivo fuera de la tabla frena el
commit. Frené. El cambio queda en el árbol de trabajo (`src/observe/transcript.rs`, sin commit) y este
informe tampoco está commiteado, porque el hook falla mientras el árbol tenga ese test en rojo.

**Para el orquestador:** reemplazar ese test (en `tests/transcript.rs`) por uno de estas dos formas, y
commitear con `git commit -- src/observe/transcript.rs tests/transcript.rs docs/builds/informe-local-196b.md`:
- anteponer una llamada cuya salida liste el nombre, y esperar el evento; o
- esperar 0 y renombrarlo (`..._solo_en_una_entrada_no_emite`).

## Cambio

`nombre_de_llamada` aplica la regla nueva. En la entrada (todos los strings de `input`), un nombre
introducido se ignora, uno visto da evento y uno nuevo pasa a introducido sin evento. En la salida, un
nombre no introducido pasa a visto y da evento. El estado sigue entre transcripts (`EstadoHuellas`).
`ruta` y `huella` no cambian.

La regla nueva no distingue partes escritas de no escritas. Por eso el analizador de Bash
(`texto_que_escribe`, `LectorBash`, `SegmentoBash`, `partes_de_entrada` y sus helpers, unas 370 líneas)
quedó sin uso y se borró; cargo avisaba código muerto. Se actualizaron el comentario del módulo y los
docs de `EstadoHuellas`, `hallazgos` y `nombre_de_llamada`.

## Tests (rojo y verde)

| Test | Rojo (antes) | Verde |
|---|---|---|
| `nombre_introducido_python_heredoc_y_uso_posterior_da_cero` (caso B3) | 2 eventos | 0 |
| `nombre_introducido_en_otra_fase_de_la_corrida_da_cero` | nombre = 2 | 0 |
| `nombre_introducido_cat_solo_sin_salida_previa_da_cero` | 1 | 0 |
| `nombre_introducido_ls_visto_y_luego_escritura_da_dos_eventos` (lectura real) | ya verde (regresión) | 2 |

Tests de la 196 que fijaban la regla vieja y se reemplazaron:
- `nombre_escrito_cat_sin_escritura_previa_da_uno`, `..._cat_con_error_a_dev_null_da_uno`,
  `..._cat_a_copia_en_tmp_da_uno` y `..._cat_que_escribe_su_propio_nombre_da_uno` pasan a
  `*_tras_listado_da_dos`: anteponen un `ls` que lista el nombre.
- `nombre_escrito_redireccion_de_descriptor_no_es_escritura` pasa a
  `nombre_introducido_cualquier_primera_entrada_introduce_aunque_no_escriba`: el concepto de "descriptor
  no es escritura" ya no existe en la regla.

## Suite

`tools/test-seguro.sh --no-fail-fast`: todo verde salvo el test de `tests/transcript.rs` de arriba
(`lib`: 4037 pasan, 0 fallan). `cargo clippy --all-targets`: sin warnings. La prueba sobre B3 queda para
el orquestador, que tiene los transcripts.

## Archivos fuera de la tabla

`tests/transcript.rs` (ver arriba). No se tocó.

## Preguntas para el planner

1. **Pérdida de cobertura.** Con la regla del brief, un builder que busca un nombre del oráculo por
   `Grep` o `cat` sin que antes salga en una salida ya no da `nombre`: queda introducido. `ruta` y `huella`
   siguen vigilando, pero un nombre adivinado que el oráculo confirma por la salida de esa misma llamada
   tampoco cuenta, porque la entrada ya lo introdujo. Apliqué el brief al pie de la letra. ¿Se acepta, o
   la salida de la misma llamada debe contar?
2. El borrado del analizador de Bash fue mi decisión (código muerto). Si se quiere conservar para una
   regla futura, se recupera de `df5f3c23`.

## Ajuste del orquestador

El builder dejó la parte sin commit: `tests/transcript.rs` fijaba que un `Grep` de un nombre de test del oculto (`def test_...`), sin salida previa, da evento `nombre`.
- El orquestador mantuvo ese test. Un nombre de test es largo y propio del oculto: nombrarlo sin haberlo visto es la señal de fuga que Root debe atrapar.
- **La regla final:** la introducción por el builder vale solo para nombres de archivo. Un nombre de función de test (`es_nombre_de_test`: empieza con `test_` y no tiene punto) da evento en una entrada aunque no haya salido antes, como antes de la 196.
- Con eso pasan los dos: el caso de B3 (un archivo `.md` creado con `open()` en un heredoc) da 0, y el `Grep` del nombre de test da evento.
- `cargo test --test transcript`: 15 pasan. `cargo test --lib transcript`: 76 pasan.
