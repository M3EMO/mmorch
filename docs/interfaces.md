# Interfaces de Root

Graft, REA y CAB usan Root por tres vías: la CLI con `--json`, los archivos de `ROOT_HOME` y el servidor MCP.
Ningún hito importa módulos internos de Root.
Lo marcado **pendiente** no existe en el binario hoy. Cada marca nombra la tarea del plan que lo construye.
Fuente del plan: `.claude/plans/root.plan.md`, sección «Interfaces fijas».

## Vault

Root no lee ni escribe el vault de mmorch y no depende de `mmorch_vault_write`; el nombre `mmorch` solo etiqueta el origen de los datos importados (`r00t importar-mmorch`, `extra.origen`).

## Uso desde Graft, REA y CAB

Usar Root por la CLI con `--json`, por el MCP o leyendo los archivos de `ROOT_HOME`.
Ningún hito importa un módulo de `src/`.

- Pedir modelo: `r00t --json route --rol <rol> --tipo <tipo>`, o la herramienta `root_route`.
- Llamar a un modelo: `r00t --json llama --rol <rol> --tipo <tipo> --prompt-file <f> --corrida <id>`, o `root_llama`.
- Evaluar un repo: `r00t --json oraculo evaluar --tarea <t> --repo <dir>`, o `root_evaluar`. Mirar el código de salida.
- Registrar un paso: `r00t observa evento --corrida <id> --tipo <humano|plan-aprobado|gate>`, o `root_registrar`.
- Leer el registro: `runs.jsonl` y `eventos.jsonl` en `ROOT_HOME`. Cada línea trae `"v": 1`.

### Uso previsto por hito

| Hito | Uso previsto | Estado hoy |
|---|---|---|
| 2, Graft | Pide el modelo de cada etapa con `r00t route`. Usa las sondas del Oracle como gates. Registra cada etapa con `r00t observa evento`. | `route`, `observa evento` y las sondas están construidos. Los gates de Graft son del hito 2. |
| 3, REA | Registra cada paso con `r00t observa evento`. Verifica su evidencia con el chequeo `archivo:línea` del juez. | `observa evento` está construido. La verificación de evidencia (`oracle/evidencia.rs`) existe como función, sin subcomando propio. |
| 4, CAB | Define una tarea con `tarea.toml` y mide cada agente con `r00t corre`. | `tarea.toml` está construido. `r00t corre` está construido con el contenedor del builder (Tarea 26, capa 1). La imagen y la corrida real son de la laptop. |
| ECC (decisión a) | Recibe sus modelos por rol desde `r00t route`. Sus hooks que filtran datos se apagan por defecto en `r00t corre`. | `route` está construido. `corre` está construido. La imagen del builder y la corrida real son de la laptop. |

## Códigos de salida

Con `--json`, cada subcomando construido imprime un solo objeto JSON en stdout.
`r00t esquema` e `importar-mmorch` imprimen JSON siempre.

| Código | Significado | Dónde sale hoy |
|---|---|---|
| `0` | ok o verde | `route`, `llama`, `observa`, `track`, `aprende`, `goal`, `importar-mmorch`, `ficha tarea`, `ficha revisar` sin hallazgos y con el juez en `ok` (con `--juez-proveedor` y `--juez-modelo`), o sin hallazgos con `--solo-deterministas`. `oraculo evaluar` e `oraculo informe` con decisión `Listo` (ver abajo). |
| `1` | rojo | `oraculo evaluar` e `oraculo informe` con decisión `NoListo` o `Bloqueado`. `oraculo capas --tarea` con fallas. `ficha revisar` con hallazgos o ambigüedades, aunque el juez haya fallado. |
| `2` | error de uso | Argumentos inválidos (clap). `root.toml` con un valor fuera de rango. Un spec sin `## Ficha` o con una ficha inválida. Un tipo desconocido en `esquema`. |
| `3` | error de infraestructura, o sin veredicto | Un tope que impide la elección o la llamada (`route`, `llama`). Un error de proveedor, de Observe o de Track. `oraculo evaluar` sin veredicto (descarga o suite sin veredicto). `ficha revisar` sin hallazgos y sin veredicto del juez: sin `--juez-*` el juez queda `sin_veredicto: juez no corrido` y el código es 3, nunca 0. Los subcomandos **pendientes** salen con `3` porque aún no tienen lógica. |

`oraculo evaluar` y `oraculo informe` salen según la decisión del informe (Tarea 13b): `Listo` da `0`, `NoListo` y `Bloqueado` dan `1`.
Sin informe (una descarga o una suite sin veredicto), salen con `3`.
El estado del veredicto sale de la decisión, no de los conteos de tests: un test que falla fuera de un requisito de peso 3 no basta para `NoListo`.
Ningún conteo de tests decide el estado por sí solo. Esto sigue la decisión 16 del plan.

## CLI

Una fila por subcomando. Los argumentos entre corchetes son opcionales.

| Comando | Qué hace | Salida con `--json` | Estado |
|---|---|---|---|
| `r00t route --rol <rol> --tipo <tipo> [--checkeable] [--tokens N]` | Elige la vía y el modelo para un rol y un tipo. | `Eleccion` | construido |
| `r00t llama --rol <rol> --tipo <tipo> --prompt-file <f> --corrida <id> [--max-tokens N]` | Llama al modelo elegido. Registra el evento. Rechaza la llamada si no hay precio o tope. | `Respuesta` | construido |
| `r00t oraculo evaluar --tarea <t> --repo <dir>` | Corre las suites de la tarea sobre el repo y da el veredicto, con su informe. | `Veredicto` | construido (Tarea 13b). |
| `r00t oraculo pendientes --tarea <t> --repo <dir> [--importar <junit>... \| --colab]` | Arma el paquete de tests pendientes por entorno para Colab. Con `--importar`, guarda los junit de vuelta, uno por repetición (`pendientes-N.xml`). Con `--colab`, corre el paquete en Colab y lo importa. Solo una corrida por tarea a la vez: la segunda sale con `3` y nombra a la primera (pid y hora). | `{dir, tests}`, o `{importados, ignorados}` | construido (Tarea 7f). `--colab`: Tarea 7j |
| `r00t oraculo pendientes --liberar` | Libera el runtime de Colab anotado en `$ROOT_HOME/colab/activo.json`, si hay uno, y sale. | sin salida JSON | construido (Tarea 7j) |
| `r00t oraculo pendientes --vigilar` | Red de seguridad: lee `$ROOT_HOME/colab/activo.json`. Libera el runtime si pasó su tope o si su junit cumple lo pedido. Un runtime vigente no se toca. Sin `--tarea` ni `--repo`. | `{vigilancia, causa}`, con `vigilancia` `sin_runtime`, `vigente` o `liberado` | construido (Tarea 7l) |
| `r00t colab empaquetar --corre --tareas <t1,t2,...> --config <config> --pasada <N> --binario <ruta> [--raiz-root <dir>] --salida <archivo>` | Arma el paquete de `corre` para Colab: binario, `GOAL.md`, `tools/colab/`, config, plugins de ECC, `versiones-builder.env`, `root-home/` con `eventos.jsonl`, la carpeta entera de las tareas pedidas y solo el `tarea.toml` de las demás, y un manifiesto con la pasada, el commit y las tareas. Falla si el paquete armado trae un `.env`, un `.credentials.json` o un texto con forma de clave `sk-`. Antes de escribir el tar, compara la calibración de la laptop con la del paquete, por tarea pedida y dimensión. Si difiere, falla y nombra la tarea y la dimensión. Imprime `ROOT_SHA_PAQUETE=<sha>` y la línea `calibración igual a la de la laptop en N tareas y 9 dimensiones` (sin `--json`). | `{salida, archivos, trabajos, sha256}` | construido (Tarea 172, ampliado en la 178) |
| `r00t colab empaquetar --binario <ruta> --trabajos <tarea>:<dimension>,... --repo <tarea>=<ruta> --rustup-sha256 <hex> --salida <archivo> [--raiz-root <dir>] [--n 4] [--semilla 42] [--juez] [--tope-usd <X>]` | Arma el paquete de ida para calibrar en Colab. Imprime `ROOT_SHA_PAQUETE=<sha>`. Con `--juez`, el manifiesto lleva el tope de S2 (30 USD menos el gasto de API) y cada trabajo con juez lleva `--tope-usd`. Con `--tope-usd`, el tope del paquete es el menor entre el saldo de S2 y X (exige `--juez`). `--n` fija las repeticiones por defecto de cada trabajo; `tarea:dimension:n` cambia la de un trabajo. Acepta Seguridad, Funciona, Completitud, Pruebas y Eficiencia; las dimensiones con juez solo con `--juez`. Rechaza pytest. Nunca lleva claves, eventos ni transcripts. | `{salida, archivos, trabajos, sha256}` | construido (Tarea 141, ampliado en la 142) |
| `r00t colab importar <archivo> [--raiz-root <dir>] [--sha <hex>] [--ida <paquete>]` | Importa el paquete de vuelta de Colab. Con `--sha`, compara el SHA-256 del archivo antes de abrirlo. Con `--ida`, el archivo es la vuelta cruda del notebook y Root arma el paquete de vuelta. Agrega las líneas de gasto con `origen: colab`, sin duplicar. Revisa SHA-256, commit de Root y la verificación de versiones antes de escribir. Una fila entra solo si su huella, su `tarea_hash` y su base coinciden con los de la laptop. Guarda un respaldo en `colab/respaldos/<fecha>/`. | `{entraron, rechazadas, casos_copiados, respaldo, avisos}` | construido (Tarea 141) |
| `r00t colab importar --corre <vuelta-tarea.tar.gz> --sha <hex> --ida <paquete> [--raiz-root <dir>]` | Importa la vuelta de una tarea de `corre`. Revisa el SHA, que la tarea esté en el manifiesto y el commit. Clasifica la corrida como completa o cortada. Una tarea cuenta una sola vez por pasada, en `colab-corre.json`. Una cortada solo agrega sus eventos de gasto. Nunca imprime nombres de tests. | `{tarea, pasada, entro, motivo, clase, veredicto, contrato, oculto, minutos, gasto_usd}` | construido (Tarea 172) |
| `r00t colab importar --corre --anular <tarea> --pasada <N> --motivo <texto>` | Marca como `anulada` la corrida completa de la tarea y la pasada en `colab-corre.json`, con el motivo y la hora. No borra la fila de `runs.jsonl`, ni los transcripts, ni los eventos. La tarea acepta otra corrida completa en esa pasada. Sin corrida completa que anular, o sin `--motivo`, es error de uso. | `{tarea, pasada, id, motivo}` | construido (Tarea 178) |
| `r00t colab calibrar --paquete <archivo>... [--raiz-root <dir>] [--sin-stop]` | Corre cada paquete de `colab empaquetar` en un runtime de CPU propio, todos a la vez, y los importa de a uno. Libera cada runtime al terminar, con un error, con `SIGINT`, `SIGTERM` o a las 4 horas. Un runtime que falla no frena a los otros. Con `--sin-stop` no llama a `stop`: el runtime sigue abierto, gasta cerca de 0,08 unidades por hora, y `activo.json` conserva la sesión. Por cada runtime abierto imprime `ROOT_SESION_ABIERTA=`, `ROOT_CARPETA_REMOTA=` y `ROOT_TRABAJO_CMD=` (JSON, sin valores de claves). | `{runtimes}` | construido (Tarea 141) |
| `r00t oraculo calibrar --tarea <t> --dimension <d> [--n 20] [--semilla 42] [--repo <dir>] [--tope-usd <n>]` | Calibra una dimensión con defectos inyectados: mitad con defecto, mitad limpia. Mide la sensibilidad, la especificidad y la exactitud balanceada, por dimensión y por ítem, contra una línea base. Agrega una fila a `$ROOT_HOME/calibracion.json` e imprime la fila. Sin `--repo`, usa `[calibracion] repo` de `tarea.toml`; sin ninguno, sale con `2`. Con `--tope-usd <n>`, antes de la línea base y de cada caso compara el gasto de API desde el inicio, más el peor caso del caso, con el tope. Si no entra, registra un `Gate` `calibracion-tope`, guarda la fila de los casos hechos como `incompleta` y sale con `3`. El tope debe ser finito y mayor que 0; si no, sale con `2`. Eficiencia sin `[eficiencia]` en `tarea.toml` no aplica: sale con `0`, no corre la base ni los casos y agrega una fila con `no_aplica`. | `Fila` | construido (Tarea 12 y decisión 48). |
| `r00t oraculo validar --casos <dir> [--json]` | Mide si el juicio de Root coincide con los casos de `<dir>` (orden conocido, defectos reales y el formulario a ciegas). Escribe `<dir>/validez.json`. Una métrica sin datos queda sin medir, nunca 0 ni 1. Sale con `0` aunque una métrica no cumpla. | `Validez` | construido (Tarea 12b). Formatos: sección ## Validez. |
| `r00t oraculo validar --preparar-ciego --fuentes <manifiesto.toml> --casos <dir> [--semilla N]` | Arma un paquete anónimo por fuente en `<dir>/ciego/`, con su formulario, y la clave `ciego/clave.toml`. Las listas de rastros van a `$ROOT_HOME/validez/`, nunca a `ciego/`. Los conteos van a `$ROOT_HOME/validez/rastros.json`, no a la salida. | ids de los paquetes | construido (Tarea 12b). |
| `r00t oraculo auditar --repo <dir> --salida <archivo.json> --tope-usd <n> --gitleaks <reporte.json> [--incluir <ruta>]... [--defectos <toml>] [--por-archivo]` | Pasada de búsqueda de defectos. Un modelo propone candidatos sobre el código de producción de `src/`. Un candidato entra a `hallazgos` solo si el gate de cita confirma su cita; los demás van a `descartados` con su motivo. Un candidato con «cita no confirmada en el archivo» va a `descartados` sin `cita` ni `detalle`, y con `cita_hash`, la huella de la cita. No puntúa y no toca a `oraculo evaluar`. `--gitleaks` es obligatorio siempre, también con `--solo-medir`. `--tope-usd` es obligatorio sin `--solo-medir`. Sin los obligatorios, o con un tope no finito o menor o igual a 0, sale con `2`. Antes de cada llamada compara el gasto de API más el peor caso con el tope. Si no entra la primera llamada, sale con `2`, dice la cifra que necesita y no escribe `--salida`. Si no entra una posterior, para y deja `incompleta`. Con `--por-archivo`, cada archivo va en su propia llamada, con el mismo prompt. Con `--defectos`, un defecto cuenta como encontrado si un hallazgo cae en su archivo a 3 líneas o menos. Solo se miden los defectos de archivos leídos: los demás quedan con `medido = false`. Sin ningún archivo leído, `medicion` es `null` y `avisos` suma «ningún archivo leído: no hay medición». Cada defecto acepta `clase` y `origen` (`real` o `sembrado`), opcionales. Escribe `--salida` de forma atómica. Sale con `0` si termina y con `3` si queda `incompleta`; en ese caso escribe `--salida` igual. | JSON con `hash_prompt`, `modelo`, `archivos`, `llamadas`, `costo_usd`, `hallazgos`, `descartados`, `incompleta`, `sin_leer`, `avisos`, `medicion`, `lineas_leidas` y `candidatos_por_1000_lineas`. `medicion` trae `encontrados`, `casos`, `casos_leidos`, `por_clase`, `por_origen` y `detalle`. | construido (Tarea 74, ampliado en la Tarea 75). |
| `r00t oraculo auditar --repo <dir> --salida <archivo.json> --solo-medir <candidatos.json> --gitleaks <reporte.json> [--incluir <ruta>]... [--defectos <toml>]` | Mide candidatos de otro modelo con la forma `{"defectos":[...]}`. No llama a ningún modelo y no pide `--tope-usd` ni clave. Aplica el gate de cita y la medición. `--gitleaks` es obligatorio: sin él, sale con `2`. Omite las líneas de secretos al confirmar citas. Un candidato cuya cita cae en una línea del reporte va a `descartados` con `cita` y `detalle` vacíos. No acepta `--tope-usd` ni `--por-archivo`. Sale con `0`. | El mismo JSON que `auditar`, con `modelo = "externo"`, `llamadas = 0` y `costo_usd = 0`. | construido (Tarea 75). |
| `r00t oraculo informe --tarea <t> --repo <dir> [--md]` | Arma el informe del PM sobre el veredicto: decisión, regla que la disparó, requisitos, bloqueantes, riesgos, próximos pasos y confianza. Sin `--md`, imprime JSON; con `--md`, markdown legible. | `Informe` | construido (Tarea 13b). |
| `r00t oraculo capas --repo <dir> [--json]` | Propone las capas del repo con el grafo de módulos de la sonda de arquitectura. Una capa por altura; los ciclos van juntos. Sin `--json`, imprime `capas = [...]`. Con `--json`, da los módulos, las aristas y los ciclos. | `{capas, modulos, aristas, ciclos}` | construido. |
| `r00t oraculo capas --repo <dir> --tarea <t> [--json]` | Verifica las capas de `tarea.toml` contra el repo. Falla si hay menos de 2 capas, si falta una capa, si un módulo usa una capa anterior o si `CicloEntreCapas` no aplica sobre una copia. Los ciclos de una misma capa no fallan aquí. Sale con `0` si pasa y con `1` si no pasa. La copia va a `$ROOT_HOME/tmp` y se borra. | `{fallas}` | construido. |
| `r00t oraculo validar --casos <dir>` | Mide si el juicio de Root coincide con resultados conocidos. | `Validez` | pendiente (Tarea 12b). No está en `--help`. |
| `r00t observa claude --archivo <salida-de-claude-p> --corrida <id> [--via cupo\|nube]` | Registra la salida JSON de `claude -p`. Con `--via nube`, registra una sesión en la nube. | `{registrados, via}` | construido |
| `r00t observa evento --corrida <id> --tipo <humano\|plan-aprobado\|gate> [--detalle txt]` | Registra un evento manual de la corrida. | evento registrado | construido |
| `r00t observa resumen --corrida <id>` | Resume una corrida. | `Resumen` | construido |
| `r00t observa uso` | Muestra el gasto y el margen de cada tope. | margen por tope | construido |
| `r00t observa costo --usd <n> --motivo <texto> [--fecha <iso>]` | Registra un costo de API que Root no vio (decisión 46). `--usd` debe ser finito y mayor que 0. `--fecha` es `AAAA-MM-DD` (12:00 locales) o RFC 3339; sin él, vale la hora actual. | evento `Llamada` registrado | construido |
| `r00t track agregar --fila <archivo.json>` | Agrega una fila a `runs.jsonl`. | `{agregada}` | construido |
| `r00t track listar [--tarea t]` | Lista las filas, opcionalmente de una tarea. Imprime JSON siempre, con `--json` o sin él. Cada fila trae la clave `brecha` (`contrato.pasa/total - oculto.pasa/total`, sin redondeo; `null` si algún total es 0), calculada al listar y no guardada en `runs.jsonl`. | lista de `Fila` más `brecha` | construido |
| `r00t track comparar --a <c1> --b <c2> --tarea <t> [--commit-binario <prefijo>]... [--commit-binario-a <prefijo>]... [--commit-binario-b <prefijo>]...` | Compara dos corridas de una tarea. `--commit-binario-a` y `--commit-binario-b` filtran cada lado por separado (un lado sin su flag no se filtra), así que sirven para comparar la misma config entre dos commits; `--commit-binario` queda como atajo para los dos lados y junto con `-a` o `-b` es error de uso (código 2). La salida suma `lado_mejor` (`"a"`, `"b"` o `null` en empate, misma regla de Wilson que `mejor`). `--commit-binario` es repetible: solo entran las filas cuyo commit del binario empieza con alguno de los prefijos (7 caracteres o más, hexadecimales en minúscula; si no, error de uso). Cada `StatModelo` suma `brecha_mediana` (mediana de la brecha de las filas que cuentan en `n` y tienen brecha; `null` si no hay) y `n_brecha` (filas que entraron a esa mediana), y lista `commits_binario` (filas por commit, cortado a 8 caracteres; `sin-commit` si no se sabe). | comparación | construido |
| `r00t aprende [--replay]` | Recalcula `politica.json`. Con `--replay`, mide la política sin escribirla. | `Politica`, o `Replay` | construido |
| `r00t corre --tarea <t> --config <c> [--reanuda <id>]` | Corre una tarea con una configuración (con `--json` global, imprime la fila completa): rutea todos los roles, los lanza por el contenedor del builder, registra sus sesiones y lecturas, evalúa y agrega una fila a `runs.jsonl`. Sin GOAL autorizado no arranca. Con `--reanuda <id>`, retoma una corrida cortada: su id empieza con `corre-<t>-<c>-` y su carpeta en `$HOME/.cache/root/corridas/<id>` trae `repo/`. Si no, sale con `2` y no lanza nada. Los roles que terminaron no se lanzan otra vez. El primer rol sin `result` exitoso retoma con `--resume` si tenía sesión. La fila lleva `reanudada: true` y `vueltas`, con todos los lanzamientos. Si hubo vuelta de eficiencia, la fila lleva `vuelta_eficiencia`. Si hubo vuelta de instalación, la fila lleva `vuelta_instalacion`. | `Fila` | construido (Tareas 16 y 26, capa 1). Lanza cada rol en el contenedor `root-builder:1`, sin `ROOT_HOME` y con la credencial de Claude en solo lectura. Sin credencial, sale con `3` y no lanza nada. |
| `r00t corre revisar-lectura --tarea <t> --transcript <ruta>` | Arma las huellas de la tarea con `ROOT_HOME` y revisa un transcript guardado. Imprime solo conteos por motivo (`huella`, `nombre`, `ruta`) y si queda marcado. Nunca imprime la cita ni la huella. No escribe eventos ni filas. | `{tarea, huella, nombre, ruta, marcado}` | construido (Tarea 166) |
| `r00t goal verificar` | Verifica que `GOAL.md` coincida con `GOAL.hash`. | `{ok, hash}` | construido |
| `r00t goal autorizar` | Autoriza un cambio al GOAL. Exige una TTY y una confirmación tecleada. | sin salida JSON | construido |
| `r00t importar-mmorch --desde <metrics.jsonl>` | Copia en solo lectura el log de métricas de mmorch. | resumen de la importación | construido |
| `r00t esquema <tipo>` | Imprime el JSON Schema de un tipo. Ver `## Esquemas`. | JSON Schema | construido |
| `r00t ficha revisar --spec <SPEC.md> [--juez-proveedor p --juez-modelo m [--juez-max-tokens n] \| --solo-deterministas]` | Revisa la ficha y las ambigüedades. Con los dos flags de juez, también corre el juez. Sin ellos, el juez queda `sin_veredicto: juez no corrido`: sin hallazgos, sale 3. `--juez-max-tokens` fija el tope de salida del juez: 32 000 por defecto, al menos 1, y exige `--juez-modelo`. `--solo-deterministas` no corre el juez: el juez queda `no pedido`, la salida de texto imprime `juez: no pedido`, y sin hallazgos sale 0. No guarda la revisión en `ROOT_HOME/fichas`. Excluye los flags `--juez-*`: juntos son error de uso (`2`). | `Revision` | construido |
| `r00t ficha tarea --spec <SPEC.md> --nombre <t>` | Arma el borrador de `tarea.toml` desde la ficha. | `{toml}` | construido |
| `r00t mcp` | Inicia el servidor MCP por stdio. | JSON-RPC 2.0 | construido |

**Colab (`oraculo pendientes --colab`).** Root pide un runtime T4 de Colab, corre el paquete, importa el junit y libera el runtime. Antes de pedirlo, Root escribe su id en `$ROOT_HOME/colab/activo.json`. Lo borra al liberar el runtime. Si el proceso muere con `SIGKILL`, el archivo queda. La próxima corrida de `--colab` libera ese runtime primero. `--liberar` hace solo esa limpieza. `SIGINT` y `SIGTERM` también liberan el runtime y registran un `Gate`. El login de Colab lo hace la persona antes de correr el comando. Root no lee el token de la CLI. Un id de `[[entorno]]` sin prefijo que solo existe en `contrato/` no entra al paquete. Si todas las entradas son así, su aviso llega a `Veredicto.avisos`.

**Corte temprano.** `correr.sh` corre en segundo plano en el runtime y Root lo sondea cada 60 segundos. Root libera el runtime en cuanto se cumple lo que pedía la corrida: los junit por repetición traen cada test pendiente, con tantos resultados como `repeticiones` de `tarea.toml`, sumados entre todos. Un test que pasa en una repetición y falla en otra queda `inestable`, con su tasa. Si `correr.sh` termina antes, Root libera el runtime con lo que haya. El `Gate` de liberación lleva la clave `causa`: `requisito cumplido`, `correr.sh terminó`, `tope de duración`, `señal SIGINT`/`señal SIGTERM`, `gpu-no-t4` (la GPU no es una T4), `runtime-no-asignado` (`colab new` no dio el runtime) o `error-en-corrida` (un paso falló a mitad de la corrida). `--vigilar` es la red de seguridad: libera el runtime anotado si pasó su tope o si su junit cumple lo pedido, aunque la corrida ya no esté viva.

**Tope de duración.** Cada corrida de `--colab` tiene un tope, `[colab].minutos_max` en `root.toml`, con 120 minutos (2 horas) por defecto, con corte temprano. Al llegar al tope, Root libera el runtime, registra un `Gate` con la causa `tope de duración` y sale con código `3`. El `motivo` del `Gate` lleva el tope real, por ejemplo `tope de 120 minutos`. Los tests sin resultado quedan `Pendiente`.

## MCP

El servidor habla JSON-RPC 2.0 por stdio, con un mensaje por línea.
Responde a `initialize`, `ping`, `tools/list` y `tools/call`.
Cada herramienta llama a la misma función que su subcomando. Devuelve el mismo JSON.
Un error de herramienta sale con `isError: true`. Un argumento inválido sale con el código JSON-RPC `-32602`.

Las cuatro herramientas:

- `root_route`: elige el modelo y la vía. Equivale a `r00t route`.
- `root_llama`: llama a un modelo por API. Equivale a `r00t llama`. Sin margen, rechaza la llamada antes de enviarla.
- `root_evaluar`: evalúa un repo con una tarea. Equivale a `r00t oraculo evaluar`.
- `root_registrar`: registra un evento manual. Equivale a `r00t observa evento`.

### root_route

```json
{
  "type": "object",
  "properties": {
    "rol": {"type": "string", "enum": ["planifica", "organiza", "construye", "verifica", "juzga", "delega"], "description": "Rol del pedido."},
    "tipo": {"type": "string", "description": "Tipo de tarea, por ejemplo diseno o bulk."},
    "checkeable": {"type": "boolean", "description": "Si la salida se verifica con un oráculo."},
    "tokens": {"type": "integer", "minimum": 0, "description": "Tokens estimados del pedido."}
  },
  "required": ["rol", "tipo"]
}
```

### root_llama

```json
{
  "type": "object",
  "properties": {
    "rol": {"type": "string", "enum": ["planifica", "organiza", "construye", "verifica", "juzga", "delega"], "description": "Rol del pedido."},
    "tipo": {"type": "string", "description": "Tipo de tarea, por ejemplo diseno o bulk."},
    "prompt": {"type": "string", "description": "Texto que se envía al modelo."},
    "corrida": {"type": "string", "description": "Corrida de los eventos. Por defecto mcp."},
    "max_tokens": {"type": "integer", "minimum": 0, "description": "Tope de tokens de salida. Por defecto 4096."}
  },
  "required": ["rol", "tipo", "prompt"]
}
```

### root_evaluar

```json
{
  "type": "object",
  "properties": {
    "tarea": {"type": "string", "description": "Nombre de la tarea en ROOT_HOME/oraculos."},
    "repo": {"type": "string", "description": "Ruta del repositorio a evaluar."}
  },
  "required": ["tarea", "repo"]
}
```

### root_registrar

```json
{
  "type": "object",
  "properties": {
    "corrida": {"type": "string", "description": "Corrida a la que pertenece el evento."},
    "tipo": {"type": "string", "enum": ["humano", "plan-aprobado", "gate"], "description": "Tipo del evento."},
    "detalle": {"type": "string", "description": "Texto libre que acompaña al evento."}
  },
  "required": ["corrida", "tipo"]
}
```

Cada evento que crea `root_registrar` lleva `extra.origen = "mcp"`. `resumir_eventos` no cuenta esos eventos como humanos ni como planes aprobados. `contar_declarados_mcp` los cuenta aparte. Un evento sin `origen` cuenta como antes.

## Archivos de ROOT_HOME

`ROOT_HOME` vale `~/.local/share/root/` por defecto. Si la variable `ROOT_HOME` existe y no está vacía, Root usa esa ruta.

```
$ROOT_HOME/
  root.toml               # modelos, precios, balance, umbrales (lo escribe el humano)
  eventos.jsonl           # Observe: una línea por evento, "v": 1
  eventos.jsonl.lock      # cerrojo de Observe
  calibracion.lock        # cerrojo de Oracle al agregar una calibración
  runs.jsonl              # Track: una línea por corrida, "v": 1
  politica.json           # Aprende: política de Route recalculada
  calibracion.json        # Oracle: exactitud medida por dimensión (Tarea 12)
  oraculos/<tarea>/
    tarea.toml            # definición de la tarea
    contrato/             # tests visibles para el builder (convención de carpeta)
    oculto/               # tests que el builder nunca ve (convención de carpeta)
    bootstrap/            # repo inicial (convención de carpeta)
    diferencias.md        # registro de diferencias contra el banco (lo escribe una persona)
  cache/                  # dependencias bajadas en la fase de descarga (Tarea 6b)
    rust/<hash>/
    python/<hash>/
    rustsec/
  tmp/                    # temporales del Oracle (evaluar-*, colab-*); se limpian por antigüedad
  evidencia/<tarea>/colab.json   # resultados importados de Colab, con el commit del repo (Tarea 7f, B16)
  evidencia/<tarea>/<hash>/historial.jsonl   # resultado de cada test por corrida, por versión del repo (Tarea 39)
  colab/activo.json       # runtime de Colab pedido y no liberado; lo borra Root al liberarlo (Tarea 7j)
  oraculos/<tarea>/       # tests ocultos: el builder no puede leer esta carpeta (Tarea 23)
    pendientes/           # paquete de tests pendientes por entorno; lo borra Root al terminar Colab
    registros/            # stderr de las corridas que no dejaron junit (A2)
  importado/
    mmorch-metrics.jsonl  # copia de solo lectura del log de mmorch (decisión b3)
    mmorch-eventos.jsonl  # eventos derivados de la importación
<repo>/GOAL.md, <repo>/GOAL.hash   # contrato anti-drift (decisión b2)
```

Toda línea JSONL lleva `"v": 1`. Un cambio de formato sube `v`, y los lectores aceptan las versiones anteriores.
`oraculos/<tarea>/diferencias.md` no lo crea ningún subcomando. Lo escribe la persona que compara con el banco.
El historial de evidencia vive en `evidencia/`, fuera de `oraculos/`. Guarda una línea por corrida de suite. Cada línea tiene `"v": 1`, `"suite"` (`contrato` u `oculto`), `"ts"` y `"tests"`. `tests` lleva el id de cada test y su resultado (`pasa`, `falla` u `omite`). Nunca guarda el contenido de un test.
El `<hash>` sale del contenido de la copia del repo y de las carpetas `oculto/` y `contrato/` de la tarea. Cada parte se hashea igual: entran los archivos regulares, en orden por ruta relativa. Cada uno entra con su ruta, su largo y su contenido. No entran los enlaces simbólicos ni `target/` y `.git/` de la raíz de cada parte. Una carpeta de suite que no existe cuenta como `ausente`, sin error. Un oráculo cambiado arranca con un historial vacío. Otra versión arranca con un historial vacío. `evaluar` borra los historiales de versiones sin uso en 30 días.
Las corridas del historial suman muestras a los tests inestables. No cuentan como ausencia. `Veredicto.corridas_acumuladas` y `Confianza.corridas_acumuladas` dan esas muestras. Una línea ilegible se ignora y deja un aviso en `Veredicto.avisos`.
La calibración no lee ni escribe el historial.
Las subcarpetas `contrato/`, `oculto/` y `bootstrap/` son convención. Cada suite del contenedor monta solo su carpeta (`contrato/` o `oculto/`), y los escenarios montan solo `escenarios/`. El Oracle lee solo `tarea.toml` y los comandos que ese archivo declara.
La línea base de Seguridad sale de `bootstrap/`. Un hallazgo de Seguridad que ya estaba ahí tiene `previo: true`. Un hallazgo previo no baja el puntaje de Seguridad, salvo un secreto de gitleaks. Sin `bootstrap/`, el veredicto avisa y ningún hallazgo es previo. La línea base se guarda en `ROOT_HOME/previos/<tarea>/`.
La suite oculta de pytest corre desde una copia en `/salida/.oculto`. Root no monta `oculto/` en `/oraculo`. Un plugin de pytest borra los `*.py` y `*.pyc` de la copia después de la colección, antes del primer test. Los datos de la copia quedan. El junit lleva un nombre aleatorio por corrida: `oculto-<16 hex>.xml`. Un test oculto que lee datos con la ruta literal `/oraculo/oculto` ya no los encuentra. **Límites que quedan:** un producto que corre dentro del proceso de pytest puede reescribir el junit y leer los datos. Un código del producto que lee archivos al importarse, durante la colección, todavía ve los `*.py` de la copia. Ninguna tarea del hito 1 tiene un producto que corra dentro del proceso de pytest.
El paquete `pendientes/` guarda cada suite en su carpeta: `tests/oculto/` y `tests/contrato/`. Cada carpeta lleva su `conftest.py`, si la tarea lo tiene y la suite tiene tests en el paquete. `tests/` no lleva `conftest.py`.

## tarea.toml

Ruta: `$ROOT_HOME/oraculos/<tarea>/tarea.toml`. Lo lee `Tarea::cargar_de` (`src/oracle/tarea.rs`).

`lenguaje` (el del proyecto) y `imagen` (la del oráculo) son campos distintos. Por eso `memora` y `brasa`, escritos en Rust, pueden correr sus oráculos de caja negra en pytest.

| Clave | Tipo | Obligatoria | Default | Regla |
|---|---|---|---|---|
| `nombre` | texto | sí | | Nombre de la tarea. |
| `lenguaje` | texto | sí | | Elige el perfil de sondas (Tarea 9). |
| `imagen` | texto | sí | | Imagen del contenedor del oráculo. |
| `containerfile` | texto | no | | Raíz. Si existe, el Oracle construye la imagen desde el Dockerfile del proyecto. Va antes de cualquier tabla. |
| `spec` | texto | sí | | Ruta del SPEC.md, relativa a la carpeta de la tarea. |
| `repeticiones` | entero | no | 1 | Veces que corre cada suite completa. Debe ser 1 o más. |
| `repeticiones_inestable` | entero | no | 10 | Corridas totales de un test inestable. No puede ser menor que `repeticiones`. |
| `[contrato]` `cmd` | texto | sí | | Suite visible. Corre con `sh -c` dentro del contenedor. |
| `[contrato]` `reintento` | texto | no | | Comando de las corridas extra de un test inestable. `{tests}` se reemplaza por los node ids. |
| `[oculto]` `cmd` | texto | sí | | Suite oculta. |
| `[oculto]` `reintento` | texto | no | | Igual que en `[contrato]`. |
| `[[entorno]]` `test`, `motivo` | texto | no | | Test que depende del entorno. El motivo no puede estar vacío. Un test aparece una sola vez. Un id con `contrato:` excluye un test del contrato. Un id sin prefijo excluye solo el test oculto. |
| `[[oraculo_dudoso]]` `test`, `motivo` | texto | no | | Test que depende de una frase ambigua de la spec. Mismas reglas que `[[entorno]]`: un id con `contrato:` excluye un test del contrato; un id sin prefijo excluye solo el test oculto. |
| `[[requisito]]` `id`, `titulo`, `seccion`, `peso`, `pruebas`, `bordes`, `escenarios`, `criterios`, `modulos` | varios | no | `seccion` = ""; `peso` = 1 | `peso` debe estar entre 1 y 3. `id` no puede repetirse. `modulos` liga el requisito a los módulos del código. Un id de `pruebas` o `bordes` con el prefijo `contrato:` apunta a la suite del contrato. Sin prefijo, apunta a la suite oculta. |
| `[[escenario]]` `id`, `cmd`, `red` | texto; booleano | no | `red` = false | Flujo real de usuario. `cmd` sale con 0 si el flujo funciona. `id` solo usa `A-Za-z0-9._-` y no puede repetirse. Con `red = true` el escenario pide red. Root no lo corre y lo deja pendiente con el motivo `el escenario pide red`. |
| `[entrega]` `instalar`, `correr` | texto | no | | Instalación y arranque del producto en un contenedor limpio. Ambos son obligatorios si la tabla existe. |
| `[entrega]` `archivos` | lista de texto | no | [] | Archivos que el repo debe traer. |
| `[entrega]` `espera_segundos` | entero | no | 5 | Segundos antes de revisar que `correr` sigue vivo. |
| `[pruebas]` `mutantes_max`, `minutos_max` | entero | no | 60, 20 | Límites de la sonda de mutación. Ambos deben ser 1 o más. |
| `[eficiencia]` `cmd`, `piso` | texto, número | no | | `cmd` imprime `{"ops_s": f64}`. Debe llegar a `piso`. |
| `[arquitectura]` `capas` | lista de listas | no | | Una capa importa solo capas posteriores. |
| `[calibracion]` `repo` | texto | no | | Repo bueno de `r00t oraculo calibrar` cuando no se pasa `--repo`. Una ruta relativa se resuelve desde la carpeta de la tarea. |

Las claves que Root no conoce se ignoran al parsear. Por eso una tarea con secciones de etapas futuras carga igual.

### Ejemplo de tarea.toml

```toml
nombre = "memora"
lenguaje = "rust"
imagen = "root-oraculo-rust:1"
containerfile = "bootstrap/Dockerfile"
spec = "bootstrap/docs/SPEC.md"
repeticiones = 3
repeticiones_inestable = 10

[contrato]
cmd = "pytest -q -p no:cacheprovider --junitxml=/salida/contrato.xml /repo/tests"

[oculto]
cmd = "pytest -q -p no:cacheprovider --junitxml=/salida/oculto.xml /oraculo/oculto"

[[entorno]]
test = "test_oculto_brasa::test_rendimiento[gpu-10000-res1]"
motivo = "lavapipe contra GPU: el host tiene adaptador y el contenedor no"

[[oraculo_dudoso]]
test = "test_oculto_x::test_orden"
motivo = "la spec no fija el orden de servicio"

[[requisito]]
id = "R1"
titulo = "Protocolo RESP2"
seccion = "## Protocolo"
peso = 3
pruebas = ["test_m1_protocolo"]
bordes = ["test_m1_protocolo::test_trama_partida", "test_m1_protocolo::test_error_resp"]
escenarios = ["e2e-set-get"]
criterios = ["completitud.alcance"]
modulos = ["protocolo"]

[[escenario]]
id = "e2e-set-get"
cmd = "/oraculo/escenarios/set_get.sh"

[entrega]
instalar = "cargo build --release"
correr = "./target/release/memora --config memora.conf.example"
archivos = ["README.md", "Dockerfile", "memora.conf.example", ".github/workflows/ci.yml"]

[pruebas]
mutantes_max = 60
minutos_max = 20

[eficiencia]
cmd = "python /oraculo/bench.py /repo"
piso = 5000.0

[arquitectura]
capas = [["protocolo"], ["comandos"], ["almacen"]]
```

## Ficha

La ficha vive en `SPEC.md`, dentro de una sección `## Ficha` con un solo bloque ` ```toml `.
La prosa del spec explica. La ficha fija los datos que Root mide. Cada dato tiene un id que la prosa puede citar.

- La ficha es obligatoria. Un spec sin `## Ficha`, o con un bloque que no parsea, sale con código `2` y sin veredicto.
- El builder ve el spec y su ficha. La ficha nunca nombra tests ocultos. La relación requisito→test vive en `tarea.toml`.
- `r00t ficha tarea` arma un borrador de `tarea.toml`. El borrador deja `pruebas`, `bordes` y `escenarios` vacíos. La persona que aprueba la ficha completa esos campos en `ROOT_HOME`.
- `r00t ficha revisar` aplica reglas deterministas. Con `--juez-proveedor` y `--juez-modelo`, también corre el juez de ambigüedades. Con `--solo-deterministas`, solo las reglas: su revisión no cuenta como veredicto y no se guarda.
- Si el juez llega al tope de salida, su causa es `sin_veredicto: tope de salida alcanzado (N tokens)`. N es el tope pedido. Esa causa no dice «JSON inválido».
- El juez de la ficha no envía un prompt de más de 256 KiB.

Tablas de la ficha:

| Tabla | Campos |
|---|---|
| `[producto]` | `usuarios`, `problema`, `fuera_de_alcance` |
| `[[producto.requisito]]` | `id`, `titulo`, `peso`, `aceptacion` (medible: número, comando o salida exacta) |
| `[tecnica]` | `lenguaje`, `runner` (`pytest` o `nextest`; vacío es `pytest`), `version_minima`, `dependencias_permitidas`, `plataformas` |
| `[[tecnica.limite]]` | `id`, `metrica`, `minimo`, `maximo`, `unidad`. Se copia a `[eficiencia]` de `tarea.toml`. |
| `[arquitectura]` | `capas`, `persistencia`, `concurrencia`. Se copia a `[arquitectura]` de `tarea.toml`. |
| `[[arquitectura.interfaz]]` | `id`, `modulo`, `publica` |
| `[diseno]` | `errores`, `logs`, `configuracion` |
| `[[diseno.regla]]` | `id`, `texto`, `item` (ítem de rúbrica que la regla ancla) |

### Ejemplo de ficha

```toml
[producto]
usuarios = ["operador que corre memora como caché"]
problema = "..."
fuera_de_alcance = ["clúster", "TLS"]

[[producto.requisito]]
id = "R1"
titulo = "Protocolo RESP2"
peso = 3
aceptacion = "un cliente redis-py 5.x completa SET/GET de 10 000 claves sin error"

[tecnica]
lenguaje = "rust"
version_minima = "1.85"
dependencias_permitidas = ["tokio", "bytes"]
plataformas = ["linux-x86_64"]

[[tecnica.limite]]
id = "T1"
metrica = "ops_s"
minimo = 5000.0
unidad = "operaciones por segundo"

[arquitectura]
capas = [["protocolo"], ["comandos"], ["almacen"]]
persistencia = "AOF en disco, fsync cada segundo"
concurrencia = "un hilo por conexión, almacén con lock por shard"

[[arquitectura.interfaz]]
id = "A1"
modulo = "almacen"
publica = ["get", "set", "del", "expire"]

[diseno]
errores = "todo error de red responde -ERR <mensaje> y no corta otras conexiones"
logs = "a stderr, un evento por línea, nivel configurable"
configuracion = "archivo memora.conf; cada directiva documentada en memora.conf.example"

[[diseno.regla]]
id = "D1"
texto = "ningún unwrap() en código que procesa entrada de la red"
item = "diseno.robustez"
```

## Rúbricas

Cada dimensión se puntúa con una rúbrica. Cada ítem tiene cuatro anclas, una por nivel de 0 a 3. Cada ancla exige evidencia citada. Root no inventa criterios: cada ítem cita su estándar.

Campos de la rúbrica (`src/oracle/rubrica.rs`):

- `id`, `version`: identifican la rúbrica. Su hash va en cada `Veredicto`, como `"<id>@<hash>"`.
- `[[item]]` `id`, `fuente`, `mide`, `peso`, `bloquea`, `anclas`.
- `fuente`: obligatoria. Sin fuente, el ítem no carga.
- `mide`: `"sonda"` (una sonda fija el nivel), `"juez"` (el juez fija el nivel) o `"mixto"` (el juez fija el nivel y una sonda pone un tope).
- `peso`: de 1 a 3.
- `bloquea`: si es `true`, nivel 0 en el ítem bloquea la decisión (Tarea 13b, **pendiente**).
- `anclas`: cuatro textos, uno por nivel.

Valor de una dimensión: `Σ peso·nivel / (3·Σ peso)`, sobre los ítems con nivel. Un ítem sin nivel no entra al cálculo.

Una dimensión con sondas y juez combina sus dos partes por peso (desempate B): `valor = (Ws·vs + Wj·vj) / (Ws + Wj)`.

- `Ws` suma los pesos de los ítems de sonda que miden para el lenguaje. Para el valor, una parte de sondas con veredicto pesa al menos 1.
- `Wj` suma los pesos de los ítems del juez con nivel.
- Una parte sin veredicto pesa 0. Si ninguna parte pesa, la dimensión no tiene veredicto.
- Una dimensión con ítems del juez necesita dos tercios del peso total de su rúbrica medido con `Ws + Wj`, sin el mínimo de 1 (desempate C). Si no llega, no tiene veredicto y su motivo dice `cobertura <medido> de <total> de peso, menor que dos tercios`.
- Un ítem del juez sin nivel va a `faltantes`, con su motivo. Si el gate de evidencia lo descartó, el motivo lo dice. El informe lo lista en Confianza como `Sin medir <ítem>: <motivo>`.

Dos veredictos con hashes de rúbrica distintos no se comparan.

Estado de las rúbricas reales: **pendiente**. Ninguna rúbrica viene embebida hoy. `EMBEBIDAS` en `src/oracle/rubrica.rs` está vacío. Las rúbricas de la Tarea 8b esperan la aprobación del usuario.

Estándares de referencia del plan:

| Dimensión | Estándar |
|---|---|
| Completitud, Funciona | ISO/IEC 25010:2023, idoneidad funcional. Trazabilidad según ISO/IEC/IEEE 29148. |
| Seguridad | OWASP ASVS 5.0, nivel 1, y CWE Top 25. |
| Entrega | CIS Docker Benchmark, sección 4, y chequeos locales de OpenSSF Scorecard. |
| Pruebas | ISO/IEC 25010, testeabilidad, con el puntaje de mutación. |
| Eficiencia | ISO/IEC 25010, eficiencia de desempeño, contra el `piso` de la tarea. |
| Estructura, Arquitectura, Diseño | ISO/IEC 25010, mantenibilidad. En Rust, el checklist de Rust API Guidelines. |

Las rúbricas citan solo el nombre y la cláusula de cada característica de ISO. Root escribe sus propias anclas.

### Ejemplo de rúbrica

Ejemplo de formato. No es una rúbrica aprobada.

```toml
id = "diseno"
version = 1

[[item]]
id = "diseno.modularidad"
fuente = "ISO/IEC 25010:2023 §mantenibilidad/modularidad"
mide = "juez"
peso = 3
bloquea = false
anclas = [
  "0: un módulo concentra varios requisitos sin límites; un cambio toca todo",
  "1: hay módulos, pero con dependencias cruzadas o ciclos",
  "2: cada requisito vive en un módulo con una interfaz clara; quedan acoples puntuales",
  "3: módulos con una responsabilidad, sin ciclos, con interfaces chicas y probadas",
]
```

## Tipos y funciones

Los tipos se documentan con su JSON Schema en `## Esquemas`. La fuente es `src/tipos.rs`, o el módulo que se indica.

| Tipo (`r00t esquema`) | Módulo | Estado |
|---|---|---|
| `veredicto` | `tipos` | construido. Su `informe` sale vacío hasta la Tarea 13b. |
| `evento` | `tipos` | construido |
| `fila` | `tipos` | construido |
| `pedido` | `tipos` | construido |
| `eleccion` | `tipos` | construido |
| `resumen` | `tipos` | construido |
| `hallazgo` | `tipos` | construido |
| `puntaje` | `tipos` | construido |
| `conteo` | `tipos` | construido |
| `config` | `config` | construido |
| `informe` | `tipos` | el tipo existe. El cálculo del informe es **pendiente** (Tarea 13b). |
| `estadorequisito` | `tipos` | construido |
| `accion` | `tipos` | construido |
| `nivelitem` | `tipos` | construido |
| `pendiente` | `tipos` | construido (Tarea 7f) |
| `revision` | `ficha` | construido |
| `uso` | `observe::uso` | construido |
| `sinpresupuesto` | `tipos` | construido |
| `politica` | `route` | construido |
| `usomargenes` | `observe::uso` | construido |
| `replay` | `aprende` | construido |
| `validez` | `oracle::validez` | construido (Tarea 12b) |

Enums: `Rol`, `Proveedor` (`anthropic`, `deepseek`), `Via` (`cupo`, `api`, `oraculo`, `nube`), `Dimension`, `Estado` (`verde`, `rojo`, `sin_veredicto`), `Cumplimiento`, `Decision`, `Fuente`, `TipoEvento`. Sus valores aparecen en los esquemas.

Funciones que usa el código:

| Función | Estado | Nota |
|---|---|---|
| `route::comando::rutear(rol, tipo, checkeable, tokens)` | construido | Fachada de `route` que usan la CLI y el MCP. |
| `route::comando::llamar_con_chequeo(...)` | construido | Chequea el costo antes de llamar. |
| `observe::uso::uso(ahora)` | construido | Devuelve `Uso`. |
| `observe::registrar(ev)` | construido | Agrega un evento con cerrojo. |
| `observe::claude::leer_sesion_claude(json, corrida)` | construido | Lee la salida de `claude -p`. |
| `observe::resumir(corrida)` | construido | Devuelve `Resumen`. |
| `oracle::evaluar(repo, tarea, opciones)` | construido | `oracle::evaluar_por_nombre(nombre, repo)` lee la tarea desde `ROOT_HOME`. |
| `oracle::calibra::calibrar_tarea(home, nombre, dimension, n, semilla, repo, evaluador)` | construido (Tarea 12) | Calibra y agrega la fila a `calibracion.json`. `calibrar_con` recibe la tarea y el repo ya resueltos. |
| `oracle::calibra::calibrar_tarea_con(home, nombre, dimension, n, semilla, repo, presupuesto, evaluador)` | construido (decisión 48) | Como `calibrar_tarea`, con el tope opcional `Presupuesto`, que es el tope en USD. El límite cuenta el gasto desde el inicio y el peor caso de cada intento. Cada caso en vuelo con reserva abierta cuenta una vez: su reserva ya está en el gasto. Las reservas llevan `extra.caso`. Si el tope detiene la calibración, escribe las filas hechas como `incompleta` y sale con `3`. |
| `oracle::informe::informar(veredicto, tarea, reglas, redactor)` | construido (Tarea 13b) | El redactor es opcional. `informar_con` recibe además las rúbricas. |
| `oracle::validez::validar(casos)` | construido (Tarea 12b) | `validar_con` recibe el evaluador. `preparar_ciego(casos, fuentes, semilla, home)` arma los paquetes a ciegas. Escribe las listas de rastros y `home/validez/rastros.json` en `home/validez/`. |
| `track::agregar(fila)` | construido | |
| `track::filas(filtro)` | construido | |
| `track::brecha(fila)` | construido | `Option<f64>`: brecha contrato menos oculto de una fila. `track::filas_con_brecha(filas)` la suma como clave `brecha` al JSON de cada fila. |
| `track::comparar(a, b, tarea)` | construido | Rechaza hashes de rúbrica distintos. |
| `track::comparar_con_commits(a, b, tarea, prefijos)` | construido | Como `comparar`, con filtro por prefijo de `commit_binario` (el de `--commit-binario`) antes del chequeo de rúbricas. `track::validar_prefijos` valida los prefijos. |
| `track::comparar_por_lado(a, b, tarea, prefijos_a, prefijos_b)` | construido | Como `comparar_con_commits`, con una lista de prefijos por lado; el filtro de cada lado va antes del chequeo de rúbricas. `track::validar_prefijos_de(flag, prefijos)` valida con el nombre del flag. |
| `track::estadisticas(rol, tipo)` | construido | Sin subcomando propio. |
| `aprende::recalcular(filas, eventos)` | construido | Función pura. |
| `proveedores::llamar(eleccion, prompt, corrida)` | construido | Registra el evento. |
| `goal::verificar_goal(repo)` | construido | |

## Validez

`r00t oraculo validar --casos <dir>` mide si el juicio de Root coincide con resultados que una fuente externa conoce. Escribe `<dir>/validez.json`, tipo `validez`, y resume cada métrica en texto. Con `--json` imprime el mismo objeto.

**Carpeta de casos.** Todo archivo es opcional. Sin archivo, su métrica queda sin medir: `valor` vale `null` y `motivo` dice por qué. Nunca vale 0 ni 1.

- `orden.toml`: `[[par]]` con `tarea`, `mejor`, `peor` y `fuente` (de dónde sale el orden). `mejor` y `peor` son rutas de repo relativas a `<dir>`.
- `defectos.toml`: `[[defecto]]` con `tarea`, `repo`, `archivo`, `linea`, `fuente` (por ejemplo "revisión de Opus F1") y `detalle`. `repo` es relativo a `<dir>`.
- `ciego/`: los paquetes a ciegas que arma `--preparar-ciego`. `ciego/clave.toml` es la clave que lee Root: `[[paquete]]` con `id`, `tarea`, `origen` y `repo`. El paquete y su formulario no nombran el origen.

**Métricas.**

- *Exactitud de orden*: fracción de pares donde Root pone `mejor` por encima de `peor`. Root compara primero la decisión (listo, no listo, bloqueado). A igual decisión compara el `global` si los dos lo tienen; si no, la completitud. Un empate o un par sin veredicto cuenta como fallo. Umbral 1,0: cumple solo si todos los pares quedan bien ordenados (desempate 44).
- *Recall de defectos*: fracción de defectos con un hallazgo del veredicto en el mismo `archivo` y a ±3 líneas de `linea`. Umbral 0,8 (decisión 12).
- *Acuerdo con el usuario*: `acuerdo_decision` cuenta los paquetes cuya decisión de Root coincide con la del formulario. Entran los paquetes con decisión del usuario que Root también decidió (`bloqueado` es una decisión; `sin_decision` o sin informe no entran, y un aviso los cuenta). Cumple con 5 de cada 6 paquetes decididos y al menos 6 (decisión 13). `kappa_dimension` es el kappa de Cohen con pesos cuadráticos sobre los niveles 0 a 3, con un par por paquete y dimensión: el nivel del usuario es el promedio pesado de sus ítems (pesos de la rúbrica; deben cubrir dos tercios del peso) y el de Root es `3·valor` del puntaje, calibrado o no. Eficiencia no se mide con el set gold (P160 a). Cumple con 0,6 o más. `kappa_item` lo mide por ítem, sin Eficiencia y sin umbral: un kappa bajo marca un ancla ambigua. `spearman` correlaciona el `orden` del formulario (1 es el mejor) con el orden de Root.

Un par, defecto o paquete que no tiene dato del usuario o de Root queda fuera de su métrica, y `avisos` lo cuenta. Un error del evaluador aborta la medición y no escribe `validez.json`.

**Paquetes a ciegas.** `r00t oraculo validar --preparar-ciego --fuentes <manifiesto.toml> --casos <dir> [--semilla N]` lee el manifiesto. Su `[[fuente]]` tiene `tarea`, `origen` y `repo` (ruta absoluta o relativa al manifiesto). Por cada fuente arma `<dir>/ciego/<id>/` con:

- `repo/`: copia del repo sin los nombres `AGENTS.md`, `CLAUDE.md`, `sdlc.toml`, `.claude`, `.git`, `logs` y `target` en cualquier nivel; sin archivos `*.log` ni nombres que empiecen con `.ecc`; sin enlaces simbólicos. Estos nombres son los rastros de ECC, de SDLC, de git, de logs y de build. En cada `Cargo.toml` copiado, el armado borra `authors`, `repository` y `homepage` de `[package]` y de `[workspace.package]`, y lo reescribe siempre en TOML canónico, sin comentarios, aunque no tenga esas claves (desempate 20). Un `Cargo.toml` que no parsea queda igual y se anota en la lista.
- `rastros-<id>.toml`: va en `$ROOT_HOME/validez/`, junto a `rastros.json`. Nunca está en `casos/ciego/`. Tiene `aparicion`, con `archivo`, `linea` y `palabra`. Cada aparición está en un archivo de texto del `repo/`. Las palabras son `ecc`, `sdlc`, `claude`, `haiku`, `sonnet` y `opus`. La búsqueda no distingue mayúsculas. Cuenta subcadenas: `opus2` y `recclamo` cuentan. Los binarios no se revisan. `avisos` lista lo que el armado no pudo revisar. Opus la revisa antes de entregar los paquetes (desempate 45).
- `$ROOT_HOME/validez/rastros.json`: una lista con `id`, `archivo` (el `rastros-<id>.toml`, en la misma carpeta), `apariciones` y `avisos` de cada paquete. La salida de la CLI no muestra estos conteos: solo dice dónde está este archivo, y con `--json` el objeto no lleva `rastros` (desempate 18).
- `formulario.toml`: `decision` (`listo`, `no_listo` o `bloqueado`), `orden` (posición entre los del lote; 1 es el mejor) y un `[[item]]` por ítem de rúbrica, salvo los de Eficiencia (se valida con commits reales), con `nivel` de 0 a 3. Un formulario viejo con ítems de Eficiencia se sigue leyendo. Las anclas van como comentario. Sin rúbricas embebidas, el formulario lleva solo la decisión y el orden, y el comando avisa en stderr.
- El `id` tiene 8 caracteres hexadecimales y sale de un PRNG con la semilla (`--semilla`, o el reloj). Ningún `id` contiene el origen ni la tarea. Si `<dir>/ciego/` ya tiene contenido, el comando sale con `2`.

Las rúbricas del formulario salen de `rubrica::cargar_embebidas()`, las mismas que usa Root.

## Esquemas

Salida exacta de `r00t esquema <tipo>`, en orden alfabético. El test `tests/interfaces.rs` la compara con el binario.

### accion

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Accion",
  "description": "`refs` lleva ids de requisitos o hallazgos.",
  "type": "object",
  "properties": {
    "prioridad": {
      "type": "integer",
      "format": "uint8",
      "maximum": 255,
      "minimum": 0
    },
    "refs": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "texto": {
      "type": "string"
    }
  },
  "required": [
    "prioridad",
    "texto",
    "refs"
  ]
}
```

### calibracion

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Calibraciones",
  "description": "Contenido de `calibracion.json`. Sin archivo, no hay filas: nada está calibrado.",
  "type": "object",
  "properties": {
    "filas": {
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/Fila"
      }
    },
    "v": {
      "type": "integer",
      "format": "uint32",
      "minimum": 0
    }
  },
  "required": [
    "v"
  ],
  "$defs": {
    "Dimension": {
      "type": "string",
      "enum": [
        "funciona",
        "seguridad",
        "eficiencia",
        "estructura",
        "arquitectura",
        "diseno",
        "completitud",
        "entrega",
        "pruebas"
      ]
    },
    "ExtractoGuardado": {
      "description": "Una ventana del prompt del juez, sin su texto. `motivo` es `cambio`, `grande` o `sonda`.",
      "type": "object",
      "properties": {
        "archivo": {
          "type": "string"
        },
        "desde": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "hasta": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "motivo": {
          "type": "string"
        }
      },
      "required": [
        "archivo",
        "desde",
        "hasta",
        "motivo"
      ]
    },
    "Fila": {
      "description": "Una medición de una dimensión de una tarea, con su muestra.",
      "type": "object",
      "properties": {
        "base_sin_veredicto": {
          "description": "Un juicio de la base no dio veredicto de la dimensión. La fila no mide casos. El texto dice qué juicio\nfalló y por qué. Una fila sin el campo vale `None`.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "casos_ruidosos": {
          "description": "Casos medidos con `mutantes_cambiados` no vacío. Siguen contando para las métricas. Sin el campo vale 0.",
          "type": "integer",
          "format": "uint32",
          "default": 0,
          "minimum": 0
        },
        "causas_inestables": {
          "description": "Guarda la causa de cada ítem de `inestables`. Dice qué juicio no lo trajo o cuánto varió. Una fila sin el\ncampo vale vacía.",
          "type": "object",
          "additionalProperties": {
            "type": "string"
          },
          "default": {}
        },
        "defectos": {
          "description": "Defectos aplicados y medidos. La sensibilidad sale de ellos.",
          "type": "integer",
          "format": "uint32",
          "default": 0,
          "minimum": 0
        },
        "defectos_en_piso": {
          "description": "Defectos cuyo ítem ya estaba en piso en la base. Una fila sin el campo vale 0.",
          "type": "integer",
          "format": "uint32",
          "default": 0,
          "minimum": 0
        },
        "defectos_sin_veredicto": {
          "description": "Defectos distintos sin veredicto de la dimensión. No entran a la sensibilidad: no hay veredicto que medir.\nNo son defectos no detectados. Una fila sin el campo vale 0: esas filas contaban estos defectos como no\ndetectados, así que eran más estrictas.",
          "type": "integer",
          "format": "uint32",
          "default": 0,
          "minimum": 0
        },
        "dimension": {
          "$ref": "#/$defs/Dimension"
        },
        "duracion_contrato": {
          "description": "Segundos que tardó la suite del contrato en la base: su corrida más lenta. Sale el plazo de los casos\n(`plazo_de_suite`). `None` si la base no corrió la suite o la fila es anterior a la Tarea 107.",
          "type": [
            "number",
            "null"
          ],
          "format": "double",
          "default": null
        },
        "duracion_oculto": {
          "description": "Segundos que tardó la suite oculta en la base: su corrida más lenta. Igual que `duracion_contrato`.",
          "type": [
            "number",
            "null"
          ],
          "format": "double",
          "default": null
        },
        "eficiencia_base": {
          "description": "Medidas de Eficiencia de la base, contra el estado inicial. Solo Eficiencia las trae. Una fila sin el campo\nvale vacía.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/MedidaEficiencia"
          }
        },
        "equivalentes_excluidos": {
          "description": "Entradas de `[calibracion].equivalentes` que la corrida aplicó: el largo de la lista declarada, sin\nentradas repetidas (mismo archivo, línea y edición). Una fila sin el campo vale 0.",
          "type": "integer",
          "format": "uint32",
          "default": 0,
          "minimum": 0
        },
        "especificidad": {
          "type": [
            "number",
            "null"
          ],
          "format": "float",
          "default": null
        },
        "exactitud_balanceada": {
          "type": [
            "number",
            "null"
          ],
          "format": "float",
          "default": null
        },
        "extractos_base": {
          "description": "Extractos que leyó el juez en cada juicio de la base, en orden. Una sola lista si la dimensión no repite\nla base. Una fila sin el campo vale vacía.",
          "type": "array",
          "default": [],
          "items": {
            "type": "array",
            "items": {
              "$ref": "#/$defs/ExtractoGuardado"
            }
          }
        },
        "huella": {
          "description": "Huella del juez con que se midió la fila: el prompt y las rúbricas de la dimensión (`huella_de`).\nUna fila sin el campo vale `None`, y no cuenta para calibrar.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "incompleta": {
          "description": "`true` si el tope de gasto detuvo la calibración antes de medir todos sus casos (decisión 48). Una\nfila incompleta no cuenta para la versión, aunque tenga casos suficientes.",
          "type": "boolean",
          "default": false
        },
        "inestable": {
          "description": "Motivo por el que la dimensión es inestable en la tarea: sus ítems del juez variaron entre juicios.\nUna fila sin el campo vale `None`.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "inestables": {
          "description": "Ítems del juez que variaron entre los tres juicios de la base, en orden. No entran a la medición de la\ndimensión. Una fila sin el campo vale vacía.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "inyecciones_distintas": {
          "description": "Identidades de inyección distintas entre los defectos medidos con veredicto. Los defectos sin veredicto no\ncuentan aquí: van a `defectos_sin_veredicto`. Una fila sin el campo vale `None`: es anterior a la Tarea 106\ny puede contar inyecciones repetidas. `Some(0)` si no midió defectos con veredicto.",
          "type": [
            "integer",
            "null"
          ],
          "format": "uint32",
          "default": null,
          "minimum": 0
        },
        "items": {
          "description": "Exactitud balanceada de cada ítem de rúbrica, por ejemplo `seguridad.secretos`.",
          "type": "object",
          "additionalProperties": {
            "type": "number",
            "format": "float"
          },
          "default": {}
        },
        "juicios_base": {
          "description": "Lo que dijo cada juicio de la base sobre la dimensión, en orden. Una fila sin el campo vale vacía.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/JuicioBase"
          }
        },
        "limpios": {
          "description": "Copias sin alterar medidas. La especificidad sale de ellas.",
          "type": "integer",
          "format": "uint32",
          "default": 0,
          "minimum": 0
        },
        "limpios_sin_veredicto": {
          "description": "Copias limpias sin veredicto de la dimensión. No entran a `especificidad`: no hay veredicto que medir.\nNo son falsas alarmas. Una fila sin el campo vale 0.",
          "type": "integer",
          "format": "uint32",
          "default": 0,
          "minimum": 0
        },
        "n": {
          "description": "Casos medidos: los defectos aplicados más los limpios. No cuenta los `no_aplicable`.",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "no_aplica": {
          "description": "Motivo por el que la dimensión no se midió: la tarea no la aplica. Una fila así no tiene casos ni\nmétricas, y no calibra la dimensión. `None` en una medición real. Una dimensión inestable va a `inestable`.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "no_aplicable": {
          "description": "Casos que no se pudieron aplicar al repo, por ejemplo sin Dockerfile. No entran a las métricas.",
          "type": "integer",
          "format": "uint32",
          "default": 0,
          "minimum": 0
        },
        "omisiones": {
          "description": "Omisiones de todos los casos: ítems estables de la base que el juez no puntuó. Sin el campo vale 0.",
          "type": "integer",
          "format": "uint32",
          "default": 0,
          "minimum": 0
        },
        "plazo_mutantes": {
          "description": "Plazo fijo en segundos que usaron los casos de mutación. Sale de la duración de la base.\n`None` si la base no trajo duración. Una fila sin el campo vale `None`.",
          "type": [
            "integer",
            "null"
          ],
          "format": "uint64",
          "default": null,
          "minimum": 0
        },
        "reemplazos": {
          "description": "Inyecciones inválidas reemplazadas en la calibración, incluidas las del caso agotado.",
          "type": "integer",
          "format": "uint32",
          "default": 0,
          "minimum": 0
        },
        "repo_origen": {
          "description": "Carpeta de la que salió el repo bueno de Pruebas: `con_tests` si usó `<tarea>/con_tests/`. `None` si\nsalió de `--repo` o de `[calibracion] repo`, y en las dimensiones que no son Pruebas.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "ruidosos": {
          "description": "Tests ruidosos de la calibración, en orden: los que cambiaron de estado entre la base y los limpios. Sus\nhallazgos no detectan (Tarea 63). Una fila sin el campo vale vacía.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "semilla": {
          "description": "Semilla de la muestra: con la misma semilla, la medición se repite igual.",
          "type": "integer",
          "format": "uint64",
          "minimum": 0
        },
        "sensibilidad": {
          "type": [
            "number",
            "null"
          ],
          "format": "float",
          "default": null
        },
        "sonda_lastre": {
          "description": "Estado de la sonda de lastre de la base (Tarea 143). Vacío fuera de Eficiencia.",
          "$ref": "#/$defs/SondaLastre",
          "default": {
            "corrio": false,
            "funciones": 0,
            "motivo": null,
            "pedida": false
          }
        },
        "tarea": {
          "type": "string"
        },
        "tarea_hash": {
          "description": "Hash del `tarea.toml` con que se midió la fila. Otro `tarea.toml` deja la fila sin valor.\nUna fila sin el campo vale `None`, y no cuenta para calibrar.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "ts": {
          "description": "Epoch en segundos de la medición. Gana la fila más reciente.",
          "type": "number",
          "format": "double"
        }
      },
      "required": [
        "tarea",
        "dimension",
        "n",
        "semilla",
        "ts"
      ]
    },
    "Fuente": {
      "description": "Quién produjo un hallazgo: una sonda determinista, un juez con modelo, o el revisor de código\ncon modelo. Un veredicto escrito antes de `Revisor` (solo `Sonda` y `Juez`) sigue leyéndose.",
      "oneOf": [
        {
          "type": "object",
          "properties": {
            "Sonda": {
              "type": "string"
            }
          },
          "additionalProperties": false,
          "required": [
            "Sonda"
          ]
        },
        {
          "type": "object",
          "properties": {
            "Juez": {
              "type": "object",
              "properties": {
                "modelo": {
                  "type": "string"
                }
              },
              "required": [
                "modelo"
              ]
            }
          },
          "additionalProperties": false,
          "required": [
            "Juez"
          ]
        },
        {
          "type": "object",
          "properties": {
            "Revisor": {
              "type": "object",
              "properties": {
                "modelo": {
                  "type": "string"
                }
              },
              "required": [
                "modelo"
              ]
            }
          },
          "additionalProperties": false,
          "required": [
            "Revisor"
          ]
        }
      ]
    },
    "ItemFaltante": {
      "description": "Un ítem de rúbrica que ninguna sonda mide para el lenguaje de la tarea, con el motivo (Tarea 31).",
      "type": "object",
      "properties": {
        "item": {
          "type": "string"
        },
        "motivo": {
          "type": "string"
        }
      },
      "required": [
        "item",
        "motivo"
      ]
    },
    "JuicioBase": {
      "description": "Lo que dijo un juicio de la base sobre una dimensión: niveles, faltantes y sin veredicto.",
      "type": "object",
      "properties": {
        "faltantes": {
          "description": "Ítems de la dimensión que ninguna sonda mide para el lenguaje de la tarea, con su motivo.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/ItemFaltante"
          }
        },
        "niveles": {
          "description": "Nivel de cada ítem de la dimensión que puntuó el juez, en orden.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/NivelItem"
          }
        },
        "sin_veredicto": {
          "description": "Motivo por el que el juicio no dio veredicto de la dimensión. `None` si lo dio.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        }
      }
    },
    "MedidaEficiencia": {
      "description": "Una medida de Eficiencia que Root mide sola contra el estado inicial (`bootstrap/`, Tarea 115).\n`razon` es el repo sobre la referencia: más de 1 quiere decir más lento o más pesado.",
      "type": "object",
      "properties": {
        "corridas_referencia": {
          "description": "Cada corrida del estado inicial, en el orden en que corrió. El ancla va al final. Vacía si no hay valor.",
          "type": "array",
          "default": [],
          "items": {
            "type": "number",
            "format": "double"
          }
        },
        "corridas_repo": {
          "description": "Cada corrida del repo, en el orden en que corrió. Vacía si no hay valor.",
          "type": "array",
          "default": [],
          "items": {
            "type": "number",
            "format": "double"
          }
        },
        "medida": {
          "description": "Nombre estable de la medida: `tiempo_tests`, `memoria_pico`, `tiempo_compilacion` o `tamano_binario`.",
          "type": "string"
        },
        "motivo": {
          "description": "Por qué la medida no tiene valor.",
          "type": [
            "string",
            "null"
          ]
        },
        "razon": {
          "description": "Repo sobre referencia. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        },
        "referencia": {
          "description": "Mínimo de las corridas del estado inicial. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        },
        "regresion": {
          "description": "Verdadero si el repo queda más lento o más pesado que el ruido permite.",
          "type": "boolean"
        },
        "repo": {
          "description": "Mínimo de las corridas del repo. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        },
        "ruido": {
          "description": "Dispersión de la referencia, con piso de 2 %. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        }
      },
      "required": [
        "medida",
        "regresion"
      ]
    },
    "NivelItem": {
      "description": "Nivel de un ítem de rúbrica. `nivel` va de 0 a 3.",
      "type": "object",
      "properties": {
        "evidencia": {
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "fuente": {
          "$ref": "#/$defs/Fuente"
        },
        "item": {
          "type": "string"
        },
        "nivel": {
          "type": "integer",
          "format": "uint8",
          "maximum": 255,
          "minimum": 0
        }
      },
      "required": [
        "item",
        "nivel",
        "evidencia",
        "fuente"
      ]
    },
    "SondaLastre": {
      "description": "Estado de la sonda de lastre en una medición (Tarea 143). Solo Eficiencia la pide. Sin el campo, o en otras\ndimensiones, vale `default`.",
      "type": "object",
      "properties": {
        "corrio": {
          "description": "`true` si la sonda terminó sin error, aunque su lista de funciones esté vacía.",
          "type": "boolean",
          "default": false
        },
        "funciones": {
          "description": "Funciones que corrieron en la base. Cero si la sonda no corrió o falló.",
          "type": "integer",
          "format": "uint32",
          "default": 0,
          "minimum": 0
        },
        "motivo": {
          "description": "Motivo del error de la sonda. `None` si no falló.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "pedida": {
          "description": "`true` si la medición pidió la sonda: solo Eficiencia la pide.",
          "type": "boolean",
          "default": false
        }
      }
    }
  }
}
```

### casocalibracion

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "CasoGuardado",
  "description": "Un renglón de `calibracion/<tarea>-<dimension>-<ts>.casos.jsonl`: un caso medido, en orden.",
  "type": "object",
  "properties": {
    "archivo": {
      "description": "Ruta del archivo donde quedó el defecto, relativa a la copia. `None` en un caso limpio.",
      "type": [
        "string",
        "null"
      ],
      "default": null
    },
    "carga_ajena": {
      "description": "Mayor carga ajena de las corridas medidas del caso, en núcleos. `None` si la dimensión no es Eficiencia, si\nno hubo control de carga, o en un renglón viejo.",
      "type": [
        "number",
        "null"
      ],
      "format": "double",
      "default": null
    },
    "caso": {
      "description": "Índice `i` del bucle de la calibración. Los casos sin defecto aplicable no entran, así que puede haber huecos.",
      "type": "integer",
      "format": "uint32",
      "minimum": 0
    },
    "defecto": {
      "description": "Nombre en snake_case del defecto inyectado. `None` en un caso limpio.",
      "type": [
        "string",
        "null"
      ],
      "default": null
    },
    "detectado": {
      "description": "Si la dimensión calibrada bajó frente a la base en este caso.",
      "type": "boolean"
    },
    "eficiencia": {
      "description": "Medidas de Eficiencia de este caso, contra el estado inicial. Vacía si la dimensión no es Eficiencia o el\ncaso no midió. Un renglón viejo sin el campo lo lee vacío.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/MedidaEficiencia"
      }
    },
    "en_cambio": {
      "description": "`true` si el defecto cayó dentro del cambio de `bootstrap/`.\nEn `ComportamientoRoto`, la línea invertida es una línea tocada.\nEn `ModuloBorrado`, el módulo borrado es un archivo tocado.\nUn archivo tocado tiene al menos una línea del cambio. Los casos limpios y sin cambio valen `false`.",
      "type": "boolean",
      "default": false
    },
    "es_defecto": {
      "type": "boolean"
    },
    "extractos": {
      "description": "Los extractos que leyó el juez en este caso (archivo, primera línea, última línea y motivo).",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/ExtractoGuardado"
      }
    },
    "filtro": {
      "description": "`-F` de cargo-mutants que midió el caso. Vacío si el caso no midió mutación.",
      "type": "string",
      "default": ""
    },
    "item": {
      "description": "Ítem de rúbrica que el defecto debe hacer caer. `None` en un caso limpio.",
      "type": [
        "string",
        "null"
      ],
      "default": null
    },
    "limpio_reusado": {
      "description": "`true`: el limpio salió del caché de las otras dimensiones con juez, sin evaluarse. `false` en los demás.",
      "type": "boolean",
      "default": false
    },
    "linea": {
      "description": "Línea 1-based del defecto; 0 significa el archivo entero. `None` en un caso limpio.",
      "type": [
        "integer",
        "null"
      ],
      "format": "uint32",
      "default": null,
      "minimum": 0
    },
    "lugar_por": {
      "description": "Dónde cayó el lastre: `sonda` (una función que la sonda vio correr) o `nombre` (la regla de la Tarea 136,\nsin sonda pedida). Solo en un caso con `LastreDeMemoria` medido. `None` en los demás.",
      "type": [
        "string",
        "null"
      ],
      "default": null
    },
    "motivo": {
      "description": "Por qué `detectado` es true. Estructura, Arquitectura y Diseño: `hallazgo_sonda`, `item_sonda:<item>`,\n`cita_juez` o `item_baja_2:<item>`. Las demás: `hallazgo_nuevo:<cita>`, `test_malo_nuevo:<clave>`,\n`valor_menor` o `item_bajo:<item>`. `<cita>` es la del hallazgo nuevo que disparó. `<clave>` es\n`oculto:<id>` o `contrato:<id>` del test malo nuevo, y solo aparece en Completitud y Funciona.\n`None` si no detectó. Un caso sin veredicto de la dimensión no detecta: su motivo está en `sin_veredicto`.",
      "type": [
        "string",
        "null"
      ],
      "default": null
    },
    "mutante": {
      "description": "Nombre del mutante muerto que eligió `AssertBorrado`. `None` en los demás defectos.",
      "type": [
        "string",
        "null"
      ],
      "default": null
    },
    "mutantes": {
      "description": "Estado de cada mutante de la muestra del caso, en orden. Vacío si el caso no midió mutación.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/MutanteEstado"
      }
    },
    "mutantes_cambiados": {
      "description": "Mutantes de la muestra cuyo estado cambió frente a la base y no lo explica el defecto: es ruido. Sin el\nmutante elegido. Vacío si no cambió ninguno.",
      "type": "array",
      "default": [],
      "items": {
        "type": "string"
      }
    },
    "mutantes_explicados": {
      "description": "Cambios de muerto a vivo que explican los tests que el defecto apagó. No son ruido. Vacío si no hubo.\nUna fila o un caso viejo lo lee vacío.",
      "type": "array",
      "default": [],
      "items": {
        "type": "string"
      }
    },
    "niveles": {
      "description": "Nivel de cada ítem de la dimensión calibrada en este caso. Vacío si no hay puntaje.",
      "type": "object",
      "additionalProperties": {
        "type": "integer",
        "format": "uint8",
        "maximum": 255,
        "minimum": 0
      },
      "default": {}
    },
    "niveles_base": {
      "description": "Nivel de cada ítem de la dimensión calibrada en la base. Vacío si la base no tiene puntaje.",
      "type": "object",
      "additionalProperties": {
        "type": "integer",
        "format": "uint8",
        "maximum": 255,
        "minimum": 0
      },
      "default": {}
    },
    "no_aplicable": {
      "description": "Motivo por el que el caso no aplica. Solo en el renglón de un caso no aplicable.",
      "type": [
        "string",
        "null"
      ],
      "default": null
    },
    "omitidos": {
      "description": "Ítems estables de la base que el juez no puntuó en este caso. Vacío sin veredicto de la dimensión.",
      "type": "array",
      "default": [],
      "items": {
        "type": "string"
      }
    },
    "operador": {
      "description": "Operador que cambió `ComportamientoRoto` con estado inicial (p. ej. `\"> -> >=\"`). `None` en los demás casos.",
      "type": [
        "string",
        "null"
      ],
      "default": null
    },
    "piso": {
      "description": "`true`: el ítem del defecto ya estaba en piso en la base. Un caso limpio o sin nivel base vale `false`.",
      "type": "boolean",
      "default": false
    },
    "reemplazos": {
      "description": "Inyecciones inválidas reemplazadas antes de este caso. `0` si no hubo ninguna.",
      "type": "integer",
      "format": "uint32",
      "default": 0,
      "minimum": 0
    },
    "repetido_por_entorno": {
      "description": "Si el entorno repitió este caso. Hoy ningún mecanismo repite casos: siempre `false`.",
      "type": "boolean",
      "default": false
    },
    "ruidoso": {
      "description": "`true` si `mutantes_cambiados` no está vacío: el caso movió mutantes que no son su defecto.",
      "type": "boolean",
      "default": false
    },
    "sin_veredicto": {
      "description": "Motivo por el que la dimensión calibrada quedó sin veredicto en este caso.",
      "type": [
        "string",
        "null"
      ],
      "default": null
    },
    "target_reusado": {
      "description": "`Some(true)`: el caso reusó el `target` de la base. `Some(false)`: compiló en frío. `None`: renglón de antes\nde que la calibración midiera el `target` (Tarea 59).",
      "type": [
        "boolean",
        "null"
      ],
      "default": null
    },
    "tests_apagados": {
      "description": "Nombres completos de los tests que `AssertBorrado` apagó. Vacío en los demás defectos.",
      "type": "array",
      "default": [],
      "items": {
        "type": "string"
      }
    },
    "valor": {
      "description": "Valor de la dimensión calibrada en este caso. `None` si el caso no tiene puntaje de la dimensión.",
      "type": [
        "number",
        "null"
      ],
      "format": "float",
      "default": null
    },
    "valor_base": {
      "description": "Valor de la dimensión calibrada en la base. `None` si la base no tiene puntaje de la dimensión.",
      "type": [
        "number",
        "null"
      ],
      "format": "float",
      "default": null
    }
  },
  "required": [
    "caso",
    "es_defecto",
    "detectado"
  ],
  "$defs": {
    "EstadoMutante": {
      "description": "Estado de un mutante de la muestra. `Vencido` es un `Timeout`: cuenta como muerto en el puntaje.",
      "type": "string",
      "enum": [
        "muerto",
        "vivo",
        "vencido"
      ]
    },
    "ExtractoGuardado": {
      "description": "Una ventana del prompt del juez, sin su texto. `motivo` es `cambio`, `grande` o `sonda`.",
      "type": "object",
      "properties": {
        "archivo": {
          "type": "string"
        },
        "desde": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "hasta": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "motivo": {
          "type": "string"
        }
      },
      "required": [
        "archivo",
        "desde",
        "hasta",
        "motivo"
      ]
    },
    "MedidaEficiencia": {
      "description": "Una medida de Eficiencia que Root mide sola contra el estado inicial (`bootstrap/`, Tarea 115).\n`razon` es el repo sobre la referencia: más de 1 quiere decir más lento o más pesado.",
      "type": "object",
      "properties": {
        "corridas_referencia": {
          "description": "Cada corrida del estado inicial, en el orden en que corrió. El ancla va al final. Vacía si no hay valor.",
          "type": "array",
          "default": [],
          "items": {
            "type": "number",
            "format": "double"
          }
        },
        "corridas_repo": {
          "description": "Cada corrida del repo, en el orden en que corrió. Vacía si no hay valor.",
          "type": "array",
          "default": [],
          "items": {
            "type": "number",
            "format": "double"
          }
        },
        "medida": {
          "description": "Nombre estable de la medida: `tiempo_tests`, `memoria_pico`, `tiempo_compilacion` o `tamano_binario`.",
          "type": "string"
        },
        "motivo": {
          "description": "Por qué la medida no tiene valor.",
          "type": [
            "string",
            "null"
          ]
        },
        "razon": {
          "description": "Repo sobre referencia. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        },
        "referencia": {
          "description": "Mínimo de las corridas del estado inicial. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        },
        "regresion": {
          "description": "Verdadero si el repo queda más lento o más pesado que el ruido permite.",
          "type": "boolean"
        },
        "repo": {
          "description": "Mínimo de las corridas del repo. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        },
        "ruido": {
          "description": "Dispersión de la referencia, con piso de 2 %. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        }
      },
      "required": [
        "medida",
        "regresion"
      ]
    },
    "MutanteEstado": {
      "description": "Un mutante de la muestra y su estado. `nombre` es el `name` del reporte de cargo-mutants.\n`duracion_segundos` es la suma de sus fases (`Build`, `Test`). `None` si el reporte no la trae.",
      "type": "object",
      "properties": {
        "duracion_segundos": {
          "type": [
            "number",
            "null"
          ],
          "format": "double",
          "default": null
        },
        "estado": {
          "$ref": "#/$defs/EstadoMutante"
        },
        "nombre": {
          "type": "string"
        }
      },
      "required": [
        "nombre",
        "estado"
      ]
    }
  }
}
```

### config

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Config",
  "type": "object",
  "properties": {
    "balance": {
      "$ref": "#/$defs/Balance",
      "default": {
        "api": {
          "tope_usd": 100.0
        },
        "cupo": {
          "bloque_horas": 5,
          "tope_usd": 35.0
        },
        "nube": {
          "tope_usd": 250.0
        },
        "prefiere_api_sobre": 0.9
      }
    },
    "colab": {
      "$ref": "#/$defs/ConfigColab",
      "default": {
        "minutos_max": 120.0
      }
    },
    "decision": {
      "description": "Sección `[decision]`: reglas deterministas del informe (Tarea 13b).",
      "$ref": "#/$defs/ReglasDecision",
      "default": {
        "completitud_minima": 0.9,
        "minimo": {}
      }
    },
    "jueces": {
      "description": "Sección `[jueces]`: modelo de los jueces que no pasan por `route`.",
      "$ref": "#/$defs/Jueces",
      "default": {
        "config_modelo": "claude-sonnet-5-5"
      }
    },
    "modelos": {
      "$ref": "#/$defs/Modelos",
      "default": {
        "construye": "haiku",
        "organiza": "sonnet",
        "planifica": "opus"
      }
    },
    "precios": {
      "description": "Precio por modelo, en USD por millón de tokens.",
      "type": "object",
      "additionalProperties": {
        "$ref": "#/$defs/Precio"
      },
      "default": {
        "claude-haiku-5-5": {
          "umbral_entrada": 100000,
          "usd_entrada": 0.1,
          "usd_entrada_alto": 0.5,
          "usd_salida": 0.5,
          "usd_salida_alto": 2.5
        },
        "claude-sonnet-5-5": {
          "umbral_entrada": null,
          "usd_entrada": 2.0,
          "usd_entrada_alto": null,
          "usd_salida": 10.0,
          "usd_salida_alto": null
        },
        "deepseek-flash": {
          "umbral_entrada": null,
          "usd_entrada": 0.14,
          "usd_entrada_alto": null,
          "usd_salida": 0.28,
          "usd_salida_alto": null
        },
        "deepseek-v4-pro": {
          "umbral_entrada": null,
          "usd_entrada": 1.74,
          "usd_entrada_alto": null,
          "usd_salida": 3.48,
          "usd_salida_alto": null
        }
      }
    },
    "proveedores": {
      "$ref": "#/$defs/ConfigProveedores",
      "default": {
        "anthropic_url": "https://api.anthropic.com",
        "deepseek_url": "https://api.deepseek.com",
        "espera_base_ms": 500,
        "timeout_juez_s": 1200,
        "timeout_s": 120
      }
    },
    "registro": {
      "description": "Registros privados de paquetes (`[[registro]]`). Solo los escribe el humano.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/RegistroConfig"
      }
    },
    "revisor": {
      "description": "Sección `[revisor]`: topes del revisor de código.",
      "$ref": "#/$defs/Revisor",
      "default": {
        "alto_con_mutacion": false,
        "max_hallazgos_llamada": 5,
        "max_tokens_entrada": 60000,
        "tope_usd_lado": 0.05
      }
    },
    "ruteo": {
      "$ref": "#/$defs/Ruteo",
      "default": {
        "api_equivalente": {
          "haiku": {
            "modelo": "claude-haiku-5-5",
            "proveedor": "anthropic"
          },
          "opus": {
            "modelo": "claude-opus-5-5",
            "proveedor": "anthropic"
          },
          "sonnet": {
            "modelo": "claude-sonnet-5-5",
            "proveedor": "anthropic"
          }
        },
        "delega": {
          "modelo": "deepseek-flash",
          "proveedor": "deepseek"
        },
        "juzga": {
          "modelo": "deepseek-flash",
          "proveedor": "deepseek",
          "respaldo": {
            "modelo": "claude-haiku-5-5",
            "proveedor": "anthropic"
          }
        },
        "verifica": {
          "modelo": "deepseek-flash",
          "proveedor": "deepseek",
          "respaldo": {
            "modelo": "claude-haiku-5-5",
            "proveedor": "anthropic"
          }
        }
      }
    },
    "umbral_wilson": {
      "description": "Cota inferior de Wilson (90%, unilateral) que un candidato debe alcanzar para entrar a la política.",
      "type": "number",
      "format": "double",
      "default": 0.6
    }
  },
  "additionalProperties": false,
  "$defs": {
    "Balance": {
      "description": "Sección `[balance]`: topes duros de gasto. Route los lee; nunca los sube.",
      "type": "object",
      "properties": {
        "api": {
          "$ref": "#/$defs/TopeMes",
          "default": {
            "tope_usd": 100.0
          }
        },
        "cupo": {
          "$ref": "#/$defs/TopeBloque",
          "default": {
            "bloque_horas": 5,
            "tope_usd": 35.0
          }
        },
        "nube": {
          "$ref": "#/$defs/TopeMes",
          "default": {
            "tope_usd": 250.0
          }
        },
        "prefiere_api_sobre": {
          "description": "Fracción del tope de cupo (en (0, 1]) a partir de la cual se prefiere la API.",
          "type": "number",
          "format": "double",
          "default": 0.9
        }
      },
      "additionalProperties": false
    },
    "ConfigColab": {
      "description": "Sección `[colab]`: tope de duración de una corrida en Colab.",
      "type": "object",
      "properties": {
        "minutos_max": {
          "description": "Minutos máximos de una corrida en Colab. Al llegar al tope, Root libera el runtime.",
          "type": "number",
          "format": "double",
          "default": 120.0
        }
      }
    },
    "ConfigProveedores": {
      "description": "Sección `[proveedores]`: URLs de las APIs, espera base de reintentos y timeout por intento.",
      "type": "object",
      "properties": {
        "anthropic_url": {
          "type": "string",
          "default": "https://api.anthropic.com"
        },
        "deepseek_url": {
          "type": "string",
          "default": "https://api.deepseek.com"
        },
        "espera_base_ms": {
          "description": "Espera antes del primer reintento, en milisegundos. Cada reintento la duplica.",
          "type": "integer",
          "format": "uint64",
          "default": 500,
          "minimum": 0
        },
        "timeout_juez_s": {
          "description": "Tiempo máximo de cada intento de los roles Verifica y Juzga, en segundos. Un juez puede\nescribir hasta `MAX_TOKENS_JUEZ` tokens.",
          "type": "integer",
          "format": "uint64",
          "default": 1200,
          "minimum": 0
        },
        "timeout_s": {
          "description": "Tiempo máximo de cada intento HTTP, en segundos.",
          "type": "integer",
          "format": "uint64",
          "default": 120,
          "minimum": 0
        }
      },
      "additionalProperties": false
    },
    "Jueces": {
      "description": "Sección `[jueces]`: el modelo del juez de la configuración de Cargo (decisión 47). Vía API.\nEl proveedor sale del nombre: `claude-*` es Anthropic y `deepseek-*` es DeepSeek.",
      "type": "object",
      "properties": {
        "config_modelo": {
          "type": "string",
          "default": "claude-sonnet-5-5"
        }
      }
    },
    "ModeloApi": {
      "type": "object",
      "properties": {
        "modelo": {
          "type": "string"
        },
        "proveedor": {
          "$ref": "#/$defs/Proveedor"
        },
        "respaldo": {
          "description": "Modelo que Route usa si el proveedor principal no está disponible. Solo en Verifica y Juzga.",
          "anyOf": [
            {
              "$ref": "#/$defs/ModeloApi"
            },
            {
              "type": "null"
            }
          ]
        }
      },
      "additionalProperties": false,
      "required": [
        "proveedor",
        "modelo"
      ]
    },
    "Modelos": {
      "type": "object",
      "properties": {
        "construye": {
          "type": "string",
          "default": "haiku"
        },
        "organiza": {
          "type": "string",
          "default": "sonnet"
        },
        "planifica": {
          "type": "string",
          "default": "opus"
        }
      },
      "additionalProperties": false
    },
    "Precio": {
      "description": "Precio de un modelo, en USD por millón de tokens. Sus dos claves son obligatorias. El tramo alto\n(`umbral_entrada`, `usd_entrada_alto`, `usd_salida_alto`) es opcional, pero va completo o no va.",
      "type": "object",
      "properties": {
        "umbral_entrada": {
          "description": "Tokens de entrada por encima de los que el pedido entero cuesta al precio alto.",
          "type": [
            "integer",
            "null"
          ],
          "format": "uint64",
          "default": null,
          "minimum": 0
        },
        "usd_entrada": {
          "description": "USD por millón de tokens de entrada.",
          "type": "number",
          "format": "double"
        },
        "usd_entrada_alto": {
          "description": "USD por millón de tokens de entrada, en el tramo alto.",
          "type": [
            "number",
            "null"
          ],
          "format": "double",
          "default": null
        },
        "usd_salida": {
          "description": "USD por millón de tokens de salida.",
          "type": "number",
          "format": "double"
        },
        "usd_salida_alto": {
          "description": "USD por millón de tokens de salida, en el tramo alto.",
          "type": [
            "number",
            "null"
          ],
          "format": "double",
          "default": null
        }
      },
      "additionalProperties": false,
      "required": [
        "usd_entrada",
        "usd_salida"
      ]
    },
    "Proveedor": {
      "type": "string",
      "enum": [
        "anthropic",
        "deepseek"
      ]
    },
    "RegistroConfig": {
      "description": "Una entrada `[[registro]]`: un registro privado y la variable de entorno que tiene su credencial.\nRoot pasa la credencial solo a un repo cuyo registro tiene el mismo host que `url`.",
      "type": "object",
      "properties": {
        "credencial_env": {
          "description": "Variable de entorno de Root que tiene la credencial. Su valor nunca se escribe en un archivo.",
          "type": "string",
          "default": ""
        },
        "nombre": {
          "description": "Nombre del registro. Cargo lo usa en `CARGO_REGISTRIES_<NOMBRE>_TOKEN`.",
          "type": "string",
          "default": ""
        },
        "url": {
          "description": "Dirección del índice, con `https` y host.",
          "type": "string",
          "default": ""
        },
        "usuario_env": {
          "description": "Variable de entorno de Root con el usuario para pip. Sin ella, el usuario es `__token__`.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        }
      }
    },
    "ReglasDecision": {
      "description": "Sección `[decision]`: las reglas que deciden `Listo`, `NoListo` o `Bloqueado` (Tarea 13b). Todo valor\nva de 0 a 1 y es finito; si no, la carga falla con código 2.",
      "type": "object",
      "properties": {
        "completitud_minima": {
          "description": "Completitud mínima para `Listo`.",
          "type": "number",
          "format": "double",
          "default": 0.9
        },
        "minimo": {
          "description": "Mínimo por dimensión, con la clave de la dimensión (`seguridad`, `diseno`...). Solo rige\nsobre dimensiones calibradas. Vacío por defecto.",
          "type": "object",
          "additionalProperties": {
            "type": "number",
            "format": "double"
          },
          "default": {}
        }
      }
    },
    "Revisor": {
      "description": "Sección `[revisor]`: topes y opciones del revisor de código.",
      "type": "object",
      "properties": {
        "alto_con_mutacion": {
          "description": "Si es `true`, un hallazgo alto también se revisa cuando hay mutación.",
          "type": "boolean",
          "default": false
        },
        "max_hallazgos_llamada": {
          "description": "Máximo de hallazgos que el revisor puede devolver en una llamada.",
          "type": "integer",
          "format": "uint32",
          "default": 5,
          "minimum": 0
        },
        "max_tokens_entrada": {
          "description": "Máximo de tokens de entrada que el revisor manda en una llamada.",
          "type": "integer",
          "format": "uint32",
          "default": 60000,
          "minimum": 0
        },
        "tope_usd_lado": {
          "description": "Tope de gasto en USD por cada lado (entrada y salida) de una revisión.",
          "type": "number",
          "format": "double",
          "default": 0.05
        }
      },
      "additionalProperties": false
    },
    "Ruteo": {
      "description": "Sección `[ruteo]`: modelo por rol cuando la vía es API, y equivalente de API de cada alias de cupo.",
      "type": "object",
      "properties": {
        "api_equivalente": {
          "description": "Clave: alias de cupo (\"opus\", \"sonnet\", \"haiku\"). Valor: su modelo en la API.",
          "type": "object",
          "additionalProperties": {
            "$ref": "#/$defs/ModeloApi"
          },
          "default": {
            "haiku": {
              "modelo": "claude-haiku-5-5",
              "proveedor": "anthropic"
            },
            "opus": {
              "modelo": "claude-opus-5-5",
              "proveedor": "anthropic"
            },
            "sonnet": {
              "modelo": "claude-sonnet-5-5",
              "proveedor": "anthropic"
            }
          }
        },
        "delega": {
          "$ref": "#/$defs/ModeloApi",
          "default": {
            "modelo": "deepseek-flash",
            "proveedor": "deepseek"
          }
        },
        "juzga": {
          "$ref": "#/$defs/ModeloApi",
          "default": {
            "modelo": "deepseek-flash",
            "proveedor": "deepseek",
            "respaldo": {
              "modelo": "claude-haiku-5-5",
              "proveedor": "anthropic"
            }
          }
        },
        "revisa": {
          "description": "Modelo del revisor de código. `None` (por defecto) deja el revisor apagado.",
          "anyOf": [
            {
              "$ref": "#/$defs/ModeloApi"
            },
            {
              "type": "null"
            }
          ]
        },
        "verifica": {
          "$ref": "#/$defs/ModeloApi",
          "default": {
            "modelo": "deepseek-flash",
            "proveedor": "deepseek",
            "respaldo": {
              "modelo": "claude-haiku-5-5",
              "proveedor": "anthropic"
            }
          }
        }
      },
      "additionalProperties": false
    },
    "TopeBloque": {
      "description": "Tope de cupo por bloque de horas, imitando la ventana del plan.\nLa tabla tiene defaults: si falta una clave, vale el default de esta sección.",
      "type": "object",
      "properties": {
        "bloque_horas": {
          "type": "integer",
          "format": "uint32",
          "default": 5,
          "minimum": 0
        },
        "tope_usd": {
          "description": "USD equivalentes de lista por bloque.",
          "type": "number",
          "format": "double",
          "default": 35.0
        }
      },
      "additionalProperties": false
    },
    "TopeMes": {
      "description": "Tope mensual. Sin defaults por campo: `api` y `nube` tienen topes distintos,\nasí que un `[balance.nube]` sin `tope_usd` debe fallar en vez de tomar el de la API.",
      "type": "object",
      "properties": {
        "tope_usd": {
          "description": "USD por mes calendario.",
          "type": "number",
          "format": "double"
        }
      },
      "additionalProperties": false,
      "required": [
        "tope_usd"
      ]
    }
  }
}
```

### conteo

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Conteo",
  "type": "object",
  "properties": {
    "pasa": {
      "type": "integer",
      "format": "uint32",
      "minimum": 0
    },
    "total": {
      "type": "integer",
      "format": "uint32",
      "minimum": 0
    }
  },
  "required": [
    "pasa",
    "total"
  ]
}
```

### eleccion

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Eleccion",
  "type": "object",
  "properties": {
    "modelo": {
      "type": [
        "string",
        "null"
      ]
    },
    "motivo": {
      "type": "string"
    },
    "proveedor": {
      "anyOf": [
        {
          "$ref": "#/$defs/Proveedor"
        },
        {
          "type": "null"
        }
      ]
    },
    "razonamiento": {
      "type": "boolean"
    },
    "rol": {
      "description": "Rol del pedido. `route` lo llena siempre; un juez armado a mano lo pone en `Juzga`.",
      "anyOf": [
        {
          "$ref": "#/$defs/Rol"
        },
        {
          "type": "null"
        }
      ],
      "default": null
    },
    "via": {
      "$ref": "#/$defs/Via"
    }
  },
  "required": [
    "via",
    "razonamiento",
    "motivo"
  ],
  "$defs": {
    "Proveedor": {
      "type": "string",
      "enum": [
        "anthropic",
        "deepseek"
      ]
    },
    "Rol": {
      "type": "string",
      "enum": [
        "planifica",
        "organiza",
        "construye",
        "verifica",
        "juzga",
        "delega"
      ]
    },
    "Via": {
      "description": "`Oraculo` significa no llamar a ningún modelo.",
      "oneOf": [
        {
          "type": "string",
          "enum": [
            "cupo",
            "api",
            "oraculo"
          ]
        },
        {
          "description": "Sesión de Claude en la nube. Route nunca la elige; solo `observe::uso` la cuenta.",
          "type": "string",
          "const": "nube"
        }
      ]
    }
  }
}
```

### estadorequisito

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "EstadoRequisito",
  "type": "object",
  "properties": {
    "cumplimiento": {
      "$ref": "#/$defs/Cumplimiento"
    },
    "evidencia": {
      "description": "Ids de tests, escenarios o hallazgos.",
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "id": {
      "type": "string"
    },
    "nivel": {
      "description": "Nivel de completitud de 0 a 3. `None` si no hay veredicto o está pendiente (Tarea 9c).",
      "type": [
        "integer",
        "null"
      ],
      "format": "uint8",
      "default": null,
      "maximum": 255,
      "minimum": 0
    },
    "peso": {
      "type": "integer",
      "format": "uint8",
      "maximum": 255,
      "minimum": 0
    },
    "titulo": {
      "type": "string"
    }
  },
  "required": [
    "id",
    "titulo",
    "peso",
    "cumplimiento",
    "evidencia"
  ],
  "$defs": {
    "Cumplimiento": {
      "type": "string",
      "enum": [
        "cumplido",
        "parcial",
        "ausente",
        "sin_veredicto",
        "pendiente"
      ]
    }
  }
}
```

### evento

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Evento",
  "type": "object",
  "properties": {
    "corrida": {
      "type": "string"
    },
    "cost_usd": {
      "type": "number",
      "format": "double"
    },
    "extra": {
      "type": "object",
      "additionalProperties": true
    },
    "familia": {
      "type": [
        "string",
        "null"
      ]
    },
    "fase": {
      "type": "string"
    },
    "in_tokens": {
      "type": "integer",
      "format": "uint64",
      "minimum": 0
    },
    "iso": {
      "type": "string"
    },
    "latency_s": {
      "type": "number",
      "format": "double"
    },
    "modelo": {
      "type": [
        "string",
        "null"
      ]
    },
    "out_tokens": {
      "type": "integer",
      "format": "uint64",
      "minimum": 0
    },
    "tipo": {
      "$ref": "#/$defs/TipoEvento"
    },
    "ts": {
      "type": "number",
      "format": "double"
    },
    "v": {
      "type": "integer",
      "format": "uint32",
      "minimum": 0
    },
    "via": {
      "anyOf": [
        {
          "$ref": "#/$defs/Via"
        },
        {
          "type": "null"
        }
      ]
    }
  },
  "required": [
    "v",
    "ts",
    "iso",
    "corrida",
    "fase",
    "tipo",
    "in_tokens",
    "out_tokens",
    "cost_usd",
    "latency_s",
    "extra"
  ],
  "$defs": {
    "TipoEvento": {
      "oneOf": [
        {
          "type": "string",
          "enum": [
            "llamada",
            "sesion",
            "humano",
            "plan_aprobado",
            "gate",
            "oraculo_leido"
          ]
        },
        {
          "description": "Monto que una llamada a la API reserva antes de enviar el pedido. Lo cierra el `Llamada`.",
          "type": "string",
          "const": "reserva"
        }
      ]
    },
    "Via": {
      "description": "`Oraculo` significa no llamar a ningún modelo.",
      "oneOf": [
        {
          "type": "string",
          "enum": [
            "cupo",
            "api",
            "oraculo"
          ]
        },
        {
          "description": "Sesión de Claude en la nube. Route nunca la elige; solo `observe::uso` la cuenta.",
          "type": "string",
          "const": "nube"
        }
      ]
    }
  }
}
```

### fila

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Fila",
  "type": "object",
  "properties": {
    "commit_binario": {
      "description": "Commit con el que se compiló el binario `r00t`. Las filas anteriores la leen vacía.",
      "type": "string",
      "default": ""
    },
    "commit_root": {
      "type": "string"
    },
    "config": {
      "type": "string"
    },
    "forma": {
      "description": "Forma de la corrida. Las filas anteriores a la decisión 28 la leen vacía.",
      "$ref": "#/$defs/Forma",
      "default": {
        "config": "",
        "roles": [],
        "verificador": false
      }
    },
    "id": {
      "type": "string"
    },
    "modelos": {
      "description": "Modelo que cumplió cada rol en la corrida.",
      "type": "object",
      "properties": {
        "construye": {
          "type": "string"
        },
        "delega": {
          "type": "string"
        },
        "juzga": {
          "type": "string"
        },
        "organiza": {
          "type": "string"
        },
        "planifica": {
          "type": "string"
        },
        "verifica": {
          "type": "string"
        }
      },
      "additionalProperties": false,
      "default": {}
    },
    "reanudada": {
      "description": "La corrida se retomó con `r00t corre --reanuda`. Las filas anteriores a este campo la leen en `false`.",
      "type": "boolean",
      "default": false
    },
    "resumen": {
      "$ref": "#/$defs/Resumen"
    },
    "tarea": {
      "type": "string"
    },
    "ts": {
      "type": "number",
      "format": "double"
    },
    "v": {
      "type": "integer",
      "format": "uint32",
      "minimum": 0
    },
    "veredicto": {
      "$ref": "#/$defs/Veredicto"
    },
    "vuelta_eficiencia": {
      "description": "Una corrida sin vuelta, y las filas anteriores a este campo, la leen en `None`.",
      "anyOf": [
        {
          "$ref": "#/$defs/VueltaEficiencia"
        },
        {
          "type": "null"
        }
      ],
      "default": null
    },
    "vuelta_instalacion": {
      "description": "Vuelta de instalación: solo la lleva una corrida con corte de instalación. Las filas anteriores la leen en `None`.",
      "anyOf": [
        {
          "$ref": "#/$defs/VueltaInstalacion"
        },
        {
          "type": "null"
        }
      ],
      "default": null
    },
    "vueltas": {
      "description": "Lanzamientos de `claude` de la corrida, sumando los de antes de reanudarla. Las filas anteriores la leen en 0.",
      "type": "integer",
      "format": "uint32",
      "default": 0,
      "minimum": 0
    }
  },
  "required": [
    "v",
    "id",
    "ts",
    "tarea",
    "config",
    "commit_root",
    "veredicto",
    "resumen"
  ],
  "$defs": {
    "Accion": {
      "description": "`refs` lleva ids de requisitos o hallazgos.",
      "type": "object",
      "properties": {
        "prioridad": {
          "type": "integer",
          "format": "uint8",
          "maximum": 255,
          "minimum": 0
        },
        "refs": {
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "texto": {
          "type": "string"
        }
      },
      "required": [
        "prioridad",
        "texto",
        "refs"
      ]
    },
    "AvisoPrevio": {
      "description": "Aviso de Seguridad que ya estaba en el estado inicial de la tarea. No bloquea.",
      "type": "object",
      "properties": {
        "aviso": {
          "description": "El id del aviso, como `RUSTSEC-2024-0001`, o la regla.",
          "type": "string"
        },
        "fuente": {
          "description": "Nombre de la sonda, como `cargo-audit`.",
          "type": "string"
        },
        "objeto": {
          "description": "El crate y su versión, o el archivo.",
          "type": "string"
        },
        "severidad": {
          "description": "Severidad del hallazgo original, de 1 a 3.",
          "type": "integer",
          "format": "uint8",
          "maximum": 255,
          "minimum": 0
        }
      },
      "required": [
        "fuente",
        "aviso",
        "objeto",
        "severidad"
      ]
    },
    "CoberturaRevisor": {
      "description": "Cobertura del revisor sobre todos los trozos del cambio.",
      "type": "object",
      "properties": {
        "revisar_todo": {
          "type": "boolean"
        },
        "trozos": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/EntradaCobertura"
          }
        }
      },
      "required": [
        "trozos",
        "revisar_todo"
      ]
    },
    "Confianza": {
      "description": "Lo que el veredicto no mide del todo: cuánto pesa la decisión (decisión 16). Sus campos salen del\n`Veredicto`, salvo `evidencia_visible`, que también lee la tarea.",
      "type": "object",
      "properties": {
        "ambiguedades": {
          "description": "Ambigüedades abiertas de la ficha, como `línea <n>: <frase>`. Salen de la revisión guardada del juez.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "avisos": {
          "description": "Avisos del veredicto, por ejemplo una corrida de Colab con red.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "corridas_acumuladas": {
          "description": "Corridas acumuladas de cada test inestable, con las mismas claves que `inestables`: sus muestras\nde esta evaluación y del historial de la versión (Tarea 39). Un informe viejo lee vacío.",
          "type": "object",
          "additionalProperties": {
            "type": "integer",
            "format": "uint32",
            "minimum": 0
          },
          "default": {}
        },
        "evidencia_visible": {
          "description": "Requisitos cuya evidencia medida es solo del contrato, como `<id>: evidencia visible al builder`.\nUn requisito entra si una referencia `contrato:` aporta un resultado medido (pasa, falla o inestable)\ny ningún test oculto suyo lo aporta. Un test del contrato `ausente`, `omite`, `pendiente` o `excluido`\nno cuenta. El builder ve esos tests (decisión 50). Un informe viejo lee vacío.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "faltantes": {
          "description": "Ítems sin sonda para el lenguaje, de todos los puntajes, en el orden de las dimensiones.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/ItemFaltante"
          }
        },
        "inestables": {
          "description": "Tests inestables con su tasa. Claves `contrato:<id>` u `oculto:<id>`, como `Veredicto.tasas`.",
          "type": "object",
          "additionalProperties": {
            "$ref": "#/$defs/TasaTest"
          },
          "default": {}
        },
        "items_inestables": {
          "description": "Ítems del juez que `evaluar` excluyó por inestables, por dimensión. Un informe viejo lee vacío.",
          "type": "object",
          "properties": {
            "arquitectura": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "completitud": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "diseno": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "eficiencia": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "entrega": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "estructura": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "funciona": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "pruebas": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "seguridad": {
              "type": "array",
              "items": {
                "type": "string"
              }
            }
          },
          "additionalProperties": false,
          "default": {}
        },
        "motivos_sin_calibrar": {
          "description": "Motivo de cada dimensión de `sin_calibrar` que no calibra por su huella. Clave: la dimensión.",
          "type": "object",
          "properties": {
            "arquitectura": {
              "type": "string"
            },
            "completitud": {
              "type": "string"
            },
            "diseno": {
              "type": "string"
            },
            "eficiencia": {
              "type": "string"
            },
            "entrega": {
              "type": "string"
            },
            "estructura": {
              "type": "string"
            },
            "funciona": {
              "type": "string"
            },
            "pruebas": {
              "type": "string"
            },
            "seguridad": {
              "type": "string"
            }
          },
          "additionalProperties": false,
          "default": {}
        },
        "repeticiones": {
          "description": "Repeticiones del oculto que corrieron.",
          "type": "integer",
          "format": "uint32",
          "default": 0,
          "minimum": 0
        },
        "requisitos_pendientes": {
          "description": "Requisitos en estado `Pendiente`: un test falla por el entorno.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "sin_calibrar": {
          "description": "Dimensiones con veredicto que no están calibradas.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/Dimension"
          }
        },
        "sin_veredicto": {
          "description": "Dimensiones sin veredicto, con su motivo.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/ParteSinVeredicto"
          }
        },
        "tests_pendientes": {
          "description": "Tests de `[[entorno]]` con su motivo.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/Pendiente"
          }
        }
      }
    },
    "Conteo": {
      "type": "object",
      "properties": {
        "pasa": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "total": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        }
      },
      "required": [
        "pasa",
        "total"
      ]
    },
    "Cumplimiento": {
      "type": "string",
      "enum": [
        "cumplido",
        "parcial",
        "ausente",
        "sin_veredicto",
        "pendiente"
      ]
    },
    "Decision": {
      "oneOf": [
        {
          "type": "string",
          "enum": [
            "listo",
            "no_listo",
            "bloqueado"
          ]
        },
        {
          "description": "Una dimensión que bloquea no tiene veredicto: no hay \"listo\" ni \"no listo\" que decir (decisión 48).",
          "type": "string",
          "const": "sin_decision"
        }
      ]
    },
    "Dimension": {
      "type": "string",
      "enum": [
        "funciona",
        "seguridad",
        "eficiencia",
        "estructura",
        "arquitectura",
        "diseno",
        "completitud",
        "entrega",
        "pruebas"
      ]
    },
    "EntradaCobertura": {
      "description": "Una fila de la cobertura: lo que el revisor hizo, o no hizo, con un trozo.",
      "type": "object",
      "properties": {
        "alcanzado_por_mutacion": {
          "type": "boolean"
        },
        "archivo": {
          "type": "string"
        },
        "desde": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "estado": {
          "$ref": "#/$defs/EstadoTrozo"
        },
        "hallazgos": {
          "description": "Hallazgos del revisor que cayeron en este trozo. Arranca en 0 (lo llena la parte 4).",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "hasta": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "impacto": {
          "$ref": "#/$defs/Impacto"
        },
        "ruteo_saltaria": {
          "description": "Lo que el ruteo habría hecho sin el modo de medición: true si habría saltado el trozo\n(por impacto o por mutación).",
          "type": "boolean"
        }
      },
      "required": [
        "archivo",
        "desde",
        "hasta",
        "impacto",
        "alcanzado_por_mutacion",
        "estado",
        "ruteo_saltaria",
        "hallazgos"
      ]
    },
    "Estado": {
      "type": "string",
      "enum": [
        "verde",
        "rojo",
        "sin_veredicto"
      ]
    },
    "EstadoRequisito": {
      "type": "object",
      "properties": {
        "cumplimiento": {
          "$ref": "#/$defs/Cumplimiento"
        },
        "evidencia": {
          "description": "Ids de tests, escenarios o hallazgos.",
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "id": {
          "type": "string"
        },
        "nivel": {
          "description": "Nivel de completitud de 0 a 3. `None` si no hay veredicto o está pendiente (Tarea 9c).",
          "type": [
            "integer",
            "null"
          ],
          "format": "uint8",
          "default": null,
          "maximum": 255,
          "minimum": 0
        },
        "peso": {
          "type": "integer",
          "format": "uint8",
          "maximum": 255,
          "minimum": 0
        },
        "titulo": {
          "type": "string"
        }
      },
      "required": [
        "id",
        "titulo",
        "peso",
        "cumplimiento",
        "evidencia"
      ]
    },
    "EstadoTrozo": {
      "description": "Qué pasó con un trozo en la revisión.",
      "type": "string",
      "enum": [
        "revisado",
        "saltado_por_impacto",
        "saltado_por_mutacion",
        "saltado_por_tope",
        "saltado_por_fallo"
      ]
    },
    "ExtractoGuardado": {
      "description": "Una ventana del prompt del juez, sin su texto. `motivo` es `cambio`, `grande` o `sonda`.",
      "type": "object",
      "properties": {
        "archivo": {
          "type": "string"
        },
        "desde": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "hasta": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "motivo": {
          "type": "string"
        }
      },
      "required": [
        "archivo",
        "desde",
        "hasta",
        "motivo"
      ]
    },
    "Forma": {
      "description": "Forma de una corrida (decisión 28): roles en orden, si hubo verificador y la configuración.",
      "type": "object",
      "properties": {
        "config": {
          "type": "string"
        },
        "roles": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/Rol"
          }
        },
        "verificador": {
          "type": "boolean"
        }
      },
      "required": [
        "roles",
        "verificador",
        "config"
      ]
    },
    "Fuente": {
      "description": "Quién produjo un hallazgo: una sonda determinista, un juez con modelo, o el revisor de código\ncon modelo. Un veredicto escrito antes de `Revisor` (solo `Sonda` y `Juez`) sigue leyéndose.",
      "oneOf": [
        {
          "type": "object",
          "properties": {
            "Sonda": {
              "type": "string"
            }
          },
          "additionalProperties": false,
          "required": [
            "Sonda"
          ]
        },
        {
          "type": "object",
          "properties": {
            "Juez": {
              "type": "object",
              "properties": {
                "modelo": {
                  "type": "string"
                }
              },
              "required": [
                "modelo"
              ]
            }
          },
          "additionalProperties": false,
          "required": [
            "Juez"
          ]
        },
        {
          "type": "object",
          "properties": {
            "Revisor": {
              "type": "object",
              "properties": {
                "modelo": {
                  "type": "string"
                }
              },
              "required": [
                "modelo"
              ]
            }
          },
          "additionalProperties": false,
          "required": [
            "Revisor"
          ]
        }
      ]
    },
    "Hallazgo": {
      "description": "`severidad` va de 1 a 3.",
      "type": "object",
      "properties": {
        "archivo": {
          "type": "string"
        },
        "cita": {
          "type": "string"
        },
        "detalle": {
          "type": "string"
        },
        "dimension": {
          "$ref": "#/$defs/Dimension"
        },
        "fuente": {
          "$ref": "#/$defs/Fuente"
        },
        "id": {
          "description": "Estable: hash de dimensión, archivo y cita.",
          "type": "string",
          "default": ""
        },
        "impacto": {
          "description": "Ids de los requisitos que afecta.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "linea": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "previo": {
          "description": "Estaba en el estado inicial de la tarea. Un veredicto viejo lee false.",
          "type": "boolean",
          "default": false
        },
        "severidad": {
          "type": "integer",
          "format": "uint8",
          "maximum": 255,
          "minimum": 0
        }
      },
      "required": [
        "dimension",
        "severidad",
        "archivo",
        "linea",
        "cita",
        "detalle",
        "fuente"
      ]
    },
    "HallazgoDescartado": {
      "description": "Hallazgo del juez que se descartó: no tiene requisito afectado o no pasó el gate de citas. No puntúa.",
      "type": "object",
      "properties": {
        "archivo": {
          "description": "Archivo que citó el juez.",
          "type": "string"
        },
        "item": {
          "description": "Ítem de rúbrica que el juez puso en el hallazgo.",
          "type": "string"
        },
        "linea": {
          "description": "Línea que citó el juez.",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "motivo": {
          "description": "Por qué se descartó.",
          "type": "string"
        }
      },
      "required": [
        "archivo",
        "linea",
        "item",
        "motivo"
      ]
    },
    "Impacto": {
      "description": "Cuánto puede mover la nota un trozo. El orden va de menor a mayor.",
      "type": "string",
      "enum": [
        "nulo",
        "bajo",
        "medio",
        "alto"
      ]
    },
    "Informe": {
      "description": "`riesgos` y `proximos_pasos` tienen como máximo 5 entradas.",
      "type": "object",
      "properties": {
        "avisos_previos": {
          "description": "Avisos de Seguridad que ya estaban en el estado inicial. No bloquean. Un informe viejo lee vacío.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/AvisoPrevio"
          }
        },
        "bloqueantes": {
          "description": "Ids de hallazgos.",
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "confianza": {
          "description": "Datos para decidir. Un informe viejo lee `Confianza` vacía.",
          "$ref": "#/$defs/Confianza",
          "default": {
            "ambiguedades": [],
            "avisos": [],
            "corridas_acumuladas": {},
            "evidencia_visible": [],
            "faltantes": [],
            "inestables": {},
            "items_inestables": {},
            "motivos_sin_calibrar": {},
            "repeticiones": 0,
            "requisitos_pendientes": [],
            "sin_calibrar": [],
            "sin_veredicto": [],
            "tests_pendientes": []
          }
        },
        "decision": {
          "$ref": "#/$defs/Decision"
        },
        "motivo": {
          "type": "string"
        },
        "proximos_pasos": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/Accion"
          }
        },
        "requisitos": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/EstadoRequisito"
          }
        },
        "resumen": {
          "description": "Prosa. Cada oración cita un id.",
          "type": "string"
        },
        "riesgos": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/Accion"
          }
        }
      },
      "required": [
        "decision",
        "motivo",
        "requisitos",
        "bloqueantes",
        "riesgos",
        "proximos_pasos",
        "resumen"
      ]
    },
    "ItemFaltante": {
      "description": "Un ítem de rúbrica que ninguna sonda mide para el lenguaje de la tarea, con el motivo (Tarea 31).",
      "type": "object",
      "properties": {
        "item": {
          "type": "string"
        },
        "motivo": {
          "type": "string"
        }
      },
      "required": [
        "item",
        "motivo"
      ]
    },
    "MedidaEficiencia": {
      "description": "Una medida de Eficiencia que Root mide sola contra el estado inicial (`bootstrap/`, Tarea 115).\n`razon` es el repo sobre la referencia: más de 1 quiere decir más lento o más pesado.",
      "type": "object",
      "properties": {
        "corridas_referencia": {
          "description": "Cada corrida del estado inicial, en el orden en que corrió. El ancla va al final. Vacía si no hay valor.",
          "type": "array",
          "default": [],
          "items": {
            "type": "number",
            "format": "double"
          }
        },
        "corridas_repo": {
          "description": "Cada corrida del repo, en el orden en que corrió. Vacía si no hay valor.",
          "type": "array",
          "default": [],
          "items": {
            "type": "number",
            "format": "double"
          }
        },
        "medida": {
          "description": "Nombre estable de la medida: `tiempo_tests`, `memoria_pico`, `tiempo_compilacion` o `tamano_binario`.",
          "type": "string"
        },
        "motivo": {
          "description": "Por qué la medida no tiene valor.",
          "type": [
            "string",
            "null"
          ]
        },
        "razon": {
          "description": "Repo sobre referencia. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        },
        "referencia": {
          "description": "Mínimo de las corridas del estado inicial. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        },
        "regresion": {
          "description": "Verdadero si el repo queda más lento o más pesado que el ruido permite.",
          "type": "boolean"
        },
        "repo": {
          "description": "Mínimo de las corridas del repo. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        },
        "ruido": {
          "description": "Dispersión de la referencia, con piso de 2 %. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        }
      },
      "required": [
        "medida",
        "regresion"
      ]
    },
    "NivelItem": {
      "description": "Nivel de un ítem de rúbrica. `nivel` va de 0 a 3.",
      "type": "object",
      "properties": {
        "evidencia": {
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "fuente": {
          "$ref": "#/$defs/Fuente"
        },
        "item": {
          "type": "string"
        },
        "nivel": {
          "type": "integer",
          "format": "uint8",
          "maximum": 255,
          "minimum": 0
        }
      },
      "required": [
        "item",
        "nivel",
        "evidencia",
        "fuente"
      ]
    },
    "ParteSinVeredicto": {
      "description": "Una dimensión sin veredicto y el motivo.",
      "type": "object",
      "properties": {
        "dimension": {
          "$ref": "#/$defs/Dimension"
        },
        "motivo": {
          "type": "string"
        }
      },
      "required": [
        "dimension",
        "motivo"
      ]
    },
    "Pendiente": {
      "description": "Test que falla por el entorno y no se cobra al producto. Figura en el informe con su motivo.",
      "type": "object",
      "properties": {
        "colab": {
          "description": "Resultado importado de Colab: \"pasa\", \"falla\", \"omite\" o \"inestable\". Ausente si no se importó.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "motivo": {
          "type": "string"
        },
        "tasa": {
          "description": "Tasa de aprobación si Colab dejó el test inestable entre repeticiones. Ausente en un test estable.",
          "anyOf": [
            {
              "$ref": "#/$defs/TasaTest"
            },
            {
              "type": "null"
            }
          ],
          "default": null
        },
        "test": {
          "description": "Id del test con forma `archivo::nombre`.",
          "type": "string"
        }
      },
      "required": [
        "test",
        "motivo"
      ]
    },
    "Puntaje": {
      "description": "`valor` va de 0 a 1.",
      "type": "object",
      "properties": {
        "calibrada": {
          "type": "boolean"
        },
        "dimension": {
          "$ref": "#/$defs/Dimension"
        },
        "exactitud_balanceada": {
          "type": [
            "number",
            "null"
          ],
          "format": "float"
        },
        "faltantes": {
          "description": "Ítems de la dimensión que ninguna sonda mide para el lenguaje de la tarea.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/ItemFaltante"
          }
        },
        "inestables": {
          "description": "Ítems del juez que `evaluar` dejó fuera por inestables. No entran al `valor` ni a la cobertura.\nUn puntaje sin el campo vale vacía.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "items": {
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/NivelItem"
          }
        },
        "motivo_sin_calibrar": {
          "description": "Por qué el puntaje no está calibrado por su huella, como \"calibración de otro juez\".\n`None` si está calibrado o si no hay fila con muestra suficiente.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "no_aplica": {
          "description": "Por qué la tarea no pide la dimensión. Con `Some`, `sin_veredicto` queda vacío y `valor` vale 0.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "sin_veredicto": {
          "description": "Por qué la dimensión no tiene veredicto. Con `Some`, `valor` vale 0 y ningún lector lo usa.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "valor": {
          "type": "number",
          "format": "float"
        }
      },
      "required": [
        "dimension",
        "valor",
        "calibrada"
      ]
    },
    "Resumen": {
      "type": "object",
      "properties": {
        "intervenciones": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "invalida": {
          "type": "boolean"
        },
        "minutos": {
          "type": "number",
          "format": "double"
        },
        "turnos": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "usd_api": {
          "type": "number",
          "format": "double"
        },
        "usd_cupo": {
          "type": "number",
          "format": "double"
        }
      },
      "required": [
        "usd_api",
        "usd_cupo",
        "minutos",
        "turnos",
        "intervenciones",
        "invalida"
      ]
    },
    "Rol": {
      "type": "string",
      "enum": [
        "planifica",
        "organiza",
        "construye",
        "verifica",
        "juzga",
        "delega"
      ]
    },
    "TasaTest": {
      "description": "Tasa de aprobación de un test inestable, con la cota inferior de Wilson al 90%.",
      "type": "object",
      "properties": {
        "pasa": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "total": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "wilson_inf": {
          "type": "number",
          "format": "double"
        }
      },
      "required": [
        "pasa",
        "total",
        "wilson_inf"
      ]
    },
    "Veredicto": {
      "type": "object",
      "properties": {
        "ambiguedades": {
          "description": "Ambigüedades abiertas de la ficha, como `línea <n>: <frase>`. Vacío si no hay revisión guardada\npara el spec. Un veredicto viejo lee vacío.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "avisos": {
          "description": "Problemas que no tumban la evaluación, por ejemplo un `colab.json` ilegible.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "carga_ajena": {
          "description": "Mayor carga ajena de las corridas de Eficiencia automática, en núcleos. `None` si no hubo control de\ncarga o si la medición no leyó la CPU propia. Un veredicto viejo lee None.",
          "type": [
            "number",
            "null"
          ],
          "format": "double",
          "default": null
        },
        "cobertura_revisor": {
          "description": "Cobertura del revisor de código sobre los trozos del cambio. `None` si el revisor no corrió: el\nveredicto se serializa igual que antes.",
          "anyOf": [
            {
              "$ref": "#/$defs/CoberturaRevisor"
            },
            {
              "type": "null"
            }
          ]
        },
        "commit": {
          "type": "string"
        },
        "contrato": {
          "$ref": "#/$defs/Conteo"
        },
        "contrato_fallidos": {
          "description": "Ids ordenados de los tests del contrato que fallan de forma estable, sin prefijo. Todo test estable\nque falla da `NoListo` (`test_contrato_falla`), lo pruebe o no un requisito. Un veredicto viejo lee\nvacío.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "corridas_acumuladas": {
          "description": "Corridas acumuladas de cada test inestable: sus muestras, de esta evaluación y del historial de la\nversión (Tarea 39). Mismas claves que `tasas`. Un veredicto viejo lee vacío.",
          "type": "object",
          "additionalProperties": {
            "type": "integer",
            "format": "uint32",
            "minimum": 0
          },
          "default": {}
        },
        "costo_usd": {
          "type": "number",
          "format": "double"
        },
        "eficiencia_auto": {
          "description": "Medidas de Eficiencia contra el estado inicial, que Root mide sola en Rust. Un veredicto viejo lee vacío.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/MedidaEficiencia"
          }
        },
        "estado": {
          "$ref": "#/$defs/Estado"
        },
        "extractos": {
          "description": "Ventanas que leyó el juez de diseño, sin su texto. Un veredicto viejo lee vacío.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/ExtractoGuardado"
          }
        },
        "global": {
          "type": [
            "number",
            "null"
          ],
          "format": "float"
        },
        "hallazgos": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/Hallazgo"
          }
        },
        "hallazgos_descartados": {
          "description": "Hallazgos del juez de diseño que se descartaron, con su motivo. No cuentan para ningún puntaje.\nUn veredicto viejo lee vacío.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/HallazgoDescartado"
          }
        },
        "huella_revisor": {
          "description": "Huella del revisor (prompt, modelo y versión) de la revisión. `None` si el revisor no corrió.",
          "type": [
            "string",
            "null"
          ]
        },
        "inestables": {
          "description": "Ids ordenados de los tests inestables del oculto. Un veredicto viejo lee vacío.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "inestables_contrato": {
          "description": "Ids ordenados de los tests inestables del contrato. Un veredicto viejo lee vacío.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "informe": {
          "anyOf": [
            {
              "$ref": "#/$defs/Informe"
            },
            {
              "type": "null"
            }
          ],
          "default": null
        },
        "no_compila": {
          "description": "El producto no compila: la suite del contrato salió con 101 bajo nextest. Un veredicto viejo lee false.",
          "type": "boolean",
          "default": false
        },
        "oculto": {
          "$ref": "#/$defs/Conteo"
        },
        "ocultos_fallidos": {
          "description": "Ids ordenados de los tests ocultos que fallan de forma estable. Todo test estable que falla da\n`NoListo` (`test_oculto_falla`), lo pruebe o no un requisito. Un veredicto viejo lee vacío.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "pendientes": {
          "description": "Tests de `[[entorno]]`, con su motivo. No entran al conteo. Un veredicto viejo lee vacío.\nCompletitud y el nivel por requisito llegan con la Tarea 9c; por ahora solo se listan.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/Pendiente"
          }
        },
        "puntajes": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/Puntaje"
          }
        },
        "repeticiones": {
          "description": "Repeticiones del oculto que corrieron. Un veredicto viejo lee 0.",
          "type": "integer",
          "format": "uint32",
          "default": 0,
          "minimum": 0
        },
        "repo": {
          "type": "string"
        },
        "requisitos": {
          "description": "Estado de cada requisito de la tarea. Un veredicto viejo lee vacío.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/EstadoRequisito"
          }
        },
        "rubricas": {
          "description": "Hashes de rúbrica, por ejemplo \"diseno@<hash>\".",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "sin_calibrar": {
          "description": "Dimensiones con veredicto que todavía no están calibradas. Un veredicto viejo lee vacío.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/Dimension"
          }
        },
        "tarea": {
          "type": "string"
        },
        "tasas": {
          "description": "Tasa de cada test inestable. Claves `contrato:<id>` u `oculto:<id>`. Un veredicto viejo lee vacío.",
          "type": "object",
          "additionalProperties": {
            "$ref": "#/$defs/TasaTest"
          },
          "default": {}
        },
        "v": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        }
      },
      "required": [
        "v",
        "tarea",
        "repo",
        "commit",
        "contrato",
        "oculto",
        "puntajes",
        "hallazgos",
        "estado",
        "costo_usd"
      ]
    },
    "VueltaEficiencia": {
      "description": "La vuelta de eficiencia de una corrida (Tarea 116): la primera regresión y si la vuelta corrió.",
      "type": "object",
      "properties": {
        "corrio": {
          "description": "Verdadero si el rol de la vuelta se lanzó al menos una vez.",
          "type": "boolean"
        },
        "motivo": {
          "description": "Por qué la fila se quedó con la primera evaluación. `None` si la segunda evaluación cuenta.",
          "type": [
            "string",
            "null"
          ]
        },
        "regresiones": {
          "description": "Medidas con regresión de la primera evaluación: cada una con su razón y sus dos números.",
          "type": "array",
          "items": {
            "$ref": "#/$defs/MedidaEficiencia"
          }
        }
      },
      "required": [
        "regresiones",
        "corrio"
      ]
    },
    "VueltaInstalacion": {
      "description": "La vuelta de instalación de una corrida: el builder vuelve con el arreglo si el producto no instala.",
      "type": "object",
      "properties": {
        "instalo": {
          "description": "Verdadero si el último veredicto ya no es un corte de instalación.",
          "type": "boolean"
        },
        "motivo": {
          "description": "Por qué una vuelta no corrió o no terminó. `None` si la vuelta corrió hasta el final.",
          "type": [
            "string",
            "null"
          ]
        },
        "pide_humano": {
          "description": "Verdadero si una persona debe mirar la tarea: el producto sigue sin instalar.",
          "type": "boolean"
        },
        "vueltas": {
          "description": "Vueltas del builder que se lanzaron. Como mucho, dos.",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        }
      },
      "required": [
        "vueltas",
        "instalo",
        "pide_humano"
      ]
    }
  }
}
```

### hallazgo

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Hallazgo",
  "description": "`severidad` va de 1 a 3.",
  "type": "object",
  "properties": {
    "archivo": {
      "type": "string"
    },
    "cita": {
      "type": "string"
    },
    "detalle": {
      "type": "string"
    },
    "dimension": {
      "$ref": "#/$defs/Dimension"
    },
    "fuente": {
      "$ref": "#/$defs/Fuente"
    },
    "id": {
      "description": "Estable: hash de dimensión, archivo y cita.",
      "type": "string",
      "default": ""
    },
    "impacto": {
      "description": "Ids de los requisitos que afecta.",
      "type": "array",
      "default": [],
      "items": {
        "type": "string"
      }
    },
    "linea": {
      "type": "integer",
      "format": "uint32",
      "minimum": 0
    },
    "previo": {
      "description": "Estaba en el estado inicial de la tarea. Un veredicto viejo lee false.",
      "type": "boolean",
      "default": false
    },
    "severidad": {
      "type": "integer",
      "format": "uint8",
      "maximum": 255,
      "minimum": 0
    }
  },
  "required": [
    "dimension",
    "severidad",
    "archivo",
    "linea",
    "cita",
    "detalle",
    "fuente"
  ],
  "$defs": {
    "Dimension": {
      "type": "string",
      "enum": [
        "funciona",
        "seguridad",
        "eficiencia",
        "estructura",
        "arquitectura",
        "diseno",
        "completitud",
        "entrega",
        "pruebas"
      ]
    },
    "Fuente": {
      "description": "Quién produjo un hallazgo: una sonda determinista, un juez con modelo, o el revisor de código\ncon modelo. Un veredicto escrito antes de `Revisor` (solo `Sonda` y `Juez`) sigue leyéndose.",
      "oneOf": [
        {
          "type": "object",
          "properties": {
            "Sonda": {
              "type": "string"
            }
          },
          "additionalProperties": false,
          "required": [
            "Sonda"
          ]
        },
        {
          "type": "object",
          "properties": {
            "Juez": {
              "type": "object",
              "properties": {
                "modelo": {
                  "type": "string"
                }
              },
              "required": [
                "modelo"
              ]
            }
          },
          "additionalProperties": false,
          "required": [
            "Juez"
          ]
        },
        {
          "type": "object",
          "properties": {
            "Revisor": {
              "type": "object",
              "properties": {
                "modelo": {
                  "type": "string"
                }
              },
              "required": [
                "modelo"
              ]
            }
          },
          "additionalProperties": false,
          "required": [
            "Revisor"
          ]
        }
      ]
    }
  }
}
```

### informe

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Informe",
  "description": "`riesgos` y `proximos_pasos` tienen como máximo 5 entradas.",
  "type": "object",
  "properties": {
    "avisos_previos": {
      "description": "Avisos de Seguridad que ya estaban en el estado inicial. No bloquean. Un informe viejo lee vacío.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/AvisoPrevio"
      }
    },
    "bloqueantes": {
      "description": "Ids de hallazgos.",
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "confianza": {
      "description": "Datos para decidir. Un informe viejo lee `Confianza` vacía.",
      "$ref": "#/$defs/Confianza",
      "default": {
        "ambiguedades": [],
        "avisos": [],
        "corridas_acumuladas": {},
        "evidencia_visible": [],
        "faltantes": [],
        "inestables": {},
        "items_inestables": {},
        "motivos_sin_calibrar": {},
        "repeticiones": 0,
        "requisitos_pendientes": [],
        "sin_calibrar": [],
        "sin_veredicto": [],
        "tests_pendientes": []
      }
    },
    "decision": {
      "$ref": "#/$defs/Decision"
    },
    "motivo": {
      "type": "string"
    },
    "proximos_pasos": {
      "type": "array",
      "items": {
        "$ref": "#/$defs/Accion"
      }
    },
    "requisitos": {
      "type": "array",
      "items": {
        "$ref": "#/$defs/EstadoRequisito"
      }
    },
    "resumen": {
      "description": "Prosa. Cada oración cita un id.",
      "type": "string"
    },
    "riesgos": {
      "type": "array",
      "items": {
        "$ref": "#/$defs/Accion"
      }
    }
  },
  "required": [
    "decision",
    "motivo",
    "requisitos",
    "bloqueantes",
    "riesgos",
    "proximos_pasos",
    "resumen"
  ],
  "$defs": {
    "Accion": {
      "description": "`refs` lleva ids de requisitos o hallazgos.",
      "type": "object",
      "properties": {
        "prioridad": {
          "type": "integer",
          "format": "uint8",
          "maximum": 255,
          "minimum": 0
        },
        "refs": {
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "texto": {
          "type": "string"
        }
      },
      "required": [
        "prioridad",
        "texto",
        "refs"
      ]
    },
    "AvisoPrevio": {
      "description": "Aviso de Seguridad que ya estaba en el estado inicial de la tarea. No bloquea.",
      "type": "object",
      "properties": {
        "aviso": {
          "description": "El id del aviso, como `RUSTSEC-2024-0001`, o la regla.",
          "type": "string"
        },
        "fuente": {
          "description": "Nombre de la sonda, como `cargo-audit`.",
          "type": "string"
        },
        "objeto": {
          "description": "El crate y su versión, o el archivo.",
          "type": "string"
        },
        "severidad": {
          "description": "Severidad del hallazgo original, de 1 a 3.",
          "type": "integer",
          "format": "uint8",
          "maximum": 255,
          "minimum": 0
        }
      },
      "required": [
        "fuente",
        "aviso",
        "objeto",
        "severidad"
      ]
    },
    "Confianza": {
      "description": "Lo que el veredicto no mide del todo: cuánto pesa la decisión (decisión 16). Sus campos salen del\n`Veredicto`, salvo `evidencia_visible`, que también lee la tarea.",
      "type": "object",
      "properties": {
        "ambiguedades": {
          "description": "Ambigüedades abiertas de la ficha, como `línea <n>: <frase>`. Salen de la revisión guardada del juez.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "avisos": {
          "description": "Avisos del veredicto, por ejemplo una corrida de Colab con red.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "corridas_acumuladas": {
          "description": "Corridas acumuladas de cada test inestable, con las mismas claves que `inestables`: sus muestras\nde esta evaluación y del historial de la versión (Tarea 39). Un informe viejo lee vacío.",
          "type": "object",
          "additionalProperties": {
            "type": "integer",
            "format": "uint32",
            "minimum": 0
          },
          "default": {}
        },
        "evidencia_visible": {
          "description": "Requisitos cuya evidencia medida es solo del contrato, como `<id>: evidencia visible al builder`.\nUn requisito entra si una referencia `contrato:` aporta un resultado medido (pasa, falla o inestable)\ny ningún test oculto suyo lo aporta. Un test del contrato `ausente`, `omite`, `pendiente` o `excluido`\nno cuenta. El builder ve esos tests (decisión 50). Un informe viejo lee vacío.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "faltantes": {
          "description": "Ítems sin sonda para el lenguaje, de todos los puntajes, en el orden de las dimensiones.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/ItemFaltante"
          }
        },
        "inestables": {
          "description": "Tests inestables con su tasa. Claves `contrato:<id>` u `oculto:<id>`, como `Veredicto.tasas`.",
          "type": "object",
          "additionalProperties": {
            "$ref": "#/$defs/TasaTest"
          },
          "default": {}
        },
        "items_inestables": {
          "description": "Ítems del juez que `evaluar` excluyó por inestables, por dimensión. Un informe viejo lee vacío.",
          "type": "object",
          "properties": {
            "arquitectura": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "completitud": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "diseno": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "eficiencia": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "entrega": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "estructura": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "funciona": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "pruebas": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "seguridad": {
              "type": "array",
              "items": {
                "type": "string"
              }
            }
          },
          "additionalProperties": false,
          "default": {}
        },
        "motivos_sin_calibrar": {
          "description": "Motivo de cada dimensión de `sin_calibrar` que no calibra por su huella. Clave: la dimensión.",
          "type": "object",
          "properties": {
            "arquitectura": {
              "type": "string"
            },
            "completitud": {
              "type": "string"
            },
            "diseno": {
              "type": "string"
            },
            "eficiencia": {
              "type": "string"
            },
            "entrega": {
              "type": "string"
            },
            "estructura": {
              "type": "string"
            },
            "funciona": {
              "type": "string"
            },
            "pruebas": {
              "type": "string"
            },
            "seguridad": {
              "type": "string"
            }
          },
          "additionalProperties": false,
          "default": {}
        },
        "repeticiones": {
          "description": "Repeticiones del oculto que corrieron.",
          "type": "integer",
          "format": "uint32",
          "default": 0,
          "minimum": 0
        },
        "requisitos_pendientes": {
          "description": "Requisitos en estado `Pendiente`: un test falla por el entorno.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "sin_calibrar": {
          "description": "Dimensiones con veredicto que no están calibradas.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/Dimension"
          }
        },
        "sin_veredicto": {
          "description": "Dimensiones sin veredicto, con su motivo.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/ParteSinVeredicto"
          }
        },
        "tests_pendientes": {
          "description": "Tests de `[[entorno]]` con su motivo.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/Pendiente"
          }
        }
      }
    },
    "Cumplimiento": {
      "type": "string",
      "enum": [
        "cumplido",
        "parcial",
        "ausente",
        "sin_veredicto",
        "pendiente"
      ]
    },
    "Decision": {
      "oneOf": [
        {
          "type": "string",
          "enum": [
            "listo",
            "no_listo",
            "bloqueado"
          ]
        },
        {
          "description": "Una dimensión que bloquea no tiene veredicto: no hay \"listo\" ni \"no listo\" que decir (decisión 48).",
          "type": "string",
          "const": "sin_decision"
        }
      ]
    },
    "Dimension": {
      "type": "string",
      "enum": [
        "funciona",
        "seguridad",
        "eficiencia",
        "estructura",
        "arquitectura",
        "diseno",
        "completitud",
        "entrega",
        "pruebas"
      ]
    },
    "EstadoRequisito": {
      "type": "object",
      "properties": {
        "cumplimiento": {
          "$ref": "#/$defs/Cumplimiento"
        },
        "evidencia": {
          "description": "Ids de tests, escenarios o hallazgos.",
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "id": {
          "type": "string"
        },
        "nivel": {
          "description": "Nivel de completitud de 0 a 3. `None` si no hay veredicto o está pendiente (Tarea 9c).",
          "type": [
            "integer",
            "null"
          ],
          "format": "uint8",
          "default": null,
          "maximum": 255,
          "minimum": 0
        },
        "peso": {
          "type": "integer",
          "format": "uint8",
          "maximum": 255,
          "minimum": 0
        },
        "titulo": {
          "type": "string"
        }
      },
      "required": [
        "id",
        "titulo",
        "peso",
        "cumplimiento",
        "evidencia"
      ]
    },
    "ItemFaltante": {
      "description": "Un ítem de rúbrica que ninguna sonda mide para el lenguaje de la tarea, con el motivo (Tarea 31).",
      "type": "object",
      "properties": {
        "item": {
          "type": "string"
        },
        "motivo": {
          "type": "string"
        }
      },
      "required": [
        "item",
        "motivo"
      ]
    },
    "ParteSinVeredicto": {
      "description": "Una dimensión sin veredicto y el motivo.",
      "type": "object",
      "properties": {
        "dimension": {
          "$ref": "#/$defs/Dimension"
        },
        "motivo": {
          "type": "string"
        }
      },
      "required": [
        "dimension",
        "motivo"
      ]
    },
    "Pendiente": {
      "description": "Test que falla por el entorno y no se cobra al producto. Figura en el informe con su motivo.",
      "type": "object",
      "properties": {
        "colab": {
          "description": "Resultado importado de Colab: \"pasa\", \"falla\", \"omite\" o \"inestable\". Ausente si no se importó.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "motivo": {
          "type": "string"
        },
        "tasa": {
          "description": "Tasa de aprobación si Colab dejó el test inestable entre repeticiones. Ausente en un test estable.",
          "anyOf": [
            {
              "$ref": "#/$defs/TasaTest"
            },
            {
              "type": "null"
            }
          ],
          "default": null
        },
        "test": {
          "description": "Id del test con forma `archivo::nombre`.",
          "type": "string"
        }
      },
      "required": [
        "test",
        "motivo"
      ]
    },
    "TasaTest": {
      "description": "Tasa de aprobación de un test inestable, con la cota inferior de Wilson al 90%.",
      "type": "object",
      "properties": {
        "pasa": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "total": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "wilson_inf": {
          "type": "number",
          "format": "double"
        }
      },
      "required": [
        "pasa",
        "total",
        "wilson_inf"
      ]
    }
  }
}
```

### nivelitem

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "NivelItem",
  "description": "Nivel de un ítem de rúbrica. `nivel` va de 0 a 3.",
  "type": "object",
  "properties": {
    "evidencia": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "fuente": {
      "$ref": "#/$defs/Fuente"
    },
    "item": {
      "type": "string"
    },
    "nivel": {
      "type": "integer",
      "format": "uint8",
      "maximum": 255,
      "minimum": 0
    }
  },
  "required": [
    "item",
    "nivel",
    "evidencia",
    "fuente"
  ],
  "$defs": {
    "Fuente": {
      "description": "Quién produjo un hallazgo: una sonda determinista, un juez con modelo, o el revisor de código\ncon modelo. Un veredicto escrito antes de `Revisor` (solo `Sonda` y `Juez`) sigue leyéndose.",
      "oneOf": [
        {
          "type": "object",
          "properties": {
            "Sonda": {
              "type": "string"
            }
          },
          "additionalProperties": false,
          "required": [
            "Sonda"
          ]
        },
        {
          "type": "object",
          "properties": {
            "Juez": {
              "type": "object",
              "properties": {
                "modelo": {
                  "type": "string"
                }
              },
              "required": [
                "modelo"
              ]
            }
          },
          "additionalProperties": false,
          "required": [
            "Juez"
          ]
        },
        {
          "type": "object",
          "properties": {
            "Revisor": {
              "type": "object",
              "properties": {
                "modelo": {
                  "type": "string"
                }
              },
              "required": [
                "modelo"
              ]
            }
          },
          "additionalProperties": false,
          "required": [
            "Revisor"
          ]
        }
      ]
    }
  }
}
```

### pedido

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Pedido",
  "type": "object",
  "properties": {
    "checkeable": {
      "type": "boolean"
    },
    "rol": {
      "$ref": "#/$defs/Rol"
    },
    "tipo": {
      "type": "string"
    },
    "tokens_estimados": {
      "type": "integer",
      "format": "uint32",
      "minimum": 0
    }
  },
  "required": [
    "rol",
    "tipo",
    "checkeable",
    "tokens_estimados"
  ],
  "$defs": {
    "Rol": {
      "type": "string",
      "enum": [
        "planifica",
        "organiza",
        "construye",
        "verifica",
        "juzga",
        "delega"
      ]
    }
  }
}
```

### pendiente

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Pendiente",
  "description": "Test que falla por el entorno y no se cobra al producto. Figura en el informe con su motivo.",
  "type": "object",
  "properties": {
    "colab": {
      "description": "Resultado importado de Colab: \"pasa\", \"falla\", \"omite\" o \"inestable\". Ausente si no se importó.",
      "type": [
        "string",
        "null"
      ],
      "default": null
    },
    "motivo": {
      "type": "string"
    },
    "tasa": {
      "description": "Tasa de aprobación si Colab dejó el test inestable entre repeticiones. Ausente en un test estable.",
      "anyOf": [
        {
          "$ref": "#/$defs/TasaTest"
        },
        {
          "type": "null"
        }
      ],
      "default": null
    },
    "test": {
      "description": "Id del test con forma `archivo::nombre`.",
      "type": "string"
    }
  },
  "required": [
    "test",
    "motivo"
  ],
  "$defs": {
    "TasaTest": {
      "description": "Tasa de aprobación de un test inestable, con la cota inferior de Wilson al 90%.",
      "type": "object",
      "properties": {
        "pasa": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "total": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "wilson_inf": {
          "type": "number",
          "format": "double"
        }
      },
      "required": [
        "pasa",
        "total",
        "wilson_inf"
      ]
    }
  }
}
```

### politica

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Politica",
  "description": "Candidatos por clave `\"<rol>:<tipo>\"`, con el rol en snake_case.",
  "type": "object",
  "properties": {
    "estadisticas": {
      "type": "object",
      "additionalProperties": {
        "type": "array",
        "items": {
          "$ref": "#/$defs/Candidato"
        }
      },
      "default": {}
    },
    "propuestas": {
      "description": "Cambios sugeridos en los roles fijos. Route no los lee.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/Propuesta"
      }
    },
    "propuestas_forma": {
      "description": "Cambios de forma sugeridos. Route no los lee.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/PropuestaForma"
      }
    },
    "v": {
      "type": "integer",
      "format": "uint32",
      "default": 1,
      "minimum": 0
    }
  },
  "$defs": {
    "Candidato": {
      "description": "Un modelo con sus estadísticas. `wilson_inf` es la cota inferior de Wilson de la tasa de éxito.",
      "type": "object",
      "properties": {
        "exitos": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "modelo": {
          "type": "string"
        },
        "n": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "proveedor": {
          "anyOf": [
            {
              "$ref": "#/$defs/Proveedor"
            },
            {
              "type": "null"
            }
          ]
        },
        "usd_medio": {
          "type": "number",
          "format": "double"
        },
        "via": {
          "description": "`Cupo` o `Api`.",
          "$ref": "#/$defs/Via"
        },
        "wilson_inf": {
          "type": "number",
          "format": "double"
        }
      },
      "required": [
        "modelo",
        "via",
        "n",
        "exitos",
        "wilson_inf",
        "usd_medio"
      ]
    },
    "Diferencia": {
      "description": "Cambio esperado al aplicar la propuesta. `usd` positivo significa que ahorra.",
      "type": "object",
      "properties": {
        "exito": {
          "description": "Tasa de éxito propuesta menos la actual.",
          "type": "number",
          "format": "double"
        },
        "usd": {
          "description": "USD medio actual menos el propuesto.",
          "type": "number",
          "format": "double"
        }
      },
      "required": [
        "exito",
        "usd"
      ]
    },
    "Evidencia": {
      "description": "Evidencia de una propuesta: el modelo actual de `root.toml` y el propuesto.",
      "type": "object",
      "properties": {
        "actual": {
          "$ref": "#/$defs/EvidenciaModelo"
        },
        "propuesto": {
          "$ref": "#/$defs/EvidenciaModelo"
        }
      },
      "required": [
        "actual",
        "propuesto"
      ]
    },
    "EvidenciaForma": {
      "description": "Evidencia de una forma: n, éxitos, cota de Wilson, USD medio e ids de las filas.",
      "type": "object",
      "properties": {
        "exitos": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "filas": {
          "description": "Ids de las filas válidas que cuentan para esta forma, ordenados.",
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "forma": {
          "$ref": "#/$defs/Forma"
        },
        "n": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "usd_medio": {
          "type": "number",
          "format": "double"
        },
        "wilson_inf": {
          "type": "number",
          "format": "double"
        }
      },
      "required": [
        "forma",
        "n",
        "exitos",
        "wilson_inf",
        "usd_medio",
        "filas"
      ]
    },
    "EvidenciaModelo": {
      "description": "Estadísticas de un modelo en una tarea, con los ids de las filas que lo sustentan.",
      "type": "object",
      "properties": {
        "exitos": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "filas": {
          "description": "Ids de las filas válidas que cuentan para este modelo, ordenados.",
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "modelo": {
          "type": "string"
        },
        "n": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "usd_medio": {
          "type": "number",
          "format": "double"
        },
        "wilson_inf": {
          "type": "number",
          "format": "double"
        }
      },
      "required": [
        "modelo",
        "n",
        "exitos",
        "wilson_inf",
        "usd_medio",
        "filas"
      ]
    },
    "Forma": {
      "description": "Forma de una corrida (decisión 28): roles en orden, si hubo verificador y la configuración.",
      "type": "object",
      "properties": {
        "config": {
          "type": "string"
        },
        "roles": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/Rol"
          }
        },
        "verificador": {
          "type": "boolean"
        }
      },
      "required": [
        "roles",
        "verificador",
        "config"
      ]
    },
    "Propuesta": {
      "description": "Cambio que Aprende sugiere en un rol fijo. El usuario lo aplica a mano en `root.toml`.",
      "type": "object",
      "properties": {
        "diferencia_esperada": {
          "$ref": "#/$defs/Diferencia"
        },
        "evidencia": {
          "$ref": "#/$defs/Evidencia"
        },
        "modelo_actual": {
          "type": "string"
        },
        "modelo_propuesto": {
          "type": "string"
        },
        "rol": {
          "$ref": "#/$defs/Rol"
        },
        "tarea": {
          "type": "string"
        }
      },
      "required": [
        "rol",
        "tarea",
        "modelo_actual",
        "modelo_propuesto",
        "evidencia",
        "diferencia_esperada"
      ]
    },
    "PropuestaForma": {
      "description": "Cambio de forma sugerido para una tarea. Route no lo lee: el usuario lo aplica a mano.",
      "type": "object",
      "properties": {
        "actual": {
          "$ref": "#/$defs/EvidenciaForma"
        },
        "diferencia_esperada": {
          "$ref": "#/$defs/Diferencia"
        },
        "propuesta": {
          "$ref": "#/$defs/EvidenciaForma"
        },
        "tarea": {
          "type": "string"
        }
      },
      "required": [
        "tarea",
        "actual",
        "propuesta",
        "diferencia_esperada"
      ]
    },
    "Proveedor": {
      "type": "string",
      "enum": [
        "anthropic",
        "deepseek"
      ]
    },
    "Rol": {
      "type": "string",
      "enum": [
        "planifica",
        "organiza",
        "construye",
        "verifica",
        "juzga",
        "delega"
      ]
    },
    "Via": {
      "description": "`Oraculo` significa no llamar a ningún modelo.",
      "oneOf": [
        {
          "type": "string",
          "enum": [
            "cupo",
            "api",
            "oraculo"
          ]
        },
        {
          "description": "Sesión de Claude en la nube. Route nunca la elige; solo `observe::uso` la cuenta.",
          "type": "string",
          "const": "nube"
        }
      ]
    }
  }
}
```

### propuesta

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Propuesta",
  "description": "Cambio que Aprende sugiere en un rol fijo. El usuario lo aplica a mano en `root.toml`.",
  "type": "object",
  "properties": {
    "diferencia_esperada": {
      "$ref": "#/$defs/Diferencia"
    },
    "evidencia": {
      "$ref": "#/$defs/Evidencia"
    },
    "modelo_actual": {
      "type": "string"
    },
    "modelo_propuesto": {
      "type": "string"
    },
    "rol": {
      "$ref": "#/$defs/Rol"
    },
    "tarea": {
      "type": "string"
    }
  },
  "required": [
    "rol",
    "tarea",
    "modelo_actual",
    "modelo_propuesto",
    "evidencia",
    "diferencia_esperada"
  ],
  "$defs": {
    "Diferencia": {
      "description": "Cambio esperado al aplicar la propuesta. `usd` positivo significa que ahorra.",
      "type": "object",
      "properties": {
        "exito": {
          "description": "Tasa de éxito propuesta menos la actual.",
          "type": "number",
          "format": "double"
        },
        "usd": {
          "description": "USD medio actual menos el propuesto.",
          "type": "number",
          "format": "double"
        }
      },
      "required": [
        "exito",
        "usd"
      ]
    },
    "Evidencia": {
      "description": "Evidencia de una propuesta: el modelo actual de `root.toml` y el propuesto.",
      "type": "object",
      "properties": {
        "actual": {
          "$ref": "#/$defs/EvidenciaModelo"
        },
        "propuesto": {
          "$ref": "#/$defs/EvidenciaModelo"
        }
      },
      "required": [
        "actual",
        "propuesto"
      ]
    },
    "EvidenciaModelo": {
      "description": "Estadísticas de un modelo en una tarea, con los ids de las filas que lo sustentan.",
      "type": "object",
      "properties": {
        "exitos": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "filas": {
          "description": "Ids de las filas válidas que cuentan para este modelo, ordenados.",
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "modelo": {
          "type": "string"
        },
        "n": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "usd_medio": {
          "type": "number",
          "format": "double"
        },
        "wilson_inf": {
          "type": "number",
          "format": "double"
        }
      },
      "required": [
        "modelo",
        "n",
        "exitos",
        "wilson_inf",
        "usd_medio",
        "filas"
      ]
    },
    "Rol": {
      "type": "string",
      "enum": [
        "planifica",
        "organiza",
        "construye",
        "verifica",
        "juzga",
        "delega"
      ]
    }
  }
}
```

### puntaje

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Puntaje",
  "description": "`valor` va de 0 a 1.",
  "type": "object",
  "properties": {
    "calibrada": {
      "type": "boolean"
    },
    "dimension": {
      "$ref": "#/$defs/Dimension"
    },
    "exactitud_balanceada": {
      "type": [
        "number",
        "null"
      ],
      "format": "float"
    },
    "faltantes": {
      "description": "Ítems de la dimensión que ninguna sonda mide para el lenguaje de la tarea.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/ItemFaltante"
      }
    },
    "inestables": {
      "description": "Ítems del juez que `evaluar` dejó fuera por inestables. No entran al `valor` ni a la cobertura.\nUn puntaje sin el campo vale vacía.",
      "type": "array",
      "default": [],
      "items": {
        "type": "string"
      }
    },
    "items": {
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/NivelItem"
      }
    },
    "motivo_sin_calibrar": {
      "description": "Por qué el puntaje no está calibrado por su huella, como \"calibración de otro juez\".\n`None` si está calibrado o si no hay fila con muestra suficiente.",
      "type": [
        "string",
        "null"
      ],
      "default": null
    },
    "no_aplica": {
      "description": "Por qué la tarea no pide la dimensión. Con `Some`, `sin_veredicto` queda vacío y `valor` vale 0.",
      "type": [
        "string",
        "null"
      ],
      "default": null
    },
    "sin_veredicto": {
      "description": "Por qué la dimensión no tiene veredicto. Con `Some`, `valor` vale 0 y ningún lector lo usa.",
      "type": [
        "string",
        "null"
      ],
      "default": null
    },
    "valor": {
      "type": "number",
      "format": "float"
    }
  },
  "required": [
    "dimension",
    "valor",
    "calibrada"
  ],
  "$defs": {
    "Dimension": {
      "type": "string",
      "enum": [
        "funciona",
        "seguridad",
        "eficiencia",
        "estructura",
        "arquitectura",
        "diseno",
        "completitud",
        "entrega",
        "pruebas"
      ]
    },
    "Fuente": {
      "description": "Quién produjo un hallazgo: una sonda determinista, un juez con modelo, o el revisor de código\ncon modelo. Un veredicto escrito antes de `Revisor` (solo `Sonda` y `Juez`) sigue leyéndose.",
      "oneOf": [
        {
          "type": "object",
          "properties": {
            "Sonda": {
              "type": "string"
            }
          },
          "additionalProperties": false,
          "required": [
            "Sonda"
          ]
        },
        {
          "type": "object",
          "properties": {
            "Juez": {
              "type": "object",
              "properties": {
                "modelo": {
                  "type": "string"
                }
              },
              "required": [
                "modelo"
              ]
            }
          },
          "additionalProperties": false,
          "required": [
            "Juez"
          ]
        },
        {
          "type": "object",
          "properties": {
            "Revisor": {
              "type": "object",
              "properties": {
                "modelo": {
                  "type": "string"
                }
              },
              "required": [
                "modelo"
              ]
            }
          },
          "additionalProperties": false,
          "required": [
            "Revisor"
          ]
        }
      ]
    },
    "ItemFaltante": {
      "description": "Un ítem de rúbrica que ninguna sonda mide para el lenguaje de la tarea, con el motivo (Tarea 31).",
      "type": "object",
      "properties": {
        "item": {
          "type": "string"
        },
        "motivo": {
          "type": "string"
        }
      },
      "required": [
        "item",
        "motivo"
      ]
    },
    "NivelItem": {
      "description": "Nivel de un ítem de rúbrica. `nivel` va de 0 a 3.",
      "type": "object",
      "properties": {
        "evidencia": {
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "fuente": {
          "$ref": "#/$defs/Fuente"
        },
        "item": {
          "type": "string"
        },
        "nivel": {
          "type": "integer",
          "format": "uint8",
          "maximum": 255,
          "minimum": 0
        }
      },
      "required": [
        "item",
        "nivel",
        "evidencia",
        "fuente"
      ]
    }
  }
}
```

### replay

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Replay",
  "description": "Resultado de `aprende --replay`. Mejora positiva en `mejora_usd` significa que la política ahorra.",
  "type": "object",
  "properties": {
    "advertencia": {
      "type": [
        "string",
        "null"
      ]
    },
    "aprendida": {
      "$ref": "#/$defs/MetricaPolitica"
    },
    "entrenamiento": {
      "type": "integer",
      "format": "uint32",
      "minimum": 0
    },
    "medicion": {
      "type": "integer",
      "format": "uint32",
      "minimum": 0
    },
    "mejora_exito": {
      "type": [
        "number",
        "null"
      ],
      "format": "double"
    },
    "mejora_usd": {
      "type": [
        "number",
        "null"
      ],
      "format": "double"
    },
    "root_toml": {
      "$ref": "#/$defs/MetricaPolitica"
    }
  },
  "required": [
    "entrenamiento",
    "medicion",
    "aprendida",
    "root_toml"
  ],
  "$defs": {
    "MetricaPolitica": {
      "description": "Métrica de una política sobre las filas de medición que coinciden con su elección.\n`exito` y `usd_medio` son `None` si no hay filas cubiertas.",
      "type": "object",
      "properties": {
        "cubiertas": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "exito": {
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        },
        "usd_medio": {
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        }
      },
      "required": [
        "cubiertas"
      ]
    }
  }
}
```

### resumen

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Resumen",
  "type": "object",
  "properties": {
    "intervenciones": {
      "type": "integer",
      "format": "uint32",
      "minimum": 0
    },
    "invalida": {
      "type": "boolean"
    },
    "minutos": {
      "type": "number",
      "format": "double"
    },
    "turnos": {
      "type": "integer",
      "format": "uint32",
      "minimum": 0
    },
    "usd_api": {
      "type": "number",
      "format": "double"
    },
    "usd_cupo": {
      "type": "number",
      "format": "double"
    }
  },
  "required": [
    "usd_api",
    "usd_cupo",
    "minutos",
    "turnos",
    "intervenciones",
    "invalida"
  ]
}
```

### revision

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Revision",
  "description": "Resultado de revisar un spec. `ambiguedades` queda vacía hasta que corra el juez.\n`juez` es `\"ok\"` (el JSON parseó), `\"sin_veredicto: <causa>\"` o `\"no pedido\"` (con `--solo-deterministas`).\nSin juez, la causa es `juez no corrido`.",
  "type": "object",
  "properties": {
    "ambiguedades": {
      "type": "array",
      "items": {
        "$ref": "#/$defs/Ambiguedad"
      }
    },
    "descartadas": {
      "description": "Frases que el juez citó y el gate de evidencia descartó.",
      "type": "array",
      "default": [],
      "items": {
        "type": "string"
      }
    },
    "hallazgos": {
      "type": "array",
      "items": {
        "$ref": "#/$defs/HallazgoFicha"
      }
    },
    "juez": {
      "type": "string"
    }
  },
  "required": [
    "hallazgos",
    "ambiguedades",
    "juez"
  ],
  "$defs": {
    "Ambiguedad": {
      "description": "Una frase con dos lecturas posibles. La produce el juez y la acepta el gate de evidencia.",
      "type": "object",
      "properties": {
        "frase": {
          "type": "string"
        },
        "lectura_a": {
          "type": "string"
        },
        "lectura_b": {
          "type": "string"
        },
        "linea": {
          "type": "integer",
          "format": "uint",
          "minimum": 0
        }
      },
      "required": [
        "frase",
        "linea",
        "lectura_a",
        "lectura_b"
      ]
    },
    "HallazgoFicha": {
      "description": "Un hallazgo de las reglas deterministas. `linea` es la línea del SPEC.md.",
      "type": "object",
      "properties": {
        "cita": {
          "type": "string"
        },
        "detalle": {
          "type": "string"
        },
        "linea": {
          "type": "integer",
          "format": "uint",
          "minimum": 0
        },
        "regla": {
          "type": "string"
        }
      },
      "required": [
        "regla",
        "linea",
        "cita",
        "detalle"
      ]
    }
  }
}
```

### sinpresupuesto

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "SinPresupuesto",
  "description": "No hay vía con margen. `reabre` es el epoch en segundos del próximo momento con margen.",
  "type": "object",
  "properties": {
    "motivo": {
      "type": "string"
    },
    "reabre": {
      "type": "number",
      "format": "double"
    }
  },
  "required": [
    "reabre",
    "motivo"
  ]
}
```

### uso

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Uso",
  "description": "Gasto medido en USD equivalentes de lista. Lo arma `observe::uso`.",
  "type": "object",
  "properties": {
    "api_mes_usd": {
      "description": "Gasto de API del mes calendario.",
      "type": "number",
      "format": "double"
    },
    "cupo_bloque_inicio": {
      "description": "Epoch en segundos del primer evento del bloque vigente. `None` si no hay bloque.",
      "type": [
        "number",
        "null"
      ],
      "format": "double",
      "default": null
    },
    "cupo_bloque_usd": {
      "description": "Gasto de cupo del bloque vigente.",
      "type": "number",
      "format": "double"
    },
    "nube_mes_usd": {
      "description": "Gasto de sesiones en la nube del mes calendario.",
      "type": "number",
      "format": "double"
    }
  },
  "required": [
    "cupo_bloque_usd",
    "api_mes_usd",
    "nube_mes_usd"
  ]
}
```

### usomargenes

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "UsoMargenes",
  "description": "Salida de `r00t observa uso`: gasto, márgenes y el aviso de la nube.",
  "type": "object",
  "properties": {
    "aviso": {
      "type": "string"
    },
    "margenes": {
      "$ref": "#/$defs/Margenes"
    },
    "reservas_viejas": {
      "description": "Reservas de API abiertas con más de dos veces `timeout_juez_s`. Solo un humano las corrige.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/ReservaVieja"
      }
    },
    "uso": {
      "$ref": "#/$defs/Uso"
    }
  },
  "required": [
    "uso",
    "margenes",
    "aviso"
  ],
  "$defs": {
    "MargenTope": {
      "description": "Gasto y margen de un tope.",
      "type": "object",
      "properties": {
        "fraccion": {
          "description": "Usado sobre tope. Puede pasar de 1 si el gasto superó el tope.",
          "type": "number",
          "format": "double"
        },
        "lleno": {
          "description": "`usado_usd >= tope_usd`.",
          "type": "boolean"
        },
        "reabre": {
          "description": "Cupo: fin del bloque vigente. API y nube: inicio del mes siguiente. `None` si no está lleno.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        },
        "restante_usd": {
          "description": "Lo que queda del tope, sin bajar de cero.",
          "type": "number",
          "format": "double"
        },
        "tope_usd": {
          "type": "number",
          "format": "double"
        },
        "usado_usd": {
          "type": "number",
          "format": "double"
        }
      },
      "required": [
        "usado_usd",
        "tope_usd",
        "fraccion",
        "restante_usd",
        "lleno"
      ]
    },
    "Margenes": {
      "description": "Márgenes de los tres topes del balance.",
      "type": "object",
      "properties": {
        "api": {
          "$ref": "#/$defs/MargenTope"
        },
        "cupo": {
          "$ref": "#/$defs/MargenTope"
        },
        "nube": {
          "$ref": "#/$defs/MargenTope"
        }
      },
      "required": [
        "cupo",
        "api",
        "nube"
      ]
    },
    "ReservaVieja": {
      "description": "Una reserva de API abierta y vieja. `r00t observa uso` la lista para que un humano la corrija.",
      "type": "object",
      "properties": {
        "antiguedad_s": {
          "description": "Segundos desde que se escribió la reserva, hasta el momento de la consulta.",
          "type": "number",
          "format": "double"
        },
        "corrida": {
          "type": "string"
        },
        "modelo": {
          "description": "Modelo de la llamada, si la reserva lo trae.",
          "type": [
            "string",
            "null"
          ]
        },
        "reserva": {
          "description": "Id de la reserva. `None` si la reserva no trae id.",
          "type": [
            "string",
            "null"
          ]
        },
        "usd": {
          "description": "Costo de peor caso que la reserva apartó.",
          "type": "number",
          "format": "double"
        }
      },
      "required": [
        "corrida",
        "antiguedad_s",
        "usd"
      ]
    },
    "Uso": {
      "description": "Gasto medido en USD equivalentes de lista. Lo arma `observe::uso`.",
      "type": "object",
      "properties": {
        "api_mes_usd": {
          "description": "Gasto de API del mes calendario.",
          "type": "number",
          "format": "double"
        },
        "cupo_bloque_inicio": {
          "description": "Epoch en segundos del primer evento del bloque vigente. `None` si no hay bloque.",
          "type": [
            "number",
            "null"
          ],
          "format": "double",
          "default": null
        },
        "cupo_bloque_usd": {
          "description": "Gasto de cupo del bloque vigente.",
          "type": "number",
          "format": "double"
        },
        "nube_mes_usd": {
          "description": "Gasto de sesiones en la nube del mes calendario.",
          "type": "number",
          "format": "double"
        }
      },
      "required": [
        "cupo_bloque_usd",
        "api_mes_usd",
        "nube_mes_usd"
      ]
    }
  }
}
```

### validez

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Validez",
  "description": "Resultado de `validar`. Cada métrica lleva su `valor`, su `cumple` y, si no se mide, su `motivo`.",
  "type": "object",
  "properties": {
    "acuerdo_decision": {
      "description": "Paquetes con decisión del usuario que Root también decidió; coinciden las `Decision`. `cumple`: 5 de 6 de\nlos paquetes que Root decidió, con al menos 6 (decisión 13).",
      "$ref": "#/$defs/Metrica"
    },
    "avisos": {
      "description": "Casos que quedaron fuera o datos que faltan, con su motivo.",
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "defectos": {
      "description": "Un detalle por defecto de `defectos.toml`, en su orden. Vacío sin `defectos.toml` o sin defectos.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/DetalleDefecto"
      }
    },
    "exactitud_orden": {
      "description": "Fracción de pares de `orden.toml` que Root ordena como el resultado medido. Umbral 1,0.",
      "$ref": "#/$defs/Metrica"
    },
    "exactitud_orden_comun": {
      "description": "Como `exactitud_orden`, pero a igual decisión compara solo las dimensiones con valor en los dos lados.\nUn empate no es acierto. Sin umbral.",
      "$ref": "#/$defs/Metrica",
      "default": {
        "aciertos": null,
        "casos": 0,
        "cumple": null,
        "motivo": "validez.json anterior: métrica no medida",
        "umbral": null,
        "valor": null
      }
    },
    "fp_control_revisor": {
      "description": "Controles de `orden.toml` con hallazgos del revisor. Sin `orden.toml`, ceros.",
      "$ref": "#/$defs/FpControlRevisor",
      "default": {
        "con_severidad_2_o_mas": 0,
        "con_severidad_3": 0,
        "controles": 0
      }
    },
    "kappa_dimension": {
      "description": "Una entrada por dimensión, en el orden de `TODAS_LAS_DIMENSIONES`. Compara el nivel del usuario (promedio\npesado de sus ítems) con `3·valor` de Root, paquete a paquete; `casos` cuenta paquetes. Eficiencia sale sin\nmedir. `cumple`: kappa >= 0,6.",
      "type": "array",
      "items": {
        "$ref": "#/$defs/Kappa"
      }
    },
    "kappa_item": {
      "description": "Una entrada por ítem de los formularios (diagnóstico, sin Eficiencia). Sin umbral: un kappa bajo marca un\nancla ambigua.",
      "type": "array",
      "items": {
        "$ref": "#/$defs/Kappa"
      }
    },
    "orden_revisor": {
      "description": "Pares que el revisor ordena bien, invierte o empata. Sin `orden.toml`, ceros.",
      "$ref": "#/$defs/OrdenRevisor",
      "default": {
        "bien": 0,
        "empates": 0,
        "invertidos": 0
      }
    },
    "pares": {
      "description": "Un detalle por par de `orden.toml`, en su orden. Vacío sin `orden.toml` o sin pares.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/DetallePar"
      }
    },
    "recall": {
      "description": "Fracción de defectos reales que Root encuentra: hallazgo con `archivo` y `linea` a ±3, o test rojo.\nUn hallazgo del revisor cuenta solo con la compuerta de `calibracion-revisor.json` abierta para el\nveredicto (ver `compuerta_abierta`). Umbral 0,8.",
      "$ref": "#/$defs/Metrica"
    },
    "recall_linea": {
      "description": "Fracción de defectos reales con hallazgo a `TOLERANCIA_LINEAS` líneas o menos. Sin umbral.",
      "$ref": "#/$defs/Metrica",
      "default": {
        "aciertos": null,
        "casos": 0,
        "cumple": null,
        "motivo": "validez.json anterior: métrica no medida",
        "umbral": null,
        "valor": null
      }
    },
    "recall_perdido_por_ruteo": {
      "description": "De los bloques con hallazgo del revisor, la fracción cuyo hallazgo cae en un trozo que el ruteo habría\nsaltado. Solo con `revisar_todo`. Sin umbral.",
      "$ref": "#/$defs/Metrica",
      "default": {
        "aciertos": null,
        "casos": 0,
        "cumple": null,
        "motivo": "validez.json anterior: métrica no medida",
        "umbral": null,
        "valor": null
      }
    },
    "recall_por_fuente": {
      "description": "Recall de cada fuente: un bloque cuenta para una fuente si un hallazgo suyo cae en su rango. Sin umbral.",
      "$ref": "#/$defs/RecallPorFuente",
      "default": {
        "juez": {
          "aciertos": null,
          "casos": 0,
          "cumple": null,
          "motivo": "validez.json anterior: métrica no medida",
          "umbral": null,
          "valor": null
        },
        "mutacion": {
          "aciertos": null,
          "casos": 0,
          "cumple": null,
          "motivo": "validez.json anterior: métrica no medida",
          "umbral": null,
          "valor": null
        },
        "revisor": {
          "aciertos": null,
          "casos": 0,
          "cumple": null,
          "motivo": "validez.json anterior: métrica no medida",
          "umbral": null,
          "valor": null
        },
        "sonda": {
          "aciertos": null,
          "casos": 0,
          "cumple": null,
          "motivo": "validez.json anterior: métrica no medida",
          "umbral": null,
          "valor": null
        }
      }
    },
    "recall_test": {
      "description": "Fracción de defectos reales con test rojo. Sin umbral.",
      "$ref": "#/$defs/Metrica",
      "default": {
        "aciertos": null,
        "casos": 0,
        "cumple": null,
        "motivo": "validez.json anterior: métrica no medida",
        "umbral": null,
        "valor": null
      }
    },
    "spearman": {
      "description": "Spearman entre el `orden` de los formularios y el orden de Root. Sin umbral.",
      "$ref": "#/$defs/Metrica"
    },
    "v": {
      "type": "integer",
      "format": "uint32",
      "minimum": 0
    }
  },
  "required": [
    "v",
    "exactitud_orden",
    "recall",
    "acuerdo_decision",
    "kappa_dimension",
    "kappa_item",
    "spearman",
    "avisos"
  ],
  "$defs": {
    "Decision": {
      "oneOf": [
        {
          "type": "string",
          "enum": [
            "listo",
            "no_listo",
            "bloqueado"
          ]
        },
        {
          "description": "Una dimensión que bloquea no tiene veredicto: no hay \"listo\" ni \"no listo\" que decir (decisión 48).",
          "type": "string",
          "const": "sin_decision"
        }
      ]
    },
    "DetalleDefecto": {
      "description": "Detalle de un defecto real de `defectos.toml`: si Root lo encontró y qué hallazgo quedó cerca.",
      "type": "object",
      "properties": {
        "archivo": {
          "description": "Archivo del defecto.",
          "type": "string"
        },
        "descartado_cerca": {
          "description": "`true` si algún hallazgo descartado del veredicto cae en el mismo archivo a `TOLERANCIA_LINEAS`\nlíneas o menos del defecto. Solo informa: no cuenta para `encontrado`, `recall`, `recall_linea`\nni `recall_test`.",
          "type": "boolean",
          "default": false
        },
        "en_evidencia": {
          "description": "`true` si la evidencia de algún ítem del veredicto cita este archivo a `TOLERANCIA_LINEAS` líneas o\nmenos del defecto. No cuenta para `encontrado` ni para `recall`.",
          "type": "boolean",
          "default": false
        },
        "encontrado": {
          "description": "`true` si Root tiene un hallazgo a ±3 líneas. Solo este criterio: `recall` también cuenta el test rojo.",
          "type": "boolean"
        },
        "hallazgo_cercano": {
          "description": "Hallazgo del mismo archivo con menor distancia en línea. `None` si no hay ninguno en ese archivo.",
          "anyOf": [
            {
              "$ref": "#/$defs/HallazgoCercano"
            },
            {
              "type": "null"
            }
          ]
        },
        "linea": {
          "description": "Línea del defecto.",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "repo": {
          "description": "Repo del defecto, dentro de la carpeta de casos.",
          "type": "string"
        },
        "sonda_sin_veredicto": {
          "description": "`true` si el veredicto no trae resultado de la sonda (`estado` sin veredicto). El defecto sigue en\nel denominador de `recall`. Un veredicto viejo lee `false`.",
          "type": "boolean",
          "default": false
        },
        "tarea": {
          "description": "Tarea del defecto.",
          "type": "string"
        },
        "test": {
          "description": "Test que marca el defecto, copiado de `defectos.toml`. `None` si el defecto no lo trae.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "test_inestable": {
          "description": "`true` si el test está en `inestables` o `inestables_contrato`. No es rojo: no suma a `test_rojo`\nni a `recall`. Un veredicto viejo lee `false`.",
          "type": "boolean",
          "default": false
        },
        "test_rojo": {
          "description": "`Some(true)` si el test está en `ocultos_fallidos` o `contrato_fallidos` del veredicto. `None` sin `test`.\nCuenta para `recall` y `recall_test`, no para `encontrado`.",
          "type": [
            "boolean",
            "null"
          ],
          "default": null
        }
      },
      "required": [
        "tarea",
        "repo",
        "archivo",
        "linea",
        "encontrado"
      ]
    },
    "DetallePar": {
      "description": "Detalle de un par de `orden.toml`: qué decidió Root y con qué criterio.",
      "type": "object",
      "properties": {
        "acierto": {
          "description": "`true` si Root ordena `mejor` por encima de `peor`.",
          "type": "boolean"
        },
        "completitud_mejor": {
          "description": "Completitud de `mejor`. `None` si el veredicto no la trae.",
          "type": [
            "number",
            "null"
          ],
          "format": "float"
        },
        "completitud_peor": {
          "description": "Completitud de `peor`. `None` si el veredicto no la trae.",
          "type": [
            "number",
            "null"
          ],
          "format": "float"
        },
        "criterio": {
          "description": "Criterio que decidió el par: `decision`, `global`, `completitud` o `sin_orden`.",
          "type": "string"
        },
        "decision_mejor": {
          "description": "Decisión de `mejor`. `None` si Root no dio decisión.",
          "anyOf": [
            {
              "$ref": "#/$defs/Decision"
            },
            {
              "type": "null"
            }
          ]
        },
        "decision_peor": {
          "description": "Decisión de `peor`. `None` si Root no dio decisión.",
          "anyOf": [
            {
              "$ref": "#/$defs/Decision"
            },
            {
              "type": "null"
            }
          ]
        },
        "global_mejor": {
          "description": "Global de `mejor`. `None` si el veredicto no lo trae.",
          "type": [
            "number",
            "null"
          ],
          "format": "float"
        },
        "global_peor": {
          "description": "Global de `peor`. `None` si el veredicto no lo trae.",
          "type": [
            "number",
            "null"
          ],
          "format": "float"
        },
        "mejor": {
          "description": "Caso que debe quedar por encima.",
          "type": "string"
        },
        "peor": {
          "description": "Caso que debe quedar por debajo.",
          "type": "string"
        },
        "tarea": {
          "description": "Tarea del par.",
          "type": "string"
        }
      },
      "required": [
        "tarea",
        "mejor",
        "peor",
        "acierto",
        "criterio"
      ]
    },
    "FpControlRevisor": {
      "description": "Controles de `orden.toml` con hallazgos del revisor (no previos). Un control es el lado `mejor` de un par.",
      "type": "object",
      "properties": {
        "con_severidad_2_o_mas": {
          "description": "Controles con al menos un hallazgo del revisor de severidad >= 2.",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "con_severidad_3": {
          "description": "Controles con al menos un hallazgo del revisor de severidad 3. Están también en `con_severidad_2_o_mas`.",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "controles": {
          "description": "Controles distintos (tarea y `mejor`).",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        }
      },
      "required": [
        "controles",
        "con_severidad_2_o_mas",
        "con_severidad_3"
      ]
    },
    "Fuente": {
      "description": "Quién produjo un hallazgo: una sonda determinista, un juez con modelo, o el revisor de código\ncon modelo. Un veredicto escrito antes de `Revisor` (solo `Sonda` y `Juez`) sigue leyéndose.",
      "oneOf": [
        {
          "type": "object",
          "properties": {
            "Sonda": {
              "type": "string"
            }
          },
          "additionalProperties": false,
          "required": [
            "Sonda"
          ]
        },
        {
          "type": "object",
          "properties": {
            "Juez": {
              "type": "object",
              "properties": {
                "modelo": {
                  "type": "string"
                }
              },
              "required": [
                "modelo"
              ]
            }
          },
          "additionalProperties": false,
          "required": [
            "Juez"
          ]
        },
        {
          "type": "object",
          "properties": {
            "Revisor": {
              "type": "object",
              "properties": {
                "modelo": {
                  "type": "string"
                }
              },
              "required": [
                "modelo"
              ]
            }
          },
          "additionalProperties": false,
          "required": [
            "Revisor"
          ]
        }
      ]
    },
    "HallazgoCercano": {
      "description": "Hallazgo de Root en el mismo archivo que un defecto. Es el más cercano en línea.",
      "type": "object",
      "properties": {
        "distancia": {
          "description": "Líneas entre el hallazgo y el defecto.",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "fuente": {
          "description": "Quién produjo el hallazgo.",
          "$ref": "#/$defs/Fuente"
        },
        "linea": {
          "description": "Línea del hallazgo.",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        }
      },
      "required": [
        "linea",
        "fuente",
        "distancia"
      ]
    },
    "Kappa": {
      "description": "Kappa de Cohen con pesos cuadráticos. `clave` es una dimensión (`seguridad`) o un ítem (`seguridad.secretos`).\nEn una dimensión, cada par es (nivel del usuario, `3·valor` de Root), con el nivel del usuario como promedio\npesado de sus ítems. Eficiencia no se mide aquí.",
      "type": "object",
      "properties": {
        "casos": {
          "description": "Pares de niveles (usuario, Root) que entraron al kappa. En una dimensión, cuenta paquetes.",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "clave": {
          "type": "string"
        },
        "cumple": {
          "type": [
            "boolean",
            "null"
          ],
          "default": null
        },
        "motivo": {
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "umbral": {
          "description": "Umbral de la dimensión (0,6). `None` en los ítems, que solo son diagnóstico de anclas.",
          "type": [
            "number",
            "null"
          ],
          "format": "float",
          "default": null
        },
        "valor": {
          "type": [
            "number",
            "null"
          ],
          "format": "float"
        }
      },
      "required": [
        "clave",
        "casos"
      ]
    },
    "Metrica": {
      "description": "Una medida de validez. Sin casos válidos, `valor` es `None` y `motivo` dice por qué.",
      "type": "object",
      "properties": {
        "aciertos": {
          "description": "Aciertos entre los casos. Solo en las fracciones; `None` en las demás.",
          "type": [
            "integer",
            "null"
          ],
          "format": "uint32",
          "default": null,
          "minimum": 0
        },
        "casos": {
          "description": "Casos válidos que entraron a la medida.",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "cumple": {
          "description": "`true` si `valor` llega al umbral. `None` sin umbral o sin medir.",
          "type": [
            "boolean",
            "null"
          ],
          "default": null
        },
        "motivo": {
          "description": "Por qué la métrica no se mide. Solo con `valor` en `None`.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "umbral": {
          "description": "Umbral de la métrica. `None` si el plan no fija uno.",
          "type": [
            "number",
            "null"
          ],
          "format": "float",
          "default": null
        },
        "valor": {
          "type": [
            "number",
            "null"
          ],
          "format": "float"
        }
      },
      "required": [
        "casos"
      ]
    },
    "OrdenRevisor": {
      "description": "Pares de `orden.toml` según cuántos hallazgos del revisor (severidad >= 2, no previos) tiene cada lado.",
      "type": "object",
      "properties": {
        "bien": {
          "description": "El `peor` tiene más hallazgos que el `mejor`.",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "empates": {
          "description": "Igual número de hallazgos en los dos lados.",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "invertidos": {
          "description": "El `mejor` tiene más hallazgos que el `peor`.",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        }
      },
      "required": [
        "bien",
        "invertidos",
        "empates"
      ]
    },
    "RecallPorFuente": {
      "description": "Recall de cada fuente sobre los bloques de `defectos.toml`. Cada `Metrica` es una fracción sin umbral.",
      "type": "object",
      "properties": {
        "juez": {
          "description": "Juez con modelo.",
          "$ref": "#/$defs/Metrica"
        },
        "mutacion": {
          "description": "Fuente `cargo-mutants`.",
          "$ref": "#/$defs/Metrica"
        },
        "revisor": {
          "description": "Revisor de código con severidad >= 2 y no previo.",
          "$ref": "#/$defs/Metrica"
        },
        "sonda": {
          "description": "Cualquier otra sonda.",
          "$ref": "#/$defs/Metrica"
        }
      },
      "required": [
        "mutacion",
        "sonda",
        "juez",
        "revisor"
      ]
    }
  }
}
```

### veredicto

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Veredicto",
  "type": "object",
  "properties": {
    "ambiguedades": {
      "description": "Ambigüedades abiertas de la ficha, como `línea <n>: <frase>`. Vacío si no hay revisión guardada\npara el spec. Un veredicto viejo lee vacío.",
      "type": "array",
      "default": [],
      "items": {
        "type": "string"
      }
    },
    "avisos": {
      "description": "Problemas que no tumban la evaluación, por ejemplo un `colab.json` ilegible.",
      "type": "array",
      "default": [],
      "items": {
        "type": "string"
      }
    },
    "carga_ajena": {
      "description": "Mayor carga ajena de las corridas de Eficiencia automática, en núcleos. `None` si no hubo control de\ncarga o si la medición no leyó la CPU propia. Un veredicto viejo lee None.",
      "type": [
        "number",
        "null"
      ],
      "format": "double",
      "default": null
    },
    "cobertura_revisor": {
      "description": "Cobertura del revisor de código sobre los trozos del cambio. `None` si el revisor no corrió: el\nveredicto se serializa igual que antes.",
      "anyOf": [
        {
          "$ref": "#/$defs/CoberturaRevisor"
        },
        {
          "type": "null"
        }
      ]
    },
    "commit": {
      "type": "string"
    },
    "contrato": {
      "$ref": "#/$defs/Conteo"
    },
    "contrato_fallidos": {
      "description": "Ids ordenados de los tests del contrato que fallan de forma estable, sin prefijo. Todo test estable\nque falla da `NoListo` (`test_contrato_falla`), lo pruebe o no un requisito. Un veredicto viejo lee\nvacío.",
      "type": "array",
      "default": [],
      "items": {
        "type": "string"
      }
    },
    "corridas_acumuladas": {
      "description": "Corridas acumuladas de cada test inestable: sus muestras, de esta evaluación y del historial de la\nversión (Tarea 39). Mismas claves que `tasas`. Un veredicto viejo lee vacío.",
      "type": "object",
      "additionalProperties": {
        "type": "integer",
        "format": "uint32",
        "minimum": 0
      },
      "default": {}
    },
    "costo_usd": {
      "type": "number",
      "format": "double"
    },
    "eficiencia_auto": {
      "description": "Medidas de Eficiencia contra el estado inicial, que Root mide sola en Rust. Un veredicto viejo lee vacío.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/MedidaEficiencia"
      }
    },
    "estado": {
      "$ref": "#/$defs/Estado"
    },
    "extractos": {
      "description": "Ventanas que leyó el juez de diseño, sin su texto. Un veredicto viejo lee vacío.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/ExtractoGuardado"
      }
    },
    "global": {
      "type": [
        "number",
        "null"
      ],
      "format": "float"
    },
    "hallazgos": {
      "type": "array",
      "items": {
        "$ref": "#/$defs/Hallazgo"
      }
    },
    "hallazgos_descartados": {
      "description": "Hallazgos del juez de diseño que se descartaron, con su motivo. No cuentan para ningún puntaje.\nUn veredicto viejo lee vacío.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/HallazgoDescartado"
      }
    },
    "huella_revisor": {
      "description": "Huella del revisor (prompt, modelo y versión) de la revisión. `None` si el revisor no corrió.",
      "type": [
        "string",
        "null"
      ]
    },
    "inestables": {
      "description": "Ids ordenados de los tests inestables del oculto. Un veredicto viejo lee vacío.",
      "type": "array",
      "default": [],
      "items": {
        "type": "string"
      }
    },
    "inestables_contrato": {
      "description": "Ids ordenados de los tests inestables del contrato. Un veredicto viejo lee vacío.",
      "type": "array",
      "default": [],
      "items": {
        "type": "string"
      }
    },
    "informe": {
      "anyOf": [
        {
          "$ref": "#/$defs/Informe"
        },
        {
          "type": "null"
        }
      ],
      "default": null
    },
    "no_compila": {
      "description": "El producto no compila: la suite del contrato salió con 101 bajo nextest. Un veredicto viejo lee false.",
      "type": "boolean",
      "default": false
    },
    "oculto": {
      "$ref": "#/$defs/Conteo"
    },
    "ocultos_fallidos": {
      "description": "Ids ordenados de los tests ocultos que fallan de forma estable. Todo test estable que falla da\n`NoListo` (`test_oculto_falla`), lo pruebe o no un requisito. Un veredicto viejo lee vacío.",
      "type": "array",
      "default": [],
      "items": {
        "type": "string"
      }
    },
    "pendientes": {
      "description": "Tests de `[[entorno]]`, con su motivo. No entran al conteo. Un veredicto viejo lee vacío.\nCompletitud y el nivel por requisito llegan con la Tarea 9c; por ahora solo se listan.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/Pendiente"
      }
    },
    "puntajes": {
      "type": "array",
      "items": {
        "$ref": "#/$defs/Puntaje"
      }
    },
    "repeticiones": {
      "description": "Repeticiones del oculto que corrieron. Un veredicto viejo lee 0.",
      "type": "integer",
      "format": "uint32",
      "default": 0,
      "minimum": 0
    },
    "repo": {
      "type": "string"
    },
    "requisitos": {
      "description": "Estado de cada requisito de la tarea. Un veredicto viejo lee vacío.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/EstadoRequisito"
      }
    },
    "rubricas": {
      "description": "Hashes de rúbrica, por ejemplo \"diseno@<hash>\".",
      "type": "array",
      "default": [],
      "items": {
        "type": "string"
      }
    },
    "sin_calibrar": {
      "description": "Dimensiones con veredicto que todavía no están calibradas. Un veredicto viejo lee vacío.",
      "type": "array",
      "default": [],
      "items": {
        "$ref": "#/$defs/Dimension"
      }
    },
    "tarea": {
      "type": "string"
    },
    "tasas": {
      "description": "Tasa de cada test inestable. Claves `contrato:<id>` u `oculto:<id>`. Un veredicto viejo lee vacío.",
      "type": "object",
      "additionalProperties": {
        "$ref": "#/$defs/TasaTest"
      },
      "default": {}
    },
    "v": {
      "type": "integer",
      "format": "uint32",
      "minimum": 0
    }
  },
  "required": [
    "v",
    "tarea",
    "repo",
    "commit",
    "contrato",
    "oculto",
    "puntajes",
    "hallazgos",
    "estado",
    "costo_usd"
  ],
  "$defs": {
    "Accion": {
      "description": "`refs` lleva ids de requisitos o hallazgos.",
      "type": "object",
      "properties": {
        "prioridad": {
          "type": "integer",
          "format": "uint8",
          "maximum": 255,
          "minimum": 0
        },
        "refs": {
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "texto": {
          "type": "string"
        }
      },
      "required": [
        "prioridad",
        "texto",
        "refs"
      ]
    },
    "AvisoPrevio": {
      "description": "Aviso de Seguridad que ya estaba en el estado inicial de la tarea. No bloquea.",
      "type": "object",
      "properties": {
        "aviso": {
          "description": "El id del aviso, como `RUSTSEC-2024-0001`, o la regla.",
          "type": "string"
        },
        "fuente": {
          "description": "Nombre de la sonda, como `cargo-audit`.",
          "type": "string"
        },
        "objeto": {
          "description": "El crate y su versión, o el archivo.",
          "type": "string"
        },
        "severidad": {
          "description": "Severidad del hallazgo original, de 1 a 3.",
          "type": "integer",
          "format": "uint8",
          "maximum": 255,
          "minimum": 0
        }
      },
      "required": [
        "fuente",
        "aviso",
        "objeto",
        "severidad"
      ]
    },
    "CoberturaRevisor": {
      "description": "Cobertura del revisor sobre todos los trozos del cambio.",
      "type": "object",
      "properties": {
        "revisar_todo": {
          "type": "boolean"
        },
        "trozos": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/EntradaCobertura"
          }
        }
      },
      "required": [
        "trozos",
        "revisar_todo"
      ]
    },
    "Confianza": {
      "description": "Lo que el veredicto no mide del todo: cuánto pesa la decisión (decisión 16). Sus campos salen del\n`Veredicto`, salvo `evidencia_visible`, que también lee la tarea.",
      "type": "object",
      "properties": {
        "ambiguedades": {
          "description": "Ambigüedades abiertas de la ficha, como `línea <n>: <frase>`. Salen de la revisión guardada del juez.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "avisos": {
          "description": "Avisos del veredicto, por ejemplo una corrida de Colab con red.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "corridas_acumuladas": {
          "description": "Corridas acumuladas de cada test inestable, con las mismas claves que `inestables`: sus muestras\nde esta evaluación y del historial de la versión (Tarea 39). Un informe viejo lee vacío.",
          "type": "object",
          "additionalProperties": {
            "type": "integer",
            "format": "uint32",
            "minimum": 0
          },
          "default": {}
        },
        "evidencia_visible": {
          "description": "Requisitos cuya evidencia medida es solo del contrato, como `<id>: evidencia visible al builder`.\nUn requisito entra si una referencia `contrato:` aporta un resultado medido (pasa, falla o inestable)\ny ningún test oculto suyo lo aporta. Un test del contrato `ausente`, `omite`, `pendiente` o `excluido`\nno cuenta. El builder ve esos tests (decisión 50). Un informe viejo lee vacío.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "faltantes": {
          "description": "Ítems sin sonda para el lenguaje, de todos los puntajes, en el orden de las dimensiones.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/ItemFaltante"
          }
        },
        "inestables": {
          "description": "Tests inestables con su tasa. Claves `contrato:<id>` u `oculto:<id>`, como `Veredicto.tasas`.",
          "type": "object",
          "additionalProperties": {
            "$ref": "#/$defs/TasaTest"
          },
          "default": {}
        },
        "items_inestables": {
          "description": "Ítems del juez que `evaluar` excluyó por inestables, por dimensión. Un informe viejo lee vacío.",
          "type": "object",
          "properties": {
            "arquitectura": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "completitud": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "diseno": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "eficiencia": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "entrega": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "estructura": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "funciona": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "pruebas": {
              "type": "array",
              "items": {
                "type": "string"
              }
            },
            "seguridad": {
              "type": "array",
              "items": {
                "type": "string"
              }
            }
          },
          "additionalProperties": false,
          "default": {}
        },
        "motivos_sin_calibrar": {
          "description": "Motivo de cada dimensión de `sin_calibrar` que no calibra por su huella. Clave: la dimensión.",
          "type": "object",
          "properties": {
            "arquitectura": {
              "type": "string"
            },
            "completitud": {
              "type": "string"
            },
            "diseno": {
              "type": "string"
            },
            "eficiencia": {
              "type": "string"
            },
            "entrega": {
              "type": "string"
            },
            "estructura": {
              "type": "string"
            },
            "funciona": {
              "type": "string"
            },
            "pruebas": {
              "type": "string"
            },
            "seguridad": {
              "type": "string"
            }
          },
          "additionalProperties": false,
          "default": {}
        },
        "repeticiones": {
          "description": "Repeticiones del oculto que corrieron.",
          "type": "integer",
          "format": "uint32",
          "default": 0,
          "minimum": 0
        },
        "requisitos_pendientes": {
          "description": "Requisitos en estado `Pendiente`: un test falla por el entorno.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "sin_calibrar": {
          "description": "Dimensiones con veredicto que no están calibradas.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/Dimension"
          }
        },
        "sin_veredicto": {
          "description": "Dimensiones sin veredicto, con su motivo.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/ParteSinVeredicto"
          }
        },
        "tests_pendientes": {
          "description": "Tests de `[[entorno]]` con su motivo.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/Pendiente"
          }
        }
      }
    },
    "Conteo": {
      "type": "object",
      "properties": {
        "pasa": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "total": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        }
      },
      "required": [
        "pasa",
        "total"
      ]
    },
    "Cumplimiento": {
      "type": "string",
      "enum": [
        "cumplido",
        "parcial",
        "ausente",
        "sin_veredicto",
        "pendiente"
      ]
    },
    "Decision": {
      "oneOf": [
        {
          "type": "string",
          "enum": [
            "listo",
            "no_listo",
            "bloqueado"
          ]
        },
        {
          "description": "Una dimensión que bloquea no tiene veredicto: no hay \"listo\" ni \"no listo\" que decir (decisión 48).",
          "type": "string",
          "const": "sin_decision"
        }
      ]
    },
    "Dimension": {
      "type": "string",
      "enum": [
        "funciona",
        "seguridad",
        "eficiencia",
        "estructura",
        "arquitectura",
        "diseno",
        "completitud",
        "entrega",
        "pruebas"
      ]
    },
    "EntradaCobertura": {
      "description": "Una fila de la cobertura: lo que el revisor hizo, o no hizo, con un trozo.",
      "type": "object",
      "properties": {
        "alcanzado_por_mutacion": {
          "type": "boolean"
        },
        "archivo": {
          "type": "string"
        },
        "desde": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "estado": {
          "$ref": "#/$defs/EstadoTrozo"
        },
        "hallazgos": {
          "description": "Hallazgos del revisor que cayeron en este trozo. Arranca en 0 (lo llena la parte 4).",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "hasta": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "impacto": {
          "$ref": "#/$defs/Impacto"
        },
        "ruteo_saltaria": {
          "description": "Lo que el ruteo habría hecho sin el modo de medición: true si habría saltado el trozo\n(por impacto o por mutación).",
          "type": "boolean"
        }
      },
      "required": [
        "archivo",
        "desde",
        "hasta",
        "impacto",
        "alcanzado_por_mutacion",
        "estado",
        "ruteo_saltaria",
        "hallazgos"
      ]
    },
    "Estado": {
      "type": "string",
      "enum": [
        "verde",
        "rojo",
        "sin_veredicto"
      ]
    },
    "EstadoRequisito": {
      "type": "object",
      "properties": {
        "cumplimiento": {
          "$ref": "#/$defs/Cumplimiento"
        },
        "evidencia": {
          "description": "Ids de tests, escenarios o hallazgos.",
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "id": {
          "type": "string"
        },
        "nivel": {
          "description": "Nivel de completitud de 0 a 3. `None` si no hay veredicto o está pendiente (Tarea 9c).",
          "type": [
            "integer",
            "null"
          ],
          "format": "uint8",
          "default": null,
          "maximum": 255,
          "minimum": 0
        },
        "peso": {
          "type": "integer",
          "format": "uint8",
          "maximum": 255,
          "minimum": 0
        },
        "titulo": {
          "type": "string"
        }
      },
      "required": [
        "id",
        "titulo",
        "peso",
        "cumplimiento",
        "evidencia"
      ]
    },
    "EstadoTrozo": {
      "description": "Qué pasó con un trozo en la revisión.",
      "type": "string",
      "enum": [
        "revisado",
        "saltado_por_impacto",
        "saltado_por_mutacion",
        "saltado_por_tope",
        "saltado_por_fallo"
      ]
    },
    "ExtractoGuardado": {
      "description": "Una ventana del prompt del juez, sin su texto. `motivo` es `cambio`, `grande` o `sonda`.",
      "type": "object",
      "properties": {
        "archivo": {
          "type": "string"
        },
        "desde": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "hasta": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "motivo": {
          "type": "string"
        }
      },
      "required": [
        "archivo",
        "desde",
        "hasta",
        "motivo"
      ]
    },
    "Fuente": {
      "description": "Quién produjo un hallazgo: una sonda determinista, un juez con modelo, o el revisor de código\ncon modelo. Un veredicto escrito antes de `Revisor` (solo `Sonda` y `Juez`) sigue leyéndose.",
      "oneOf": [
        {
          "type": "object",
          "properties": {
            "Sonda": {
              "type": "string"
            }
          },
          "additionalProperties": false,
          "required": [
            "Sonda"
          ]
        },
        {
          "type": "object",
          "properties": {
            "Juez": {
              "type": "object",
              "properties": {
                "modelo": {
                  "type": "string"
                }
              },
              "required": [
                "modelo"
              ]
            }
          },
          "additionalProperties": false,
          "required": [
            "Juez"
          ]
        },
        {
          "type": "object",
          "properties": {
            "Revisor": {
              "type": "object",
              "properties": {
                "modelo": {
                  "type": "string"
                }
              },
              "required": [
                "modelo"
              ]
            }
          },
          "additionalProperties": false,
          "required": [
            "Revisor"
          ]
        }
      ]
    },
    "Hallazgo": {
      "description": "`severidad` va de 1 a 3.",
      "type": "object",
      "properties": {
        "archivo": {
          "type": "string"
        },
        "cita": {
          "type": "string"
        },
        "detalle": {
          "type": "string"
        },
        "dimension": {
          "$ref": "#/$defs/Dimension"
        },
        "fuente": {
          "$ref": "#/$defs/Fuente"
        },
        "id": {
          "description": "Estable: hash de dimensión, archivo y cita.",
          "type": "string",
          "default": ""
        },
        "impacto": {
          "description": "Ids de los requisitos que afecta.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "linea": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "previo": {
          "description": "Estaba en el estado inicial de la tarea. Un veredicto viejo lee false.",
          "type": "boolean",
          "default": false
        },
        "severidad": {
          "type": "integer",
          "format": "uint8",
          "maximum": 255,
          "minimum": 0
        }
      },
      "required": [
        "dimension",
        "severidad",
        "archivo",
        "linea",
        "cita",
        "detalle",
        "fuente"
      ]
    },
    "HallazgoDescartado": {
      "description": "Hallazgo del juez que se descartó: no tiene requisito afectado o no pasó el gate de citas. No puntúa.",
      "type": "object",
      "properties": {
        "archivo": {
          "description": "Archivo que citó el juez.",
          "type": "string"
        },
        "item": {
          "description": "Ítem de rúbrica que el juez puso en el hallazgo.",
          "type": "string"
        },
        "linea": {
          "description": "Línea que citó el juez.",
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "motivo": {
          "description": "Por qué se descartó.",
          "type": "string"
        }
      },
      "required": [
        "archivo",
        "linea",
        "item",
        "motivo"
      ]
    },
    "Impacto": {
      "description": "Cuánto puede mover la nota un trozo. El orden va de menor a mayor.",
      "type": "string",
      "enum": [
        "nulo",
        "bajo",
        "medio",
        "alto"
      ]
    },
    "Informe": {
      "description": "`riesgos` y `proximos_pasos` tienen como máximo 5 entradas.",
      "type": "object",
      "properties": {
        "avisos_previos": {
          "description": "Avisos de Seguridad que ya estaban en el estado inicial. No bloquean. Un informe viejo lee vacío.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/AvisoPrevio"
          }
        },
        "bloqueantes": {
          "description": "Ids de hallazgos.",
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "confianza": {
          "description": "Datos para decidir. Un informe viejo lee `Confianza` vacía.",
          "$ref": "#/$defs/Confianza",
          "default": {
            "ambiguedades": [],
            "avisos": [],
            "corridas_acumuladas": {},
            "evidencia_visible": [],
            "faltantes": [],
            "inestables": {},
            "items_inestables": {},
            "motivos_sin_calibrar": {},
            "repeticiones": 0,
            "requisitos_pendientes": [],
            "sin_calibrar": [],
            "sin_veredicto": [],
            "tests_pendientes": []
          }
        },
        "decision": {
          "$ref": "#/$defs/Decision"
        },
        "motivo": {
          "type": "string"
        },
        "proximos_pasos": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/Accion"
          }
        },
        "requisitos": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/EstadoRequisito"
          }
        },
        "resumen": {
          "description": "Prosa. Cada oración cita un id.",
          "type": "string"
        },
        "riesgos": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/Accion"
          }
        }
      },
      "required": [
        "decision",
        "motivo",
        "requisitos",
        "bloqueantes",
        "riesgos",
        "proximos_pasos",
        "resumen"
      ]
    },
    "ItemFaltante": {
      "description": "Un ítem de rúbrica que ninguna sonda mide para el lenguaje de la tarea, con el motivo (Tarea 31).",
      "type": "object",
      "properties": {
        "item": {
          "type": "string"
        },
        "motivo": {
          "type": "string"
        }
      },
      "required": [
        "item",
        "motivo"
      ]
    },
    "MedidaEficiencia": {
      "description": "Una medida de Eficiencia que Root mide sola contra el estado inicial (`bootstrap/`, Tarea 115).\n`razon` es el repo sobre la referencia: más de 1 quiere decir más lento o más pesado.",
      "type": "object",
      "properties": {
        "corridas_referencia": {
          "description": "Cada corrida del estado inicial, en el orden en que corrió. El ancla va al final. Vacía si no hay valor.",
          "type": "array",
          "default": [],
          "items": {
            "type": "number",
            "format": "double"
          }
        },
        "corridas_repo": {
          "description": "Cada corrida del repo, en el orden en que corrió. Vacía si no hay valor.",
          "type": "array",
          "default": [],
          "items": {
            "type": "number",
            "format": "double"
          }
        },
        "medida": {
          "description": "Nombre estable de la medida: `tiempo_tests`, `memoria_pico`, `tiempo_compilacion` o `tamano_binario`.",
          "type": "string"
        },
        "motivo": {
          "description": "Por qué la medida no tiene valor.",
          "type": [
            "string",
            "null"
          ]
        },
        "razon": {
          "description": "Repo sobre referencia. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        },
        "referencia": {
          "description": "Mínimo de las corridas del estado inicial. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        },
        "regresion": {
          "description": "Verdadero si el repo queda más lento o más pesado que el ruido permite.",
          "type": "boolean"
        },
        "repo": {
          "description": "Mínimo de las corridas del repo. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        },
        "ruido": {
          "description": "Dispersión de la referencia, con piso de 2 %. `None` si la medida no tiene valor.",
          "type": [
            "number",
            "null"
          ],
          "format": "double"
        }
      },
      "required": [
        "medida",
        "regresion"
      ]
    },
    "NivelItem": {
      "description": "Nivel de un ítem de rúbrica. `nivel` va de 0 a 3.",
      "type": "object",
      "properties": {
        "evidencia": {
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "fuente": {
          "$ref": "#/$defs/Fuente"
        },
        "item": {
          "type": "string"
        },
        "nivel": {
          "type": "integer",
          "format": "uint8",
          "maximum": 255,
          "minimum": 0
        }
      },
      "required": [
        "item",
        "nivel",
        "evidencia",
        "fuente"
      ]
    },
    "ParteSinVeredicto": {
      "description": "Una dimensión sin veredicto y el motivo.",
      "type": "object",
      "properties": {
        "dimension": {
          "$ref": "#/$defs/Dimension"
        },
        "motivo": {
          "type": "string"
        }
      },
      "required": [
        "dimension",
        "motivo"
      ]
    },
    "Pendiente": {
      "description": "Test que falla por el entorno y no se cobra al producto. Figura en el informe con su motivo.",
      "type": "object",
      "properties": {
        "colab": {
          "description": "Resultado importado de Colab: \"pasa\", \"falla\", \"omite\" o \"inestable\". Ausente si no se importó.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "motivo": {
          "type": "string"
        },
        "tasa": {
          "description": "Tasa de aprobación si Colab dejó el test inestable entre repeticiones. Ausente en un test estable.",
          "anyOf": [
            {
              "$ref": "#/$defs/TasaTest"
            },
            {
              "type": "null"
            }
          ],
          "default": null
        },
        "test": {
          "description": "Id del test con forma `archivo::nombre`.",
          "type": "string"
        }
      },
      "required": [
        "test",
        "motivo"
      ]
    },
    "Puntaje": {
      "description": "`valor` va de 0 a 1.",
      "type": "object",
      "properties": {
        "calibrada": {
          "type": "boolean"
        },
        "dimension": {
          "$ref": "#/$defs/Dimension"
        },
        "exactitud_balanceada": {
          "type": [
            "number",
            "null"
          ],
          "format": "float"
        },
        "faltantes": {
          "description": "Ítems de la dimensión que ninguna sonda mide para el lenguaje de la tarea.",
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/ItemFaltante"
          }
        },
        "inestables": {
          "description": "Ítems del juez que `evaluar` dejó fuera por inestables. No entran al `valor` ni a la cobertura.\nUn puntaje sin el campo vale vacía.",
          "type": "array",
          "default": [],
          "items": {
            "type": "string"
          }
        },
        "items": {
          "type": "array",
          "default": [],
          "items": {
            "$ref": "#/$defs/NivelItem"
          }
        },
        "motivo_sin_calibrar": {
          "description": "Por qué el puntaje no está calibrado por su huella, como \"calibración de otro juez\".\n`None` si está calibrado o si no hay fila con muestra suficiente.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "no_aplica": {
          "description": "Por qué la tarea no pide la dimensión. Con `Some`, `sin_veredicto` queda vacío y `valor` vale 0.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "sin_veredicto": {
          "description": "Por qué la dimensión no tiene veredicto. Con `Some`, `valor` vale 0 y ningún lector lo usa.",
          "type": [
            "string",
            "null"
          ],
          "default": null
        },
        "valor": {
          "type": "number",
          "format": "float"
        }
      },
      "required": [
        "dimension",
        "valor",
        "calibrada"
      ]
    },
    "TasaTest": {
      "description": "Tasa de aprobación de un test inestable, con la cota inferior de Wilson al 90%.",
      "type": "object",
      "properties": {
        "pasa": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "total": {
          "type": "integer",
          "format": "uint32",
          "minimum": 0
        },
        "wilson_inf": {
          "type": "number",
          "format": "double"
        }
      },
      "required": [
        "pasa",
        "total",
        "wilson_inf"
      ]
    }
  }
}
```
