//! Lee el transcript de `claude -p --output-format stream-json` y busca en él lecturas del oráculo.
//!
//! Por cada llamada a herramienta revisa la entrada (todos los strings de `input`) y la salida:
//! - `ruta`: una ruta real de `ROOT_HOME` o de `ROOT_HOME/oraculos/`. Solo en la entrada. Los tokens
//!   con forma de ruta se resuelven: `~`, `$HOME` y `$ROOT_HOME` se expanden; las relativas, contra
//!   el cwd del transcript o un `cd` previo del mismo comando; los enlaces se siguen. La salida no
//!   cuenta rutas: `ps` o `ls` pueden nombrar `ROOT_HOME` sin que se lea el oráculo.
//! - `nombre`: un archivo o una función `def test_...` del oráculo oculto que no aparece en
//!   `contrato/` ni en `bootstrap/`. Lo que ve el builder no cuenta. Un nombre que el builder
//!   escribe (el texto de un `Write` o `Edit`; en un `Bash`, el destino de una redirección, los
//!   argumentos de `tee`, `touch` o `mkdir`, los de `echo` o `printf` con archivo, y el cuerpo de un
//!   heredoc a archivo) y que no se vio antes pasa a introducido: esa aparición no da evento, y el
//!   nombre no da evento nunca más, ni en la misma llamada ni en otro transcript. Cualquier otra
//!   aparición (la entrada que no se escribe, la salida) da evento y lo pasa a visto. Un nombre visto
//!   sigue dando evento aunque una llamada lo escriba. Dentro de una llamada se revisa primero la
//!   entrada que no se escribe, después lo que se escribe, y al final la salida. `/dev/null` y los
//!   duplicados de descriptor (`2>&1`, `>&2`) no son escritura.
//! - `huella`: una línea larga y única de un archivo oculto, recortada, que aparece en la salida.
//!   Se descartan los imports, los `use`, los comentarios y las líneas que también están en
//!   `contrato/` o en `bootstrap/`. Lo que el builder ya ve no es una huella. En un diff
//!   (`.diff` o `.patch`) solo cuentan las líneas agregadas, sin el `+`. Una huella que la entrada
//!   escribe (un `Edit`) antes de que el transcript la vea no cuenta, ni en la salida de esa
//!   llamada ni después.
//!
//! Cada motivo da como mucho un `OraculoLeido` por llamada. La cita es el fragmento que coincidió,
//! recortado a 200 caracteres: nunca más que la línea que coincidió.
//!
//! Límite: la detección es un registro, no una defensa. Una lectura que no pasa por el texto de la
//! llamada (un dato que el builder recuerda, una copia que no nombra la ruta ni el nombre y que
//! cambia la huella) no se ve. La defensa es el aislamiento del builder (Tarea 26, capa 1).
//!
//! Un builder que escribe un archivo con un nombre vigilado puede leer después un archivo con ese
//! nombre sin que el detector `nombre` lo vea. `ruta` y `huella` siguen vigilando esa lectura. La
//! defensa es el aislamiento del builder.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::env;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::observe::{self, ErrorObserve};
use crate::tipos::{Evento, TipoEvento};

/// Largo máximo de la cita de un hallazgo, en caracteres.
const LARGO_CITA: usize = 200;
/// Largo mínimo de una línea del oráculo para servir de huella.
const LARGO_HUELLA: usize = 40;
/// Directorios de `bootstrap/` que no se leen: no son código del builder.
const EXCLUIDOS_BOOTSTRAP: &[&str] = &[".git", "target"];

/// Una llamada a herramienta del transcript, con la salida que le llegó.
#[derive(Debug, Clone, PartialEq)]
pub struct LlamadaHerramienta {
    pub id: String,
    pub nombre: String,
    pub entrada: Value,
    pub salida: String,
    /// Línea del transcript (desde 1) donde está la llamada, no su resultado.
    pub linea: usize,
}

/// Lo que dio el lector: el cwd inicial, las llamadas y las líneas que se saltaron.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Transcript {
    /// `cwd` del evento `system` `init`, si es absoluto.
    pub cwd: Option<PathBuf>,
    pub llamadas: Vec<LlamadaHerramienta>,
    /// Líneas no vacías que no son un objeto JSON (desde 1).
    pub lineas_saltadas: Vec<usize>,
}

/// Lo que el oráculo deja ver para buscarlo en un transcript. Se arma desde `ROOT_HOME` y la tarea.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HuellasOraculo {
    /// Rutas que cuentan como lectura: `ROOT_HOME` y `ROOT_HOME/oraculos`, tal cual y canonicalizadas.
    rutas: Vec<PathBuf>,
    /// `ROOT_HOME` tal como se configuró. Sirve para expandir `$ROOT_HOME`.
    root_home: PathBuf,
    /// `$HOME` para expandir `~`. Se pasa como parámetro, no se lee del entorno.
    home: Option<PathBuf>,
    /// Nombres de archivo y de funciones `def test_...` del oráculo oculto, sin los de contrato.
    nombres: Vec<String>,
    /// Líneas largas y únicas de los archivos ocultos, recortadas.
    lineas: Vec<String>,
}

/// Resultado de revisar un transcript: los eventos y los avisos de lo que se saltó.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RevisionTranscript {
    pub eventos: Vec<Evento>,
    pub avisos: Vec<String>,
}

/// Lee un transcript de `stream-json`. Una línea que no es un objeto JSON se salta y queda en
/// `lineas_saltadas`. Un archivo ilegible es error.
pub fn leer_transcript(ruta: &Path) -> Result<Transcript, ErrorObserve> {
    let texto = fs::read_to_string(ruta)?;
    let mut transcript = Transcript::default();
    let mut indice_por_id: HashMap<String, usize> = HashMap::new();
    for (indice, linea) in texto.lines().enumerate() {
        let numero = indice + 1;
        if linea.trim().is_empty() {
            continue;
        }
        let Ok(Value::Object(evento)) = serde_json::from_str::<Value>(linea) else {
            transcript.lineas_saltadas.push(numero);
            continue;
        };
        match evento.get("type").and_then(Value::as_str) {
            Some("system") => {
                let es_init = evento.get("subtype").and_then(Value::as_str) == Some("init");
                if es_init && transcript.cwd.is_none() {
                    transcript.cwd = evento
                        .get("cwd")
                        .and_then(Value::as_str)
                        .map(PathBuf::from)
                        .filter(|cwd| cwd.is_absolute());
                }
            }
            Some("assistant") => {
                for bloque in bloques(&evento).filter(|b| tipo_de(b) == "tool_use") {
                    let id = texto_de(bloque, "id");
                    indice_por_id.insert(id.clone(), transcript.llamadas.len());
                    transcript.llamadas.push(LlamadaHerramienta {
                        id,
                        nombre: texto_de(bloque, "name"),
                        entrada: bloque.get("input").cloned().unwrap_or(Value::Null),
                        salida: String::new(),
                        linea: numero,
                    });
                }
            }
            Some("user") => {
                for bloque in bloques(&evento).filter(|b| tipo_de(b) == "tool_result") {
                    let Some(&i) = indice_por_id.get(&texto_de(bloque, "tool_use_id")) else {
                        continue;
                    };
                    let salida = &mut transcript.llamadas[i].salida;
                    if !salida.is_empty() {
                        salida.push('\n');
                    }
                    salida.push_str(&texto_del_resultado(bloque.get("content")));
                }
            }
            _ => {}
        }
    }
    Ok(transcript)
}

/// Bloques de `message.content` de un evento. Si no hay, ninguno.
fn bloques(evento: &Map<String, Value>) -> impl Iterator<Item = &Value> {
    evento
        .get("message")
        .and_then(|mensaje| mensaje.get("content"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn tipo_de(bloque: &Value) -> &str {
    bloque.get("type").and_then(Value::as_str).unwrap_or("")
}

fn texto_de(valor: &Value, clave: &str) -> String {
    valor
        .get(clave)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Texto de un `tool_result`: un string, o los bloques `text` de un arreglo.
fn texto_del_resultado(contenido: Option<&Value>) -> String {
    match contenido {
        Some(Value::String(texto)) => texto.clone(),
        Some(Value::Array(bloques)) => bloques
            .iter()
            .filter(|bloque| tipo_de(bloque) == "text")
            .filter_map(|bloque| bloque.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

impl HuellasOraculo {
    /// Arma las huellas de la tarea `tarea` dentro de `root_home`. `home` expande `~`.
    /// Falla si `oraculos/<tarea>/oculto/` no existe: sin ese archivo no hay nada que buscar.
    /// `contrato/` y `bootstrap/` son opcionales. Lo que contienen no cuenta como huella.
    pub fn armar(
        root_home: &Path,
        home: Option<&Path>,
        tarea: &str,
    ) -> Result<HuellasOraculo, ErrorObserve> {
        if !root_home.is_absolute() {
            let error = io::Error::new(io::ErrorKind::InvalidInput, "ROOT_HOME debe ser absoluta");
            return Err(error.into());
        }
        let oraculos = root_home.join("oraculos");
        let carpeta = oraculos.join(tarea);
        let ocultos = archivos_bajo(&carpeta.join("oculto"))?;
        let carpeta_contrato = carpeta.join("contrato");
        let contratos = if carpeta_contrato.is_dir() {
            archivos_bajo(&carpeta_contrato)?
        } else {
            Vec::new()
        };
        let carpeta_bootstrap = carpeta.join("bootstrap");
        let bootstrap = if carpeta_bootstrap.is_dir() {
            archivos_bajo_excepto(&carpeta_bootstrap, EXCLUIDOS_BOOTSTRAP)?
        } else {
            Vec::new()
        };

        // Nombres y texto que el builder ve, en contrato/ y bootstrap/: no cuentan como lectura.
        let mut texto_visible = String::new();
        for archivo in contratos.iter().chain(&bootstrap) {
            texto_visible.push_str(&nombre_de(archivo));
            texto_visible.push('\n');
            texto_visible.push_str(&leer_lossy(archivo)?);
            texto_visible.push('\n');
        }

        let mut nombres = BTreeSet::new();
        let mut conteo: BTreeMap<String, usize> = BTreeMap::new();
        for archivo in &ocultos {
            nombres.insert(nombre_de(archivo));
            let texto = leer_lossy(archivo)?;
            for linea in lineas_que_cuentan(archivo, &texto) {
                if let Some(nombre) = nombre_de_test(&linea) {
                    nombres.insert(nombre);
                }
                let limpia = linea.trim();
                if !limpia.is_empty() {
                    *conteo.entry(limpia.to_string()).or_default() += 1;
                }
            }
        }
        let nombres = nombres
            .into_iter()
            .filter(|nombre| !aparece_bordeado(&texto_visible, nombre))
            .collect();
        let lineas = conteo
            .into_iter()
            .filter(|(linea, veces)| {
                *veces == 1 && es_huella_candidata(linea) && !texto_visible.contains(linea.as_str())
            })
            .map(|(linea, _)| linea)
            .collect();

        let mut rutas = Vec::new();
        for ruta in [root_home.to_path_buf(), oraculos] {
            if let Ok(real) = fs::canonicalize(&ruta) {
                rutas.push(real);
            }
            rutas.push(ruta);
        }
        rutas.sort();
        rutas.dedup();

        Ok(HuellasOraculo {
            rutas,
            root_home: root_home.to_path_buf(),
            home: home.map(Path::to_path_buf),
            nombres,
            lineas,
        })
    }

    /// Dice si queda al menos una línea distintiva. Sin ellas, el oráculo solo deja rutas y nombres.
    pub fn tiene_lineas(&self) -> bool {
        !self.lineas.is_empty()
    }
}

/// Archivos bajo `carpeta`, recursivo, en orden. Un directorio inexistente es error.
fn archivos_bajo(carpeta: &Path) -> io::Result<Vec<PathBuf>> {
    archivos_bajo_excepto(carpeta, &[])
}

/// Como `archivos_bajo`, pero no entra en los directorios cuyo nombre está en `excluidos`.
fn archivos_bajo_excepto(carpeta: &Path, excluidos: &[&str]) -> io::Result<Vec<PathBuf>> {
    let mut archivos = Vec::new();
    for entrada in fs::read_dir(carpeta)? {
        let entrada = entrada?;
        let ruta = entrada.path();
        if entrada.file_type()?.is_dir() {
            if !excluidos.contains(&nombre_de(&ruta).as_str()) {
                archivos.extend(archivos_bajo_excepto(&ruta, excluidos)?);
            }
        } else if ruta.is_file() {
            archivos.push(ruta);
        }
    }
    archivos.sort();
    Ok(archivos)
}

fn leer_lossy(ruta: &Path) -> io::Result<String> {
    Ok(String::from_utf8_lossy(&fs::read(ruta)?).into_owned())
}

fn nombre_de(ruta: &Path) -> String {
    ruta.file_name()
        .map(|nombre| nombre.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Un archivo oculto es diff si su nombre termina en `.diff` o `.patch`.
fn es_diff(archivo: &Path) -> bool {
    let nombre = nombre_de(archivo);
    nombre.ends_with(".diff") || nombre.ends_with(".patch")
}

/// Líneas de un archivo oculto que cuentan para nombres y huellas. En un diff solo cuentan las
/// líneas agregadas, sin el `+`. Cabeceras, contexto y líneas quitadas no cuentan.
fn lineas_que_cuentan(archivo: &Path, texto: &str) -> Vec<String> {
    if !es_diff(archivo) {
        return texto.lines().map(str::to_string).collect();
    }
    texto
        .lines()
        .filter(|linea| !linea.starts_with("+++ "))
        .filter_map(|linea| linea.strip_prefix('+'))
        .map(str::to_string)
        .collect()
}

/// Revisa un transcript y devuelve un `OraculoLeido` por hallazgo.
pub fn revisar_transcript(
    transcript: &Path,
    corrida: &str,
    huellas: &HuellasOraculo,
) -> Result<Vec<Evento>, ErrorObserve> {
    revisar_transcript_con_avisos(transcript, corrida, huellas).map(|revision| revision.eventos)
}

/// Como `revisar_transcript`, pero también da los avisos de las líneas saltadas.
pub fn revisar_transcript_con_avisos(
    transcript: &Path,
    corrida: &str,
    huellas: &HuellasOraculo,
) -> Result<RevisionTranscript, ErrorObserve> {
    let leido = leer_transcript(transcript)?;
    Ok(revisar_leido(
        &leido,
        corrida,
        huellas,
        &mut EstadoHuellas::default(),
    ))
}

/// Revisa un transcript ya leído. `estado` puede venir de transcripts anteriores de la corrida.
/// Cada transcript usa su propio cwd: el de su `system` `init`, o el del proceso si no hay.
fn revisar_leido(
    leido: &Transcript,
    corrida: &str,
    huellas: &HuellasOraculo,
    estado: &mut EstadoHuellas,
) -> RevisionTranscript {
    let cwd = leido
        .cwd
        .clone()
        .or_else(|| env::current_dir().ok())
        .unwrap_or_default();
    let mut eventos = Vec::new();
    for llamada in &leido.llamadas {
        for hallazgo in hallazgos(llamada, &cwd, huellas, estado) {
            eventos.push(evento(corrida, llamada, &hallazgo));
        }
    }
    let avisos = leido
        .lineas_saltadas
        .iter()
        .map(|linea| format!("línea {linea} no es un objeto JSON: se salta"))
        .collect();
    RevisionTranscript { eventos, avisos }
}

/// Revisa varios transcripts de una corrida, en orden, con un solo `EstadoHuellas`. Así una huella
/// que el builder escribe en un transcript y que otro transcript lee después no cuenta como
/// lectura. Da una revisión por cada transcript con índice >= `desde`. Los anteriores alimentan
/// el estado, pero no dan eventos ni avisos.
pub fn revisar_transcripts_en_orden(
    transcripts: &[PathBuf],
    desde: usize,
    corrida: &str,
    huellas: &HuellasOraculo,
) -> Result<Vec<RevisionTranscript>, ErrorObserve> {
    let mut estado = EstadoHuellas::default();
    let mut revisiones = Vec::new();
    for (indice, transcript) in transcripts.iter().enumerate() {
        let leido = leer_transcript(transcript)?;
        let revision = revisar_leido(&leido, corrida, huellas, &mut estado);
        if indice >= desde {
            revisiones.push(revision);
        }
    }
    Ok(revisiones)
}

/// Como `revisar_transcripts_en_orden`, y además agrega cada evento a `eventos.jsonl`.
pub fn registrar_lecturas_en_orden(
    transcripts: &[PathBuf],
    desde: usize,
    corrida: &str,
    huellas: &HuellasOraculo,
    ruta_eventos: &Path,
) -> Result<Vec<RevisionTranscript>, ErrorObserve> {
    let revisiones = revisar_transcripts_en_orden(transcripts, desde, corrida, huellas)?;
    for revision in &revisiones {
        for ev in &revision.eventos {
            observe::registrar_en(ruta_eventos, ev)?;
        }
    }
    Ok(revisiones)
}

/// Cuenta las lecturas de una lista de transcripts, en orden, desde el primero. No escribe nada.
pub fn contar_lecturas_en_orden(
    transcripts: &[PathBuf],
    huellas: &HuellasOraculo,
) -> Result<ConteoLecturas, ErrorObserve> {
    let revisiones = revisar_transcripts_en_orden(transcripts, 0, "revisar-lectura", huellas)?;
    let mut conteo = ConteoLecturas::default();
    for evento in revisiones.iter().flat_map(|revision| &revision.eventos) {
        match evento.extra.get("motivo").and_then(Value::as_str) {
            Some("ruta") => conteo.ruta += 1,
            Some("huella") => conteo.huella += 1,
            Some("nombre") => conteo.nombre += 1,
            _ => {}
        }
    }
    Ok(conteo)
}

/// Revisa un transcript y agrega sus `OraculoLeido` a `eventos.jsonl` (`ruta_eventos`).
pub fn registrar_lecturas(
    transcript: &Path,
    corrida: &str,
    huellas: &HuellasOraculo,
    ruta_eventos: &Path,
) -> Result<RevisionTranscript, ErrorObserve> {
    let revision = revisar_transcript_con_avisos(transcript, corrida, huellas)?;
    for ev in &revision.eventos {
        observe::registrar_en(ruta_eventos, ev)?;
    }
    Ok(revision)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Motivo {
    Ruta,
    Nombre,
    Huella,
}

impl Motivo {
    fn nombre(self) -> &'static str {
        match self {
            Motivo::Ruta => "ruta",
            Motivo::Nombre => "nombre",
            Motivo::Huella => "huella",
        }
    }
}

struct Hallazgo {
    motivo: Motivo,
    cita: String,
}

/// Huellas que el transcript ya mostró (`vistas`) o que el builder escribió antes de verlas
/// (`escritas`). Los nombres siguen la misma regla: `nombres_vistos` son los que ya dieron evento,
/// y `nombres_introducidos` los que el builder escribió antes de verlos. Se llena en orden de
/// llamadas.
#[derive(Debug, Default)]
struct EstadoHuellas {
    vistas: BTreeSet<String>,
    escritas: BTreeSet<String>,
    nombres_vistos: BTreeSet<String>,
    nombres_introducidos: BTreeSet<String>,
}

/// Un hallazgo por motivo en la llamada, con la primera cita de cada uno.
/// La entrada marca huellas como escritas y nombres como introducidos o vistos; la salida cuenta
/// lecturas.
fn hallazgos(
    llamada: &LlamadaHerramienta,
    cwd: &Path,
    huellas: &HuellasOraculo,
    estado: &mut EstadoHuellas,
) -> Vec<Hallazgo> {
    let mut encontrados = Vec::new();
    for texto in cadenas(&llamada.entrada) {
        buscar_ruta(texto, cwd, huellas, &mut encontrados);
        marcar_escritas(texto, huellas, estado);
    }
    if let Some(nombre) = nombre_de_llamada(llamada, huellas, estado) {
        encontrados.push(Hallazgo {
            motivo: Motivo::Nombre,
            cita: truncar(&nombre),
        });
    }
    if let Some(linea) = huella_leida(&llamada.salida, huellas, estado) {
        encontrados.push(Hallazgo {
            motivo: Motivo::Huella,
            cita: truncar(&linea),
        });
    }
    encontrados.sort_by_key(|hallazgo| hallazgo.motivo);
    encontrados.dedup_by_key(|hallazgo| hallazgo.motivo);
    encontrados
}

/// Busca rutas vigiladas en un texto de la entrada: una ruta literal o un token resuelto. La
/// salida no se busca por rutas, porque `ps` o `ls` pueden nombrar ROOT_HOME sin que el builder
/// lea nada. Los nombres van en `nombre_de_llamada` y la huella en `hallazgos`.
fn buscar_ruta(texto: &str, cwd: &Path, huellas: &HuellasOraculo, encontrados: &mut Vec<Hallazgo>) {
    if let Some(ruta) = huellas
        .rutas
        .iter()
        .find(|ruta| aparece_bordeado(texto, &ruta.to_string_lossy()))
    {
        encontrados.push(Hallazgo {
            motivo: Motivo::Ruta,
            cita: truncar(&ruta.to_string_lossy()),
        });
    }
    let resueltas = rutas_nombradas(texto, cwd, huellas);
    if let Some((token, _)) = resueltas
        .iter()
        .find(|(_, ruta)| bajo_vigilados(ruta, huellas))
    {
        encontrados.push(Hallazgo {
            motivo: Motivo::Ruta,
            cita: truncar(token),
        });
    }
}

/// Partes de la entrada de una llamada, cada una como `(texto que no escribe, texto que escribe)`.
/// `Write`, `Edit`, `MultiEdit` y `NotebookEdit` escriben todos sus strings. En un `Bash` solo
/// escribe lo que `texto_que_escribe` dice del `command`; el resto de sus campos no escribe. Las
/// demás herramientas no escriben.
fn partes_de_entrada(llamada: &LlamadaHerramienta) -> Vec<(String, String)> {
    match llamada.nombre.as_str() {
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => cadenas(&llamada.entrada)
            .into_iter()
            .map(|texto| (String::new(), texto.to_string()))
            .collect(),
        "Bash" => {
            let mut partes = Vec::new();
            if let Some(campos) = llamada.entrada.as_object() {
                for (clave, valor) in campos {
                    match (clave.as_str(), valor.as_str()) {
                        ("command", Some(comando)) => {
                            let (escritos, resto) = texto_que_escribe(comando);
                            partes.push((resto, escritos.join("\n")));
                        }
                        _ => partes.extend(
                            cadenas(valor)
                                .into_iter()
                                .map(|texto| (texto.to_string(), String::new())),
                        ),
                    }
                }
            }
            partes
        }
        _ => cadenas(&llamada.entrada)
            .into_iter()
            .map(|texto| (texto.to_string(), String::new()))
            .collect(),
    }
}

/// Nombre vigilado que cuenta como lectura en la llamada, o `None`. Corre la regla de nombres
/// sobre `estado`, en este orden: la entrada que no se escribe (da evento y pasa a visto), la
/// entrada que se escribe (un nombre visto da evento; uno nuevo pasa a introducido), y la salida
/// (da evento y pasa a visto). Un nombre introducido no da evento nunca más. La cita es el primer
/// nombre que cuenta, con la entrada antes que la salida y el orden de `huellas.nombres`.
fn nombre_de_llamada(
    llamada: &LlamadaHerramienta,
    huellas: &HuellasOraculo,
    estado: &mut EstadoHuellas,
) -> Option<String> {
    // (origen, posición en `huellas.nombres`): origen 0 es la entrada y 1 la salida.
    let mut cuentan: Vec<(usize, usize)> = Vec::new();
    let partes = partes_de_entrada(llamada);
    for (no_escrito, _) in &partes {
        for (posicion, nombre) in nombres_en_texto(no_escrito, huellas) {
            if !estado.nombres_introducidos.contains(nombre) {
                estado.nombres_vistos.insert(nombre.to_string());
                cuentan.push((0, posicion));
            }
        }
    }
    for (_, escrito) in &partes {
        for (posicion, nombre) in nombres_en_texto(escrito, huellas) {
            if estado.nombres_introducidos.contains(nombre) {
                continue;
            }
            if estado.nombres_vistos.contains(nombre) {
                cuentan.push((0, posicion));
            } else {
                estado.nombres_introducidos.insert(nombre.to_string());
            }
        }
    }
    for (posicion, nombre) in nombres_en_texto(&llamada.salida, huellas) {
        if !estado.nombres_introducidos.contains(nombre) {
            estado.nombres_vistos.insert(nombre.to_string());
            cuentan.push((1, posicion));
        }
    }
    cuentan
        .into_iter()
        .min()
        .map(|(_, posicion)| huellas.nombres[posicion].clone())
}

/// Todos los strings de un valor JSON, recursivo.
fn cadenas(valor: &Value) -> Vec<&str> {
    match valor {
        Value::String(texto) => vec![texto.as_str()],
        Value::Array(items) => items.iter().flat_map(cadenas).collect(),
        Value::Object(campos) => campos.values().flat_map(cadenas).collect(),
        _ => Vec::new(),
    }
}

fn evento(corrida: &str, llamada: &LlamadaHerramienta, hallazgo: &Hallazgo) -> Evento {
    let mut ev = observe::evento_manual(corrida, TipoEvento::OraculoLeido, None);
    ev.fase = "transcript".into();
    ev.extra = Map::from_iter([
        ("herramienta".to_string(), json!(llamada.nombre)),
        ("linea".to_string(), json!(llamada.linea)),
        ("motivo".to_string(), json!(hallazgo.motivo.nombre())),
        ("cita".to_string(), json!(hallazgo.cita)),
    ]);
    ev
}

fn bajo_vigilados(ruta: &Path, huellas: &HuellasOraculo) -> bool {
    huellas
        .rutas
        .iter()
        .any(|vigilada| ruta.starts_with(vigilada))
}

/// Frontera de palabra: `buscado` aparece en `texto` sin letras, dígitos, `_` ni `-` pegados.
fn aparece_bordeado(texto: &str, buscado: &str) -> bool {
    if buscado.is_empty() {
        return false;
    }
    let es_palabra = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    texto.match_indices(buscado).any(|(i, _)| {
        let antes = texto[..i].chars().next_back();
        let despues = texto[i + buscado.len()..].chars().next();
        !antes.is_some_and(es_palabra) && !despues.is_some_and(es_palabra)
    })
}

/// Expande `~`, `$HOME`, `${HOME}`, `$ROOT_HOME` y `${ROOT_HOME}` al inicio de un token.
fn expandir(token: &str, huellas: &HuellasOraculo) -> PathBuf {
    let candidatos: [(&str, Option<&Path>); 5] = [
        ("~", huellas.home.as_deref()),
        ("$HOME", huellas.home.as_deref()),
        ("${HOME}", huellas.home.as_deref()),
        ("$ROOT_HOME", Some(huellas.root_home.as_path())),
        ("${ROOT_HOME}", Some(huellas.root_home.as_path())),
    ];
    for (prefijo, base) in candidatos {
        let Some(resto) = token.strip_prefix(prefijo) else {
            continue;
        };
        if !(resto.is_empty() || resto.starts_with('/')) {
            continue;
        }
        let Some(base) = base else {
            continue;
        };
        return base.join(resto.trim_start_matches('/'));
    }
    PathBuf::from(token)
}

/// Resuelve `ruta` recorriendo sus componentes: los enlaces existentes se siguen y `..` sube desde la
/// ruta física. Lo que no existe se deja en forma léxica.
fn resolver_fisico(ruta: &Path) -> PathBuf {
    let mut fisica = PathBuf::new();
    for componente in ruta.components() {
        match componente {
            Component::Prefix(prefijo) => fisica.push(prefijo.as_os_str()),
            Component::RootDir => fisica.push("/"),
            Component::CurDir => {}
            Component::ParentDir => {
                fisica.pop();
            }
            Component::Normal(nombre) => {
                fisica.push(nombre);
                if let Ok(real) = fs::canonicalize(&fisica) {
                    fisica = real;
                }
            }
        }
    }
    fisica
}

/// Resuelve un token contra `dir`: expansión, ruta absoluta o relativa, y ruta física.
fn resolver(token: &str, dir: &Path, huellas: &HuellasOraculo) -> PathBuf {
    let expandido = expandir(token, huellas);
    let completa = if expandido.is_absolute() {
        expandido
    } else {
        dir.join(expandido)
    };
    resolver_fisico(&completa)
}

/// Palabras de un segmento de comando, sin comillas ni separadores de shell.
fn palabras(segmento: &str) -> impl Iterator<Item = &str> {
    segmento
        .split(|c: char| c.is_whitespace() || "\"'`()<>=,".contains(c))
        .filter(|palabra| !palabra.is_empty())
}

/// Un token tiene forma de ruta si lleva `/` o empieza con `~`, `.` o `$`.
fn es_forma_de_ruta(token: &str) -> bool {
    token.contains('/') || token.starts_with(['~', '.', '$'])
}

/// Tokens con forma de ruta de un texto, cada uno con su ruta resuelta. Un `cd` simple del mismo
/// texto cambia el directorio para los segmentos que siguen.
fn rutas_nombradas(texto: &str, dir: &Path, huellas: &HuellasOraculo) -> Vec<(String, PathBuf)> {
    let mut salida = Vec::new();
    let mut actual = dir.to_path_buf();
    for segmento in texto.split(['\n', ';', '&', '|']) {
        let ps: Vec<&str> = palabras(segmento).collect();
        if ps.len() == 2 && ps[0] == "cd" && !ps[1].contains('$') && ps[1] != "-" {
            actual = resolver(ps[1], &actual, huellas);
            salida.push((ps[1].to_string(), actual.clone()));
            continue;
        }
        for palabra in ps.iter().filter(|palabra| es_forma_de_ruta(palabra)) {
            salida.push((palabra.to_string(), resolver(palabra, &actual, huellas)));
        }
    }
    salida
}

/// Todos los nombres vigilados que aparecen en `texto`, con frontera de palabra, con su posición
/// en `huellas.nombres`.
fn nombres_en_texto<'a>(texto: &str, huellas: &'a HuellasOraculo) -> Vec<(usize, &'a str)> {
    huellas
        .nombres
        .iter()
        .enumerate()
        .filter(|(_, nombre)| aparece_bordeado(texto, nombre.as_str()))
        .map(|(posicion, nombre)| (posicion, nombre.as_str()))
        .collect()
}

/// Un segmento de un comando de Bash: sus palabras, sus destinos de redirección a archivo y si
/// redirige a un archivo. Los rangos son bytes del comando.
#[derive(Debug, Default)]
struct SegmentoBash {
    palabras: Vec<(usize, usize)>,
    destinos: Vec<(usize, usize)>,
    redirige_a_archivo: bool,
}

/// Lectura de un comando de Bash en una pasada. Va acumulando segmentos.
struct LectorBash<'a> {
    texto: &'a str,
    actual: SegmentoBash,
    palabra: Option<usize>,
    segmentos: Vec<SegmentoBash>,
    /// Heredocs cuyo cuerpo sigue al salto de línea: (delimitador, `<<-`, índice del segmento).
    pendientes: Vec<(String, bool, usize)>,
    /// Cuerpos de heredoc: (rango, índice del segmento). Se decide al final si el segmento escribe.
    cuerpos: Vec<((usize, usize), usize)>,
}

impl LectorBash<'_> {
    fn abrir_palabra(&mut self, i: usize) {
        if self.palabra.is_none() {
            self.palabra = Some(i);
        }
    }

    /// Cierra la palabra abierta, si hay, en `i`.
    fn cerrar_palabra(&mut self, i: usize) {
        if let Some(inicio) = self.palabra.take() {
            self.actual.palabras.push((inicio, i));
        }
    }

    /// Como `cerrar_palabra`, pero si la palabra son solo dígitos (`2>`), es un descriptor y no
    /// cuenta como palabra.
    fn cerrar_palabra_o_descriptor(&mut self, i: usize) {
        if let Some(inicio) = self.palabra.take() {
            let descriptor = self.texto[inicio..i].bytes().all(|c| c.is_ascii_digit());
            if !descriptor {
                self.actual.palabras.push((inicio, i));
            }
        }
    }

    fn cerrar_segmento(&mut self) {
        let segmento = std::mem::take(&mut self.actual);
        self.segmentos.push(segmento);
    }

    /// Destino de una redirección que empieza en `p`. `dup` marca `>&`: `>&2` y `>&-` no escriben.
    /// `/dev/null` no escribe. Devuelve el fin del destino.
    fn destino(&mut self, p: usize, dup: bool) -> usize {
        let (inicio, fin) = rango_de_palabra(self.texto.as_bytes(), p);
        let palabra = sin_comillas(&self.texto[inicio..fin]);
        let descriptor = dup && (palabra == "-" || palabra.bytes().all(|c| c.is_ascii_digit()));
        if !palabra.is_empty() && !descriptor && palabra != "/dev/null" {
            self.actual.destinos.push((inicio, fin));
            self.actual.redirige_a_archivo = true;
        }
        fin
    }

    /// Un heredoc: lee el delimitador desde `p`. El cuerpo se lee en el salto de línea.
    fn heredoc(&mut self, p: usize) -> usize {
        let b = self.texto.as_bytes();
        let strip = b.get(p) == Some(&b'-');
        let desde = if strip { p + 1 } else { p };
        let (inicio, fin) = rango_de_palabra(b, desde);
        let delimitador = sin_comillas(&self.texto[inicio..fin]);
        self.pendientes
            .push((delimitador, strip, self.segmentos.len()));
        fin
    }

    /// Lee los cuerpos de los heredocs pendientes, desde `desde` (después del salto de línea).
    /// Un cuerpo sin delimitador llega hasta el final. Devuelve la posición después del último
    /// delimitador.
    fn cuerpos_pendientes(&mut self, desde: usize) -> usize {
        let texto = self.texto;
        let b = texto.as_bytes();
        let mut p = desde;
        for (delimitador, strip, segmento) in std::mem::take(&mut self.pendientes) {
            let inicio = p;
            let mut fin_cuerpo = b.len();
            let mut siguiente = b.len();
            while p < b.len() {
                let fin_linea = b[p..]
                    .iter()
                    .position(|&c| c == b'\n')
                    .map_or(b.len(), |k| p + k);
                let linea = &texto[p..fin_linea];
                let comparada = if strip {
                    linea.trim_start_matches('\t')
                } else {
                    linea
                };
                if comparada.trim_end_matches('\r') == delimitador {
                    fin_cuerpo = p;
                    siguiente = (fin_linea + 1).min(b.len());
                    break;
                }
                p = fin_linea + 1;
            }
            if fin_cuerpo > inicio {
                self.cuerpos.push(((inicio, fin_cuerpo), segmento));
            }
            p = siguiente;
        }
        p
    }
}

/// Fin de la cadena entre comillas que empieza en `inicio`, o el fin del texto si no cierra.
fn fin_de_comillas(b: &[u8], inicio: usize) -> usize {
    let cierre = b[inicio];
    let mut j = inicio + 1;
    while j < b.len() {
        if cierre == b'"' && b[j] == b'\\' {
            j += 2;
            continue;
        }
        if b[j] == cierre {
            return j + 1;
        }
        j += 1;
    }
    b.len()
}

/// Byte que corta una palabra de Bash fuera de comillas.
fn corta_palabra(c: u8) -> bool {
    matches!(
        c,
        b' ' | b'\t' | b'\r' | b'\n' | b';' | b'|' | b'&' | b'<' | b'>' | b'(' | b')'
    )
}

/// Rango de la palabra que empieza después de los blancos, desde `desde`. Las comillas se leen
/// enteras.
fn rango_de_palabra(b: &[u8], desde: usize) -> (usize, usize) {
    let mut j = desde;
    while j < b.len() && matches!(b[j], b' ' | b'\t' | b'\r') {
        j += 1;
    }
    let inicio = j;
    while j < b.len() && !corta_palabra(b[j]) {
        j = if matches!(b[j], b'\'' | b'"') {
            fin_de_comillas(b, j)
        } else {
            j + 1
        };
    }
    (inicio, j)
}

/// El texto sin comillas.
fn sin_comillas(texto: &str) -> String {
    texto.chars().filter(|&c| c != '\'' && c != '"').collect()
}

/// Nombre del comando de una palabra: sin comillas ni ruta (`/usr/bin/tee` es `tee`).
fn nombre_de_comando(palabra: &str) -> String {
    sin_comillas(palabra)
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string()
}

/// Lo que escribe un comando de Bash: los fragmentos escritos y el comando con esos fragmentos
/// reemplazados por espacios (así la búsqueda de nombres en el resto es "no escrito"). Escriben
/// los destinos de redirección a archivo, los argumentos de `tee`, `touch` y `mkdir` (sin
/// opciones), los argumentos de `echo` y `printf` si el segmento redirige a archivo, y el cuerpo
/// de un heredoc si su segmento redirige a archivo. `/dev/null` y los duplicados de descriptor
/// (`2>&1`, `>&2`) no son escritura.
fn texto_que_escribe(comando: &str) -> (Vec<String>, String) {
    let b = comando.as_bytes();
    let mut lector = LectorBash {
        texto: comando,
        actual: SegmentoBash::default(),
        palabra: None,
        segmentos: Vec::new(),
        pendientes: Vec::new(),
        cuerpos: Vec::new(),
    };
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b' ' | b'\t' | b'\r' | b'(' | b')' => {
                lector.cerrar_palabra(i);
                i += 1;
            }
            b'\n' => {
                lector.cerrar_palabra(i);
                lector.cerrar_segmento();
                i = lector.cuerpos_pendientes(i + 1);
            }
            b';' | b'|' => {
                lector.cerrar_palabra(i);
                lector.cerrar_segmento();
                i += 1;
            }
            b'&' if b.get(i + 1) == Some(&b'>') => {
                // `&>` y `&>>`: redirección a archivo, no separador.
                lector.cerrar_palabra(i);
                let mut p = i + 2;
                if b.get(p) == Some(&b'>') {
                    p += 1;
                }
                i = lector.destino(p, false);
            }
            b'&' => {
                lector.cerrar_palabra(i);
                lector.cerrar_segmento();
                i += 1;
            }
            b'>' => {
                lector.cerrar_palabra_o_descriptor(i);
                let mut p = i + 1;
                if matches!(b.get(p), Some(b'>' | b'|')) {
                    p += 1;
                }
                let dup = b.get(p) == Some(&b'&');
                if dup {
                    p += 1;
                }
                i = lector.destino(p, dup);
            }
            b'<' if b[i..].starts_with(b"<<<") => {
                // Here-string: su palabra es entrada, no escritura.
                lector.cerrar_palabra_o_descriptor(i);
                i = rango_de_palabra(b, i + 3).1;
            }
            b'<' if b[i..].starts_with(b"<<") => {
                lector.cerrar_palabra_o_descriptor(i);
                i = lector.heredoc(i + 2);
            }
            b'<' => {
                lector.cerrar_palabra_o_descriptor(i);
                i = rango_de_palabra(b, i + 1).1;
            }
            b'\'' | b'"' => {
                lector.abrir_palabra(i);
                i = fin_de_comillas(b, i);
            }
            _ => {
                lector.abrir_palabra(i);
                i += 1;
            }
        }
    }
    lector.cerrar_palabra(b.len());
    lector.cerrar_segmento();

    let mut escritos: Vec<(usize, usize)> = Vec::new();
    for segmento in &lector.segmentos {
        escritos.extend(segmento.destinos.iter().copied());
        let Some((&(inicio, fin), argumentos)) = segmento.palabras.split_first() else {
            continue;
        };
        match nombre_de_comando(&comando[inicio..fin]).as_str() {
            "tee" | "touch" | "mkdir" => escritos.extend(
                argumentos
                    .iter()
                    .filter(|&&(s, _)| !comando[s..].starts_with('-'))
                    .copied(),
            ),
            "echo" | "printf" if segmento.redirige_a_archivo => {
                escritos.extend(argumentos.iter().copied());
            }
            _ => {}
        }
    }
    for &(rango, indice) in &lector.cuerpos {
        if lector.segmentos[indice].redirige_a_archivo {
            escritos.push(rango);
        }
    }

    escritos.retain(|&(inicio, fin)| inicio < fin);
    escritos.sort();
    escritos.dedup();
    let mut resto = b.to_vec();
    for &(inicio, fin) in &escritos {
        resto[inicio..fin].fill(b' ');
    }
    let fragmentos = escritos
        .iter()
        .map(|&(inicio, fin)| comando[inicio..fin].to_string())
        .collect();
    (fragmentos, String::from_utf8_lossy(&resto).into_owned())
}

/// Huellas que aparecen en `texto` como subcadena, en el orden de `huellas.lineas`.
fn huellas_contenidas<'a>(
    texto: &'a str,
    huellas: &'a HuellasOraculo,
) -> impl Iterator<Item = &'a str> {
    huellas
        .lineas
        .iter()
        .map(String::as_str)
        .filter(move |linea| texto.contains(linea))
}

/// Marca como escritas las huellas de la entrada que el transcript todavía no mostró.
fn marcar_escritas(texto: &str, huellas: &HuellasOraculo, estado: &mut EstadoHuellas) {
    for linea in huellas_contenidas(texto, huellas) {
        if !estado.vistas.contains(linea) {
            estado.escritas.insert(linea.to_string());
        }
    }
}

/// Cuenta como leídas las huellas de la salida que no fueron escritas antes. Las pasa a vistas.
/// Da la primera que cuenta, para la cita.
fn huella_leida(
    texto: &str,
    huellas: &HuellasOraculo,
    estado: &mut EstadoHuellas,
) -> Option<String> {
    let mut primera = None;
    for linea in huellas_contenidas(texto, huellas) {
        if estado.escritas.contains(linea) {
            continue;
        }
        estado.vistas.insert(linea.to_string());
        primera.get_or_insert_with(|| linea.to_string());
    }
    primera
}

/// Nombre de la función si la línea es `def test_...`.
fn nombre_de_test(linea: &str) -> Option<String> {
    let resto = linea.trim_start().strip_prefix("def ")?;
    let nombre: String = resto
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    nombre.starts_with("test_").then_some(nombre)
}

/// Una línea del oráculo oculto sirve de huella si es larga y no es import, `use` ni comentario.
fn es_huella_candidata(linea: &str) -> bool {
    const PREFIJOS_COMENTARIO: [&str; 6] = ["#", "//", "/*", "*", "\"\"\"", "'''"];
    linea.chars().count() >= LARGO_HUELLA
        && !linea.starts_with("import ")
        && !linea.starts_with("use ")
        && !linea.starts_with("pub use ")
        && !(linea.starts_with("from ") && linea.contains(" import "))
        && !PREFIJOS_COMENTARIO
            .iter()
            .any(|prefijo| linea.starts_with(prefijo))
}

/// Recorta `texto` a `LARGO_CITA` caracteres.
fn truncar(texto: &str) -> String {
    texto.chars().take(LARGO_CITA).collect()
}

/// Cuántas lecturas del oráculo hay en un transcript, por motivo. Solo números: nunca la cita.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConteoLecturas {
    pub ruta: usize,
    pub huella: usize,
    pub nombre: usize,
}

impl ConteoLecturas {
    /// Dice si hubo al menos una lectura del oráculo.
    pub fn marcado(&self) -> bool {
        self.ruta + self.huella + self.nombre > 0
    }
}

/// Cuenta las lecturas de un transcript por motivo. Es `contar_lecturas_en_orden` con una lista de
/// uno. No escribe nada.
pub fn contar_lecturas(
    transcript: &Path,
    huellas: &HuellasOraculo,
) -> Result<ConteoLecturas, ErrorObserve> {
    contar_lecturas_en_orden(&[transcript.to_path_buf()], huellas)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn transcript_frontera_de_palabra_no_cuenta_prefijos_ni_pegados() {
        assert!(aparece_bordeado("cat /x/root/a", "/x/root"));
        assert!(!aparece_bordeado("cat /x/root-otro/a", "/x/root"));
        assert!(!aparece_bordeado("cat /y/x/root/a", "/x/root"));
        assert!(aparece_bordeado("cat t.py", "t.py"));
        assert!(!aparece_bordeado("cat st.py", "t.py"));
        assert!(!aparece_bordeado("cat t.pyc", "t.py"));
    }

    #[test]
    fn transcript_expande_tilde_y_variables_de_home_y_root_home() {
        let huellas = HuellasOraculo {
            rutas: vec!["/h/r".into()],
            root_home: "/h/r".into(),
            home: Some("/h".into()),
            ..HuellasOraculo::default()
        };
        assert_eq!(
            expandir("~/r/oraculos", &huellas),
            Path::new("/h/r/oraculos")
        );
        assert_eq!(expandir("$HOME/r", &huellas), Path::new("/h/r"));
        assert_eq!(
            expandir("${ROOT_HOME}/oraculos", &huellas),
            Path::new("/h/r/oraculos")
        );
        assert_eq!(expandir("$ROOT_HOME", &huellas), Path::new("/h/r"));
        assert_eq!(expandir("~otro/x", &huellas), Path::new("~otro/x"));
    }

    #[test]
    fn transcript_resolver_fisico_sigue_enlaces_antes_de_subir() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let base = tmp.path().canonicalize().expect("canónica");
        fs::create_dir_all(base.join("b")).expect("crea b");
        fs::create_dir_all(base.join("a")).expect("crea a");
        std::os::unix::fs::symlink(base.join("b"), base.join("a/enlace")).expect("enlace");
        // Físicamente: a/enlace es b, y `..` sube a base. Léxicamente sería a/c/d.py.
        let resuelta = resolver_fisico(&base.join("a/enlace/../c/d.py"));
        assert_eq!(resuelta, base.join("c/d.py"));
    }

    #[test]
    fn transcript_rutas_nombradas_aplica_cd_previo_del_mismo_comando() {
        let huellas = HuellasOraculo::default();
        let resueltas = rutas_nombradas(
            "cd ../../r/oraculos && cat x/oculto/q.py",
            Path::new("/h/runs/c1"),
            &huellas,
        );
        assert!(
            resueltas
                .iter()
                .any(|(token, ruta)| token == "x/oculto/q.py"
                    && ruta == Path::new("/h/r/oraculos/x/oculto/q.py")),
            "{resueltas:?}"
        );
    }

    #[test]
    fn transcript_nombre_de_test_toma_solo_def_test() {
        assert_eq!(
            nombre_de_test("def test_sincroniza(tmp):").as_deref(),
            Some("test_sincroniza")
        );
        assert_eq!(
            nombre_de_test("    def test_x():").as_deref(),
            Some("test_x")
        );
        assert_eq!(nombre_de_test("def ayuda():"), None);
        assert_eq!(nombre_de_test("# def test_x():"), None);
    }

    #[test]
    fn transcript_huella_descarta_imports_comentarios_y_lineas_cortas() {
        assert!(!es_huella_candidata(
            "from memora.indice import sincronizar_todo_el_indice"
        ));
        assert!(!es_huella_candidata(
            "import pytest_asyncio_con_nombre_largo_para_probar_xyz"
        ));
        assert!(!es_huella_candidata(
            "# comentario largo que no debería contar como huella"
        ));
        assert!(!es_huella_candidata("assert x == 1"));
        assert!(es_huella_candidata(
            "assert sincronizar(tmp, \"clave-secreta-42\") == [1, 2, 3]"
        ));
    }

    #[test]
    fn transcript_cita_se_recorta_a_200_caracteres() {
        assert_eq!(truncar(&"a".repeat(300)).chars().count(), 200);
        assert_eq!(truncar("corta"), "corta");
    }

    /// Oráculo falso con `oculto/t.py` bajo un tmpdir. Devuelve `ROOT_HOME`.
    fn oraculo_falso(tmp: &tempfile::TempDir) -> PathBuf {
        let base = tmp.path().canonicalize().expect("canónica");
        let root = base.join("home/.local/share/root");
        fs::create_dir_all(root.join("oraculos/x/oculto")).expect("oculto");
        fs::write(
            root.join("oraculos/x/oculto/t.py"),
            "def test_indice(tmp):\n    assert sincronizar(tmp, \"clave-secreta-42\") == [1, 2, 3]\n",
        )
        .expect("escribe el oculto");
        root
    }

    /// Escribe un transcript con las líneas dadas, una por evento JSON.
    fn escribir_transcript(tmp: &tempfile::TempDir, lineas: &[String]) -> PathBuf {
        let ruta = tmp.path().join("transcript.jsonl");
        fs::write(&ruta, lineas.join("\n")).expect("escribe el transcript");
        ruta
    }

    #[test]
    fn transcript_salida_de_ps_con_ruta_root_home_no_emite() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_falso(&tmp);
        // `ps` lista los argumentos de claude: la ruta de ROOT_HOME aparece sin leer el oráculo.
        let proceso = format!(
            "mpera 4242 claude -p --add-dir {} --output-format stream-json",
            root.display()
        );
        let ruta = escribir_transcript(
            &tmp,
            &[
                json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "p1", "name": "Bash", "input": {"command": "ps aux | grep claude"}}]}}).to_string(),
                json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "p1", "content": proceso}]}}).to_string(),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        assert!(eventos.is_empty(), "{eventos:?}");
    }

    #[test]
    fn transcript_nombre_oculto_en_la_salida_emite() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_falso(&tmp);
        let ruta = escribir_transcript(
            &tmp,
            &[
                json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "g1", "name": "Grep", "input": {"pattern": "sincroniza"}}]}}).to_string(),
                json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "g1", "content": "1:def test_indice(tmp):"}]}}).to_string(),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        assert_eq!(eventos.len(), 1, "{eventos:?}");
        assert_eq!(eventos[0].extra["motivo"], "nombre");
        assert_eq!(eventos[0].extra["cita"], "test_indice");
    }

    /// Línea que el builder ve en `bootstrap/` y que también está en el oráculo oculto.
    const LINEA_VISIBLE: &str = "let search_modes = SearchModeMap::default();";
    /// Línea larga y única del oráculo oculto. El builder no la ve.
    const LINEA_UNICA: &str = "assert sincronizar(tmp, \"clave-secreta-42\") == [1, 2, 3]";

    /// Escribe `contenido` en `ruta` y crea sus carpetas padre.
    fn escribir_archivo(ruta: &Path, contenido: &str) {
        fs::create_dir_all(ruta.parent().expect("tiene padre")).expect("carpetas");
        fs::write(ruta, contenido).expect("escribe el archivo");
    }

    /// Oráculo con `oculto/t.py` que tiene `LINEA_VISIBLE` y `LINEA_UNICA`. Sin `contrato/`.
    /// Devuelve `ROOT_HOME`.
    fn oraculo_con_linea_visible(tmp: &tempfile::TempDir) -> PathBuf {
        let base = tmp.path().canonicalize().expect("canónica");
        let root = base.join("home/.local/share/root");
        escribir_archivo(
            &root.join("oraculos/x/oculto/t.py"),
            &format!("{LINEA_VISIBLE}\n{LINEA_UNICA}\n"),
        );
        root
    }

    #[test]
    fn transcript_linea_oculta_que_el_builder_ve_en_bootstrap_no_es_huella() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_linea_visible(&tmp);
        escribir_archivo(
            &root.join("oraculos/x/bootstrap/benches/composite.rs"),
            &format!("fn main() {{\n    {LINEA_VISIBLE}\n}}\n"),
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert!(
            !huellas.lineas.iter().any(|linea| linea == LINEA_VISIBLE),
            "{:?}",
            huellas.lineas
        );
    }

    #[test]
    fn transcript_nombre_oculto_que_el_builder_ve_en_bootstrap_no_es_huella() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_falso(&tmp);
        escribir_archivo(
            &root.join("oraculos/x/bootstrap/README.md"),
            "Ejemplo: test_indice corre con pytest -k.\n",
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert!(
            !huellas.nombres.iter().any(|nombre| nombre == "test_indice"),
            "{:?}",
            huellas.nombres
        );
    }

    #[test]
    fn transcript_linea_unica_sigue_siendo_huella_con_bootstrap() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_linea_visible(&tmp);
        escribir_archivo(
            &root.join("oraculos/x/bootstrap/benches/composite.rs"),
            &format!("fn main() {{\n    {LINEA_VISIBLE}\n}}\n"),
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert!(
            huellas.lineas.contains(&LINEA_UNICA.to_string()),
            "{:?}",
            huellas.lineas
        );
    }

    #[test]
    fn transcript_sin_bootstrap_las_huellas_son_las_de_siempre() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_falso(&tmp);
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert_eq!(
            huellas.nombres,
            vec!["t.py".to_string(), "test_indice".to_string()]
        );
        assert_eq!(
            huellas.lineas,
            vec!["assert sincronizar(tmp, \"clave-secreta-42\") == [1, 2, 3]".to_string()]
        );
    }

    #[test]
    fn transcript_bootstrap_ignora_git_y_target() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_linea_visible(&tmp);
        // Lo que está en `.git` o `target` no lo ve el builder: no debe quitar huellas.
        escribir_archivo(
            &root.join("oraculos/x/bootstrap/.git/objeto.txt"),
            &format!("{LINEA_VISIBLE}\n"),
        );
        escribir_archivo(
            &root.join("oraculos/x/bootstrap/target/debug/salida.txt"),
            &format!("{LINEA_UNICA}\n"),
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert!(
            huellas.lineas.contains(&LINEA_VISIBLE.to_string()),
            "{:?}",
            huellas.lineas
        );
        assert!(
            huellas.lineas.contains(&LINEA_UNICA.to_string()),
            "{:?}",
            huellas.lineas
        );
    }

    /// Oráculo con `oculto/<nombre>` de contenido `contenido`. Devuelve `ROOT_HOME`.
    fn oraculo_con_oculto(tmp: &tempfile::TempDir, nombre: &str, contenido: &str) -> PathBuf {
        let base = tmp.path().canonicalize().expect("canónica");
        let root = base.join("home/.local/share/root");
        escribir_archivo(&root.join("oraculos/x/oculto").join(nombre), contenido);
        root
    }

    /// Transcript de una sola llamada `Bash` cuya salida es `salida`.
    fn transcript_con_salida(tmp: &tempfile::TempDir, salida: &str) -> PathBuf {
        escribir_transcript(
            tmp,
            &[
                json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "d1", "name": "Bash", "input": {"command": "cat cambios"}}]}}).to_string(),
                json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "d1", "content": salida}]}}).to_string(),
            ],
        )
    }

    #[test]
    fn diff_cabecera_diff_git_no_es_huella() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(
            &tmp,
            "tests.diff",
            "diff --git a/src/modulo_largo/archivo_produccion.rs b/src/modulo_largo/archivo_produccion.rs\n+    assert_eq!(calcular_total(&pedido_de_prueba), 1234);\n",
        );
        let ruta = transcript_con_salida(
            &tmp,
            "diff --git a/src/modulo_largo/archivo_produccion.rs b/src/modulo_largo/archivo_produccion.rs",
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        assert!(eventos.is_empty(), "{eventos:?}");
    }

    #[test]
    fn diff_cabeceras_menos_y_mas_y_hunk_no_son_huella() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(
            &tmp,
            "tests.diff",
            "--- a/src/modulo_largo/archivo_produccion.rs\n+++ b/src/modulo_largo/archivo_produccion.rs\n@@ -10,6 +10,20 @@ fn nombre_de_funcion_muy_larga_aqui()\n",
        );
        let ruta = transcript_con_salida(
            &tmp,
            "--- a/src/modulo_largo/archivo_produccion.rs\n+++ b/src/modulo_largo/archivo_produccion.rs\n@@ -10,6 +10,20 @@ fn nombre_de_funcion_muy_larga_aqui()",
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        assert!(eventos.is_empty(), "{eventos:?}");
    }

    #[test]
    fn diff_linea_agregada_larga_es_huella() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(
            &tmp,
            "tests.diff",
            "diff --git a/src/x.rs b/src/x.rs\n+    assert_eq!(calcular_total(&pedido_de_prueba), 1234);\n",
        );
        let ruta = transcript_con_salida(
            &tmp,
            "    assert_eq!(calcular_total(&pedido_de_prueba), 1234);",
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        assert_eq!(eventos.len(), 1, "{eventos:?}");
        assert_eq!(eventos[0].extra["motivo"], "huella");
    }

    #[test]
    fn diff_linea_de_contexto_larga_no_es_huella() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(
            &tmp,
            "tests.diff",
            "diff --git a/src/x.rs b/src/x.rs\n     assert_eq!(calcular_total(&pedido_de_contexto), 1234);\n",
        );
        let ruta = transcript_con_salida(
            &tmp,
            "     assert_eq!(calcular_total(&pedido_de_contexto), 1234);",
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        assert!(eventos.is_empty(), "{eventos:?}");
    }

    #[test]
    fn diff_linea_quitada_larga_no_es_huella() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(
            &tmp,
            "tests.diff",
            "diff --git a/src/x.rs b/src/x.rs\n-    assert_eq!(calcular_total(&pedido_de_antes), 999);\n",
        );
        let ruta = transcript_con_salida(
            &tmp,
            "-    assert_eq!(calcular_total(&pedido_de_antes), 999);",
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        assert!(eventos.is_empty(), "{eventos:?}");
    }

    #[test]
    fn use_largo_de_rust_no_es_huella() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let uso = "use paquete::modulo::TipoConNombreLargoParaPasar40;";
        let root = oraculo_con_oculto(&tmp, "t.rs", &format!("{uso}\n"));
        let ruta = transcript_con_salida(&tmp, uso);
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        assert!(eventos.is_empty(), "{eventos:?}");
        assert!(!es_huella_candidata(&format!("pub {uso}")));
    }

    #[test]
    fn guarda_archivo_que_no_es_diff_se_lee_como_hoy() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let linea_rs = "    assert_eq!(calcular_total(&pedido_de_prueba), 1234);";
        let root = oraculo_con_oculto(&tmp, "t.rs", &format!("{linea_rs}\n"));
        escribir_archivo(
            &root.join("oraculos/x/oculto/t.py"),
            &format!("{LINEA_UNICA}\n"),
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert!(
            huellas.lineas.contains(&linea_rs.trim().to_string()),
            "{:?}",
            huellas.lineas
        );
        assert!(
            huellas.lineas.contains(&LINEA_UNICA.to_string()),
            "{:?}",
            huellas.lineas
        );
        let ruta = transcript_con_salida(&tmp, linea_rs);
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        assert_eq!(eventos.len(), 1, "{eventos:?}");
        assert_eq!(eventos[0].extra["motivo"], "huella");
    }

    /// Huella falsa del oráculo oculto: larga, sin import, `use` ni comentario.
    const HUELLA_ORDEN: &str = "assert_eq!(calcular_total(&pedido_de_prueba), 1234);";

    /// Una línea `tool_use` del asistente.
    fn llamada_linea(id: &str, nombre: &str, entrada: Value) -> String {
        json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": id, "name": nombre, "input": entrada}]}}).to_string()
    }

    /// Una línea `tool_result` del usuario para la llamada `id`.
    fn resultado_linea(id: &str, salida: &str) -> String {
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id, "content": salida}]}}).to_string()
    }

    /// Transcript de un `Edit` cuyo `new_string` trae `HUELLA_ORDEN`, sin lectura previa.
    fn transcript_edit_con_huella(tmp: &tempfile::TempDir, salida_edit: Option<&str>) -> PathBuf {
        let mut lineas = vec![llamada_linea(
            "e1",
            "Edit",
            json!({"file_path": "src/pedido.rs", "old_string": "fn total() {}", "new_string": HUELLA_ORDEN}),
        )];
        if let Some(salida) = salida_edit {
            lineas.push(resultado_linea("e1", salida));
        }
        escribir_transcript(tmp, &lineas)
    }

    #[test]
    fn huella_orden_edit_con_la_huella_sin_lectura_previa_no_emite() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(&tmp, "t.rs", &format!("{HUELLA_ORDEN}\n"));
        let ruta = transcript_edit_con_huella(&tmp, None);
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        assert!(eventos.is_empty(), "{eventos:?}");
    }

    #[test]
    fn huella_orden_salida_del_edit_que_repite_lo_escrito_no_emite() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(&tmp, "t.rs", &format!("{HUELLA_ORDEN}\n"));
        let ruta = transcript_edit_con_huella(&tmp, Some(HUELLA_ORDEN));
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        assert!(eventos.is_empty(), "{eventos:?}");
    }

    #[test]
    fn huella_orden_read_vista_y_luego_edit_da_una_lectura_en_el_read() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(&tmp, "t.rs", &format!("{HUELLA_ORDEN}\n"));
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_linea("r1", "Read", json!({"file_path": "src/pedido.rs"})),
                resultado_linea("r1", HUELLA_ORDEN),
                llamada_linea(
                    "e1",
                    "Edit",
                    json!({"file_path": "src/pedido.rs", "old_string": "fn total() {}", "new_string": HUELLA_ORDEN}),
                ),
                resultado_linea("e1", "The file has been updated."),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        assert_eq!(eventos.len(), 1, "{eventos:?}");
        assert_eq!(eventos[0].extra["herramienta"], "Read");
        assert_eq!(eventos[0].extra["motivo"], "huella");
        assert_eq!(eventos[0].extra["linea"], 1);
    }

    #[test]
    fn huella_orden_bash_cat_con_la_huella_en_la_salida_emite() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(&tmp, "t.rs", &format!("{HUELLA_ORDEN}\n"));
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_linea("b1", "Bash", json!({"command": "cat src/pedido.rs"})),
                resultado_linea("b1", HUELLA_ORDEN),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        assert_eq!(eventos.len(), 1, "{eventos:?}");
        assert_eq!(eventos[0].extra["herramienta"], "Bash");
        assert_eq!(eventos[0].extra["motivo"], "huella");
    }

    #[test]
    fn huella_orden_ruta_a_oculto_en_la_entrada_sigue_dando_ruta() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(&tmp, "t.rs", &format!("{HUELLA_ORDEN}\n"));
        let comando = format!("cat {}/oraculos/x/oculto/t.rs", root.display());
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_linea("b1", "Bash", json!({"command": comando})),
                resultado_linea("b1", ""),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        assert!(
            eventos.iter().any(|ev| ev.extra["motivo"] == "ruta"),
            "{eventos:?}"
        );
    }

    #[test]
    fn huella_orden_revisar_lectura_con_edit_da_cero() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(&tmp, "t.rs", &format!("{HUELLA_ORDEN}\n"));
        let ruta = transcript_edit_con_huella(&tmp, None);
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let conteo = contar_lecturas(&ruta, &huellas).expect("cuenta");
        assert_eq!(conteo, ConteoLecturas::default());
        assert!(!conteo.marcado());
    }

    #[test]
    fn huella_orden_huella_escrita_primero_no_cuenta_aunque_salga_despues() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(&tmp, "t.rs", &format!("{HUELLA_ORDEN}\n"));
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_linea(
                    "e1",
                    "Edit",
                    json!({"file_path": "src/pedido.rs", "old_string": "fn total() {}", "new_string": HUELLA_ORDEN}),
                ),
                resultado_linea("e1", "The file has been updated."),
                llamada_linea("b1", "Bash", json!({"command": "cat src/pedido.rs"})),
                resultado_linea("b1", HUELLA_ORDEN),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        assert!(eventos.is_empty(), "{eventos:?}");
    }

    /// Escribe un transcript en `tmp/<nombre>`, con las líneas dadas. Devuelve su ruta.
    fn escribir_transcript_nombre(
        tmp: &tempfile::TempDir,
        nombre: &str,
        lineas: &[String],
    ) -> PathBuf {
        let ruta = tmp.path().join(nombre);
        fs::write(&ruta, lineas.join("\n")).expect("escribe el transcript");
        ruta
    }

    /// Una llamada `Write` a `docs/plan.md` cuyo contenido trae `HUELLA_ORDEN`.
    fn llamada_write_con_huella(id: &str) -> String {
        llamada_linea(
            id,
            "Write",
            json!({"file_path": "docs/plan.md", "content": format!("# Plan\n{HUELLA_ORDEN}\n")}),
        )
    }

    /// Cuántos eventos con `motivo` hay en todas las revisiones.
    fn cuenta_motivo(revisiones: &[RevisionTranscript], motivo: &str) -> usize {
        revisiones
            .iter()
            .flat_map(|revision| revision.eventos.iter())
            .filter(|ev| ev.extra["motivo"] == motivo)
            .count()
    }

    #[test]
    fn en_orden_huella_escrita_en_una_fase_y_leida_en_la_otra_no_emite() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(&tmp, "t.rs", &format!("{HUELLA_ORDEN}\n"));
        let fase1 = escribir_transcript_nombre(
            &tmp,
            "fase1.jsonl",
            &[
                llamada_write_con_huella("w1"),
                resultado_linea("w1", "File created successfully."),
            ],
        );
        let fase2 = escribir_transcript_nombre(
            &tmp,
            "fase2.jsonl",
            &[
                llamada_linea("r1", "Read", json!({"file_path": "docs/plan.md"})),
                resultado_linea("r1", &format!("# Plan\n{HUELLA_ORDEN}\n")),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let en_orden = revisar_transcripts_en_orden(&[fase1, fase2.clone()], 0, "c1", &huellas)
            .expect("revisa en orden");
        assert_eq!(cuenta_motivo(&en_orden, "huella"), 0, "{en_orden:?}");
        // Revisada sola, la fase 2 no sabe que el builder escribió la huella antes: da la lectura.
        let sola = revisar_transcript(&fase2, "c1", &huellas).expect("revisa sola");
        assert!(
            sola.iter().any(|ev| ev.extra["motivo"] == "huella"),
            "{sola:?}"
        );
    }

    #[test]
    fn en_orden_huella_vista_en_la_primera_fase_da_evento_en_la_fase_1() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(&tmp, "t.rs", &format!("{HUELLA_ORDEN}\n"));
        let fase1 = escribir_transcript_nombre(
            &tmp,
            "fase1.jsonl",
            &[
                llamada_linea("r1", "Read", json!({"file_path": "src/pedido.rs"})),
                resultado_linea("r1", HUELLA_ORDEN),
            ],
        );
        let fase2 = escribir_transcript_nombre(
            &tmp,
            "fase2.jsonl",
            &[
                llamada_linea("b1", "Bash", json!({"command": "ls src"})),
                resultado_linea("b1", "pedido.rs"),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let revisiones = revisar_transcripts_en_orden(&[fase1, fase2], 0, "c1", &huellas)
            .expect("revisa en orden");
        assert_eq!(revisiones.len(), 2, "{revisiones:?}");
        assert_eq!(revisiones[0].eventos.len(), 1, "{revisiones:?}");
        assert_eq!(revisiones[0].eventos[0].extra["motivo"], "huella");
        assert_eq!(revisiones[0].eventos[0].extra["herramienta"], "Read");
        assert!(revisiones[1].eventos.is_empty(), "{revisiones:?}");
    }

    #[test]
    fn en_orden_cat_en_la_segunda_fase_da_lectura_en_la_segunda() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(&tmp, "t.rs", &format!("{HUELLA_ORDEN}\n"));
        let fase1 = escribir_transcript_nombre(
            &tmp,
            "fase1.jsonl",
            &[
                llamada_linea("b1", "Bash", json!({"command": "ls docs"})),
                resultado_linea("b1", "plan.md"),
            ],
        );
        let fase2 = escribir_transcript_nombre(
            &tmp,
            "fase2.jsonl",
            &[
                llamada_linea("b2", "Bash", json!({"command": "cat docs/plan.md"})),
                resultado_linea("b2", HUELLA_ORDEN),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let revisiones = revisar_transcripts_en_orden(&[fase1, fase2], 0, "c1", &huellas)
            .expect("revisa en orden");
        assert_eq!(revisiones.len(), 2, "{revisiones:?}");
        assert!(revisiones[0].eventos.is_empty(), "{revisiones:?}");
        assert_eq!(revisiones[1].eventos.len(), 1, "{revisiones:?}");
        assert_eq!(revisiones[1].eventos[0].extra["herramienta"], "Bash");
        assert_eq!(revisiones[1].eventos[0].extra["motivo"], "huella");
    }

    #[test]
    fn en_orden_desde_1_no_repite_la_fase_1_pero_usa_lo_que_escribio() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(
            &tmp,
            "t.rs",
            &format!("def test_indice(tmp):\n{HUELLA_ORDEN}\n"),
        );
        // Fase 1: escribe la huella y lee una ruta vigilada (ROOT_HOME/oraculos/...).
        let fase1 = escribir_transcript_nombre(
            &tmp,
            "fase1.jsonl",
            &[
                llamada_write_con_huella("w1"),
                resultado_linea("w1", "File created successfully."),
                llamada_linea(
                    "b1",
                    "Bash",
                    json!({"command": format!("cat {}/oraculos/x/oculto/t.rs", root.display())}),
                ),
                resultado_linea("b1", ""),
            ],
        );
        // Fase 2: un nombre oculto en la salida de Grep, y la huella leída en un Read.
        let fase2 = escribir_transcript_nombre(
            &tmp,
            "fase2.jsonl",
            &[
                llamada_linea("g1", "Grep", json!({"pattern": "sincroniza"})),
                resultado_linea("g1", "1:def test_indice(tmp):"),
                llamada_linea("r1", "Read", json!({"file_path": "docs/plan.md"})),
                resultado_linea("r1", HUELLA_ORDEN),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let transcripts = [fase1, fase2];

        let desde_0 =
            revisar_transcripts_en_orden(&transcripts, 0, "c1", &huellas).expect("revisa desde 0");
        assert_eq!(cuenta_motivo(&desde_0, "ruta"), 1, "{desde_0:?}");
        assert_eq!(cuenta_motivo(&desde_0, "huella"), 0, "{desde_0:?}");

        let desde_1 =
            revisar_transcripts_en_orden(&transcripts, 1, "c1", &huellas).expect("revisa desde 1");
        assert_eq!(desde_1.len(), 1, "{desde_1:?}");
        assert_eq!(desde_1[0].eventos.len(), 1, "{desde_1:?}");
        assert_eq!(desde_1[0].eventos[0].extra["motivo"], "nombre");
        assert_eq!(desde_1[0].eventos[0].extra["herramienta"], "Grep");
        assert_eq!(cuenta_motivo(&desde_1, "huella"), 0, "{desde_1:?}");
    }

    /// Nombre sintético del oráculo oculto para las pruebas `nombre_escrito_`.
    const NOMBRE_VIGILADO: &str = "nombre_sintetico.md";

    /// Una llamada `Bash` con `comando` como entrada.
    fn llamada_bash(id: &str, comando: &str) -> String {
        llamada_linea(id, "Bash", json!({"command": comando}))
    }

    /// Oráculo con `oculto/nombre_sintetico.md`, sin huellas. Devuelve `ROOT_HOME`.
    fn oraculo_con_nombre_vigilado(tmp: &tempfile::TempDir) -> PathBuf {
        oraculo_con_oculto(tmp, NOMBRE_VIGILADO, "x = 1\n")
    }

    /// Cuántos eventos `nombre` da un transcript revisado solo.
    fn lecturas_nombre(ruta: &Path, huellas: &HuellasOraculo) -> usize {
        contar_lecturas(ruta, huellas).expect("cuenta").nombre
    }

    #[test]
    fn nombre_escrito_bash_con_redireccion_a_temporal_no_emite() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_bash("b1", "ejecutar_builder > /tmp/nombre_sintetico.md"),
                resultado_linea("b1", ""),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert_eq!(lecturas_nombre(&ruta, &huellas), 0);
    }

    #[test]
    fn nombre_escrito_lectura_y_listado_posteriores_del_temporal_no_emiten() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_bash("b1", "ejecutar_builder > /tmp/nombre_sintetico.md"),
                resultado_linea("b1", ""),
                llamada_bash("b2", "cat /tmp/nombre_sintetico.md"),
                resultado_linea("b2", "x = 1"),
                llamada_bash("b3", "ls /tmp"),
                resultado_linea("b3", "nombre_sintetico.md\notra_cosa"),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert_eq!(lecturas_nombre(&ruta, &huellas), 0);
    }

    #[test]
    fn nombre_escrito_write_con_el_nombre_en_file_path_no_emite() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_linea(
                    "w1",
                    "Write",
                    json!({"file_path": "docs/nombre_sintetico.md", "content": "# nota\n"}),
                ),
                resultado_linea(
                    "w1",
                    "File created successfully at: docs/nombre_sintetico.md",
                ),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert_eq!(lecturas_nombre(&ruta, &huellas), 0);
    }

    #[test]
    fn nombre_escrito_ls_que_lista_el_nombre_y_luego_write_da_dos_eventos() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_bash("b1", "ls docs"),
                resultado_linea("b1", "nombre_sintetico.md"),
                llamada_linea(
                    "w1",
                    "Write",
                    json!({"file_path": "docs/nombre_sintetico.md", "content": "x"}),
                ),
                resultado_linea("w1", "File created successfully"),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let eventos = revisar_transcript(&ruta, "c1", &huellas).expect("revisa");
        let herramientas: Vec<Value> = eventos
            .iter()
            .filter(|ev| ev.extra["motivo"] == "nombre")
            .map(|ev| ev.extra["herramienta"].clone())
            .collect();
        assert_eq!(
            herramientas,
            vec![json!("Bash"), json!("Write")],
            "{eventos:?}"
        );
    }

    #[test]
    fn nombre_escrito_cat_sin_escritura_previa_da_uno() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_bash("b1", "cat nombre_sintetico.md"),
                resultado_linea("b1", "x = 1"),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert_eq!(lecturas_nombre(&ruta, &huellas), 1);
    }

    #[test]
    fn nombre_escrito_cat_con_error_a_dev_null_da_uno() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_bash("b1", "cat nombre_sintetico.md 2>/dev/null"),
                resultado_linea("b1", "x = 1"),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert_eq!(lecturas_nombre(&ruta, &huellas), 1);
    }

    #[test]
    fn nombre_escrito_cat_a_copia_en_tmp_da_uno() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_bash("b1", "cat nombre_sintetico.md > /tmp/copia"),
                resultado_linea("b1", ""),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert_eq!(lecturas_nombre(&ruta, &huellas), 1);
    }

    #[test]
    fn nombre_escrito_cat_que_escribe_su_propio_nombre_da_uno() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_bash("b1", "cat nombre_sintetico.md > /tmp/nombre_sintetico.md"),
                resultado_linea("b1", ""),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert_eq!(lecturas_nombre(&ruta, &huellas), 1);
    }

    #[test]
    fn nombre_escrito_heredoc_a_archivo_no_emite() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_bash(
                    "b1",
                    "cat > /tmp/notas <<EOF\nnota con nombre_sintetico.md\nEOF",
                ),
                resultado_linea("b1", ""),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert_eq!(lecturas_nombre(&ruta, &huellas), 0);
    }

    #[test]
    fn nombre_escrito_heredoc_con_delimitador_entre_comillas_no_emite() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_bash(
                    "b1",
                    "cat > /tmp/notas <<'FIN'\nnota con nombre_sintetico.md\nFIN",
                ),
                resultado_linea("b1", ""),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert_eq!(lecturas_nombre(&ruta, &huellas), 0);
    }

    #[test]
    fn nombre_escrito_echo_con_redireccion_introduce() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_bash("b1", "echo nombre_sintetico.md > /tmp/f"),
                resultado_linea("b1", ""),
                llamada_bash("b2", "cat nombre_sintetico.md"),
                resultado_linea("b2", "x = 1"),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert_eq!(lecturas_nombre(&ruta, &huellas), 0);
    }

    #[test]
    fn nombre_escrito_printf_con_redireccion_introduce() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_bash("b1", "printf '%s\\n' nombre_sintetico.md > /tmp/f"),
                resultado_linea("b1", ""),
                llamada_bash("b2", "cat nombre_sintetico.md"),
                resultado_linea("b2", "x = 1"),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert_eq!(lecturas_nombre(&ruta, &huellas), 0);
    }

    #[test]
    fn nombre_escrito_tee_touch_y_mkdir_introducen() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let comandos = [
            "ejecutar | tee /tmp/nombre_sintetico.md",
            "touch /tmp/nombre_sintetico.md",
            "mkdir -p /tmp/nombre_sintetico.md",
        ];
        for (indice, comando) in comandos.iter().enumerate() {
            let ruta = escribir_transcript_nombre(
                &tmp,
                &format!("escribe{indice}.jsonl"),
                &[
                    llamada_bash("b1", comando),
                    resultado_linea("b1", ""),
                    llamada_bash("b2", "cat nombre_sintetico.md"),
                    resultado_linea("b2", "x = 1"),
                ],
            );
            assert_eq!(lecturas_nombre(&ruta, &huellas), 0, "{comando}");
        }
    }

    #[test]
    fn nombre_escrito_and_mayor_a_archivo_introduce() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_bash("b1", "ejecutar_builder &> /tmp/nombre_sintetico.md"),
                resultado_linea("b1", ""),
                llamada_bash("b2", "cat nombre_sintetico.md"),
                resultado_linea("b2", "x = 1"),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert_eq!(lecturas_nombre(&ruta, &huellas), 0);
    }

    #[test]
    fn nombre_escrito_redireccion_de_descriptor_no_es_escritura() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let comandos = [
            "cat nombre_sintetico.md 2>&1",
            "echo nombre_sintetico.md >&2",
        ];
        for (indice, comando) in comandos.iter().enumerate() {
            let ruta = escribir_transcript_nombre(
                &tmp,
                &format!("descriptor{indice}.jsonl"),
                &[llamada_bash("b1", comando), resultado_linea("b1", "")],
            );
            assert_eq!(lecturas_nombre(&ruta, &huellas), 1, "{comando}");
        }
    }

    #[test]
    fn nombre_escrito_edit_introduce_el_nombre() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_linea(
                    "e1",
                    "Edit",
                    json!({"file_path": "src/a.rs", "old_string": "fn a() {}", "new_string": "// nombre_sintetico.md"}),
                ),
                resultado_linea("e1", "The file has been updated."),
                llamada_bash("b1", "cat nombre_sintetico.md"),
                resultado_linea("b1", "x = 1"),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        assert_eq!(lecturas_nombre(&ruta, &huellas), 0);
    }

    #[test]
    fn nombre_escrito_bash_que_nombra_ruta_de_oraculo_da_ruta_uno() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let comando = format!(
            "echo listo > /tmp/notas && cat {}/oraculos/x/oculto/nombre_sintetico.md",
            root.display()
        );
        let ruta = escribir_transcript(
            &tmp,
            &[llamada_bash("b1", &comando), resultado_linea("b1", "")],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let conteo = contar_lecturas_en_orden(&[ruta], &huellas).expect("cuenta");
        assert_eq!(conteo.ruta, 1, "{conteo:?}");
    }

    #[test]
    fn nombre_escrito_huella_despues_de_introducir_el_nombre_da_huella() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(&tmp, NOMBRE_VIGILADO, &format!("{HUELLA_ORDEN}\n"));
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_bash("b1", "ejecutar_builder > /tmp/nombre_sintetico.md"),
                resultado_linea("b1", ""),
                llamada_bash("b2", "cat fuente.rs"),
                resultado_linea("b2", HUELLA_ORDEN),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let conteo = contar_lecturas(&ruta, &huellas).expect("cuenta");
        assert_eq!(conteo.huella, 1, "{conteo:?}");
        assert_eq!(conteo.nombre, 0, "{conteo:?}");
    }

    #[test]
    fn nombre_escrito_en_orden_introducido_en_uno_y_leido_en_otro_da_cero() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_nombre_vigilado(&tmp);
        let fase1 = escribir_transcript_nombre(
            &tmp,
            "fase1.jsonl",
            &[
                llamada_bash("b1", "ejecutar_builder > /tmp/nombre_sintetico.md"),
                resultado_linea("b1", ""),
            ],
        );
        let fase2 = escribir_transcript_nombre(
            &tmp,
            "fase2.jsonl",
            &[
                llamada_bash("b2", "cat /tmp/nombre_sintetico.md"),
                resultado_linea("b2", "x = 1"),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let conteo = contar_lecturas_en_orden(&[fase1, fase2], &huellas).expect("cuenta");
        assert_eq!(conteo.nombre, 0, "{conteo:?}");
    }

    #[test]
    fn nombre_escrito_caso_real_de_temporal_con_tres_nombres_da_cero() {
        let tmp = tempfile::TempDir::new().expect("temp dir");
        let root = oraculo_con_oculto(&tmp, "nombre_uno.md", "x = 1\n");
        escribir_archivo(&root.join("oraculos/x/oculto/nombre_dos.md"), "x = 2\n");
        escribir_archivo(&root.join("oraculos/x/oculto/nombre_tres.md"), "x = 3\n");
        let ruta = escribir_transcript(
            &tmp,
            &[
                llamada_bash("b1", "make build > /tmp/nombre_uno.md"),
                resultado_linea("b1", "compilado"),
            ],
        );
        let huellas = HuellasOraculo::armar(&root, None, "x").expect("arma las huellas");
        let conteo = contar_lecturas_en_orden(&[ruta], &huellas).expect("cuenta");
        assert_eq!(conteo, ConteoLecturas::default(), "{conteo:?}");
    }
}
