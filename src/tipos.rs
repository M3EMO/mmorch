//! Tipos compartidos de Root. Sus formas JSON forman parte de la interfaz fija.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::oracle::juez::ExtractoGuardado;

/// Versión del formato de las líneas JSONL y de los objetos persistidos.
pub const VERSION: u32 = 1;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Rol {
    Planifica,
    Organiza,
    Construye,
    Verifica,
    Juzga,
    Delega,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Proveedor {
    Anthropic,
    Deepseek,
}

/// `Oraculo` significa no llamar a ningún modelo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    Cupo,
    Api,
    Oraculo,
    /// Sesión de Claude en la nube. Route nunca la elige; solo `observe::uso` la cuenta.
    Nube,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Dimension {
    Funciona,
    Seguridad,
    Eficiencia,
    Estructura,
    Arquitectura,
    Diseno,
    Completitud,
    Entrega,
    Pruebas,
}

/// Las nueve dimensiones, en el orden de `Dimension`.
pub const TODAS_LAS_DIMENSIONES: [Dimension; 9] = [
    Dimension::Funciona,
    Dimension::Seguridad,
    Dimension::Eficiencia,
    Dimension::Estructura,
    Dimension::Arquitectura,
    Dimension::Diseno,
    Dimension::Completitud,
    Dimension::Entrega,
    Dimension::Pruebas,
];

impl Dimension {
    /// Clave de `root.toml` y de los JSON: el nombre en snake_case, como lo escribe serde.
    pub fn clave(self) -> &'static str {
        match self {
            Dimension::Funciona => "funciona",
            Dimension::Seguridad => "seguridad",
            Dimension::Eficiencia => "eficiencia",
            Dimension::Estructura => "estructura",
            Dimension::Arquitectura => "arquitectura",
            Dimension::Diseno => "diseno",
            Dimension::Completitud => "completitud",
            Dimension::Entrega => "entrega",
            Dimension::Pruebas => "pruebas",
        }
    }

    /// Dimensión de una clave de `root.toml`. `None` si la clave no existe.
    pub fn desde_clave(clave: &str) -> Option<Dimension> {
        TODAS_LAS_DIMENSIONES
            .into_iter()
            .find(|d| d.clave() == clave)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Estado {
    Verde,
    Rojo,
    SinVeredicto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Cumplimiento {
    Cumplido,
    Parcial,
    Ausente,
    SinVeredicto,
    Pendiente,
}

/// Test que falla por el entorno y no se cobra al producto. Figura en el informe con su motivo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pendiente {
    /// Id del test con forma `archivo::nombre`.
    pub test: String,
    pub motivo: String,
    /// Resultado importado de Colab: "pasa", "falla", "omite" o "inestable". Ausente si no se importó.
    #[serde(default)]
    pub colab: Option<String>,
    /// Tasa de aprobación si Colab dejó el test inestable entre repeticiones. Ausente en un test estable.
    #[serde(default)]
    pub tasa: Option<TasaTest>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Listo,
    NoListo,
    Bloqueado,
    /// Una dimensión que bloquea no tiene veredicto: no hay "listo" ni "no listo" que decir (decisión 48).
    SinDecision,
}

/// Quién produjo un hallazgo: una sonda determinista, un juez con modelo, o el revisor de código
/// con modelo. Un veredicto escrito antes de `Revisor` (solo `Sonda` y `Juez`) sigue leyéndose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum Fuente {
    Sonda(String),
    Juez { modelo: String },
    Revisor { modelo: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pedido {
    pub rol: Rol,
    pub tipo: String,
    pub checkeable: bool,
    pub tokens_estimados: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Eleccion {
    pub via: Via,
    pub proveedor: Option<Proveedor>,
    pub modelo: Option<String>,
    pub razonamiento: bool,
    pub motivo: String,
    /// Rol del pedido. `route` lo llena siempre; un juez armado a mano lo pone en `Juzga`.
    #[serde(default)]
    pub rol: Option<Rol>,
}

/// Gasto medido en USD equivalentes de lista. Lo arma `observe::uso`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Uso {
    /// Gasto de cupo del bloque vigente.
    pub cupo_bloque_usd: f64,
    /// Epoch en segundos del primer evento del bloque vigente. `None` si no hay bloque.
    #[serde(default)]
    pub cupo_bloque_inicio: Option<f64>,
    /// Gasto de API del mes calendario.
    pub api_mes_usd: f64,
    /// Gasto de sesiones en la nube del mes calendario.
    pub nube_mes_usd: f64,
}

/// No hay vía con margen. `reabre` es el epoch en segundos del próximo momento con margen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SinPresupuesto {
    pub reabre: f64,
    pub motivo: String,
}

impl std::fmt::Display for SinPresupuesto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "sin presupuesto hasta el epoch {}: {}",
            self.reabre, self.motivo
        )
    }
}

impl std::error::Error for SinPresupuesto {}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Conteo {
    pub pasa: u32,
    pub total: u32,
}

/// `severidad` va de 1 a 3.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Hallazgo {
    pub dimension: Dimension,
    pub severidad: u8,
    pub archivo: String,
    pub linea: u32,
    pub cita: String,
    pub detalle: String,
    pub fuente: Fuente,
    /// Estable: hash de dimensión, archivo y cita.
    #[serde(default)]
    pub id: String,
    /// Ids de los requisitos que afecta.
    #[serde(default)]
    pub impacto: Vec<String>,
    /// Estaba en el estado inicial de la tarea. Un veredicto viejo lee false.
    #[serde(default)]
    pub previo: bool,
}

/// Hallazgo del juez que se descartó: no tiene requisito afectado o no pasó el gate de citas. No puntúa.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HallazgoDescartado {
    /// Archivo que citó el juez.
    pub archivo: String,
    /// Línea que citó el juez.
    pub linea: u32,
    /// Ítem de rúbrica que el juez puso en el hallazgo.
    pub item: String,
    /// Por qué se descartó.
    pub motivo: String,
}

/// Nivel de un ítem de rúbrica. `nivel` va de 0 a 3.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NivelItem {
    pub item: String,
    pub nivel: u8,
    pub evidencia: Vec<String>,
    pub fuente: Fuente,
}

/// `valor` va de 0 a 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Puntaje {
    pub dimension: Dimension,
    pub valor: f32,
    pub calibrada: bool,
    pub exactitud_balanceada: Option<f32>,
    #[serde(default)]
    pub items: Vec<NivelItem>,
    /// Por qué la dimensión no tiene veredicto. Con `Some`, `valor` vale 0 y ningún lector lo usa.
    #[serde(default)]
    pub sin_veredicto: Option<String>,
    /// Por qué la tarea no pide la dimensión. Con `Some`, `sin_veredicto` queda vacío y `valor` vale 0.
    #[serde(default)]
    pub no_aplica: Option<String>,
    /// Ítems de la dimensión que ninguna sonda mide para el lenguaje de la tarea.
    #[serde(default)]
    pub faltantes: Vec<ItemFaltante>,
    /// Por qué el puntaje no está calibrado por su huella, como "calibración de otro juez".
    /// `None` si está calibrado o si no hay fila con muestra suficiente.
    #[serde(default)]
    pub motivo_sin_calibrar: Option<String>,
    /// Ítems del juez que `evaluar` dejó fuera por inestables. No entran al `valor` ni a la cobertura.
    /// Un puntaje sin el campo vale vacía.
    #[serde(default)]
    pub inestables: Vec<String>,
}

impl Puntaje {
    /// Verdadero si la dimensión no tiene valor: no se pudo medir o la tarea no la pide.
    pub fn sin_valor(&self) -> bool {
        self.sin_veredicto.is_some() || self.no_aplica.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EstadoRequisito {
    pub id: String,
    pub titulo: String,
    pub peso: u8,
    pub cumplimiento: Cumplimiento,
    /// Ids de tests, escenarios o hallazgos.
    pub evidencia: Vec<String>,
    /// Nivel de completitud de 0 a 3. `None` si no hay veredicto o está pendiente (Tarea 9c).
    #[serde(default)]
    pub nivel: Option<u8>,
}

/// `refs` lleva ids de requisitos o hallazgos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Accion {
    pub prioridad: u8,
    pub texto: String,
    pub refs: Vec<String>,
}

/// `riesgos` y `proximos_pasos` tienen como máximo 5 entradas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Informe {
    pub decision: Decision,
    pub motivo: String,
    pub requisitos: Vec<EstadoRequisito>,
    /// Ids de hallazgos.
    pub bloqueantes: Vec<String>,
    pub riesgos: Vec<Accion>,
    pub proximos_pasos: Vec<Accion>,
    /// Prosa. Cada oración cita un id.
    pub resumen: String,
    /// Datos para decidir. Un informe viejo lee `Confianza` vacía.
    #[serde(default)]
    pub confianza: Confianza,
    /// Avisos de Seguridad que ya estaban en el estado inicial. No bloquean. Un informe viejo lee vacío.
    #[serde(default)]
    pub avisos_previos: Vec<AvisoPrevio>,
}

/// Aviso de Seguridad que ya estaba en el estado inicial de la tarea. No bloquea.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AvisoPrevio {
    /// Nombre de la sonda, como `cargo-audit`.
    pub fuente: String,
    /// El id del aviso, como `RUSTSEC-2024-0001`, o la regla.
    pub aviso: String,
    /// El crate y su versión, o el archivo.
    pub objeto: String,
    /// Severidad del hallazgo original, de 1 a 3.
    pub severidad: u8,
}

/// Tasa de aprobación de un test inestable, con la cota inferior de Wilson al 90%.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TasaTest {
    pub pasa: u32,
    pub total: u32,
    pub wilson_inf: f64,
}

/// Una dimensión sin veredicto y el motivo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ParteSinVeredicto {
    pub dimension: Dimension,
    pub motivo: String,
}

/// Un ítem de rúbrica que ninguna sonda mide para el lenguaje de la tarea, con el motivo (Tarea 31).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemFaltante {
    pub item: String,
    pub motivo: String,
}

/// Una medida de Eficiencia que Root mide sola contra el estado inicial (`bootstrap/`, Tarea 115).
/// `razon` es el repo sobre la referencia: más de 1 quiere decir más lento o más pesado.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MedidaEficiencia {
    /// Nombre estable de la medida: `tiempo_tests`, `memoria_pico`, `tiempo_compilacion` o `tamano_binario`.
    pub medida: String,
    /// Mínimo de las corridas del estado inicial. `None` si la medida no tiene valor.
    pub referencia: Option<f64>,
    /// Mínimo de las corridas del repo. `None` si la medida no tiene valor.
    pub repo: Option<f64>,
    /// Repo sobre referencia. `None` si la medida no tiene valor.
    pub razon: Option<f64>,
    /// Dispersión de la referencia, con piso de 2 %. `None` si la medida no tiene valor.
    pub ruido: Option<f64>,
    /// Verdadero si el repo queda más lento o más pesado que el ruido permite.
    pub regresion: bool,
    /// Por qué la medida no tiene valor.
    pub motivo: Option<String>,
    /// Cada corrida del estado inicial, en el orden en que corrió. El ancla va al final. Vacía si no hay valor.
    #[serde(default)]
    pub corridas_referencia: Vec<f64>,
    /// Cada corrida del repo, en el orden en que corrió. Vacía si no hay valor.
    #[serde(default)]
    pub corridas_repo: Vec<f64>,
}

/// La vuelta de eficiencia de una corrida (Tarea 116): la primera regresión y si la vuelta corrió.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VueltaEficiencia {
    /// Medidas con regresión de la primera evaluación: cada una con su razón y sus dos números.
    pub regresiones: Vec<MedidaEficiencia>,
    /// Verdadero si el rol de la vuelta se lanzó al menos una vez.
    pub corrio: bool,
    /// Por qué la fila se quedó con la primera evaluación. `None` si la segunda evaluación cuenta.
    pub motivo: Option<String>,
}

/// La vuelta de instalación de una corrida: el builder vuelve con el arreglo si el producto no instala.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VueltaInstalacion {
    /// Vueltas del builder que se lanzaron. Como mucho, dos.
    pub vueltas: u32,
    /// Verdadero si el último veredicto ya no es un corte de instalación.
    pub instalo: bool,
    /// Por qué una vuelta no corrió o no terminó. `None` si la vuelta corrió hasta el final.
    pub motivo: Option<String>,
    /// Verdadero si una persona debe mirar la tarea: el producto sigue sin instalar.
    pub pide_humano: bool,
}

/// Lo que el veredicto no mide del todo: cuánto pesa la decisión (decisión 16). Sus campos salen del
/// `Veredicto`, salvo `evidencia_visible`, que también lee la tarea.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Confianza {
    /// Repeticiones del oculto que corrieron.
    #[serde(default)]
    pub repeticiones: u32,
    /// Tests inestables con su tasa. Claves `contrato:<id>` u `oculto:<id>`, como `Veredicto.tasas`.
    #[serde(default)]
    pub inestables: BTreeMap<String, TasaTest>,
    /// Requisitos en estado `Pendiente`: un test falla por el entorno.
    #[serde(default)]
    pub requisitos_pendientes: Vec<String>,
    /// Tests de `[[entorno]]` con su motivo.
    #[serde(default)]
    pub tests_pendientes: Vec<Pendiente>,
    /// Ambigüedades abiertas de la ficha, como `línea <n>: <frase>`. Salen de la revisión guardada del juez.
    #[serde(default)]
    pub ambiguedades: Vec<String>,
    /// Dimensiones con veredicto que no están calibradas.
    #[serde(default)]
    pub sin_calibrar: Vec<Dimension>,
    /// Motivo de cada dimensión de `sin_calibrar` que no calibra por su huella. Clave: la dimensión.
    #[serde(default)]
    pub motivos_sin_calibrar: BTreeMap<Dimension, String>,
    /// Ítems del juez que `evaluar` excluyó por inestables, por dimensión. Un informe viejo lee vacío.
    #[serde(default)]
    pub items_inestables: BTreeMap<Dimension, Vec<String>>,
    /// Dimensiones sin veredicto, con su motivo.
    #[serde(default)]
    pub sin_veredicto: Vec<ParteSinVeredicto>,
    /// Avisos del veredicto, por ejemplo una corrida de Colab con red.
    #[serde(default)]
    pub avisos: Vec<String>,
    /// Ítems sin sonda para el lenguaje, de todos los puntajes, en el orden de las dimensiones.
    #[serde(default)]
    pub faltantes: Vec<ItemFaltante>,
    /// Requisitos cuya evidencia medida es solo del contrato, como `<id>: evidencia visible al builder`.
    /// Un requisito entra si una referencia `contrato:` aporta un resultado medido (pasa, falla o inestable)
    /// y ningún test oculto suyo lo aporta. Un test del contrato `ausente`, `omite`, `pendiente` o `excluido`
    /// no cuenta. El builder ve esos tests (decisión 50). Un informe viejo lee vacío.
    #[serde(default)]
    pub evidencia_visible: Vec<String>,
    /// Corridas acumuladas de cada test inestable, con las mismas claves que `inestables`: sus muestras
    /// de esta evaluación y del historial de la versión (Tarea 39). Un informe viejo lee vacío.
    #[serde(default)]
    pub corridas_acumuladas: BTreeMap<String, u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Veredicto {
    #[serde(deserialize_with = "version_valida")]
    pub v: u32,
    pub tarea: String,
    pub repo: String,
    pub commit: String,
    pub contrato: Conteo,
    pub oculto: Conteo,
    pub puntajes: Vec<Puntaje>,
    pub hallazgos: Vec<Hallazgo>,
    pub global: Option<f32>,
    pub estado: Estado,
    pub costo_usd: f64,
    #[serde(default)]
    pub informe: Option<Informe>,
    /// Hashes de rúbrica, por ejemplo "diseno@<hash>".
    #[serde(default)]
    pub rubricas: Vec<String>,
    /// Repeticiones del oculto que corrieron. Un veredicto viejo lee 0.
    #[serde(default)]
    pub repeticiones: u32,
    /// Ids ordenados de los tests inestables del oculto. Un veredicto viejo lee vacío.
    #[serde(default)]
    pub inestables: Vec<String>,
    /// Ids ordenados de los tests inestables del contrato. Un veredicto viejo lee vacío.
    #[serde(default)]
    pub inestables_contrato: Vec<String>,
    /// Tasa de cada test inestable. Claves `contrato:<id>` u `oculto:<id>`. Un veredicto viejo lee vacío.
    #[serde(default)]
    pub tasas: BTreeMap<String, TasaTest>,
    /// Corridas acumuladas de cada test inestable: sus muestras, de esta evaluación y del historial de la
    /// versión (Tarea 39). Mismas claves que `tasas`. Un veredicto viejo lee vacío.
    #[serde(default)]
    pub corridas_acumuladas: BTreeMap<String, u32>,
    /// Tests de `[[entorno]]`, con su motivo. No entran al conteo. Un veredicto viejo lee vacío.
    /// Completitud y el nivel por requisito llegan con la Tarea 9c; por ahora solo se listan.
    #[serde(default)]
    pub pendientes: Vec<Pendiente>,
    /// Problemas que no tumban la evaluación, por ejemplo un `colab.json` ilegible.
    #[serde(default)]
    pub avisos: Vec<String>,
    /// Estado de cada requisito de la tarea. Un veredicto viejo lee vacío.
    #[serde(default)]
    pub requisitos: Vec<EstadoRequisito>,
    /// Dimensiones con veredicto que todavía no están calibradas. Un veredicto viejo lee vacío.
    #[serde(default)]
    pub sin_calibrar: Vec<Dimension>,
    /// Ids ordenados de los tests ocultos que fallan de forma estable. Todo test estable que falla da
    /// `NoListo` (`test_oculto_falla`), lo pruebe o no un requisito. Un veredicto viejo lee vacío.
    #[serde(default)]
    pub ocultos_fallidos: Vec<String>,
    /// Ambigüedades abiertas de la ficha, como `línea <n>: <frase>`. Vacío si no hay revisión guardada
    /// para el spec. Un veredicto viejo lee vacío.
    #[serde(default)]
    pub ambiguedades: Vec<String>,
    /// Ids ordenados de los tests del contrato que fallan de forma estable, sin prefijo. Todo test estable
    /// que falla da `NoListo` (`test_contrato_falla`), lo pruebe o no un requisito. Un veredicto viejo lee
    /// vacío.
    #[serde(default)]
    pub contrato_fallidos: Vec<String>,
    /// Hallazgos del juez de diseño que se descartaron, con su motivo. No cuentan para ningún puntaje.
    /// Un veredicto viejo lee vacío.
    #[serde(default)]
    pub hallazgos_descartados: Vec<HallazgoDescartado>,
    /// Ventanas que leyó el juez de diseño, sin su texto. Un veredicto viejo lee vacío.
    #[serde(default)]
    pub extractos: Vec<ExtractoGuardado>,
    /// El producto no compila: la suite del contrato salió con 101 bajo nextest. Un veredicto viejo lee false.
    #[serde(default)]
    pub no_compila: bool,
    /// Medidas de Eficiencia contra el estado inicial, que Root mide sola en Rust. Un veredicto viejo lee vacío.
    #[serde(default)]
    pub eficiencia_auto: Vec<MedidaEficiencia>,
    /// Mayor carga ajena de las corridas de Eficiencia automática, en núcleos. `None` si no hubo control de
    /// carga o si la medición no leyó la CPU propia. Un veredicto viejo lee None.
    #[serde(default)]
    pub carga_ajena: Option<f64>,
    /// Cobertura del revisor de código sobre los trozos del cambio. `None` si el revisor no corrió: el
    /// veredicto se serializa igual que antes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cobertura_revisor: Option<crate::oracle::revisor::CoberturaRevisor>,
    /// Huella del revisor (prompt, modelo y versión) de la revisión. `None` si el revisor no corrió.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub huella_revisor: Option<String>,
}

impl Default for Veredicto {
    fn default() -> Self {
        Veredicto {
            v: VERSION,
            tarea: String::new(),
            repo: String::new(),
            commit: String::new(),
            contrato: Conteo::default(),
            oculto: Conteo::default(),
            puntajes: Vec::new(),
            hallazgos: Vec::new(),
            global: None,
            estado: Estado::SinVeredicto,
            costo_usd: 0.0,
            informe: None,
            rubricas: Vec::new(),
            repeticiones: 1,
            inestables: Vec::new(),
            inestables_contrato: Vec::new(),
            tasas: BTreeMap::new(),
            corridas_acumuladas: BTreeMap::new(),
            pendientes: Vec::new(),
            avisos: Vec::new(),
            requisitos: Vec::new(),
            sin_calibrar: Vec::new(),
            ocultos_fallidos: Vec::new(),
            ambiguedades: Vec::new(),
            contrato_fallidos: Vec::new(),
            hallazgos_descartados: Vec::new(),
            extractos: Vec::new(),
            no_compila: false,
            eficiencia_auto: Vec::new(),
            carga_ajena: None,
            cobertura_revisor: None,
            huella_revisor: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TipoEvento {
    Llamada,
    Sesion,
    Humano,
    PlanAprobado,
    Gate,
    OraculoLeido,
    /// Monto que una llamada a la API reserva antes de enviar el pedido. Lo cierra el `Llamada`.
    Reserva,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Evento {
    #[serde(deserialize_with = "version_valida")]
    pub v: u32,
    pub ts: f64,
    pub iso: String,
    pub corrida: String,
    pub fase: String,
    pub tipo: TipoEvento,
    pub via: Option<Via>,
    pub modelo: Option<String>,
    pub familia: Option<String>,
    pub in_tokens: u64,
    pub out_tokens: u64,
    pub cost_usd: f64,
    pub latency_s: f64,
    pub extra: serde_json::Map<String, Value>,
}

impl Default for Evento {
    fn default() -> Self {
        Evento {
            v: VERSION,
            ts: 0.0,
            iso: String::new(),
            corrida: String::new(),
            fase: String::new(),
            tipo: TipoEvento::Llamada,
            via: None,
            modelo: None,
            familia: None,
            in_tokens: 0,
            out_tokens: 0,
            cost_usd: 0.0,
            latency_s: 0.0,
            extra: serde_json::Map::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Resumen {
    pub usd_api: f64,
    pub usd_cupo: f64,
    pub minutos: f64,
    pub turnos: u32,
    pub intervenciones: u32,
    pub invalida: bool,
}

/// Forma de una corrida (decisión 28): roles en orden, si hubo verificador y la configuración.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub struct Forma {
    pub roles: Vec<Rol>,
    pub verificador: bool,
    pub config: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Fila {
    #[serde(deserialize_with = "version_valida")]
    pub v: u32,
    pub id: String,
    pub ts: f64,
    pub tarea: String,
    pub config: String,
    pub commit_root: String,
    pub veredicto: Veredicto,
    pub resumen: Resumen,
    /// Modelo que cumplió cada rol en la corrida.
    #[serde(default)]
    pub modelos: BTreeMap<Rol, String>,
    /// Forma de la corrida. Las filas anteriores a la decisión 28 la leen vacía.
    #[serde(default)]
    pub forma: Forma,
    /// La corrida se retomó con `r00t corre --reanuda`. Las filas anteriores a este campo la leen en `false`.
    #[serde(default)]
    pub reanudada: bool,
    /// Lanzamientos de `claude` de la corrida, sumando los de antes de reanudarla. Las filas anteriores la leen en 0.
    #[serde(default)]
    pub vueltas: u32,
    /// Commit con el que se compiló el binario `r00t`. Las filas anteriores la leen vacía.
    #[serde(default)]
    pub commit_binario: String,
    /// Una corrida sin vuelta, y las filas anteriores a este campo, la leen en `None`.
    #[serde(default)]
    pub vuelta_eficiencia: Option<VueltaEficiencia>,
    /// Vuelta de instalación: solo la lleva una corrida con corte de instalación. Las filas anteriores la leen en `None`.
    #[serde(default)]
    pub vuelta_instalacion: Option<VueltaInstalacion>,
}

impl Default for Fila {
    fn default() -> Self {
        Fila {
            v: VERSION,
            id: String::new(),
            ts: 0.0,
            tarea: String::new(),
            config: String::new(),
            commit_root: String::new(),
            veredicto: Veredicto::default(),
            resumen: Resumen::default(),
            modelos: BTreeMap::new(),
            forma: Forma::default(),
            reanudada: false,
            vueltas: 0,
            commit_binario: String::new(),
            vuelta_eficiencia: None,
            vuelta_instalacion: None,
        }
    }
}

/// Acepta cualquier `v` hasta `VERSION`. Los lectores aceptan versiones anteriores.
fn version_valida<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let v = u32::deserialize(d)?;
    if v <= VERSION {
        Ok(v)
    } else {
        Err(D::Error::custom(format!(
            "versión {v} posterior a la soportada ({VERSION})"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::DeserializeOwned;
    use serde_json::json;
    use std::fmt::Debug;

    fn ida_y_vuelta<T>(original: &T)
    where
        T: Serialize + DeserializeOwned + PartialEq + Debug,
    {
        let texto = serde_json::to_string(original).expect("serializa");
        let vuelta: T = serde_json::from_str(&texto).expect("deserializa");
        assert_eq!(&vuelta, original, "json: {texto}");
    }

    fn resumen() -> Resumen {
        Resumen {
            usd_api: 0.5,
            usd_cupo: 1.25,
            minutos: 12.5,
            turnos: 31,
            intervenciones: 2,
            invalida: false,
        }
    }

    fn veredicto() -> Veredicto {
        Veredicto {
            v: VERSION,
            tarea: "memora".into(),
            repo: "/repos/memora-ecc".into(),
            commit: "abc1234".into(),
            contrato: Conteo {
                pasa: 61,
                total: 61,
            },
            oculto: Conteo {
                pasa: 48,
                total: 48,
            },
            puntajes: vec![Puntaje {
                inestables: Vec::new(),
                motivo_sin_calibrar: None,
                dimension: Dimension::Seguridad,
                valor: 0.95,
                calibrada: true,
                exactitud_balanceada: Some(0.97),
                items: Vec::new(),
                sin_veredicto: None,
                no_aplica: None,
                faltantes: Vec::new(),
            }],
            hallazgos: vec![Hallazgo {
                dimension: Dimension::Seguridad,
                severidad: 2,
                archivo: "app.py".into(),
                linea: 14,
                cita: "password = 'x'".into(),
                detalle: "secreto literal".into(),
                fuente: Fuente::Sonda("bandit".into()),
                id: "h-1".into(),
                impacto: vec!["req.login".into()],
                previo: false,
            }],
            global: Some(0.95),
            estado: Estado::Verde,
            costo_usd: 0.42,
            informe: None,
            rubricas: Vec::new(),
            repeticiones: 3,
            inestables: vec!["test_f::t_flaky".into()],
            inestables_contrato: Vec::new(),
            tasas: BTreeMap::new(),
            corridas_acumuladas: BTreeMap::new(),
            pendientes: Vec::new(),
            avisos: Vec::new(),
            requisitos: Vec::new(),
            sin_calibrar: Vec::new(),
            ocultos_fallidos: Vec::new(),
            ambiguedades: Vec::new(),
            contrato_fallidos: Vec::new(),
            hallazgos_descartados: Vec::new(),
            extractos: Vec::new(),
            no_compila: false,
            eficiencia_auto: Vec::new(),
            carga_ajena: None,
            cobertura_revisor: None,
            huella_revisor: None,
        }
    }

    fn evento() -> Evento {
        let mut extra = serde_json::Map::new();
        extra.insert("origen".into(), json!("otra-fuente"));
        extra.insert("reintentos".into(), json!(2));
        Evento {
            v: VERSION,
            ts: 1_761_580_800.25,
            iso: "2025-10-27T16:00:00Z".into(),
            corrida: "c-01".into(),
            fase: "construye".into(),
            tipo: TipoEvento::Llamada,
            via: Some(Via::Api),
            modelo: Some("deepseek-reasoner".into()),
            familia: Some("deepseek".into()),
            in_tokens: 1200,
            out_tokens: 340,
            cost_usd: 0.0021,
            latency_s: 3.5,
            extra,
        }
    }

    fn fila() -> Fila {
        Fila {
            v: VERSION,
            id: "f-001".into(),
            ts: 1_761_580_900.5,
            tarea: "memora".into(),
            config: "ecc-haiku".into(),
            commit_root: "def5678".into(),
            veredicto: veredicto(),
            resumen: resumen(),
            modelos: BTreeMap::new(),
            forma: Forma::default(),
            reanudada: false,
            vueltas: 0,
            commit_binario: String::new(),
            vuelta_eficiencia: None,
            vuelta_instalacion: None,
        }
    }

    #[test]
    fn tipos_ida_y_vuelta_de_enums_unitarios() {
        for x in [
            Rol::Planifica,
            Rol::Organiza,
            Rol::Construye,
            Rol::Verifica,
            Rol::Juzga,
            Rol::Delega,
        ] {
            ida_y_vuelta(&x);
        }
        for x in [Proveedor::Anthropic, Proveedor::Deepseek] {
            ida_y_vuelta(&x);
        }
        for x in [Via::Cupo, Via::Api, Via::Oraculo] {
            ida_y_vuelta(&x);
        }
        for x in [
            Dimension::Funciona,
            Dimension::Seguridad,
            Dimension::Eficiencia,
            Dimension::Estructura,
            Dimension::Arquitectura,
            Dimension::Diseno,
        ] {
            ida_y_vuelta(&x);
        }
        for x in [Estado::Verde, Estado::Rojo, Estado::SinVeredicto] {
            ida_y_vuelta(&x);
        }
        for x in [
            TipoEvento::Llamada,
            TipoEvento::Sesion,
            TipoEvento::Humano,
            TipoEvento::PlanAprobado,
            TipoEvento::Gate,
            TipoEvento::OraculoLeido,
            TipoEvento::Reserva,
        ] {
            ida_y_vuelta(&x);
        }
    }

    #[test]
    fn tipos_nombres_de_enums_en_snake_case() {
        assert_eq!(
            serde_json::to_value(Estado::SinVeredicto).unwrap(),
            "sin_veredicto"
        );
        assert_eq!(serde_json::to_value(Via::Oraculo).unwrap(), "oraculo");
        assert_eq!(
            serde_json::to_value(TipoEvento::OraculoLeido).unwrap(),
            "oraculo_leido"
        );
        assert_eq!(serde_json::to_value(Dimension::Diseno).unwrap(), "diseno");
    }

    #[test]
    fn tipos_ida_y_vuelta_de_fuente_con_datos() {
        ida_y_vuelta(&Fuente::Sonda("bandit".into()));
        ida_y_vuelta(&Fuente::Juez {
            modelo: "deepseek-reasoner".into(),
        });
        assert_eq!(
            serde_json::to_value(Fuente::Sonda("bandit".into())).unwrap(),
            json!({"Sonda": "bandit"})
        );
    }

    #[test]
    fn tipos_fuente_revisor_ida_y_vuelta() {
        let revisor = Fuente::Revisor {
            modelo: "claude-sonnet-5-5".into(),
        };
        ida_y_vuelta(&revisor);
        assert_eq!(
            serde_json::to_value(&revisor).unwrap(),
            json!({"Revisor": {"modelo": "claude-sonnet-5-5"}})
        );
    }

    #[test]
    fn tipos_fuente_json_viejo_sigue_leyendose() {
        // Un veredicto escrito antes de `Revisor` tiene solo `Sonda` y `Juez`.
        let sonda: Fuente = serde_json::from_value(json!({"Sonda": "bandit"})).unwrap();
        assert_eq!(sonda, Fuente::Sonda("bandit".into()));
        let juez: Fuente =
            serde_json::from_value(json!({"Juez": {"modelo": "deepseek-reasoner"}})).unwrap();
        assert_eq!(
            juez,
            Fuente::Juez {
                modelo: "deepseek-reasoner".into()
            }
        );
    }

    #[test]
    fn tipos_ida_y_vuelta_de_pedido_eleccion_conteo_puntaje_hallazgo() {
        ida_y_vuelta(&Pedido {
            rol: Rol::Construye,
            tipo: "bulk".into(),
            checkeable: true,
            tokens_estimados: 4000,
        });
        ida_y_vuelta(&Eleccion {
            via: Via::Api,
            proveedor: Some(Proveedor::Deepseek),
            modelo: Some("deepseek-chat".into()),
            razonamiento: false,
            motivo: "cupo al 95%".into(),
            rol: Some(Rol::Construye),
        });
        ida_y_vuelta(&Eleccion {
            via: Via::Oraculo,
            proveedor: None,
            modelo: None,
            razonamiento: false,
            motivo: "checkeable".into(),
            rol: None,
        });
        ida_y_vuelta(&Conteo {
            pasa: 15,
            total: 16,
        });
        ida_y_vuelta(&Puntaje {
            inestables: Vec::new(),
            motivo_sin_calibrar: None,
            dimension: Dimension::Eficiencia,
            valor: 0.5,
            calibrada: false,
            exactitud_balanceada: None,
            items: Vec::new(),
            sin_veredicto: None,
            no_aplica: None,
            faltantes: Vec::new(),
        });
        ida_y_vuelta(&Hallazgo {
            dimension: Dimension::Arquitectura,
            severidad: 3,
            archivo: "src/almacen.rs".into(),
            linea: 7,
            cita: "use crate::comandos;".into(),
            detalle: "importa una capa anterior".into(),
            fuente: Fuente::Juez {
                modelo: "deepseek-reasoner".into(),
            },
            id: "h-7".into(),
            impacto: vec!["req.almacen".into()],
            previo: false,
        });
    }

    #[test]
    fn tipos_hallazgo_viejo_sin_previo_lee_false() {
        // Un veredicto guardado antes de Tarea 103 no trae `previo`: se lee como nuevo.
        let viejo = json!({
            "dimension": "seguridad",
            "severidad": 3,
            "archivo": "Cargo.lock",
            "linea": 16,
            "cita": "time 0.1.43",
            "detalle": "vulnerable",
            "fuente": {"Sonda": "cargo-audit"},
            "id": "h-9",
            "impacto": []
        });
        let h: Hallazgo = serde_json::from_value(viejo).expect("deserializa");
        assert!(!h.previo);
    }

    #[test]
    fn tipos_ida_y_vuelta_de_veredicto_evento_resumen_fila() {
        ida_y_vuelta(&veredicto());
        ida_y_vuelta(&evento());
        ida_y_vuelta(&resumen());
        ida_y_vuelta(&fila());
    }

    #[test]
    fn tipos_veredicto_evento_y_fila_llevan_v_igual_a_1() {
        assert_eq!(VERSION, 1);
        assert_eq!(serde_json::to_value(veredicto()).unwrap()["v"], 1);
        assert_eq!(serde_json::to_value(evento()).unwrap()["v"], 1);
        assert_eq!(serde_json::to_value(fila()).unwrap()["v"], 1);
        assert_eq!(Veredicto::default().v, VERSION);
        assert_eq!(Evento::default().v, VERSION);
        assert_eq!(Fila::default().v, VERSION);
    }

    #[test]
    fn tipos_lee_registros_con_v_1() {
        let texto = r#"{"v":1,"id":"f-1","ts":1.0,"tarea":"memora","config":"c",
            "commit_root":"x","veredicto":{"v":1,"tarea":"memora","repo":"r",
            "commit":"c","contrato":{"pasa":1,"total":1},"oculto":{"pasa":0,"total":0},
            "puntajes":[],"hallazgos":[],"global":null,"estado":"sin_veredicto",
            "costo_usd":0.0},"resumen":{"usd_api":0.0,"usd_cupo":0.0,"minutos":0.0,
            "turnos":0,"intervenciones":0,"invalida":false}}"#;
        let fila: Fila = serde_json::from_str(texto).expect("v 1 se acepta");
        assert_eq!(fila.veredicto.estado, Estado::SinVeredicto);
    }

    #[test]
    fn tipos_rechaza_v_posterior_a_la_version() {
        let texto = r#"{"v":2,"ts":1.0,"iso":"","corrida":"c","fase":"f","tipo":"llamada",
            "via":null,"modelo":null,"familia":null,"in_tokens":0,"out_tokens":0,
            "cost_usd":0.0,"latency_s":0.0,"extra":{}}"#;
        assert!(serde_json::from_str::<Evento>(texto).is_err());
    }

    #[test]
    fn tipos_resumen_con_valores_reales() {
        let valor = serde_json::to_value(resumen()).unwrap();
        assert_eq!(valor["usd_cupo"], 1.25);
        assert_eq!(valor["turnos"], 31);
        assert_eq!(valor["intervenciones"], 2);
        assert_eq!(valor["invalida"], false);
    }

    #[test]
    fn tipos_evento_extra_con_valores_reales() {
        let valor = serde_json::to_value(evento()).unwrap();
        assert_eq!(valor["extra"]["origen"], "otra-fuente");
        assert_eq!(valor["extra"]["reintentos"], 2);
        assert_eq!(valor["via"], "api");
        assert_eq!(valor["tipo"], "llamada");
    }

    #[test]
    fn tipos_estado_requisito_v1_sin_nivel_se_lee_como_none() {
        let v1 = r#"{"id":"R1","titulo":"Login","peso":2,"cumplimiento":"parcial","evidencia":["a::t1"]}"#;
        let estado: EstadoRequisito = serde_json::from_str(v1).expect("lee el formato v1");
        assert_eq!(estado.nivel, None);
        ida_y_vuelta(&EstadoRequisito {
            nivel: Some(2),
            ..estado
        });
    }

    fn informe() -> Informe {
        Informe {
            avisos_previos: Vec::new(),
            decision: Decision::NoListo,
            motivo: "hay un bloqueante".into(),
            requisitos: vec![EstadoRequisito {
                id: "req.login".into(),
                titulo: "Login con contraseña".into(),
                peso: 3,
                cumplimiento: Cumplimiento::Parcial,
                evidencia: vec!["test_login".into()],
                nivel: Some(1),
            }],
            bloqueantes: vec!["h-1".into()],
            riesgos: vec![Accion {
                prioridad: 1,
                texto: "No hay límite de intentos".into(),
                refs: vec!["req.login".into()],
            }],
            proximos_pasos: vec![Accion {
                prioridad: 2,
                texto: "Agregar prueba de bloqueo".into(),
                refs: Vec::new(),
            }],
            resumen: "El login falla. Ver h-1.".into(),
            confianza: Confianza {
                repeticiones: 5,
                ..Confianza::default()
            },
        }
    }

    #[test]
    fn tipos_veredicto_v1_sin_campos_nuevos_se_lee() {
        let texto = r#"{"v":1,"tarea":"memora","repo":"r","commit":"c",
            "contrato":{"pasa":1,"total":1},"oculto":{"pasa":0,"total":0},
            "puntajes":[{"dimension":"seguridad","valor":0.5,"calibrada":true,
            "exactitud_balanceada":null}],
            "hallazgos":[{"dimension":"seguridad","severidad":1,"archivo":"a.py",
            "linea":3,"cita":"x","detalle":"d","fuente":{"Sonda":"bandit"}}],
            "global":null,"estado":"sin_veredicto","costo_usd":0.0}"#;
        let v: Veredicto = serde_json::from_str(texto).expect("v1 se acepta");
        assert_eq!(v.informe, None);
        assert!(v.rubricas.is_empty());
        assert!(v.puntajes[0].items.is_empty());
        assert_eq!(v.hallazgos[0].id, "");
        assert!(v.hallazgos[0].impacto.is_empty());
    }

    #[test]
    fn tipos_veredicto_sin_requisitos_ni_sin_calibrar_se_lee_vacio() {
        let mut json = serde_json::to_value(veredicto()).expect("serializa");
        json.as_object_mut()
            .expect("objeto")
            .retain(|k, _| k != "requisitos" && k != "sin_calibrar");
        let v: Veredicto = serde_json::from_value(json).expect("un veredicto viejo se acepta");
        assert!(v.requisitos.is_empty());
        assert!(v.sin_calibrar.is_empty());
    }

    #[test]
    fn tipos_puntaje_sin_sin_veredicto_se_lee_none() {
        let texto = r#"{"dimension":"seguridad","valor":0.5,"calibrada":false,
            "exactitud_balanceada":null}"#;
        let p: Puntaje = serde_json::from_str(texto).expect("un puntaje viejo se acepta");
        assert_eq!(p.sin_veredicto, None);
    }

    #[test]
    fn tipos_puntaje_viejo_sin_no_aplica_se_lee_none() {
        let texto = r#"{"dimension":"eficiencia","valor":0.0,"calibrada":false,
            "exactitud_balanceada":null,"sin_veredicto":"sin sondas"}"#;
        let p: Puntaje = serde_json::from_str(texto).expect("un puntaje viejo se acepta");
        assert_eq!(p.no_aplica, None);
        assert!(p.sin_valor());
    }

    #[test]
    fn tipos_puntaje_viejo_sin_inestables_se_lee_vacia() {
        let texto = r#"{"dimension":"diseno","valor":0.5,"calibrada":false,
            "exactitud_balanceada":0.7,"items":[],"sin_veredicto":null,"faltantes":[]}"#;
        let p: Puntaje = serde_json::from_str(texto).expect("un puntaje viejo se acepta");
        assert!(p.inestables.is_empty(), "{:?}", p.inestables);
    }

    #[test]
    fn tipos_puntaje_viejo_sin_motivo_sin_calibrar_se_lee_none() {
        let texto = r#"{"dimension":"diseno","valor":0.5,"calibrada":false,
            "exactitud_balanceada":0.7,"items":[],"sin_veredicto":null,"faltantes":[]}"#;
        let p: Puntaje = serde_json::from_str(texto).expect("un puntaje viejo se acepta");
        assert_eq!(p.motivo_sin_calibrar, None);
    }

    #[test]
    fn tipos_ida_y_vuelta_de_puntaje_con_motivo_sin_calibrar() {
        ida_y_vuelta(&Puntaje {
            inestables: Vec::new(),
            dimension: Dimension::Diseno,
            valor: 0.5,
            calibrada: false,
            exactitud_balanceada: Some(0.7),
            items: Vec::new(),
            sin_veredicto: None,
            no_aplica: None,
            faltantes: Vec::new(),
            motivo_sin_calibrar: Some("calibración de otro juez".into()),
        });
    }

    #[test]
    fn tipos_ida_y_vuelta_de_puntaje_sin_veredicto() {
        ida_y_vuelta(&Puntaje {
            inestables: Vec::new(),
            motivo_sin_calibrar: None,
            dimension: Dimension::Diseno,
            valor: 0.0,
            calibrada: false,
            exactitud_balanceada: None,
            items: Vec::new(),
            sin_veredicto: Some("juez no corrido".into()),
            no_aplica: None,
            faltantes: Vec::new(),
        });
    }

    #[test]
    fn repeticiones_veredicto_v1_se_lee_con_cero_y_vacio() {
        let texto = r#"{"v":1,"tarea":"memora","repo":"r","commit":"c",
            "contrato":{"pasa":1,"total":1},"oculto":{"pasa":0,"total":0},
            "puntajes":[],"hallazgos":[],"global":null,"estado":"sin_veredicto",
            "costo_usd":0.0}"#;
        let v: Veredicto = serde_json::from_str(texto).expect("v1 se acepta");
        assert_eq!(v.repeticiones, 0);
        assert!(v.inestables.is_empty());
    }

    #[test]
    fn inestable_veredicto_viejo_lee_tasas_y_contrato_vacios() {
        let texto = r#"{"v":1,"tarea":"t","repo":"r","commit":"","contrato":{"pasa":1,"total":1},
            "oculto":{"pasa":1,"total":1},"puntajes":[],"hallazgos":[],"global":null,
            "estado":"sin_veredicto","costo_usd":0.0}"#;
        let v: Veredicto = serde_json::from_str(texto).expect("v1 se acepta");
        assert!(v.tasas.is_empty());
        assert!(v.inestables_contrato.is_empty());
    }

    #[test]
    fn inestable_tasa_test_ida_y_vuelta_en_veredicto() {
        let mut v = Veredicto::default();
        v.tasas.insert(
            "oculto:test_f::t_flaky".into(),
            TasaTest {
                pasa: 5,
                total: 10,
                wilson_inf: 0.3,
            },
        );
        v.inestables_contrato = vec!["test_c::t".into()];
        ida_y_vuelta(&v);
    }

    #[test]
    fn veredicto_viejo_sin_contrato_fallidos_lee_vacio() {
        // Decisión 50: un veredicto anterior al campo lo lee sin ids de tests del contrato que fallan.
        let v = Veredicto {
            contrato_fallidos: vec!["test_c::t".into()],
            ..Veredicto::default()
        };
        ida_y_vuelta(&v);
        let mut json = serde_json::to_value(&v).expect("serializa");
        json.as_object_mut()
            .expect("objeto")
            .remove("contrato_fallidos");
        let viejo: Veredicto = serde_json::from_value(json).expect("lee");
        assert!(viejo.contrato_fallidos.is_empty());
    }

    #[test]
    fn veredicto_viejo_sin_extractos_lee_lista_vacia() {
        // Un veredicto anterior al campo `extractos` lo lee con lista vacía.
        let v = Veredicto {
            extractos: vec![ExtractoGuardado {
                archivo: "src/lib.rs".into(),
                desde: 1,
                hasta: 10,
                motivo: "cambio".into(),
            }],
            ..Veredicto::default()
        };
        let mut json = serde_json::to_value(&v).expect("serializa");
        json.as_object_mut().expect("objeto").remove("extractos");
        let viejo: Veredicto = serde_json::from_value(json).expect("lee");
        assert!(viejo.extractos.is_empty(), "{:?}", viejo.extractos);
    }

    #[test]
    fn veredicto_viejo_sin_eficiencia_auto_lee_vacio() {
        // Un veredicto anterior al campo `eficiencia_auto` lo lee con lista vacía (Tarea 115).
        let v = Veredicto {
            eficiencia_auto: vec![MedidaEficiencia {
                medida: "tiempo_tests".into(),
                referencia: Some(1.0),
                repo: Some(1.3),
                razon: Some(1.3),
                ruido: Some(0.02),
                regresion: true,
                motivo: None,
                corridas_referencia: vec![],
                corridas_repo: vec![],
            }],
            ..Veredicto::default()
        };
        let mut json = serde_json::to_value(&v).expect("serializa");
        json.as_object_mut()
            .expect("objeto")
            .remove("eficiencia_auto");
        let viejo: Veredicto = serde_json::from_value(json).expect("lee");
        assert!(
            viejo.eficiencia_auto.is_empty(),
            "{:?}",
            viejo.eficiencia_auto
        );
    }

    #[test]
    fn veredicto_viejo_sin_carga_ajena_lee_none() {
        // Un veredicto anterior al campo `carga_ajena` lo lee con None.
        let v = Veredicto {
            carga_ajena: Some(0.30),
            ..Veredicto::default()
        };
        let mut json = serde_json::to_value(&v).expect("serializa");
        json.as_object_mut()
            .expect("objeto")
            .remove("carga_ajena")
            .expect("el veredicto nuevo trae la clave");
        let viejo: Veredicto = serde_json::from_value(json).expect("lee");
        assert_eq!(viejo.carga_ajena, None);
    }

    #[test]
    fn medida_eficiencia_vieja_sin_corridas_lee_listas_vacias() {
        // Una medida anterior a `corridas_referencia` y `corridas_repo` las lee con listas vacías.
        let json = json!({
            "medida": "tiempo_tests",
            "referencia": 1.0,
            "repo": 1.2,
            "razon": 1.2,
            "ruido": 0.02,
            "regresion": true,
            "motivo": null
        });
        let vieja: MedidaEficiencia = serde_json::from_value(json).expect("lee");
        assert!(vieja.corridas_referencia.is_empty(), "{vieja:?}");
        assert!(vieja.corridas_repo.is_empty(), "{vieja:?}");
    }

    #[test]
    fn repeticiones_veredicto_nuevo_vale_1_por_defecto() {
        assert_eq!(Veredicto::default().repeticiones, 1);
        assert!(Veredicto::default().inestables.is_empty());
    }

    #[test]
    fn tipos_fila_v1_sin_modelos_se_lee_con_mapa_vacio() {
        let texto = r#"{"v":1,"id":"f-1","ts":1.0,"tarea":"memora","config":"c",
            "commit_root":"x","veredicto":{"v":1,"tarea":"memora","repo":"r",
            "commit":"c","contrato":{"pasa":1,"total":1},"oculto":{"pasa":0,"total":0},
            "puntajes":[],"hallazgos":[],"global":null,"estado":"sin_veredicto",
            "costo_usd":0.0},"resumen":{"usd_api":0.0,"usd_cupo":0.0,"minutos":0.0,
            "turnos":0,"intervenciones":0,"invalida":false}}"#;
        let f: Fila = serde_json::from_str(texto).expect("v1 se acepta");
        assert!(f.modelos.is_empty());
    }

    /// `commit_binario` sale en el JSON. Por defecto vale cadena vacía.
    #[test]
    fn tipos_fila_serializa_commit_binario_vacio_por_defecto() {
        assert_eq!(Fila::default().commit_binario, "");
        let json = serde_json::to_value(Fila::default()).expect("serializa");
        assert_eq!(json["commit_binario"], json!(""), "{json}");
    }

    /// Fila anterior a `vuelta_eficiencia`: se lee con `None` (Tarea 116).
    #[test]
    fn fila_vieja_sin_vuelta_eficiencia_se_lee() {
        let mut json = serde_json::to_value(Fila::default()).expect("serializa");
        json.as_object_mut()
            .expect("objeto")
            .remove("vuelta_eficiencia");
        let vieja: Fila = serde_json::from_value(json).expect("lee");
        assert_eq!(vieja.vuelta_eficiencia, None);
    }

    /// La vuelta de eficiencia sale y vuelve completa en el JSON de la fila.
    #[test]
    fn fila_con_vuelta_eficiencia_hace_round_trip() {
        let vuelta = VueltaEficiencia {
            regresiones: vec![MedidaEficiencia {
                medida: "tiempo_tests".into(),
                referencia: Some(10.0),
                repo: Some(13.0),
                razon: Some(1.3),
                ruido: Some(0.05),
                regresion: true,
                motivo: None,
                corridas_referencia: vec![],
                corridas_repo: vec![],
            }],
            corrio: true,
            motivo: Some("sin cupo".into()),
        };
        let fila = Fila {
            vuelta_eficiencia: Some(vuelta.clone()),
            ..Fila::default()
        };
        let json = serde_json::to_value(&fila).expect("serializa");
        let leida: Fila = serde_json::from_value(json).expect("lee");
        assert_eq!(leida.vuelta_eficiencia, Some(vuelta));
    }

    /// Fila anterior a `vuelta_instalacion`: se lee con `None` (Tarea 117).
    #[test]
    fn fila_vieja_sin_vuelta_instalacion_se_lee() {
        let mut json = serde_json::to_value(Fila::default()).expect("serializa");
        json.as_object_mut()
            .expect("objeto")
            .remove("vuelta_instalacion");
        let vieja: Fila = serde_json::from_value(json).expect("lee");
        assert_eq!(vieja.vuelta_instalacion, None);
    }

    /// La vuelta de instalación sale y vuelve completa en el JSON de la fila.
    #[test]
    fn fila_con_vuelta_instalacion_hace_round_trip() {
        let vuelta = VueltaInstalacion {
            vueltas: 2,
            instalo: false,
            motivo: Some("sin cupo".into()),
            pide_humano: true,
        };
        let fila = Fila {
            vuelta_instalacion: Some(vuelta.clone()),
            ..Fila::default()
        };
        let json = serde_json::to_value(&fila).expect("serializa");
        let leida: Fila = serde_json::from_value(json).expect("lee");
        assert_eq!(leida.vuelta_instalacion, Some(vuelta));
    }

    /// Fila anterior a `commit_binario`: se lee con cadena vacía.
    #[test]
    fn tipos_fila_sin_commit_binario_se_lee_vacia() {
        let texto = r#"{"v":1,"id":"f-1","ts":1.0,"tarea":"memora","config":"c",
            "commit_root":"x","veredicto":{"v":1,"tarea":"memora","repo":"r",
            "commit":"c","contrato":{"pasa":1,"total":1},"oculto":{"pasa":0,"total":0},
            "puntajes":[],"hallazgos":[],"global":null,"estado":"sin_veredicto",
            "costo_usd":0.0},"resumen":{"usd_api":0.0,"usd_cupo":0.0,"minutos":0.0,
            "turnos":0,"intervenciones":0,"invalida":false}}"#;
        let f: Fila = serde_json::from_str(texto).expect("fila sin commit_binario");
        assert_eq!(f.commit_binario, "");
    }

    /// Fila anterior a `reanudada` y `vueltas`: se lee con `false` y 0.
    #[test]
    fn tipos_fila_sin_reanudada_ni_vueltas_se_lee() {
        let texto = r#"{"v":1,"id":"f-1","ts":1.0,"tarea":"memora","config":"c",
            "commit_root":"x","veredicto":{"v":1,"tarea":"memora","repo":"r",
            "commit":"c","contrato":{"pasa":1,"total":1},"oculto":{"pasa":0,"total":0},
            "puntajes":[],"hallazgos":[],"global":null,"estado":"sin_veredicto",
            "costo_usd":0.0},"resumen":{"usd_api":0.0,"usd_cupo":0.0,"minutos":0.0,
            "turnos":0,"intervenciones":0,"invalida":false}}"#;
        let f: Fila = serde_json::from_str(texto).expect("fila sin los campos nuevos");
        assert!(!f.reanudada);
        assert_eq!(f.vueltas, 0);
    }

    #[test]
    fn tipos_fila_con_reanudada_y_vueltas_ida_y_vuelta() {
        let mut f = fila();
        f.reanudada = true;
        f.vueltas = 3;
        ida_y_vuelta(&f);
        let valor = serde_json::to_value(&f).unwrap();
        assert_eq!(valor["reanudada"], true);
        assert_eq!(valor["vueltas"], 3);
    }

    #[test]
    fn tipos_fila_con_modelos_ida_y_vuelta() {
        let mut f = fila();
        f.modelos.insert(Rol::Construye, "haiku".into());
        f.modelos.insert(Rol::Organiza, "sonnet".into());
        ida_y_vuelta(&f);
        let valor = serde_json::to_value(&f).unwrap();
        assert_eq!(valor["modelos"]["construye"], "haiku");
        assert_eq!(valor["modelos"]["organiza"], "sonnet");
    }

    #[test]
    fn tipos_ida_y_vuelta_de_informe_en_veredicto() {
        ida_y_vuelta(&informe());
        let mut v = veredicto();
        v.informe = Some(informe());
        v.rubricas = vec!["diseno@abc".into()];
        ida_y_vuelta(&v);
    }

    #[test]
    fn tipos_ida_y_vuelta_de_nivelitem_requisito_y_accion() {
        ida_y_vuelta(&NivelItem {
            item: "diseno.modularidad".into(),
            nivel: 2,
            evidencia: vec!["src/tipos.rs:10".into()],
            fuente: Fuente::Juez {
                modelo: "deepseek-reasoner".into(),
            },
        });
        ida_y_vuelta(&EstadoRequisito {
            id: "req.login".into(),
            titulo: "Login".into(),
            peso: 2,
            cumplimiento: Cumplimiento::SinVeredicto,
            evidencia: Vec::new(),
            nivel: None,
        });
        ida_y_vuelta(&Accion {
            prioridad: 3,
            texto: "Separar el módulo".into(),
            refs: vec!["h-2".into()],
        });
        for x in [
            Cumplimiento::Cumplido,
            Cumplimiento::Parcial,
            Cumplimiento::Ausente,
            Cumplimiento::SinVeredicto,
            Cumplimiento::Pendiente,
        ] {
            ida_y_vuelta(&x);
        }
        for x in [
            Decision::Listo,
            Decision::NoListo,
            Decision::Bloqueado,
            Decision::SinDecision,
        ] {
            ida_y_vuelta(&x);
        }
    }

    #[test]
    fn tipos_dimension_nuevas_al_final_en_snake_case() {
        for (dimension, texto) in [
            (Dimension::Completitud, "completitud"),
            (Dimension::Entrega, "entrega"),
            (Dimension::Pruebas, "pruebas"),
        ] {
            assert_eq!(serde_json::to_value(dimension).unwrap(), texto);
            ida_y_vuelta(&dimension);
        }
        assert_eq!(
            serde_json::to_value(Dimension::Funciona).unwrap(),
            "funciona"
        );
        assert_eq!(serde_json::to_value(Dimension::Diseno).unwrap(), "diseno");
    }

    #[test]
    fn pendiente_cumplimiento_serializa_pendiente() {
        assert_eq!(
            serde_json::to_value(Cumplimiento::Pendiente).unwrap(),
            "pendiente"
        );
        ida_y_vuelta(&Cumplimiento::Pendiente);
    }

    #[test]
    fn pendiente_ida_y_vuelta_con_y_sin_colab() {
        ida_y_vuelta(&Pendiente {
            test: "test_f::t_gpu".into(),
            motivo: "lavapipe no emula la GPU".into(),
            colab: None,
            tasa: None,
        });
        ida_y_vuelta(&Pendiente {
            test: "test_f::t_gpu".into(),
            motivo: "lavapipe no emula la GPU".into(),
            colab: Some("pasa".into()),
            tasa: None,
        });
    }

    #[test]
    fn pendiente_veredicto_con_pendientes_ida_y_vuelta() {
        let mut v = Veredicto::default();
        assert!(v.pendientes.is_empty());
        v.pendientes.push(Pendiente {
            test: "test_f::t_gpu".into(),
            motivo: "entorno".into(),
            colab: None,
            tasa: None,
        });
        ida_y_vuelta(&v);
    }

    #[test]
    fn pendiente_veredicto_v1_sin_pendientes_se_lee_vacio() {
        let texto = r#"{"v":1,"tarea":"memora","repo":"r","commit":"c",
            "contrato":{"pasa":1,"total":1},"oculto":{"pasa":0,"total":0},
            "puntajes":[],"hallazgos":[],"global":null,"estado":"sin_veredicto",
            "costo_usd":0.0}"#;
        let v: Veredicto = serde_json::from_str(texto).expect("v1 se acepta");
        assert!(v.pendientes.is_empty());
    }

    #[test]
    fn hallazgo_descartado_ida_y_vuelta_en_veredicto() {
        let mut v = Veredicto::default();
        assert!(v.hallazgos_descartados.is_empty());
        v.hallazgos_descartados.push(HallazgoDescartado {
            archivo: "src/almacen.rs".into(),
            linea: 4,
            item: "diseno.modularidad".into(),
            motivo: "sin requisito afectado".into(),
        });
        ida_y_vuelta(&v);
    }

    #[test]
    fn hallazgo_descartado_veredicto_viejo_sin_campo_se_lee_vacio() {
        let texto = r#"{"v":1,"tarea":"memora","repo":"r","commit":"c",
            "contrato":{"pasa":1,"total":1},"oculto":{"pasa":0,"total":0},
            "puntajes":[],"hallazgos":[],"global":null,"estado":"sin_veredicto",
            "costo_usd":0.0}"#;
        let v: Veredicto = serde_json::from_str(texto).expect("v1 se acepta");
        assert!(v.hallazgos_descartados.is_empty());
    }
}
