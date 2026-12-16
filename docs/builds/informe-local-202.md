# Informe de la Tarea 202

Base: `bfb04eb5` (Z17 con la Tarea 198). Rama: `laptop/tarea-202`. Sin push. Con `ROOT_SIN_PODMAN=1` en todo el trabajo.

## 1. Commits

| Parte | Commit | Qué hace |
|---|---|---|
| 1 | `8cb3f22` | El kappa por dimensión compara el nivel del usuario con `3·valor` de Root. |
| 2 | `479c0db` | El formulario nuevo no pide Eficiencia. |
| 3 | `11076e6` | El acuerdo en la decisión cuenta lo que Root decidió. |
| Informe | este commit | `docs/builds/informe-local-202.md`. |

Las partes 1 a 3 tocan solo `src/oracle/validez.rs` y `docs/interfaces.md`. El hook corrió la suite entera en cada commit. Ningún test de tiempo falló, así que no hubo reintentos.

## 2. Rojo y verde

**Parte 1.** El rojo fue de compilación: faltaban `nivel_del_usuario` y `nivel_de_root`, y `kappa_ponderado` no aceptaba `f64`. Después de implementar, los tests quedaron en verde:
- Los tres tests viejos de `kappa_ponderado` (1,0, 0,9 y error), con los mismos valores.
- Los pares (0;0), (1,5;2) y (3;3) dan 36/37.
- Los niveles 3,1, `NaN`, negativo e infinito dan error.
- `nivel_del_usuario` de Seguridad da 21/9. Sin pánico da 3,0. Sin secretos hay nivel (6 de 9). Sin secretos y sin unsafe da `None` (5 de 9). Sin rúbrica o sin niveles da `None`.
- `nivel_de_root` da 1,5 con `valor` 0,5 y `calibrada` en falso. Con `sin_veredicto` o `no_aplica` da `None`, y el aviso lo cuenta.
- Set gold: seis paquetes con los cuatro ítems de Seguridad y un veredicto sin ítems dan `casos` 6.
- Eficiencia sale sin medir con su motivo, aunque los dos lados tengan nivel. No entra a `kappa_item` ni a sus avisos.
- Los pares (1;3), (2;3) y (3;3) dan kappa 0 y sale el aviso de variación de Root.
- `validez_formulario_a_medio_llenar_no_cuenta_y_avisa` sigue en verde sin cambios.

**Parte 2.**
- `validez_texto_del_formulario_no_pide_eficiencia`: rojo (falló en el primer assert) y luego verde.
- `validez_formulario_viejo_con_eficiencia_se_sigue_leyendo`: verde desde el principio.

**Parte 3.** Rojo en 7 de los 8 tests nuevos. El de "ningún formulario tiene decisión" ya pasaba, porque ese caso existía. Todos quedaron en verde:
- 24 formularios, 4 sin decisión de Root y 17 acuerdos: `casos` 20, `aciertos` 17, cumple. Con 16 acuerdos no cumple.
- 24 decididos: 20 acuerdos cumplen y 19 no.
- `SinDecision` y un veredicto sin informe quedan fuera de la cuenta.
- 5 decididos con 5 acuerdos: no cumple y sale el aviso del mínimo.
- 6 paquetes sin decisión de Root: métrica sin medir con su motivo.
- `validez_decision_5_de_6_cumple` y `validez_decision_4_de_6_no_cumple` siguen verdes sin cambios.

## 3. Llamadores revisados

`codegraph` no está instalado en este entorno. Usé `grep -rnw` sobre `src` y `tests`.

| Firma | Llamadores |
|---|---|
| `kappa_ponderado` (ahora `&[(f64, f64)]`) | `Kappa::de_pares` y los 3 tests viejos, actualizados a `f64`. |
| `Kappa::de_pares` | `medir_kappas` y la nueva `kappa_de_dimension`. |
| `medir_kappas` (suma `rubricas`) | `validar_nucleo`, que carga `rubrica::cargar_embebidas()` y mapea el error a `ErrorOraculo::Infra`. |
| `medir_decision` | `validar_nucleo`, sin cambio de firma. |
| `PAQUETES_ESPERADOS` → `PAQUETES_MINIMOS`; `ACUERDOS_MINIMOS` → `ACUERDOS_MINIMOS_NUMERADOR` (5) y `ACUERDOS_MINIMOS_DENOMINADOR` (6) | Solo `medir_decision`. Ningún otro archivo las usa. |
| `texto_formulario_items` | `preparar_ciego_con`, sin cambio de firma. |
| `kappa_dimension` | `src/lib.rs` (`imprimir_validez`) y `tests/validez.rs` solo leen el campo, que sigue con 9 entradas. |

No edité ningún test de otro archivo. `nivel_de` (en `validez.rs`) no cambia y `calibra.rs` no se tocó.

## 4. Suite

`tools/test-seguro.sh` (sin podman), completa y en verde: 0 tests fallidos en todos los binarios. La suite de la librería dio 4162 passed y 1 ignored. Los ignorados son los que necesitan podman; los corre el orquestador al mezclar.

## 5. Esquemas

- `r00t esquema fila`: sin diff contra Z17. El diff de `docs/interfaces.md` contra la base no toca el esquema `Fila`, y `tests/interfaces.rs` pasa.
- `VERSION` sigue en 1.
- En el esquema `validez` cambiaron solo descripciones: `Validez.acuerdo_decision`, `Validez.kappa_dimension`, `Validez.kappa_item`, `Kappa` y su campo `casos`.
- En la prosa de `docs/interfaces.md` actualicé tres cosas: el párrafo del acuerdo con el usuario (kappa por dimensión y decisión), el renglón de `formulario.toml` y la regla de la decisión.

## 6. Qué quedó sin probar

- La suite con podman: la corre el orquestador.
- Un `validar` sobre el set gold real. El brief prohíbe leer las corridas y las notas del usuario, así que el caso del set gold se prueba con un fixture sintético equivalente.
- Un `validez.json` viejo: no hay campos nuevos, así que se lee igual, pero no agregué un test específico.

## 7. Preguntas para el planner

1. **Aviso de variación con los dos lados fijos.** Si el usuario y Root dan el mismo nivel en todos los paquetes, el aviso nombra solo al usuario y el kappa queda indefinido. Decisión: dejarlo así, porque el brief habla de "un solo lado" y este caso no estaba previsto.
2. **Aviso "sin nivel del usuario".** Cuenta también los paquetes cuyo formulario no tiene ningún ítem de la dimensión, aunque otro paquete sí lo tenga. Decisión: seguir la letra del brief.
3. **Ítem repetido en un formulario.** `nivel_del_usuario` toma la primera aparición. Decisión: no validar duplicados, porque `parsear_formulario` no los rechaza hoy.
4. **`valor` con menos de 6 decididos.** `acuerdo_decision` conserva `valor` y `aciertos` con `cumple` en `Some(false)` y un aviso. Decisión: el brief pide solo `cumple` y el aviso.
5. **Aviso extra cuando Root no decidió ningún paquete.** Además del motivo de la métrica, sale el aviso con la cuenta de paquetes sin decisión de Root. Decisión: dar más información sin cambiar el resultado.
6. **Test de Eficiencia en el formulario.** Verifica `id = "eficiencia.` y `dimension = "eficiencia"`, no el texto suelto `eficiencia.`, porque un ancla de otra rúbrica podría mencionar la palabra. Decisión: es más estricto contra falsos positivos y igual de exigente con lo que importa.
