# Informe local de la Tarea 195 (Partes 2 a 7)

Rama `laptop/tarea-195b`, sobre `laptop/tarea-195` (Z12 más la Parte 1). La Parte 1 la commiteó el orquestador y no se rehízo.

## 1. Commits

| Parte | Commit | Qué |
|---|---|---|
| 2 | 9ca53a2 | `--revisor-focos` (ruteo, general, cuatro) |
| 3 | 99342c5 | camino por cupo con archivos (`--revisor-cupo`, `--revisor-cupo-modelo`, `revisor_cupo.rs`) |
| 4 | e821c00 | `tools/revisor-cupo.sh` y `tests/revisor_cupo_sh.rs` |
| 5 | 56606e3 | `SaltadoPorFallo` y dos casos nuevos de `pasa = false`; `docs/interfaces.md` regenerado (solo la variante) |
| 6 | f13f8d2 | citas cortas de una línea cambiada |
| 7 | 0ed0ceb | `--calibrar-revisor` exige un revisor |

Cada parte la construyó un subagente Haiku con el test en rojo primero. Yo revisé cada diff. Todos los commits pasaron el hook sin reintentos.

Fuera de la tabla, con la autorización del orquestador: una línea por literal de `OpcionesOraculo` en `src/oracle/calibra/defectos.rs`, `tests/descarga.rs`, `tests/ficha.rs`, `tests/oraculo.rs` y `tests/oraculo_home.rs` (campos `revisor_focos` y `revisor_cupo`). `src/oracle/calibra.rs` no necesitó cambio. Tests de otros archivos tocados: ninguno más que los de `src/cli.rs` y `revisor.rs` (ver Rojo y verde).

## 2. Rojo y verde

Rojo en las partes con código nuevo: `cargo test --lib` no compilaba (faltaban tipos, variantes o campos); en las partes 6 y 7 falló el test de comportamiento nuevo.

- **P2** revisor.rs: `huella_con_ruteo_no_cambia_ni_un_byte`, `huellas_de_general_cuatro_y_ruteo_son_distintas`, `focos_general_un_trozo_alto_pide_una_llamada`, `focos_cuatro_un_trozo_medio_pide_cuatro_llamadas` y dos de ruteo. cli.rs: focos parsea con `--solo-revisor`, sin él clap lo rechaza, default `ruteo`. mod.rs: `solo_revisor_con_focos_cuenta_las_llamadas_del_modelo`. Verde.
- **P3** revisor_cupo.rs (5), mod.rs (5: primera pasada con código 4, segunda con hallazgo, misma clave en dos pasadas, inyección no cambia el sistema, cupo sin solo-revisor es error de uso), validez.rs (pendiente no se guarda en `veredictos/`), revisor.rs (marca determinista), cli.rs (4). Verde.
- **P4** 7 tests de `tests/revisor_cupo_sh.rs` con un `claude` falso. Verde. `shellcheck` no está instalado: solo `bash -n`.
- **P5** modelo con error y truncada dan `SaltadoPorFallo`, tope sigue con `SaltadoPorTope`, cobertura vieja se lee, dos motivos nuevos de calibración. Verde. Cambié la expectativa de `respuesta_truncada_o_rota_deja_el_trozo_sin_revisar` (revisor.rs:~2337) de `SaltadoPorTope` a `SaltadoPorFallo`.
- **P6** `cita_corta_de_linea_cambiada_pasa` en rojo; los otros dos (no pasa) nacieron en verde por ser de no regresión.
- **P7** `..._sin_ningun_revisor_clap_lo_rechaza` en rojo; verde después. Le sumé `--revisor` al test `..._conflicta_con_preparar_ciego`.

## 3. Llamadores revisados

No hay `codegraph` en el entorno: se usó `grep -rnw` en todo el repo.
- `rutear` (nuevo parámetro `focos`): solo revisor.rs y mod.rs. `src/mcp.rs` usa otro `comando::rutear`, no se tocó.
- `EntradaRevision` (campos `focos`, `marca_determinista`): literales en revisor.rs y mod.rs.
- `prompt_de` (parámetro `determinista`): solo `revisar`.
- `calibrar_con` (parámetro `alias_cupo`): un llamador de producción en validez.rs y los tests, que pasan `None`.
- `FlagsRevisor` perdió `Copy` (suma un `PathBuf`); lo corrige el compilador en lib.rs.

## 4. `match` sobre `EstadoTrozo`

Ninguno exhaustivo fuera de revisor.rs. No se sumó ningún brazo en otro archivo. `informe.rs` no lee el estado.

## 5. Huellas del revisor

- `claude-haiku-5-5`, focos `ruteo`: `35f35e78a1e458b7`. Es el valor de Z12 y un test lo fija.
- `cupo:haiku`, `ruteo`: `367fae433e5803f8`.
- `cupo:haiku`, `general`: `1bc69c1752752046`.
- `cupo:haiku`, `cuatro`: `b4f6a92a8d80441c`.

Ninguna huella de calibración cambió. `PROMPT_REVISOR` y `VERSION_RUTEO` quedaron intactos.

## 6. Suite

`tools/test-seguro.sh` con `ROOT_SIN_PODMAN=1`: salida 0, 4705 pasan, 0 fallan (44 binarios de test). Los tests de `docs/interfaces.md` pasan: el diff es solo `saltado_por_fallo` en los dos bloques de `EstadoTrozo`.

## 7. Sin probar

- `claude` real y el cupo de punta a punta: solo con `claude` falso, por la regla de no llamar a `claude`.
- Los tests con podman: los corre el orquestador al mezclar.
- `shellcheck` del guion: no está instalado.

## 8. Preguntas para el planner

1. **Qué cuenta como fallo del modelo.** Decisión: error de la llamada, respuesta truncada y respuesta que no parsea dan `SaltadoPorFallo`. El tope por lado y el prompt que no se pudo armar siguen con `SaltadoPorTope`.
2. **Cómo se detecta una huella de cupo.** La huella es un hash y no dice el modelo. Decisión: `es_huella_de_cupo` compara con las huellas de `cupo:<alias>` para el alias de `--revisor-cupo-modelo` más `haiku`, `sonnet` y `opus`, con los tres focos. Un alias raro con `--reusar-veredictos` y sin pasar `--revisor-cupo` no se detecta.
3. **Singular del motivo.** Sale "el modelo falló en 1 lados", literal, porque el test lo fija. Es corregible.
4. **Cita corta.** La igualdad es `cita.trim() == línea.trim()`, sin quitar los blancos del medio: `x=1;` no pasa sobre `x = 1;`. Es una línea de cambio si el planner la quiere más laxa.
5. **`--revisor-cupo` sin `--solo-revisor`.** Además de clap, `evaluar` devuelve error de uso (código 2): sin el guard, la vía completa perdería los pendientes en silencio.
6. **Pendientes en `validar`.** Un `validar` con pendientes evalúa todos los lados, guarda los veredictos de los lados completos, no escribe `validez.json` y sale con 4. Las claves se unen entre lados, así que un pedido repetido cuenta una vez.
7. **`is_error: true` de `claude`.** El guion lo trata como fallo del intento (cambio mío sobre el guion del subagente, que lo tomaba como respuesta).
8. **Costo de `cuatro`.** Un trozo medio pide cuatro llamadas: el brazo H4 cuesta cuatro veces en trozos medios.
