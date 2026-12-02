# Informe de la Tarea 185b

Arregla el defecto HIGH visto al verificar la 185. Base: `laptop/cadena-185` (8d56b195). Rama: `laptop/tarea-185b`.
Solo toca `tools/colab/corre-runtime.py`, `src/colab_corre.rs` y este informe. Cada punto lo construyó un subagente Haiku con el test en rojo primero. `ROOT_SIN_PODMAN=1` en todo el trabajo.

## Commits

| Punto | Commit | Qué hace |
|---|---|---|
| 1 | aab4424 | `git` del diff corre con un `GIT_DIR` temporal propio. No lee config, hooks ni attributes del repo del builder |
| 2 | 3e58e61 | Topes: `.stderr` a 1 MiB, diff omitido sobre 50 MiB, `.stderr` nuevo por (tamaño, mtime) |
| 3 | 27076fe | `id_de_carpeta_valido` rechaza NUL. `copiar_privado` abre con `O_NOFOLLOW` |

## Tests vistos en rojo

Punto 1 (antes de tocar el guion):
- `corre_runtime_diff_no_ejecuta_fsmonitor_del_repo`: el testigo existía.
- `corre_runtime_diff_no_ejecuta_filter_clean_del_repo`: el testigo existía.
- `corre_runtime_diff_no_ejecuta_diff_external_del_repo`: el testigo existía.
- Pasaron en verde desde el principio y quedan como guardas: `corre_runtime_filtro_no_definido_no_ejecuta_nada_y_el_diff_sale_igual`, `corre_runtime_diff_de_repo_normal_trae_los_archivos_esperados`, `corre_runtime_head_simbolico_no_arma_diff`, `corre_runtime_git_que_es_archivo_no_arma_diff` y el ya existente `corre_runtime_armar_el_diff_no_cambia_el_repo`. Los dos de HEAD simbólico y `.git` como archivo pasaban por accidente con el guion viejo, no por una verificación.

Punto 2: cuatro en rojo (4 FAILED, 52 ok):
- `corre_runtime_registro_de_2_mib_entra_truncado_con_su_tamano`
- `corre_runtime_registro_reescrito_con_el_mismo_nombre_entra`
- `corre_runtime_registro_con_mismo_tamano_y_otro_mtime_entra`
- `corre_runtime_diff_de_mas_de_50_mib_no_entra_y_la_meta_lo_anota`

Punto 3: tres en rojo (3 FAILED, 127 ok):
- `id_de_carpeta_valido_rechaza_nul`
- `importar_corre_id_con_nul_da_uso_y_no_escribe_nada`
- `copiar_privado_no_escribe_a_traves_de_un_enlace_simbolico`

## Suite

`ROOT_SIN_PODMAN=1 cargo test`: 3760 ok, 2 fallan, 1 ignorado. Los dos que fallan son `mcp::tests::mcp_unit_humano_por_mcp_lleva_origen_mcp` y `mcp::tests::mcp_unit_plan_aprobado_por_mcp_lleva_origen_mcp`. Fallan igual en la base 8d56b19, así que no vienen de esta tarea. `cargo test --lib colab_corre`: 130 ok. `cargo fmt` y `cargo clippy --all-targets` limpios. Ningún test de esta tarea necesita podman; la suite con podman la corre el orquestador al mezclar.
Ningún test de tiempo falló en el hook: no hizo falta reintentar ningún commit.

## Preguntas para el planner

1. **Prefijo de un secreto en el corte de 1 MiB.** El tope se aplica antes de `ocultar()`. Si una clave cae justo en el byte 1 MiB, queda un prefijo parcial en la vuelta. Decisión: lo dejé como pide el brief ("leer como máximo 1 MiB"). Mitigarlo exige leer un poco más, ocultar y recién cortar. ¿Se hace?
2. **`.git/info/exclude` del builder ya no se respeta** en el diff, porque `info/` no se copia (punto 1.3). Los `.gitignore` del árbol sí. Decisión: seguir el brief al pie de la letra. Un archivo que solo estaba en `info/exclude` ahora entra al diff.
3. **El diff pasa por un archivo temporal** (hasta que se mide) en vez de la memoria. Hace falta espacio en el `TMP` del runtime. Decisión: así se evita cargar un diff enorme en memoria. Git puede escribir más de 50 MiB al temporal antes de medirlo; el plazo de 60 s de git lo acota.
4. **`O_NOFOLLOW` sin `libc`.** `libc` no es dependencia directa y el brief no me deja tocar `Cargo.toml`. Decisión: constante local por `cfg` (Linux x86 `0o400000`, Linux arm/aarch64 `0o100000`, macOS `0x0100`) y `compile_error!` en otros sistemas. Si se prefiere `libc` como dependencia, es otra tarea.
5. **`set_permissions` de `copiar_privado` pasó a ir por el descriptor** (fchmod) para que tampoco siga un enlace que aparezca después del `open`. Es un detalle de implementación del 3.2.
6. **Dos tests de `mcp` fallan en la base.** Ver arriba. No los toqué (fuera de la tabla).
