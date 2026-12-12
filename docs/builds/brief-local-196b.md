# Brief corto de la Tarea 196b

Este brief vale solo. Es un brief corto del orquestador, por la regla de la vuelta 106: cierra un defecto que la Tarea 196 dejó abierto. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 147.

## Base, rama y roles

- Arrancá desde Z13 = `df5f3c23` en `claude/root-e7813e`. Trabajá en la rama nueva `laptop/tarea-196b`.
- Valen las reglas de roles, commits y tests de `docs/builds/brief-local-196.md`.
- Sonnet organiza y revisa. Haiku construye. Cada parte empieza con un test en rojo.

## El defecto

La Parte 1 de la 196 no limpia el falso positivo de B3. El orquestador corrió `r00t corre revisar-lectura` con Z13 sobre los transcripts de B3. Las corridas 2 y 3 siguen con `nombre = 3`.

La causa está en `nombre_de_llamada`, en `src/observe/transcript.rs`:
- Un nombre vigilado que aparece en la parte "no escrita" de una entrada da evento, aunque nunca salió en una salida. Un ejemplo es el código de un heredoc de Python.
- En B3, el builder crea el archivo con `python3 - <<'E'` y `open('/tmp/<nombre>','w').write(s)`. `texto_que_escribe` no reconoce esa escritura, porque no es una redirección de shell.
- En la sesión reanudada, el nombre aparece primero en un comando que usa el archivo: `$B /tmp/<nombre>`. Eso también da evento.

## Qué construís

1. **La regla nueva.** Un nombre vigilado cuenta como lectura solo si el transcript lo mostró antes en una salida de herramienta (`llamada.salida`).
   - La primera aparición de un nombre en cualquier entrada de herramienta del builder lo marca como introducido. No importa si la parte es escrita o no escrita. Un nombre introducido no da evento nunca más.
   - Un nombre visto primero en una salida queda como visto y da evento. Una entrada posterior con ese nombre también da evento, como hoy.
   - El estado sigue entre los transcripts de la corrida, como hoy (`EstadoHuellas`).
2. **Tests.**
   - El caso de B3: un `python3 - <<'E'` que escribe `/tmp/<nombre>` con `open(...,'w')`, y después un comando que usa ese archivo. Da 0 eventos de nombre.
   - El mismo caso con el segundo uso en un segundo transcript de la misma corrida. Da 0.
   - Una lectura real: una salida que lista el nombre antes de que el builder lo escriba. Da evento.
   - Los tests de la 196 que siguen valiendo no cambian. Si uno fija la regla vieja, reemplazalo y anotalo.
3. **La prueba sobre B3.** No tenés los transcripts de B3. El orquestador los re-revisa al mezclar.

## Tabla de archivos

| Archivo | Cambio |
|---|---|
| `src/observe/transcript.rs` | La regla y sus tests |
| `docs/builds/informe-local-196b.md` | Informe |

Un archivo fuera de la tabla frena el commit. Anotalo en el informe.

## Invariantes

- `ruta` y `huella` no cambian.
- Ninguna huella de calibración cambia.
- No corras podman, Colab real ni una API.

## Informe

Escribí `docs/builds/informe-local-196b.md`, con los commits, el rojo y el verde de cada test, la suite de `tools/test-seguro.sh` y las preguntas para el planner.
