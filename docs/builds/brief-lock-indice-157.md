# Brief del lock con el índice a la fecha (vuelta 157)

Este brief vale solo. No necesita otra conversación. La fuente de verdad es `.claude/plans/root.plan.md`, vuelta 157.

## Qué es esto

Root es un binario de Rust que evalúa el trabajo de un builder. Dos datasets miden si Root acierta.
- **D5** tiene pares con un bug y un control. `mineria-d5/armar_d5.py` los arma.
- **El estrato de Eficiencia** tiene pares con una lentitud. `mineria-lentitud/armar_lentos.py` los arma.

Los dos usan `mineria-d5/lock_d4.py`, que arma un `Cargo.lock` con versiones publicadas antes de una fecha T.

## Por qué

**36 pares de D5 fallan con "lock posterior a la fecha sin motivo":** 18 del ajuste y 18 del final.
**En el estrato, la misma falla sacó 17 de los primeros 46 candidatos.**

**La causa tiene tres partes:**
1. El método principal (`--publish-time`) rechaza las versiones retiradas (yanked). Sin una versión sana anterior a T, cargo falla.
2. El respaldo arma el lock de hoy y baja un crate por vez, en 3 rondas. Cada paso falla si un dependiente sigue en la versión de hoy.
   Los grupos como `futures-*` necesitan más rondas.
3. `_candidatas` devuelve solo versiones sanas si existe alguna. `pin-project-lite` tiene sana la 0.2.6, pero `tokio` pide 0.2.11 o más.
   Las retiradas que sirven nunca se prueban.

**El arreglo resuelve todo de una vez.** Un registro local muestra el índice como era en T, con las retiradas habilitadas. Cargo elige las versiones.

**El planner lo probó con un prototipo:** `~/.cache/root-wt/orquestador/sim-lock-157/sim6.py`. Se armaron los locks de los 16 pares probados.
Leelo como referencia. No lo copies entero: trae variantes descartadas y crates aproximados.

## Base y roles

- Trabajá en `~/.cache/root-wt/mineria-d5/` y `~/.cache/root-wt/mineria-lentitud/`. No son repos de git, y no hay commits.
- Leé antes `mineria-d5/REGLAS_BUILDER.md`. Este brief manda si choca con ese archivo.
- Sonnet organiza y revisa. Haiku construye cada parte. Cada parte empieza con un test en rojo.
- Respaldá antes cada archivo que edites, con el sufijo `.v-antes-157`.
- El builder no decide producto. Una duda va a "Preguntas para el planner" del informe.
- Corré todo en primer plano. Ningún subagente deja archivos fuera de esas dos carpetas, tampoco en `/tmp`.

## Qué construís

### Parte 1. El método "índice" en `lock_d4.py`

**1. `Config` suma dos campos:**
- `indice`: una función que recibe la ruta de un crate en el índice y devuelve sus bytes. El valor por defecto baja de `https://index.crates.io/`.
  Usa el mismo User-Agent genérico que `descarga_http`. Con `None`, el método "índice" no corre.
- `indices`: la carpeta de la caché. El valor por defecto es `RAIZ / "indice"`.

**2. La caché guarda un archivo por crate.** Un archivo sirve si se bajó después de la fecha de corte. Si no, se baja otra vez.
- La escritura usa `_escribe_atomico` o una variante para bytes.
- Validá el nombre del crate con la regla de `versiones_de` antes de usarlo en una ruta.

**3. Un registro local muestra el índice recortado.** Es un servidor HTTP en `127.0.0.1`, con un puerto libre y un corte que puede cambiar.
- `config.json` responde con un `dl` que no existe. Nadie descarga un `.crate`.
- Cada crate responde solo las líneas con `pubtime` anterior al corte, y con `yanked` en `false`.
- Una línea sin `pubtime` no sale. Un crate sin líneas responde 404.
- Un crate que no existe en crates.io responde 404. Otro error de red hace fallar el método.
- El servidor se cierra siempre, también con una excepción.
- El servidor no escribe en pantalla. Un nombre de crate puede revelar un repo del final.

**4. `lock_de` prueba tres métodos, en este orden:**

| Orden | Método | Cambio |
|---|---|---|
| 1 | `principal` | Su tope baja de 900 s a 180 s. Cargo puede explotar cuando filtra las retiradas. |
| 2 | `indice` | Nuevo. Corre `generate-lockfile` con el cargo estable contra el registro local, con corte en `fecha`. |
| 3 | `respaldo` | Igual que hoy. Corre solo si el método 2 falla. |

- El método 2 usa un `home` y un `cargo-home` propios. Su `config.toml` trae solo el reemplazo de `crates-io` por el registro local.
- `corre` suma un parámetro para el tope, con el valor de hoy por defecto.
- `_regla_time` corre después, como hoy. **En el método 2 corre contra el registro local,** con el corte en el mayor de dos valores:
  `fecha`, o la publicación de `time` 0.3.36 más un día. Con el índice de hoy, esa regla tarda demasiado en `pest`.
- `res["metodo"]` vale `"indice"`.

**5. `verificar`, `_candidatas`, `_bajar_rondas` y `preparar` no cambian.** `lock.json` ya registra las `retiradas`.

**Tests, en la autoprueba de `armar_d5.py`.** `cfg_juguete` pasa `indice=None`, así que los casos que existen no cambian. Los casos nuevos usan una función falsa que lee el registro de juguete:
- **Caso g, un grupo trabado.** El respaldo solo no lo arma, y el método "índice" sí. Sumá al registro de juguete estas filas.
  V es `2024-01-05T00:00:00Z` y N es `2024-09-01T00:00:00Z`.

| Crate | Versión | Fecha | Retirada | Dependencias |
|---|---|---|---|---|
| `pina` | 0.2.0 | V | no | ninguna |
| `pina` | 0.2.5 | V | sí | ninguna |
| `pina` | 0.2.9 | N | no | ninguna |
| `toka` | 1.0.0 | V | no | `pina ^0.2.5` |

  Con `toka = "1"`, hoy falla con "lock posterior a la fecha sin motivo: 1". Con el arreglo, el método es `indice`, `pina` queda en 0.2.5 y `retiradas` da `[["pina", "0.2.5"]]`.
- El caso a, con la función falsa, da el método `indice` y las mismas versiones que hoy.
- El caso 8a, con la función falsa, sigue fallando con "…sin motivo: 1".
- El caso 3 (`time`), con la función falsa y sin el método principal, sube `time` a 0.3.36 y deja `tdep` en 1.0.0.
- Un par que el método principal arma da los mismos bytes que antes, y no llama a la función falsa.
- Una función falsa que da un error de red hace correr el respaldo. El servidor queda cerrado.
- Un archivo de la caché bajado antes del corte se baja otra vez. Uno bajado después no se baja.
- Las rutas del índice salen bien para nombres de 1, 2, 3 y 4 letras, y en minúscula.

### Parte 2. Los tests no cambian entre los dos árboles del estrato

**El defecto.** El árbol lento lleva los archivos de producción del padre de F. Si F cambió tests dentro de esos archivos, los dos árboles corren tests distintos.
Root mide el tiempo de los tests, así que esa diferencia contamina la medida. Pasa en 30 de los 167 candidatos.

1. **`es_prod`, en `elegir_lentos.py`, excluye los archivos de tests.** Usá `es_test` de `mineria-d4/comun_d4.py`. Así `src/engine/tests.rs` queda igual en los dos árboles.
2. **`armar_par`, en `armar_lentos.py`, descarta un F que cambia tests dentro de producción.** El motivo es "F cambia tests dentro de producción". Alcanza con una de estas dos señales:
   - El texto desde el primer `#[cfg(test)] mod` hasta el final del archivo es distinto en el padre y en F.
   - La cantidad de atributos `#[test]`, o `#[<algo>::test]`, es distinta.
3. **`lock_fechado` pasa `indices=Path(raiz) / "indice"`** a `Config`.
4. `candidatos.json` no cambia, y Haiku no corre otra vez.

**Tests, en la autoprueba de `armar_lentos.py`:**
- Un F que cambia `src/lib.rs` y `src/tests.rs` se arma, y `src/tests.rs` es igual en los dos árboles.
- Un F que agrega un `#[test]` en `src/lib.rs` sale con el motivo nuevo.
- Un F que cambia el cuerpo de un test en `#[cfg(test)] mod` sale con el motivo nuevo.
- Un F que cambia solo código se arma como hoy.

## Llamadores

Antes de cambiar una función, corré `grep -nw <nombre> *.py` en las dos carpetas. El planner ya vio:
- `lock_de`: `_lock_lado` y `preparar` en `lock_d4.py`, y `lock_fechado` en `armar_lentos.py`.
- `corre`: todos sus llamadores están en `lock_d4.py`.
- `es_prod`: dos usos en `armar_lentos.py` y uno en `elegir_lentos.py`.
- `mineria-d4/` es otra carpeta. No la edites.

## Archivos

| Parte | Archivo |
|---|---|
| 1 | `mineria-d5/lock_d4.py`, `mineria-d5/armar_d5.py` (solo la autoprueba) |
| 2 | `mineria-lentitud/elegir_lentos.py`, `mineria-lentitud/armar_lentos.py` |
| Informe | `mineria-d5/informe-lock-indice-157.md` |

## Invariantes

- **Un paquete posterior a T sin motivo sigue haciendo fallar el par.** El chequeo no se afloja.
- **Ningún par real se arma en esta tarea.**
- **No edites guiones mientras corre un armado o una verificación.** `armar_lentos.py` carga `lock_d4.py` en cada par.
  Verificá antes con `pgrep -af '^python3.*(armar_d5|verificar_d5|armar_lentos)[.]py'`. Si hay uno, detenete y anotalo.
- **El split final no sale en pantalla:** ni nombres, ni rutas, ni shas, ni crates.

## Límites

- Corré solo `--autoprueba`. La autoprueba no usa la red: solo `127.0.0.1`.
- No corras podman, `r00t`, Colab, `gh`, `claude` ni una API.
- No leas `oculto/`, `con_tests/`, archivos `*.sellado*`, `d5/` ni `home-d5/`.
- No exportes `DEEPSEEK_API_KEY` ni `ANTHROPIC_API_KEY`.

## Informe

Escribí `informe-lock-indice-157.md` con estas secciones:
1. **Cambios,** por parte.
2. **Rojo y verde** de cada test.
3. **Autopruebas:** `armar_d5.py`, `elegir_lentos.py` y `armar_lentos.py` salen con 0.
4. **Qué quedó sin probar,** con su motivo.
5. **Preguntas para el planner,** numeradas, con la decisión que tomó el organizador.

Después, el builder de `brief-armado-d5-155.md` edita otra vez `lock_d4.py`. Los dos builders nunca corren a la vez.
