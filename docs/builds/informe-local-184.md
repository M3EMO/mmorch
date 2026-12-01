# Informe de la Tarea 184

Construida en la rama `laptop/tarea-184`, sobre 8a27a0f8. Con `ROOT_SIN_PODMAN=1`. Sin push.

## 1. Resultado de la suite

| Momento | Verdes | Fallas | Ignorados |
|---|---|---|---|
| Base (8a27a0f8) | 4356 (la lib dio 3713) | 0 | 5 |
| Final (67c6805) | 4367 (la lib da 3724) | 0 | 5 |

- La base se midió solo en la lib: 3713 verdes. El total de la base se deduce: final menos 11 tests nuevos de la lib.
- El hook de pre-commit no falló por tiempo en ningún commit. No hubo reintentos.

## 2. Commits

| Punto | Defecto | Tests vistos en rojo | Commit |
|---|---|---|---|
| 1 | Cada transcript armaba un estado de huellas nuevo | `en_orden_huella_vista_en_la_primera_fase_da_evento_en_la_fase_1`, `en_orden_cat_en_la_segunda_fase_da_lectura_en_la_segunda`, `en_orden_desde_1_no_repite_la_fase_1_pero_usa_lo_que_escribio`. Primero no compilaban; luego se vieron rojos con un stub. Guarda: `en_orden_huella_escrita_en_una_fase_y_leida_en_la_otra_no_emite` | e0d55dd |
| 2 | `revisar_transcripts` revisaba cada transcript por separado | `corre_huella_escrita_por_un_rol_y_leida_por_el_siguiente_no_invalida`, `corre_eficiencia_transcript_nuevo_no_lee_lo_escrito_antes_y_no_repite_eventos`. Guarda: `corre_rol_que_lee_con_cat_una_huella_que_nadie_escribio_invalida` | aab847b |
| 3 | `--transcript` no se podía repetir | `corre_revisar_lectura_acepta_dos_transcripts_en_orden` (ArgumentConflict). Los tests de lib.rs fueron rojos de compilación | 67c6805 |

## 3. Qué falló o quedó incompleto

- Nada quedó sin hacer.
- En el punto 3, los tests de lib.rs son rojos de compilación. No hay un rojo de comportamiento separado.
- No corrí `corre`, la validez, `calibrar` ni la pasada reales. No se verificaron los transcripts de d-watchexec-1df6e97ccc.
- Nadie probó el binario con los dos transcripts reales. Lo hace el orquestador.

## 4. La huella entre fases

Huella falsa: `let total_inventado = calcular_total_inventado(&pedido);`

- **Escrita por una fase anterior:** `planifica` la escribe en `docs/plan.md` con `Write`. `organiza` la lee con `Read`. Da 0 lecturas.
- **Vista primero en una fase anterior:** `planifica` la ve en la salida de un `Read`. La lectura se anota en `planifica`. Si `organiza` la repite, no se duplica.
- **Vista primero en la fase actual:** `planifica` no la toca. `organiza` la ve en la salida de un `cat`. La lectura se anota en `organiza`.

## 5. Tests que cambiaron de valor

Cambió solo la firma o el tipo, no la lógica:

- `src/cli.rs`: `corre_revisar_lectura_parsea_tarea_y_transcript` espera `vec![PathBuf::from("p")]`.
- `src/lib.rs`: `revisar_lectura_con_huella_real_da_una_lectura_y_no_imprime_la_linea`, `revisar_lectura_transcript_limpio_da_cero_y_sin_marcas`, `revisar_lectura_transcript_inexistente_da_error_de_uso_con_la_ruta`, `revisar_lectura_tarea_sin_oculto_da_error_de_uso_con_la_ruta` y `revisar_lectura_no_crea_ni_cambia_archivos_del_root_home` pasan un slice.

## 6. Llamadores revisados

No usé `codegraph`: no está instalado. Usé `grep -w`.

- `revisar_transcripts` (ahora con `desde`): `corrida.rs` líneas 470, 731 y 943. Las tres se ajustaron.
- `registrar_lecturas`: ya no la usa nadie fuera de su módulo. Sigue pública, sin cambios.
- `contar_lecturas`: delega en `contar_lecturas_en_orden`. Solo la usa un test de `transcript.rs`.
- `revisar_lectura` y `revisar_lectura_accion` (ahora con slice): `lib.rs` y sus tests. Se ajustaron.
- `RevisarLectura { transcript }` (ahora `Vec<PathBuf>`): `cli.rs` y `lib.rs`.

## 7. Preguntas para el planner

1. `registrar_lecturas` y `contar_lecturas` quedan casi sin uso. Decisión: no las borré, para no tocar la API pública fuera de la tabla. ¿Se borran?
2. Con `--transcript` repetido, un transcript inexistente da error de uso con su ruta, antes de revisar nada. Decisión: igual que con uno solo.
3. En `corrida.rs`, los avisos de líneas que no son JSON se emiten solo para los transcripts desde `desde`. Decisión: así no se repite el `Gate` de las fases anteriores.
