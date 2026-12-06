# Brief de la calibración de home-d4 y los casos por par (vuelta 139)

Este brief vale solo. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 139, y `docs/builds/brief-validez-d4.md`.

## Qué es esto

`r00t oraculo validar` mide la validez de Root sobre los pares de D4, con `ROOT_HOME=~/.cache/root-wt/colab-pruebas/home-d4`.

**El problema.** En la prueba de humo, las 9 dimensiones salieron sin calibrar. Root calibra por versión: suma las filas de `calibracion.json` de todas las tareas, y cada fila cuenta solo si su `tarea_hash` coincide con `<home>/oraculos/<tarea>/tarea.toml` (`src/oracle/calibra.rs`, `version_en` y `hash_actual`). `home-d4` tiene las 153 filas del home real, de las tareas memora, brasa, s2-t1, s2-t2 y s2-t3. Pero no tiene los oráculos de esas tareas, así que ninguna fila cuenta.

**Segundo problema.** `validar` no reusa los veredictos que guardó: un corte pierde toda la corrida. Una evaluación tarda más de una hora.

## Base y roles

- Trabajá en `~/.cache/root-wt/mineria-d4/`. No es un repo de Root, y no hay commits.
- Sonnet organiza y revisa. Un subagente Haiku construye cada parte, con su autoprueba en rojo primero.
- El builder no decide el diseño de la medición. Una duda va a "Preguntas para el planner".
- Ningún subagente deja archivos fuera de `mineria-d4/`, tampoco en `/tmp`. Usá `tempfile` con `dir=` dentro de `mineria-d4/tmp/`.

## Qué construís

### 1. `preparar_home_d4.py`, nuevo

**Uso:** `python3 -I preparar_home_d4.py <home origen> <home destino> [--aplicar]`, y `python3 -I preparar_home_d4.py --autoprueba`.

1. Lee `<home destino>/calibracion.json` y junta las tareas que tienen filas.
2. Por cada tarea, mira `<home origen>/oraculos/<tarea>/`:
   - si falta, la tarea sale con "sin oráculo en el origen";
   - calcula el sha256 de su `tarea.toml` y cuenta cuántas filas de esa tarea tienen ese `tarea_hash`, cuántas tienen otro y cuántas no tienen ninguno.
3. Por cada tarea, mira `<home destino>/oraculos/<tarea>/`:
   - si no existe, la tarea queda "para copiar";
   - si existe con el mismo `tarea.toml`, queda "ya está";
   - si existe con otro `tarea.toml`, queda "choque" y nunca se pisa.
4. **Sin `--aplicar`,** solo imprime una línea por tarea: `<tarea> filas <n> con_hash <n> otro_hash <n> sin_hash <n> <estado>`.
5. **Con `--aplicar`,** copia las tareas "para copiar" con `cp -a --reflink=auto`. Rechaza enlaces simbólicos dentro del oráculo, y sale con 1 si encuentra uno. Después de copiar, compara el sha256 de `tarea.toml` en el destino con el del origen.
6. **Nunca borra** y nunca escribe en el home de origen.
7. **Nunca abre** `oculto/`, `con_tests/` ni archivos `.sellado*`: los copia como bytes, sin leerlos ni imprimirlos.

**Autoprueba,** con dos homes de juguete:
- una tarea para copiar, que queda copiada con el mismo sha256;
- una tarea que ya está, que no se toca;
- un choque, que no se pisa y sale con 1;
- una tarea sin oráculo en el origen;
- un enlace simbólico dentro del oráculo, que se rechaza;
- sin `--aplicar`, nada se escribe.

### 2. `casos_d4.py --por-par`

Con el flag, el guion arma una carpeta por par: `<carpeta>/<par>/`, con su `orden.toml`, su `defectos.toml`, su `casos.json` y su `repos/`. La regla de la carpeta no vacía vale para cada carpeta de par: si ya existe con contenido, ese par sale con su motivo y el resto sigue. Sin el flag, el guion hace lo mismo que hoy.

**Autoprueba:** dos pares dan dos carpetas, cada una con sus TOML válidos. Una carpeta de par que ya existe deja ese par fuera, y el otro sigue.

### 3. `resumen_validez_d4.py` con varias carpetas

**Uso:** `python3 -I resumen_validez_d4.py <carpeta>...`.

Con varias carpetas, junta los `validez.json` y los `casos.json` de todas. Imprime el mismo resumen que hoy sobre el total. Una carpeta sin `validez.json` se cuenta como "sin medir", y se nombra. Nunca cuenta como 0.

**Autoprueba:** dos carpetas medidas dan la suma. Una carpeta sin `validez.json` se nombra y no cambia los aciertos.

## Lo que nunca hacés

- No corras podman, `r00t`, Colab, `claude`, `gh` ni una API.
- No corras `preparar_home_d4.py --aplicar` sobre `home-d4` real: lo corre el orquestador.
- No escribas en `~/.local/share/root/`, en `home-d4` ni en `~/.cache/root-wt/d4/`.
- No leas `oculto/`, `con_tests/`, `junit/` ni archivos `.sellado*`. Ninguna salida lleva un nombre de test.
- No imprimas una línea de `tarea.toml` con un filtro de nextest o con `pruebas =`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.
- No dejes procesos en segundo plano.

## Informe

Al terminar, escribí `mineria-d4/informe-calibra-d4.md` con estas secciones:
1. **Autopruebas:** cuáles pasan.
2. **`preparar_home_d4.py` sin `--aplicar`** sobre `~/.local/share/root` y `home-d4`: la línea de cada tarea.
3. **Qué quedó sin probar,** con su motivo.
4. **Preguntas para el planner:** numeradas, con la decisión que tomó el organizador.

El orquestador aplica la copia, corre `r00t oraculo estado` y lanza `validar`.
