# Informe de la Tarea 192

## 1. Commits

| Parte | Commit | Archivos |
|---|---|---|
| 1. R4: pedido que cargo-mutants no corre | `b9f6e06` | `src/oracle/mutacion.rs` |
| 2. R5: mutantes de cuerpo de función | `05f02c3` | `src/oracle/mutacion.rs` |
| 3. D: suspensión del host en Eficiencia | `0606656` | `src/oracle/eficiencia.rs` |
| Informe | (este commit) | `docs/builds/informe-local-192.md` |

Los hooks de pre-commit pasaron a la primera: no hubo reintento por tests de tiempo. No cambió ningún esquema, así que `docs/interfaces.md` queda igual. Ninguna huella de calibración cambió y no se tocó `version_de_sondas`.

## 2. El diagnóstico de R4

Causa: la 3. cargo-mutants no corrió el mutante pedido por una razón propia.

- Pedido: `src/offset/local/unix.rs:108:5: replace fallback_timezone -> Option<TimeZone> with Some(Default::default())`.
- Más parecido en el reporte: `src/offset/local/unix.rs:108:5: replace fallback_timezone -> Option<TimeZone> with None`.
- Causa 1 descartada: el listado trae los dos nombres, exactos y sin duplicados (4770 nombres únicos). El nombre pedido es idéntico al del listado.
- Causa 2 descartada: la regex de `filtro_de` (escapada como `escapar_regex`) calza solo con ese nombre entre los 4770 del listado. El `-F` hace ida y vuelta con `pedidos_del_comando`.
- Causa 3 por descarte: el reporte trae 27 mutantes y `total_mutants` = 27, así que no está truncado. El pedido no está entre ellos. No se encontró por qué cargo-mutants lo omite.

Arreglo: `parsear_outcomes` ya no deja sin veredicto a todo Pruebas. Los pedidos que faltan van al final de `fuera_de_la_muestra` y el resto se mide. Si faltan todos los pedidos, queda el sin veredicto de hoy (no hay nada que medir). `mutantes_muertos` sigue la misma regla. La rama con muestra de base (`mezclar_con_base`) saca esos faltantes de la muestra mezclada.

Genre del mutante de cuerpo (R5), confirmado con los fixtures: `FnValue`.

## 3. Rojo y verde

| Test | Rojo | Verde |
|---|---|---|
| `mutacion_chrono_pedido_que_cargo_mutants_no_corre_va_fuera_de_la_muestra` | sin veredicto, `valor` None | sí |
| `mutacion_chrono_filtro_del_pedido_hace_ida_y_vuelta` | ya pasaba (descarta la causa 2) | sí |
| `mutacion_pedido_que_falta_en_el_reporte_va_fuera_de_la_muestra` (renombrado) | cambió el contrato | sí |
| `mutantes_muertos_no_devuelve_lo_que_no_estaba_en_la_muestra` (editado) | cambió el contrato | sí |
| `mutacion_con_muestra_de_base_pedido_que_falta_va_fuera_de_la_muestra` (renombrado) | cambió el contrato | sí |
| `mutacion_cuerpo_toml_entra_con_una_linea_de_su_span` | rojo | sí |
| `mutacion_cuerpo_toml_toma_la_primera_linea_cambiada_del_span` | rojo | sí |
| `mutacion_cuerpo_clap_usa_el_span_largo_con_fin_inclusivo` | rojo | sí |
| `mutacion_cuerpo_integracion_da_hallazgo_en_la_linea_cambiada` | rojo | sí |
| `mutacion_cuerpo_toml_fuera_del_span_o_de_otro_archivo_no_entra`, `..._no_suma_mutantes_si_hay_mutante_por_linea_...`, sin `span.end`, sin cuerpo que cubra la línea | pasaban con el esqueleto (son negativos) | sí |
| `salto_de_cinco_segundos_descarta_con_su_aviso` | rojo | sí |
| `cuatro_corridas_validas_de_diez_dejan_el_tiempo_sin_valor_por_suspension` | rojo | sí |
| `cinco_corridas_validas_de_diez_se_miden` | rojo | sí |
| `compilacion_de_caso_con_su_unica_corrida_descartada_queda_sin_valor` | rojo | sí |
| `medicion_con_todas_las_series_suspendidas_da_cuatro_sin_valor` | rojo | sí |
| `uptime_ilegible_no_descarta_y_avisa_una_sola_vez` | rojo | sí |
| `corrida_sin_salto_entra_a_la_serie`, `salto_de_medio_segundo_no_descarta`, `parsear_uptime_toma_el_primer_campo` | pasaban con el esqueleto (negativos) | sí |

Tests de otros archivos editados: ninguno. Los tres tests de `mutacion.rs` editados leían el contrato que esta tarea cambia.

## 4. Llamadores revisados

No hay `codegraph` en este entorno: se usó `grep -w` en todo el repo.

- `primer_faltante`: reemplazado por `faltantes` y `faltan_todos`. Sus únicos dos usos estaban en `parsear_outcomes` y `mutantes_muertos`, ambos actualizados.
- `leer_listado`: reemplazado por `leer_listado_completo`. Su único uso era `medir_mutantes`.
- Las firmas públicas no cambiaron: `parsear_outcomes`, `mutantes_muertos`, `sonda_mutacion*`, `medir` y `medir_con_alcance`.
- Nuevo en `eficiencia.rs`: trait `Relojes`, con una implementación real y una falsa en los tests. `con_relojes` existe solo bajo `cfg(test)`. Producción usa siempre los relojes reales.

## 5. Suite

`tools/test-seguro.sh` con `ROOT_SIN_PODMAN=1`: salida 0, 44 binarios de test, 4774 tests pasados y 0 fallidos.

## 6. Qué quedó sin probar

- Con cargo-mutants real no se probó nada, por orden del brief. Queda para `validar` sobre chrono, toml y tracing-5cd4.
- Los tests que necesitan podman quedan para el orquestador.
- Se desconoce por qué cargo-mutants omite el mutante de chrono (causa 3).
- El fixture de chrono trae solo el reporte (`outcomes-1.json`). Los pedidos reales no están en la evidencia, así que el test usa 5 pedidos reconstruidos que incluyen el faltante real.
- `tracing-5cd4b57142` no tiene mutante de cuerpo en el listado (Sección 0). La Parte 2 no lo cubre.
- La suspensión real del host no se probó: solo con relojes falsos.

## 7. Preguntas para el planner

1. **Aviso de los faltantes.** `mod.rs:1641` arma el aviso con `aviso_de_mas(&fuera_de_la_muestra)`: "cargo-mutants corrió N mutantes que no estaban en la muestra". Ahora el vector también trae los pedidos que no corrieron. En chrono el aviso diría 24 en vez de 23, y el texto "corrió" no es exacto para ellos. Decisión: seguí el brief (van a `fuera_de_la_muestra`) y dejé el texto tal cual, porque `mod.rs` está fuera de la tabla. Una solución limpia sería un campo `sin_correr` y su propio aviso en `mod.rs`.
2. **Eficiencia sin veredicto por suspensión total.** Memoria y tamaño no dependen del reloj, pero el brief pide Eficiencia sin veredicto con el motivo. Decisión: "todas las series" son las de tiempo de tests y de compilación (con el ancla en el caso). Si todas dan "el host se suspendió", las cuatro medidas quedan sin valor. Si solo algunas fallan, memoria y tamaño se conservan.
3. **Corrida descartada y carga.** Una corrida descartada por suspensión no se evalúa para carga ajena, porque su CPU propia contra el reloj da una carga espuria. Decisión: no suma motivo de carga ni actualiza la mayor carga vista.
4. **Mutante de cuerpo con el `span` del mutante.** Se usó el `span` del mutante (en toml, 18 a 21), no el de la función (17 a 22). Un cambio solo en la firma (línea 17) no entra, como pide el brief ("el `span` cubre una línea cambiada").
5. **Invariante del revisor de la Tarea 193.** El revisor lee la línea del hallazgo. El hallazgo de un mutante de cuerpo vivo ahora sale en la línea cambiada, no en la de la firma. Decisión: lo pide el brief. Conviene revisar que el cálculo "la mutación alcanza" de la 193 siga igual cuando se mezclen ambas tareas.
