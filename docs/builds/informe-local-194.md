# Informe de la Tarea 194: el inyector de D5

Base: 1c9c161 (Z10, con la Tarea 193). Rama `laptop/tarea-194`. Sin push. `ROOT_SIN_PODMAN=1` en todo.

## 1. Commits

| Commit | Parte |
|---|---|
| 3fd53f8 | Parte 1: el defecto `LiteralCambiado` (`src/oracle/calibra/inyectar.rs`) |
| 2a06b81 | Parte 2: `r00t oraculo inyectar` (`src/cli.rs`, `src/lib.rs`, `src/oracle/mod.rs`, `tests/oraculo_inyectar.rs`) |
| (este) | Informe |

El hook pasó al primer intento en las partes 1 y 2. En el commit del informe falló un test de `tests/red_builder.rs` (1 de 25, sin nombre capturado, solo ese): se reintentó el commit una vez y pasó. No se tocó código.

## 2. Rojo y verde

**Parte 1.** Con un stub que devolvía `Ok(None)`, fallaron 7 tests: `literal_entero_de_una_linea_agregada_cambia`, `literal_cero_pasa_a_uno`, `literal_con_sufijo_conserva_el_sufijo`, `literal_cadena_de_formato_pierde_su_separador`, `literal_llaves_dobles_son_literales_fuera_de_placeholder`, `literal_entero_gana_a_la_cadena_en_la_misma_linea`, `literal_misma_semilla_misma_edicion`. Los demás tests nuevos son negativos (`None`) o de dimensión, ítem e identidad, y pasan con el stub. Verde: 123 de 123 en `oracle::calibra::inyectar::`.
Los tests viejos de `calibra.rs` y de `calibra/` no se editaron.

**Parte 2.** Con el subcomando en `NoImplementado`, fallaron 6 tests de `tests/oraculo_inyectar.rs` (salían con 3): `literal_inyecta_en_la_linea_cambiada_y_imprime_el_json`, `comportamiento_invierte_la_condicion_de_la_linea_cambiada`, `sin_cambio_imprime_null_y_no_toca_la_copia`, `el_json_trae_exactamente_los_campos_con_sus_tipos`, `inicial_inexistente_sale_con_2_y_no_toca_la_copia`, `copia_inexistente_sale_con_2`. `defecto_desconocido_sale_con_2` pasó de entrada porque clap rechaza el valor. Los 2 tests de parseo de `cli.rs` se escribieron junto con el enum y no tuvieron fase roja propia. Verde: 7 de 7 en `oraculo_inyectar`, 47 de 47 en `cli::`, 12 de 12 en `interfaces`.

## 3. Llamadores revisados

No cambió ninguna firma existente. `inyectar_con`, `Contexto` y `rangos_cambiados` se llaman sin cambios. Las funciones nuevas son `literal_cambiado` (privada) y `oraculo_inyectar` (privada). `docs/interfaces.md` no necesitó regenerarse: el test `interfaces` pasa sin tocarlo.

## 4. Matches sobre `Defecto` con brazo nuevo

Todos en `src/oracle/calibra/inyectar.rs`, en las líneas de la base: `dimension` (56), `item` (74), `Inyeccion::identidad` (180, `LiteralCambiado` se suma al brazo de `ComportamientoRoto`), `inyectar_con` (270) y la guarda de `en_cambio` (308). Ningún `match` sobre `Defecto` fuera de `inyectar.rs` pidió brazo: no hubo freno.
En `lib.rs` hay un `match` sobre `OraculoAccion` con un brazo `unreachable!` para `Inyectar` (el `if let` del inicio de `ejecutar` lo atiende antes). El de `cli.rs` (`ruta`) tiene su brazo.

## 5. Suite

`tools/test-seguro.sh` sale con 0: 4626 tests ok, 0 fallan, 5 ignorados. 138 líneas `SALTEADO por ROOT_SIN_PODMAN=1`. Ninguna huella de calibración cambió.

## 6. Qué quedó sin probar

- Una cadena que cruza líneas: `literal_cambiado` salta las líneas que empiezan o terminan dentro de una. Tiene la guarda pero no un test propio.
- Un entero en el máximo de su sufijo (`255u8` pasa a `256u8`): no compila. El inyector no conoce los tipos y no lo evita.
- Un `r00t` real sobre un repo de D5: solo se probó con el fixture `repo-rust`.
- El camino `saltar_sin_podman`: ningún test nuevo necesita podman.

## 7. Preguntas para el planner

1. **`defecto` en el JSON.** El brief no dice qué valor lleva. Decisión: el nombre de la variante (`"ComportamientoRoto"`, `"LiteralCambiado"`), no el valor de `--defecto`. Si D5 prefiere `"literal"`, es un cambio de una línea en `oraculo_inyectar`.
2. **`mod cambios` en `src/oracle/mod.rs`.** `cambios` era privado en `oracle` y `lib.rs` no podía llamarlo. La tabla de archivos solo permite la visibilidad de `rangos_cambiados`, que ya era `pub(crate)`. Decisión: pasar `mod cambios;` a `pub(crate) mod cambios;`, un cambio de una palabra. Es la alternativa mínima a una función puente en `oracle`.
3. **`tests/oraculo_inyectar.rs`.** Los tests del comando están en un archivo nuevo que la tabla no nombra, y no en `cli.rs` o `lib.rs`. Decisión: archivo nuevo, porque los tests de integración corren el binario.
4. **`$ROOT_HOME`.** `ejecutar` valida `ROOT_HOME` antes de todo. Para que el comando no lo lea, `oraculo inyectar` se atiende antes de esa validación. Decisión: un `ROOT_HOME` malo no frena a este comando.
5. **Error de E/S.** No hay un `Error` de E/S que salga con 2. Decisión: los errores de E/S y los directorios inexistentes salen como `Error::Uso`, con código 2.
6. **«Primer entero» de la línea.** Decisión: el primer entero válido. Un float, un `0x..` o un sufijo que no es de entero se saltan y se busca el siguiente.
