//! Validez del juicio de Root (Tarea 12b): ¿Root juzga como un PM competente? `validar` corre Root sobre
//! casos cuyo resultado conoce una fuente externa a Root: el orden conocido, los defectos reales y la
//! calificación a ciegas del usuario. Sin fuente, la métrica queda sin medir: nunca 0 ni 1.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::revisor::{EstadoTrozo, FocosRevisor, huella_del_revisor_con};
use super::rubrica::{self, Rubrica};
use super::{ErrorOraculo, OpcionesOraculo, evaluar_por_nombre, evaluar_por_nombre_con};
use crate::config;
use crate::tipos::{
    Decision, Dimension, Estado, Fuente, Hallazgo, TODAS_LAS_DIMENSIONES, Veredicto,
};
use crate::track::stats::wilson_inferior;

/// Versión del formato de `validez.json`.
pub const VERSION: u32 = 1;
/// Archivo que escribe `validar` dentro de la carpeta de casos.
pub const ARCHIVO: &str = "validez.json";
/// Recall desde el que los defectos reales cumplen (decisión 12).
pub const UMBRAL_RECALL: f32 = 0.8;
/// Kappa ponderado desde el que una dimensión cumple (decisión 13).
pub const UMBRAL_KAPPA: f32 = 0.6;
/// Exactitud de orden desde la que los pares cumplen: todos bien ordenados (desempate 44).
pub const UMBRAL_ORDEN: f32 = 1.0;
/// Tolerancia en líneas entre el defecto y el hallazgo (la del gate de evidencia).
pub const TOLERANCIA_LINEAS: u32 = 3;
/// Paquetes que Root decidió y que el usuario decidió, desde los que el acuerdo en la decisión puede cumplir
/// (decisión 13: al menos 6).
pub const PAQUETES_MINIMOS: usize = 6;
/// Numerador de la fracción de acuerdo que cumple: 5 de 6 paquetes decididos (decisión 13).
pub const ACUERDOS_MINIMOS_NUMERADOR: usize = 5;
/// Denominador de la fracción de acuerdo que cumple: 5 de 6 paquetes decididos (decisión 13).
pub const ACUERDOS_MINIMOS_DENOMINADOR: usize = 6;

const CARPETA_CIEGO: &str = "ciego";
const ARCHIVO_CLAVE: &str = "clave.toml";
const ARCHIVO_FORMULARIO: &str = "formulario.toml";
const CARPETA_REPO: &str = "repo";
const ARCHIVO_ORDEN: &str = "orden.toml";
const ARCHIVO_DEFECTOS: &str = "defectos.toml";
/// Nivel más alto de la rúbrica: los niveles van de 0 a 3.
const NIVEL_MAXIMO: u8 = 3;

/// Una medida de validez. Sin casos válidos, `valor` es `None` y `motivo` dice por qué.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Metrica {
    pub valor: Option<f32>,
    /// Casos válidos que entraron a la medida.
    pub casos: u32,
    /// Aciertos entre los casos. Solo en las fracciones; `None` en las demás.
    #[serde(default)]
    pub aciertos: Option<u32>,
    /// Umbral de la métrica. `None` si el plan no fija uno.
    #[serde(default)]
    pub umbral: Option<f32>,
    /// `true` si `valor` llega al umbral. `None` sin umbral o sin medir.
    #[serde(default)]
    pub cumple: Option<bool>,
    /// Por qué la métrica no se mide. Solo con `valor` en `None`.
    #[serde(default)]
    pub motivo: Option<String>,
}

/// Kappa de Cohen con pesos cuadráticos. `clave` es una dimensión (`seguridad`) o un ítem (`seguridad.secretos`).
/// En una dimensión, cada par es (nivel del usuario, `3·valor` de Root), con el nivel del usuario como promedio
/// pesado de sus ítems. Eficiencia no se mide aquí.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Kappa {
    pub clave: String,
    pub valor: Option<f32>,
    /// Pares de niveles (usuario, Root) que entraron al kappa. En una dimensión, cuenta paquetes.
    pub casos: u32,
    /// Umbral de la dimensión (0,6). `None` en los ítems, que solo son diagnóstico de anclas.
    #[serde(default)]
    pub umbral: Option<f32>,
    #[serde(default)]
    pub cumple: Option<bool>,
    #[serde(default)]
    pub motivo: Option<String>,
}

/// Resultado de `validar`. Cada métrica lleva su `valor`, su `cumple` y, si no se mide, su `motivo`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Validez {
    pub v: u32,
    /// Fracción de pares de `orden.toml` que Root ordena como el resultado medido. Umbral 1,0.
    pub exactitud_orden: Metrica,
    /// Como `exactitud_orden`, pero a igual decisión compara solo las dimensiones con valor en los dos lados.
    /// Un empate no es acierto. Sin umbral.
    #[serde(default = "metrica_sin_medir_vieja")]
    pub exactitud_orden_comun: Metrica,
    /// Un detalle por par de `orden.toml`, en su orden. Vacío sin `orden.toml` o sin pares.
    #[serde(default)]
    pub pares: Vec<DetallePar>,
    /// Fracción de defectos reales que Root encuentra: hallazgo con `archivo` y `linea` a ±3, o test rojo.
    /// Un hallazgo del revisor cuenta solo con la compuerta de `calibracion-revisor.json` abierta para el
    /// veredicto (ver `compuerta_abierta`). Umbral 0,8.
    pub recall: Metrica,
    /// Fracción de defectos reales con hallazgo a `TOLERANCIA_LINEAS` líneas o menos. Sin umbral.
    #[serde(default = "metrica_sin_medir_vieja")]
    pub recall_linea: Metrica,
    /// Fracción de defectos reales con test rojo. Sin umbral.
    #[serde(default = "metrica_sin_medir_vieja")]
    pub recall_test: Metrica,
    /// Un detalle por defecto de `defectos.toml`, en su orden. Vacío sin `defectos.toml` o sin defectos.
    #[serde(default)]
    pub defectos: Vec<DetalleDefecto>,
    /// Paquetes con decisión del usuario que Root también decidió; coinciden las `Decision`. `cumple`: 5 de 6 de
    /// los paquetes que Root decidió, con al menos 6 (decisión 13).
    pub acuerdo_decision: Metrica,
    /// Una entrada por dimensión, en el orden de `TODAS_LAS_DIMENSIONES`. Compara el nivel del usuario (promedio
    /// pesado de sus ítems) con `3·valor` de Root, paquete a paquete; `casos` cuenta paquetes. Eficiencia sale sin
    /// medir. `cumple`: kappa >= 0,6.
    pub kappa_dimension: Vec<Kappa>,
    /// Una entrada por ítem de los formularios (diagnóstico, sin Eficiencia). Sin umbral: un kappa bajo marca un
    /// ancla ambigua.
    pub kappa_item: Vec<Kappa>,
    /// Spearman entre el `orden` de los formularios y el orden de Root. Sin umbral.
    pub spearman: Metrica,
    /// Recall de cada fuente: un bloque cuenta para una fuente si un hallazgo suyo cae en su rango. Sin umbral.
    #[serde(default = "recall_por_fuente_vieja")]
    pub recall_por_fuente: RecallPorFuente,
    /// Controles de `orden.toml` con hallazgos del revisor. Sin `orden.toml`, ceros.
    #[serde(default = "fp_control_revisor_vacio")]
    pub fp_control_revisor: FpControlRevisor,
    /// Pares que el revisor ordena bien, invierte o empata. Sin `orden.toml`, ceros.
    #[serde(default = "orden_revisor_vacio")]
    pub orden_revisor: OrdenRevisor,
    /// De los bloques con hallazgo del revisor, la fracción cuyo hallazgo cae en un trozo que el ruteo habría
    /// saltado. Solo con `revisar_todo`. Sin umbral.
    #[serde(default = "metrica_sin_medir_vieja")]
    pub recall_perdido_por_ruteo: Metrica,
    /// Casos que quedaron fuera o datos que faltan, con su motivo.
    pub avisos: Vec<String>,
}

/// Recall de cada fuente sobre los bloques de `defectos.toml`. Cada `Metrica` es una fracción sin umbral.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RecallPorFuente {
    /// Fuente `cargo-mutants`.
    pub mutacion: Metrica,
    /// Cualquier otra sonda.
    pub sonda: Metrica,
    /// Juez con modelo.
    pub juez: Metrica,
    /// Revisor de código con severidad >= 2 y no previo.
    pub revisor: Metrica,
}

/// Controles de `orden.toml` con hallazgos del revisor (no previos). Un control es el lado `mejor` de un par.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FpControlRevisor {
    /// Controles distintos (tarea y `mejor`).
    pub controles: u32,
    /// Controles con al menos un hallazgo del revisor de severidad >= 2.
    pub con_severidad_2_o_mas: u32,
    /// Controles con al menos un hallazgo del revisor de severidad 3. Están también en `con_severidad_2_o_mas`.
    pub con_severidad_3: u32,
}

/// Pares de `orden.toml` según cuántos hallazgos del revisor (severidad >= 2, no previos) tiene cada lado.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OrdenRevisor {
    /// El `peor` tiene más hallazgos que el `mejor`.
    pub bien: u32,
    /// El `mejor` tiene más hallazgos que el `peor`.
    pub invertidos: u32,
    /// Igual número de hallazgos en los dos lados.
    pub empates: u32,
}

/// Una cota de Wilson al 90% con su corte y si cumple.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CotaMedida {
    pub k: u32,
    pub n: u32,
    /// Cota de Wilson: la superior en `fp_control_severidad_3`, la inferior en las demás.
    pub cota: f64,
    pub corte: f64,
    pub cumple: bool,
}

/// Resultado de `validar --calibrar-revisor`. Se escribe en `<home>/calibracion-revisor.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CalibracionRevisor {
    /// Huella del revisor común a los veredictos. Vacía si no hay una sola.
    pub huella: String,
    /// Pares de `orden.toml`.
    pub n: u32,
    /// Controles con severidad 3: la cota superior debe ser <= `CORTE_FP_CONTROL_SUPERIOR`.
    pub fp_control_severidad_3: CotaMedida,
    /// Pares con bloque, con severidad >= 2: la cota inferior debe ser >= `CORTE_RECALL_PAR_INFERIOR`.
    pub recall_par_severidad_2: CotaMedida,
    /// Pares con bloque, con severidad 3: la cota inferior debe ser >= `CORTE_RECALL_PAR_INFERIOR`.
    pub recall_par_severidad_3: CotaMedida,
    /// Pares bien o invertidos: la cota inferior debe ser > `CORTE_ORDEN_INFERIOR`.
    pub orden: CotaMedida,
    /// `true` si los cuatro cortes cumplen y hay una sola huella.
    pub pasa: bool,
    /// Por qué no pasa. `None` si pasa.
    pub motivo: Option<String>,
}

/// Corte de la cota superior de la tasa de controles con severidad 3.
pub const CORTE_FP_CONTROL_SUPERIOR: f64 = 0.165;
/// Corte de la cota inferior del recall por par con severidad >= 2.
pub const CORTE_RECALL_PAR_INFERIOR: f64 = 0.35;
/// Corte (estricto) de la cota inferior del orden bien sobre bien más invertidos.
pub const CORTE_ORDEN_INFERIOR: f64 = 0.5;

fn recall_por_fuente_vieja() -> RecallPorFuente {
    RecallPorFuente {
        mutacion: metrica_sin_medir_vieja(),
        sonda: metrica_sin_medir_vieja(),
        juez: metrica_sin_medir_vieja(),
        revisor: metrica_sin_medir_vieja(),
    }
}

fn fp_control_revisor_vacio() -> FpControlRevisor {
    FpControlRevisor {
        controles: 0,
        con_severidad_2_o_mas: 0,
        con_severidad_3: 0,
    }
}

fn orden_revisor_vacio() -> OrdenRevisor {
    OrdenRevisor {
        bien: 0,
        invertidos: 0,
        empates: 0,
    }
}

/// Detalle de un par de `orden.toml`: qué decidió Root y con qué criterio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DetallePar {
    /// Tarea del par.
    pub tarea: String,
    /// Caso que debe quedar por encima.
    pub mejor: String,
    /// Caso que debe quedar por debajo.
    pub peor: String,
    /// `true` si Root ordena `mejor` por encima de `peor`.
    pub acierto: bool,
    /// Decisión de `mejor`. `None` si Root no dio decisión.
    pub decision_mejor: Option<Decision>,
    /// Decisión de `peor`. `None` si Root no dio decisión.
    pub decision_peor: Option<Decision>,
    /// Global de `mejor`. `None` si el veredicto no lo trae.
    pub global_mejor: Option<f32>,
    /// Global de `peor`. `None` si el veredicto no lo trae.
    pub global_peor: Option<f32>,
    /// Completitud de `mejor`. `None` si el veredicto no la trae.
    pub completitud_mejor: Option<f32>,
    /// Completitud de `peor`. `None` si el veredicto no la trae.
    pub completitud_peor: Option<f32>,
    /// Criterio que decidió el par: `decision`, `global`, `completitud` o `sin_orden`.
    pub criterio: String,
}

/// Detalle de un defecto real de `defectos.toml`: si Root lo encontró y qué hallazgo quedó cerca.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DetalleDefecto {
    /// Tarea del defecto.
    pub tarea: String,
    /// Repo del defecto, dentro de la carpeta de casos.
    pub repo: String,
    /// Archivo del defecto.
    pub archivo: String,
    /// Línea del defecto.
    pub linea: u32,
    /// `true` si Root tiene un hallazgo a ±3 líneas. Solo este criterio: `recall` también cuenta el test rojo.
    pub encontrado: bool,
    /// `true` si la evidencia de algún ítem del veredicto cita este archivo a `TOLERANCIA_LINEAS` líneas o
    /// menos del defecto. No cuenta para `encontrado` ni para `recall`.
    #[serde(default)]
    pub en_evidencia: bool,
    /// `true` si algún hallazgo descartado del veredicto cae en el mismo archivo a `TOLERANCIA_LINEAS`
    /// líneas o menos del defecto. Solo informa: no cuenta para `encontrado`, `recall`, `recall_linea`
    /// ni `recall_test`.
    #[serde(default)]
    pub descartado_cerca: bool,
    /// Hallazgo del mismo archivo con menor distancia en línea. `None` si no hay ninguno en ese archivo.
    pub hallazgo_cercano: Option<HallazgoCercano>,
    /// Test que marca el defecto, copiado de `defectos.toml`. `None` si el defecto no lo trae.
    #[serde(default)]
    pub test: Option<String>,
    /// `Some(true)` si el test está en `ocultos_fallidos` o `contrato_fallidos` del veredicto. `None` sin `test`.
    /// Cuenta para `recall` y `recall_test`, no para `encontrado`.
    #[serde(default)]
    pub test_rojo: Option<bool>,
    /// `true` si el test está en `inestables` o `inestables_contrato`. No es rojo: no suma a `test_rojo`
    /// ni a `recall`. Un veredicto viejo lee `false`.
    #[serde(default)]
    pub test_inestable: bool,
    /// `true` si el veredicto no trae resultado de la sonda (`estado` sin veredicto). El defecto sigue en
    /// el denominador de `recall`. Un veredicto viejo lee `false`.
    #[serde(default)]
    pub sonda_sin_veredicto: bool,
}

/// Hallazgo de Root en el mismo archivo que un defecto. Es el más cercano en línea.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HallazgoCercano {
    /// Línea del hallazgo.
    pub linea: u32,
    /// Quién produjo el hallazgo.
    pub fuente: Fuente,
    /// Líneas entre el hallazgo y el defecto.
    pub distancia: u32,
}

/// Resultado de `preparar_ciego`: los ids de los paquetes armados. El origen queda en `clave.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preparado {
    pub paquetes: Vec<String>,
    /// `true` si no hay rúbricas embebidas: el formulario lleva solo la decisión y el orden.
    pub sin_rubricas: bool,
    /// Rastros de cada paquete. Van a `validez/rastros.json` (ver `ruta_rastros_en`), no a la salida
    /// (desempate 18): por eso no se serializan.
    #[serde(default, skip_serializing)]
    pub rastros: Vec<ResumenRastros>,
}

/// Carpeta de validez dentro de `home`: `<home>/validez/`. Aquí van `rastros.json` y las listas de rastros.
pub fn carpeta_validez_en(home: &Path) -> PathBuf {
    home.join("validez")
}

/// Dónde queda `rastros.json` dentro de `home`: `<home>/validez/rastros.json`.
pub fn ruta_rastros_en(home: &Path) -> PathBuf {
    carpeta_validez_en(home).join("rastros.json")
}

/// Resumen de los rastros de un paquete a ciegas. La lista completa está en `$ROOT_HOME/validez/<archivo>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResumenRastros {
    pub id: String,
    /// Nombre de la lista, `rastros-<id>.toml`, dentro de `$ROOT_HOME/validez/`.
    pub archivo: String,
    /// Apariciones de `PALABRAS_DE_RASTRO` en los archivos de texto del paquete.
    pub apariciones: u32,
    /// Avisos del armado, por ejemplo un `Cargo.toml` que no parsea.
    pub avisos: u32,
}

/// Mide la validez de Root con el evaluador de producción (`evaluar_por_nombre`). Con
/// `reusar_veredictos`, lee los veredictos ya guardados en `veredictos/` en vez de evaluar de nuevo.
pub fn validar(casos: &Path, reusar_veredictos: bool) -> Result<Validez, ErrorOraculo> {
    validar_con_opciones(
        casos,
        &|ruta: &Path, tarea: &str| evaluar_por_nombre(tarea, ruta),
        reusar_veredictos,
    )
}

/// Mide la validez con un evaluador inyectado. Un error del evaluador aborta la medición: no hay veredicto.
pub fn validar_con(
    casos: &Path,
    evaluador: &dyn Fn(&Path, &str) -> Result<Veredicto, ErrorOraculo>,
) -> Result<Validez, ErrorOraculo> {
    validar_con_opciones(casos, evaluador, false)
}

/// Como `validar_con`, con la opción `reusar_veredictos`: si `casos/veredictos/<clon>.json` existe, se
/// lee en vez de llamar al evaluador. Un veredicto ilegible es error; no se evalúa en su lugar.
pub fn validar_con_opciones(
    casos: &Path,
    evaluador: &dyn Fn(&Path, &str) -> Result<Veredicto, ErrorOraculo>,
    reusar_veredictos: bool,
) -> Result<Validez, ErrorOraculo> {
    validar_con_opciones_en(casos, evaluador, reusar_veredictos, &config::root_home())
}

/// Como `validar_con_opciones`, con `home` como `ROOT_HOME`: ahí se lee `calibracion-revisor.json`, que
/// abre la compuerta del revisor. Los tests pasan una carpeta temporal.
pub fn validar_con_opciones_en(
    casos: &Path,
    evaluador: &dyn Fn(&Path, &str) -> Result<Veredicto, ErrorOraculo>,
    reusar_veredictos: bool,
    home: &Path,
) -> Result<Validez, ErrorOraculo> {
    let mut ev = nueva_evaluacion(casos, evaluador, reusar_veredictos)?;
    validar_nucleo(
        casos,
        &mut ev,
        huella_de_la_compuerta(home).as_deref(),
        false,
    )
}

/// Como `validar_con_opciones_en`, con `solo_revisor` (`validar --solo-revisor`): el evaluador corre el
/// revisor solo, y la medida sale como en `validar_nucleo` con ese modo. Los tests pasan un evaluador falso.
pub fn validar_con_modo_en(
    casos: &Path,
    evaluador: &dyn Fn(&Path, &str) -> Result<Veredicto, ErrorOraculo>,
    reusar_veredictos: bool,
    home: &Path,
    solo_revisor: bool,
) -> Result<Validez, ErrorOraculo> {
    let mut ev = nueva_evaluacion(casos, evaluador, reusar_veredictos)?;
    validar_nucleo(
        casos,
        &mut ev,
        huella_de_la_compuerta(home).as_deref(),
        solo_revisor,
    )
}

/// `validar` con `opciones`: el evaluador de producción recibe todas (`--revisor`, `--revisor-todo`,
/// `--solo-revisor`) y la medida sale con `solo_revisor` de las opciones. Usa la `ROOT_HOME` de la configuración.
pub fn validar_con_opciones_revisor(
    casos: &Path,
    reusar_veredictos: bool,
    opciones: &OpcionesOraculo,
) -> Result<Validez, ErrorOraculo> {
    validar_con_modo_en(
        casos,
        &|ruta: &Path, tarea: &str| evaluar_por_nombre_con(tarea, ruta, opciones),
        reusar_veredictos,
        &config::root_home(),
        opciones.solo_revisor,
    )
}

/// Evaluaciones de `casos`, con la caché vacía. Sin la carpeta de casos, da error de uso.
fn nueva_evaluacion<'a>(
    casos: &Path,
    evaluador: &'a dyn Fn(&Path, &str) -> Result<Veredicto, ErrorOraculo>,
    reusar_veredictos: bool,
) -> Result<Evaluaciones<'a>, ErrorOraculo> {
    if !casos.is_dir() {
        return Err(ErrorOraculo::Uso(format!(
            "no existe la carpeta de casos: {}",
            casos.display()
        )));
    }
    Ok(Evaluaciones {
        evaluador,
        cache: BTreeMap::new(),
        veredictos: casos.join("veredictos"),
        reusar: reusar_veredictos,
        pendientes: BTreeSet::new(),
        dir_pendientes: None,
    })
}

/// Mide todo con las evaluaciones dadas. `huella_aprobada` es la huella de la compuerta del revisor (`None`:
/// cerrada).
fn validar_nucleo(
    casos: &Path,
    ev: &mut Evaluaciones,
    huella_aprobada: Option<&str>,
    solo_revisor: bool,
) -> Result<Validez, ErrorOraculo> {
    let mut avisos = Vec::new();
    let pares = leer_orden(casos)?;
    let defectos = leer_defectos(casos)?;
    // Con `solo_revisor`, el orden y los paquetes a ciegas no se miden: ni se evalúan los paquetes.
    let (exactitud_orden, exactitud_orden_comun, detalle_pares) = if solo_revisor {
        (
            Metrica::sin_medir(MOTIVO_SOLO_REVISOR),
            Metrica::sin_medir(MOTIVO_SOLO_REVISOR),
            Vec::new(),
        )
    } else {
        medir_orden(casos, pares.as_deref(), ev)?
    };
    let (fp_control_revisor, orden_revisor) = medir_revisor_en_pares(casos, pares.as_deref(), ev)?;
    let mut medida = medir_recall(casos, defectos.as_deref(), ev, huella_aprobada)?;
    if solo_revisor {
        medida.recall = Metrica::sin_medir(MOTIVO_SOLO_REVISOR);
        medida.recall_linea = Metrica::sin_medir(MOTIVO_SOLO_REVISOR);
        medida.recall_test = Metrica::sin_medir(MOTIVO_SOLO_REVISOR);
    }
    let (acuerdo_decision, kappa_dimension, kappa_item, spearman) = if solo_revisor {
        (
            Metrica::sin_medir(MOTIVO_SOLO_REVISOR),
            kappas_dimension_sin_medir(MOTIVO_SOLO_REVISOR),
            Vec::new(),
            Metrica::sin_medir(MOTIVO_SOLO_REVISOR),
        )
    } else {
        let ciego = leer_paquetes(casos, ev, &mut avisos)?;
        match ciego {
            None => {
                let motivo = "falta casos/ciego/clave.toml: sin paquetes a ciegas";
                (
                    Metrica::sin_medir(motivo),
                    kappas_dimension_sin_medir(motivo),
                    Vec::new(),
                    Metrica::sin_medir(motivo),
                )
            }
            Some(paquetes) => {
                let rubricas = rubrica::cargar_embebidas()
                    .map_err(|e| ErrorOraculo::Infra(format!("rúbricas embebidas: {e}")))?;
                let (dimension, item) = medir_kappas(&paquetes, &rubricas, &mut avisos);
                (
                    medir_decision(&paquetes, &mut avisos),
                    dimension,
                    item,
                    medir_spearman(&paquetes, &mut avisos),
                )
            }
        }
    };
    let validez = Validez {
        v: VERSION,
        exactitud_orden,
        exactitud_orden_comun,
        pares: detalle_pares,
        recall: medida.recall,
        recall_linea: medida.recall_linea,
        recall_test: medida.recall_test,
        defectos: medida.detalle,
        acuerdo_decision,
        kappa_dimension,
        kappa_item,
        spearman,
        recall_por_fuente: medida.por_fuente,
        fp_control_revisor,
        orden_revisor,
        recall_perdido_por_ruteo: medida.perdido_por_ruteo,
        avisos,
    };
    cerrar_pendientes(ev)?;
    Ok(validez)
}

/// Mide `validar` con el revisor: `revisor` y `revisor_todo` van al evaluador de producción. Sin ellos, es
/// `validar` sin revisor.
pub fn validar_con_revisor(
    casos: &Path,
    reusar_veredictos: bool,
    revisor: bool,
    revisor_todo: bool,
) -> Result<Validez, ErrorOraculo> {
    let opciones = OpcionesOraculo {
        revisor,
        revisor_todo,
        ..OpcionesOraculo::default()
    };
    validar_con_opciones_revisor(casos, reusar_veredictos, &opciones)
}

/// Arma los paquetes a ciegas de `fuentes` en `casos/ciego/`, con la semilla `semilla`. Las listas
/// `rastros-<id>.toml` van a `<home>/validez/`, nunca a `casos/ciego/`. Escribe los rastros de cada
/// paquete en `<home>/validez/rastros.json` (desempate 18).
pub fn preparar_ciego(
    casos: &Path,
    fuentes: &Path,
    semilla: u64,
    home: &Path,
) -> Result<Preparado, ErrorOraculo> {
    let rubricas = rubrica::cargar_embebidas()
        .map_err(|e| ErrorOraculo::Infra(format!("rúbricas embebidas: {e}")))?;
    let validez = carpeta_validez_en(home);
    let preparado = preparar_ciego_con(casos, fuentes, semilla, &rubricas, &validez)?;
    let ruta = ruta_rastros_en(home);
    if let Some(carpeta) = ruta.parent() {
        fs::create_dir_all(carpeta).map_err(|e| io_infra("crear la carpeta de validez", &e))?;
    }
    let texto = serde_json::to_string_pretty(&preparado.rastros)
        .map_err(|e| ErrorOraculo::Infra(format!("serializar los rastros: {e}")))?;
    fs::write(&ruta, format!("{texto}\n")).map_err(|e| io_infra("escribir rastros.json", &e))?;
    Ok(preparado)
}

/// Como `preparar_ciego`, con las rúbricas que recibe y la carpeta `validez` donde van las listas de
/// rastros. Los tests pasan rúbricas de fixture y una carpeta de validez bajo su temporal.
pub fn preparar_ciego_con(
    casos: &Path,
    fuentes: &Path,
    semilla: u64,
    rubricas: &[Rubrica],
    validez: &Path,
) -> Result<Preparado, ErrorOraculo> {
    let texto = fs::read_to_string(fuentes).map_err(|e| {
        ErrorOraculo::Uso(format!(
            "no se pudo leer el manifiesto {}: {e}",
            fuentes.display()
        ))
    })?;
    let manifiesto: ArchivoManifiesto = toml::from_str(&texto)
        .map_err(|e| ErrorOraculo::Uso(format!("manifiesto inválido: {e}")))?;
    if manifiesto.fuente.is_empty() {
        return Err(ErrorOraculo::Uso(
            "el manifiesto no tiene ninguna [[fuente]]".into(),
        ));
    }
    let base = fuentes.parent().unwrap_or_else(|| Path::new(""));
    let mut resueltas = Vec::new();
    for (i, fuente) in manifiesto.fuente.iter().enumerate() {
        let numero = i + 1;
        if fuente.tarea.trim().is_empty() || fuente.origen.trim().is_empty() {
            return Err(ErrorOraculo::Uso(format!(
                "fuente {numero}: falta `tarea` u `origen`"
            )));
        }
        let repo = base.join(&fuente.repo);
        if !repo.is_dir() {
            return Err(ErrorOraculo::Uso(format!(
                "fuente {numero}: no existe el repo {}",
                repo.display()
            )));
        }
        resueltas.push((fuente, repo));
    }

    let ciego = casos.join(CARPETA_CIEGO);
    if ciego.exists() && leer_entradas(&ciego)?.next().is_some() {
        return Err(ErrorOraculo::Uso(format!(
            "ya existe {} con contenido; bórrala o usa otro --casos",
            ciego.display()
        )));
    }

    // Los ids salen del PRNG y se repiten solo si chocan con otro id o contienen el origen o la tarea.
    let mut azar = Azar(semilla);
    let mut usados = BTreeSet::new();
    let mut ids = Vec::new();
    for (fuente, _) in &resueltas {
        let prohibidos = [fuente.origen.to_lowercase(), fuente.tarea.to_lowercase()];
        let mut id = None;
        for _ in 0..10_000 {
            let candidato = format!("{:08x}", (azar.siguiente() >> 32) as u32);
            let limpio = !usados.contains(&candidato)
                && !prohibidos.iter().any(|p| candidato.contains(p.as_str()));
            if limpio {
                id = Some(candidato);
                break;
            }
        }
        let id = id.ok_or_else(|| {
            ErrorOraculo::Infra("no hay un id libre para el paquete a ciegas".into())
        })?;
        usados.insert(id.clone());
        ids.push(id);
    }

    fs::create_dir_all(&ciego).map_err(|e| io_infra("crear casos/ciego", &e))?;
    fs::create_dir_all(validez).map_err(|e| io_infra("crear la carpeta de validez", &e))?;
    let mut clave = ArchivoClave::default();
    let mut resumen = Vec::new();
    let texto_rubricas = texto_formulario_items(rubricas);
    for (id, (fuente, repo)) in ids.iter().zip(&resueltas) {
        let paquete = ciego.join(id);
        fs::create_dir_all(&paquete).map_err(|e| io_infra("crear el paquete", &e))?;
        let copia = paquete.join(CARPETA_REPO);
        copiar_paquete(repo, &copia).map_err(|e| io_infra("copiar el repo al paquete", &e))?;
        let mut rastros = ArchivoRastros::default();
        revisar_copia(&copia, &copia, &mut rastros)
            .map_err(|e| io_infra("revisar los rastros del paquete", &e))?;
        let archivo = format!("rastros-{id}.toml");
        let texto_rastros = toml::to_string(&rastros)
            .map_err(|e| ErrorOraculo::Infra(format!("serializar los rastros: {e}")))?;
        fs::write(validez.join(&archivo), texto_rastros)
            .map_err(|e| io_infra("escribir la lista de rastros", &e))?;
        resumen.push(ResumenRastros {
            id: id.clone(),
            archivo,
            apariciones: rastros.aparicion.len() as u32,
            avisos: rastros.avisos.len() as u32,
        });
        let formulario = formulario_texto(id, &texto_rubricas);
        fs::write(paquete.join(ARCHIVO_FORMULARIO), formulario)
            .map_err(|e| io_infra("escribir el formulario", &e))?;
        clave.paquete.push(ClavePaquete {
            id: id.clone(),
            tarea: fuente.tarea.clone(),
            origen: fuente.origen.clone(),
            repo: repo.display().to_string(),
        });
    }
    let texto_clave = toml::to_string(&clave)
        .map_err(|e| ErrorOraculo::Infra(format!("serializar la clave: {e}")))?;
    fs::write(ciego.join(ARCHIVO_CLAVE), texto_clave)
        .map_err(|e| io_infra("escribir la clave", &e))?;
    Ok(Preparado {
        paquetes: ids,
        sin_rubricas: rubricas.is_empty(),
        rastros: resumen,
    })
}

/// Semilla del reloj para `preparar_ciego` cuando no hay `--semilla`.
pub fn semilla_del_reloj() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
}

/// Kappa ponderado (pesos cuadráticos sobre los niveles 0 a 3) de pares (usuario, Root). Los niveles no se
/// redondean: un nivel promediado (2,5) entra como 2,5. `Err` con el motivo si no hay pares, si un nivel
/// queda fuera de 0 a 3 (o no es finito), o si los niveles no varían (kappa indefinido).
fn kappa_ponderado(pares: &[(f64, f64)]) -> Result<f64, &'static str> {
    if pares.is_empty() {
        return Err("sin pares de niveles");
    }
    let nivel_valido = |x: f64| x.is_finite() && (0.0..=f64::from(NIVEL_MAXIMO)).contains(&x);
    if pares
        .iter()
        .any(|&(u, r)| !nivel_valido(u) || !nivel_valido(r))
    {
        return Err("hay un nivel fuera de 0 a 3");
    }
    let n = pares.len() as f64;
    let observado: f64 = pares.iter().map(|&(u, r)| peso(u, r)).sum();
    // Esperado: promedio sobre todas las combinaciones de un nivel del usuario y uno de Root.
    let mut esperado = 0.0;
    for &(u, _) in pares {
        for &(_, r) in pares {
            esperado += peso(u, r);
        }
    }
    let desacuerdo_observado = observado / n;
    let desacuerdo_esperado = esperado / (n * n);
    if desacuerdo_esperado <= f64::EPSILON {
        return Err("sin variación de niveles: el kappa no está definido");
    }
    Ok(1.0 - desacuerdo_observado / desacuerdo_esperado)
}

/// Peso de desacuerdo cuadrático: (diferencia / 3)^2 con niveles de 0 a 3.
fn peso(usuario: f64, root: f64) -> f64 {
    let d = (usuario - root).abs() / f64::from(NIVEL_MAXIMO);
    d * d
}

/// Spearman de dos listas de valores: la correlación de Pearson de sus rangos promedio.
/// `None` si hay menos de dos valores o si una lista no varía.
pub fn spearman(a: &[f64], b: &[f64]) -> Option<f64> {
    if a.len() != b.len() || a.len() < 2 {
        return None;
    }
    let menos: fn(&f64) -> f64 = |x| -x;
    let ra = posiciones(&a.iter().map(menos).collect::<Vec<f64>>());
    let rb = posiciones(&b.iter().map(menos).collect::<Vec<f64>>());
    pearson(&ra, &rb)
}

/// Correlación de Pearson. `None` si una lista no varía.
fn pearson(x: &[f64], y: &[f64]) -> Option<f64> {
    let n = x.len() as f64;
    let mx = x.iter().sum::<f64>() / n;
    let my = y.iter().sum::<f64>() / n;
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (a, b) in x.iter().zip(y) {
        let (dx, dy) = (a - mx, b - my);
        sxy += dx * dy;
        sxx += dx * dx;
        syy += dy * dy;
    }
    (sxx > f64::EPSILON && syy > f64::EPSILON).then(|| sxy / (sxx * syy).sqrt())
}

/// Posición de cada clave, con 1 para la mayor. Los empates comparten el promedio de sus posiciones.
fn posiciones<T: PartialOrd + Copy>(claves: &[T]) -> Vec<f64> {
    let mut orden: Vec<usize> = (0..claves.len()).collect();
    orden.sort_by(|&a, &b| claves[b].partial_cmp(&claves[a]).unwrap_or(Ordering::Equal));
    let mut salida = vec![0.0; claves.len()];
    let mut i = 0;
    while i < orden.len() {
        let mut j = i;
        while j + 1 < orden.len() && claves[orden[j + 1]] == claves[orden[i]] {
            j += 1;
        }
        let promedio = ((i + 1) + (j + 1)) as f64 / 2.0;
        for &k in &orden[i..=j] {
            salida[k] = promedio;
        }
        i = j + 1;
    }
    salida
}

/// Cuántas decisiones valen: listo 2, no listo 1, bloqueado y sin decisión 0. Sin decisión cuenta como
/// el peor: un caso sin veredicto cuenta en contra (desempate 41).
fn rango_decision(decision: Decision) -> u8 {
    match decision {
        Decision::Listo => 2,
        Decision::NoListo => 1,
        Decision::Bloqueado | Decision::SinDecision => 0,
    }
}

fn decision_de(v: &Veredicto) -> Option<Decision> {
    v.informe.as_ref().map(|i| i.decision)
}

fn completitud_de(v: &Veredicto) -> Option<f32> {
    v.puntajes
        .iter()
        .find(|p| p.dimension == Dimension::Completitud && !p.sin_valor())
        .map(|p| p.valor)
}

fn nivel_de(v: &Veredicto, item: &str) -> Option<u8> {
    v.puntajes
        .iter()
        .flat_map(|p| p.items.iter())
        .find(|n| n.item == item)
        .map(|n| n.nivel)
}

/// Nivel del usuario en `dimension`: promedio pesado de sus ítems con nivel, con los pesos de la rúbrica
/// embebida (suma sobre todas las rúbricas con el id de la dimensión). Los ítems con nivel deben cubrir dos
/// tercios del peso total; si no, `None`. Los ítems del formulario fuera de la rúbrica no cuentan.
fn nivel_del_usuario(f: &Formulario, dimension: Dimension, rubricas: &[Rubrica]) -> Option<f64> {
    let clave = dimension.clave();
    let items: Vec<(&str, u32)> = rubricas
        .iter()
        .filter(|r| r.id == clave)
        .flat_map(|r| r.item.iter())
        .map(|it| (it.id.as_str(), u32::from(it.peso)))
        .collect();
    let total: u32 = items.iter().map(|(_, peso)| peso).sum();
    let mut suma = 0.0;
    let mut medido: u32 = 0;
    for (id, peso) in &items {
        let nivel = f.items.iter().find(|i| i.id == *id).and_then(|i| i.nivel);
        if let Some(nivel) = nivel {
            suma += f64::from(*peso) * f64::from(nivel);
            medido += peso;
        }
    }
    if medido == 0 || !super::cubre_dos_tercios(medido, total) {
        return None;
    }
    Some(suma / f64::from(medido))
}

/// Nivel de Root en `dimension`: 3 veces el valor del puntaje (0 a 1). `None` sin puntaje o sin valor. No mira
/// `calibrada`.
fn nivel_de_root(v: &Veredicto, dimension: Dimension) -> Option<f64> {
    let puntaje = v.puntajes.iter().find(|p| p.dimension == dimension)?;
    if puntaje.sin_valor() {
        return None;
    }
    Some(f64::from(NIVEL_MAXIMO) * f64::from(puntaje.valor))
}

/// Decide si Root pone `mejor` por encima de `peor`, y con qué criterio. Primero la decisión; a igual
/// decisión, el global si los dos lo tienen, y si no, la completitud. Sin decisión, o en empate, no
/// ordena: es un fallo.
fn ordena(mejor: &Veredicto, peor: &Veredicto) -> (bool, &'static str) {
    let (Some(dm), Some(dp)) = (decision_de(mejor), decision_de(peor)) else {
        return (false, "sin_orden");
    };
    if rango_decision(dm) != rango_decision(dp) {
        return (rango_decision(dm) > rango_decision(dp), "decision");
    }
    match (mejor.global, peor.global) {
        (Some(gm), Some(gp)) => (gm > gp, "global"),
        _ => match (completitud_de(mejor), completitud_de(peor)) {
            (Some(cm), Some(cp)) => (cm > cp, "completitud"),
            _ => (false, "sin_orden"),
        },
    }
}

/// Como `ordena`, pero a igual decisión compara el promedio (pesos iguales) de las dimensiones con valor que
/// los dos lados tienen. Acierto solo si el del mejor es estrictamente mayor. Sin dimensiones comunes, no ordena.
fn ordena_comun(mejor: &Veredicto, peor: &Veredicto) -> bool {
    let (Some(dm), Some(dp)) = (decision_de(mejor), decision_de(peor)) else {
        return false;
    };
    if rango_decision(dm) != rango_decision(dp) {
        return rango_decision(dm) > rango_decision(dp);
    }
    let del_peor = valores_con_valor(peor);
    let comunes: Vec<(f32, f32)> = valores_con_valor(mejor)
        .into_iter()
        .filter_map(|(dimension, valor_mejor)| {
            del_peor
                .iter()
                .find(|(d, _)| *d == dimension)
                .map(|(_, valor_peor)| (valor_mejor, *valor_peor))
        })
        .collect();
    if comunes.is_empty() {
        return false;
    }
    let n = comunes.len() as f32;
    let media_mejor = comunes.iter().map(|(m, _)| m).sum::<f32>() / n;
    let media_peor = comunes.iter().map(|(_, p)| p).sum::<f32>() / n;
    media_mejor > media_peor
}

/// Dimensiones con valor de un veredicto: calibradas y sin `sin_valor`. Mismo criterio que `global_de`.
fn valores_con_valor(v: &Veredicto) -> Vec<(Dimension, f32)> {
    v.puntajes
        .iter()
        .filter(|p| p.calibrada && !p.sin_valor())
        .map(|p| (p.dimension, p.valor))
        .collect()
}

/// Rango de líneas del defecto. Sin `desde` ni `hasta`, es `linea` sola.
fn rango(defecto: &DefectoReal) -> (u32, u32) {
    (
        defecto.desde.unwrap_or(defecto.linea),
        defecto.hasta.unwrap_or(defecto.linea),
    )
}

/// Distancia de la línea de un hallazgo al rango del defecto: 0 si cae dentro (inclusive), si no,
/// la distancia al borde más cercano.
fn distancia(defecto: &DefectoReal, linea: u32) -> u32 {
    let (desde, hasta) = rango(defecto);
    if linea < desde {
        desde - linea
    } else {
        linea.saturating_sub(hasta)
    }
}

/// Sonda de mutación: la que `recall_por_fuente.mutacion` separa de las demás.
const SONDA_MUTACION: &str = "cargo-mutants";
/// Nombre del archivo que `validar --calibrar-revisor` escribe en `ROOT_HOME`. `informe.rs` lo lee.
pub const ARCHIVO_CALIBRACION_REVISOR: &str = "calibracion-revisor.json";
/// Motivo de `recall_perdido_por_ruteo` cuando ningún bloque tiene hallazgo del revisor.
const MOTIVO_SIN_BLOQUE_REVISOR: &str = "el revisor no encontró ningún bloque";
/// Motivo de `recall_perdido_por_ruteo` sin `--revisor-todo`.
/// Motivo de las métricas que `validar --solo-revisor` no mide: solo corre el revisor.
const MOTIVO_SOLO_REVISOR: &str = "solo revisor";
const MOTIVO_SIN_REVISAR_TODO: &str = "sin --revisor-todo: el ruteo no dejó pasar trozos saltados";

/// Forma mínima de `calibracion-revisor.json` para la compuerta: solo `huella` y `pasa`.
#[derive(Deserialize)]
struct CompuertaLeida {
    huella: String,
    pasa: bool,
}

/// Huella que la calibración aprobó: la de `<home>/calibracion-revisor.json` si `pasa` es true. Sin archivo,
/// ilegible o con `pasa` falso, `None`: la compuerta queda cerrada.
fn huella_de_la_compuerta(home: &Path) -> Option<String> {
    let texto = fs::read_to_string(home.join(ARCHIVO_CALIBRACION_REVISOR)).ok()?;
    let leida: CompuertaLeida = serde_json::from_str(&texto).ok()?;
    leida.pasa.then_some(leida.huella)
}

/// `true` si la compuerta está abierta para `v`: su huella del revisor es la que la calibración aprobó.
fn compuerta_abierta(v: &Veredicto, huella_aprobada: Option<&str>) -> bool {
    matches!(
        (v.huella_revisor.as_deref(), huella_aprobada),
        (Some(huella), Some(aprobada)) if huella == aprobada
    )
}

/// Hallazgo del revisor que cuenta como defecto: severidad >= 2 y no previo.
fn es_revisor_valido(h: &Hallazgo) -> bool {
    matches!(h.fuente, Fuente::Revisor { .. }) && h.severidad >= 2 && !h.previo
}

/// `true` si el hallazgo cuenta para `recall` y `recall_linea`. Un hallazgo del revisor cuenta solo con la
/// compuerta abierta y si es válido (`es_revisor_valido`). Los de las demás fuentes cuentan siempre.
fn cuenta_para_recall(h: &Hallazgo, abierta: bool) -> bool {
    match h.fuente {
        Fuente::Revisor { .. } => abierta && es_revisor_valido(h),
        _ => true,
    }
}

/// `true` si el hallazgo cae en el mismo archivo que el defecto, dentro de su rango (distancia 0).
fn dentro_del_bloque(h: &Hallazgo, defecto: &DefectoReal) -> bool {
    normaliza(&h.archivo) == normaliza(&defecto.archivo) && distancia(defecto, h.linea) == 0
}

/// `true` si el hallazgo cae en el mismo archivo y a no más de `TOLERANCIA_LINEAS` del rango del defecto, y
/// cuenta para el recall (`cuenta_para_recall`).
fn encuentra(v: &Veredicto, defecto: &DefectoReal, abierta: bool) -> bool {
    let archivo = normaliza(&defecto.archivo);
    v.hallazgos.iter().any(|h| {
        cuenta_para_recall(h, abierta)
            && normaliza(&h.archivo) == archivo
            && distancia(defecto, h.linea) <= TOLERANCIA_LINEAS
    })
}

/// Por fuente de `recall_por_fuente`: `true` si algún hallazgo suyo cae dentro del bloque.
#[derive(Default)]
struct FuentesEnBloque {
    mutacion: bool,
    sonda: bool,
    juez: bool,
    revisor: bool,
}

fn fuentes_en_bloque(v: &Veredicto, defecto: &DefectoReal) -> FuentesEnBloque {
    let mut en = FuentesEnBloque::default();
    for h in v.hallazgos.iter().filter(|h| dentro_del_bloque(h, defecto)) {
        match &h.fuente {
            Fuente::Sonda(nombre) if nombre.as_str() == SONDA_MUTACION => en.mutacion = true,
            Fuente::Sonda(_) => en.sonda = true,
            Fuente::Juez { .. } => en.juez = true,
            Fuente::Revisor { .. } if es_revisor_valido(h) => en.revisor = true,
            Fuente::Revisor { .. } => {}
        }
    }
    en
}

/// Cuenta, sobre los bloques con hallazgo del revisor, los que tienen uno en un trozo que el ruteo saltaría.
#[derive(Default)]
struct RuteoRevisor {
    bloques_con_revisor: u32,
    en_saltado: u32,
    /// Hay un bloque con hallazgo del revisor cuyo veredicto no trae `revisar_todo`.
    sin_revisar_todo: bool,
}

impl RuteoRevisor {
    fn cuenta(&mut self, v: &Veredicto, defecto: &DefectoReal) {
        let hallazgos: Vec<&Hallazgo> = v
            .hallazgos
            .iter()
            .filter(|h| es_revisor_valido(h) && dentro_del_bloque(h, defecto))
            .collect();
        if hallazgos.is_empty() {
            return;
        }
        self.bloques_con_revisor += 1;
        let Some(cobertura) = v.cobertura_revisor.as_ref().filter(|c| c.revisar_todo) else {
            self.sin_revisar_todo = true;
            return;
        };
        let saltado = hallazgos.iter().any(|h| {
            cobertura.trozos.iter().any(|t| {
                t.ruteo_saltaria
                    && normaliza(&t.archivo) == normaliza(&h.archivo)
                    && t.desde <= h.linea
                    && h.linea <= t.hasta
            })
        });
        if saltado {
            self.en_saltado += 1;
        }
    }

    fn metrica(&self) -> Metrica {
        if self.bloques_con_revisor == 0 {
            Metrica::sin_medir(MOTIVO_SIN_BLOQUE_REVISOR)
        } else if self.sin_revisar_todo {
            Metrica::sin_medir(MOTIVO_SIN_REVISAR_TODO)
        } else {
            Metrica::fraccion(self.en_saltado, self.bloques_con_revisor, None)
        }
    }
}

/// `true` si algún hallazgo descartado cae en el mismo archivo y a no más de `TOLERANCIA_LINEAS` del rango.
/// Solo informa: no cuenta para `encuentra`.
fn descartado_cerca(v: &Veredicto, defecto: &DefectoReal) -> bool {
    let archivo = normaliza(&defecto.archivo);
    v.hallazgos_descartados.iter().any(|h| {
        normaliza(&h.archivo) == archivo && distancia(defecto, h.linea) <= TOLERANCIA_LINEAS
    })
}

/// `Some(true)` si el `test` del defecto está en `ocultos_fallidos` o `contrato_fallidos`. `None` sin `test`.
/// Un test inestable no es rojo: ver `test_inestable`. Cuenta para `recall` y `recall_test`.
fn test_rojo(v: &Veredicto, defecto: &DefectoReal) -> Option<bool> {
    let test = defecto.test.as_deref()?;
    let en_lista = |lista: &[String]| lista.iter().any(|t| t == test);
    Some(en_lista(&v.ocultos_fallidos) || en_lista(&v.contrato_fallidos))
}

/// `true` si el `test` del defecto está en `inestables` o `inestables_contrato`. No cuenta como rojo.
fn test_inestable(v: &Veredicto, defecto: &DefectoReal) -> bool {
    let Some(test) = defecto.test.as_deref() else {
        return false;
    };
    let en_lista = |lista: &[String]| lista.iter().any(|t| t == test);
    en_lista(&v.inestables) || en_lista(&v.inestables_contrato)
}

/// `true` si la evidencia de algún ítem cita el archivo del defecto a `TOLERANCIA_LINEAS` líneas o menos del rango.
/// Las citas que no tienen la forma `archivo:linea` se ignoran.
fn en_evidencia(v: &Veredicto, defecto: &DefectoReal) -> bool {
    let archivo = normaliza(&defecto.archivo);
    v.puntajes
        .iter()
        .flat_map(|p| p.items.iter())
        .flat_map(|n| n.evidencia.iter())
        .filter_map(|cita| cita.rsplit_once(':'))
        .any(|(ruta, linea)| {
            let Ok(linea) = linea.trim().parse::<u32>() else {
                return false;
            };
            normaliza(ruta) == archivo && distancia(defecto, linea) <= TOLERANCIA_LINEAS
        })
}

/// Hallazgo del mismo archivo con menor distancia al rango del defecto. En empate, gana el primero de `v.hallazgos`.
fn hallazgo_mas_cercano(v: &Veredicto, defecto: &DefectoReal) -> Option<HallazgoCercano> {
    let archivo = normaliza(&defecto.archivo);
    v.hallazgos
        .iter()
        .filter(|h| normaliza(&h.archivo) == archivo)
        .min_by_key(|h| distancia(defecto, h.linea))
        .map(|h| HallazgoCercano {
            linea: h.linea,
            fuente: h.fuente.clone(),
            distancia: distancia(defecto, h.linea),
        })
}

fn normaliza(ruta: &str) -> &str {
    ruta.trim_start_matches("./")
}

/// Default de las métricas que no están en un `validez.json` viejo: sin medir, con motivo.
fn metrica_sin_medir_vieja() -> Metrica {
    Metrica::sin_medir("validez.json anterior: métrica no medida")
}

impl Metrica {
    /// Métrica sin medir: sin valor, sin casos y con el motivo.
    fn sin_medir(motivo: &str) -> Metrica {
        Metrica {
            valor: None,
            casos: 0,
            aciertos: None,
            umbral: None,
            cumple: None,
            motivo: Some(motivo.to_string()),
        }
    }

    /// Fracción de aciertos. Con `umbral`, cumple si la fracción llega a él.
    fn fraccion(aciertos: u32, casos: u32, umbral: Option<f32>) -> Metrica {
        let valor = aciertos as f32 / casos as f32;
        Metrica {
            valor: Some(valor),
            casos,
            aciertos: Some(aciertos),
            umbral,
            cumple: umbral.map(|u| valor >= u),
            motivo: None,
        }
    }
}

impl Kappa {
    fn sin_medir(clave: &str, umbral: Option<f32>, motivo: &str) -> Kappa {
        Kappa {
            clave: clave.to_string(),
            valor: None,
            casos: 0,
            umbral,
            cumple: None,
            motivo: Some(motivo.to_string()),
        }
    }

    fn de_pares(clave: &str, pares: &[(f64, f64)], umbral: Option<f32>) -> Kappa {
        match kappa_ponderado(pares) {
            Ok(k) => Kappa {
                clave: clave.to_string(),
                valor: Some(k as f32),
                casos: pares.len() as u32,
                umbral,
                cumple: umbral.map(|u| k as f32 >= u),
                motivo: None,
            },
            Err(motivo) => Kappa {
                casos: pares.len() as u32,
                ..Kappa::sin_medir(clave, umbral, motivo)
            },
        }
    }
}

fn kappas_dimension_sin_medir(motivo: &str) -> Vec<Kappa> {
    TODAS_LAS_DIMENSIONES
        .iter()
        .map(|d| Kappa::sin_medir(d.clave(), Some(UMBRAL_KAPPA), motivo))
        .collect()
}

/// Caché de veredictos por (tarea, ruta): cada repo se evalúa una sola vez.
/// Cada evaluación nueva se guarda en `veredictos`, la carpeta de veredictos de los casos.
struct Evaluaciones<'a> {
    evaluador: &'a dyn Fn(&Path, &str) -> Result<Veredicto, ErrorOraculo>,
    cache: BTreeMap<(String, PathBuf), Veredicto>,
    veredictos: PathBuf,
    /// Con `--reusar-veredictos`: un veredicto guardado en `veredictos/` reemplaza a la evaluación.
    reusar: bool,
    /// Pedidos del revisor por cupo sin respuesta (Tarea 195, parte 3). Con ellos, la medición no sale.
    pendientes: BTreeSet<String>,
    /// Carpeta del cupo donde están los pedidos pendientes.
    dir_pendientes: Option<PathBuf>,
}

impl Evaluaciones<'_> {
    fn veredicto(&mut self, tarea: &str, ruta: &Path) -> Result<Veredicto, ErrorOraculo> {
        let clave = (tarea.to_string(), ruta.to_path_buf());
        if let Some(v) = self.cache.get(&clave) {
            return Ok(v.clone());
        }
        if self.reusar
            && let Some(v) = leer_veredicto_guardado(&self.veredictos, ruta)?
        {
            self.cache.insert(clave, v.clone());
            return Ok(v);
        }
        let v = match (self.evaluador)(ruta, tarea) {
            Ok(v) => {
                guardar_veredicto(&self.veredictos, ruta, &v)?;
                v
            }
            // Pendientes del cupo con su veredicto armado: se suman y el veredicto sigue en memoria. No se guarda,
            // así la próxima pasada evalúa de nuevo con las respuestas que falten.
            Err(ErrorOraculo::Pendientes {
                claves,
                dir,
                veredicto: Some(v),
            }) => {
                self.pendientes.extend(claves);
                self.dir_pendientes = Some(dir);
                *v
            }
            Err(e) => return Err(e),
        };
        self.cache.insert(clave, v.clone());
        Ok(v)
    }
}

/// Error `Pendientes` si la medición dejó pedidos del revisor sin respuesta: se evaluó todo y la medida no sale.
fn cerrar_pendientes(ev: &Evaluaciones) -> Result<(), ErrorOraculo> {
    if ev.pendientes.is_empty() {
        return Ok(());
    }
    Err(ErrorOraculo::Pendientes {
        claves: ev.pendientes.iter().cloned().collect(),
        dir: ev.dir_pendientes.clone().unwrap_or_default(),
        veredicto: None,
    })
}

/// Dónde queda el veredicto de `ruta`: `<carpeta>/<nombre del clon>.json`.
fn ruta_del_veredicto(carpeta: &Path, ruta: &Path) -> PathBuf {
    carpeta.join(format!("{}.json", nombre_del_clon(ruta)))
}

/// Lee el veredicto guardado de `ruta`, si existe. Sin archivo da `None`. Un archivo que no se puede
/// leer o no parsea da error con su ruta: no se evalúa en su lugar.
fn leer_veredicto_guardado(carpeta: &Path, ruta: &Path) -> Result<Option<Veredicto>, ErrorOraculo> {
    let archivo = ruta_del_veredicto(carpeta, ruta);
    let texto = match fs::read_to_string(&archivo) {
        Ok(texto) => texto,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(ErrorOraculo::Infra(format!(
                "leer el veredicto {}: {e}",
                archivo.display()
            )));
        }
    };
    serde_json::from_str::<Veredicto>(&texto)
        .map(Some)
        .map_err(|e| {
            ErrorOraculo::Uso(format!(
                "veredicto ilegible {}: {e}; bórralo o evalúa sin --reusar-veredictos",
                archivo.display()
            ))
        })
}

/// Escribe el veredicto de `ruta` en `<carpeta>/<nombre>.json`, de forma atómica.
fn guardar_veredicto(carpeta: &Path, ruta: &Path, v: &Veredicto) -> Result<(), ErrorOraculo> {
    fs::create_dir_all(carpeta).map_err(|e| io_infra("crear la carpeta de veredictos", &e))?;
    let texto = serde_json::to_string_pretty(v)
        .map_err(|e| ErrorOraculo::Infra(format!("serializar el veredicto: {e}")))?;
    let destino = ruta_del_veredicto(carpeta, ruta);
    let mut temporal = tempfile::NamedTempFile::new_in(carpeta)
        .map_err(|e| io_infra("crear el temporal del veredicto", &e))?;
    temporal
        .write_all(format!("{texto}\n").as_bytes())
        .map_err(|e| io_infra("escribir el veredicto", &e))?;
    temporal
        .as_file()
        .sync_all()
        .map_err(|e| io_infra("escribir el veredicto", &e))?;
    temporal
        .persist(&destino)
        .map_err(|e| io_infra("guardar el veredicto", &e.error))?;
    Ok(())
}

/// Nombre del clon: el último componente de `ruta`. Un paquete ciego usa el id de su carpeta padre.
fn nombre_del_clon(ruta: &Path) -> String {
    let nombre = nombre_de(ruta);
    match ruta.parent() {
        Some(padre) if nombre == "repo" => nombre_de(padre),
        _ => nombre,
    }
}

fn nombre_de(ruta: &Path) -> String {
    ruta.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// Mide la exactitud de orden y la de orden común, y devuelve un `DetallePar` por par, en el orden de
/// `orden.toml`.
fn medir_orden(
    casos: &Path,
    pares: Option<&[ParOrden]>,
    ev: &mut Evaluaciones,
) -> Result<(Metrica, Metrica, Vec<DetallePar>), ErrorOraculo> {
    let Some(pares) = pares else {
        let motivo = "falta orden.toml: sin pares de orden conocido";
        return Ok((
            Metrica::sin_medir(motivo),
            Metrica::sin_medir(motivo),
            Vec::new(),
        ));
    };
    if pares.is_empty() {
        let motivo = "orden.toml no tiene pares";
        return Ok((
            Metrica::sin_medir(motivo),
            Metrica::sin_medir(motivo),
            Vec::new(),
        ));
    }
    let mut aciertos = 0;
    let mut aciertos_comun = 0;
    let mut detalle = Vec::with_capacity(pares.len());
    for par in pares {
        let mejor = ev.veredicto(&par.tarea, &casos.join(&par.mejor))?;
        let peor = ev.veredicto(&par.tarea, &casos.join(&par.peor))?;
        let (acierto, criterio) = ordena(&mejor, &peor);
        if acierto {
            aciertos += 1;
        }
        if ordena_comun(&mejor, &peor) {
            aciertos_comun += 1;
        }
        detalle.push(DetallePar {
            tarea: par.tarea.clone(),
            mejor: par.mejor.clone(),
            peor: par.peor.clone(),
            acierto,
            decision_mejor: decision_de(&mejor),
            decision_peor: decision_de(&peor),
            global_mejor: mejor.global,
            global_peor: peor.global,
            completitud_mejor: completitud_de(&mejor),
            completitud_peor: completitud_de(&peor),
            criterio: criterio.to_string(),
        });
    }
    let total = pares.len() as u32;
    let metrica = Metrica::fraccion(aciertos, total, Some(UMBRAL_ORDEN));
    let metrica_comun = Metrica::fraccion(aciertos_comun, total, None);
    Ok((metrica, metrica_comun, detalle))
}

/// Mide el recall. Devuelve `recall` (hallazgo por línea o test rojo), `recall_linea`, `recall_test` y un
/// `DetalleDefecto` por defecto, en el orden de `defectos.toml`.
fn medir_recall(
    casos: &Path,
    defectos: Option<&[DefectoReal]>,
    ev: &mut Evaluaciones,
    huella_aprobada: Option<&str>,
) -> Result<MedidaRecall, ErrorOraculo> {
    let Some(defectos) = defectos else {
        return Ok(recall_sin_medir("falta defectos.toml: sin defectos reales"));
    };
    if defectos.is_empty() {
        return Ok(recall_sin_medir("defectos.toml no tiene defectos"));
    }
    let mut encontrados = 0;
    let mut en_linea = 0;
    let mut en_test = 0;
    let mut por_fuente = [0u32; 4];
    let mut ruteo = RuteoRevisor::default();
    let mut detalle = Vec::with_capacity(defectos.len());
    for defecto in defectos {
        let v = ev.veredicto(&defecto.tarea, &casos.join(&defecto.repo))?;
        let abierta = compuerta_abierta(&v, huella_aprobada);
        let encontrado = encuentra(&v, defecto, abierta);
        let rojo = test_rojo(&v, defecto);
        let en_rojo = rojo == Some(true);
        if encontrado || en_rojo {
            encontrados += 1;
        }
        en_linea += u32::from(encontrado);
        en_test += u32::from(en_rojo);
        let en_bloque = fuentes_en_bloque(&v, defecto);
        for (cuenta, marca) in por_fuente.iter_mut().zip([
            en_bloque.mutacion,
            en_bloque.sonda,
            en_bloque.juez,
            en_bloque.revisor,
        ]) {
            *cuenta += u32::from(marca);
        }
        ruteo.cuenta(&v, defecto);
        detalle.push(DetalleDefecto {
            tarea: defecto.tarea.clone(),
            repo: defecto.repo.clone(),
            archivo: defecto.archivo.clone(),
            linea: defecto.linea,
            encontrado,
            en_evidencia: en_evidencia(&v, defecto),
            descartado_cerca: descartado_cerca(&v, defecto),
            hallazgo_cercano: hallazgo_mas_cercano(&v, defecto),
            test: defecto.test.clone(),
            test_rojo: rojo,
            test_inestable: test_inestable(&v, defecto),
            sonda_sin_veredicto: v.estado == Estado::SinVeredicto,
        });
    }
    let total = defectos.len() as u32;
    let [mutacion, sonda, juez, revisor] = por_fuente;
    Ok(MedidaRecall {
        recall: Metrica::fraccion(encontrados, total, Some(UMBRAL_RECALL)),
        recall_linea: Metrica::fraccion(en_linea, total, None),
        recall_test: Metrica::fraccion(en_test, total, None),
        detalle,
        por_fuente: RecallPorFuente {
            mutacion: Metrica::fraccion(mutacion, total, None),
            sonda: Metrica::fraccion(sonda, total, None),
            juez: Metrica::fraccion(juez, total, None),
            revisor: Metrica::fraccion(revisor, total, None),
        },
        perdido_por_ruteo: ruteo.metrica(),
    })
}

/// Las medidas de recall sin medir, con el mismo motivo. Solo `recall` lleva umbral.
fn recall_sin_medir(motivo: &str) -> MedidaRecall {
    MedidaRecall {
        recall: Metrica {
            umbral: Some(UMBRAL_RECALL),
            ..Metrica::sin_medir(motivo)
        },
        recall_linea: Metrica::sin_medir(motivo),
        recall_test: Metrica::sin_medir(motivo),
        detalle: Vec::new(),
        por_fuente: RecallPorFuente {
            mutacion: Metrica::sin_medir(motivo),
            sonda: Metrica::sin_medir(motivo),
            juez: Metrica::sin_medir(motivo),
            revisor: Metrica::sin_medir(motivo),
        },
        perdido_por_ruteo: Metrica::sin_medir(motivo),
    }
}

/// Medidas de `defectos.toml` que salen de un solo recorrido: el recall y sus variantes.
struct MedidaRecall {
    recall: Metrica,
    recall_linea: Metrica,
    recall_test: Metrica,
    detalle: Vec<DetalleDefecto>,
    por_fuente: RecallPorFuente,
    perdido_por_ruteo: Metrica,
}

/// Mide los controles y los pares de `orden.toml` con los hallazgos del revisor (no previos, severidad >= 2).
/// Un control es el lado `mejor` de un par; se cuenta una vez por (tarea, `mejor`).
fn medir_revisor_en_pares(
    casos: &Path,
    pares: Option<&[ParOrden]>,
    ev: &mut Evaluaciones,
) -> Result<(FpControlRevisor, OrdenRevisor), ErrorOraculo> {
    let Some(pares) = pares else {
        return Ok((fp_control_revisor_vacio(), orden_revisor_vacio()));
    };
    let mut fp = fp_control_revisor_vacio();
    let mut vistos: BTreeSet<(&str, &str)> = BTreeSet::new();
    for par in pares {
        if !vistos.insert((par.tarea.as_str(), par.mejor.as_str())) {
            continue;
        }
        let mejor = ev.veredicto(&par.tarea, &casos.join(&par.mejor))?;
        let severidad_maxima = mejor
            .hallazgos
            .iter()
            .filter(|h| es_revisor_valido(h))
            .map(|h| h.severidad)
            .max();
        fp.controles += 1;
        if severidad_maxima >= Some(2) {
            fp.con_severidad_2_o_mas += 1;
        }
        if severidad_maxima >= Some(3) {
            fp.con_severidad_3 += 1;
        }
    }
    let mut orden = orden_revisor_vacio();
    for par in pares {
        let mejor = ev.veredicto(&par.tarea, &casos.join(&par.mejor))?;
        let peor = ev.veredicto(&par.tarea, &casos.join(&par.peor))?;
        match cuenta_revisor(&peor).cmp(&cuenta_revisor(&mejor)) {
            Ordering::Greater => orden.bien += 1,
            Ordering::Less => orden.invertidos += 1,
            Ordering::Equal => orden.empates += 1,
        }
    }
    Ok((fp, orden))
}

/// Hallazgos del revisor válidos de `v`: los que cuentan en `orden_revisor` y en los controles.
fn cuenta_revisor(v: &Veredicto) -> u32 {
    v.hallazgos.iter().filter(|h| es_revisor_valido(h)).count() as u32
}

/// Pares de `orden.toml` cuyo `peor` tiene bloques: `(k, n)`, con `k` los que tienen un hallazgo del revisor
/// válido de severidad >= `severidad_minima` dentro de alguno de sus bloques, y `n` los que tienen bloques.
fn pares_con_bloque_revisor(
    casos: &Path,
    pares: Option<&[ParOrden]>,
    defectos: Option<&[DefectoReal]>,
    severidad_minima: u8,
    ev: &mut Evaluaciones,
) -> Result<(u32, u32), ErrorOraculo> {
    let (Some(pares), Some(defectos)) = (pares, defectos) else {
        return Ok((0, 0));
    };
    let mut k = 0;
    let mut n = 0;
    for par in pares {
        let bloques: Vec<&DefectoReal> = defectos
            .iter()
            .filter(|d| d.tarea == par.tarea && d.repo == par.peor)
            .collect();
        if bloques.is_empty() {
            continue;
        }
        n += 1;
        let mut con_hallazgo = false;
        for bloque in bloques {
            let v = ev.veredicto(&bloque.tarea, &casos.join(&bloque.repo))?;
            con_hallazgo |= v.hallazgos.iter().any(|h| {
                es_revisor_valido(h)
                    && h.severidad >= severidad_minima
                    && dentro_del_bloque(h, bloque)
            });
        }
        k += u32::from(con_hallazgo);
    }
    Ok((k, n))
}

/// Cota superior de Wilson de la tasa de `k` de `n`: `1 - cota inferior de los que no son `k``. Con `n` = 0, es 1.
fn cota_superior(k: u32, n: u32) -> f64 {
    1.0 - wilson_inferior(n.saturating_sub(k), n)
}

/// Si `huella` es la del revisor por cupo, `cupo:<alias>`, con cualquier foco. Los alias son `alias` (el de
/// `--revisor-cupo`, si hay) y los de Claude: haiku, sonnet y opus. Es un hash: el modelo no se puede leer de él.
fn es_huella_de_cupo(huella: &str, alias: Option<&str>) -> bool {
    const FIJOS: [&str; 3] = ["haiku", "sonnet", "opus"];
    const FOCOS: [FocosRevisor; 3] = [
        FocosRevisor::Ruteo,
        FocosRevisor::General,
        FocosRevisor::Cuatro,
    ];
    let aliases = alias.into_iter().chain(FIJOS);
    for a in aliases {
        for f in FOCOS {
            if huella_del_revisor_con(&format!("cupo:{a}"), f) == huella {
                return true;
            }
        }
    }
    false
}

/// Huella del revisor común a los veredictos que la traen. Error con el motivo si no hay ninguna o hay dos
/// distintas.
fn huella_comun(ev: &Evaluaciones) -> Result<String, String> {
    let distintas: BTreeSet<&str> = ev
        .cache
        .values()
        .filter_map(|v| v.huella_revisor.as_deref())
        .collect();
    let unicas: Vec<&str> = distintas.into_iter().collect();
    match unicas.as_slice() {
        [unica] => Ok((*unica).to_string()),
        [] => Err("ningún veredicto trae huella_revisor: el revisor no corrió".into()),
        _ => Err("los veredictos traen huellas de revisor distintas".into()),
    }
}

/// Mide la calibración del revisor con el evaluador dado y aplica los tres cortes. No escribe nada.
/// `alias_cupo` es el alias de `--revisor-cupo`, si se usó: sirve para reconocer la huella del cupo.
fn calibrar_con(
    casos: &Path,
    evaluador: &dyn Fn(&Path, &str) -> Result<Veredicto, ErrorOraculo>,
    reusar_veredictos: bool,
    solo_revisor: bool,
    alias_cupo: Option<&str>,
) -> Result<CalibracionRevisor, ErrorOraculo> {
    let mut ev = nueva_evaluacion(casos, evaluador, reusar_veredictos)?;
    // La calibración no depende de la compuerta: se mide sin ella.
    let validez = validar_nucleo(casos, &mut ev, None, solo_revisor)?;
    let pares = leer_orden(casos)?;
    let defectos = leer_defectos(casos)?;
    let (k_par, n_par) =
        pares_con_bloque_revisor(casos, pares.as_deref(), defectos.as_deref(), 2, &mut ev)?;
    let (k_par_3, n_par_3) =
        pares_con_bloque_revisor(casos, pares.as_deref(), defectos.as_deref(), 3, &mut ev)?;
    cerrar_pendientes(&ev)?;

    let fp = fp_control_medida(
        validez.fp_control_revisor.con_severidad_3,
        validez.fp_control_revisor.controles,
    );
    let recall_par_medida = |k: u32, n: u32| {
        let cota = wilson_inferior(k, n);
        CotaMedida {
            k,
            n,
            cota,
            corte: CORTE_RECALL_PAR_INFERIOR,
            cumple: cota >= CORTE_RECALL_PAR_INFERIOR,
        }
    };
    let recall_par = recall_par_medida(k_par, n_par);
    let recall_par_3 = recall_par_medida(k_par_3, n_par_3);
    let orden = {
        let bien = validez.orden_revisor.bien;
        let n = bien + validez.orden_revisor.invertidos;
        let cota = wilson_inferior(bien, n);
        CotaMedida {
            k: bien,
            n,
            cota,
            corte: CORTE_ORDEN_INFERIOR,
            cumple: cota > CORTE_ORDEN_INFERIOR,
        }
    };

    let mut motivos = Vec::new();
    let huella = match huella_comun(&ev) {
        Ok(huella) => {
            if es_huella_de_cupo(&huella, alias_cupo) {
                motivos.push("calibración por cupo: el final corre por API (P152 a)".to_string());
            }
            huella
        }
        Err(motivo) => {
            motivos.push(motivo);
            String::new()
        }
    };
    let lados_con_fallo = ev
        .cache
        .values()
        .filter(|v| {
            v.cobertura_revisor.as_ref().is_some_and(|c| {
                c.trozos
                    .iter()
                    .any(|t| t.estado == EstadoTrozo::SaltadoPorFallo)
            })
        })
        .count();
    if lados_con_fallo > 0 {
        motivos.push(format!(
            "el modelo falló en {lados_con_fallo} lados: trozos saltados por fallo"
        ));
    }
    let lados_con_tope = ev
        .cache
        .values()
        .filter(|v| {
            v.cobertura_revisor.as_ref().is_some_and(|c| {
                c.trozos
                    .iter()
                    .any(|t| t.estado == EstadoTrozo::SaltadoPorTope)
            })
        })
        .count();
    if lados_con_tope > 0 {
        motivos.push(format!(
            "el tope por lado cortó {lados_con_tope} lados: trozos saltados por tope"
        ));
    }
    if !fp.cumple {
        motivos.push(format!(
            "fp_control_severidad_3: cota superior {:.3} supera {CORTE_FP_CONTROL_SUPERIOR}",
            fp.cota
        ));
    }
    if !recall_par.cumple {
        motivos.push(format!(
            "recall_par_severidad_2: cota inferior {:.3} no llega a {CORTE_RECALL_PAR_INFERIOR}",
            recall_par.cota
        ));
    }
    if !recall_par_3.cumple {
        motivos.push(format!(
            "recall_par_severidad_3: cota inferior {:.3} no llega a {CORTE_RECALL_PAR_INFERIOR}",
            recall_par_3.cota
        ));
    }
    if !orden.cumple {
        motivos.push(format!(
            "orden: cota inferior {:.3} no supera {CORTE_ORDEN_INFERIOR}",
            orden.cota
        ));
    }
    let pasa = motivos.is_empty();
    Ok(CalibracionRevisor {
        huella,
        n: pares.as_ref().map_or(0, |p| p.len() as u32),
        fp_control_severidad_3: fp,
        recall_par_severidad_2: recall_par,
        recall_par_severidad_3: recall_par_3,
        orden,
        pasa,
        motivo: (!pasa).then(|| motivos.join("; ")),
    })
}

/// Cota del control de severidad 3: la superior debe ser <= `CORTE_FP_CONTROL_SUPERIOR`.
fn fp_control_medida(k: u32, n: u32) -> CotaMedida {
    let cota = cota_superior(k, n);
    CotaMedida {
        k,
        n,
        cota,
        corte: CORTE_FP_CONTROL_SUPERIOR,
        cumple: cota <= CORTE_FP_CONTROL_SUPERIOR,
    }
}

/// Escribe la calibración en `<home>/calibracion-revisor.json`, de forma atómica (como `guardar_veredicto`).
fn escribir_calibracion_en(home: &Path, cal: &CalibracionRevisor) -> Result<(), ErrorOraculo> {
    fs::create_dir_all(home).map_err(|e| io_infra("crear ROOT_HOME", &e))?;
    let texto = serde_json::to_string_pretty(cal)
        .map_err(|e| ErrorOraculo::Infra(format!("serializar la calibración: {e}")))?;
    let mut temporal = tempfile::NamedTempFile::new_in(home)
        .map_err(|e| io_infra("crear el temporal de la calibración", &e))?;
    temporal
        .write_all(format!("{texto}\n").as_bytes())
        .map_err(|e| io_infra("escribir la calibración", &e))?;
    temporal
        .as_file()
        .sync_all()
        .map_err(|e| io_infra("escribir la calibración", &e))?;
    temporal
        .persist(home.join(ARCHIVO_CALIBRACION_REVISOR))
        .map_err(|e| io_infra("guardar la calibración", &e.error))?;
    Ok(())
}

/// `validar --calibrar-revisor`: mide el revisor con `--revisor`/`--revisor-todo` y escribe la calibración en
/// `ROOT_HOME`. Con `reusar_veredictos`, lee los veredictos guardados y no llama al evaluador.
pub fn calibrar_revisor(
    casos: &Path,
    reusar_veredictos: bool,
    revisor: bool,
    revisor_todo: bool,
) -> Result<CalibracionRevisor, ErrorOraculo> {
    calibrar_revisor_en(
        casos,
        reusar_veredictos,
        revisor,
        revisor_todo,
        &config::root_home(),
    )
}

/// Como `calibrar_revisor`, con `home` como `ROOT_HOME`.
pub fn calibrar_revisor_en(
    casos: &Path,
    reusar_veredictos: bool,
    revisor: bool,
    revisor_todo: bool,
    home: &Path,
) -> Result<CalibracionRevisor, ErrorOraculo> {
    let opciones = OpcionesOraculo {
        revisor,
        revisor_todo,
        ..OpcionesOraculo::default()
    };
    calibrar_revisor_con_opciones_en(casos, reusar_veredictos, &opciones, home)
}

/// Como `calibrar_revisor`, con las opciones que se le pasen (`validar --calibrar-revisor --solo-revisor`).
/// Usa la `ROOT_HOME` de la configuración.
pub fn calibrar_revisor_con_opciones(
    casos: &Path,
    reusar_veredictos: bool,
    opciones: &OpcionesOraculo,
) -> Result<CalibracionRevisor, ErrorOraculo> {
    calibrar_revisor_con_opciones_en(casos, reusar_veredictos, opciones, &config::root_home())
}

/// Como `calibrar_revisor_con_opciones`, con `home` como `ROOT_HOME`. Con `solo_revisor`, la medida del orden
/// y de los paquetes sale sin medir, como en `validar --solo-revisor`.
pub fn calibrar_revisor_con_opciones_en(
    casos: &Path,
    reusar_veredictos: bool,
    opciones: &OpcionesOraculo,
    home: &Path,
) -> Result<CalibracionRevisor, ErrorOraculo> {
    let cal = calibrar_con(
        casos,
        &|ruta: &Path, tarea: &str| evaluar_por_nombre_con(tarea, ruta, opciones),
        reusar_veredictos,
        opciones.solo_revisor,
        opciones.revisor_cupo.as_ref().map(|c| c.modelo.as_str()),
    )?;
    escribir_calibracion_en(home, &cal)?;
    Ok(cal)
}

/// Un paquete a ciegas ya evaluado por Root, con el formulario del usuario si lo hay.
struct Paquete {
    id: String,
    veredicto: Veredicto,
    formulario: Option<Formulario>,
}

impl Paquete {
    fn orden(&self) -> Option<u32> {
        self.formulario.as_ref().and_then(|f| f.orden)
    }
}

struct Formulario {
    decision: Option<Decision>,
    orden: Option<u32>,
    items: Vec<ItemFormulario>,
}

struct ItemFormulario {
    id: String,
    dimension: Dimension,
    nivel: Option<u8>,
}

/// Lee `casos/ciego/clave.toml` y evalúa cada paquete. `None` si no hay clave.
fn leer_paquetes(
    casos: &Path,
    ev: &mut Evaluaciones,
    avisos: &mut Vec<String>,
) -> Result<Option<Vec<Paquete>>, ErrorOraculo> {
    let carpeta = casos.join(CARPETA_CIEGO);
    let Some(texto) = leer_opcional(&carpeta.join(ARCHIVO_CLAVE))? else {
        return Ok(None);
    };
    let clave: ArchivoClave = toml::from_str(&texto)
        .map_err(|e| ErrorOraculo::Uso(format!("clave.toml inválida: {e}")))?;
    let mut ids = BTreeSet::new();
    let mut paquetes = Vec::new();
    for c in clave.paquete {
        let id_limpio = !c.id.is_empty() && c.id.chars().all(|ch| ch.is_ascii_alphanumeric());
        if !id_limpio || !ids.insert(c.id.clone()) {
            return Err(ErrorOraculo::Uso(format!(
                "clave.toml: id inválido o repetido '{}'",
                c.id
            )));
        }
        if c.tarea.trim().is_empty() || c.origen.trim().is_empty() || c.repo.trim().is_empty() {
            return Err(ErrorOraculo::Uso(format!(
                "clave.toml: el paquete {} necesita tarea, origen y repo",
                c.id
            )));
        }
        let dir = carpeta.join(&c.id);
        let veredicto = ev.veredicto(&c.tarea, &dir.join(CARPETA_REPO))?;
        let formulario = match leer_opcional(&dir.join(ARCHIVO_FORMULARIO))? {
            Some(texto) => Some(parsear_formulario(&texto, &c.id)?),
            None => {
                avisos.push(format!("falta el formulario del paquete {}", c.id));
                None
            }
        };
        paquetes.push(Paquete {
            id: c.id,
            veredicto,
            formulario,
        });
    }
    Ok(Some(paquetes))
}

/// Mide el acuerdo en la decisión (decisión 13). Entran los paquetes con decisión del usuario que Root también
/// decidió (`SinDecision` o sin informe no cuentan). Cumple con 5 de 6 acuerdos y al menos `PAQUETES_MINIMOS`
/// paquetes decididos.
fn medir_decision(paquetes: &[Paquete], avisos: &mut Vec<String>) -> Metrica {
    let con_usuario: Vec<(&Paquete, Decision)> = paquetes
        .iter()
        .filter_map(|p| {
            p.formulario
                .as_ref()
                .and_then(|f| f.decision)
                .map(|d| (p, d))
        })
        .collect();
    if con_usuario.is_empty() {
        return Metrica::sin_medir("ningún formulario tiene decisión");
    }
    let decididos: Vec<(Decision, Decision)> = con_usuario
        .iter()
        .filter_map(|(p, du)| match decision_de(&p.veredicto) {
            Some(Decision::SinDecision) | None => None,
            Some(dr) => Some((*du, dr)),
        })
        .collect();
    let sin_root = con_usuario.len() - decididos.len();
    if sin_root > 0 {
        avisos.push(format!(
            "acuerdo en la decisión: {sin_root} paquetes con decisión del usuario y sin decisión de Root; no entran"
        ));
    }
    if decididos.is_empty() {
        return Metrica::sin_medir("Root no decidió ningún paquete");
    }
    let casos = decididos.len();
    let aciertos = decididos.iter().filter(|(du, dr)| du == dr).count();
    if casos < PAQUETES_MINIMOS {
        avisos.push(format!(
            "acuerdo en la decisión: hay {casos} paquetes decididos; el mínimo es {PAQUETES_MINIMOS}"
        ));
    }
    Metrica {
        valor: Some(aciertos as f32 / casos as f32),
        casos: casos as u32,
        aciertos: Some(aciertos as u32),
        umbral: None,
        cumple: Some(
            casos >= PAQUETES_MINIMOS
                && aciertos * ACUERDOS_MINIMOS_DENOMINADOR >= casos * ACUERDOS_MINIMOS_NUMERADOR,
        ),
        motivo: None,
    }
}

/// Motivo fijo del kappa de Eficiencia: esa dimensión se valida con commits reales, no con el set gold.
const MOTIVO_EFICIENCIA: &str =
    "Eficiencia se valida con commits reales, no con el set gold (P160 a)";

/// Kappa por dimensión y por ítem (diagnóstico). Por dimensión, un paquete entra si el usuario da nivel a la
/// dimensión y Root tiene valor en ella. Por ítem, un par entra si el usuario y Root dan nivel al ítem.
/// Eficiencia no entra en ninguno de los dos.
fn medir_kappas(
    paquetes: &[Paquete],
    rubricas: &[Rubrica],
    avisos: &mut Vec<String>,
) -> (Vec<Kappa>, Vec<Kappa>) {
    let mut por_item: BTreeMap<String, (Dimension, Vec<(f64, f64)>)> = BTreeMap::new();
    for p in paquetes {
        let Some(f) = &p.formulario else {
            continue;
        };
        let (mut sin_usuario, mut sin_root) = (0, 0);
        for it in f
            .items
            .iter()
            .filter(|it| it.dimension != Dimension::Eficiencia)
        {
            let entrada = por_item
                .entry(it.id.clone())
                .or_insert_with(|| (it.dimension, Vec::new()));
            let Some(nivel_usuario) = it.nivel else {
                sin_usuario += 1;
                continue;
            };
            let Some(nivel_root) = nivel_de(&p.veredicto, &it.id) else {
                sin_root += 1;
                continue;
            };
            entrada
                .1
                .push((f64::from(nivel_usuario), f64::from(nivel_root)));
        }
        if sin_usuario > 0 {
            avisos.push(format!(
                "paquete {}: {sin_usuario} ítems sin nivel; no entran al kappa",
                p.id
            ));
        }
        if sin_root > 0 {
            avisos.push(format!(
                "paquete {}: Root no dio nivel a {sin_root} ítems; no entran al kappa",
                p.id
            ));
        }
    }
    let items = por_item
        .iter()
        .map(|(id, (_, pares))| Kappa::de_pares(id, pares, None))
        .collect();
    let dimensiones = TODAS_LAS_DIMENSIONES
        .iter()
        .map(|&dim| kappa_de_dimension(dim, paquetes, rubricas, avisos))
        .collect();
    (dimensiones, items)
}

/// Kappa de una dimensión: un par por paquete con formulario si el usuario da nivel a la dimensión
/// (`nivel_del_usuario`) y Root tiene valor en ella (`nivel_de_root`). Eficiencia sale sin medir. Con dos o más
/// pares, avisa si un lado no varía: el kappa no puede pasar de 0.
fn kappa_de_dimension(
    dim: Dimension,
    paquetes: &[Paquete],
    rubricas: &[Rubrica],
    avisos: &mut Vec<String>,
) -> Kappa {
    if dim == Dimension::Eficiencia {
        return Kappa::sin_medir(dim.clave(), Some(UMBRAL_KAPPA), MOTIVO_EFICIENCIA);
    }
    let mut pares = Vec::new();
    let (mut sin_usuario, mut sin_root) = (0, 0);
    let mut hay_nivel = false;
    for p in paquetes {
        let Some(f) = &p.formulario else {
            continue;
        };
        hay_nivel |= f
            .items
            .iter()
            .any(|i| i.dimension == dim && i.nivel.is_some());
        let usuario = nivel_del_usuario(f, dim, rubricas);
        let root = nivel_de_root(&p.veredicto, dim);
        if usuario.is_none() {
            sin_usuario += 1;
        }
        if root.is_none() {
            sin_root += 1;
        }
        if let (Some(u), Some(r)) = (usuario, root) {
            pares.push((u, r));
        }
    }
    if hay_nivel && (sin_usuario > 0 || sin_root > 0) {
        avisos.push(format!(
            "kappa {}: {sin_usuario} paquetes sin nivel del usuario, {sin_root} sin valor de Root",
            dim.clave()
        ));
    }
    if pares.len() >= 2 {
        let usuario_fijo = pares.iter().all(|(u, _)| *u == pares[0].0);
        let root_fijo = pares.iter().all(|(_, r)| *r == pares[0].1);
        if usuario_fijo || root_fijo {
            let quien = if usuario_fijo { "el usuario" } else { "Root" };
            avisos.push(format!(
                "kappa {}: {quien} da el mismo nivel en los {} paquetes; el kappa no puede pasar de 0",
                dim.clave(),
                pares.len()
            ));
        }
    }
    Kappa::de_pares(dim.clave(), &pares, Some(UMBRAL_KAPPA))
}

/// Spearman entre el `orden` del usuario (1 es el mejor) y el orden de Root. Root ordena por decisión y
/// luego por el global si todos los paquetes lo tienen, o por la completitud si no.
fn medir_spearman(paquetes: &[Paquete], avisos: &mut Vec<String>) -> Metrica {
    let con_orden: Vec<&Paquete> = paquetes
        .iter()
        .filter(|p| p.orden().is_some() && decision_de(&p.veredicto).is_some())
        .collect();
    if con_orden.len() < 2 {
        return Metrica::sin_medir("menos de dos formularios con orden y veredicto de Root");
    }
    let usa_global = con_orden.iter().all(|p| p.veredicto.global.is_some());
    let mut claves: Vec<(u8, f64)> = Vec::new();
    let mut usuario: Vec<f64> = Vec::new();
    for p in con_orden {
        let Some(decision) = decision_de(&p.veredicto) else {
            continue;
        };
        let score = if usa_global {
            p.veredicto.global.map(f64::from)
        } else {
            completitud_de(&p.veredicto).map(f64::from)
        };
        let Some(score) = score else {
            let que = if usa_global { "global" } else { "completitud" };
            avisos.push(format!(
                "paquete {}: sin {que} de Root; fuera del orden",
                p.id
            ));
            continue;
        };
        claves.push((rango_decision(decision), score));
        // Mayor valor, mejor: el orden del usuario se invierte para que 1 pese más.
        usuario.push(-f64::from(p.orden().unwrap_or(0)));
    }
    if claves.len() < 2 {
        return Metrica::sin_medir("menos de dos paquetes con orden y puntaje de Root");
    }
    let root = posiciones(&claves);
    let posicion_usuario = posiciones(&usuario);
    match spearman(&root, &posicion_usuario) {
        Some(r) => Metrica {
            valor: Some(r as f32),
            casos: claves.len() as u32,
            aciertos: None,
            umbral: None,
            cumple: None,
            motivo: None,
        },
        None => Metrica::sin_medir("el orden no varía: Spearman no está definido"),
    }
}

/// Un formulario ya leído: solo los campos que mide Root.
fn parsear_formulario(texto: &str, id_esperado: &str) -> Result<Formulario, ErrorOraculo> {
    let crudo: FormularioCrudo = toml::from_str(texto).map_err(|e| {
        ErrorOraculo::Uso(format!(
            "formulario del paquete {id_esperado} inválido: {e}"
        ))
    })?;
    if crudo.id != id_esperado {
        return Err(ErrorOraculo::Uso(format!(
            "el formulario de {id_esperado} dice ser de {}",
            crudo.id
        )));
    }
    let decision = match crudo.decision {
        None => None,
        Some(toml::Value::String(s)) if s.is_empty() => None,
        Some(toml::Value::String(s)) => Some(decision_desde(&s, id_esperado)?),
        Some(otro) => {
            return Err(ErrorOraculo::Uso(format!(
                "formulario de {id_esperado}: decision debe ser texto, no {otro}"
            )));
        }
    };
    let orden = match crudo.orden {
        None => None,
        Some(toml::Value::String(s)) if s.is_empty() => None,
        Some(toml::Value::Integer(n)) => {
            let posicion = u32::try_from(n).ok().filter(|p| *p >= 1).ok_or_else(|| {
                ErrorOraculo::Uso(format!(
                    "formulario de {id_esperado}: orden debe ser 1 o más"
                ))
            })?;
            Some(posicion)
        }
        Some(otro) => {
            return Err(ErrorOraculo::Uso(format!(
                "formulario de {id_esperado}: orden debe ser un entero o vacío, no {otro}"
            )));
        }
    };
    let mut items = Vec::new();
    for it in crudo.item {
        let dimension = Dimension::desde_clave(&it.dimension).ok_or_else(|| {
            ErrorOraculo::Uso(format!(
                "formulario de {id_esperado}: dimensión desconocida '{}'",
                it.dimension
            ))
        })?;
        let nivel = match it.nivel {
            None => None,
            Some(toml::Value::String(s)) if s.is_empty() => None,
            Some(toml::Value::Integer(n)) if (0..=i64::from(NIVEL_MAXIMO)).contains(&n) => {
                Some(n as u8)
            }
            Some(otro) => {
                return Err(ErrorOraculo::Uso(format!(
                    "formulario de {id_esperado}: el nivel de {} debe ser 0 a 3 o vacío, no {otro}",
                    it.id
                )));
            }
        };
        items.push(ItemFormulario {
            id: it.id,
            dimension,
            nivel,
        });
    }
    Ok(Formulario {
        decision,
        orden,
        items,
    })
}

fn decision_desde(texto: &str, id: &str) -> Result<Decision, ErrorOraculo> {
    match texto {
        "listo" => Ok(Decision::Listo),
        "no_listo" => Ok(Decision::NoListo),
        "bloqueado" => Ok(Decision::Bloqueado),
        otro => Err(ErrorOraculo::Uso(format!(
            "formulario de {id}: decision '{otro}' no existe; use listo, no_listo o bloqueado"
        ))),
    }
}

fn leer_orden(casos: &Path) -> Result<Option<Vec<ParOrden>>, ErrorOraculo> {
    let Some(texto) = leer_opcional(&casos.join(ARCHIVO_ORDEN))? else {
        return Ok(None);
    };
    let archivo: ArchivoOrden = toml::from_str(&texto)
        .map_err(|e| ErrorOraculo::Uso(format!("orden.toml inválido: {e}")))?;
    if archivo.par.iter().any(|p| p.fuente.trim().is_empty()) {
        return Err(ErrorOraculo::Uso(
            "orden.toml: cada [[par]] necesita `fuente`".into(),
        ));
    }
    Ok(Some(archivo.par))
}

fn leer_defectos(casos: &Path) -> Result<Option<Vec<DefectoReal>>, ErrorOraculo> {
    let Some(texto) = leer_opcional(&casos.join(ARCHIVO_DEFECTOS))? else {
        return Ok(None);
    };
    let archivo: ArchivoDefectos = toml::from_str(&texto)
        .map_err(|e| ErrorOraculo::Uso(format!("defectos.toml inválido: {e}")))?;
    if archivo
        .defecto
        .iter()
        .any(|d| d.fuente.trim().is_empty() || d.detalle.trim().is_empty())
    {
        return Err(ErrorOraculo::Uso(
            "defectos.toml: cada [[defecto]] necesita `fuente` y `detalle`".into(),
        ));
    }
    for d in &archivo.defecto {
        let (desde, hasta) = rango(d);
        let quien = format!(
            "tarea `{}` repo `{}` archivo `{}`",
            d.tarea, d.repo, d.archivo
        );
        if desde > hasta {
            return Err(ErrorOraculo::Uso(format!(
                "defectos.toml: [[defecto]] {quien}: desde ({desde}) es mayor que hasta ({hasta})"
            )));
        }
        if d.linea < desde || d.linea > hasta {
            return Err(ErrorOraculo::Uso(format!(
                "defectos.toml: [[defecto]] {quien}: linea ({}) queda fuera del rango {desde}-{hasta}",
                d.linea
            )));
        }
    }
    Ok(Some(archivo.defecto))
}

fn leer_opcional(ruta: &Path) -> Result<Option<String>, ErrorOraculo> {
    match fs::read_to_string(ruta) {
        Ok(texto) => Ok(Some(texto)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_infra(&format!("leer {}", ruta.display()), &e)),
    }
}

fn leer_entradas(dir: &Path) -> Result<fs::ReadDir, ErrorOraculo> {
    fs::read_dir(dir).map_err(|e| io_infra(&format!("leer {}", dir.display()), &e))
}

fn io_infra(contexto: &str, e: &io::Error) -> ErrorOraculo {
    ErrorOraculo::Infra(format!("{contexto}: {e}"))
}

/// Texto de los ítems del formulario: anclas como comentario y un `[[item]]` con su nivel vacío.
/// Eficiencia no entra: el formulario a ciegas no la pide. Un formulario viejo que trae sus
/// ítems igual se sigue leyendo (`parsear_formulario`).
fn texto_formulario_items(rubricas: &[Rubrica]) -> String {
    let mut texto = String::new();
    for rubrica in rubricas {
        if rubrica.id == Dimension::Eficiencia.clave() {
            continue;
        }
        for item in &rubrica.item {
            let bloquea = if item.bloquea { ", bloquea" } else { "" };
            texto += &format!("\n# {} (peso {}{bloquea})\n", item.id, item.peso);
            for ancla in &item.anclas {
                texto += &format!("# {}\n", ancla.replace('\n', " "));
            }
            texto += &format!(
                "[[item]]\nid = \"{}\"\ndimension = \"{}\"\nnivel = \"\"\n",
                item.id, rubrica.id
            );
        }
    }
    texto
}

fn formulario_texto(id: &str, items: &str) -> String {
    format!(
        "# Formulario a ciegas (Tarea 12b). Califica solo el paquete a la vista.\n\
         # decision: \"listo\", \"no_listo\" o \"bloqueado\".\n\
         # orden: posición de este paquete entre los del lote. 1 es el mejor.\n\
         # nivel: 0 a 3, según las anclas de cada ítem (comentarios).\n\
         id = \"{id}\"\n\
         decision = \"\"\n\
         orden = \"\"\n\
         {items}"
    )
}

/// Copia `origen` a `destino` sin los rastros de `EXCLUIDOS_PAQUETE` ni los enlaces simbólicos.
fn copiar_paquete(origen: &Path, destino: &Path) -> io::Result<()> {
    fs::create_dir_all(destino)?;
    for entrada in fs::read_dir(origen)? {
        let entrada = entrada?;
        let nombre = entrada.file_name();
        let tipo = entrada.file_type()?;
        if tipo.is_symlink() || excluido(&nombre.to_string_lossy()) {
            continue;
        }
        let dest = destino.join(&nombre);
        if tipo.is_dir() {
            copiar_paquete(&entrada.path(), &dest)?;
        } else if tipo.is_file() {
            fs::copy(entrada.path(), &dest)?;
        }
    }
    Ok(())
}

fn excluido(nombre: &str) -> bool {
    EXCLUIDOS_PAQUETE.contains(&nombre) || nombre.starts_with(".ecc") || nombre.ends_with(".log")
}

/// PRNG splitmix64 propio: los ids salen de la semilla, sin crates nuevos.
struct Azar(u64);

impl Azar {
    fn siguiente(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// Palabras que delatan el origen de un paquete: ECC, SDLC y los modelos (desempate 45). Se buscan como
/// subcadena y sin distinguir mayúsculas: `opus2` cuenta (desempate 19).
const PALABRAS_DE_RASTRO: [&str; 6] = ["ecc", "sdlc", "claude", "haiku", "sonnet", "opus"];

/// Claves de `[package]` y de `[workspace.package]` que nombran al autor o al repo (desempate 45).
const CLAVES_DE_AUTOR: [&str; 3] = ["authors", "repository", "homepage"];

/// Lista de rastros de un paquete: `$ROOT_HOME/validez/rastros-<id>.toml`. Fuera de `casos/ciego/`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct ArchivoRastros {
    /// Lo que el armado no pudo revisar del todo, por ejemplo un `Cargo.toml` sin parsear.
    #[serde(default)]
    avisos: Vec<String>,
    #[serde(default)]
    aparicion: Vec<Aparicion>,
}

/// Una aparición de una palabra de `PALABRAS_DE_RASTRO` en un archivo copiado.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Aparicion {
    /// Ruta relativa a la copia del repo, con `/`.
    archivo: String,
    /// Línea 1-based.
    linea: u32,
    /// La palabra tal como aparece en el archivo.
    palabra: String,
}

/// Revisa `actual` (dentro de la copia `raiz`): limpia los `Cargo.toml` y anota cada rastro de texto.
/// Los binarios (con bytes nulos o no UTF-8) no se revisan.
fn revisar_copia(raiz: &Path, actual: &Path, salida: &mut ArchivoRastros) -> io::Result<()> {
    let mut entradas: Vec<fs::DirEntry> = fs::read_dir(actual)?.collect::<io::Result<_>>()?;
    entradas.sort_by_key(fs::DirEntry::file_name);
    for entrada in entradas {
        let ruta = entrada.path();
        let tipo = entrada.file_type()?;
        if tipo.is_dir() {
            revisar_copia(raiz, &ruta, salida)?;
            continue;
        }
        if !tipo.is_file() {
            continue;
        }
        let relativa = ruta
            .strip_prefix(raiz)
            .unwrap_or(&ruta)
            .to_string_lossy()
            .replace('\\', "/");
        let mut bytes = fs::read(&ruta)?;
        if entrada.file_name() == "Cargo.toml" {
            match std::str::from_utf8(&bytes).ok().map(limpiar_cargo_toml) {
                Some(Ok(limpio)) => {
                    fs::write(&ruta, &limpio)?;
                    bytes = limpio.into_bytes();
                }
                _ => salida.avisos.push(format!(
                    "{relativa}: no parsea como TOML; no se borraron authors, repository ni homepage"
                )),
            }
        }
        if let Some(texto) = texto_de(&bytes) {
            for (linea, palabra) in buscar_palabras(texto) {
                salida.aparicion.push(Aparicion {
                    archivo: relativa.clone(),
                    linea,
                    palabra,
                });
            }
        }
    }
    Ok(())
}

/// El texto del archivo, o `None` si es binario: tiene bytes nulos o no es UTF-8.
fn texto_de(bytes: &[u8]) -> Option<&str> {
    if bytes.contains(&0) {
        return None;
    }
    std::str::from_utf8(bytes).ok()
}

/// Reescribe `texto` sin `authors`, `repository` y `homepage` de `[package]` y de `[workspace.package]`.
/// Siempre reescribe, aunque no quite nada: el formato no delata el origen (desempate 20). `Err` si no
/// parsea.
fn limpiar_cargo_toml(texto: &str) -> Result<String, String> {
    let mut tabla: toml::Table = toml::from_str(texto).map_err(|e| e.to_string())?;
    if let Some(paquete) = tabla.get_mut("package").and_then(toml::Value::as_table_mut) {
        quitar_claves_de_autor(paquete);
    }
    if let Some(paquete) = tabla
        .get_mut("workspace")
        .and_then(toml::Value::as_table_mut)
        .and_then(|ws| ws.get_mut("package"))
        .and_then(toml::Value::as_table_mut)
    {
        quitar_claves_de_autor(paquete);
    }
    toml::to_string(&tabla).map_err(|e| e.to_string())
}

fn quitar_claves_de_autor(tabla: &mut toml::Table) {
    for clave in CLAVES_DE_AUTOR {
        tabla.remove(clave);
    }
}

/// Apariciones de `PALABRAS_DE_RASTRO` en `texto`: `(línea 1-based, palabra)`, en orden de aparición. Cuenta
/// la subcadena, sin distinguir mayúsculas: `opus2` y `recclamo` cuentan (desempate 19).
fn buscar_palabras(texto: &str) -> Vec<(u32, String)> {
    let mut hallazgos = Vec::new();
    for (indice, linea) in texto.lines().enumerate() {
        for (pos, _) in linea.char_indices() {
            for palabra in PALABRAS_DE_RASTRO {
                let Some(hallada) = linea.get(pos..pos + palabra.len()) else {
                    continue;
                };
                if hallada.eq_ignore_ascii_case(palabra) {
                    hallazgos.push((indice as u32 + 1, hallada.to_string()));
                }
            }
        }
    }
    hallazgos
}

/// Ficheros de la copia a ciegas que no se copian: rastros de ECC y de SDLC, git, logs y artefactos de build.
/// Ver `docs/interfaces.md`, sección "Validez".
const EXCLUIDOS_PAQUETE: &[&str] = &[
    "AGENTS.md",
    "CLAUDE.md",
    "sdlc.toml",
    ".claude",
    ".git",
    "logs",
    "target",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArchivoOrden {
    #[serde(default)]
    par: Vec<ParOrden>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ParOrden {
    tarea: String,
    mejor: String,
    peor: String,
    fuente: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArchivoDefectos {
    #[serde(default)]
    defecto: Vec<DefectoReal>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DefectoReal {
    tarea: String,
    repo: String,
    archivo: String,
    linea: u32,
    /// Primera línea del bloque del defecto. Opcional: sin ella vale `linea`.
    #[serde(default)]
    desde: Option<u32>,
    /// Última línea del bloque del defecto. Opcional: sin ella vale `linea`.
    #[serde(default)]
    hasta: Option<u32>,
    fuente: String,
    detalle: String,
    /// Test que marca el defecto. Opcional: los `defectos.toml` viejos no lo traen.
    #[serde(default)]
    test: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArchivoManifiesto {
    #[serde(default)]
    fuente: Vec<FuenteManifiesto>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FuenteManifiesto {
    tarea: String,
    origen: String,
    repo: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FormularioCrudo {
    id: String,
    decision: Option<toml::Value>,
    orden: Option<toml::Value>,
    #[serde(default)]
    item: Vec<ItemCrudo>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemCrudo {
    id: String,
    dimension: String,
    nivel: Option<toml::Value>,
}

/// Clave de `casos/ciego/clave.toml`: cómo se mapea cada id a su origen. Solo la lee Root.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct ArchivoClave {
    #[serde(default)]
    paquete: Vec<ClavePaquete>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ClavePaquete {
    id: String,
    tarea: String,
    origen: String,
    repo: String,
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use tempfile::TempDir;

    use super::*;
    use crate::tipos::{Confianza, Fuente, Hallazgo, Informe, NivelItem, Puntaje};

    const SEGURIDAD: &str = r#"
id = "seguridad"
version = 1

[[item]]
id = "seguridad.secretos"
fuente = "fixture: OWASP ASVS 5.0 V13"
mide = "sonda"
peso = 3
bloquea = true
anclas = [
  "0: hay un secreto escrito en el código",
  "1: hay un secreto en un archivo de prueba",
  "2: hay una variable sensible sin valor fijo",
  "3: no hay secretos en el código",
]
"#;

    const DISENO: &str = r#"
id = "diseno"
version = 1

[[item]]
id = "diseno.modularidad"
fuente = "fixture: ISO/IEC 25010 mantenibilidad"
mide = "juez"
peso = 3
bloquea = false
anclas = [
  "0: un módulo concentra varios requisitos",
  "1: hay módulos con dependencias cruzadas",
  "2: cada requisito vive en un módulo con interfaz clara",
  "3: módulos con una responsabilidad y sin ciclos",
]
"#;

    fn rubricas() -> Vec<Rubrica> {
        vec![
            Rubrica::desde_toml(SEGURIDAD).expect("rúbrica de fixture"),
            Rubrica::desde_toml(DISENO).expect("rúbrica de fixture"),
        ]
    }

    fn escribir(ruta: &Path, texto: &str) {
        fs::create_dir_all(ruta.parent().expect("ruta con carpeta")).expect("crea carpeta");
        fs::write(ruta, texto).expect("escribe fixture");
    }

    fn informe(decision: Decision) -> Informe {
        Informe {
            avisos_previos: Vec::new(),
            decision,
            motivo: String::new(),
            requisitos: Vec::new(),
            bloqueantes: Vec::new(),
            riesgos: Vec::new(),
            proximos_pasos: Vec::new(),
            resumen: String::new(),
            confianza: Confianza::default(),
        }
    }

    fn puntaje(dimension: Dimension, valor: f32, items: Vec<NivelItem>) -> Puntaje {
        Puntaje {
            inestables: Vec::new(),
            motivo_sin_calibrar: None,
            dimension,
            valor,
            calibrada: true,
            exactitud_balanceada: None,
            items,
            sin_veredicto: None,
            no_aplica: None,
            faltantes: Vec::new(),
        }
    }

    #[test]
    fn completitud_de_no_aplica_da_none() {
        // La tarea no pide completitud. El puntaje trae valor 0 y no cuenta.
        let v = Veredicto {
            puntajes: vec![Puntaje {
                valor: 0.0,
                no_aplica: Some("la tarea no pide completitud".into()),
                ..puntaje(Dimension::Completitud, 0.0, vec![])
            }],
            ..Veredicto::default()
        };
        assert_eq!(completitud_de(&v), None);
    }

    /// Veredicto armado. `niveles` pone un ítem por par, con su nivel de Root.
    fn veredicto(
        decision: Option<Decision>,
        global: Option<f32>,
        completitud: Option<f32>,
        niveles: &[(&str, u8)],
    ) -> Veredicto {
        let mut v = Veredicto {
            informe: decision.map(informe),
            global,
            ..Veredicto::default()
        };
        if let Some(valor) = completitud {
            v.puntajes
                .push(puntaje(Dimension::Completitud, valor, Vec::new()));
        }
        for (item, nivel) in niveles {
            let clave = item.split('.').next().expect("ítem con prefijo");
            let dimension = Dimension::desde_clave(clave).expect("dimensión de fixture");
            let nivel_item = NivelItem {
                item: (*item).to_string(),
                nivel: *nivel,
                evidencia: Vec::new(),
                fuente: Fuente::Sonda("rubrica".into()),
            };
            v.puntajes.push(puntaje(dimension, 0.5, vec![nivel_item]));
        }
        v
    }

    fn hallazgo(archivo: &str, linea: u32) -> Hallazgo {
        Hallazgo {
            dimension: Dimension::Seguridad,
            severidad: 2,
            archivo: archivo.into(),
            linea,
            cita: String::new(),
            detalle: String::new(),
            fuente: Fuente::Sonda("fixture".into()),
            id: String::new(),
            impacto: Vec::new(),
            previo: false,
        }
    }

    /// Evaluador falso: devuelve el veredicto cuya clave es el final de la ruta. Sin clave, error.
    fn falso(
        mapa: Vec<(String, Veredicto)>,
    ) -> impl Fn(&Path, &str) -> Result<Veredicto, ErrorOraculo> {
        move |ruta: &Path, _tarea: &str| {
            mapa.iter()
                .find(|(clave, _)| ruta.ends_with(clave))
                .map(|(_, v)| v.clone())
                .ok_or_else(|| ErrorOraculo::Infra(format!("sin fixture para {}", ruta.display())))
        }
    }

    fn clave(texto: &str, v: Veredicto) -> (String, Veredicto) {
        (texto.to_string(), v)
    }

    /// Repo de fixture con rastros de ECC: AGENTS.md, sdlc.toml, .claude/, .git/, logs, target y más.
    fn repo_con_rastros(ruta: &Path) {
        escribir(&ruta.join("src/lib.rs"), "pub fn f() -> u8 { 1 }\n");
        escribir(&ruta.join("README.md"), "# fixture\n");
        escribir(&ruta.join("AGENTS.md"), "instrucciones de ECC\n");
        escribir(&ruta.join("sdlc.toml"), "[sdlc]\n");
        escribir(&ruta.join("CLAUDE.md"), "reglas\n");
        escribir(&ruta.join(".claude/settings.json"), "{}\n");
        escribir(&ruta.join(".git/HEAD"), "ref: refs/heads/main\n");
        escribir(&ruta.join("logs/run.txt"), "corrida\n");
        escribir(&ruta.join("build.log"), "log\n");
        escribir(&ruta.join("target/debug/bin"), "binario\n");
        escribir(&ruta.join(".ecc-cache/x"), "caché\n");
    }

    /// Prepara seis paquetes a ciegas de un mismo repo de fixture. Devuelve la carpeta de casos y los ids.
    fn preparar_seis(dir: &Path) -> (PathBuf, Vec<String>) {
        let casos = dir.join("casos");
        let repo = dir.join("repos").join("fuente");
        repo_con_rastros(&repo);
        let mut manifiesto = String::new();
        for i in 0..6 {
            manifiesto += &format!(
                "[[fuente]]\ntarea = \"memora\"\norigen = \"origen-{i}\"\nrepo = \"{}\"\n\n",
                repo.display()
            );
        }
        let ruta = dir.join("fuentes.toml");
        escribir(&ruta, &manifiesto);
        let validez = dir.join("validez");
        let p = preparar_ciego_con(&casos, &ruta, 7, &rubricas(), &validez)
            .expect("prepara seis paquetes");
        (casos, p.paquetes)
    }

    /// Llena un formulario como lo haría la persona. `orden` y `nivel` son TOML crudo: `""` o un número.
    fn llenar(
        casos: &Path,
        id: &str,
        decision: &str,
        orden: &str,
        nivel_secretos: &str,
        nivel_diseno: &str,
    ) {
        let texto = format!(
            "id = \"{id}\"\ndecision = \"{decision}\"\norden = {orden}\n\n\
             [[item]]\nid = \"seguridad.secretos\"\ndimension = \"seguridad\"\nnivel = {nivel_secretos}\n\n\
             [[item]]\nid = \"diseno.modularidad\"\ndimension = \"diseno\"\nnivel = {nivel_diseno}\n"
        );
        escribir(
            &casos.join("ciego").join(id).join("formulario.toml"),
            &texto,
        );
    }

    fn clave_de_ciego(id: &str) -> String {
        format!("ciego/{id}/repo")
    }

    fn kappa_de<'a>(lista: &'a [Kappa], clave: &str) -> &'a Kappa {
        lista
            .iter()
            .find(|k| k.clave == clave)
            .expect("kappa presente")
    }

    fn cerca(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    /// Lee un veredicto guardado en disco y lo deserializa. Falla si el archivo no existe.
    fn leer_veredicto(ruta: &Path) -> Veredicto {
        let texto = fs::read_to_string(ruta).expect("lee el veredicto guardado");
        serde_json::from_str::<Veredicto>(&texto).expect("deserializa el veredicto")
    }

    #[test]
    fn validez_guarda_el_veredicto_de_cada_repo() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir(
            &casos.join("orden.toml"),
            "[[par]]\ntarea = \"memora\"\nmejor = \"a\"\npeor = \"b\"\nfuente = \"fixture: resultado medido\"\n",
        );
        let va = veredicto(Some(Decision::Listo), None, Some(0.9), &[]);
        let vb = veredicto(Some(Decision::NoListo), None, Some(0.4), &[]);
        let mapa = falso(vec![clave("a", va.clone()), clave("b", vb.clone())]);
        validar_con(casos, &mapa).expect("mide");
        assert_eq!(leer_veredicto(&casos.join("veredictos/a.json")), va);
        assert_eq!(leer_veredicto(&casos.join("veredictos/b.json")), vb);
    }

    #[test]
    fn validez_veredicto_de_paquete_ciego_usa_el_id() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir(
            &casos.join("orden.toml"),
            "[[par]]\ntarea = \"memora\"\nmejor = \"ciego/p1/repo\"\npeor = \"ciego/p2/repo\"\nfuente = \"fixture: resultado medido\"\n",
        );
        let v1 = veredicto(Some(Decision::Listo), None, Some(0.9), &[]);
        let v2 = veredicto(Some(Decision::NoListo), None, Some(0.4), &[]);
        let mapa = falso(vec![
            clave("ciego/p1/repo", v1.clone()),
            clave("ciego/p2/repo", v2.clone()),
        ]);
        validar_con(casos, &mapa).expect("mide");
        assert_eq!(leer_veredicto(&casos.join("veredictos/p1.json")), v1);
        assert_eq!(leer_veredicto(&casos.join("veredictos/p2.json")), v2);
        assert!(!casos.join("veredictos/repo.json").exists());
    }

    #[test]
    fn validez_orden_acierta_2_de_3_pares() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir(
            &casos.join("orden.toml"),
            r#"
[[par]]
tarea = "memora"
mejor = "a"
peor = "b"
fuente = "fixture: resultado medido"

[[par]]
tarea = "memora"
mejor = "c"
peor = "d"
fuente = "fixture: resultado medido"

[[par]]
tarea = "memora"
mejor = "e"
peor = "f"
fuente = "fixture: resultado medido"
"#,
        );
        let mapa = falso(vec![
            clave("a", veredicto(Some(Decision::Listo), None, Some(0.9), &[])),
            clave(
                "b",
                veredicto(Some(Decision::NoListo), None, Some(0.4), &[]),
            ),
            clave(
                "c",
                veredicto(Some(Decision::NoListo), None, Some(0.7), &[]),
            ),
            clave(
                "d",
                veredicto(Some(Decision::NoListo), None, Some(0.3), &[]),
            ),
            clave(
                "e",
                veredicto(Some(Decision::NoListo), None, Some(0.5), &[]),
            ),
            clave(
                "f",
                veredicto(Some(Decision::NoListo), None, Some(0.8), &[]),
            ),
        ]);
        let v = validar_con(casos, &mapa).expect("mide");
        assert_eq!(v.exactitud_orden.aciertos, Some(2));
        assert_eq!(v.exactitud_orden.casos, 3);
        assert!(cerca(v.exactitud_orden.valor.expect("medida"), 2.0 / 3.0));
        assert_eq!(
            v.exactitud_orden.cumple,
            Some(false),
            "2 de 3 no llega al umbral 1,0 (desempate 44)"
        );
    }

    #[test]
    fn validez_orden_empate_o_sin_veredicto_cuenta_como_fallo() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir(
            &casos.join("orden.toml"),
            r#"
[[par]]
tarea = "memora"
mejor = "g"
peor = "h"
fuente = "fixture"

[[par]]
tarea = "memora"
mejor = "i"
peor = "j"
fuente = "fixture"

[[par]]
tarea = "memora"
mejor = "k"
peor = "l"
fuente = "fixture"
"#,
        );
        let mapa = falso(vec![
            clave("g", veredicto(Some(Decision::Listo), Some(0.5), None, &[])),
            clave("h", veredicto(Some(Decision::Listo), Some(0.5), None, &[])),
            clave("i", veredicto(Some(Decision::Listo), None, None, &[])),
            clave("j", veredicto(None, None, None, &[])),
            clave("k", veredicto(Some(Decision::Listo), Some(0.9), None, &[])),
            clave(
                "l",
                veredicto(Some(Decision::Bloqueado), Some(0.1), None, &[]),
            ),
        ]);
        let v = validar_con(casos, &mapa).expect("mide");
        assert_eq!(
            v.exactitud_orden.aciertos,
            Some(1),
            "empate y sin veredicto son fallos"
        );
        assert_eq!(v.exactitud_orden.casos, 3);
    }

    #[test]
    fn validez_orden_tres_pares_bien_ordenados_cumplen() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir(
            &casos.join("orden.toml"),
            "[[par]]\ntarea = \"memora\"\nmejor = \"a\"\npeor = \"b\"\nfuente = \"fixture\"\n\n\
             [[par]]\ntarea = \"memora\"\nmejor = \"c\"\npeor = \"d\"\nfuente = \"fixture\"\n\n\
             [[par]]\ntarea = \"memora\"\nmejor = \"e\"\npeor = \"f\"\nfuente = \"fixture\"\n",
        );
        let mapa = falso(vec![
            clave("a", veredicto(Some(Decision::Listo), None, Some(0.9), &[])),
            clave(
                "b",
                veredicto(Some(Decision::NoListo), None, Some(0.4), &[]),
            ),
            clave(
                "c",
                veredicto(Some(Decision::NoListo), None, Some(0.7), &[]),
            ),
            clave(
                "d",
                veredicto(Some(Decision::NoListo), None, Some(0.3), &[]),
            ),
            clave("e", veredicto(Some(Decision::Listo), None, Some(0.8), &[])),
            clave(
                "f",
                veredicto(Some(Decision::NoListo), None, Some(0.5), &[]),
            ),
        ]);
        let v = validar_con(casos, &mapa).expect("mide");
        assert_eq!(v.exactitud_orden.aciertos, Some(3));
        assert_eq!(v.exactitud_orden.umbral, Some(1.0));
        assert_eq!(v.exactitud_orden.cumple, Some(true));
    }

    #[test]
    fn validez_orden_sin_pares_no_cumple_ni_incumple() {
        let dir = TempDir::new().expect("temporal");
        let sin_archivo = validar_con(dir.path(), &falso(Vec::new())).expect("mide");
        assert_eq!(sin_archivo.exactitud_orden.valor, None);
        assert_eq!(sin_archivo.exactitud_orden.cumple, None);
        escribir(&dir.path().join("orden.toml"), "");
        let vacio = validar_con(dir.path(), &falso(Vec::new())).expect("mide");
        assert_eq!(vacio.exactitud_orden.valor, None);
        assert_eq!(
            vacio.exactitud_orden.cumple, None,
            "sin pares no hay veredicto"
        );
    }

    #[test]
    fn validez_recall_3_de_4_con_tolerancia_de_3_lineas() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        let mut defectos = String::new();
        for linea in [10, 20, 30, 40] {
            defectos += &format!(
                "[[defecto]]\ntarea = \"memora\"\nrepo = \"r\"\narchivo = \"src/a.rs\"\nlinea = {linea}\n\
                 fuente = \"revisión fixture\"\ndetalle = \"defecto fixture\"\n\n"
            );
        }
        escribir(&casos.join("defectos.toml"), &defectos);
        // Hallazgos en 10 (exacto), 22 (+2), 27 (-3, en el borde) y 45 (+5, fuera).
        let v_root = Veredicto {
            hallazgos: vec![
                hallazgo("src/a.rs", 10),
                hallazgo("src/a.rs", 22),
                hallazgo("src/a.rs", 27),
                hallazgo("src/a.rs", 45),
            ],
            ..Veredicto::default()
        };
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        assert_eq!(v.recall.aciertos, Some(3));
        assert_eq!(v.recall.casos, 4);
        assert!(cerca(v.recall.valor.expect("medida"), 0.75));
        assert_eq!(v.recall.umbral, Some(UMBRAL_RECALL));
        assert_eq!(v.recall.cumple, Some(false));
    }

    #[test]
    fn validez_recall_en_0_8_cumple_el_umbral() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        let mut defectos = String::new();
        for linea in [10, 20, 30, 40, 50] {
            defectos += &format!(
                "[[defecto]]\ntarea = \"memora\"\nrepo = \"r\"\narchivo = \"src/a.rs\"\nlinea = {linea}\n\
                 fuente = \"revisión fixture\"\ndetalle = \"defecto fixture\"\n\n"
            );
        }
        escribir(&casos.join("defectos.toml"), &defectos);
        let v_root = Veredicto {
            hallazgos: [10, 20, 30, 40].map(|l| hallazgo("src/a.rs", l)).to_vec(),
            ..Veredicto::default()
        };
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        assert_eq!(v.recall.aciertos, Some(4));
        assert_eq!(v.recall.cumple, Some(true), "0,8 cumple el umbral");
    }

    #[test]
    fn validez_kappa_niveles_iguales_dan_1() {
        let pares = [
            (0.0, 0.0),
            (1.0, 1.0),
            (2.0, 2.0),
            (3.0, 3.0),
            (2.0, 2.0),
            (1.0, 1.0),
        ];
        let k = kappa_ponderado(&pares).expect("kappa definido");
        assert!((k - 1.0).abs() < 1e-9, "kappa {k}");
    }

    #[test]
    fn validez_kappa_caso_a_mano_da_0_9() {
        // Pares (usuario, Root): (0,0), (1,2), (2,2), (3,3). N = 4.
        // Pesos d(i,j) = (i-j)^2 / 9. Observado: solo (1,2) discrepa, D_o = (1/9) / 4 = 1/36.
        // Marginales: a = [1,1,1,1] (usuario), b = [1,0,2,1] (Root).
        // Esperado: sum d(i,j) a_i b_j = 40/9, D_e = (40/9) / 16 = 5/18.
        // kappa = 1 - D_o / D_e = 1 - (1/36) / (5/18) = 1 - 1/10 = 0,9.
        let k = kappa_ponderado(&[(0.0, 0.0), (1.0, 2.0), (2.0, 2.0), (3.0, 3.0)])
            .expect("kappa definido");
        assert!((k - 0.9).abs() < 1e-9, "kappa {k}");
    }

    #[test]
    fn validez_kappa_sin_variacion_queda_sin_medir() {
        assert!(kappa_ponderado(&[(2.0, 2.0), (2.0, 2.0), (2.0, 2.0)]).is_err());
        assert!(kappa_ponderado(&[]).is_err());
    }

    #[test]
    fn validez_kappa_niveles_fraccionarios_dan_36_37() {
        // Pares (usuario, Root): (0;0), (1,5;2), (3;3). N = 3.
        // Observado: solo (1,5;2) discrepa, d = 0,5/3, D_o = (1/36) / 3 = 1/108.
        // Esperado: sobre las 9 combinaciones usuario-Root, sum d^2 = 111/36, D_e = (111/36) / 9 = 111/324.
        // kappa = 1 - (1/108) / (111/324) = 1 - 1/37 = 36/37.
        let k = kappa_ponderado(&[(0.0, 0.0), (1.5, 2.0), (3.0, 3.0)]).expect("kappa definido");
        assert!((k - 36.0 / 37.0).abs() < 1e-9, "kappa {k}");
    }

    #[test]
    fn validez_kappa_nivel_fuera_de_0_a_3_da_error() {
        let error = Err("hay un nivel fuera de 0 a 3");
        assert_eq!(kappa_ponderado(&[(3.1, 3.0)]), error);
        assert_eq!(kappa_ponderado(&[(1.0, -0.5)]), error);
        assert_eq!(kappa_ponderado(&[(f64::NAN, 3.0)]), error);
        assert_eq!(kappa_ponderado(&[(2.0, f64::INFINITY)]), error);
    }

    /// Formulario armado en memoria: `(id del ítem, nivel)`. Todos los ítems son de seguridad.
    fn formulario_en_memoria(niveles: &[(&str, Option<u8>)]) -> Formulario {
        Formulario {
            decision: None,
            orden: None,
            items: niveles
                .iter()
                .map(|(id, nivel)| ItemFormulario {
                    id: (*id).to_string(),
                    dimension: Dimension::Seguridad,
                    nivel: *nivel,
                })
                .collect(),
        }
    }

    #[test]
    fn validez_nivel_del_usuario_seguridad_pondera_por_peso() {
        // Pesos reales de seguridad: secretos 3, dependencias 3, pánico 2, unsafe 1 (suman 9).
        // (3·3 + 3·3 + 0·2 + 3·1) / 9 = 21/9. El ítem ajeno a la rúbrica no cuenta.
        let f = formulario_en_memoria(&[
            ("seguridad.secretos", Some(3)),
            ("seguridad.dependencias", Some(3)),
            ("seguridad.panico_en_entrada", Some(0)),
            ("seguridad.unsafe", Some(3)),
            ("seguridad.inventado", Some(0)),
        ]);
        let rubricas = crate::oracle::rubrica::cargar_embebidas().expect("rúbricas embebidas");
        let n = nivel_del_usuario(&f, Dimension::Seguridad, &rubricas).expect("hay nivel");
        assert!((n - 21.0 / 9.0).abs() < 1e-9, "nivel {n}");
    }

    #[test]
    fn validez_nivel_del_usuario_sin_panico_da_3() {
        // Sin pánico quedan secretos 3, dependencias 3 y unsafe 3: cobertura 7 de 9, promedio 3.
        let f = formulario_en_memoria(&[
            ("seguridad.secretos", Some(3)),
            ("seguridad.dependencias", Some(3)),
            ("seguridad.unsafe", Some(3)),
        ]);
        let rubricas = crate::oracle::rubrica::cargar_embebidas().expect("rúbricas embebidas");
        let n = nivel_del_usuario(&f, Dimension::Seguridad, &rubricas).expect("hay nivel");
        assert!((n - 3.0).abs() < 1e-9, "nivel {n}");
    }

    #[test]
    fn validez_nivel_del_usuario_cobertura_de_dos_tercios_decide() {
        let rubricas = crate::oracle::rubrica::cargar_embebidas().expect("rúbricas embebidas");
        // Sin secretos: dependencias 3 y pánico 2 con nivel, unsafe 1 con nivel: 6 de 9 llega a dos tercios.
        let sin_secretos = formulario_en_memoria(&[
            ("seguridad.dependencias", Some(3)),
            ("seguridad.panico_en_entrada", Some(0)),
            ("seguridad.unsafe", Some(3)),
        ]);
        let n = nivel_del_usuario(&sin_secretos, Dimension::Seguridad, &rubricas);
        assert!(n.is_some_and(|x| (x - 2.0).abs() < 1e-9), "nivel {n:?}");
        // Sin secretos ni unsafe: 5 de 9 no llega a dos tercios.
        let sin_dos = formulario_en_memoria(&[
            ("seguridad.dependencias", Some(3)),
            ("seguridad.panico_en_entrada", Some(0)),
        ]);
        assert_eq!(
            nivel_del_usuario(&sin_dos, Dimension::Seguridad, &rubricas),
            None
        );
    }

    #[test]
    fn validez_nivel_del_usuario_sin_rubrica_o_sin_niveles_da_none() {
        let rubricas = crate::oracle::rubrica::cargar_embebidas().expect("rúbricas embebidas");
        let con_niveles = formulario_en_memoria(&[("seguridad.secretos", Some(3))]);
        assert_eq!(
            nivel_del_usuario(&con_niveles, Dimension::Seguridad, &[]),
            None
        );
        let sin_niveles = formulario_en_memoria(&[("seguridad.secretos", None)]);
        assert_eq!(
            nivel_del_usuario(&sin_niveles, Dimension::Seguridad, &rubricas),
            None
        );
    }

    /// Puntaje de seguridad con `valor` y sin calibrar, sin ítems.
    fn seguridad_sin_calibrar(valor: f32) -> Puntaje {
        Puntaje {
            calibrada: false,
            ..puntaje(Dimension::Seguridad, valor, Vec::new())
        }
    }

    #[test]
    fn validez_nivel_de_root_es_3_veces_el_valor_sin_mirar_calibrada() {
        let v = Veredicto {
            puntajes: vec![seguridad_sin_calibrar(0.5)],
            ..Veredicto::default()
        };
        assert_eq!(nivel_de_root(&v, Dimension::Seguridad), Some(1.5));
    }

    #[test]
    fn validez_nivel_de_root_sin_valor_o_sin_puntaje_da_none() {
        let sin_veredicto = Veredicto {
            puntajes: vec![Puntaje {
                sin_veredicto: Some("sin sonda".into()),
                ..seguridad_sin_calibrar(0.0)
            }],
            ..Veredicto::default()
        };
        assert_eq!(nivel_de_root(&sin_veredicto, Dimension::Seguridad), None);
        let no_aplica = Veredicto {
            puntajes: vec![puntaje_no_aplica(Dimension::Seguridad)],
            ..Veredicto::default()
        };
        assert_eq!(nivel_de_root(&no_aplica, Dimension::Seguridad), None);
        assert_eq!(
            nivel_de_root(&Veredicto::default(), Dimension::Seguridad),
            None
        );
    }

    /// Escribe `formulario.toml` con ítems crudos: `(id, dimensión, nivel en TOML)`.
    fn formulario_con_items(casos: &Path, id: &str, items: &[(&str, &str, &str)]) {
        let mut texto = format!("id = \"{id}\"\ndecision = \"listo\"\norden = \"\"\n");
        for (item, dimension, nivel) in items {
            texto += &format!(
                "\n[[item]]\nid = \"{item}\"\ndimension = \"{dimension}\"\nnivel = {nivel}\n"
            );
        }
        escribir(
            &casos.join("ciego").join(id).join("formulario.toml"),
            &texto,
        );
    }

    /// Los cuatro ítems de seguridad de la rúbrica embebida, todos con el mismo `nivel` en TOML.
    fn cuatro_de_seguridad(nivel: &str) -> [(&str, &str, &str); 4] {
        [
            ("seguridad.secretos", "seguridad", nivel),
            ("seguridad.dependencias", "seguridad", nivel),
            ("seguridad.panico_en_entrada", "seguridad", nivel),
            ("seguridad.unsafe", "seguridad", nivel),
        ]
    }

    #[test]
    fn validez_kappa_seguridad_mide_con_los_cuatro_items_y_puntaje_sin_items() {
        let dir = TempDir::new().expect("temporal");
        let (casos, ids) = preparar_seis(dir.path());
        // Nivel del usuario por paquete (los cuatro ítems igual) y valor de Root: 3·valor es el nivel de Root.
        let niveles = [0, 1, 2, 3, 1, 2];
        let valores = [0.0_f32, 0.3, 0.7, 1.0, 0.6, 0.6];
        let mut mapa = Vec::new();
        for (i, id) in ids.iter().enumerate() {
            let nivel = niveles[i].to_string();
            formulario_con_items(&casos, id, &cuatro_de_seguridad(&nivel));
            mapa.push(clave(
                &clave_de_ciego(id),
                veredicto_con(
                    Decision::Listo,
                    0.5,
                    vec![seguridad_sin_calibrar(valores[i])],
                ),
            ));
        }
        let v = validar_con(&casos, &falso(mapa)).expect("mide");
        let seguridad = kappa_de(&v.kappa_dimension, "seguridad");
        assert_eq!(seguridad.casos, 6, "los seis paquetes entran");
        assert!(seguridad.valor.is_some(), "motivo: {:?}", seguridad.motivo);
        assert_eq!(seguridad.motivo, None);
    }

    #[test]
    fn validez_eficiencia_sale_sin_medir_aunque_haya_niveles() {
        let dir = TempDir::new().expect("temporal");
        let (casos, ids) = preparar_seis(dir.path());
        let mut mapa = Vec::new();
        for (i, id) in ids.iter().enumerate() {
            let nivel = (i % 4).to_string();
            formulario_con_items(
                &casos,
                id,
                &[("eficiencia.tiempo", "eficiencia", nivel.as_str())],
            );
            mapa.push(clave(
                &clave_de_ciego(id),
                veredicto(
                    Some(Decision::Listo),
                    None,
                    None,
                    &[("eficiencia.tiempo", (i % 4) as u8)],
                ),
            ));
        }
        let v = validar_con(&casos, &falso(mapa)).expect("mide");
        let eficiencia = kappa_de(&v.kappa_dimension, "eficiencia");
        assert_eq!(eficiencia.valor, None);
        assert_eq!(
            eficiencia.motivo.as_deref(),
            Some("Eficiencia se valida con commits reales, no con el set gold (P160 a)")
        );
        assert!(
            v.kappa_item
                .iter()
                .all(|k| !k.clave.starts_with("eficiencia.")),
            "los ítems de eficiencia no entran al kappa por ítem"
        );
        assert!(
            v.avisos.iter().all(|a| !a.contains("eficiencia")),
            "eficiencia no genera avisos: {:?}",
            v.avisos
        );
    }

    #[test]
    fn validez_kappa_root_con_mismo_nivel_avisa_y_da_cero() {
        let dir = TempDir::new().expect("temporal");
        let (casos, ids) = preparar_seis(dir.path());
        // Usuario 1, 2 y 3 con Root siempre en 3 (valor 1): tres pares, sin variación de Root.
        let mut mapa = Vec::new();
        for (i, id) in ids.iter().enumerate() {
            if i < 3 {
                let nivel = (i + 1).to_string();
                formulario_con_items(&casos, id, &cuatro_de_seguridad(&nivel));
            }
            mapa.push(clave(
                &clave_de_ciego(id),
                veredicto_con(Decision::Listo, 0.5, vec![seguridad_sin_calibrar(1.0)]),
            ));
        }
        let v = validar_con(&casos, &falso(mapa)).expect("mide");
        let k = kappa_de(&v.kappa_dimension, "seguridad");
        assert_eq!(k.casos, 3);
        assert!(
            k.valor.is_some_and(|x| cerca(x, 0.0)),
            "kappa {:?}",
            k.valor
        );
        assert_eq!(k.cumple, Some(false));
        let aviso = "kappa seguridad: Root da el mismo nivel en los 3 paquetes; el kappa no puede pasar de 0";
        assert_eq!(
            v.avisos.iter().filter(|a| a.as_str() == aviso).count(),
            1,
            "avisos: {:?}",
            v.avisos
        );
    }

    #[test]
    fn validez_kappa_cuenta_paquetes_sin_nivel_del_usuario_ni_valor_de_root() {
        let dir = TempDir::new().expect("temporal");
        let (casos, ids) = preparar_seis(dir.path());
        let valores = [0.3_f32, 0.6, 0.9];
        let mut mapa = Vec::new();
        for (i, id) in ids.iter().enumerate() {
            let (puntaje_seguridad, nivel) = match i {
                0..=2 => (
                    seguridad_sin_calibrar(valores[i]),
                    Some((i + 1).to_string()),
                ),
                // Sin valor de Root por `no_aplica`.
                3 => (
                    puntaje_no_aplica(Dimension::Seguridad),
                    Some("1".to_string()),
                ),
                // Sin valor de Root por `sin_veredicto`.
                4 => (
                    Puntaje {
                        sin_veredicto: Some("sin sonda".into()),
                        ..seguridad_sin_calibrar(0.0)
                    },
                    Some("2".to_string()),
                ),
                // Sin nivel del usuario: solo dependencias, que no llega a dos tercios.
                _ => (seguridad_sin_calibrar(0.5), None),
            };
            match nivel {
                Some(n) => formulario_con_items(&casos, id, &cuatro_de_seguridad(&n)),
                None => formulario_con_items(
                    &casos,
                    id,
                    &[("seguridad.dependencias", "seguridad", "1")],
                ),
            }
            mapa.push(clave(
                &clave_de_ciego(id),
                veredicto_con(Decision::Listo, 0.5, vec![puntaje_seguridad]),
            ));
        }
        let v = validar_con(&casos, &falso(mapa)).expect("mide");
        let k = kappa_de(&v.kappa_dimension, "seguridad");
        assert_eq!(k.casos, 3, "solo los tres pares completos entran");
        assert!(k.valor.is_some(), "motivo: {:?}", k.motivo);
        let avisos: Vec<&String> = v
            .avisos
            .iter()
            .filter(|a| a.starts_with("kappa seguridad:"))
            .collect();
        assert_eq!(
            avisos,
            vec!["kappa seguridad: 1 paquetes sin nivel del usuario, 2 sin valor de Root"],
            "avisos: {:?}",
            v.avisos
        );
    }

    #[test]
    fn validez_kappa_pares_con_root_fijo_dan_cero_y_no_cambian_con_el_aviso() {
        // Mismo caso que el aviso de Root: el kappa 0 y el cumple false no dependen del aviso.
        let pares = [(1.0, 3.0), (2.0, 3.0), (3.0, 3.0)];
        let k = kappa_ponderado(&pares).expect("kappa definido");
        assert!(cerca(k as f32, 0.0), "kappa {k}");
    }

    #[test]
    fn validez_kappa_eficiencia_no_entra_en_avisos_de_items() {
        // Un ítem de eficiencia sin nivel del usuario no suma al aviso de ítems sin nivel.
        let dir = TempDir::new().expect("temporal");
        let (casos, ids) = preparar_seis(dir.path());
        let mut mapa = Vec::new();
        for id in &ids {
            formulario_con_items(&casos, id, &[("eficiencia.escalado", "eficiencia", "\"\"")]);
            mapa.push(clave(
                &clave_de_ciego(id),
                veredicto(
                    Some(Decision::Listo),
                    None,
                    None,
                    &[("eficiencia.escalado", 1)],
                ),
            ));
        }
        let v = validar_con(&casos, &falso(mapa)).expect("mide");
        assert!(
            v.avisos
                .iter()
                .all(|a| !a.contains("sin nivel") && !a.contains("Root no dio")),
            "avisos: {:?}",
            v.avisos
        );
    }

    #[test]
    fn validez_decision_5_de_6_cumple() {
        let dir = TempDir::new().expect("temporal");
        let (casos, ids) = preparar_seis(dir.path());
        let mut mapa = Vec::new();
        for (i, id) in ids.iter().enumerate() {
            llenar(&casos, id, "listo", "\"\"", "\"\"", "\"\"");
            let decision = if i < 5 {
                Decision::Listo
            } else {
                Decision::NoListo
            };
            mapa.push(clave(
                &clave_de_ciego(id),
                veredicto(Some(decision), None, None, &[]),
            ));
        }
        let v = validar_con(&casos, &falso(mapa)).expect("mide");
        assert_eq!(v.acuerdo_decision.aciertos, Some(5));
        assert_eq!(v.acuerdo_decision.casos, 6);
        assert_eq!(v.acuerdo_decision.cumple, Some(true));
    }

    #[test]
    fn validez_decision_4_de_6_no_cumple() {
        let dir = TempDir::new().expect("temporal");
        let (casos, ids) = preparar_seis(dir.path());
        let mut mapa = Vec::new();
        for (i, id) in ids.iter().enumerate() {
            llenar(&casos, id, "listo", "\"\"", "\"\"", "\"\"");
            let decision = if i < 4 {
                Decision::Listo
            } else {
                Decision::Bloqueado
            };
            mapa.push(clave(
                &clave_de_ciego(id),
                veredicto(Some(decision), None, None, &[]),
            ));
        }
        let v = validar_con(&casos, &falso(mapa)).expect("mide");
        assert_eq!(v.acuerdo_decision.aciertos, Some(4));
        assert_eq!(v.acuerdo_decision.cumple, Some(false));
    }

    /// Paquete en memoria para `medir_decision`: `usuario` es la decisión del formulario y `root` la del
    /// informe de Root (sin informe si es `None`).
    fn paquete_decision(usuario: Option<Decision>, root: Option<Decision>) -> Paquete {
        let mut formulario = formulario_en_memoria(&[]);
        formulario.decision = usuario;
        Paquete {
            id: "paquete".into(),
            veredicto: veredicto(root, None, None, &[]),
            formulario: Some(formulario),
        }
    }

    /// Lote en memoria: `acuerdos` con la misma decisión, `desacuerdos` con otra, y `sin_root` con decisión
    /// del usuario pero sin decisión de Root.
    fn lote_decision(acuerdos: usize, desacuerdos: usize, sin_root: usize) -> Vec<Paquete> {
        let mut lote = Vec::new();
        for _ in 0..acuerdos {
            lote.push(paquete_decision(
                Some(Decision::Listo),
                Some(Decision::Listo),
            ));
        }
        for _ in 0..desacuerdos {
            lote.push(paquete_decision(
                Some(Decision::Listo),
                Some(Decision::NoListo),
            ));
        }
        for _ in 0..sin_root {
            lote.push(paquete_decision(Some(Decision::Listo), None));
        }
        lote
    }

    #[test]
    fn validez_decision_24_con_4_sin_root_17_acuerdos_cumple() {
        let paquetes = lote_decision(17, 3, 4);
        let mut avisos = Vec::new();
        let m = medir_decision(&paquetes, &mut avisos);
        assert_eq!(m.casos, 20);
        assert_eq!(m.aciertos, Some(17));
        assert_eq!(m.cumple, Some(true));
        assert_eq!(avisos.len(), 1, "avisos: {avisos:?}");
        assert!(
            avisos[0].contains("4 paquetes con decisión del usuario y sin decisión de Root"),
            "aviso: {}",
            avisos[0]
        );
    }

    #[test]
    fn validez_decision_24_con_4_sin_root_16_acuerdos_no_cumple() {
        let paquetes = lote_decision(16, 4, 4);
        let mut avisos = Vec::new();
        let m = medir_decision(&paquetes, &mut avisos);
        assert_eq!(m.casos, 20);
        assert_eq!(m.aciertos, Some(16));
        assert_eq!(m.cumple, Some(false));
    }

    #[test]
    fn validez_decision_24_decididos_con_20_acuerdos_cumple() {
        let paquetes = lote_decision(20, 4, 0);
        let mut avisos = Vec::new();
        let m = medir_decision(&paquetes, &mut avisos);
        assert_eq!(m.casos, 24);
        assert_eq!(m.aciertos, Some(20));
        assert_eq!(m.cumple, Some(true));
        assert!(avisos.is_empty(), "avisos: {avisos:?}");
    }

    #[test]
    fn validez_decision_24_decididos_con_19_acuerdos_no_cumple() {
        let paquetes = lote_decision(19, 5, 0);
        let mut avisos = Vec::new();
        let m = medir_decision(&paquetes, &mut avisos);
        assert_eq!(m.casos, 24);
        assert_eq!(m.aciertos, Some(19));
        assert_eq!(m.cumple, Some(false));
        assert!(avisos.is_empty(), "avisos: {avisos:?}");
    }

    #[test]
    fn validez_decision_sin_decision_y_sin_informe_quedan_fuera() {
        let mut paquetes = lote_decision(6, 0, 0);
        paquetes.push(paquete_decision(
            Some(Decision::Listo),
            Some(Decision::SinDecision),
        ));
        paquetes.push(paquete_decision(Some(Decision::Listo), None));
        let mut avisos = Vec::new();
        let m = medir_decision(&paquetes, &mut avisos);
        assert_eq!(m.casos, 6);
        assert_eq!(m.aciertos, Some(6));
        assert_eq!(m.cumple, Some(true));
        assert!(
            avisos
                .iter()
                .any(|a| a.contains("2 paquetes con decisión del usuario y sin decisión de Root")),
            "avisos: {avisos:?}"
        );
    }

    #[test]
    fn validez_decision_5_decididos_con_5_acuerdos_no_cumple_y_avisa_minimo() {
        let paquetes = lote_decision(5, 0, 0);
        let mut avisos = Vec::new();
        let m = medir_decision(&paquetes, &mut avisos);
        assert_eq!(m.casos, 5);
        assert_eq!(m.aciertos, Some(5));
        assert_eq!(m.cumple, Some(false));
        assert!(
            avisos
                .iter()
                .any(|a| a.contains("hay 5 paquetes decididos; el mínimo es 6")),
            "avisos: {avisos:?}"
        );
    }

    #[test]
    fn validez_decision_6_sin_decision_de_root_queda_sin_medir() {
        let paquetes = lote_decision(0, 0, 6);
        let mut avisos = Vec::new();
        let m = medir_decision(&paquetes, &mut avisos);
        assert_eq!(m.valor, None);
        assert_eq!(m.casos, 0);
        assert_eq!(m.cumple, None);
        assert_eq!(m.motivo.as_deref(), Some("Root no decidió ningún paquete"));
    }

    #[test]
    fn validez_decision_sin_formularios_con_decision_queda_sin_medir() {
        let mut paquetes = lote_decision(0, 0, 0);
        for _ in 0..6 {
            paquetes.push(paquete_decision(None, Some(Decision::Listo)));
        }
        paquetes.push(Paquete {
            id: "sin-formulario".into(),
            veredicto: veredicto(Some(Decision::Listo), None, None, &[]),
            formulario: None,
        });
        let mut avisos = Vec::new();
        let m = medir_decision(&paquetes, &mut avisos);
        assert_eq!(m.valor, None);
        assert_eq!(m.cumple, None);
        assert_eq!(
            m.motivo.as_deref(),
            Some("ningún formulario tiene decisión")
        );
    }

    #[test]
    fn validez_spearman_orden_igual_da_1() {
        let s = spearman(
            &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
        )
        .expect("definido");
        assert!((s - 1.0).abs() < 1e-9, "spearman {s}");
    }

    #[test]
    fn validez_spearman_orden_invertido_da_menos_1() {
        let s = spearman(
            &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            &[6.0, 5.0, 4.0, 3.0, 2.0, 1.0],
        )
        .expect("definido");
        assert!((s + 1.0).abs() < 1e-9, "spearman {s}");
    }

    #[test]
    fn validez_sin_fuentes_todo_queda_sin_medir() {
        let dir = TempDir::new().expect("temporal");
        let v = validar_con(dir.path(), &falso(Vec::new())).expect("mide");
        for m in [
            &v.exactitud_orden,
            &v.recall,
            &v.recall_linea,
            &v.recall_test,
            &v.acuerdo_decision,
            &v.spearman,
        ] {
            assert_eq!(m.valor, None, "sin fuente no hay valor");
            assert!(m.motivo.is_some(), "sin fuente hay motivo");
            assert_eq!(m.cumple, None);
        }
        assert_eq!(v.recall_linea.umbral, None, "recall_linea no tiene umbral");
        assert_eq!(v.recall_test.umbral, None, "recall_test no tiene umbral");
        assert_eq!(v.kappa_dimension.len(), TODAS_LAS_DIMENSIONES.len());
        assert!(
            v.kappa_dimension
                .iter()
                .all(|k| k.valor.is_none() && k.motivo.is_some())
        );
        assert!(v.kappa_item.is_empty());
    }

    #[test]
    fn validez_evaluador_con_error_aborta_la_medicion() {
        let dir = TempDir::new().expect("temporal");
        escribir(
            &dir.path().join("orden.toml"),
            "[[par]]\ntarea = \"memora\"\nmejor = \"x\"\npeor = \"y\"\nfuente = \"fixture\"\n",
        );
        // Sin fixture para `x`, el evaluador falla: no hay veredicto y la medición no sale.
        assert!(validar_con(dir.path(), &falso(Vec::new())).is_err());
    }

    #[test]
    fn validez_preparar_ciego_arma_paquetes_anonimos() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path().join("casos");
        let repo_ecc = dir.path().join("repos").join("memora-ecc");
        let repo_sdlc = dir.path().join("repos").join("brasa-sdlc");
        repo_con_rastros(&repo_ecc);
        repo_con_rastros(&repo_sdlc);
        let manifiesto = dir.path().join("fuentes.toml");
        escribir(
            &manifiesto,
            &format!(
                "[[fuente]]\ntarea = \"memora\"\norigen = \"ecc-sonnet\"\nrepo = \"{}\"\n\n\
                 [[fuente]]\ntarea = \"brasa\"\norigen = \"sdlc\"\nrepo = \"{}\"\n",
                repo_ecc.display(),
                repo_sdlc.display()
            ),
        );

        let validez = dir.path().join("validez");

        let p =
            preparar_ciego_con(&casos, &manifiesto, 42, &rubricas(), &validez).expect("prepara");
        assert_eq!(p.paquetes.len(), 2);
        assert_ne!(p.paquetes[0], p.paquetes[1], "los ids son distintos");
        assert!(!p.sin_rubricas, "con rúbricas de fixture no hay aviso");

        for id in &p.paquetes {
            assert_eq!(id.len(), 8, "id de 8 caracteres");
            assert!(id.chars().all(|c| c.is_ascii_hexdigit()), "id hexadecimal");
            let paquete = casos.join("ciego").join(id);
            let copia = paquete.join("repo");
            assert!(copia.join("src/lib.rs").is_file(), "el código sí se copia");
            assert!(copia.join("README.md").is_file(), "el README sí se copia");
            for rastro in [
                "AGENTS.md",
                "sdlc.toml",
                "CLAUDE.md",
                ".claude",
                ".git",
                "logs",
                "build.log",
                "target",
                ".ecc-cache",
            ] {
                assert!(!copia.join(rastro).exists(), "{rastro} no debe copiarse");
            }
            let texto = fs::read_to_string(paquete.join("formulario.toml")).expect("formulario");
            assert!(texto.contains("[[item]]"), "el formulario lista ítems");
            assert!(texto.contains("seguridad.secretos") && texto.contains("diseno.modularidad"));
            assert!(
                texto.contains("0: hay un secreto escrito en el código"),
                "lleva las anclas"
            );
            assert!(texto.contains("decision = \"\""), "decisión vacía");
            assert!(
                !texto.contains("ecc-sonnet")
                    && !texto.contains("sdlc")
                    && !texto.contains("memora")
            );
        }

        let clave_texto =
            fs::read_to_string(casos.join("ciego").join(ARCHIVO_CLAVE)).expect("clave");
        let clave: ArchivoClave = toml::from_str(&clave_texto).expect("clave válida");
        assert_eq!(clave.paquete.len(), 2);
        for c in &clave.paquete {
            assert!(!c.id.contains(&c.origen), "el id no contiene el origen");
            let esperado = if c.origen == "ecc-sonnet" {
                "memora"
            } else {
                "brasa"
            };
            assert_eq!(c.tarea, esperado, "la clave mapea id a tarea");
        }
        let ecc = clave
            .paquete
            .iter()
            .find(|c| c.origen == "ecc-sonnet")
            .expect("origen ecc");
        assert!(p.paquetes.contains(&ecc.id));
    }

    /// Repo con un `Cargo.toml` de autor (raíz con `[workspace.package]` y un miembro) y un README con ECC.
    fn repo_con_cargo_y_readme(ruta: &Path) {
        escribir(
            &ruta.join("Cargo.toml"),
            "[package]\nname = \"memora\"\nversion = \"0.1.0\"\nauthors = [\"Ana <ana@ecc.dev>\"]\n\
             repository = \"https://github.com/ecc/memora\"\nhomepage = \"https://ecc.dev\"\n\n\
             [workspace.package]\nauthors = [\"Ana\"]\nlicense = \"MIT\"\n\n[dependencies]\n",
        );
        escribir(
            &ruta.join("crates/uno/Cargo.toml"),
            "[package]\nname = \"uno\"\nversion = \"0.2.0\"\nauthors = [\"Ana\"]\n",
        );
        escribir(&ruta.join("src/lib.rs"), "pub fn f() -> u8 { 1 }\n");
        escribir(&ruta.join("README.md"), "# Memora\n\nHecho con ECC\n");
    }

    /// Manifiesto con una sola fuente, `repo` como repo bueno. Devuelve su ruta.
    fn manifiesto_de_una_fuente(dir: &Path, repo: &Path) -> PathBuf {
        let ruta = dir.join("fuentes.toml");
        escribir(
            &ruta,
            &format!(
                "[[fuente]]\ntarea = \"memora\"\norigen = \"ecc-sonnet\"\nrepo = \"{}\"\n",
                repo.display()
            ),
        );
        ruta
    }

    /// Lee `rastros-<id>.toml` del armado como tabla TOML. Las listas viven en la carpeta de validez.
    fn rastros_de(validez: &Path, id: &str) -> toml::Table {
        let ruta = validez.join(format!("rastros-{id}.toml"));
        let texto = fs::read_to_string(&ruta).expect("el paquete tiene su lista de rastros");
        toml::from_str(&texto).expect("la lista es TOML")
    }

    /// Apariciones de una lista de rastros como (archivo, línea, palabra).
    fn apariciones(tabla: &toml::Table) -> Vec<(String, i64, String)> {
        let Some(lista) = tabla.get("aparicion").and_then(toml::Value::as_array) else {
            return Vec::new();
        };
        lista
            .iter()
            .map(|a| {
                let t = a.as_table().expect("aparición con campos");
                (
                    t["archivo"].as_str().expect("archivo").to_string(),
                    t["linea"].as_integer().expect("linea"),
                    t["palabra"].as_str().expect("palabra").to_string(),
                )
            })
            .collect()
    }

    #[test]
    fn validez_rastros_cargo_pierde_authors_repository_y_homepage() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path().join("casos");
        let repo = dir.path().join("repos").join("memora");
        repo_con_cargo_y_readme(&repo);
        let manifiesto = manifiesto_de_una_fuente(dir.path(), &repo);
        let validez = dir.path().join("validez");
        let p =
            preparar_ciego_con(&casos, &manifiesto, 42, &rubricas(), &validez).expect("prepara");
        let copia = casos.join("ciego").join(&p.paquetes[0]).join("repo");

        let raiz: toml::Table =
            toml::from_str(&fs::read_to_string(copia.join("Cargo.toml")).expect("raíz"))
                .expect("TOML");
        let paquete = raiz["package"].as_table().expect("[package]");
        for clave in ["authors", "repository", "homepage"] {
            assert!(!paquete.contains_key(clave), "la raíz no trae {clave}");
        }
        assert_eq!(paquete["name"].as_str(), Some("memora"));
        assert_eq!(paquete["version"].as_str(), Some("0.1.0"));
        let workspace = raiz["workspace"]["package"]
            .as_table()
            .expect("[workspace.package]");
        assert!(
            !workspace.contains_key("authors"),
            "[workspace.package] tampoco"
        );
        assert_eq!(workspace["license"].as_str(), Some("MIT"), "lo demás queda");

        let miembro: toml::Table = toml::from_str(
            &fs::read_to_string(copia.join("crates/uno/Cargo.toml")).expect("miembro"),
        )
        .expect("TOML");
        let paquete = miembro["package"].as_table().expect("[package]");
        assert!(
            !paquete.contains_key("authors"),
            "el miembro tampoco trae authors"
        );
        assert_eq!(paquete["name"].as_str(), Some("uno"));
        assert_eq!(paquete["version"].as_str(), Some("0.2.0"));
    }

    #[test]
    fn validez_rastros_readme_con_ecc_sale_con_archivo_y_linea() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path().join("casos");
        let repo = dir.path().join("repos").join("memora");
        repo_con_cargo_y_readme(&repo);
        let manifiesto = manifiesto_de_una_fuente(dir.path(), &repo);
        let validez = dir.path().join("validez");
        let p =
            preparar_ciego_con(&casos, &manifiesto, 42, &rubricas(), &validez).expect("prepara");
        let apar = apariciones(&rastros_de(&validez, &p.paquetes[0]));
        assert!(
            apar.contains(&("README.md".to_string(), 3, "ECC".to_string())),
            "el README sale con su línea: {apar:?}"
        );
        assert!(
            apar.iter().all(|(archivo, _, _)| archivo != "src/lib.rs"),
            "un archivo sin palabras no sale: {apar:?}"
        );
        assert!(
            apar.iter().all(|(archivo, _, _)| archivo != "Cargo.toml"),
            "los autores ya se borraron antes de revisar: {apar:?}"
        );
    }

    #[test]
    fn validez_rastros_recclamo_cuenta_como_ecc() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path().join("casos");
        let repo = dir.path().join("repos").join("fuente");
        escribir(&repo.join("notas.md"), "recclamo, y ecc.\n");
        let manifiesto = manifiesto_de_una_fuente(dir.path(), &repo);
        let validez = dir.path().join("validez");
        let p =
            preparar_ciego_con(&casos, &manifiesto, 42, &rubricas(), &validez).expect("prepara");
        let apar = apariciones(&rastros_de(&validez, &p.paquetes[0]));
        assert_eq!(
            apar,
            vec![
                ("notas.md".to_string(), 1, "ecc".to_string()),
                ("notas.md".to_string(), 1, "ecc".to_string()),
            ],
            "la subcadena cuenta: recclamo y el ecc suelto"
        );
    }

    #[test]
    fn validez_rastros_cargo_sin_claves_de_autor_se_reescribe_sin_comentarios() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path().join("casos");
        let repo = dir.path().join("repos").join("fuente");
        escribir(
            &repo.join("Cargo.toml"),
            "# Comentario del autor\n[package]\nname = \"sinautor\"\nversion = \"0.3.0\"\n",
        );
        let manifiesto = manifiesto_de_una_fuente(dir.path(), &repo);
        let validez = dir.path().join("validez");
        let p =
            preparar_ciego_con(&casos, &manifiesto, 42, &rubricas(), &validez).expect("prepara");
        let copia = casos.join("ciego").join(&p.paquetes[0]).join("repo");
        let texto = fs::read_to_string(copia.join("Cargo.toml")).expect("copiado");
        assert!(
            !texto.contains("Comentario"),
            "sin authors también se reescribe y pierde el comentario: {texto}"
        );
        let tabla: toml::Table = toml::from_str(&texto).expect("sigue siendo TOML");
        assert_eq!(tabla["package"]["name"].as_str(), Some("sinautor"));
    }

    #[test]
    fn validez_rastros_cargo_sin_parsear_queda_como_esta_y_se_anota() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path().join("casos");
        let repo = dir.path().join("repos").join("fuente");
        let roto = "[package\nname = \"roto\"\n";
        escribir(&repo.join("Cargo.toml"), roto);
        let manifiesto = manifiesto_de_una_fuente(dir.path(), &repo);
        let validez = dir.path().join("validez");
        let p =
            preparar_ciego_con(&casos, &manifiesto, 42, &rubricas(), &validez).expect("prepara");
        let copia = casos.join("ciego").join(&p.paquetes[0]).join("repo");
        assert_eq!(
            fs::read_to_string(copia.join("Cargo.toml")).expect("copiado"),
            roto,
            "un Cargo.toml que no parsea no se toca"
        );
        let tabla = rastros_de(&validez, &p.paquetes[0]);
        let avisos = tabla
            .get("avisos")
            .and_then(toml::Value::as_array)
            .expect("hay avisos");
        assert!(
            avisos
                .iter()
                .any(|a| a.as_str().is_some_and(|t| t.contains("Cargo.toml"))),
            "el aviso nombra el archivo: {avisos:?}"
        );
    }

    #[test]
    fn validez_rastros_binario_no_se_revisa() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path().join("casos");
        let repo = dir.path().join("repos").join("fuente");
        fs::create_dir_all(&repo).expect("repo");
        fs::write(repo.join("datos.bin"), b"\x00ECC\x00").expect("binario con nulos");
        fs::write(repo.join("latin.txt"), [0xff, b'E', b'C', b'C', b'\n']).expect("no UTF-8");
        let manifiesto = manifiesto_de_una_fuente(dir.path(), &repo);
        let validez = dir.path().join("validez");
        let p =
            preparar_ciego_con(&casos, &manifiesto, 42, &rubricas(), &validez).expect("prepara");
        let apar = apariciones(&rastros_de(&validez, &p.paquetes[0]));
        assert!(apar.is_empty(), "los binarios no se revisan: {apar:?}");
    }

    #[test]
    fn validez_rastros_subcadena_sin_distinguir_mayusculas() {
        let texto = "Hecho con ECC; Claude, sonnet-4 y Opus.\nopus2, xopus y recclamo cuentan.\n";
        assert_eq!(
            buscar_palabras(texto),
            vec![
                (1, "ECC".to_string()),
                (1, "Claude".to_string()),
                (1, "sonnet".to_string()),
                (1, "Opus".to_string()),
                (2, "opus".to_string()),
                (2, "opus".to_string()),
                (2, "ecc".to_string()),
            ]
        );
    }

    #[test]
    fn validez_rastros_buscar_palabras_encuentra_opus_pegado_y_sdlc_con_guion_bajo() {
        let hallazgos = buscar_palabras("modelo opus2 y SDLC_v1");
        assert!(
            hallazgos.contains(&(1, "opus".to_string())),
            "opus pegado a un dígito cuenta: {hallazgos:?}"
        );
        assert!(
            hallazgos.contains(&(1, "SDLC".to_string())),
            "SDLC seguido de _ cuenta: {hallazgos:?}"
        );
    }

    #[test]
    fn validez_preparar_ciego_rechaza_carpeta_existente() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path().join("casos");
        escribir(&casos.join("ciego").join("previo.txt"), "de otra corrida\n");
        let repo = dir.path().join("repos").join("fuente");
        repo_con_rastros(&repo);
        let manifiesto = dir.path().join("fuentes.toml");
        escribir(
            &manifiesto,
            &format!(
                "[[fuente]]\ntarea = \"memora\"\norigen = \"ecc\"\nrepo = \"{}\"\n",
                repo.display()
            ),
        );
        let validez = dir.path().join("validez");
        assert!(preparar_ciego_con(&casos, &manifiesto, 1, &rubricas(), &validez).is_err());
    }

    #[test]
    fn validez_preparar_ciego_no_deja_listas_de_rastros_en_la_carpeta_de_los_paquetes() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path().join("casos");
        let home = dir.path().join("home");
        let repo = dir.path().join("repos").join("fuente");
        repo_con_rastros(&repo);
        let manifiesto = manifiesto_de_una_fuente(dir.path(), &repo);
        let p = preparar_ciego(&casos, &manifiesto, 42, &home).expect("prepara");

        let en_ciego: Vec<String> = fs::read_dir(casos.join("ciego"))
            .expect("carpeta de paquetes")
            .map(|e| {
                e.expect("entrada")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert!(
            en_ciego.iter().all(|n| !n.starts_with("rastros-")),
            "casos/ciego no tiene listas de rastros: {en_ciego:?}"
        );
        for id in &p.paquetes {
            let lista = home.join("validez").join(format!("rastros-{id}.toml"));
            assert!(
                lista.is_file(),
                "la lista va a validez/: {}",
                lista.display()
            );
        }
    }

    #[test]
    fn validez_rastros_json_nombra_listas_que_existen_en_validez() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path().join("casos");
        let home = dir.path().join("home");
        let repo = dir.path().join("repos").join("fuente");
        repo_con_rastros(&repo);
        let manifiesto = manifiesto_de_una_fuente(dir.path(), &repo);
        preparar_ciego(&casos, &manifiesto, 42, &home).expect("prepara");

        let texto = fs::read_to_string(ruta_rastros_en(&home)).expect("rastros.json");
        let lista: Vec<ResumenRastros> = serde_json::from_str(&texto).expect("rastros.json válido");
        assert_eq!(lista.len(), 1, "un paquete, una entrada: {texto}");
        for resumen in &lista {
            assert!(
                home.join("validez").join(&resumen.archivo).is_file(),
                "{} existe en validez/",
                resumen.archivo
            );
        }
    }

    #[test]
    fn validez_texto_del_formulario_no_pide_eficiencia() {
        let rubricas = crate::oracle::rubrica::cargar_embebidas().expect("rúbricas embebidas");
        let texto = texto_formulario_items(&rubricas);
        assert!(
            !texto.contains("id = \"eficiencia."),
            "el formulario no pide ítems de Eficiencia"
        );
        assert!(
            !texto.contains("dimension = \"eficiencia\""),
            "el formulario no pide Eficiencia"
        );
        assert!(texto.contains("seguridad.secretos"));
        assert!(texto.contains("pruebas.mutacion"));
    }

    #[test]
    fn validez_formulario_viejo_con_eficiencia_se_sigue_leyendo() {
        let texto = "id = \"x\"\ndecision = \"listo\"\norden = \"\"\n\
                     \n[[item]]\nid = \"eficiencia.tiempo\"\ndimension = \"eficiencia\"\nnivel = 2\n\
                     \n[[item]]\nid = \"eficiencia.capacidad\"\ndimension = \"eficiencia\"\nnivel = \"\"\n";
        let f = parsear_formulario(texto, "x").expect("formulario viejo sin error");
        let tiempo = f
            .items
            .iter()
            .find(|i| i.id == "eficiencia.tiempo")
            .expect("ítem de tiempo");
        assert_eq!(tiempo.nivel, Some(2));
        let capacidad = f
            .items
            .iter()
            .find(|i| i.id == "eficiencia.capacidad")
            .expect("ítem de capacidad");
        assert_eq!(capacidad.nivel, None);
    }

    #[test]
    fn validez_formulario_a_medio_llenar_no_cuenta_y_avisa() {
        let dir = TempDir::new().expect("temporal");
        let (casos, ids) = preparar_seis(dir.path());
        let mut mapa = Vec::new();
        for (i, id) in ids.iter().enumerate() {
            let nivel_root = u8::try_from(i % 4).expect("nivel");
            if i < 4 {
                // Cuatro formularios con nivel del usuario, distinto por paquete.
                llenar(&casos, id, "listo", "\"\"", &nivel_root.to_string(), "\"\"");
            } else {
                // Dos a medio llenar: el nivel del ítem queda vacío.
                llenar(&casos, id, "listo", "\"\"", "\"\"", "\"\"");
            }
            mapa.push(clave(
                &clave_de_ciego(id),
                veredicto(
                    Some(Decision::Listo),
                    None,
                    None,
                    &[
                        ("seguridad.secretos", nivel_root),
                        ("diseno.modularidad", 1),
                    ],
                ),
            ));
        }
        let v = validar_con(&casos, &falso(mapa)).expect("mide");
        let secretos = kappa_de(&v.kappa_item, "seguridad.secretos");
        assert_eq!(
            secretos.casos, 4,
            "solo los cuatro formularios llenos entran"
        );
        assert!(cerca(secretos.valor.expect("kappa de los llenos"), 1.0));
        assert!(
            v.avisos.iter().any(|a| a.contains("sin nivel")),
            "el aviso dice que faltan niveles: {:?}",
            v.avisos
        );
    }

    /// Busca el detalle del par cuyo `mejor` es `mejor`. Falla si no hay.
    fn par_de<'a>(pares: &'a [DetallePar], mejor: &str) -> &'a DetallePar {
        pares
            .iter()
            .find(|p| p.mejor == mejor)
            .expect("par en el detalle")
    }

    #[test]
    fn validez_pares_identifica_el_par_fallido() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir(
            &casos.join("orden.toml"),
            "[[par]]\ntarea = \"memora\"\nmejor = \"a\"\npeor = \"b\"\nfuente = \"fixture\"\n\n\
             [[par]]\ntarea = \"memora\"\nmejor = \"c\"\npeor = \"d\"\nfuente = \"fixture\"\n",
        );
        // El primer par falla: `a` tiene global menor que `b`. El segundo ordena bien.
        let mapa = falso(vec![
            clave(
                "a",
                veredicto(Some(Decision::Listo), Some(0.5), Some(0.7), &[]),
            ),
            clave(
                "b",
                veredicto(Some(Decision::Listo), Some(0.9), Some(0.6), &[]),
            ),
            clave(
                "c",
                veredicto(Some(Decision::Listo), Some(0.9), Some(0.8), &[]),
            ),
            clave(
                "d",
                veredicto(Some(Decision::Listo), Some(0.4), Some(0.2), &[]),
            ),
        ]);
        let v = validar_con(casos, &mapa).expect("mide");
        assert_eq!(v.pares.len(), 2, "un detalle por par");
        let fallido = par_de(&v.pares, "a");
        assert_eq!(fallido.tarea, "memora");
        assert_eq!(fallido.peor, "b");
        assert!(!fallido.acierto);
        assert_eq!(fallido.decision_mejor, Some(Decision::Listo));
        assert_eq!(fallido.decision_peor, Some(Decision::Listo));
        assert_eq!(fallido.global_mejor, Some(0.5));
        assert_eq!(fallido.global_peor, Some(0.9));
        assert_eq!(fallido.completitud_mejor, Some(0.7));
        assert_eq!(fallido.completitud_peor, Some(0.6));
        assert_eq!(fallido.criterio, "global");
        let bien = par_de(&v.pares, "c");
        assert!(bien.acierto, "el segundo par ordena bien");
        assert_eq!(bien.criterio, "global");
    }

    #[test]
    fn validez_pares_criterio_decision_completitud_y_sin_orden() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir(
            &casos.join("orden.toml"),
            "[[par]]\ntarea = \"memora\"\nmejor = \"d1\"\npeor = \"d2\"\nfuente = \"fixture\"\n\n\
             [[par]]\ntarea = \"memora\"\nmejor = \"g1\"\npeor = \"g2\"\nfuente = \"fixture\"\n\n\
             [[par]]\ntarea = \"memora\"\nmejor = \"c1\"\npeor = \"c2\"\nfuente = \"fixture\"\n\n\
             [[par]]\ntarea = \"memora\"\nmejor = \"s1\"\npeor = \"s2\"\nfuente = \"fixture\"\n",
        );
        let mapa = falso(vec![
            // Decisión distinta: `Listo` pesa más que `NoListo`, aunque el global sea menor.
            clave(
                "d1",
                veredicto(Some(Decision::Listo), Some(0.1), Some(0.1), &[]),
            ),
            clave(
                "d2",
                veredicto(Some(Decision::NoListo), Some(0.9), Some(0.9), &[]),
            ),
            // Misma decisión: manda el global.
            clave(
                "g1",
                veredicto(Some(Decision::Listo), Some(0.6), Some(0.2), &[]),
            ),
            clave(
                "g2",
                veredicto(Some(Decision::Listo), Some(0.4), Some(0.9), &[]),
            ),
            // Sin global en ninguno: manda la completitud.
            clave("c1", veredicto(Some(Decision::Listo), None, Some(0.8), &[])),
            clave("c2", veredicto(Some(Decision::Listo), None, Some(0.3), &[])),
            // Sin decisión del mejor: sin orden, y el par falla.
            clave("s1", veredicto(None, Some(0.9), Some(0.9), &[])),
            clave(
                "s2",
                veredicto(Some(Decision::Listo), Some(0.1), Some(0.1), &[]),
            ),
        ]);
        let v = validar_con(casos, &mapa).expect("mide");
        let d = par_de(&v.pares, "d1");
        assert_eq!(d.criterio, "decision");
        assert!(d.acierto);
        let g = par_de(&v.pares, "g1");
        assert_eq!(g.criterio, "global");
        assert!(g.acierto);
        let c = par_de(&v.pares, "c1");
        assert_eq!(c.criterio, "completitud");
        assert!(c.acierto);
        assert_eq!(c.global_mejor, None);
        let s = par_de(&v.pares, "s1");
        assert_eq!(s.criterio, "sin_orden");
        assert!(!s.acierto, "sin orden el par falla");
        assert_eq!(s.decision_mejor, None);
        assert_eq!(s.decision_peor, Some(Decision::Listo));
    }

    #[test]
    fn validez_pares_no_cambia_exactitud_orden() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir(
            &casos.join("orden.toml"),
            "[[par]]\ntarea = \"memora\"\nmejor = \"x1\"\npeor = \"x2\"\nfuente = \"fixture\"\n\n\
             [[par]]\ntarea = \"memora\"\nmejor = \"y1\"\npeor = \"y2\"\nfuente = \"fixture\"\n\n\
             [[par]]\ntarea = \"memora\"\nmejor = \"z1\"\npeor = \"z2\"\nfuente = \"fixture\"\n",
        );
        // Un acierto por decisión, un fallo por global y un empate por global (cuenta como fallo).
        let mapa = falso(vec![
            clave("x1", veredicto(Some(Decision::Listo), Some(0.9), None, &[])),
            clave(
                "x2",
                veredicto(Some(Decision::NoListo), Some(0.1), None, &[]),
            ),
            clave("y1", veredicto(Some(Decision::Listo), Some(0.3), None, &[])),
            clave("y2", veredicto(Some(Decision::Listo), Some(0.8), None, &[])),
            clave("z1", veredicto(Some(Decision::Listo), Some(0.5), None, &[])),
            clave("z2", veredicto(Some(Decision::Listo), Some(0.5), None, &[])),
        ]);
        let v = validar_con(casos, &mapa).expect("mide");
        assert_eq!(v.exactitud_orden.aciertos, Some(1));
        assert_eq!(v.exactitud_orden.casos, 3);
        assert!(cerca(v.exactitud_orden.valor.expect("medida"), 1.0 / 3.0));
        assert_eq!(v.exactitud_orden.cumple, Some(false));
        assert_eq!(v.pares.len(), 3);
        let aciertos_pares = v.pares.iter().filter(|p| p.acierto).count() as u32;
        assert_eq!(Some(aciertos_pares), v.exactitud_orden.aciertos);
    }

    #[test]
    fn validez_viejo_sin_pares_lee_vacio() {
        let dir = TempDir::new().expect("temporal");
        let v = validar_con(dir.path(), &falso(Vec::new())).expect("mide");
        let mut json = serde_json::to_value(&v).expect("serializa");
        let mapa = json.as_object_mut().expect("objeto");
        assert!(
            mapa.remove("pares").is_some(),
            "la clave pares se serializa"
        );
        let viejo: Validez = serde_json::from_value(json).expect("lee un validez sin pares");
        assert!(viejo.pares.is_empty());
        assert_eq!(viejo.exactitud_orden, v.exactitud_orden);
    }

    /// Puntaje de `dimension` sin valor: `no_aplica`, como una tarea que no pide la dimensión.
    fn puntaje_no_aplica(dimension: Dimension) -> Puntaje {
        Puntaje {
            valor: 0.0,
            no_aplica: Some("la tarea no pide la dimensión".into()),
            ..puntaje(dimension, 0.0, vec![])
        }
    }

    /// Veredicto con decisión, global y puntajes dados.
    fn veredicto_con(decision: Decision, global: f32, puntajes: Vec<Puntaje>) -> Veredicto {
        Veredicto {
            informe: Some(informe(decision)),
            global: Some(global),
            puntajes,
            ..Veredicto::default()
        }
    }

    #[test]
    fn orden_comun_empate_en_dimensiones_comunes_no_es_acierto() {
        // Control: Funciona 0,6 y Pruebas 0,8, global 0,7. Bug: Funciona 0,6 y Pruebas no_aplica, global 0,6.
        // `ordena` acierta por global (0,7 > 0,6). Solo Funciona es común, y ahí hay empate.
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir(
            &casos.join("orden.toml"),
            "[[par]]\ntarea = \"memora\"\nmejor = \"control\"\npeor = \"bug\"\nfuente = \"fixture\"\n",
        );
        let mapa = falso(vec![
            clave(
                "control",
                veredicto_con(
                    Decision::Listo,
                    0.7,
                    vec![
                        puntaje(Dimension::Funciona, 0.6, vec![]),
                        puntaje(Dimension::Pruebas, 0.8, vec![]),
                    ],
                ),
            ),
            clave(
                "bug",
                veredicto_con(
                    Decision::Listo,
                    0.6,
                    vec![
                        puntaje(Dimension::Funciona, 0.6, vec![]),
                        puntaje_no_aplica(Dimension::Pruebas),
                    ],
                ),
            ),
        ]);
        let v = validar_con(casos, &mapa).expect("mide");
        assert_eq!(v.pares[0].criterio, "global");
        assert_eq!(v.exactitud_orden.aciertos, Some(1));
        assert_eq!(v.exactitud_orden_comun.aciertos, Some(0));
        assert_eq!(v.exactitud_orden_comun.casos, 1);
        assert_eq!(v.exactitud_orden_comun.cumple, None);
    }

    #[test]
    fn orden_comun_acierta_si_el_mejor_gana_en_lo_comun() {
        // Pruebas solo está en el control. En Funciona, el control gana 0,9 a 0,3: acierto en las dos.
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir(
            &casos.join("orden.toml"),
            "[[par]]\ntarea = \"memora\"\nmejor = \"control\"\npeor = \"bug\"\nfuente = \"fixture\"\n",
        );
        let mapa = falso(vec![
            clave(
                "control",
                veredicto_con(
                    Decision::Listo,
                    0.85,
                    vec![
                        puntaje(Dimension::Funciona, 0.9, vec![]),
                        puntaje(Dimension::Pruebas, 0.8, vec![]),
                    ],
                ),
            ),
            clave(
                "bug",
                veredicto_con(
                    Decision::Listo,
                    0.3,
                    vec![
                        puntaje(Dimension::Funciona, 0.3, vec![]),
                        puntaje_no_aplica(Dimension::Pruebas),
                    ],
                ),
            ),
        ]);
        let v = validar_con(casos, &mapa).expect("mide");
        assert_eq!(v.exactitud_orden.aciertos, Some(1));
        assert_eq!(v.exactitud_orden_comun.aciertos, Some(1));
        assert_eq!(v.exactitud_orden_comun.casos, 1);
        assert!(v.pares[0].acierto);
    }

    #[test]
    fn ordena_comun_sin_dimensiones_comunes_no_ordena() {
        let mejor = veredicto_con(
            Decision::Listo,
            0.9,
            vec![puntaje(Dimension::Pruebas, 0.9, vec![])],
        );
        let peor = veredicto_con(
            Decision::Listo,
            0.1,
            vec![puntaje(Dimension::Funciona, 0.1, vec![])],
        );
        assert!(!ordena_comun(&mejor, &peor));
    }

    #[test]
    fn validez_viejo_sin_exactitud_comun_lee_sin_medir() {
        let dir = TempDir::new().expect("temporal");
        let v = validar_con(dir.path(), &falso(Vec::new())).expect("mide");
        let mut json = serde_json::to_value(&v).expect("serializa");
        let mapa = json.as_object_mut().expect("objeto");
        assert!(
            mapa.remove("exactitud_orden_comun").is_some(),
            "la clave exactitud_orden_comun se serializa"
        );
        let viejo: Validez = serde_json::from_value(json).expect("lee un validez sin la métrica");
        assert_eq!(viejo.exactitud_orden_comun.valor, None);
        assert!(viejo.exactitud_orden_comun.motivo.is_some());
    }

    /// Escribe `defectos.toml` con un `[[defecto]]` por `(archivo, linea)`, todos de `memora` en `r`.
    fn escribir_defectos(casos: &Path, defectos: &[(&str, u32)]) {
        let mut texto = String::new();
        for (archivo, linea) in defectos {
            texto += &format!(
                "[[defecto]]\ntarea = \"memora\"\nrepo = \"r\"\narchivo = \"{archivo}\"\nlinea = {linea}\n\
                 fuente = \"revisión fixture\"\ndetalle = \"defecto fixture\"\n\n"
            );
        }
        escribir(&casos.join("defectos.toml"), &texto);
    }

    #[test]
    fn validez_defectos_identifica_el_encontrado_y_el_perdido() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos(casos, &[("src/a.rs", 20), ("src/a.rs", 40)]);
        // El hallazgo de 22 queda a 2 líneas del primer defecto. El de 50 queda a 10 del segundo.
        let mut juez = hallazgo("src/a.rs", 22);
        juez.fuente = Fuente::Juez {
            modelo: "modelo-fixture".into(),
        };
        let v_root = Veredicto {
            hallazgos: vec![juez, hallazgo("src/a.rs", 50)],
            ..Veredicto::default()
        };
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        assert_eq!(v.defectos.len(), 2, "un detalle por defecto");
        let encontrado = &v.defectos[0];
        assert!(
            encontrado.encontrado,
            "el hallazgo de 22 cubre el defecto de 20"
        );
        assert_eq!(encontrado.tarea, "memora");
        assert_eq!(encontrado.repo, "r");
        assert_eq!(encontrado.archivo, "src/a.rs");
        assert_eq!(encontrado.linea, 20);
        assert_eq!(
            encontrado.hallazgo_cercano,
            Some(HallazgoCercano {
                linea: 22,
                fuente: Fuente::Juez {
                    modelo: "modelo-fixture".into(),
                },
                distancia: 2,
            })
        );
        let perdido = &v.defectos[1];
        assert!(!perdido.encontrado, "el hallazgo de 50 queda fuera de ±3");
        assert_eq!(perdido.linea, 40);
        assert_eq!(
            perdido.hallazgo_cercano,
            Some(HallazgoCercano {
                linea: 50,
                fuente: Fuente::Sonda("fixture".into()),
                distancia: 10,
            })
        );
    }

    #[test]
    fn validez_defectos_sin_hallazgo_en_el_archivo_da_null() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos(casos, &[("src/a.rs", 20)]);
        // El hallazgo cae en otro archivo: no es cercano al defecto.
        let v_root = Veredicto {
            hallazgos: vec![hallazgo("src/b.rs", 20)],
            ..Veredicto::default()
        };
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        let detalle = &v.defectos[0];
        assert!(!detalle.encontrado);
        assert_eq!(detalle.hallazgo_cercano, None);
        let json = serde_json::to_value(detalle).expect("serializa");
        assert_eq!(
            json.get("hallazgo_cercano"),
            Some(&serde_json::Value::Null),
            "la clave existe con null"
        );
    }

    #[test]
    fn validez_defectos_elige_el_mas_cercano() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos(casos, &[("src/a.rs", 20)]);
        // El de 14 va primero y queda a 6. El de 19 queda a 1. El de otro archivo, a 0, no cuenta.
        let v_root = Veredicto {
            hallazgos: vec![
                hallazgo("src/a.rs", 14),
                hallazgo("src/otro.rs", 20),
                hallazgo("src/a.rs", 19),
            ],
            ..Veredicto::default()
        };
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        let cercano = v.defectos[0]
            .hallazgo_cercano
            .clone()
            .expect("hay hallazgo en el archivo");
        assert_eq!(cercano.linea, 19);
        assert_eq!(cercano.distancia, 1);
    }

    #[test]
    fn validez_defectos_no_cambia_recall() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos(
            casos,
            &[("src/a.rs", 20), ("src/a.rs", 40), ("src/b.rs", 20)],
        );
        // Caso mixto: uno encontrado, uno con hallazgo lejano y uno sin hallazgo en su archivo.
        let v_root = Veredicto {
            hallazgos: vec![
                hallazgo("src/a.rs", 22),
                hallazgo("src/a.rs", 50),
                hallazgo("src/c.rs", 20),
            ],
            ..Veredicto::default()
        };
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        let encontrados = v.defectos.iter().filter(|d| d.encontrado).count() as u32;
        assert_eq!(encontrados, 1);
        assert_eq!(v.recall.aciertos, Some(encontrados));
        assert_eq!(v.recall.casos, v.defectos.len() as u32);
        assert!(cerca(v.recall.valor.expect("medida"), 1.0 / 3.0));
    }

    #[test]
    fn validez_viejo_sin_defectos_lee_vacio() {
        let dir = TempDir::new().expect("temporal");
        let v = validar_con(dir.path(), &falso(Vec::new())).expect("mide");
        let mut json = serde_json::to_value(&v).expect("serializa");
        let mapa = json.as_object_mut().expect("objeto");
        assert!(
            mapa.remove("defectos").is_some(),
            "la clave defectos se serializa"
        );
        let viejo: Validez = serde_json::from_value(json).expect("lee un validez sin defectos");
        assert!(viejo.defectos.is_empty());
        assert_eq!(viejo.recall, v.recall);
    }

    #[test]
    fn validez_evidencia_cercana_sin_hallazgo_no_es_encontrado() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos(casos, &[("src/a.rs", 100)]);
        // Sin hallazgos. La evidencia cita una línea a 1 del defecto.
        let mut v_root = veredicto(None, None, None, &[("seguridad.secretos", 2)]);
        v_root.puntajes[0].items[0].evidencia = vec!["src/a.rs:101".into()];
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        let detalle = &v.defectos[0];
        assert!(!detalle.encontrado, "sin hallazgo no hay encontrado");
        assert!(detalle.en_evidencia, "la cita cae a 1 línea del defecto");
        assert_eq!(v.recall.aciertos, Some(0));
    }

    #[test]
    fn validez_evidencia_lejana_u_otro_archivo_no_cuenta() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos(casos, &[("src/a.rs", 100)]);
        // Ninguna cita cae a 3 líneas o menos del defecto en su archivo. La última no tiene forma archivo:linea.
        let mut v_root = veredicto(None, None, None, &[("seguridad.secretos", 2)]);
        v_root.puntajes[0].items[0].evidencia = vec![
            "src/a.rs:110".into(),
            "src/b.rs:100".into(),
            "test_x::t: pasa".into(),
        ];
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        assert!(!v.defectos[0].en_evidencia);
    }

    #[test]
    fn validez_evidencia_acepta_prefijo_y_borde() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos(casos, &[("src/a.rs", 100)]);
        let correr = |cita: &str| {
            let mut v_root = veredicto(None, None, None, &[("seguridad.secretos", 2)]);
            v_root.puntajes[0].items[0].evidencia = vec![cita.into()];
            validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide")
        };
        // El borde son 3 líneas: cuenta. Una más queda fuera.
        assert!(correr("./src/a.rs:103").defectos[0].en_evidencia);
        assert!(!correr("src/a.rs:104").defectos[0].en_evidencia);
    }

    #[test]
    fn validez_evidencia_no_cambia_recall() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos(casos, &[("src/a.rs", 100)]);
        // Hallazgo a 3 líneas y sin evidencia: sigue siendo encontrado.
        let v_root = Veredicto {
            hallazgos: vec![hallazgo("src/a.rs", 103)],
            ..Veredicto::default()
        };
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        assert!(v.defectos[0].encontrado);
        assert!(!v.defectos[0].en_evidencia, "sin evidencia no hay cita");
        assert_eq!(v.recall.valor, Some(1.0));
        assert_eq!(v.recall.aciertos, Some(1));
    }

    #[test]
    fn validez_viejo_defecto_sin_en_evidencia_lee_false() {
        let dir = TempDir::new().expect("temporal");
        escribir_defectos(dir.path(), &[("src/a.rs", 20)]);
        let v =
            validar_con(dir.path(), &falso(vec![clave("r", Veredicto::default())])).expect("mide");
        let mut json = serde_json::to_value(&v.defectos[0]).expect("serializa");
        assert!(
            json.as_object_mut()
                .expect("objeto")
                .remove("en_evidencia")
                .is_some(),
            "la clave en_evidencia se serializa"
        );
        let viejo: DetalleDefecto =
            serde_json::from_value(json).expect("lee un defecto sin en_evidencia");
        assert!(!viejo.en_evidencia);
    }

    /// Veredicto de Root con un hallazgo descartado en `archivo` a `linea`. Sin hallazgos.
    fn con_descartado(archivo: &str, linea: u32) -> Veredicto {
        Veredicto {
            hallazgos_descartados: vec![crate::tipos::HallazgoDescartado {
                archivo: archivo.into(),
                linea,
                item: "seguridad.secretos".into(),
                motivo: "sin requisito afectado".into(),
            }],
            ..Veredicto::default()
        }
    }

    #[test]
    fn validez_descartado_cerca_informa_sin_contar_recall() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos(casos, &[("src/a.rs", 100)]);
        // Un descartado a 2 líneas del defecto y ningún hallazgo.
        let v = validar_con(
            casos,
            &falso(vec![clave("r", con_descartado("src/a.rs", 102))]),
        )
        .expect("mide");
        let detalle = &v.defectos[0];
        assert!(!detalle.encontrado, "un descartado no es encontrado");
        assert!(detalle.descartado_cerca, "el descartado cae a 2 líneas");
        assert_eq!(
            v.recall.aciertos,
            Some(0),
            "un descartado no cuenta en recall"
        );
    }

    #[test]
    fn validez_descartado_a_10_lineas_no_es_cerca() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos(casos, &[("src/a.rs", 100)]);
        let v = validar_con(
            casos,
            &falso(vec![clave("r", con_descartado("src/a.rs", 110))]),
        )
        .expect("mide");
        assert!(!v.defectos[0].descartado_cerca, "a 10 líneas queda fuera");
    }

    #[test]
    fn validez_descartado_otro_archivo_no_es_cerca() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos(casos, &[("src/a.rs", 100)]);
        let v = validar_con(
            casos,
            &falso(vec![clave("r", con_descartado("src/b.rs", 100))]),
        )
        .expect("mide");
        assert!(!v.defectos[0].descartado_cerca, "otro archivo no cuenta");
    }

    #[test]
    fn validez_sin_descartados_da_descartado_cerca_false() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos(casos, &[("src/a.rs", 100)]);
        let v = validar_con(casos, &falso(vec![clave("r", Veredicto::default())])).expect("mide");
        assert!(!v.defectos[0].descartado_cerca);
    }

    #[test]
    fn validez_viejo_defecto_sin_descartado_cerca_lee_false() {
        let dir = TempDir::new().expect("temporal");
        escribir_defectos(dir.path(), &[("src/a.rs", 20)]);
        let v =
            validar_con(dir.path(), &falso(vec![clave("r", Veredicto::default())])).expect("mide");
        let mut json = serde_json::to_value(&v.defectos[0]).expect("serializa");
        assert!(
            json.as_object_mut()
                .expect("objeto")
                .remove("descartado_cerca")
                .is_some(),
            "la clave descartado_cerca se serializa"
        );
        let viejo: DetalleDefecto =
            serde_json::from_value(json).expect("lee un defecto sin descartado_cerca");
        assert!(!viejo.descartado_cerca);
    }

    /// Escribe `defectos.toml` con un `[[defecto]]` por `(repo, archivo, linea, test)`. Va siempre el campo `test`.
    fn escribir_defectos_con_test(casos: &Path, defectos: &[(&str, &str, u32, &str)]) {
        let mut texto = String::new();
        for (repo, archivo, linea, test) in defectos {
            texto += &format!(
                "[[defecto]]\ntarea = \"memora\"\nrepo = \"{repo}\"\narchivo = \"{archivo}\"\nlinea = {linea}\n\
                 fuente = \"revisión fixture\"\ndetalle = \"defecto fixture\"\ntest = \"{test}\"\n\n"
            );
        }
        escribir(&casos.join("defectos.toml"), &texto);
    }

    #[test]
    fn validez_defecto_acepta_el_campo_test() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos_con_test(casos, &[("r", "src/a.rs", 20, "t::mi_test")]);
        let v = validar_con(casos, &falso(vec![clave("r", Veredicto::default())]))
            .expect("acepta el campo test");
        assert_eq!(v.defectos[0].test, Some("t::mi_test".to_string()));
    }

    #[test]
    fn validez_test_rojo_en_cada_lista() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos_con_test(
            casos,
            &[
                ("uno", "src/a.rs", 20, "t::oculto"),
                ("dos", "src/a.rs", 40, "t::inestable"),
                ("tres", "src/a.rs", 60, "t::inestable_contrato"),
                ("cuatro", "src/a.rs", 80, "t::contrato"),
                ("cinco", "src/a.rs", 100, "t::sano"),
            ],
        );
        let v_uno = Veredicto {
            ocultos_fallidos: vec!["t::oculto".into()],
            ..Veredicto::default()
        };
        let v_dos = Veredicto {
            inestables: vec!["t::inestable".into()],
            ..Veredicto::default()
        };
        let v_tres = Veredicto {
            inestables_contrato: vec!["t::inestable_contrato".into()],
            ..Veredicto::default()
        };
        let v_cuatro = Veredicto {
            contrato_fallidos: vec!["t::contrato".into()],
            ..Veredicto::default()
        };
        // Lista de fallos con otros ids: `t::sano` no está en ninguna.
        let v_cinco = Veredicto {
            ocultos_fallidos: vec!["t::otro".into()],
            inestables: vec!["t::otro_inestable".into()],
            inestables_contrato: vec!["t::otro_contrato".into()],
            contrato_fallidos: vec!["t::otro_fallido".into()],
            ..Veredicto::default()
        };
        let mapa = vec![
            clave("uno", v_uno),
            clave("dos", v_dos),
            clave("tres", v_tres),
            clave("cuatro", v_cuatro),
            clave("cinco", v_cinco),
        ];
        let v = validar_con(casos, &falso(mapa)).expect("mide");
        // Los dos inestables (`dos`, `tres`) no son rojos: van en `test_inestable`.
        for (i, detalle) in v.defectos[..4].iter().enumerate() {
            let inestable = i == 1 || i == 2;
            assert_eq!(
                detalle.test_rojo,
                Some(!inestable),
                "test {:?}",
                detalle.test
            );
            assert_eq!(detalle.test_inestable, inestable, "test {:?}", detalle.test);
        }
        assert_eq!(v.defectos[4].test_rojo, Some(false));
        assert!(!v.defectos[4].test_inestable);
    }

    #[test]
    fn validez_test_rojo_sin_hallazgo_cuenta_en_recall() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos_con_test(casos, &[("r", "src/a.rs", 20, "t::rojo")]);
        // Test rojo y sin hallazgos en el archivo.
        let v_root = Veredicto {
            ocultos_fallidos: vec!["t::rojo".into()],
            ..Veredicto::default()
        };
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        let detalle = &v.defectos[0];
        assert!(
            !detalle.encontrado,
            "test rojo no cuenta como encontrado por línea"
        );
        assert_eq!(detalle.test_rojo, Some(true));
        assert_eq!(v.recall.aciertos, Some(1), "test rojo cuenta en recall");
    }

    #[test]
    fn validez_recall_test_rojo_sin_hallazgo_cuenta_en_recall_test() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos_con_test(casos, &[("r", "src/a.rs", 20, "t::rojo")]);
        let v_root = Veredicto {
            ocultos_fallidos: vec!["t::rojo".into()],
            ..Veredicto::default()
        };
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        assert_eq!(v.recall_test.aciertos, Some(1));
        assert_eq!(v.recall_test.casos, 1);
        assert_eq!(v.recall_test.umbral, None, "recall_test no tiene umbral");
        assert_eq!(v.recall_test.cumple, None);
        assert_eq!(
            v.recall_linea.aciertos,
            Some(0),
            "sin hallazgo no cuenta por línea"
        );
        assert_eq!(v.recall_linea.casos, 1);
    }

    #[test]
    fn validez_recall_sin_test_ni_hallazgo_no_cuenta() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos(casos, &[("src/a.rs", 20)]);
        let v = validar_con(casos, &falso(vec![clave("r", Veredicto::default())])).expect("mide");
        assert_eq!(v.recall.aciertos, Some(0));
        assert_eq!(v.recall_linea.aciertos, Some(0));
        assert_eq!(v.recall_test.aciertos, Some(0));
        assert_eq!(
            v.recall_test.casos, 1,
            "el defecto entra al total aunque no cuente"
        );
    }

    #[test]
    fn validez_recall_hallazgo_y_test_rojo_cuenta_una_vez() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos_con_test(casos, &[("r", "src/a.rs", 20, "t::rojo")]);
        // Hallazgo a 2 líneas y test rojo: el defecto cuenta una sola vez en recall.
        let v_root = Veredicto {
            hallazgos: vec![hallazgo("src/a.rs", 22)],
            ocultos_fallidos: vec!["t::rojo".into()],
            ..Veredicto::default()
        };
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        assert_eq!(v.recall.aciertos, Some(1), "un solo defecto, una sola vez");
        assert_eq!(v.recall.casos, 1);
        assert_eq!(v.recall_linea.aciertos, Some(1));
        assert_eq!(v.recall_test.aciertos, Some(1));
    }

    #[test]
    fn validez_recall_viejo_sin_metricas_lee_sin_medir() {
        let dir = TempDir::new().expect("temporal");
        let v = validar_con(dir.path(), &falso(Vec::new())).expect("mide");
        let mut json = serde_json::to_value(&v).expect("serializa");
        let mapa = json.as_object_mut().expect("objeto");
        assert!(
            mapa.remove("recall_linea").is_some(),
            "la clave recall_linea se serializa"
        );
        assert!(
            mapa.remove("recall_test").is_some(),
            "la clave recall_test se serializa"
        );
        let viejo: Validez =
            serde_json::from_value(json).expect("lee un validez sin recall_linea ni recall_test");
        assert_eq!(viejo.recall_linea.valor, None);
        assert!(viejo.recall_linea.motivo.is_some());
        assert_eq!(viejo.recall_test.valor, None);
        assert!(viejo.recall_test.motivo.is_some());
    }

    #[test]
    fn validez_defecto_sin_test_da_test_rojo_none() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos(casos, &[("src/a.rs", 20)]);
        let v = validar_con(casos, &falso(vec![clave("r", Veredicto::default())])).expect("mide");
        assert_eq!(v.defectos[0].test, None);
        assert_eq!(v.defectos[0].test_rojo, None);
    }

    #[test]
    fn validez_test_inestable_no_es_rojo_ni_suma_recall() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos_con_test(
            casos,
            &[
                ("uno", "src/a.rs", 20, "t::flaky"),
                ("dos", "src/a.rs", 40, "t::flaky_contrato"),
            ],
        );
        let v_uno = Veredicto {
            inestables: vec!["t::flaky".into()],
            estado: Estado::Verde,
            ..Veredicto::default()
        };
        let v_dos = Veredicto {
            inestables_contrato: vec!["t::flaky_contrato".into()],
            estado: Estado::Verde,
            ..Veredicto::default()
        };
        let mapa = vec![clave("uno", v_uno), clave("dos", v_dos)];
        let v = validar_con(casos, &falso(mapa)).expect("mide");
        for detalle in &v.defectos {
            assert_eq!(detalle.test_rojo, Some(false), "test {:?}", detalle.test);
            assert!(detalle.test_inestable, "test {:?}", detalle.test);
        }
        assert_eq!(v.recall.aciertos, Some(0), "inestable no cuenta en recall");
        assert_eq!(v.recall.casos, 2);
        assert_eq!(
            v.recall_test.aciertos,
            Some(0),
            "inestable no cuenta en recall_test"
        );
    }

    #[test]
    fn validez_sonda_sin_veredicto_marca_y_sigue_en_denominador() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos_con_test(
            casos,
            &[
                ("uno", "src/a.rs", 20, "t::a"),
                ("dos", "src/a.rs", 60, "t::b"),
            ],
        );
        // `uno` sin veredicto de sonda; `dos` con veredicto y sin hallazgos.
        let v_uno = Veredicto {
            estado: Estado::SinVeredicto,
            ..Veredicto::default()
        };
        let v_dos = Veredicto {
            estado: Estado::Verde,
            ..Veredicto::default()
        };
        let mapa = vec![clave("uno", v_uno), clave("dos", v_dos)];
        let v = validar_con(casos, &falso(mapa)).expect("mide");
        assert!(v.defectos[0].sonda_sin_veredicto, "sin veredicto se marca");
        assert!(
            !v.defectos[1].sonda_sin_veredicto,
            "con veredicto no se marca"
        );
        assert_eq!(
            v.recall.casos, 2,
            "el defecto sin veredicto sigue en el denominador"
        );
        assert_eq!(v.recall.aciertos, Some(0));
    }

    #[test]
    fn validez_guardas_rojo_ocultos_y_contrato_no_marcan_inestable() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defectos_con_test(
            casos,
            &[
                ("uno", "src/a.rs", 20, "t::oculto"),
                ("dos", "src/a.rs", 40, "t::contrato"),
            ],
        );
        let v_uno = Veredicto {
            ocultos_fallidos: vec!["t::oculto".into()],
            estado: Estado::Rojo,
            ..Veredicto::default()
        };
        let v_dos = Veredicto {
            contrato_fallidos: vec!["t::contrato".into()],
            estado: Estado::Rojo,
            ..Veredicto::default()
        };
        let mapa = vec![clave("uno", v_uno), clave("dos", v_dos)];
        let v = validar_con(casos, &falso(mapa)).expect("mide");
        for detalle in &v.defectos {
            assert_eq!(detalle.test_rojo, Some(true), "test {:?}", detalle.test);
            assert!(!detalle.test_inestable, "test {:?}", detalle.test);
            assert!(!detalle.sonda_sin_veredicto, "test {:?}", detalle.test);
        }
        assert_eq!(v.recall.aciertos, Some(2));
    }

    #[test]
    fn validez_viejo_detalle_sin_marcas_nuevas_lee_false() {
        let dir = TempDir::new().expect("temporal");
        escribir_defectos_con_test(dir.path(), &[("r", "src/a.rs", 20, "t::x")]);
        let v =
            validar_con(dir.path(), &falso(vec![clave("r", Veredicto::default())])).expect("mide");
        let mut json = serde_json::to_value(&v.defectos[0]).expect("serializa");
        let mapa = json.as_object_mut().expect("objeto");
        assert!(mapa.remove("test_inestable").is_some(), "se serializa");
        assert!(mapa.remove("sonda_sin_veredicto").is_some(), "se serializa");
        let viejo: DetalleDefecto =
            serde_json::from_value(json).expect("lee un detalle sin marcas nuevas");
        assert!(!viejo.test_inestable);
        assert!(!viejo.sonda_sin_veredicto);
    }

    #[test]
    fn validez_viejo_detalle_sin_test_lee_none() {
        let dir = TempDir::new().expect("temporal");
        escribir_defectos(dir.path(), &[("src/a.rs", 20)]);
        let v =
            validar_con(dir.path(), &falso(vec![clave("r", Veredicto::default())])).expect("mide");
        let mut json = serde_json::to_value(&v.defectos[0]).expect("serializa");
        let mapa = json.as_object_mut().expect("objeto");
        assert!(mapa.remove("test").is_some(), "la clave test se serializa");
        assert!(
            mapa.remove("test_rojo").is_some(),
            "la clave test_rojo se serializa"
        );
        let viejo: DetalleDefecto =
            serde_json::from_value(json).expect("lee un detalle sin test ni test_rojo");
        assert_eq!(viejo.test, None);
        assert_eq!(viejo.test_rojo, None);
    }

    /// Escribe un `[[defecto]]` en `r`. `rango` son las líneas extra `desde`/`hasta`, o vacío.
    fn escribir_defecto_con_rango(casos: &Path, archivo: &str, linea: u32, rango: &str) {
        escribir(
            &casos.join("defectos.toml"),
            &format!(
                "[[defecto]]\ntarea = \"memora\"\nrepo = \"r\"\narchivo = \"{archivo}\"\nlinea = {linea}\n\
                 {rango}fuente = \"revisión fixture\"\ndetalle = \"defecto fixture\"\n"
            ),
        );
    }

    /// Motivo del error de `defectos.toml`. Falla si la medición no rechaza el archivo por uso.
    fn motivo_de_rango(casos: &Path) -> String {
        match validar_con(casos, &falso(Vec::new())) {
            Err(ErrorOraculo::Uso(motivo)) => motivo,
            Ok(_) => panic!("debía rechazar el rango"),
            Err(otro) => panic!("error distinto de uso: {otro}"),
        }
    }

    #[test]
    fn validez_rango_hallazgo_en_el_borde_del_bloque_cuenta() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defecto_con_rango(casos, "src/a.rs", 539, "desde = 535\nhasta = 544\n");
        let v_root = Veredicto {
            hallazgos: vec![hallazgo("src/a.rs", 544)],
            ..Veredicto::default()
        };
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        assert!(
            v.defectos[0].encontrado,
            "el 544 cae dentro del bloque 535-544"
        );
    }

    #[test]
    fn validez_rango_sin_bloque_el_mismo_hallazgo_no_cuenta() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defecto_con_rango(casos, "src/a.rs", 539, "");
        let v_root = Veredicto {
            hallazgos: vec![hallazgo("src/a.rs", 544)],
            ..Veredicto::default()
        };
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        assert!(!v.defectos[0].encontrado, "sin bloque, 544 vs 539 da 5 > 3");
    }

    #[test]
    fn validez_rango_tolerancia_se_cuenta_desde_el_bloque() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defecto_con_rango(casos, "src/a.rs", 539, "desde = 535\nhasta = 544\n");
        let correr = |linea: u32| {
            let v_root = Veredicto {
                hallazgos: vec![hallazgo("src/a.rs", linea)],
                ..Veredicto::default()
            };
            validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide")
        };
        assert!(correr(547).defectos[0].encontrado, "547 = 544 + 3 cuenta");
        assert!(
            !correr(548).defectos[0].encontrado,
            "548 = 544 + 4 no cuenta"
        );
    }

    #[test]
    fn validez_rango_solo_uno_de_los_dos_deja_el_otro_en_linea() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        // Solo `hasta`: el rango es 539-550. Solo `desde`: el rango es 535-539.
        let correr = |rango: &str, linea: u32| {
            escribir_defecto_con_rango(casos, "src/a.rs", 539, rango);
            let v_root = Veredicto {
                hallazgos: vec![hallazgo("src/a.rs", linea)],
                ..Veredicto::default()
            };
            validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide")
        };
        assert!(correr("hasta = 550\n", 553).defectos[0].encontrado);
        assert!(!correr("hasta = 550\n", 554).defectos[0].encontrado);
        assert!(correr("desde = 535\n", 532).defectos[0].encontrado);
        assert!(!correr("desde = 535\n", 531).defectos[0].encontrado);
    }

    #[test]
    fn validez_rango_desde_mayor_que_hasta_es_error() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defecto_con_rango(casos, "src/a.rs", 539, "desde = 544\nhasta = 535\n");
        let motivo = motivo_de_rango(casos);
        assert!(motivo.contains("memora"), "cita la tarea: {motivo}");
        assert!(motivo.contains("`r`"), "cita el repo: {motivo}");
        assert!(motivo.contains("desde (544)"), "cita desde: {motivo}");
        assert!(motivo.contains("hasta (535)"), "cita hasta: {motivo}");
    }

    #[test]
    fn validez_rango_linea_fuera_del_rango_es_error() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defecto_con_rango(casos, "src/a.rs", 530, "desde = 535\nhasta = 544\n");
        let motivo = motivo_de_rango(casos);
        assert!(motivo.contains("memora"), "cita la tarea: {motivo}");
        assert!(motivo.contains("`r`"), "cita el repo: {motivo}");
        assert!(motivo.contains("linea (530)"), "cita linea: {motivo}");
        assert!(motivo.contains("535-544"), "cita el rango: {motivo}");
    }

    #[test]
    fn validez_rango_descartado_cerca_usa_el_bloque() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defecto_con_rango(casos, "src/a.rs", 539, "desde = 535\nhasta = 544\n");
        let correr = |linea: u32| {
            validar_con(
                casos,
                &falso(vec![clave("r", con_descartado("src/a.rs", linea))]),
            )
            .expect("mide")
        };
        assert!(
            correr(547).defectos[0].descartado_cerca,
            "547 cae a 3 del bloque"
        );
        assert!(
            !correr(548).defectos[0].descartado_cerca,
            "548 cae a 4 del bloque"
        );
    }

    #[test]
    fn validez_rango_en_evidencia_usa_el_bloque() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defecto_con_rango(casos, "src/a.rs", 539, "desde = 535\nhasta = 544\n");
        let correr = |cita: &str| {
            let mut v_root = veredicto(None, None, None, &[("seguridad.secretos", 2)]);
            v_root.puntajes[0].items[0].evidencia = vec![cita.into()];
            validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide")
        };
        assert!(correr("src/a.rs:547").defectos[0].en_evidencia);
        assert!(!correr("src/a.rs:548").defectos[0].en_evidencia);
    }

    #[test]
    fn validez_rango_hallazgo_mas_cercano_da_cero_dentro_del_bloque() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defecto_con_rango(casos, "src/a.rs", 539, "desde = 535\nhasta = 544\n");
        // El 535 está dentro del bloque aunque a 4 de la línea 539: distancia 0, no 4.
        let v_root = Veredicto {
            hallazgos: vec![hallazgo("src/a.rs", 550), hallazgo("src/a.rs", 535)],
            ..Veredicto::default()
        };
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        assert_eq!(
            v.defectos[0].hallazgo_cercano,
            Some(HallazgoCercano {
                linea: 535,
                fuente: Fuente::Sonda("fixture".into()),
                distancia: 0,
            })
        );
    }

    #[test]
    fn validez_viejo_defectos_sin_rango_da_los_mismos_numeros() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_defecto_con_rango(casos, "src/a.rs", 100, "");
        // Hallazgo a 4 (no cuenta), descartado a 2 (cerca), evidencia a 3 (cuenta).
        let mut v_root = veredicto(None, None, None, &[("seguridad.secretos", 2)]);
        v_root.puntajes[0].items[0].evidencia = vec!["src/a.rs:97".into()];
        v_root.hallazgos = vec![hallazgo("src/a.rs", 104)];
        v_root.hallazgos_descartados = con_descartado("src/a.rs", 102).hallazgos_descartados;
        let v = validar_con(casos, &falso(vec![clave("r", v_root)])).expect("mide");
        let detalle = &v.defectos[0];
        assert!(!detalle.encontrado, "104 vs 100 = 4 > 3");
        assert!(detalle.descartado_cerca, "102 vs 100 = 2");
        assert!(detalle.en_evidencia, "97 vs 100 = 3");
        let cercano = detalle.hallazgo_cercano.clone().expect("hay hallazgo");
        assert_eq!(cercano.linea, 104);
        assert_eq!(cercano.distancia, 100u32.abs_diff(104));
    }

    /// Orden con un par `a` (mejor) y `b` (peor). Sin veredictos guardados, el evaluador no debe correr.
    fn casos_de_un_par(casos: &Path) {
        escribir(
            &casos.join("orden.toml"),
            "[[par]]\ntarea = \"memora\"\nmejor = \"a\"\npeor = \"b\"\nfuente = \"fixture: resultado medido\"\n",
        );
    }

    /// Evaluador que cuenta sus llamadas y falla si lo llaman: sirve para probar que NO evalúa.
    fn evaluador_que_no_debe_correr(
        llamadas: &std::cell::Cell<u32>,
    ) -> impl Fn(&Path, &str) -> Result<Veredicto, ErrorOraculo> + '_ {
        move |_ruta: &Path, _tarea: &str| {
            llamadas.set(llamadas.get() + 1);
            Err(ErrorOraculo::Infra("el evaluador no debía correr".into()))
        }
    }

    #[test]
    fn validez_reusar_con_veredicto_guardado_no_llama_al_evaluador() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        casos_de_un_par(casos);
        // Guardados invertidos: si se usan, el par `a`/`b` NO está bien ordenado.
        let va = veredicto(Some(Decision::NoListo), Some(0.2), None, &[]);
        let vb = veredicto(Some(Decision::NoListo), Some(0.8), None, &[]);
        escribir(
            &casos.join("veredictos/a.json"),
            &format!(
                "{}\n",
                serde_json::to_string_pretty(&va).expect("serializa")
            ),
        );
        escribir(
            &casos.join("veredictos/b.json"),
            &format!(
                "{}\n",
                serde_json::to_string_pretty(&vb).expect("serializa")
            ),
        );
        let llamadas = std::cell::Cell::new(0);
        let v = validar_con_opciones(casos, &evaluador_que_no_debe_correr(&llamadas), true)
            .expect("mide con los veredictos guardados");
        assert_eq!(llamadas.get(), 0, "con --reusar-veredictos no se evalúa");
        let par = &v.pares[0];
        assert_eq!(
            par.global_mejor,
            Some(0.2),
            "usa el veredicto guardado de a"
        );
        assert_eq!(par.global_peor, Some(0.8), "usa el veredicto guardado de b");
        assert!(
            !par.acierto,
            "con esos veredictos el par no está bien ordenado"
        );
        assert_eq!(
            leer_veredicto(&casos.join("veredictos/a.json")),
            va,
            "no reescribe a"
        );
    }

    #[test]
    fn validez_sin_reusar_con_veredicto_guardado_evalua_como_hoy() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        casos_de_un_par(casos);
        let viejo = veredicto(Some(Decision::NoListo), Some(0.2), None, &[]);
        escribir(
            &casos.join("veredictos/a.json"),
            &format!(
                "{}\n",
                serde_json::to_string_pretty(&viejo).expect("serializa")
            ),
        );
        let nuevo_a = veredicto(Some(Decision::Listo), Some(0.9), None, &[]);
        let nuevo_b = veredicto(Some(Decision::NoListo), Some(0.4), None, &[]);
        let llamadas = std::cell::Cell::new(0);
        let mapa = falso(vec![clave("a", nuevo_a.clone()), clave("b", nuevo_b)]);
        let contar = |ruta: &Path, tarea: &str| {
            llamadas.set(llamadas.get() + 1);
            mapa(ruta, tarea)
        };
        validar_con_opciones(casos, &contar, false).expect("mide");
        assert_eq!(llamadas.get(), 2, "sin la opción evalúa a y b");
        assert_eq!(
            leer_veredicto(&casos.join("veredictos/a.json")),
            nuevo_a,
            "sobrescribe a"
        );
    }

    #[test]
    fn validez_reusar_sin_archivo_evalua_y_guarda() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        casos_de_un_par(casos);
        let va = veredicto(Some(Decision::Listo), Some(0.9), None, &[]);
        let vb = veredicto(Some(Decision::NoListo), Some(0.4), None, &[]);
        let llamadas = std::cell::Cell::new(0);
        let mapa = falso(vec![clave("a", va.clone()), clave("b", vb.clone())]);
        let contar = |ruta: &Path, tarea: &str| {
            llamadas.set(llamadas.get() + 1);
            mapa(ruta, tarea)
        };
        validar_con_opciones(casos, &contar, true).expect("mide");
        assert_eq!(llamadas.get(), 2, "sin archivo, evalúa a y b");
        assert_eq!(leer_veredicto(&casos.join("veredictos/a.json")), va);
        assert_eq!(leer_veredicto(&casos.join("veredictos/b.json")), vb);
    }

    #[test]
    fn validez_reusar_veredicto_ilegible_da_error_con_la_ruta() {
        let dir = TempDir::new().expect("temporal");
        let casos = dir.path();
        casos_de_un_par(casos);
        escribir(&casos.join("veredictos/a.json"), "{ esto no es json\n");
        let llamadas = std::cell::Cell::new(0);
        let error = validar_con_opciones(casos, &evaluador_que_no_debe_correr(&llamadas), true)
            .expect_err("un veredicto ilegible no se evalúa en su lugar");
        assert_eq!(llamadas.get(), 0, "no evalúa en su lugar");
        let ruta = casos.join("veredictos/a.json");
        assert!(
            error.to_string().contains(&ruta.display().to_string()),
            "el error nombra la ruta: {error}"
        );
    }

    // ---- Métricas del revisor (parte 7) ----

    use crate::oracle::revisor::{CoberturaRevisor, EntradaCobertura, EstadoTrozo, Impacto};

    /// Hallazgo con fuente, severidad y `previo` dados.
    fn hallazgo_de(
        archivo: &str,
        linea: u32,
        fuente: Fuente,
        severidad: u8,
        previo: bool,
    ) -> Hallazgo {
        Hallazgo {
            severidad,
            fuente,
            previo,
            ..hallazgo(archivo, linea)
        }
    }

    /// Hallazgo del revisor de severidad `severidad`, no previo.
    fn del_revisor(archivo: &str, linea: u32, severidad: u8) -> Hallazgo {
        hallazgo_de(
            archivo,
            linea,
            Fuente::Revisor {
                modelo: "modelo-fixture".into(),
            },
            severidad,
            false,
        )
    }

    /// Veredicto con hallazgos y la huella del revisor que traiga.
    fn con_hallazgos(hallazgos: Vec<Hallazgo>, huella: Option<&str>) -> Veredicto {
        Veredicto {
            hallazgos,
            huella_revisor: huella.map(str::to_string),
            ..Veredicto::default()
        }
    }

    /// `defectos.toml` con un bloque por entrada: (repo, archivo, desde, hasta). Tarea `memora`.
    fn escribir_bloques(casos: &Path, bloques: &[(&str, &str, u32, u32)]) {
        let mut texto = String::new();
        for (repo, archivo, desde, hasta) in bloques {
            texto += &format!(
                "[[defecto]]\ntarea = \"memora\"\nrepo = \"{repo}\"\narchivo = \"{archivo}\"\nlinea = {desde}\n\
                 desde = {desde}\nhasta = {hasta}\nfuente = \"revisión fixture\"\ndetalle = \"bloque fixture\"\n\n"
            );
        }
        escribir(&casos.join("defectos.toml"), &texto);
    }

    /// `orden.toml` con un par por entrada: (mejor, peor). Tarea `memora`.
    fn escribir_pares(casos: &Path, pares: &[(&str, &str)]) {
        let mut texto = String::new();
        for (mejor, peor) in pares {
            texto += &format!(
                "[[par]]\ntarea = \"memora\"\nmejor = \"{mejor}\"\npeor = \"{peor}\"\nfuente = \"fixture: orden\"\n\n"
            );
        }
        escribir(&casos.join("orden.toml"), &texto);
    }

    /// Escribe `<home>/calibracion-revisor.json` con la huella y el `pasa` dados.
    fn escribir_calibracion(home: &Path, huella: &str, pasa: bool) {
        escribir(
            &home.join("calibracion-revisor.json"),
            &format!("{{\"huella\":\"{huella}\",\"pasa\":{pasa}}}\n"),
        );
    }

    /// Evaluador que entra en pánico: sirve para probar que NO evalúa.
    fn evaluador_que_entra_en_panico() -> impl Fn(&Path, &str) -> Result<Veredicto, ErrorOraculo> {
        |ruta: &Path, _tarea: &str| -> Result<Veredicto, ErrorOraculo> {
            panic!("el evaluador no debía correr para {}", ruta.display())
        }
    }

    /// Trozos del revisor en `src/a.rs`: (desde, hasta, ruteo_saltaria).
    fn cobertura(revisar_todo: bool, trozos: &[(u32, u32, bool)]) -> CoberturaRevisor {
        CoberturaRevisor {
            trozos: trozos
                .iter()
                .map(|&(desde, hasta, ruteo_saltaria)| EntradaCobertura {
                    archivo: "src/a.rs".into(),
                    desde,
                    hasta,
                    impacto: Impacto::Alto,
                    alcanzado_por_mutacion: false,
                    estado: EstadoTrozo::Revisado,
                    ruteo_saltaria,
                    hallazgos: 0,
                })
                .collect(),
            revisar_todo,
        }
    }

    #[test]
    fn validez_recall_por_fuente_cuenta_cada_fuente_en_su_bloque() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_bloques(
            casos,
            &[
                ("r", "src/a.rs", 10, 12),
                ("r", "src/a.rs", 20, 22),
                ("r", "src/a.rs", 30, 32),
                ("r", "src/a.rs", 40, 42),
            ],
        );
        let v_r = con_hallazgos(
            vec![
                hallazgo_de(
                    "src/a.rs",
                    11,
                    Fuente::Sonda("cargo-mutants".into()),
                    2,
                    false,
                ),
                hallazgo_de("src/a.rs", 21, Fuente::Sonda("semgrep".into()), 2, false),
                hallazgo_de(
                    "src/a.rs",
                    31,
                    Fuente::Juez {
                        modelo: "juez-fixture".into(),
                    },
                    2,
                    false,
                ),
                del_revisor("src/a.rs", 41, 2),
            ],
            None,
        );
        let v = validar_con_opciones_en(casos, &falso(vec![clave("r", v_r)]), false, home.path())
            .expect("mide");
        let f = &v.recall_por_fuente;
        for (nombre, m) in [
            ("mutacion", &f.mutacion),
            ("sonda", &f.sonda),
            ("juez", &f.juez),
            ("revisor", &f.revisor),
        ] {
            assert_eq!(m.aciertos, Some(1), "{nombre}: 1 bloque de 4");
            assert_eq!(m.casos, 4, "{nombre}: el total son los bloques");
            assert!(cerca(m.valor.expect("medida"), 0.25), "{nombre}");
            assert_eq!(m.umbral, None, "{nombre}: sin umbral");
            assert_eq!(m.cumple, None, "{nombre}: sin umbral");
        }
    }

    #[test]
    fn validez_recall_por_fuente_revisor_exige_severidad_2_y_no_previo() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_bloques(
            casos,
            &[
                ("r", "src/a.rs", 10, 12),
                ("r", "src/a.rs", 20, 22),
                ("r", "src/a.rs", 30, 32),
            ],
        );
        let revisor = Fuente::Revisor {
            modelo: "modelo-fixture".into(),
        };
        let v_r = con_hallazgos(
            vec![
                del_revisor("src/a.rs", 11, 1),
                hallazgo_de("src/a.rs", 21, revisor.clone(), 2, true),
                del_revisor("src/a.rs", 31, 3),
            ],
            None,
        );
        let v = validar_con_opciones_en(casos, &falso(vec![clave("r", v_r)]), false, home.path())
            .expect("mide");
        assert_eq!(
            v.recall_por_fuente.revisor.aciertos,
            Some(1),
            "solo el de severidad 3"
        );
        assert_eq!(v.recall_por_fuente.revisor.casos, 3);
    }

    #[test]
    fn validez_recall_por_fuente_sin_defectos_no_mide() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let v = validar_con_opciones_en(dir.path(), &falso(Vec::new()), false, home.path())
            .expect("mide");
        for m in [
            &v.recall_por_fuente.mutacion,
            &v.recall_por_fuente.sonda,
            &v.recall_por_fuente.juez,
            &v.recall_por_fuente.revisor,
        ] {
            assert_eq!(m.valor, None);
            assert!(m.motivo.is_some());
        }
    }

    #[test]
    fn validez_fp_control_cuenta_severidades_en_los_controles() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let casos = dir.path();
        // c1 aparece en dos pares: cuenta como un control.
        escribir_pares(
            casos,
            &[("c1", "p1"), ("c2", "p2"), ("c3", "p3"), ("c1", "p4")],
        );
        let previo_sev3 = hallazgo_de(
            "src/a.rs",
            2,
            Fuente::Revisor {
                modelo: "modelo-fixture".into(),
            },
            3,
            true,
        );
        let mapa = vec![
            clave(
                "c1",
                con_hallazgos(vec![del_revisor("src/a.rs", 1, 1), previo_sev3], None),
            ),
            clave(
                "c2",
                con_hallazgos(vec![del_revisor("src/a.rs", 1, 2)], None),
            ),
            clave(
                "c3",
                con_hallazgos(vec![del_revisor("src/a.rs", 1, 3)], None),
            ),
            clave("p1", Veredicto::default()),
            clave("p2", Veredicto::default()),
            clave("p3", Veredicto::default()),
            clave("p4", Veredicto::default()),
        ];
        let v = validar_con_opciones_en(casos, &falso(mapa), false, home.path()).expect("mide");
        // c1 solo tiene severidad 1 y un previo de severidad 3: no cuenta. c2 es de 2. c3 es de 3, y cuenta en los dos.
        assert_eq!(v.fp_control_revisor.controles, 3);
        assert_eq!(v.fp_control_revisor.con_severidad_2_o_mas, 2);
        assert_eq!(v.fp_control_revisor.con_severidad_3, 1);
    }

    #[test]
    fn validez_solo_revisor_mide_el_revisor_y_no_mide_lo_demas() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_pares(casos, &[("m1", "p1"), ("m2", "p2"), ("m3", "p3")]);
        escribir_bloques(casos, &[("r", "src/a.rs", 1, 3)]);
        // Los mismos veredictos para las dos corridas: el falso no distingue el modo.
        let mapa = || {
            vec![
                clave("m1", Veredicto::default()),
                clave(
                    "p1",
                    con_hallazgos(vec![del_revisor("src/a.rs", 1, 2)], None),
                ),
                clave(
                    "m2",
                    con_hallazgos(
                        vec![del_revisor("src/a.rs", 1, 2), del_revisor("src/a.rs", 2, 2)],
                        None,
                    ),
                ),
                clave("p2", Veredicto::default()),
                clave(
                    "m3",
                    con_hallazgos(vec![del_revisor("src/a.rs", 2, 3)], None),
                ),
                clave("p3", Veredicto::default()),
                clave(
                    "r",
                    con_hallazgos(vec![del_revisor("src/a.rs", 2, 3)], None),
                ),
            ]
        };
        let llamadas = std::cell::Cell::new(0);
        let evaluador = |ruta: &Path, tarea: &str| {
            llamadas.set(llamadas.get() + 1);
            falso(mapa())(ruta, tarea)
        };
        let solo = validar_con_modo_en(casos, &evaluador, false, home.path(), true).expect("mide");
        let completo =
            validar_con_modo_en(casos, &falso(mapa()), false, home.path(), false).expect("mide");
        // El revisor se mide igual que en la corrida completa.
        assert_eq!(solo.orden_revisor, completo.orden_revisor);
        assert_eq!(solo.orden_revisor.bien, 1, "p1 tiene el hallazgo, m1 no");
        assert_eq!(solo.fp_control_revisor, completo.fp_control_revisor);
        assert_eq!(
            solo.recall_por_fuente.revisor,
            completo.recall_por_fuente.revisor
        );
        assert!(solo.recall_por_fuente.revisor.valor.is_some());
        // Lo demás sale sin medir, con el motivo exacto.
        for (nombre, m) in [
            ("exactitud_orden", &solo.exactitud_orden),
            ("exactitud_orden_comun", &solo.exactitud_orden_comun),
            ("recall", &solo.recall),
            ("recall_linea", &solo.recall_linea),
            ("recall_test", &solo.recall_test),
            ("acuerdo_decision", &solo.acuerdo_decision),
            ("spearman", &solo.spearman),
        ] {
            assert_eq!(m.valor, None, "{nombre}");
            assert_eq!(m.motivo.as_deref(), Some("solo revisor"), "{nombre}");
        }
        assert_eq!(solo.kappa_dimension.len(), 9);
        for k in &solo.kappa_dimension {
            assert_eq!(k.valor, None, "{}", k.clave);
            assert_eq!(k.motivo.as_deref(), Some("solo revisor"), "{}", k.clave);
        }
        assert!(solo.kappa_item.is_empty());
        assert!(solo.pares.is_empty(), "no se mide el orden");
        // Una evaluación por clon: seis de los pares y el del bloque de defectos.
        assert_eq!(llamadas.get(), 7);
    }

    #[test]
    fn validez_orden_revisor_cuenta_bien_invertido_y_empate() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_pares(casos, &[("m1", "p1"), ("m2", "p2"), ("m3", "p3")]);
        let previo = hallazgo_de(
            "src/a.rs",
            2,
            Fuente::Revisor {
                modelo: "modelo-fixture".into(),
            },
            3,
            true,
        );
        let mapa = vec![
            // Bien: el peor tiene un hallazgo y el mejor ninguno.
            clave("m1", Veredicto::default()),
            clave(
                "p1",
                con_hallazgos(vec![del_revisor("src/a.rs", 1, 2)], None),
            ),
            // Invertido: el mejor tiene dos y el peor ninguno.
            clave(
                "m2",
                con_hallazgos(
                    vec![del_revisor("src/a.rs", 1, 2), del_revisor("src/a.rs", 2, 2)],
                    None,
                ),
            ),
            clave("p2", Veredicto::default()),
            // Empate: uno a uno. El previo no cuenta.
            clave(
                "m3",
                con_hallazgos(vec![del_revisor("src/a.rs", 1, 2), previo], None),
            ),
            clave(
                "p3",
                con_hallazgos(vec![del_revisor("src/a.rs", 5, 3)], None),
            ),
        ];
        let v = validar_con_opciones_en(casos, &falso(mapa), false, home.path()).expect("mide");
        assert_eq!(v.orden_revisor.bien, 1);
        assert_eq!(v.orden_revisor.invertidos, 1);
        assert_eq!(v.orden_revisor.empates, 1);
    }

    #[test]
    fn validez_sin_orden_toml_las_medidas_del_revisor_dan_ceros() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let v = validar_con_opciones_en(dir.path(), &falso(Vec::new()), false, home.path())
            .expect("mide");
        assert_eq!(v.fp_control_revisor.controles, 0);
        assert_eq!(v.fp_control_revisor.con_severidad_2_o_mas, 0);
        assert_eq!(v.fp_control_revisor.con_severidad_3, 0);
        assert_eq!(v.orden_revisor.bien, 0);
        assert_eq!(v.orden_revisor.invertidos, 0);
        assert_eq!(v.orden_revisor.empates, 0);
    }

    #[test]
    fn validez_recall_perdido_por_ruteo_mide_la_fraccion_saltada() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_bloques(
            casos,
            &[("r1", "src/a.rs", 10, 12), ("r2", "src/a.rs", 20, 22)],
        );
        let mut v_r1 = con_hallazgos(vec![del_revisor("src/a.rs", 11, 2)], None);
        // El trozo 10..=12 lo habría saltado el ruteo: el hallazgo cae ahí.
        v_r1.cobertura_revisor = Some(cobertura(true, &[(10, 12, true)]));
        let mut v_r2 = con_hallazgos(vec![del_revisor("src/a.rs", 21, 2)], None);
        // El trozo 20..=22 sí lo revisa el ruteo normal: el hallazgo no cuenta como perdido.
        v_r2.cobertura_revisor = Some(cobertura(true, &[(20, 22, false)]));
        let mapa = vec![clave("r1", v_r1), clave("r2", v_r2)];
        let v = validar_con_opciones_en(casos, &falso(mapa), false, home.path()).expect("mide");
        assert_eq!(v.recall_perdido_por_ruteo.aciertos, Some(1));
        assert_eq!(v.recall_perdido_por_ruteo.casos, 2);
        assert_eq!(v.recall_perdido_por_ruteo.umbral, None);
    }

    #[test]
    fn validez_recall_perdido_por_ruteo_sin_revisar_todo_no_mide() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_bloques(casos, &[("r1", "src/a.rs", 10, 12)]);
        let mut v_r1 = con_hallazgos(vec![del_revisor("src/a.rs", 11, 2)], None);
        v_r1.cobertura_revisor = Some(cobertura(false, &[(10, 12, true)]));
        let v = validar_con_opciones_en(casos, &falso(vec![clave("r1", v_r1)]), false, home.path())
            .expect("mide");
        assert_eq!(v.recall_perdido_por_ruteo.valor, None);
        assert_eq!(
            v.recall_perdido_por_ruteo.motivo.as_deref(),
            Some("sin --revisor-todo: el ruteo no dejó pasar trozos saltados")
        );
    }

    #[test]
    fn validez_recall_perdido_por_ruteo_sin_bloques_del_revisor_no_mide() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_bloques(casos, &[("r1", "src/a.rs", 10, 12)]);
        let v = validar_con_opciones_en(
            casos,
            &falso(vec![clave("r1", con_hallazgos(Vec::new(), None))]),
            false,
            home.path(),
        )
        .expect("mide");
        assert_eq!(
            v.recall_perdido_por_ruteo.motivo.as_deref(),
            Some("el revisor no encontró ningún bloque")
        );
    }

    #[test]
    fn validez_recall_sin_compuerta_no_cuenta_al_revisor() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_bloques(casos, &[("r", "src/a.rs", 10, 12)]);
        let v_r = con_hallazgos(vec![del_revisor("src/a.rs", 11, 2)], Some("h1"));
        let v = validar_con_opciones_en(casos, &falso(vec![clave("r", v_r)]), false, home.path())
            .expect("mide");
        assert_eq!(
            v.recall.aciertos,
            Some(0),
            "sin compuerta, el revisor no suma a recall"
        );
        assert_eq!(v.recall_linea.aciertos, Some(0));
        assert_eq!(v.recall_por_fuente.revisor.aciertos, Some(1), "aparte, sí");
    }

    #[test]
    fn validez_recall_con_compuerta_abierta_cuenta_al_revisor() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_bloques(casos, &[("r", "src/a.rs", 10, 12)]);
        escribir_calibracion(home.path(), "h1", true);
        let v_r = con_hallazgos(vec![del_revisor("src/a.rs", 11, 2)], Some("h1"));
        let v = validar_con_opciones_en(casos, &falso(vec![clave("r", v_r)]), false, home.path())
            .expect("mide");
        assert_eq!(v.recall.aciertos, Some(1));
        assert_eq!(v.recall_linea.aciertos, Some(1));
    }

    #[test]
    fn validez_compuerta_cerrada_no_cuenta_al_revisor() {
        // Pasa falso, huella distinta, veredicto sin huella: en los tres la compuerta queda cerrada.
        let casos_de_prueba = [
            ("h1", false, Some("h1")),
            ("otra", true, Some("h1")),
            ("h1", true, None),
        ];
        for (huella_calibracion, pasa, huella_veredicto) in casos_de_prueba {
            let dir = TempDir::new().expect("temporal");
            let home = TempDir::new().expect("temporal");
            let casos = dir.path();
            escribir_bloques(casos, &[("r", "src/a.rs", 10, 12)]);
            escribir_calibracion(home.path(), huella_calibracion, pasa);
            let v_r = con_hallazgos(vec![del_revisor("src/a.rs", 11, 2)], huella_veredicto);
            let v =
                validar_con_opciones_en(casos, &falso(vec![clave("r", v_r)]), false, home.path())
                    .expect("mide");
            assert_eq!(
                v.recall.aciertos,
                Some(0),
                "compuerta cerrada: calibración {huella_calibracion}/{pasa}, veredicto {huella_veredicto:?}"
            );
        }
    }

    #[test]
    fn validez_compuerta_abierta_exige_severidad_2_y_no_previo() {
        let previo = hallazgo_de(
            "src/a.rs",
            11,
            Fuente::Revisor {
                modelo: "modelo-fixture".into(),
            },
            2,
            true,
        );
        for hallazgo in [del_revisor("src/a.rs", 11, 1), previo] {
            let dir = TempDir::new().expect("temporal");
            let home = TempDir::new().expect("temporal");
            let casos = dir.path();
            escribir_bloques(casos, &[("r", "src/a.rs", 10, 12)]);
            escribir_calibracion(home.path(), "h1", true);
            let v_r = con_hallazgos(vec![hallazgo], Some("h1"));
            let v =
                validar_con_opciones_en(casos, &falso(vec![clave("r", v_r)]), false, home.path())
                    .expect("mide");
            assert_eq!(v.recall.aciertos, Some(0));
        }
    }

    #[test]
    fn validez_viejo_sin_medidas_del_revisor_se_lee() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let v = validar_con_opciones_en(dir.path(), &falso(Vec::new()), false, home.path())
            .expect("mide");
        let mut json = serde_json::to_value(&v).expect("serializa");
        let objeto = json.as_object_mut().expect("objeto");
        for clave in [
            "recall_por_fuente",
            "fp_control_revisor",
            "orden_revisor",
            "recall_perdido_por_ruteo",
        ] {
            objeto.remove(clave);
        }
        let viejo: Validez = serde_json::from_value(json).expect("lee un validez.json viejo");
        assert_eq!(
            viejo.recall_por_fuente.revisor.motivo.as_deref(),
            Some("validez.json anterior: métrica no medida")
        );
        assert_eq!(viejo.fp_control_revisor.controles, 0);
        assert_eq!(viejo.orden_revisor.bien, 0);
        assert_eq!(viejo.recall_perdido_por_ruteo.valor, None);
    }

    #[test]
    fn validez_reusar_con_revisor_calcula_todo_sin_evaluador() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_pares(casos, &[("c1", "p1")]);
        escribir_bloques(casos, &[("p1", "src/a.rs", 10, 12)]);
        guardar_veredicto(
            &casos.join("veredictos"),
            &casos.join("c1"),
            &con_hallazgos(Vec::new(), Some("h1")),
        )
        .expect("guarda c1");
        guardar_veredicto(
            &casos.join("veredictos"),
            &casos.join("p1"),
            &con_hallazgos(vec![del_revisor("src/a.rs", 11, 2)], Some("h1")),
        )
        .expect("guarda p1");
        let v = validar_con_opciones_en(casos, &evaluador_que_entra_en_panico(), true, home.path())
            .expect("mide sin evaluar");
        assert_eq!(v.recall_por_fuente.revisor.aciertos, Some(1));
        assert_eq!(v.fp_control_revisor.controles, 1);
        assert_eq!(v.orden_revisor.bien, 1);
    }

    /// Caso de calibración de 24 pares. `A` (12 pares): el peor tiene un bloque, y el hallazgo del revisor cae
    /// dentro (`en_bloque`) o fuera. `B` (12 pares): sin bloque; el peor tiene un hallazgo y el mejor ninguno,
    /// salvo los `invertidos` primeros, que tienen dos. Los `sev3` primeros de `A` llevan un hallazgo de
    /// severidad 3 en el mejor, y su peor, dos más. El hallazgo del peor de `A` tiene severidad `sev_bloque`.
    /// Todos los veredictos llevan `huella`.
    fn caso_calibrado(
        casos: &Path,
        huella: Option<&str>,
        en_bloque: bool,
        invertidos: usize,
        sev3: usize,
        sev_bloque: u8,
    ) {
        let a: Vec<String> = (0..12).map(|i| format!("a{i}")).collect();
        let pa: Vec<String> = (0..12).map(|i| format!("pa{i}")).collect();
        let b: Vec<String> = (0..12).map(|i| format!("b{i}")).collect();
        let pb: Vec<String> = (0..12).map(|i| format!("pb{i}")).collect();
        let mut pares: Vec<(&str, &str)> = Vec::new();
        for i in 0..12 {
            pares.push((&a[i], &pa[i]));
        }
        for i in 0..12 {
            pares.push((&b[i], &pb[i]));
        }
        escribir_pares(casos, &pares);
        let bloques: Vec<(&str, &str, u32, u32)> = pa
            .iter()
            .map(|p| (p.as_str(), "src/a.rs", 10, 12))
            .collect();
        escribir_bloques(casos, &bloques);
        let guarda = |nombre: &str, v: Veredicto| {
            guardar_veredicto(&casos.join("veredictos"), &casos.join(nombre), &v)
                .expect("guarda el veredicto del caso")
        };
        for i in 0..12 {
            let mejor = if i < sev3 {
                vec![del_revisor("src/x.rs", 99, 3)]
            } else {
                Vec::new()
            };
            let linea = if en_bloque { 11 } else { 50 };
            let mut peor = vec![del_revisor("src/a.rs", linea, sev_bloque)];
            if i < sev3 {
                peor.push(del_revisor("src/y.rs", 60, 2));
                peor.push(del_revisor("src/y.rs", 61, 2));
            }
            guarda(&a[i], con_hallazgos(mejor, huella));
            guarda(&pa[i], con_hallazgos(peor, huella));
        }
        for i in 0..12 {
            let mejor = if i < invertidos {
                vec![del_revisor("src/x.rs", 1, 2), del_revisor("src/x.rs", 2, 2)]
            } else {
                Vec::new()
            };
            guarda(&b[i], con_hallazgos(mejor, huella));
            guarda(
                &pb[i],
                con_hallazgos(vec![del_revisor("src/b.rs", 5, 2)], huella),
            );
        }
    }

    #[test]
    fn calibrar_pasa_los_tres_cortes_y_escribe_la_calibracion_legible() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let casos = dir.path();
        caso_calibrado(casos, Some("h1"), true, 0, 0, 3);
        // Con los veredictos guardados, no llama al evaluador: el de producción nunca corre.
        let cal = calibrar_con(casos, &evaluador_que_entra_en_panico(), true, false, None)
            .expect("calibra sin evaluar");
        assert!(cal.pasa, "los tres cortes cumplen: {cal:?}");
        assert_eq!(cal.huella, "h1");
        assert_eq!(cal.n, 24);
        assert!(cal.fp_control_severidad_3.cumple);
        assert!(cal.recall_par_severidad_2.cumple);
        assert!(cal.orden.cumple);
        assert_eq!(cal.motivo, None);
        let escrita = calibrar_revisor_en(casos, true, true, false, home.path()).expect("escribe");
        assert_eq!(escrita, cal);
        let texto = fs::read_to_string(home.path().join("calibracion-revisor.json")).expect("lee");
        let valor: serde_json::Value = serde_json::from_str(&texto).expect("JSON");
        assert_eq!(valor["huella"], "h1");
        assert_eq!(valor["pasa"], true);
    }

    #[test]
    fn calibrar_falla_el_corte_de_fp_control_severidad_3() {
        let dir = TempDir::new().expect("temporal");
        caso_calibrado(dir.path(), Some("h1"), true, 0, 5, 3);
        let cal = calibrar_con(
            dir.path(),
            &evaluador_que_entra_en_panico(),
            true,
            false,
            None,
        )
        .expect("calibra");
        assert!(
            !cal.fp_control_severidad_3.cumple,
            "cota superior {}",
            cal.fp_control_severidad_3.cota
        );
        assert!(cal.fp_control_severidad_3.cota > CORTE_FP_CONTROL_SUPERIOR);
        assert!(cal.recall_par_severidad_2.cumple);
        assert!(cal.orden.cumple);
        assert!(!cal.pasa);
        assert!(cal.motivo.is_some());
    }

    #[test]
    fn calibrar_falla_el_corte_de_recall_por_par() {
        let dir = TempDir::new().expect("temporal");
        caso_calibrado(dir.path(), Some("h1"), false, 0, 0, 3);
        let cal = calibrar_con(
            dir.path(),
            &evaluador_que_entra_en_panico(),
            true,
            false,
            None,
        )
        .expect("calibra");
        assert_eq!(cal.recall_par_severidad_2.k, 0);
        assert_eq!(cal.recall_par_severidad_2.n, 12);
        assert!(!cal.recall_par_severidad_2.cumple);
        assert!(cal.fp_control_severidad_3.cumple);
        assert!(cal.orden.cumple);
        assert!(!cal.pasa);
    }

    #[test]
    fn calibrar_falla_la_guarda_de_recall_en_severidad_3_si_el_revisor_da_solo_dos_en_los_bloques()
    {
        let dir = TempDir::new().expect("temporal");
        caso_calibrado(dir.path(), Some("h1"), true, 0, 0, 2);
        let cal = calibrar_con(
            dir.path(),
            &evaluador_que_entra_en_panico(),
            true,
            false,
            None,
        )
        .expect("calibra");
        assert!(cal.recall_par_severidad_2.cumple);
        assert!(!cal.recall_par_severidad_3.cumple);
        assert!(!cal.pasa);
        let motivo = cal.motivo.expect("hay motivo");
        assert!(motivo.contains("recall_par_severidad_3"), "{motivo}");
    }

    #[test]
    fn calibrar_pasa_los_cuatro_cortes_con_severidad_3_en_los_bloques() {
        let dir = TempDir::new().expect("temporal");
        caso_calibrado(dir.path(), Some("h1"), true, 0, 0, 3);
        let cal = calibrar_con(
            dir.path(),
            &evaluador_que_entra_en_panico(),
            true,
            false,
            None,
        )
        .expect("calibra");
        assert!(cal.pasa, "{cal:?}");
        assert!(cal.fp_control_severidad_3.cumple);
        assert!(cal.recall_par_severidad_2.cumple);
        assert!(cal.recall_par_severidad_3.cumple);
        assert!(cal.orden.cumple);
        assert_eq!(cal.motivo, None);
    }

    #[test]
    fn calibrar_falla_el_corte_de_orden() {
        let dir = TempDir::new().expect("temporal");
        caso_calibrado(dir.path(), Some("h1"), true, 12, 0, 3);
        let cal = calibrar_con(
            dir.path(),
            &evaluador_que_entra_en_panico(),
            true,
            false,
            None,
        )
        .expect("calibra");
        assert_eq!((cal.orden.k, cal.orden.n), (12, 24));
        assert!(!cal.orden.cumple, "cota {}", cal.orden.cota);
        assert!(cal.fp_control_severidad_3.cumple);
        assert!(cal.recall_par_severidad_2.cumple);
        assert!(!cal.pasa);
    }

    #[test]
    fn calibrar_huellas_distintas_no_pasa() {
        let dir = TempDir::new().expect("temporal");
        caso_calibrado(dir.path(), Some("h1"), true, 0, 0, 3);
        guardar_veredicto(
            &dir.path().join("veredictos"),
            &dir.path().join("a0"),
            &con_hallazgos(Vec::new(), Some("h2")),
        )
        .expect("guarda");
        let cal = calibrar_con(
            dir.path(),
            &evaluador_que_entra_en_panico(),
            true,
            false,
            None,
        )
        .expect("calibra");
        assert!(!cal.pasa);
        assert_eq!(cal.huella, "");
        assert!(cal.motivo.is_some());
    }

    #[test]
    fn calibrar_sin_huella_no_pasa() {
        let dir = TempDir::new().expect("temporal");
        caso_calibrado(dir.path(), None, true, 0, 0, 3);
        let cal = calibrar_con(
            dir.path(),
            &evaluador_que_entra_en_panico(),
            true,
            false,
            None,
        )
        .expect("calibra");
        assert!(!cal.pasa);
        assert_eq!(cal.huella, "");
        assert!(cal.motivo.is_some());
    }

    #[test]
    fn calibrar_con_trozo_saltado_por_fallo_no_pasa() {
        let dir = TempDir::new().expect("temporal");
        caso_calibrado(dir.path(), Some("h1"), true, 0, 0, 3);
        let mut con_fallo = cobertura(true, &[(10, 12, false)]);
        con_fallo.trozos[0].estado = EstadoTrozo::SaltadoPorFallo;
        let mut v = con_hallazgos(Vec::new(), Some("h1"));
        v.cobertura_revisor = Some(con_fallo);
        guardar_veredicto(&dir.path().join("veredictos"), &dir.path().join("a0"), &v)
            .expect("guarda");
        let cal = calibrar_con(
            dir.path(),
            &evaluador_que_entra_en_panico(),
            true,
            false,
            None,
        )
        .expect("calibra");
        assert!(!cal.pasa, "{cal:?}");
        let motivo = cal.motivo.expect("hay motivo");
        assert!(motivo.contains("el modelo falló en 1 lados"), "{motivo}");
    }

    #[test]
    fn calibrar_con_trozo_saltado_por_tope_no_pasa() {
        let dir = TempDir::new().expect("temporal");
        caso_calibrado(dir.path(), Some("h1"), true, 0, 0, 3);
        let mut con_tope = cobertura(true, &[(10, 12, false)]);
        con_tope.trozos[0].estado = EstadoTrozo::SaltadoPorTope;
        let mut v = con_hallazgos(Vec::new(), Some("h1"));
        v.cobertura_revisor = Some(con_tope);
        guardar_veredicto(&dir.path().join("veredictos"), &dir.path().join("a0"), &v)
            .expect("guarda");
        let cal = calibrar_con(
            dir.path(),
            &evaluador_que_entra_en_panico(),
            true,
            false,
            None,
        )
        .expect("calibra");
        assert!(!cal.pasa, "{cal:?}");
        let motivo = cal.motivo.expect("hay motivo");
        assert!(
            motivo.contains("el tope por lado cortó 1 lados"),
            "{motivo}"
        );
    }

    #[test]
    fn calibrar_con_huella_de_cupo_no_pasa() {
        let dir = TempDir::new().expect("temporal");
        let huella = huella_del_revisor_con("cupo:haiku", FocosRevisor::Ruteo);
        caso_calibrado(dir.path(), Some(&huella), true, 0, 0, 3);
        let cal = calibrar_con(
            dir.path(),
            &evaluador_que_entra_en_panico(),
            true,
            false,
            None,
        )
        .expect("calibra");
        assert!(!cal.pasa, "{cal:?}");
        assert_eq!(
            cal.motivo.as_deref(),
            Some("calibración por cupo: el final corre por API (P152 a)")
        );
    }

    #[test]
    fn es_huella_de_cupo_reconoce_alias_y_focos() {
        for alias in ["haiku", "sonnet", "opus"] {
            for focos in [
                FocosRevisor::Ruteo,
                FocosRevisor::General,
                FocosRevisor::Cuatro,
            ] {
                let huella = huella_del_revisor_con(&format!("cupo:{alias}"), focos);
                assert!(es_huella_de_cupo(&huella, None), "{alias} {focos:?}");
            }
        }
        let propia = huella_del_revisor_con("cupo:mi-alias", FocosRevisor::General);
        assert!(es_huella_de_cupo(&propia, Some("mi-alias")));
        assert!(!es_huella_de_cupo(&propia, None));
        assert!(!es_huella_de_cupo(
            &huella_del_revisor_con("modelo-x", FocosRevisor::Ruteo),
            Some("mi-alias")
        ));
    }

    #[test]
    fn calibrar_sin_orden_toml_no_pasa_ni_incumple_con_error() {
        let dir = TempDir::new().expect("temporal");
        let cal =
            calibrar_con(dir.path(), &falso(Vec::new()), false, false, None).expect("calibra");
        assert_eq!(cal.n, 0);
        assert!(!cal.orden.cumple, "sin pares, el orden no cumple");
        assert!(!cal.pasa);
    }

    #[test]
    fn validez_con_pendientes_evalua_todos_los_lados_sale_con_error_y_no_guarda_el_pendiente() {
        let dir = TempDir::new().expect("temporal");
        let home = TempDir::new().expect("temporal");
        let casos = dir.path();
        escribir_pares(casos, &[("m1", "p1")]);
        // m1 se evalúa bien; p1 deja pedidos pendientes y trae su veredicto en memoria.
        let evaluador = |ruta: &Path, _tarea: &str| {
            if ruta.ends_with("p1") {
                Err(ErrorOraculo::Pendientes {
                    claves: vec!["clave-de-p1".into()],
                    dir: PathBuf::from("cupo"),
                    veredicto: Some(Box::new(Veredicto::default())),
                })
            } else {
                Ok(Veredicto::default())
            }
        };

        match validar_con_modo_en(casos, &evaluador, false, home.path(), false) {
            Err(ErrorOraculo::Pendientes {
                claves,
                dir,
                veredicto: None,
            }) => {
                assert_eq!(claves, vec!["clave-de-p1".to_string()]);
                assert_eq!(dir, PathBuf::from("cupo"));
            }
            Err(otro) => panic!("se esperaba Pendientes sin veredicto, llegó {otro}"),
            Ok(_) => panic!("con pendientes no hay medida"),
        }
        let veredictos = casos.join("veredictos");
        assert!(
            veredictos.join("m1.json").exists(),
            "el lado sin pendientes se guarda"
        );
        assert!(
            !veredictos.join("p1.json").exists(),
            "el veredicto del lado pendiente no se guarda"
        );
    }
}
