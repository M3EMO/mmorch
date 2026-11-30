# Informe de la Tarea 178

Rama `laptop/tarea-178`, base c1fe606. Todo con `ROOT_SIN_PODMAN=1`. Este trabajo corrió en una laptop, no en Colab. No usé `codegraph`: busqué los llamadores con `grep -w`.

## 1. Resultado de la suite

| Momento | Verdes | Fallas | Ignorados |
|---|---|---|---|
| Base c1fe606 | 4287 | 0 | 5 |
| Final | 4307 | 0 | 5 |

Comando: `tools/test-seguro.sh`, con la suma de todas las líneas `test result`. El hook corrió la suite entera en cada commit. Ningún test de tiempo falló. No reintenté ningún commit.
Ningún test nuevo usa podman. No hizo falta `saltar_sin_podman`.

## 2. Commits

| Punto | Defecto | Tests vistos en rojo | Commit |
|---|---|---|---|
| 1 | El paquete traía `tarea.toml` solo de las tareas pedidas. | `corre_paquete_trae_tarea_toml_de_todas_las_tareas`, `corre_paquete_no_pedida_no_trae_oculto_ni_bootstrap`, `corre_paquete_trae_oraculos_de_las_pedidas_y_solo_el_tarea_toml_de_las_demas`, `corre_paquete_frena_con_clave_sk_en_el_tarea_toml_de_una_no_pedida`. Guarda: `corre_paquete_no_pedida_sin_tarea_toml_no_trae_nada`. | 7ab552e |
| 2 | Nadie comparaba la calibración del paquete con la de la laptop. | `corre_empaquetado_devuelve_la_paridad_con_n_tareas_y_9_dimensiones`, `corre_paridad_sin_calibracion_json_es_igual`, `corre_paridad_sin_tarea_toml_usa_hash_vacio_y_no_falla`, `corre_paridad_falla_si_falta_un_tarea_toml_en_la_carpeta_de_trabajo`. Guardas: `corre_paridad_con_tres_tareas_es_igual_a_la_laptop_en_las_9_dimensiones`, `corre_paridad_tarea_con_cero_inyecciones_calibra_en_el_paquete_si_otra_tarea_tiene_un_defecto`. | 4b3bfeb |
| 3 | No había forma de anular una corrida completa del registro. | `importar_corre_despues_de_anular_entra_otra_completa_de_la_misma_tarea_y_pasada`, `anular_corre_deja_la_entrada_en_el_registro_con_motivo_y_hora`, `anular_corre_sin_corrida_completa_es_error_de_uso`, `anular_corre_dice_tarea_pasada_id_y_motivo`, `importar_corre_vuelta_anulada_con_el_mismo_sha_sigue_ya_estaba`, tres tests de clap en `cli.rs`. Guardas: `anular_corre_sin_motivo_es_error_de_uso`, los `importar_corre_*` de la 172 y la 173. | 9afd984 |

## 3. Qué falló o quedó incompleto

- **Punto 2, rojos que no hubo.** Los dos tests unitarios de paridad con 3 tareas ya pasaban antes de implementar. El punto 1 ya deja los `tarea.toml` en el paquete. Quedan como guardas. Lo que estaba en rojo era la función nueva `comparar_calibracion`.
- **Punto 2, el fallo del empaquetado no tiene test de punta a punta.** La prueba de "falta un `tarea.toml`" llama a `comparar_calibracion` sobre un paquete extraído. El empaquetado completo llama a esa misma función antes del tar. No lo probé armando un paquete roto.
- **Punto 3, sin probar a mano.** El brazo de `lib.rs` y la impresión de texto y JSON de `--anular` solo compilan. Ningún test los ejecuta. Un intento de correr el binario con un `ROOT_HOME` temporal fue bloqueado por permisos. No lo repetí.
- **Punto 3, `anulada` no toca `runs.jsonl`.** Como pide el brief, la fila de la corrida anulada queda. Esta tarea no cambia cómo la leen la calibración ni la pasada. Ver pregunta 2.
- **No corrí** la validez, `corre`, `calibrar`, la pasada ni la suite con podman.
- Un test de clap para `--pasada` o `--motivo` sin `--anular` no existe. Esas dos opciones exigen `--anular`, y eso va más allá del brief.

## 4. El paquete

| Tarea | Qué trae |
|---|---|
| Pedida | Su carpeta entera, como antes. |
| No pedida, con `tarea.toml` | Solo `oraculos/<tarea>/tarea.toml`. Nada de `bootstrap/`, `oculto/`, `contrato/` ni otra carpeta. |
| No pedida, sin `tarea.toml` | Nada. |
| Archivo suelto en `oraculos/` | Se ignora. |

Un `tarea.toml` de una tarea no pedida que sea enlace simbólico da error de uso. La revisión de secretos cubre estos archivos.
Antes del tar, la paridad compara `version_en` y `calibrada` por tarea pedida y dimensión. Falla con la tarea, la dimensión y el valor que difiere. La salida suma la línea `calibración igual a la de la laptop en N tareas y 9 dimensiones`. Con `--json` no imprime esa línea.

## 5. Tests que cambiaron de valor

- `corre_paquete_trae_oraculos_de_las_tareas_pedidas_y_de_ninguna_otra` pasó a llamarse `corre_paquete_trae_oraculos_de_las_pedidas_y_solo_el_tarea_toml_de_las_demas`. La tarea no pedida trae ahora su `tarea.toml`, y nada más.
- No edité ningún test de otro archivo. Los tests existentes de `cli.rs` sobre `colab importar` siguen verdes sin cambios.

## 6. Llamadores revisados

Busqué con `grep -w`.

| Firma cambiada | Llamadores |
|---|---|
| `empaquetar_corre_cli` ahora devuelve `(Resumen, ParidadCorre)` | `src/lib.rs`, `colab_empaquetar_corre`. Lo ajusté. |
| `empaquetar_corre` quedó con `#[cfg(test)]`, igual firma | Solo tests de `colab_corre.rs`. |
| `armar` ahora devuelve `(Resumen, ParidadCorre)` | Solo `empaquetar_corre_con_paridad`. |
| `EntradaRegistro` suma `anulacion` | Solo `colab_corre.rs`. El conteo de completas es el chequeo de `importar_corre_desde`, ya ajustado. |
| `ColabAccion::Importar` suma `anular`, `pasada` y `motivo` | `src/lib.rs`: el brazo de `--anular` y el de `--corre`. |

`docs/interfaces.md` cambió en tres filas: `empaquetar --corre`, y la fila nueva de `--anular`. `r00t esquema` no lista estas opciones.

## 7. Preguntas para el planner

1. **`--corre` sin valor.** El brief escribe `colab importar --corre --anular ...`. Hoy `--corre` lleva la ruta de la vuelta. Decisión: `--corre` acepta valor opcional, con un centinela NUL, y solo con `--anular`. Con una vuelta real y `--anular`, da error de uso. ¿Se prefiere `--anular` sin `--corre`?
2. **Efecto de `anulada` en la medición.** La fila de `runs.jsonl` de la corrida anulada sigue ahí, como pide el brief. Decisión: no cambié quién la lee. ¿La pasada y la calibración deben ignorarla?
3. **Hash de una tarea sin `tarea.toml`.** La paridad usa un hash vacío en los dos lados. Decisión: no falla. Esa tarea queda sin filas que cuenten, igual que en la laptop.
4. **Una vuelta con el sha de una corrida anulada.** Decisión: sigue dando "ya estaba". Para repetir hace falta otra vuelta con otro sha.
