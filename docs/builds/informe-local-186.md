# Informe de la Tarea 186

Base: `1b6c3839`. Rama: `laptop/tarea-186`. Sin push. No usé `codegraph`: no está instalado.

## 1. Resultado de la suite

Con `ROOT_SIN_PODMAN=1` y `tools/test-seguro.sh`.

| Momento | Lib: verdes | Fallas | Ignorados |
|---|---|---|---|
| Base (1b6c3839) | 3762 | 0 | 1 |
| Final | 3770 | 0 | 1 |

La base sale de restar los 8 tests nuevos. No corrí la base aparte.
Los demás binarios de test quedaron en verde, sin fallas. Los tests de podman se saltan.

## 2. Commits

| Punto | Defecto | Tests vistos en rojo | Commit |
|---|---|---|---|
| 1 | `git add -A` con `:(exclude)target` falla si `target` está en `.gitignore`. La vuelta sale sin `repo.diff`. | `corre_runtime_diff_con_target_en_gitignore_trae_el_cambio_y_no_target` | 66bfeb2 |
| 2 | Código 3 sin junit da error de infraestructura. La corrida queda sin veredicto. | `oculto_no_entra_con_codigo_3_sin_junit_da_cero_de_cero_con_aviso`, `oraculo_oculto_no_entra_da_veredicto_con_estado_y_aviso` | 703e7ba |

Guardas del punto 1: `corre_runtime_diff_sin_gitignore_no_mete_target` y los tres de la 185b
(fsmonitor, filter clean, diff externo). Ninguna se saltó.
Guardas del punto 2: código 3 sin la línea, código 1 con la línea, contrato con 3 y la línea,
código 3 con junit, y `huellas_de_las_nueve_dimensiones_no_cambian`.

Nota: el hook rechazó el primer commit del punto 1 por formato (`rustfmt`). Apliqué `rustfmt` y
reintenté. No hubo fallas de tests de tiempo.

## 3. Qué falló o quedó incompleto

- Nada quedó sin hacer.
- No probé con el oculto en 0 de 0 y el contrato también vacío. Rige la regla vieja: `Funciona`
  queda sin veredicto con `MOTIVO_SIN_TESTS`.
- No probé con podman, Colab ni el comando real del oculto. Lo hace el orquestador.
- El comando del oculto que escribe la línea y el código 3 lo cambia el orquestador, fuera de esta tarea.

## 4. El oculto sin etiqueta

| Código | Junit | Línea en stderr | Resultado |
|---|---|---|---|
| 3 | no | sí | Oculto 0 de 0 sin fallados. El veredicto sigue con contrato, sondas y juez. Aviso: "oculto sin etiqueta: los tests ocultos no entran en el repo del builder". Sin historial. |
| 3 | no | no | Error de infraestructura, stderr en `registros/`. |
| otro (p. ej. 1) | no | sí | Error de infraestructura, stderr en `registros/`. |
| cualquiera | sí | — | Se juzga el junit, como hoy. |

La regla solo vale para la suite oculta. El contrato con 3 y la línea sigue siendo infraestructura.
La línea se compara completa, por línea, con `trim`.

## 5. Tests que cambiaron de valor

Ninguno. Se agregaron 8 tests y no se editó ningún test existente.

## 6. Llamadores revisados

No cambió ninguna firma. Solo hay constantes nuevas y dos ramas nuevas en `correr_una` y
`sin_veredicto_o_no_compila`, ambas privadas de `src/oracle/mod.rs`. Con `grep -w`, sus llamadores
son `evaluar_suite` y `correr_una` (mismo archivo). En el `.py`, `_gitdir_temporal` solo la llama `diff_del_repo`.

## 7. Preguntas para el planner

1. **`target/` versionado.** `info/exclude` solo ignora archivos sin seguimiento. Si el primer commit
   trae archivos de `target/`, sus cambios ahora sí entran al `repo.diff`. Antes el pathspec los excluía.
   Decisión del organizador: no lo traté, porque el brief no lo pide y es raro. Que el planner diga si
   hace falta un tratamiento extra.
2. **Etiqueta del oculto con 0 de 0.** Apliqué P140 a (sin etiqueta). La corrida no cuenta para la
   medición de D3. Esa exclusión no está en este código: el planner debe confirmar que D3 la tome del aviso.
