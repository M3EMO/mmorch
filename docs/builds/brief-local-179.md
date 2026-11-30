# Brief de la Tarea 179 para el builder local

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta (112).

## Qué es Root

Root es un binario de Rust llamado `r00t`. El crate se llama `root`.
Root evalúa proyectos como un project manager, rutea trabajo entre el cupo de Claude y las APIs, observa cada corrida y aprende.
El contrato del proyecto vive en `GOAL.md`. Sus invariantes mandan sobre todo lo demás.

## Base, rama y roles

- **Arrancá desde la punta de `laptop/cadena-178`** (0fd7195b). Trae Z (c1fe606) y la Tarea 178. No está en `claude/root-e7813e`.
- Trabajá en una rama nueva: `laptop/tarea-179`.
- **Esta tarea se construye en Colab,** en un runtime high-mem, como el usuario `builder`, sin uid 0. El hook de pre-commit corre la suite entera.
- **No uses `--no-verify` ni saltees tests.** Si un test falla sobre la base, detenete y anotalo en el informe.
- Ningún otro builder corre a la vez.
- No uses `isolation: "worktree"` para tus subagentes.
- Después de `git worktree add`, fijá `git config --worktree core.hooksPath .githooks`.
- La mezcla espera la orden del usuario.
- Sonnet organiza y revisa. Haiku construye cada parte. Una corrección empieza con un test en rojo.
- **El builder arregla los defectos de Root que encuentra en esta tarea, por P121 a y P122 a.** Si un arreglo pide un archivo fuera de la tabla, se detiene y lo anota.
- El builder no decide producto. Una duda de producto va a "Preguntas para el planner" del informe.
- **Subagentes.** El organizador da a cada subagente la ruta absoluta de su worktree. Antes de cada commit, corre `git -C <ruta> status` y compara con la tabla de abajo. Un archivo fuera de la tabla frena el commit.
- **Temporales de subagentes.** Ningún subagente deja carpetas fuera de su worktree.

## Por qué

**1. El usuario cambió la regla de decisión (P135 b).** Su elección, literal: "b + medición de c". Hoy, por P103 a, cualquier dimensión sin veredicto deja la decisión en `SinDecision` (`sin_decision`, en `src/oracle/informe.rs`). En el piloto de D3, el juez de Arquitectura, que no calibra, se abstuvo por cobertura. Un producto con el contrato y el oculto enteros quedó en `SinDecision`.

**La regla nueva:**
- la abstención de una dimensión sin calibrar no frena la decisión;
- queda como un aviso visible en el veredicto;
- Completitud, y las dimensiones cuya rúbrica tiene un ítem que bloquea, siguen frenando como hoy;
- una dimensión calibrada sin veredicto sigue frenando como hoy.

**La razón, de la investigación del usuario:** una señal que no pesa por su veredicto tampoco debe pesar por su abstención. Una dimensión sin calibrar no entra al global ni a los mínimos, así que su abstención tampoco debe frenar.

**2. La importación cuenta como cortada una corrida que terminó en `SinDecision`.** En `src/colab_corre.rs`, una corrida es completa solo si su fila no es `sin_veredicto` (`es_sin_veredicto`). Pero `SinDecision` es una respuesta de Root: una abstención que D3 tiene que medir. Una corrida cortada es otra cosa: el plazo, el cupo, o la infraestructura.

**3. La importación no cuenta el gasto de API de una cortada con fila.** Para una cortada con fila, el gasto sale de `resumen.usd_api`, que en el piloto valía 0,0. Así quedaron afuera el juez, 0,094 USD, y el informe, 0,001 USD, que sí están en los eventos de la vuelta.

## Archivos

| Punto | Podés tocar |
|---|---|
| 1, la regla de P135 b | `src/oracle/informe.rs` |
| 2, el aviso visible | `src/oracle/informe.rs`, y `src/oracle/mod.rs` solo si los avisos del veredicto se arman ahí |
| 3, la clase de la corrida | `src/colab_corre.rs` |
| 4, el gasto de una cortada | `src/colab_corre.rs` |

- Los puntos 1 y 2 van en serie, y los puntos 3 y 4 también. Los dos pares no comparten archivos.
- **Tests de otros archivos.** Podés editar un test de cualquier archivo si lee un literal o una firma que esta tarea cambia, o si prueba la regla vieja de P103 a para una dimensión sin calibrar. Solo el test. Anotá cada uno en el informe, con la razón.
- **No toques:** `src/oracle/calibra.rs`, `src/oracle/calibra/`, `src/oracle/juez.rs`, el resto de `src/oracle/`, `src/corre/`, `src/colab_calibra.rs`, `src/tipos.rs`, el resto de `src/`, `tools/`, `imagenes/`, `rubricas/`, `GOAL.md` y `$ROOT_HOME/`.
- **Ninguna huella cambia.** La regla de decisión no entra a la huella, así que las calibraciones siguen valiendo. Un test lo guarda.
- **Sin cambio de esquema** de `Fila`, `Veredicto` ni `Evento`. El aviso va en `Veredicto.avisos`, que ya existe.
- **Sin dependencias nuevas** en `Cargo.toml`.
- Si un arreglo necesita un archivo fuera de tu lista, detenete y escribilo en el informe.

## Entorno

- Exportá `ROOT_SIN_PODMAN=1` en todo tu trabajo, también en tus commits. La suite con podman la corre el orquestador.
- **No llames a podman real, a la CLI `colab` real, a una API real ni a `claude` real.**
- Corré la suite con `tools/test-seguro.sh`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- **Codegraph.** En Colab, `codegraph` no está instalado. Buscá los llamadores con `grep -w <nombre>`, y anotá que no usaste `codegraph`.

## Tarea

La regla que manda: **una dimensión sin calibrar no pesa en la decisión, ni por su veredicto ni por su abstención; y su abstención queda a la vista.** Hacé un commit por punto. Cada punto empieza con su test en rojo.

### 1. La regla de P135 b

1. **Antes de cambiar nada, revisá el orden:** `Puntaje.calibrada` tiene que estar puesto cuando corre `decidir`. Si no lo está, detenete y anotalo.
2. **En `sin_veredicto_que_frena`,** una dimensión con `calibrada` falso no frena, salvo dos casos:
   - es Completitud;
   - su rúbrica tiene un ítem que bloquea (`bloquea_la_dimension`).
3. **Una dimensión calibrada sin veredicto sigue frenando,** como hoy por P103 a.
4. **La regla de las dimensiones inestables no cambia** (P104 b).
5. **El comentario de la función** cita P135 b, y dice por qué: una dimensión sin calibrar no pesa por su veredicto, y tampoco por su abstención.

**Tests en rojo primero:**
- Unitario: con Arquitectura sin calibrar y "cobertura 3 de 5 de peso", y el resto para `Listo`, la decisión es `Listo`. Hoy es `SinDecision`.
- Guarda: con Arquitectura calibrada y el mismo motivo, la decisión sigue en `SinDecision`.
- Guarda: Completitud sin calibrar y sin veredicto sigue dando `SinDecision`.
- Guarda: una dimensión sin calibrar cuya rúbrica bloquea, sin veredicto, sigue dando `SinDecision`, con `dimension_que_bloquea_sin_veredicto`.
- Guarda: una evidencia de `NoListo` o de `Bloqueado` sigue ganando, como hoy.
- Guarda: las huellas de las nueve dimensiones son las de Z.

### 2. El aviso visible

1. **Por cada dimensión sin calibrar que se abstuvo y no frenó,** el veredicto suma un aviso: "<Dimensión> sin calibrar se abstuvo: <motivo>. No frena la decisión (P135 b)".
2. **El resumen del informe nombra esas dimensiones,** en una frase.
3. **Sin abstenciones así, no hay aviso.**
4. **El aviso no se repite** si el veredicto se arma dos veces.

**Tests en rojo primero:**
- Unitario: el caso de Arquitectura del punto 1 deja el aviso, con el motivo. Hoy no hay aviso.
- Unitario: el resumen del informe nombra a Arquitectura.
- Unitario: con todas las dimensiones con veredicto, no hay aviso.

### 3. La clase de la corrida

1. **Una corrida es completa** si la vuelta trae su fila, sin plazo vencido y sin un `Gate` de cupo agotado. **El estado del veredicto no importa:** `Verde`, `Rojo` y `SinVeredicto` son respuestas de Root.
2. **Una corrida es cortada** si no trae fila, si venció el plazo, o si trae un `Gate` de cupo agotado.

**Tests en rojo primero:**
- Unitario: una vuelta con fila en `SinVeredicto`, sin plazo y sin cupo agotado, entra como completa. Hoy entra como cortada.
- Guarda: una vuelta sin fila entra como cortada.
- Guarda: una vuelta con plazo vencido o con cupo agotado entra como cortada, aunque traiga fila.

### 4. El gasto de una cortada

1. **El gasto de una cortada sale siempre de los eventos de gasto de la vuelta,** con fila o sin ella. Nunca de `resumen.usd_api`.
2. **Esos eventos entran al real con `origen` igual a `colab`,** como los de una completa. Así, el gasto de S2 los cuenta.
3. **La salida de la importación** muestra la suma de esos eventos.

**Tests en rojo primero:**
- Unitario: una cortada con fila, con `resumen.usd_api` en 0 y eventos de API por 0,095 USD, suma 0,095 al gasto de S2. Hoy suma 0.
- Guarda: una completa sigue entrando con todos sus eventos.
- Guarda: los tests de anulación de la 178 siguen verdes.

No corras la validez, `corre`, `calibrar` ni la pasada reales. Las corre el orquestador.

## Lo que verifica el orquestador

1. **La suite con podman** de `laptop/cadena-179`, que es la cadena 178 más esta tarea.
2. **`git diff laptop/cadena-178 laptop/tarea-179 --stat`** toca solo los archivos de la tabla y el informe.
3. **Las huellas de Z no cambian,** y el estado con el binario nuevo calibra lo mismo que Z.
4. **La decisión del piloto, recalculada:** con el binario nuevo, la fila del piloto repetido daría la decisión de la regla nueva.

## Reglas

- **Rojo primero.** Cada arreglo empieza con un test que muestra el defecto en rojo. El mensaje del commit lista los tests vistos en rojo y los que quedaron como guardas.
- **Commits.** Usá `git commit -- <rutas>`. Un archivo nuevo necesita `git add <ruta>` antes. No uses `git add -A` ni `--no-verify`.
- **Archivos prohibidos siempre.** No toques `GOAL.md`, `GOAL.hash`, `rubricas/`, `docs/borradores/` ni `.claude/plans/root.plan.md`. No toques nada de `~/.local/share/root/`.
- **Sin dinero.** No llames a ninguna API real, a Colab ni a un builder real.
- **Claves.** Ninguna clave ni token va en una línea impresa, en un argumento ni en un archivo.
- **Oráculo.** Ninguna salida lleva nombres de tests ni contenido de `oculto/`.
- **Borrados.** Todo borrado de archivos de Root pasa por `src/borrado.rs`.
- **Temporales.** Ningún test crea carpetas en `/tmp` del host.
- **Idioma.** Los documentos y los mensajes van en Español Técnico Simplificado: oraciones de 20 palabras o menos, una idea por oración, voz activa.

## Informe

Al terminar, escribí `docs/builds/informe-local-179.md` con estas secciones:

1. **Resultado de la suite**: la base y el final, con verdes, fallas e ignorados, con `ROOT_SIN_PODMAN=1`.
2. **Commits**: una tabla con punto, defecto, tests vistos en rojo y commit.
3. **Qué falló o quedó incompleto**: cada punto sin hacer o sin probar, con su motivo.
4. **La regla de decisión**: qué frena y qué no, por dimensión, calibrada o no.
5. **Tests que cambiaron de valor**, con su motivo. Nombrá cada test que probaba la regla vieja para una dimensión sin calibrar.
6. **Llamadores revisados**: por cada firma cambiada, los de `grep -w`.
7. **Preguntas para el planner**: numeradas, con la decisión que tomó el organizador.
