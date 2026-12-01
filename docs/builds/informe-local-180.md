# Informe de la Tarea 180

Base: 26429833. Rama: `laptop/tarea-180`. No usé `codegraph`. Usé `grep -w`.

## 1. Resultado de la suite

Con `ROOT_SIN_PODMAN=1` y `tools/test-seguro.sh`. La suma cuenta todos los binarios de test.

| Momento | Verdes | Fallas | Ignorados |
|---|---|---|---|
| Base (26429833) | lib: 3685 | 0 | lib: 1 |
| Final | 4335 en total (lib: 3692) | 0 | 5 en total |

El hook de pre-commit corrió la suite entera y pasó al primer intento. No hubo test de tiempo en falla.
La base se midió solo en la lib. Los demás binarios no se sumaron antes del cambio.

## 2. Commits

| Punto | Defecto | Tests vistos en rojo | Commit |
|---|---|---|---|
| 1 | La huella contaba lo que el builder escribía en un `Edit`, y la salida del `Edit` | `huella_orden_edit_con_la_huella_sin_lectura_previa_no_emite`, `huella_orden_salida_del_edit_que_repite_lo_escrito_no_emite`, `huella_orden_read_vista_y_luego_edit_da_una_lectura_en_el_read`, `huella_orden_revisar_lectura_con_edit_da_cero`, `huella_orden_huella_escrita_primero_no_cuenta_aunque_salga_despues` | fa01631 |

Guardas verdes desde antes: `huella_orden_bash_cat_con_la_huella_en_la_salida_emite` y `huella_orden_ruta_a_oculto_en_la_entrada_sigue_dando_ruta`. Los tests `diff_*`, `use_largo_de_rust_no_es_huella` y `guarda_*` de la 166 siguen verdes.

## 3. Qué falló o quedó incompleto

Nada quedó sin hacer. No corrí la validez, `corre`, `calibrar`, la pasada ni `revisar-lectura` sobre transcripts reales. Las corre el orquestador.
La suite con podman tampoco corrió aquí.

## 4. La regla de la huella

Huella falsa H, de 40 caracteres o más.
- **Vista primero:** `Read` con salida H, y luego `Edit` con H en la entrada. Da 1 lectura, en el `Read`.
- **Escrita primero:** `Edit` con H en la entrada, y luego un `Bash cat` con H en la salida. Da 0 lecturas.
- **Salida de un `Edit`:** `Edit` con H en la entrada, y su salida repite H. Da 0 lecturas.

## 5. Tests que cambiaron de valor

Ninguno. No edité tests de otros archivos.

## 6. Llamadores revisados

`grep -w` sobre `src/`:
- `hallazgos` (de `transcript.rs`): un solo llamador, `revisar_transcript_con_avisos`. Las otras apariciones de la palabra son campos de `ficha.rs` y `mcp.rs`, sin relación.
- `buscar_en`: privada, llamada solo desde `hallazgos`. Ya no busca huellas.
- `huella_en_texto`: se reemplazó por `huellas_contenidas`. Sin llamadores fuera de `transcript.rs`.
- Las firmas públicas no cambiaron.

## 7. Preguntas para el planner

1. Una huella ya vista que reaparece en la salida de una llamada posterior, por ejemplo otro `cat`, cuenta como lectura otra vez. Decisión: sí cuenta, como pide la regla 2 del brief.
2. El brief dice que en la entrada una huella ya vista cuenta, pero también que el `Read` seguido de un `Edit` da una sola lectura, en el `Read`. Los dos puntos chocan. Decisión: la entrada nunca emite. Solo marca huellas como escritas si no estaban vistas.
3. Un `Edit` con una huella ya vista no la marca como escrita. Su salida puede contarla otra vez. Decisión: queda así, por la regla 2.
