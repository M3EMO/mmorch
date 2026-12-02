//! Proveedores: llamadas a DeepSeek y Anthropic con reintentos, breaker y un `Evento` por llamada.

pub mod anthropic;
pub mod deepseek;
mod sse;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::io::{FromRawFd, RawFd};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use thiserror::Error as ErrorDerive;

use crate::config::{Config, ConfigProveedores, Precio, root_home};
use crate::observe::{self, jsonl, uso};
use crate::tipos::{Eleccion, Evento, Proveedor, Rol, TipoEvento, Via};

/// Intentos totales por llamada: el primero más dos reintentos.
pub(crate) const INTENTOS_MAX: u32 = 3;
/// Fallas dentro de la ventana que abren el breaker.
const FALLAS_PARA_ABRIR: usize = 3;
const VENTANA_FALLAS: Duration = Duration::from_secs(60);
const ENFRIAMIENTO: Duration = Duration::from_secs(60);
const ARCHIVO_EVENTOS: &str = "eventos.jsonl";
const ARCHIVO_CONFIG: &str = "root.toml";
/// Plazo de inactividad por defecto: sin bytes durante este tiempo, la conexión se corta.
const INACTIVIDAD: Duration = Duration::from_secs(120);

/// Tope de tokens de salida de los dos jueces (ficha y Oracle).
/// 32 000: valor sin confirmar en la documentación oficial de DeepSeek (no publica el default; terceros reportan un máximo de salida de 384 K para deepseek-flash y deepseek-v4-pro). Es un techo, no un gasto.
pub const MAX_TOKENS_JUEZ: u32 = 32_000;

/// Lo que se le pide a un modelo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prompt {
    pub sistema: Option<String>,
    pub usuario: String,
    pub max_tokens: u32,
    /// Fase del flujo que hace la llamada. Va al `Evento`.
    pub fase: String,
    /// `true` si la llamada es el reintento del juez. Va al `Evento` como `extra.reintento_juez`.
    #[serde(default)]
    pub reintento_juez: bool,
}

/// Lo que devuelve un modelo, con su costo medido.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Respuesta {
    pub texto: String,
    pub in_tokens: u64,
    pub out_tokens: u64,
    pub cost_usd: f64,
    pub latency_s: f64,
    pub modelo: String,
    pub intentos: u32,
    /// `true` si el modelo se detuvo por el tope de salida. Es éxito con costo real.
    #[serde(default)]
    pub truncada: bool,
}

/// Lo que un juez recibe del modelo: el texto y si el tope de salida lo cortó.
#[derive(Debug, Clone, PartialEq)]
pub struct RespuestaJuez {
    pub texto: String,
    pub truncada: bool,
    /// Costo de la llamada en USD. Cero si el proveedor no lo informa.
    pub costo_usd: f64,
}

/// Causa de `sin_veredicto` cuando el modelo llegó al tope de salida. Nombra el tope pedido.
pub fn causa_tope_alcanzado(max_tokens: u32) -> String {
    format!("tope de salida alcanzado ({max_tokens} tokens)")
}

/// Errores de proveedores. Salen con código 3.
#[derive(Debug, ErrorDerive)]
pub enum ErrorProveedor {
    /// Falta la variable de entorno con la clave. Se nombra la variable, nunca su valor.
    #[error("falta la clave: define la variable {0}")]
    SinClave(String),
    #[error("{proveedor} respondió HTTP {estado}")]
    Http { estado: u16, proveedor: String },
    #[error("{proveedor} rechazó la clave: HTTP {estado}")]
    Auth { estado: u16, proveedor: String },
    #[error("{proveedor} rechazó el pedido: HTTP {estado}")]
    Pedido { estado: u16, proveedor: String },
    #[error("no se pudo registrar el evento: {causa}")]
    EventoNoRegistrado {
        respuesta: Box<Respuesta>,
        evento: Box<Evento>,
        causa: String,
    },
    /// El proveedor falló y, además, el evento de esa falla no se pudo escribir.
    /// El mensaje muestra primero el error original. Nunca lleva la clave.
    #[error("{original}; además no se pudo registrar el evento: {causa_registro}")]
    ErrorNoRegistrado {
        original: Box<ErrorProveedor>,
        causa_registro: String,
        evento: Box<Evento>,
    },
    #[error("error de red: {0}")]
    Red(String),
    /// Se agotó un plazo después de enviar el pedido. Puede haber costo; no se reintenta.
    #[error("tiempo agotado después de enviar el pedido: {0}")]
    Timeout(String),
    /// La conexión se cortó después de enviar el pedido. Puede haber costo; no se reintenta.
    #[error("conexión cortada después de enviar el pedido: {0}")]
    Cortada(String),
    #[error("breaker abierto para {0}")]
    BreakerAbierto(String),
    #[error("respuesta inesperada: {0}")]
    Respuesta(String),
    #[error("elección inválida: {0}")]
    Eleccion(String),
    #[error("{0}")]
    Config(String),
    /// Un tope impide la llamada antes de enviarla. El `Gate` ya quedó escrito, salvo que el
    /// gasto no se pudo leer. Sale con código 3.
    #[error("{0}")]
    Tope(String),
}

impl ErrorProveedor {
    /// Clase corta del error. Va a `extra.error` del `Evento`. Nunca lleva cuerpos ni cabeceras.
    fn clase(&self) -> String {
        let corta = match self {
            Self::Http { estado, .. } => return format!("http_{estado}"),
            Self::Auth { estado, .. } => return format!("auth_{estado}"),
            Self::Pedido { estado, .. } => return format!("pedido_{estado}"),
            Self::EventoNoRegistrado { .. } => "evento",
            Self::Red(_) => "red",
            Self::Timeout(_) => "timeout",
            Self::Cortada(_) => "red_cortada",
            Self::Respuesta(_) => "respuesta",
            Self::BreakerAbierto(_) => "breaker",
            Self::SinClave(_) => "sin_clave",
            Self::Eleccion(_) => "eleccion",
            Self::Config(_) => "config",
            Self::Tope(_) => "tope",
            Self::ErrorNoRegistrado { original, .. } => return original.clase(),
        };
        corta.into()
    }

    /// Errores que un reintento puede arreglar: fallas antes de enviar el pedido, 429 y 5xx. Son
    /// también las fallas del breaker: cuando llegan aquí, los reintentos ya se agotaron.
    fn es_transitorio(&self) -> bool {
        match self {
            Self::Red(_) => true,
            Self::Http { estado, .. } => *estado == 429 || (500..=599).contains(estado),
            _ => false,
        }
    }

    /// Fallas que el breaker cuenta: las transitorias y el timeout después de enviar.
    fn cuenta_para_breaker(&self) -> bool {
        self.es_transitorio() || matches!(self, Self::Timeout(_))
    }

    /// Fallas que cuestan el peor caso del intento: el proveedor pudo procesar el pedido. Son los
    /// 5xx, las fallas después de enviar y un 2xx que no se puede leer. Las de antes de enviar, el
    /// 429 y los otros 4xx cuestan cero.
    fn cobra_peor_caso(&self) -> bool {
        match self {
            Self::Http { estado, .. } => (500..=599).contains(estado),
            Self::Timeout(_) | Self::Cortada(_) | Self::Respuesta(_) => true,
            _ => false,
        }
    }
}

/// Clave de API. Su `Debug` no muestra el valor.
#[derive(Clone)]
pub struct Clave(String);

impl Clave {
    pub fn nueva(valor: impl Into<String>) -> Clave {
        Clave(valor.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Clave {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Clave(***)")
    }
}

/// Claves de cada proveedor. Nunca se guardan en archivos ni en eventos.
#[derive(Debug, Clone, Default)]
pub struct Claves {
    pub deepseek: Option<Clave>,
    pub anthropic: Option<Clave>,
}

impl Claves {
    /// Usa las claves del descriptor si `main` las cargó. Si no, lee `DEEPSEEK_API_KEY` y
    /// `ANTHROPIC_API_KEY` del entorno. Una variable vacía cuenta como ausente.
    pub fn del_entorno() -> Claves {
        del_entorno_o(CLAVES_DEL_DESCRIPTOR.get())
    }

    fn para(&self, proveedor: Proveedor) -> Option<&Clave> {
        match proveedor {
            Proveedor::Deepseek => self.deepseek.as_ref(),
            Proveedor::Anthropic => self.anthropic.as_ref(),
        }
    }
}

/// `true` si `proveedor` puede recibir una llamada en `ahora`: tiene clave y su breaker no está abierto.
/// Route la usa para decidir si el respaldo entra.
pub fn disponible(
    claves: &Claves,
    breaker: &Breaker,
    proveedor: Proveedor,
    ahora: Instant,
) -> bool {
    claves.para(proveedor).is_some() && breaker.permite(familia(proveedor), ahora)
}

/// Claves cargadas, o el entorno si no hay. Separada de `del_entorno` para testearla sin el `OnceLock`.
fn del_entorno_o(cargadas: Option<&Claves>) -> Claves {
    match cargadas {
        Some(claves) => claves.clone(),
        None => Claves {
            deepseek: leer_clave(variable(Proveedor::Deepseek)),
            anthropic: leer_clave(variable(Proveedor::Anthropic)),
        },
    }
}

fn leer_clave(nombre: &str) -> Option<Clave> {
    std::env::var(nombre)
        .ok()
        .filter(|valor| !valor.is_empty())
        .map(Clave)
}

/// Variable que nombra el descriptor de donde `main` lee las claves.
pub const VARIABLE_CLAVES_FD: &str = "ROOT_CLAVES_FD";

/// Claves leídas del descriptor. Se llena una sola vez, en `main`.
static CLAVES_DEL_DESCRIPTOR: OnceLock<Claves> = OnceLock::new();

/// Error al leer las claves del descriptor. Ningún mensaje muestra un valor ni una línea.
#[derive(Debug, ErrorDerive)]
pub enum ErrorClaves {
    #[error("ROOT_CLAVES_FD no nombra un descriptor abierto válido")]
    FdInvalido,
    #[error("no se puede leer el descriptor de claves: {0}")]
    Lectura(String),
    #[error("línea {numero} del descriptor de claves: {motivo}")]
    Linea { numero: usize, motivo: &'static str },
    #[error("las claves del descriptor ya se cargaron")]
    YaCargadas,
}

/// Lee `DEEPSEEK_API_KEY=<valor>` y `ANTHROPIC_API_KEY=<valor>` hasta EOF.
/// Un valor vacío cuenta como ausente. Otra clave, una línea sin `=` o una clave repetida dan error.
pub fn leer_claves(lector: impl Read) -> Result<Claves, ErrorClaves> {
    let mut claves = Claves::default();
    for (indice, linea) in BufReader::new(lector).split(b'\n').enumerate() {
        let numero = indice + 1;
        let bytes = linea.map_err(|e| ErrorClaves::Lectura(e.to_string()))?;
        let bytes = bytes.strip_suffix(b"\r").unwrap_or(&bytes);
        let texto = std::str::from_utf8(bytes).map_err(|_| ErrorClaves::Linea {
            numero,
            motivo: "no es texto UTF-8",
        })?;
        let (nombre, valor) = texto.split_once('=').ok_or(ErrorClaves::Linea {
            numero,
            motivo: "se espera CLAVE=valor",
        })?;
        let destino = match nombre {
            "DEEPSEEK_API_KEY" => &mut claves.deepseek,
            "ANTHROPIC_API_KEY" => &mut claves.anthropic,
            _ => {
                return Err(ErrorClaves::Linea {
                    numero,
                    motivo: "clave no reconocida",
                });
            }
        };
        if destino.is_some() {
            return Err(ErrorClaves::Linea {
                numero,
                motivo: "clave repetida",
            });
        }
        if !valor.is_empty() {
            *destino = Some(Clave(valor.to_string()));
        }
    }
    Ok(claves)
}

/// Lee `ROOT_CLAVES_FD` y las claves de ese descriptor. Va en `main`, antes de `Cli::parse` y de
/// crear hilos. Sin la variable, no hace nada. Quita la variable del entorno en cuanto la lee.
pub fn cargar_claves_de_fd_del_entorno() -> Result<(), ErrorClaves> {
    let Some(valor) = std::env::var_os(VARIABLE_CLAVES_FD) else {
        return Ok(());
    };
    // SAFETY: se llama desde `main` antes de crear hilos, así que nadie lee el entorno en paralelo.
    unsafe { std::env::remove_var(VARIABLE_CLAVES_FD) };
    let fd = valor
        .to_str()
        .and_then(|texto| texto.parse::<RawFd>().ok())
        .filter(|fd| *fd >= 0)
        .ok_or(ErrorClaves::FdInvalido)?;
    // Un descriptor cerrado no se puede tomar con `from_raw_fd`. /proc lo dice sin llamar a libc.
    std::fs::metadata(format!("/proc/self/fd/{fd}")).map_err(|_| ErrorClaves::FdInvalido)?;
    // SAFETY: r00t recibe el descriptor para uso exclusivo. Está abierto (chequeado arriba).
    // Al soltar `File`, dentro de `leer_claves`, el descriptor se cierra.
    let archivo = unsafe { File::from_raw_fd(fd) };
    let claves = leer_claves(archivo)?;
    CLAVES_DEL_DESCRIPTOR
        .set(claves)
        .map_err(|_| ErrorClaves::YaCargadas)
}

/// Variable de entorno que guarda la clave de cada proveedor.
fn variable(proveedor: Proveedor) -> &'static str {
    match proveedor {
        Proveedor::Deepseek => "DEEPSEEK_API_KEY",
        Proveedor::Anthropic => "ANTHROPIC_API_KEY",
    }
}

fn familia(proveedor: Proveedor) -> &'static str {
    match proveedor {
        Proveedor::Deepseek => "deepseek",
        Proveedor::Anthropic => "anthropic",
    }
}

/// Estado de una familia de proveedor. Las fallas guardan el instante en que ocurrieron.
#[derive(Debug, Default)]
struct EstadoBreaker {
    fallas: Vec<Instant>,
    abierto_hasta: Option<Instant>,
}

/// Breaker por familia: 3 fallas en 60 s lo abren 60 s desde la última falla.
#[derive(Debug, Default)]
pub struct Breaker {
    estados: Mutex<BTreeMap<String, EstadoBreaker>>,
}

impl Breaker {
    pub fn new() -> Breaker {
        Breaker::default()
    }

    fn con_estado<T>(&self, familia: &str, f: impl FnOnce(&mut EstadoBreaker) -> T) -> T {
        let mut mapa = self.estados.lock().unwrap_or_else(PoisonError::into_inner);
        f(mapa.entry(familia.to_string()).or_default())
    }

    /// `true` si la familia puede recibir una llamada en `ahora`.
    pub fn permite(&self, familia: &str, ahora: Instant) -> bool {
        self.con_estado(familia, |e| {
            e.abierto_hasta.is_none_or(|hasta| ahora >= hasta)
        })
    }

    /// Anota una falla. Con 3 dentro de 60 s, el breaker se abre hasta `ahora + 60 s`.
    pub fn registra_falla(&self, familia: &str, ahora: Instant) {
        self.con_estado(familia, |e| {
            e.fallas
                .retain(|t| ahora.saturating_duration_since(*t) < VENTANA_FALLAS);
            e.fallas.push(ahora);
            if e.fallas.len() >= FALLAS_PARA_ABRIR {
                e.abierto_hasta = Some(ahora + ENFRIAMIENTO);
            }
        });
    }

    /// Un éxito reinicia el contador y cierra el breaker.
    pub fn registra_exito(&self, familia: &str) {
        self.con_estado(familia, |e| *e = EstadoBreaker::default());
    }
}

/// Breaker del proceso. Lo usa `llamar`.
pub fn breaker_global() -> &'static Breaker {
    static BREAKER: OnceLock<Breaker> = OnceLock::new();
    BREAKER.get_or_init(Breaker::new)
}

/// Plazos de cada intento. `inactividad` corta una conexión sin bytes; `total` corta una respuesta
/// que nunca termina. Sin `total`, vale el timeout de la llamada (`timeout_s` o `timeout_juez_s`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plazos {
    pub inactividad: Duration,
    pub total: Option<Duration>,
}

impl Default for Plazos {
    fn default() -> Self {
        Plazos {
            inactividad: INACTIVIDAD,
            total: None,
        }
    }
}

/// Todo lo que `llamar_con` necesita. Los tests lo arman con un reloj y claves propios.
pub struct Contexto<'a> {
    pub cfg: &'a Config,
    /// Carpeta donde se escribe `eventos.jsonl`.
    pub home: &'a Path,
    pub breaker: &'a Breaker,
    pub claves: &'a Claves,
    pub reloj: &'a dyn Fn() -> Instant,
    /// Plazos de cada intento. `llamar` usa `Plazos::default()`.
    pub plazos: Plazos,
}

/// Pedido HTTP ya armado, sin enviar.
pub(crate) struct Peticion {
    pub url: String,
    pub cabeceras: Vec<(&'static str, String)>,
    pub cuerpo: String,
}

/// Lo que el proveedor dijo en un intento exitoso, antes de calcular el costo.
#[derive(Debug, PartialEq)]
pub(crate) struct Crudo {
    pub texto: String,
    pub in_tokens: u64,
    pub out_tokens: u64,
    /// `true` si el proveedor cortó la respuesta por el tope de salida.
    pub truncada: bool,
}

/// Mensaje de un evento de error del stream. Sin `message`, un texto genérico.
pub(crate) fn mensaje_de_error(error: &Value) -> String {
    error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("error en el stream")
        .to_string()
}

/// Campo entero de una respuesta JSON, por puntero. Ausente es `ErrorProveedor::Respuesta`.
pub(crate) fn entero_en(json: &Value, ruta: &str) -> Result<u64, ErrorProveedor> {
    json.pointer(ruta)
        .and_then(Value::as_u64)
        .ok_or_else(|| ErrorProveedor::Respuesta(format!("falta {ruta}")))
}

/// Llama al proveedor de `e` con la configuración de `root_home()/root.toml`. Chequea el tope.
pub fn llamar(e: &Eleccion, prompt: &Prompt, corrida: &str) -> Result<Respuesta, ErrorProveedor> {
    llamar_en(&root_home(), e, prompt, corrida)
}

/// Como `llamar`, con `root.toml` y `eventos.jsonl` de `home`. Todo `Gate` y evento de la llamada va a `home`.
pub fn llamar_en(
    home: &Path,
    e: &Eleccion,
    prompt: &Prompt,
    corrida: &str,
) -> Result<Respuesta, ErrorProveedor> {
    let cfg = Config::cargar(&home.join(ARCHIVO_CONFIG))
        .map_err(|err| ErrorProveedor::Config(err.to_string()))?;
    let claves = Claves::del_entorno();
    let reloj = Instant::now;
    let ctx = Contexto {
        cfg: &cfg,
        home,
        breaker: breaker_global(),
        claves: &claves,
        reloj: &reloj,
        plazos: Plazos::default(),
    };
    llamar_con(&ctx, e, prompt, corrida)
}

/// Una llamada en curso: lo que cada intento necesita y lo que lleva gastado. Cada intento que
/// llega a enviarse tiene su reserva, y el evento final de la llamada las cierra todas.
struct Llamada<'a> {
    proveedor: Proveedor,
    modelo: &'a str,
    prompt: &'a Prompt,
    corrida: &'a str,
    /// `true` si la elección pide razonamiento. Va al cuerpo de cada intento.
    razonamiento: bool,
    /// Corte por inactividad de cada intento: sin bytes durante este tiempo. Vale para todo proveedor.
    inactividad: Duration,
    /// Plazo total de cada intento, cuerpo incluido: el timeout de la llamada.
    total: Duration,
    precio: Precio,
    /// Peor caso de un intento: la entrada estimada y todo `max_tokens`, al precio del modelo.
    peor_caso: f64,
    /// Intentos que llegaron a reservarse, o sea, que se enviaron.
    intentos: u32,
    reservas: Vec<String>,
    /// Costo acumulado de los intentos: real si respondieron, peor caso si costaron sin respuesta.
    cost_usd: f64,
    /// `true` si algún intento cobró el peor caso.
    costo_estimado: bool,
}

/// Llamada con todas las dependencias explícitas. Registra un `Evento` por llamada.
/// Las elecciones inválidas fallan antes de llamar y no registran evento. Un modelo sin precio o
/// un tope que rechaza el primer intento no envían nada: no hay evento `Llamada`, solo un `Gate`.
pub fn llamar_con(
    ctx: &Contexto,
    e: &Eleccion,
    prompt: &Prompt,
    corrida: &str,
) -> Result<Respuesta, ErrorProveedor> {
    let (proveedor, modelo) = elegida(e)?;
    let precio = precio_de(ctx, modelo, corrida)?;
    let familia = familia(proveedor);
    let total = ctx
        .plazos
        .total
        .unwrap_or_else(|| Duration::from_secs(timeout_para(&ctx.cfg.proveedores, e.rol)));
    let mut llamada = Llamada {
        proveedor,
        modelo,
        prompt,
        corrida,
        razonamiento: e.razonamiento,
        inactividad: ctx.plazos.inactividad,
        total,
        peor_caso: costo_peor_caso(&precio, tokens_entrada_estimados(prompt), prompt.max_tokens),
        precio,
        intentos: 0,
        reservas: Vec::new(),
        cost_usd: 0.0,
        costo_estimado: false,
    };
    let inicio = Instant::now();
    let resultado = ejecutar(ctx, &mut llamada);
    let latency_s = inicio.elapsed().as_secs_f64();
    let mut ev = evento(corrida, prompt, e, familia, latency_s);
    match resultado {
        Ok(crudo) => {
            ctx.breaker.registra_exito(familia);
            llamada.cost_usd += costo_usd(&llamada.precio, crudo.in_tokens, crudo.out_tokens);
            ev.in_tokens = crudo.in_tokens;
            ev.out_tokens = crudo.out_tokens;
            if crudo.truncada {
                ev.extra.insert("truncada".into(), json!(true));
            }
            cerrar(&mut ev, &llamada);
            let respuesta = Respuesta {
                texto: crudo.texto,
                in_tokens: crudo.in_tokens,
                out_tokens: crudo.out_tokens,
                cost_usd: llamada.cost_usd,
                latency_s,
                modelo: modelo.to_string(),
                intentos: llamada.intentos,
                truncada: crudo.truncada,
            };
            match registra(ctx.home, &ev) {
                Ok(()) => Ok(respuesta),
                Err(causa) => Err(ErrorProveedor::EventoNoRegistrado {
                    respuesta: Box::new(respuesta),
                    evento: Box::new(ev),
                    causa: causa.to_string(),
                }),
            }
        }
        Err(err) => {
            if err.cuenta_para_breaker() {
                ctx.breaker.registra_falla(familia, (ctx.reloj)());
            }
            // Un tope que rechaza el primer intento no reservó nada: solo queda el `Gate`.
            if matches!(err, ErrorProveedor::Tope(_)) && llamada.reservas.is_empty() {
                return Err(err);
            }
            cerrar(&mut ev, &llamada);
            ev.extra.insert("error".into(), json!(err.clase()));
            match registra(ctx.home, &ev) {
                Ok(()) => Err(err),
                Err(causa) => Err(ErrorProveedor::ErrorNoRegistrado {
                    original: Box::new(err),
                    causa_registro: causa.to_string(),
                    evento: Box::new(ev),
                }),
            }
        }
    }
}

/// Completa el `Evento` de la llamada con sus intentos, las reservas que cierra y el costo.
fn cerrar(ev: &mut Evento, llamada: &Llamada) {
    ev.cost_usd = llamada.cost_usd;
    ev.extra.insert("intentos".into(), json!(llamada.intentos));
    ev.extra.insert("reservas".into(), json!(llamada.reservas));
    if llamada.costo_estimado {
        ev.extra.insert("costo_estimado".into(), json!(true));
    }
}

/// Precio del modelo. Sin precio no hay estimación: la llamada se rechaza antes de todo, con un
/// `Gate` y sin leer el gasto.
fn precio_de(ctx: &Contexto, modelo: &str, corrida: &str) -> Result<Precio, ErrorProveedor> {
    let Some(precio) = ctx.cfg.precios.get(modelo) else {
        let mensaje = format!(
            "sin precio en root.toml para {modelo}: no se puede estimar el costo, la llamada no se envía"
        );
        return Err(rechazo_tope(ctx, corrida, modelo, None, None, mensaje));
    };
    Ok(precio.clone())
}

/// Límite de gasto de una calibración. Un intento que se reserva en un hilo con este límite activo
/// no entra si el gasto desde `inicio` más su peor caso pasa `usd`. Lo comparten los hilos de los
/// casos, por eso va detrás de un `Arc`.
pub struct LimiteCalibracion {
    /// Tope en USD de la calibración.
    pub usd: f64,
    /// Inicio de la calibración (epoch en segundos). El gasto se cuenta desde aquí.
    pub inicio: f64,
    /// Primer rechazo del límite. Quien llama lo lee para detener la calibración.
    rechazo: Mutex<Option<RechazoLimite>>,
}

/// Lo que rechazó el límite: el gasto desde su inicio y la cota del intento que no entró.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RechazoLimite {
    pub gasto_usd: f64,
    pub cota_usd: f64,
}

impl LimiteCalibracion {
    pub fn nuevo(usd: f64, inicio: f64) -> Arc<Self> {
        Arc::new(LimiteCalibracion {
            usd,
            inicio,
            rechazo: Mutex::new(None),
        })
    }

    /// El primer rechazo del límite, si hubo alguno.
    pub fn rechazo(&self) -> Option<RechazoLimite> {
        *self.rechazo.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Anota el rechazo, salvo que ya haya uno anterior.
    pub(crate) fn anota(&self, rechazo: RechazoLimite) {
        let mut guarda = self.rechazo.lock().unwrap_or_else(PoisonError::into_inner);
        guarda.get_or_insert(rechazo);
    }
}

thread_local! {
    /// Límite de la calibración que corre en este hilo. Las reservas que escribe lo revisan.
    static LIMITE_ACTUAL: RefCell<Option<Arc<LimiteCalibracion>>> = const { RefCell::new(None) };
    /// `true` si una reserva de este hilo rechazó el límite desde que `con_limite` lo fijó.
    static RECHAZO_EN_HILO: Cell<bool> = const { Cell::new(false) };
}

/// Corre `f` con `limite` activo en este hilo. Al salir, también si `f` entra en pánico, vuelve el anterior.
/// Al entrar, borra el rechazo del hilo: `rechazo_en_este_hilo` mira solo lo que pasa dentro de `f`.
pub fn con_limite<R>(limite: &Arc<LimiteCalibracion>, f: impl FnOnce() -> R) -> R {
    /// Devuelve el límite anterior al salir del ámbito.
    struct Restaura(Option<Arc<LimiteCalibracion>>);
    impl Drop for Restaura {
        fn drop(&mut self) {
            let anterior = self.0.take();
            LIMITE_ACTUAL.with(|actual| *actual.borrow_mut() = anterior);
        }
    }
    RECHAZO_EN_HILO.with(|rechazo| rechazo.set(false));
    let anterior = LIMITE_ACTUAL.with(|actual| actual.replace(Some(Arc::clone(limite))));
    let _restaura = Restaura(anterior);
    f()
}

/// El límite que `con_limite` fijó en este hilo, si hay uno.
pub(crate) fn limite_actual() -> Option<Arc<LimiteCalibracion>> {
    LIMITE_ACTUAL.with(|actual| actual.borrow().clone())
}

/// `true` si una reserva de este hilo rechazó el límite desde que `con_limite` lo fijó. Así un caso
/// sabe si su propio juez quedó sin lugar, aunque otro hilo también haya rechazado.
pub fn rechazo_en_este_hilo() -> bool {
    RECHAZO_EN_HILO.with(Cell::get)
}

/// Decisión del chequeo de tope de un intento.
enum Decision {
    Reservada,
    Rechazada {
        margen: f64,
    },
    /// El límite de calibración no deja pasar el intento. `gasto` es el gasto desde su inicio.
    RechazadaPorLimite {
        gasto: f64,
        margen: f64,
        usd: f64,
    },
}

/// Chequeo de tope de un intento y su reserva, en un solo tramo con el lock de `eventos.jsonl`:
/// lee el gasto, compara el peor caso con el margen y, si entra, escribe la reserva. Si hay un
/// límite de calibración activo, lo revisa en el mismo tramo. Un rechazo registra un `Gate` y
/// devuelve `Tope`. Si el log no se puede leer ni escribir, también rechaza: sin gasto conocido no
/// hay margen que probar.
fn reservar(ctx: &Contexto, llamada: &mut Llamada) -> Result<(), ErrorProveedor> {
    let tope = ctx.cfg.balance.api.tope_usd;
    let offset = uso::offset_local();
    let bloque = ctx.cfg.balance.cupo.bloque_horas;
    let id = nueva_reserva_id(llamada.corrida);
    let ruta = ctx.home.join(ARCHIVO_EVENTOS);
    let limite = limite_actual();
    let decision = uso::con_eventos_bloqueados(&ruta, |eventos, log| {
        // El reloj se lee con el lock tomado: una reserva que otro proceso escribió mientras este
        // esperaba tiene un `ts` posterior, y `calcular_uso` ignora los eventos del futuro.
        let (ahora, _) = observe::ahora();
        let margen = tope - uso::calcular_uso(eventos, ahora, offset, bloque).api_mes_usd;
        if llamada.peor_caso > margen {
            return Ok(Decision::Rechazada { margen });
        }
        if let Some(limite) = &limite {
            let gasto = uso::gasto_api_desde(eventos, limite.inicio);
            if gasto + llamada.peor_caso > limite.usd {
                return Ok(Decision::RechazadaPorLimite {
                    gasto,
                    margen: limite.usd - gasto,
                    usd: limite.usd,
                });
            }
        }
        let linea =
            serde_json::to_string(&evento_reserva(llamada, &id)).map_err(io::Error::other)?;
        log.agregar(&linea, jsonl::UMBRAL_POR_DEFECTO)?;
        Ok(Decision::Reservada)
    })
    .map_err(|e| {
        ErrorProveedor::Tope(format!(
            "no se pudo leer o reservar el gasto de API: {e}; la llamada no se envía"
        ))
    })?;
    match decision {
        Decision::Reservada => {
            llamada.reservas.push(id);
            llamada.intentos += 1;
            Ok(())
        }
        Decision::Rechazada { margen } => {
            let estimado = llamada.peor_caso;
            let mensaje = format!(
                "llamada rechazada antes de enviarla: costo estimado {estimado:.6} USD, margen {margen:.6} USD del tope de API de {tope:.2} USD"
            );
            Err(rechazo_tope(
                ctx,
                llamada.corrida,
                llamada.modelo,
                Some(margen),
                Some(estimado),
                mensaje,
            ))
        }
        Decision::RechazadaPorLimite { gasto, margen, usd } => {
            let cota = llamada.peor_caso;
            if let Some(limite) = &limite {
                limite.anota(RechazoLimite {
                    gasto_usd: gasto,
                    cota_usd: cota,
                });
                RECHAZO_EN_HILO.with(|rechazo| rechazo.set(true));
            }
            let mensaje = format!(
                "llamada rechazada antes de enviarla: el intento siguiente cuesta como máximo {cota:.6} USD (cota) y la calibración tiene {margen:.6} USD de margen en su tope de {usd:.2} USD"
            );
            Err(rechazo_tope(
                ctx,
                llamada.corrida,
                llamada.modelo,
                Some(margen),
                Some(cota),
                mensaje,
            ))
        }
    }
}

/// Contador de reservas del proceso. Con el pid y el reloj, el id es único entre procesos.
static CONTADOR_RESERVAS: AtomicU64 = AtomicU64::new(0);

/// Id de una reserva: corrida, pid, nanosegundos y un contador del proceso.
fn nueva_reserva_id(corrida: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let n = CONTADOR_RESERVAS.fetch_add(1, Ordering::Relaxed);
    format!("{corrida}-{}-{nanos}-{n}", std::process::id())
}

thread_local! {
    /// Caso del Oracle que corre en este hilo. Las reservas que escribe lo llevan.
    static CASO_ACTUAL: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Corre `f` con `id` como caso de este hilo. Al salir, también si `f` entra en pánico, vuelve el anterior.
pub fn con_caso<R>(id: &str, f: impl FnOnce() -> R) -> R {
    /// Devuelve el caso anterior al salir del ámbito.
    struct Restaura(Option<String>);
    impl Drop for Restaura {
        fn drop(&mut self) {
            let anterior = self.0.take();
            CASO_ACTUAL.with(|caso| *caso.borrow_mut() = anterior);
        }
    }
    let anterior = CASO_ACTUAL.with(|caso| caso.replace(Some(id.to_string())));
    let _restaura = Restaura(anterior);
    f()
}

/// Id del caso que `con_caso` fijó en este hilo, si hay uno.
pub(crate) fn caso_actual() -> Option<String> {
    CASO_ACTUAL.with(|caso| caso.borrow().clone())
}

/// Evento `Reserva` de un intento. Su peor caso cuenta como gasto hasta que la llamada lo cierre.
/// Si hay un caso fijado con `con_caso`, lo lleva en `extra.caso`.
fn evento_reserva(llamada: &Llamada, id: &str) -> Evento {
    let mut ev = observe::evento_manual(llamada.corrida, TipoEvento::Reserva, None);
    ev.fase = llamada.prompt.fase.clone();
    ev.via = Some(Via::Api);
    ev.modelo = Some(llamada.modelo.into());
    ev.familia = Some(familia(llamada.proveedor).into());
    ev.cost_usd = llamada.peor_caso;
    ev.extra.insert("reserva".into(), json!(id));
    if let Some(caso) = caso_actual() {
        ev.extra.insert("caso".into(), json!(caso));
    }
    ev
}

/// Registra el `Gate` del rechazo y devuelve `Tope`. Si el registro falla, el mensaje lo dice.
fn rechazo_tope(
    ctx: &Contexto,
    corrida: &str,
    modelo: &str,
    margen: Option<f64>,
    estimado: Option<f64>,
    mensaje: String,
) -> ErrorProveedor {
    let extra = Map::from_iter([
        ("estimado".to_string(), json!(estimado)),
        ("margen".to_string(), json!(margen)),
        ("modelo".to_string(), json!(modelo)),
    ]);
    let gate = observe::evento_gate(corrida, "tope", extra);
    match registra(ctx.home, &gate) {
        Ok(()) => ErrorProveedor::Tope(mensaje),
        Err(causa) => ErrorProveedor::Tope(format!(
            "{mensaje}; además no se pudo registrar el Gate: {causa}"
        )),
    }
}

/// Tokens de entrada estimados de un pedido: sus bytes UTF-8, sistema y usuario. Un token nunca
/// ocupa menos de un byte, así que es una cota superior de los tokens reales.
pub fn tokens_entrada_estimados(prompt: &Prompt) -> u64 {
    let sistema = prompt.sistema.as_deref().map_or(0, str::len);
    (sistema + prompt.usuario.len()) as u64
}

/// Peor caso en USD de un pedido: toda la entrada estimada y todo el máximo de salida, al precio.
pub fn costo_peor_caso(precio: &Precio, in_est: u64, max_tokens: u32) -> f64 {
    costo_usd(precio, in_est, u64::from(max_tokens))
}

/// Proveedor y modelo de una elección que puede ejecutarse por API.
fn elegida(e: &Eleccion) -> Result<(Proveedor, &str), ErrorProveedor> {
    if e.via != Via::Api {
        return Err(ErrorProveedor::Eleccion(format!(
            "la vía es {:?}, no api",
            e.via
        )));
    }
    let proveedor = e
        .proveedor
        .ok_or_else(|| ErrorProveedor::Eleccion("falta el proveedor".into()))?;
    let modelo = e
        .modelo
        .as_deref()
        .ok_or_else(|| ErrorProveedor::Eleccion("falta el modelo".into()))?;
    Ok((proveedor, modelo))
}

/// Resultado del primer intento que responde o del último que falla. Sin clave o con breaker
/// abierto, no hay intento y no se reserva nada.
fn ejecutar(ctx: &Contexto, llamada: &mut Llamada) -> Result<Crudo, ErrorProveedor> {
    let Some(clave) = ctx.claves.para(llamada.proveedor) else {
        return Err(ErrorProveedor::SinClave(variable(llamada.proveedor).into()));
    };
    if !ctx
        .breaker
        .permite(familia(llamada.proveedor), (ctx.reloj)())
    {
        return Err(ErrorProveedor::BreakerAbierto(
            familia(llamada.proveedor).into(),
        ));
    }
    reintentar(ctx, clave, llamada)
}

/// Plazo de cada intento: `timeout_juez_s` para Verifica y Juzga, y `timeout_s` para los demás roles
/// y para una elección sin rol.
fn timeout_para(cfg: &ConfigProveedores, rol: Option<Rol>) -> u64 {
    match rol {
        Some(Rol::Verifica | Rol::Juzga) => cfg.timeout_juez_s,
        _ => cfg.timeout_s,
    }
}

/// Hasta `INTENTOS_MAX` intentos. Antes de cada uno, el chequeo de tope con su reserva: un reintento
/// que no entra en el margen no se envía. Espera la base y la duplica entre intentos transitorios.
fn reintentar(
    ctx: &Contexto,
    clave: &Clave,
    llamada: &mut Llamada,
) -> Result<Crudo, ErrorProveedor> {
    let agente = agente(llamada.inactividad, llamada.total);
    let mut espera = Duration::from_millis(ctx.cfg.proveedores.espera_base_ms);
    loop {
        reservar(ctx, llamada)?;
        let resultado = un_intento(&agente, ctx.cfg, clave, llamada);
        match resultado {
            Ok(crudo) => return Ok(crudo),
            Err(err) => {
                if err.cobra_peor_caso() {
                    llamada.cost_usd += llamada.peor_caso;
                    llamada.costo_estimado = true;
                }
                if !err.es_transitorio() || llamada.intentos >= INTENTOS_MAX {
                    return Err(err);
                }
                thread::sleep(espera);
                espera *= 2;
            }
        }
    }
}

/// Cliente HTTP. Un 4xx o 5xx llega como respuesta, no como error, para clasificar el estado.
/// `inactividad` corta cada lectura que se queda sin bytes; `total` corta el intento entero, cuerpo
/// incluido, así que un modelo que nunca termina no cuelga la llamada.
pub(crate) fn agente(inactividad: Duration, total: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_per_read(Some(inactividad))
        .timeout_global(Some(total))
        .build();
    ureq::Agent::new_with_config(config)
}

/// Un intento HTTP: envía el pedido en streaming y lee el cuerpo SSE con el acumulador del proveedor.
fn un_intento(
    agente: &ureq::Agent,
    cfg: &Config,
    clave: &Clave,
    llamada: &Llamada,
) -> Result<Crudo, ErrorProveedor> {
    let pet = match llamada.proveedor {
        Proveedor::Deepseek => deepseek::armar(
            &cfg.proveedores.deepseek_url,
            clave,
            llamada.modelo,
            llamada.prompt,
            llamada.razonamiento,
        ),
        Proveedor::Anthropic => anthropic::armar(
            &cfg.proveedores.anthropic_url,
            clave,
            llamada.modelo,
            llamada.prompt,
            llamada.razonamiento,
        ),
    };
    let mut pedido = agente.post(&pet.url);
    for (nombre, valor) in &pet.cabeceras {
        pedido = pedido.header(*nombre, valor.as_str());
    }
    let mut respuesta = pedido.send(pet.cuerpo.as_str()).map_err(error_al_enviar)?;
    let estado = respuesta.status().as_u16();
    if !(200..300).contains(&estado) {
        let proveedor = familia(llamada.proveedor).into();
        return Err(error_de_estado(estado, proveedor));
    }
    let mut cuerpo = respuesta.body_mut().as_reader();
    leer_stream(&mut cuerpo, llamada.proveedor)
}

/// Pasa el cuerpo por el parser SSE y por el acumulador del proveedor. Un error de lectura o de
/// evento corta la lectura: la llamada falla con su error.
fn leer_stream(cuerpo: &mut impl Read, proveedor: Proveedor) -> Result<Crudo, ErrorProveedor> {
    let mut parser = sse::Parser::default();
    let mut flujo = Flujo::para(proveedor);
    let mut buf = [0u8; 8192];
    loop {
        let n = match cuerpo.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(error_de_lectura(err)),
        };
        for evento in parser.alimentar(&buf[..n]) {
            flujo.consumir(&evento)?;
        }
    }
    flujo.cerrar()
}

/// Acumulador del stream de cada proveedor.
enum Flujo {
    Deepseek(deepseek::Acumulador),
    Anthropic(anthropic::Acumulador),
}

impl Flujo {
    fn para(proveedor: Proveedor) -> Flujo {
        match proveedor {
            Proveedor::Deepseek => Flujo::Deepseek(deepseek::Acumulador::default()),
            Proveedor::Anthropic => Flujo::Anthropic(anthropic::Acumulador::default()),
        }
    }

    fn consumir(&mut self, evento: &sse::EventoSse) -> Result<(), ErrorProveedor> {
        match self {
            Flujo::Deepseek(acumulador) => acumulador.consumir(&evento.datos),
            Flujo::Anthropic(acumulador) => {
                acumulador.consumir(evento.evento.as_deref(), &evento.datos)
            }
        }
    }

    fn cerrar(self) -> Result<Crudo, ErrorProveedor> {
        match self {
            Flujo::Deepseek(acumulador) => acumulador.cerrar(),
            Flujo::Anthropic(acumulador) => acumulador.cerrar(),
        }
    }
}

/// Falla leyendo el cuerpo, después de enviar. Un plazo agotado es `Timeout`; lo demás, `Cortada`.
fn error_de_lectura(err: io::Error) -> ErrorProveedor {
    if err.kind() == io::ErrorKind::TimedOut {
        return ErrorProveedor::Timeout(err.to_string());
    }
    match err.downcast::<ureq::Error>() {
        Ok(err) => error_despues_de_enviar(err),
        Err(err) => ErrorProveedor::Cortada(err.to_string()),
    }
}

/// Falla al enviar el pedido. La resolución, el timeout de conexión, la conexión rechazada o
/// fallida y el host no encontrado pasan antes de enviar: no cuestan y se reintentan. Lo demás
/// puede haber costado: se trata como falla después de enviar.
pub(crate) fn error_al_enviar(err: ureq::Error) -> ErrorProveedor {
    let antes_de_enviar = match &err {
        ureq::Error::Timeout(plazo) => {
            matches!(plazo, ureq::Timeout::Resolve | ureq::Timeout::Connect)
        }
        ureq::Error::ConnectionFailed | ureq::Error::HostNotFound => true,
        ureq::Error::Io(e) => e.kind() == io::ErrorKind::ConnectionRefused,
        _ => false,
    };
    if antes_de_enviar {
        ErrorProveedor::Red(err.to_string())
    } else {
        error_despues_de_enviar(err)
    }
}

/// Falla después de enviar el pedido. Un plazo agotado es `Timeout`; lo demás, `Cortada`.
fn error_despues_de_enviar(err: ureq::Error) -> ErrorProveedor {
    if matches!(err, ureq::Error::Timeout(_)) {
        ErrorProveedor::Timeout(err.to_string())
    } else {
        ErrorProveedor::Cortada(err.to_string())
    }
}

/// 401 y 403 son `Auth`. Los otros 4xx salvo 429 son `Pedido`. 429, 5xx y lo demás son `Http`.
pub(crate) fn error_de_estado(estado: u16, proveedor: String) -> ErrorProveedor {
    match estado {
        401 | 403 => ErrorProveedor::Auth { estado, proveedor },
        400..=499 if estado != 429 => ErrorProveedor::Pedido { estado, proveedor },
        _ => ErrorProveedor::Http { estado, proveedor },
    }
}

/// Costo en USD de unos tokens de entrada y salida. Si la entrada pasa el umbral del tramo alto,
/// el pedido entero cuesta al precio alto.
fn costo_usd(precio: &Precio, in_tokens: u64, out_tokens: u64) -> f64 {
    let (entrada, salida) = precio.tarifa_para(in_tokens);
    in_tokens as f64 * entrada / 1e6 + out_tokens as f64 * salida / 1e6
}

/// Evento de la llamada, sin tokens, costo ni intentos. Quien llama completa esos campos.
fn evento(corrida: &str, prompt: &Prompt, e: &Eleccion, familia: &str, latency_s: f64) -> Evento {
    let mut ev = observe::evento_manual(corrida, TipoEvento::Llamada, None);
    ev.fase = prompt.fase.clone();
    ev.via = Some(Via::Api);
    ev.modelo = e.modelo.clone();
    ev.familia = Some(familia.into());
    ev.latency_s = latency_s;
    ev.extra
        .insert("razonamiento".into(), json!(e.razonamiento));
    // Solo el reintento del juez lleva la marca. La primera llamada no tiene la clave.
    if prompt.reintento_juez {
        ev.extra.insert("reintento_juez".into(), json!(true));
    }
    ev
}

fn registra(home: &Path, ev: &Evento) -> std::io::Result<()> {
    observe::registrar_en(&home.join(ARCHIVO_EVENTOS), ev)
}

/// Contrato de `r00t llama`. Éxito: la respuesta en `out` y 0.
/// Evento no registrado: la respuesta en `out`, la línea JSON del evento en `err` y 3.
/// Error del proveedor con evento no registrado: su mensaje y la línea JSON del evento en `err`, y 3.
/// Otro error: su mensaje en `err` y 3. Ningún mensaje lleva la clave.
pub fn imprimir_para_cli(
    res: Result<Respuesta, ErrorProveedor>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    match res {
        Ok(respuesta) => {
            escribe_linea(out, &respuesta);
            0
        }
        Err(ErrorProveedor::EventoNoRegistrado {
            respuesta, evento, ..
        }) => {
            escribe_linea(out, &respuesta);
            escribe_linea(err, &evento);
            3
        }
        Err(otro) => {
            let _ = writeln!(err, "{otro}");
            if let ErrorProveedor::ErrorNoRegistrado { evento, .. } = &otro {
                escribe_linea(err, &**evento);
            }
            3
        }
    }
}

/// Escribe una línea JSON. Los tipos de `Respuesta` y `Evento` no fallan al serializarse.
fn escribe_linea<T: Serialize>(dest: &mut dyn Write, valor: &T) {
    if let Ok(linea) = serde_json::to_string(valor) {
        let _ = writeln!(dest, "{linea}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: Duration = Duration::from_secs(60);

    #[test]
    fn proveedores_breaker_dos_fallas_no_abren() {
        let b = Breaker::new();
        let t0 = Instant::now();
        b.registra_falla("deepseek", t0);
        b.registra_falla("deepseek", t0 + Duration::from_secs(1));
        assert!(b.permite("deepseek", t0 + Duration::from_secs(2)));
    }

    #[test]
    fn proveedores_breaker_tres_fallas_en_ventana_abren_y_vencen_a_los_60_s() {
        let b = Breaker::new();
        let t0 = Instant::now();
        b.registra_falla("deepseek", t0);
        b.registra_falla("deepseek", t0 + Duration::from_secs(10));
        b.registra_falla("deepseek", t0 + Duration::from_secs(20));
        assert!(!b.permite("deepseek", t0 + Duration::from_secs(30)));
        // Cuenta desde la última falla (t0 + 20 s), no desde la primera.
        let justo_antes = t0 + Duration::from_secs(20) + MIN - Duration::from_millis(1);
        assert!(!b.permite("deepseek", justo_antes));
        assert!(b.permite("deepseek", t0 + Duration::from_secs(20) + MIN));
    }

    #[test]
    fn proveedores_breaker_fallas_fuera_de_la_ventana_no_suman() {
        let b = Breaker::new();
        let t0 = Instant::now();
        b.registra_falla("deepseek", t0);
        b.registra_falla("deepseek", t0 + Duration::from_secs(30));
        b.registra_falla("deepseek", t0 + Duration::from_secs(61));
        // La primera cayó fuera de los 60 s de la tercera: solo hay dos en ventana.
        assert!(b.permite("deepseek", t0 + Duration::from_secs(62)));
    }

    #[test]
    fn proveedores_breaker_es_por_familia() {
        let b = Breaker::new();
        let t0 = Instant::now();
        for _ in 0..3 {
            b.registra_falla("deepseek", t0);
        }
        assert!(!b.permite("deepseek", t0));
        assert!(b.permite("anthropic", t0));
    }

    #[test]
    fn proveedores_breaker_exito_reinicia_el_contador() {
        let b = Breaker::new();
        let t0 = Instant::now();
        b.registra_falla("anthropic", t0);
        b.registra_falla("anthropic", t0);
        b.registra_exito("anthropic");
        b.registra_falla("anthropic", t0);
        assert!(b.permite("anthropic", t0));
    }

    fn haiku_con_tramo() -> Precio {
        Precio {
            usd_entrada: 0.10,
            usd_salida: 0.50,
            umbral_entrada: Some(100_000),
            usd_entrada_alto: Some(0.50),
            usd_salida_alto: Some(2.50),
        }
    }

    #[test]
    fn proveedores_costo_sobre_el_umbral_cobra_todo_al_precio_alto() {
        let costo = costo_usd(&haiku_con_tramo(), 150_000, 1_000);
        let esperado = (150_000.0 * 0.50 + 1_000.0 * 2.50) / 1e6;
        assert!((costo - esperado).abs() < 1e-12, "{costo}");
    }

    #[test]
    fn proveedores_costo_en_el_umbral_o_debajo_usa_el_precio_normal() {
        for in_tokens in [1_000, 100_000] {
            let costo = costo_usd(&haiku_con_tramo(), in_tokens, 1_000);
            let esperado = (in_tokens as f64 * 0.10 + 1_000.0 * 0.50) / 1e6;
            assert!((costo - esperado).abs() < 1e-12, "{in_tokens}: {costo}");
        }
    }

    #[test]
    fn proveedores_peor_caso_usa_el_tramo_alto_si_la_estimacion_pasa_el_umbral() {
        let alto = costo_peor_caso(&haiku_con_tramo(), 150_000, 1_000);
        assert!((alto - (150_000.0 * 0.50 + 1_000.0 * 2.50) / 1e6).abs() < 1e-12);
        let bajo = costo_peor_caso(&haiku_con_tramo(), 1_000, 1_000);
        assert!((bajo - (1_000.0 * 0.10 + 1_000.0 * 0.50) / 1e6).abs() < 1e-12);
    }

    #[test]
    fn proveedores_clave_debug_no_muestra_el_valor() {
        let clave = Clave::nueva("sk-test-SECRETO-123");
        assert!(!format!("{clave:?}").contains("SECRETO"));
        let claves = Claves {
            deepseek: Some(clave),
            anthropic: None,
        };
        assert!(!format!("{claves:?}").contains("SECRETO"));
    }

    #[test]
    fn proveedores_timeout_de_verifica_y_juzga_es_el_de_juez() {
        let cfg = ConfigProveedores {
            timeout_s: 120,
            timeout_juez_s: 1200,
            ..ConfigProveedores::default()
        };
        assert_eq!(timeout_para(&cfg, Some(Rol::Verifica)), 1200);
        assert_eq!(timeout_para(&cfg, Some(Rol::Juzga)), 1200);
    }

    #[test]
    fn proveedores_timeout_de_delega_planifica_y_sin_rol_es_timeout_s() {
        let cfg = ConfigProveedores {
            timeout_s: 120,
            timeout_juez_s: 1200,
            ..ConfigProveedores::default()
        };
        for rol in [
            None,
            Some(Rol::Delega),
            Some(Rol::Planifica),
            Some(Rol::Construye),
        ] {
            assert_eq!(timeout_para(&cfg, rol), 120, "rol {rol:?}");
        }
    }

    /// Corre `reservar` de una llamada de prueba en `home` y devuelve las reservas del log.
    fn reservar_en(home: &Path) -> Vec<Evento> {
        let cfg = Config::default();
        let breaker = Breaker::new();
        let claves = Claves {
            deepseek: None,
            anthropic: None,
        };
        let reloj = Instant::now;
        let ctx = Contexto {
            cfg: &cfg,
            home,
            breaker: &breaker,
            claves: &claves,
            reloj: &reloj,
            plazos: Plazos::default(),
        };
        let prompt = Prompt {
            sistema: None,
            usuario: "hola".into(),
            max_tokens: 8,
            fase: "fase-prueba".into(),
            reintento_juez: false,
        };
        let mut llamada = Llamada {
            proveedor: Proveedor::Deepseek,
            modelo: "deepseek-chat",
            prompt: &prompt,
            corrida: "c-caso",
            razonamiento: false,
            inactividad: INACTIVIDAD,
            total: Duration::from_secs(60),
            precio: Precio {
                usd_entrada: 1.0,
                usd_salida: 2.0,
                umbral_entrada: None,
                usd_entrada_alto: None,
                usd_salida_alto: None,
            },
            peor_caso: 0.01,
            intentos: 0,
            reservas: Vec::new(),
            cost_usd: 0.0,
            costo_estimado: false,
        };
        reservar(&ctx, &mut llamada).expect("la reserva entra");
        uso::leer_eventos(&home.join(ARCHIVO_EVENTOS))
            .expect("lee el log")
            .into_iter()
            .filter(|ev| ev.tipo == TipoEvento::Reserva)
            .collect()
    }

    #[test]
    fn proveedores_reserva_lleva_el_caso_si_corre_dentro_de_con_caso() {
        let home = tempfile::tempdir().expect("home");
        let reservas = con_caso("calibra-1-2-3", || reservar_en(home.path()));
        assert_eq!(reservas.len(), 1);
        assert_eq!(reservas[0].extra["caso"], "calibra-1-2-3");
    }

    #[test]
    fn proveedores_reserva_sin_con_caso_no_lleva_la_clave() {
        let home = tempfile::tempdir().expect("home");
        let reservas = reservar_en(home.path());
        assert_eq!(reservas.len(), 1);
        assert!(!reservas[0].extra.contains_key("caso"));
    }

    #[test]
    fn proveedores_con_caso_anidado_restaura_el_valor_anterior() {
        assert_eq!(caso_actual(), None);
        con_caso("a", || {
            con_caso("b", || assert_eq!(caso_actual().as_deref(), Some("b")));
            assert_eq!(caso_actual().as_deref(), Some("a"));
        });
        assert_eq!(caso_actual(), None);
    }

    #[test]
    fn proveedores_con_caso_tras_panic_restaura_el_valor_anterior() {
        con_caso("externo", || {
            let panico = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                con_caso("interno", || panic!("falla a propósito"));
            }));
            assert!(panico.is_err());
            assert_eq!(caso_actual().as_deref(), Some("externo"));
        });
        assert_eq!(caso_actual(), None);
    }

    // ---- Límite de calibración por intento ----

    const MODELO_LIMITE: &str = "modelo-limite";

    /// Precio de prueba: 1,74 USD por millón de entrada y 3,48 de salida.
    fn precio_de_limite() -> Precio {
        Precio {
            usd_entrada: 1.74,
            usd_salida: 3.48,
            umbral_entrada: None,
            usd_entrada_alto: None,
            usd_salida_alto: None,
        }
    }

    /// Prompt de `bytes` de usuario y 32 000 tokens de salida. Su cota es 0,285 USD con el precio de prueba.
    fn prompt_de_limite(bytes: usize) -> Prompt {
        Prompt {
            sistema: None,
            usuario: "a".repeat(bytes),
            max_tokens: 32_000,
            fase: "fase-limite".into(),
            reintento_juez: false,
        }
    }

    /// Llamada de prueba con el peor caso de un intento de `prompt`, como lo arma `llamar_con`.
    fn llamada_de_limite(prompt: &Prompt) -> Llamada<'_> {
        let precio = precio_de_limite();
        Llamada {
            proveedor: Proveedor::Deepseek,
            modelo: MODELO_LIMITE,
            prompt,
            corrida: "c-limite",
            razonamiento: true,
            inactividad: INACTIVIDAD,
            total: Duration::from_secs(60),
            peor_caso: costo_peor_caso(
                &precio,
                tokens_entrada_estimados(prompt),
                prompt.max_tokens,
            ),
            precio,
            intentos: 0,
            reservas: Vec::new(),
            cost_usd: 0.0,
            costo_estimado: false,
        }
    }

    /// Corre `reservar` de `llamada` en `home`, con `limite` activo en este hilo si lo hay.
    fn reservar_opcional(
        home: &Path,
        llamada: &mut Llamada,
        limite: Option<&Arc<LimiteCalibracion>>,
    ) -> Result<(), ErrorProveedor> {
        let cfg = Config::default();
        let breaker = Breaker::new();
        let claves = Claves {
            deepseek: None,
            anthropic: None,
        };
        let reloj = Instant::now;
        let ctx = Contexto {
            cfg: &cfg,
            home,
            breaker: &breaker,
            claves: &claves,
            reloj: &reloj,
            plazos: Plazos::default(),
        };
        match limite {
            Some(limite) => con_limite(limite, || reservar(&ctx, llamada)),
            None => reservar(&ctx, llamada),
        }
    }

    /// Cierra la reserva `id` con un evento `Llamada` de `costo` USD, como lo hace `cerrar`.
    fn cerrar_reserva(home: &Path, id: &str, costo: f64) {
        let mut ev = observe::evento_manual("c-limite", TipoEvento::Llamada, None);
        ev.via = Some(Via::Api);
        ev.modelo = Some(MODELO_LIMITE.into());
        ev.cost_usd = costo;
        ev.extra.insert("reservas".into(), json!([id]));
        observe::registrar_en(&home.join(ARCHIVO_EVENTOS), &ev).expect("cierra la reserva");
    }

    #[test]
    fn proveedores_limite_rechaza_el_intento_que_con_el_costo_real_pasa_el_limite() {
        let home = tempfile::tempdir().expect("home");
        let prompt = prompt_de_limite(100_000);
        let limite = LimiteCalibracion::nuevo(0.30, 0.0);
        let mut primera = llamada_de_limite(&prompt);
        reservar_opcional(home.path(), &mut primera, Some(&limite))
            .expect("el primer intento entra");
        assert_eq!(primera.reservas.len(), 1);
        cerrar_reserva(home.path(), &primera.reservas[0], 0.07);
        let mut segunda = llamada_de_limite(&prompt);
        let error = reservar_opcional(home.path(), &mut segunda, Some(&limite))
            .expect_err("0,07 más 0,285 pasa 0,30");
        assert!(matches!(error, ErrorProveedor::Tope(_)), "{error:?}");
        let rechazo = limite.rechazo().expect("el límite anota el rechazo");
        assert!((rechazo.gasto_usd - 0.07).abs() < 1e-9, "{rechazo:?}");
        assert!((rechazo.cota_usd - 0.285_36).abs() < 1e-6, "{rechazo:?}");
        assert!(segunda.reservas.is_empty());
    }

    #[test]
    fn proveedores_limite_dos_hilos_con_lugar_para_uno_salen_uno_solo() {
        let home = tempfile::tempdir().expect("home");
        let prompt = prompt_de_limite(100_000);
        let cota = costo_peor_caso(&precio_de_limite(), 100_000, 32_000);
        // Lugar para una cota y media: la segunda reserva no entra.
        let limite = LimiteCalibracion::nuevo(1.5 * cota, 0.0);
        let resultados: Vec<Result<(), ErrorProveedor>> = std::thread::scope(|s| {
            let hilos: Vec<_> = (0..2)
                .map(|_| {
                    s.spawn(|| {
                        let mut llamada = llamada_de_limite(&prompt);
                        reservar_opcional(home.path(), &mut llamada, Some(&limite))
                    })
                })
                .collect();
            hilos
                .into_iter()
                .map(|h| h.join().expect("el hilo no entra en pánico"))
                .collect()
        });
        let salen = resultados.iter().filter(|r| r.is_ok()).count();
        assert_eq!(salen, 1, "{resultados:?}");
        assert!(
            resultados
                .iter()
                .any(|r| matches!(r, Err(ErrorProveedor::Tope(_)))),
            "{resultados:?}"
        );
    }

    #[test]
    fn proveedores_limite_el_reintento_del_juez_pasa_por_el_mismo_control() {
        let home = tempfile::tempdir().expect("home");
        let mut prompt = prompt_de_limite(100_000);
        prompt.reintento_juez = true;
        // Lugar para un intento. El segundo `reservar` de la misma llamada suma la reserva abierta.
        let limite = LimiteCalibracion::nuevo(0.40, 0.0);
        let mut llamada = llamada_de_limite(&prompt);
        reservar_opcional(home.path(), &mut llamada, Some(&limite))
            .expect("el primer intento entra");
        let error = reservar_opcional(home.path(), &mut llamada, Some(&limite))
            .expect_err("el reintento no entra: 0,285 más 0,285 pasa 0,40");
        assert!(matches!(error, ErrorProveedor::Tope(_)), "{error:?}");
        assert_eq!(llamada.reservas.len(), 1);
    }

    #[test]
    fn proveedores_limite_el_costo_real_libera_el_lugar_que_sobra() {
        let home = tempfile::tempdir().expect("home");
        let prompt = prompt_de_limite(100_000);
        // Sin cerrar, dos cotas (0,57) no entran en 0,50. Cerrada con 0,07, la segunda sí entra.
        let limite = LimiteCalibracion::nuevo(0.50, 0.0);
        let mut primera = llamada_de_limite(&prompt);
        reservar_opcional(home.path(), &mut primera, Some(&limite))
            .expect("el primer intento entra");
        cerrar_reserva(home.path(), &primera.reservas[0], 0.07);
        let mut segunda = llamada_de_limite(&prompt);
        reservar_opcional(home.path(), &mut segunda, Some(&limite))
            .expect("0,07 más 0,285 cabe en 0,50");
        assert!(limite.rechazo().is_none());
    }

    #[test]
    fn proveedores_sin_limite_reservar_no_mira_la_calibracion() {
        let home = tempfile::tempdir().expect("home");
        let prompt = prompt_de_limite(100_000);
        // Sin límite activo, solo cuenta el tope mensual de 100 USD: dos cotas de 0,285 entran.
        let mut llamada = llamada_de_limite(&prompt);
        reservar_opcional(home.path(), &mut llamada, None).expect("primer intento");
        reservar_opcional(home.path(), &mut llamada, None).expect("segundo intento");
        assert_eq!(llamada.reservas.len(), 2);
    }

    #[test]
    fn proveedores_con_limite_tras_panic_restaura_el_anterior() {
        assert!(limite_actual().is_none());
        let limite = LimiteCalibracion::nuevo(1.0, 0.0);
        let panico = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            con_limite(&limite, || panic!("falla a propósito"));
        }));
        assert!(panico.is_err());
        assert!(limite_actual().is_none());
    }

    #[test]
    fn proveedores_claves_fd_lee_deepseek() {
        let claves = leer_claves("DEEPSEEK_API_KEY=sk-1\n".as_bytes()).expect("lee");
        assert_eq!(claves.deepseek.as_ref().map(Clave::as_str), Some("sk-1"));
        assert!(claves.anthropic.is_none());
    }

    #[test]
    fn proveedores_claves_fd_lee_las_dos_claves() {
        let texto = "DEEPSEEK_API_KEY=sk-a\nANTHROPIC_API_KEY=sk-b=c\n";
        let claves = leer_claves(texto.as_bytes()).expect("lee");
        assert_eq!(claves.deepseek.as_ref().map(Clave::as_str), Some("sk-a"));
        assert_eq!(claves.anthropic.as_ref().map(Clave::as_str), Some("sk-b=c"));
    }

    #[test]
    fn proveedores_claves_fd_otra_clave_no_muestra_el_valor() {
        let error = leer_claves("OTRA=valorsecreto99\n".as_bytes()).expect_err("otra clave");
        assert!(!format!("{error}").contains("valorsecreto99"), "{error}");
        assert!(
            !format!("{error:?}").contains("valorsecreto99"),
            "{error:?}"
        );
    }

    #[test]
    fn proveedores_claves_fd_linea_sin_igual_no_muestra_el_valor() {
        let error = leer_claves("sk-secreto-sin-igual\n".as_bytes()).expect_err("sin igual");
        assert!(!format!("{error}").contains("sk-secreto"), "{error}");
        assert!(!format!("{error:?}").contains("sk-secreto"), "{error:?}");
    }

    #[test]
    fn proveedores_claves_fd_clave_repetida_es_error() {
        let texto = "DEEPSEEK_API_KEY=sk-a\nDEEPSEEK_API_KEY=sk-b\n";
        let error = leer_claves(texto.as_bytes()).expect_err("repetida");
        let texto_error = format!("{error:?}");
        assert!(!texto_error.contains("sk-a") && !texto_error.contains("sk-b"));
    }

    #[test]
    fn proveedores_claves_fd_del_entorno_o_usa_las_cargadas() {
        let cargadas = Claves {
            deepseek: Some(Clave::nueva("sk-desc")),
            anthropic: None,
        };
        let claves = del_entorno_o(Some(&cargadas));
        assert_eq!(claves.deepseek.as_ref().map(Clave::as_str), Some("sk-desc"));
        assert!(claves.anthropic.is_none());
    }
}
