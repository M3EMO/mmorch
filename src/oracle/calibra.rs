//! Calibración del Oracle. La Tarea 12 escribe `$ROOT_HOME/calibracion.json` con la sensibilidad, la
//! especificidad y la exactitud balanceada de cada dimensión, medidas con defectos conocidos. La Tarea 13
//! lo lee. Una dimensión se calibra por versión de Root: suma los casos de todas las tareas medidas con
//! su huella actual. Calibra si la cota inferior de Wilson al 95% llega a `COTA_WILSON_MINIMA`, y solo esas
//! entran a `global`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use serde_json::{Map, json};

use super::juez::{ExtractoGuardado, huella_del_prompt};
use super::memo::{Alcance, MemoSondas, ReusoSondas};
use super::mutacion::{EstadoMutante, MutanteEstado, MutanteMuerto};
use super::rubrica::{Mide, Rubrica, cargar_embebidas};
use super::tarea::{Equivalente, Tarea};
use super::{
    AVISO_TARGET_FRIO, CARPETA_TEMPORALES, DuracionesSuites, ErrorOraculo, MOTIVO_SUITE_PLAZO,
    OpcionesOraculo, Partes, PlazosSuites, Target, con_plazos_suites, corte_del_veredicto,
    partes_de, temporal, tomar_duraciones_suites,
};
use crate::borrado;
use crate::config::Config;
use crate::goal::calcular_hash;
use crate::observe;
use crate::proveedores::{LimiteCalibracion, con_caso, con_limite, rechazo_en_este_hilo};
use crate::tipos::{
    Dimension, Eleccion, Evento, Fuente, Hallazgo, ItemFaltante, MedidaEficiencia, NivelItem,
    Puntaje, Veredicto,
};

/// Nombre del archivo de calibración dentro de `ROOT_HOME`.
pub const ARCHIVO: &str = "calibracion.json";
/// Versión del formato. Otra versión es un archivo que esta lectura no entiende: error de infraestructura.
pub const VERSION: u32 = 1;
/// Cota inferior de Wilson al 95% desde la que una dimensión queda calibrada. Decisión P102 del usuario ("a"):
/// la cota se mide por versión de Root, con los casos de todas las tareas juntos.
pub const COTA_WILSON_MINIMA: f64 = 0.8;
/// Z del nivel de confianza del 95% de la cota de Wilson (decisión P102).
const Z_NIVEL_95: f64 = 1.96;
/// Porcentaje máximo de casos limpios sin veredicto para calibrar una dimensión. Más que esto, la medida no calibra.
const MAX_SIN_VEREDICTO_PCT: u32 = 20;
/// Multiplicador del plazo de cada suite en una calibración, sobre su duración en la base (Tarea 107).
const MULTIPLICADOR_PLAZO_SUITE: u64 = 10;
/// Plazo mínimo de cada suite en una calibración, en segundos (Tarea 107).
const MINIMO_PLAZO_SUITE_SEGUNDOS: u64 = 600;

/// Plazo de una suite en una calibración: `MULTIPLICADOR_PLAZO_SUITE` veces su duración en la base, con piso
/// `MINIMO_PLAZO_SUITE_SEGUNDOS`. Sin duración, vale el piso.
fn plazo_de_suite(duracion_base: Option<u64>) -> Duration {
    let calculado = duracion_base
        .unwrap_or(0)
        .saturating_mul(MULTIPLICADOR_PLAZO_SUITE);
    Duration::from_secs(calculado.max(MINIMO_PLAZO_SUITE_SEGUNDOS))
}

/// Plazos de los casos, de las duraciones de las suites en la base. Redondea cada duración hacia arriba.
fn plazos_de_base(duraciones: DuracionesSuites) -> PlazosSuites {
    PlazosSuites {
        contrato: plazo_de_suite(duraciones.contrato.map(|s| s.ceil() as u64)),
        oculto: plazo_de_suite(duraciones.oculto.map(|s| s.ceil() as u64)),
    }
}

/// Lo que dijo un juicio de la base sobre una dimensión: niveles, faltantes y sin veredicto.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, Default)]
pub struct JuicioBase {
    /// Nivel de cada ítem de la dimensión que puntuó el juez, en orden.
    #[serde(default)]
    pub niveles: Vec<NivelItem>,
    /// Ítems de la dimensión que ninguna sonda mide para el lenguaje de la tarea, con su motivo.
    #[serde(default)]
    pub faltantes: Vec<ItemFaltante>,
    /// Motivo por el que el juicio no dio veredicto de la dimensión. `None` si lo dio.
    #[serde(default)]
    pub sin_veredicto: Option<String>,
}

/// Estado de la sonda de lastre en una medición (Tarea 143). Solo Eficiencia la pide. Sin el campo, o en otras
/// dimensiones, vale `default`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SondaLastre {
    /// `true` si la medición pidió la sonda: solo Eficiencia la pide.
    #[serde(default)]
    pub pedida: bool,
    /// `true` si la sonda terminó sin error, aunque su lista de funciones esté vacía.
    #[serde(default)]
    pub corrio: bool,
    /// Funciones que corrieron en la base. Cero si la sonda no corrió o falló.
    #[serde(default)]
    pub funciones: u32,
    /// Motivo del error de la sonda. `None` si no falló.
    #[serde(default)]
    pub motivo: Option<String>,
}

/// Una medición de una dimensión de una tarea, con su muestra.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Fila {
    pub tarea: String,
    pub dimension: Dimension,
    /// Casos medidos: los defectos aplicados más los limpios. No cuenta los `no_aplicable`.
    pub n: u32,
    /// Defectos aplicados y medidos. La sensibilidad sale de ellos.
    #[serde(default)]
    pub defectos: u32,
    /// Copias sin alterar medidas. La especificidad sale de ellas.
    #[serde(default)]
    pub limpios: u32,
    /// Copias limpias sin veredicto de la dimensión. No entran a `especificidad`: no hay veredicto que medir.
    /// No son falsas alarmas. Una fila sin el campo vale 0.
    #[serde(default)]
    pub limpios_sin_veredicto: u32,
    /// Casos que no se pudieron aplicar al repo, por ejemplo sin Dockerfile. No entran a las métricas.
    #[serde(default)]
    pub no_aplicable: u32,
    /// Defectos cuyo ítem ya estaba en piso en la base. Una fila sin el campo vale 0.
    #[serde(default)]
    pub defectos_en_piso: u32,
    /// Omisiones de todos los casos: ítems estables de la base que el juez no puntuó. Sin el campo vale 0.
    #[serde(default)]
    pub omisiones: u32,
    /// Semilla de la muestra: con la misma semilla, la medición se repite igual.
    pub semilla: u64,
    /// Epoch en segundos de la medición. Gana la fila más reciente.
    pub ts: f64,
    #[serde(default)]
    pub sensibilidad: Option<f32>,
    #[serde(default)]
    pub especificidad: Option<f32>,
    #[serde(default)]
    pub exactitud_balanceada: Option<f32>,
    /// Exactitud balanceada de cada ítem de rúbrica, por ejemplo `seguridad.secretos`.
    #[serde(default)]
    pub items: BTreeMap<String, f32>,
    /// Tests ruidosos de la calibración, en orden: los que cambiaron de estado entre la base y los limpios. Sus
    /// hallazgos no detectan (Tarea 63). Una fila sin el campo vale vacía.
    #[serde(default)]
    pub ruidosos: Vec<String>,
    /// Casos medidos con `mutantes_cambiados` no vacío. Siguen contando para las métricas. Sin el campo vale 0.
    #[serde(default)]
    pub casos_ruidosos: u32,
    /// `true` si el tope de gasto detuvo la calibración antes de medir todos sus casos (decisión 48). Una
    /// fila incompleta no cuenta para la versión, aunque tenga casos suficientes.
    #[serde(default)]
    pub incompleta: bool,
    /// Motivo por el que la dimensión no se midió: la tarea no la aplica. Una fila así no tiene casos ni
    /// métricas, y no calibra la dimensión. `None` en una medición real. Una dimensión inestable va a `inestable`.
    #[serde(default)]
    pub no_aplica: Option<String>,
    /// Estado de la sonda de lastre de la base (Tarea 143). Vacío fuera de Eficiencia.
    #[serde(default)]
    pub sonda_lastre: SondaLastre,
    /// Motivo por el que la dimensión es inestable en la tarea: sus ítems del juez variaron entre juicios.
    /// Una fila sin el campo vale `None`.
    #[serde(default)]
    pub inestable: Option<String>,
    /// Un juicio de la base no dio veredicto de la dimensión. La fila no mide casos. El texto dice qué juicio
    /// falló y por qué. Una fila sin el campo vale `None`.
    #[serde(default)]
    pub base_sin_veredicto: Option<String>,
    /// Inyecciones inválidas reemplazadas en la calibración, incluidas las del caso agotado.
    #[serde(default)]
    pub reemplazos: u32,
    /// Huella del juez con que se midió la fila: el prompt y las rúbricas de la dimensión (`huella_de`).
    /// Una fila sin el campo vale `None`, y no cuenta para calibrar.
    #[serde(default)]
    pub huella: Option<String>,
    /// Hash del `tarea.toml` con que se midió la fila. Otro `tarea.toml` deja la fila sin valor.
    /// Una fila sin el campo vale `None`, y no cuenta para calibrar.
    #[serde(default)]
    pub tarea_hash: Option<String>,
    /// Ítems del juez que variaron entre los tres juicios de la base, en orden. No entran a la medición de la
    /// dimensión. Una fila sin el campo vale vacía.
    #[serde(default)]
    pub inestables: Vec<String>,
    /// Guarda la causa de cada ítem de `inestables`. Dice qué juicio no lo trajo o cuánto varió. Una fila sin el
    /// campo vale vacía.
    #[serde(default)]
    pub causas_inestables: BTreeMap<String, String>,
    /// Extractos que leyó el juez en cada juicio de la base, en orden. Una sola lista si la dimensión no repite
    /// la base. Una fila sin el campo vale vacía.
    #[serde(default)]
    pub extractos_base: Vec<Vec<ExtractoGuardado>>,
    /// Lo que dijo cada juicio de la base sobre la dimensión, en orden. Una fila sin el campo vale vacía.
    #[serde(default)]
    pub juicios_base: Vec<JuicioBase>,
    /// Medidas de Eficiencia de la base, contra el estado inicial. Solo Eficiencia las trae. Una fila sin el campo
    /// vale vacía.
    #[serde(default)]
    pub eficiencia_base: Vec<MedidaEficiencia>,
    /// Plazo fijo en segundos que usaron los casos de mutación. Sale de la duración de la base.
    /// `None` si la base no trajo duración. Una fila sin el campo vale `None`.
    #[serde(default)]
    pub plazo_mutantes: Option<u64>,
    /// Carpeta de la que salió el repo bueno de Pruebas: `con_tests` si usó `<tarea>/con_tests/`. `None` si
    /// salió de `--repo` o de `[calibracion] repo`, y en las dimensiones que no son Pruebas.
    #[serde(default)]
    pub repo_origen: Option<String>,
    /// Identidades de inyección distintas entre los defectos medidos con veredicto. Los defectos sin veredicto no
    /// cuentan aquí: van a `defectos_sin_veredicto`. Una fila sin el campo vale `None`: es anterior a la Tarea 106
    /// y puede contar inyecciones repetidas. `Some(0)` si no midió defectos con veredicto.
    #[serde(default)]
    pub inyecciones_distintas: Option<u32>,
    /// Defectos distintos sin veredicto de la dimensión. No entran a la sensibilidad: no hay veredicto que medir.
    /// No son defectos no detectados. Una fila sin el campo vale 0: esas filas contaban estos defectos como no
    /// detectados, así que eran más estrictas.
    #[serde(default)]
    pub defectos_sin_veredicto: u32,
    /// Entradas de `[calibracion].equivalentes` que la corrida aplicó: el largo de la lista declarada, sin
    /// entradas repetidas (mismo archivo, línea y edición). Una fila sin el campo vale 0.
    #[serde(default)]
    pub equivalentes_excluidos: u32,
    /// Segundos que tardó la suite del contrato en la base: su corrida más lenta. Sale el plazo de los casos
    /// (`plazo_de_suite`). `None` si la base no corrió la suite o la fila es anterior a la Tarea 107.
    #[serde(default)]
    pub duracion_contrato: Option<f64>,
    /// Segundos que tardó la suite oculta en la base: su corrida más lenta. Igual que `duracion_contrato`.
    #[serde(default)]
    pub duracion_oculto: Option<f64>,
}

/// Contenido de `calibracion.json`. Sin archivo, no hay filas: nada está calibrado.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Calibraciones {
    pub v: u32,
    #[serde(default)]
    pub filas: Vec<Fila>,
}

impl Default for Calibraciones {
    fn default() -> Self {
        Calibraciones {
            v: VERSION,
            filas: Vec::new(),
        }
    }
}

impl Calibraciones {
    /// Lee `home/calibracion.json`. Sin archivo, vacío. Un archivo que no parsea o de otra versión es
    /// error de infraestructura: no hay veredicto.
    pub fn cargar(home: &Path) -> Result<Calibraciones, ErrorOraculo> {
        let ruta = home.join(ARCHIVO);
        let texto = match fs::read_to_string(&ruta) {
            Ok(texto) => texto,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Calibraciones::default()),
            Err(e) => {
                return Err(ErrorOraculo::Infra(format!("leer {}: {e}", ruta.display())));
            }
        };
        let mut calibracion: Calibraciones = serde_json::from_str(&texto).map_err(|e| {
            ErrorOraculo::Infra(format!("calibración inválida en {}: {e}", ruta.display()))
        })?;
        if calibracion.v != VERSION {
            return Err(ErrorOraculo::Infra(format!(
                "calibración: la versión {} de {} no se entiende",
                calibracion.v,
                ruta.display()
            )));
        }
        for fila in &mut calibracion.filas {
            fila.normalizar_inestable();
        }
        Ok(calibracion)
    }

    /// La fila más reciente (por `ts`) de la tarea y la dimensión. Con `ts` iguales gana la última del archivo.
    pub fn de(&self, tarea: &str, dimension: Dimension) -> Option<&Fila> {
        // `max_by` devuelve la última de las iguales: con `ts` empatados gana la del final del archivo.
        self.filas
            .iter()
            .filter(|f| f.tarea == tarea && f.dimension == dimension)
            .max_by(|a, b| a.ts.total_cmp(&b.ts))
    }

    /// Marca cada puntaje con su calibración de la versión de Root, con las filas de todas las tareas medidas
    /// (`version_en`). `tarea` y `tarea_hash` son la tarea que se evalúa y el hash actual de su `tarea.toml`
    /// (`hash_de_tarea`). Los otros hashes se leen de `home/oraculos/<tarea>/tarea.toml`.
    pub fn aplicar_en(&self, home: &Path, tarea: &str, tarea_hash: &str, puntajes: &mut [Puntaje]) {
        for puntaje in puntajes {
            let version = self.version_en(home, tarea, tarea_hash, puntaje.dimension);
            puntaje.exactitud_balanceada = exactitud_de(
                proporcion(version.detectados, version.defectos),
                proporcion(version.limpios_bien, version.limpios_con_veredicto),
            );
            puntaje.calibrada = version.calibrada(tiene_items_de_juez(puntaje.dimension));
        }
    }

    /// Suma de las filas de `dimension` que cuentan, de todas las tareas medidas. Por tarea cuenta solo la fila
    /// más reciente (`ts`) que vale. Una fila vale con la huella actual de `dimension`, con `tarea_hash` igual
    /// al hash actual de su `tarea.toml`, con `inyecciones_distintas` y sin ser incompleta, `no_aplica` ni
    /// inestable. El hash de `tarea` es `tarea_hash`. El de otra tarea sale de `home/oraculos/<tarea>/tarea.toml`.
    pub fn version_en(
        &self,
        home: &Path,
        tarea: &str,
        tarea_hash: &str,
        dimension: Dimension,
    ) -> Version {
        let mut elegidas: BTreeMap<&str, &Fila> = BTreeMap::new();
        for fila in self
            .filas
            .iter()
            .filter(|f| f.dimension == dimension && huella_actual(f, dimension))
        {
            let Some(hash) = hash_actual(home, &fila.tarea, tarea, tarea_hash) else {
                continue;
            };
            if !cuenta(fila, &hash) {
                continue;
            }
            // Con `ts` iguales gana la última del archivo, igual que `de`.
            let gana = elegidas
                .get(fila.tarea.as_str())
                .is_none_or(|actual| fila.ts.total_cmp(&actual.ts).is_ge());
            if gana {
                elegidas.insert(fila.tarea.as_str(), fila);
            }
        }
        let mut version = Version::default();
        for (nombre, fila) in elegidas {
            let defectos = fila.inyecciones_distintas.unwrap_or(0);
            let con_veredicto = fila.limpios.saturating_sub(fila.limpios_sin_veredicto);
            version.defectos += defectos;
            version.detectados += aciertos_de(fila.sensibilidad, defectos);
            version.limpios_con_veredicto += con_veredicto;
            version.limpios_bien += aciertos_de(fila.especificidad, con_veredicto);
            version.limpios += fila.limpios;
            version.limpios_sin_veredicto += fila.limpios_sin_veredicto;
            version.defectos_sin_veredicto += fila.defectos_sin_veredicto;
            version.tareas.push(nombre.to_string());
        }
        version
    }

    /// Ítems inestables de la fila más reciente de `dimension` que sirve para la tarea. Sirve una fila con
    /// huella actual y con el `tarea_hash` actual. Una fila sin huella o sin `tarea_hash` no sirve. Las demás
    /// filas no cuentan. Vacía si ninguna sirve: sus ítems salen de otro juez o de otro `tarea.toml` (Tarea 83,
    /// punto 2).
    pub fn inestables_de(&self, tarea: &str, tarea_hash: &str, dimension: Dimension) -> &[String] {
        self.filas
            .iter()
            .filter(|f| f.tarea == tarea && f.dimension == dimension)
            .filter(|f| f.base_sin_veredicto.is_none())
            .filter(|f| huella_actual(f, dimension) && f.tarea_hash.as_deref() == Some(tarea_hash))
            .max_by(|a, b| a.ts.total_cmp(&b.ts))
            .map_or(&[], |fila| fila.inestables.as_slice())
    }

    /// Motivo por el que `dimension` no calibra, con `home` como `ROOT_HOME`. `None` si alguna fila cuenta, sea o no
    /// calibrada la dimensión. Sin filas que cuenten, la fila más reciente de `tarea` da el motivo: primero el
    /// `tarea.toml` y luego el juez. Sin esa fila, o sin causa, el motivo es `MOTIVO_SIN_CASOS`.
    pub fn motivo_sin_calibrar_en(
        &self,
        home: &Path,
        tarea: &str,
        tarea_hash: &str,
        dimension: Dimension,
    ) -> Option<&'static str> {
        if !self
            .version_en(home, tarea, tarea_hash, dimension)
            .tareas
            .is_empty()
        {
            return None;
        }
        if let Some(fila) = self.de(tarea, dimension) {
            if !tarea_vigente(fila, tarea_hash) {
                return Some(MOTIVO_OTRA_TAREA);
            }
            if !huella_actual(fila, dimension) {
                return Some(MOTIVO_OTRO_JUEZ);
            }
        }
        Some(MOTIVO_SIN_CASOS)
    }
}

/// Cota inferior de Wilson al 95% de la proporción `aciertos / total`. Sin casos, 0. Con pocos casos, la cota
/// queda baja aunque la proporción sea 1: 16 de 16 pasa 0,8 y 5 de 5 no.
pub fn wilson_inferior(aciertos: u32, total: u32) -> f64 {
    if total == 0 {
        return 0.0;
    }
    let n = f64::from(total);
    let p = f64::from(aciertos) / n;
    let z2 = Z_NIVEL_95 * Z_NIVEL_95;
    let centro = p + z2 / (2.0 * n);
    let margen = Z_NIVEL_95 * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt();
    (centro - margen) / (1.0 + z2 / n)
}

/// Suma de las filas que cuentan para una dimensión en una versión de Root, de todas las tareas medidas.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Version {
    /// Defectos medidos con veredicto: las inyecciones distintas con veredicto de las filas que cuentan.
    pub defectos: u32,
    /// Defectos que la dimensión detectó.
    pub detectados: u32,
    /// Limpios con veredicto de la dimensión: los limpios menos los que no lo tienen.
    pub limpios_con_veredicto: u32,
    /// Limpios con veredicto que la dimensión no marcó.
    pub limpios_bien: u32,
    /// Limpios medidos, con y sin veredicto.
    pub limpios: u32,
    /// Limpios sin veredicto de la dimensión.
    pub limpios_sin_veredicto: u32,
    /// Defectos distintos sin veredicto de las filas que cuentan. No entran a `detectados` ni a `defectos`.
    pub defectos_sin_veredicto: u32,
    /// Tareas con una fila que cuenta, en orden alfabético. Vacía si ninguna fila cuenta.
    pub tareas: Vec<String>,
}

impl Version {
    /// `true` si la versión calibra la dimensión. Con ítems del juez, la cota de Wilson de los defectos detectados
    /// y la de los limpios bien deben llegar a `COTA_WILSON_MINIMA`. Sin ellos, basta un defecto detectado y
    /// ningún limpio marcado, con al menos un limpio con veredicto. Sin filas que cuenten, no calibra. Tampoco
    /// calibra con más de `MAX_SIN_VEREDICTO_PCT` sin veredicto en cualquiera de los dos casos: los limpios sin
    /// veredicto sobre todos los limpios, y los defectos sin veredicto sobre todos los defectos.
    pub fn calibrada(&self, juez: bool) -> bool {
        let limpios_dentro_del_tope =
            self.limpios_sin_veredicto * 100 <= self.limpios * MAX_SIN_VEREDICTO_PCT;
        let defectos_dentro_del_tope = self.defectos_sin_veredicto * 100
            <= (self.defectos + self.defectos_sin_veredicto) * MAX_SIN_VEREDICTO_PCT;
        let dentro_del_tope = limpios_dentro_del_tope && defectos_dentro_del_tope;
        if self.tareas.is_empty() || !dentro_del_tope {
            return false;
        }
        if juez {
            wilson_inferior(self.detectados, self.defectos) >= COTA_WILSON_MINIMA
                && wilson_inferior(self.limpios_bien, self.limpios_con_veredicto)
                    >= COTA_WILSON_MINIMA
        } else {
            self.detectados >= 1
                && self.limpios_con_veredicto >= 1
                && self.limpios_bien == self.limpios_con_veredicto
        }
    }
}

/// Casos acertados de `total` con la proporción `valor`. Sin proporción, 0.
fn aciertos_de(valor: Option<f32>, total: u32) -> u32 {
    valor.map_or(0, |v| ((v * total as f32).round() as u32).min(total))
}

/// La fila cuenta para la versión: su `tarea_hash` es `hash_actual`, trae `inyecciones_distintas` y no es
/// incompleta, `no_aplica`, inestable ni `base_sin_veredicto`. Una fila con `base_sin_veredicto` no mide la
/// dimensión.
fn cuenta(fila: &Fila, hash_actual: &str) -> bool {
    fila.tarea_hash.as_deref() == Some(hash_actual)
        && fila.inyecciones_distintas.is_some()
        && !fila.incompleta
        && fila.no_aplica.is_none()
        && fila.inestable.is_none()
        && fila.base_sin_veredicto.is_none()
}

/// Hash actual del `tarea.toml` de `tarea`. Para la tarea evaluada, es `tarea_hash`. Para las otras, es el de
/// `home/oraculos/<tarea>/tarea.toml`. `None` si ese archivo no se lee.
fn hash_actual(home: &Path, tarea: &str, tarea_evaluada: &str, tarea_hash: &str) -> Option<String> {
    if tarea == tarea_evaluada {
        return Some(tarea_hash.to_string());
    }
    let bytes = fs::read(home.join("oraculos").join(tarea).join("tarea.toml")).ok()?;
    Some(calcular_hash(&bytes))
}

/// La fila tiene la huella actual de `dimension`. Sin huella, no vale para calibrar ni para ítems inestables.
fn huella_actual(fila: &Fila, dimension: Dimension) -> bool {
    fila.huella.as_deref() == Some(huella_de(dimension).as_str())
}

/// Motivo de un puntaje cuya fila es de otro `tarea.toml`: la calibración sale de otra versión de la tarea.
const MOTIVO_OTRA_TAREA: &str = "calibración con otro tarea.toml";

/// Motivo de un puntaje cuya fila tiene otra huella: la calibración sale de otro juez.
const MOTIVO_OTRO_JUEZ: &str = "calibración de otro juez";

/// Motivo de una dimensión sin filas que cuenten en ninguna tarea medida.
const MOTIVO_SIN_CASOS: &str = "ningún caso aplicable en las tareas medidas";
/// Motivo de la fila de una dimensión cuyos defectos inyectables no aplican a la tarea (Tarea 132).
const MOTIVO_SIN_DEFECTOS_APLICABLES: &str = "ningún defecto aplica a la tarea";

/// Prefijo del motivo de una dimensión inestable. Las filas viejas lo guardaban en `no_aplica`.
const PREFIJO_INESTABLE: &str = "inestable en esta tarea";

/// `true` si el motivo de un puntaje sin veredicto es de una dimensión inestable en esta tarea.
pub fn es_motivo_inestable(motivo: &str) -> bool {
    motivo.starts_with(PREFIJO_INESTABLE)
}

impl Fila {
    /// Pasa el motivo de inestable de una fila vieja de `no_aplica` a `inestable`. Una fila nueva no cambia.
    fn normalizar_inestable(&mut self) {
        let es_viejo = self
            .no_aplica
            .as_deref()
            .is_some_and(|motivo| motivo.starts_with(PREFIJO_INESTABLE));
        if es_viejo && self.inestable.is_none() {
            self.inestable = self.no_aplica.take();
        }
    }
}

/// `true` si los ítems `inestables` de `dimension` dejan menos de la mitad de su peso estable (Tarea 83, punto 2).
pub fn dimension_inestable(
    rubricas: &[Rubrica],
    dimension: Dimension,
    inestables: &[String],
) -> bool {
    let de_la_dimension: Vec<Rubrica> = rubricas
        .iter()
        .filter(|r| Dimension::desde_clave(&r.id) == Some(dimension))
        .cloned()
        .collect();
    let excluidos: BTreeSet<String> = inestables.iter().cloned().collect();
    inestables::dimension_inestable(&inestables::pesos_de(&de_la_dimension), &excluidos)
}

/// Motivo de una dimensión inestable que nombra sus ítems.
pub fn motivo_inestable(inestables: &[String]) -> String {
    inestables::motivo(&inestables.iter().cloned().collect())
}

/// Media de los `valor` de las dimensiones calibradas y con valor, con pesos iguales. `None` si ninguna.
pub fn global_de(puntajes: &[Puntaje]) -> Option<f32> {
    let valores: Vec<f32> = puntajes
        .iter()
        .filter(|p| p.calibrada && !p.sin_valor())
        .map(|p| p.valor)
        .collect();
    (!valores.is_empty()).then(|| valores.iter().sum::<f32>() / valores.len() as f32)
}

/// Calcula el hash del `tarea.toml` de `tarea`. Una fila lo guarda y solo vale para esa versión.
pub fn hash_de_tarea(tarea: &Tarea) -> Result<String, ErrorOraculo> {
    compartidos::hash_del_tarea_toml(&tarea.dir)
}

/// Huella de la calibración de `dimension`. Con ítems del juez, cuenta el prompt del juez y las rúbricas.
/// Sin ellos, cuentan solo las rúbricas. Cuenta también la versión de sus sondas (`version_de_sondas`).
/// Las filas con otra huella no calibran.
pub fn huella_de(dimension: Dimension) -> String {
    huella_con_version(
        dimension,
        &huella_del_prompt(),
        version_de_sondas(dimension),
    )
}

/// Versión base de las sondas. Una dimensión en esta versión conserva su huella de antes de existir la versión.
const VERSION_SONDAS_BASE: u32 = 1;

/// Versión de las sondas de `dimension`. Subirla cambia la huella de la dimensión: sus filas viejas no calibran.
fn version_de_sondas(dimension: Dimension) -> u32 {
    match dimension {
        // Arquitectura sube a 3: sus aristas y capas leen `limpia`, que ahora deja en blanco los comentarios de
        // bloque y las cadenas de varias líneas. Antes subió a 2 por los imports agrupados.
        Dimension::Arquitectura => 3,
        // Seguridad sube a 2: `unsafe` y `unwrap()` se buscan en `limpia`. Un comentario de bloque ya no da hallazgo.
        Dimension::Seguridad => 2,
        // Estructura sube a 2: el largo de las funciones se cuenta sobre `limpia` (llaves en blanco fuera de código).
        Dimension::Estructura => 2,
        // Diseno sube a 2: el juez de diseño lee el mapa (API pública y aristas), que se arma sobre `limpia`.
        Dimension::Diseno => 2,
        // Sin sondas que lean `limpia` en el perfil rust: su versión no cambia.
        Dimension::Funciona
        | Dimension::Eficiencia
        | Dimension::Completitud
        | Dimension::Entrega
        | Dimension::Pruebas => VERSION_SONDAS_BASE,
    }
}

/// Calcula la huella de `dimension` con `huella_prompt` y con la versión `version` de sus sondas.
/// Sin ítems del juez, ignora `huella_prompt`. La versión base no entra al texto: su huella no cambia.
fn huella_con_version(dimension: Dimension, huella_prompt: &str, version: u32) -> String {
    let juntas: String = rubricas_de(dimension).iter().map(Rubrica::hash).collect();
    let texto = if tiene_items_de_juez(dimension) {
        format!("{huella_prompt}\n{juntas}")
    } else {
        juntas
    };
    let texto = if version == VERSION_SONDAS_BASE {
        texto
    } else {
        format!("{texto}\nsondas v{version}")
    };
    calcular_hash(texto.as_bytes())
}

/// La fila sirve para la tarea según su `tarea_hash`. Sin hash, la fila es vieja y sirve. Con hash, debe ser el actual.
fn tarea_vigente(fila: &Fila, tarea_hash: &str) -> bool {
    fila.tarea_hash
        .as_deref()
        .is_none_or(|hash| hash == tarea_hash)
}

/// Rúbricas embebidas de `dimension`. Su id es la clave de la dimensión.
fn rubricas_de(dimension: Dimension) -> Vec<Rubrica> {
    cargar_embebidas()
        .expect("las rúbricas embebidas cargan")
        .into_iter()
        .filter(|r| Dimension::desde_clave(&r.id) == Some(dimension))
        .collect()
}

/// `dimension` tiene ítems que mide el juez (`juez` o `mixto`). Sin ellos, solo cuentan sus sondas.
pub(crate) fn tiene_items_de_juez(dimension: Dimension) -> bool {
    rubricas_de(dimension)
        .iter()
        .flat_map(|r| r.item.iter())
        .any(|i| i.mide != Mide::Sonda)
}

/// `true` si `veredicto` trae ítems del juez en `dimension`. Sin modelo de juez, el juez no corre y no los trae.
fn trae_juicio_del_juez(veredicto: &Veredicto, dimension: Dimension) -> bool {
    veredicto
        .puntajes
        .iter()
        .filter(|p| p.dimension == dimension)
        .flat_map(|p| p.items.iter())
        .any(|i| matches!(i.fuente, Fuente::Juez { .. }))
}

pub mod inyectar;

use inyectar::{Defecto, Excluidos, Inyeccion, identidades_de_equivalentes};

mod compartidos;
mod estables;
mod inestables;
mod regla;
mod sonda;
pub(crate) mod sonda_lastre;
mod target;

use compartidos::Compartidos;
#[cfg(test)]
mod target_podman;

/// Carpeta dentro de la temporal de la calibración donde la base deja su `target` (Tarea 59).
const NOMBRE_TARGET_BASE: &str = "target-base";

/// Archivo de candado de `calibracion.json`. Una escritura lo toma en exclusiva.
const CANDADO: &str = "calibracion.lock";
/// Carpeta de `ROOT_HOME` con un `.casos.jsonl` por calibración con casos medidos.
const CARPETA_CASOS: &str = "calibracion";

/// Calibra `dimension` de `tarea` con `n` casos y la semilla `semilla`, sobre el repo bueno `repo_bueno`.
/// `evaluador` corre el Oracle sobre una ruta. Es `Sync`: los casos corren de a `CASOS_EN_PARALELO` hilos.
/// Sin defectos para la dimensión o con `n` cero, no hay fila. Una base sin veredicto da fila sin casos.
pub fn calibrar_con(
    tarea: &Tarea,
    dimension: Dimension,
    n: usize,
    semilla: u64,
    repo_bueno: &Path,
    evaluador: &(dyn Fn(&Path) -> Result<Veredicto, ErrorOraculo> + Sync),
) -> Result<Fila, ErrorOraculo> {
    // Sin home no hay corrida de mutación grabada: no hay muertos que dirigir `AssertBorrado`.
    // Sin memo ni reuso, el tipo de caso no cambia nada: el evaluador de la API de tests lo ignora.
    let sin_tipo = |ruta: &Path, _: TipoCaso, _: Target| evaluador(ruta);
    // Sin `home` la carpeta temporal va al directorio temporal del sistema (`tempfile::tempdir()`).
    calibrar_medida(
        tarea,
        dimension,
        n,
        semilla,
        repo_bueno,
        &sin_tipo,
        None,
        &Vec::new,
        &|| None,
        None,
        None,
    )?
    .fila
    .ok_or_else(|| ErrorOraculo::Infra("la calibración no dejó ninguna fila".into()))
}

/// Un renglón de `calibracion/<tarea>-<dimension>-<ts>.casos.jsonl`: un caso medido, en orden.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CasoGuardado {
    /// Índice `i` del bucle de la calibración. Los casos sin defecto aplicable no entran, así que puede haber huecos.
    pub caso: u32,
    /// Nombre en snake_case del defecto inyectado. `None` en un caso limpio.
    #[serde(default)]
    pub defecto: Option<String>,
    /// Ítem de rúbrica que el defecto debe hacer caer. `None` en un caso limpio.
    #[serde(default)]
    pub item: Option<String>,
    /// Ruta del archivo donde quedó el defecto, relativa a la copia. `None` en un caso limpio.
    #[serde(default)]
    pub archivo: Option<String>,
    /// Línea 1-based del defecto; 0 significa el archivo entero. `None` en un caso limpio.
    #[serde(default)]
    pub linea: Option<u32>,
    pub es_defecto: bool,
    /// Si la dimensión calibrada bajó frente a la base en este caso.
    pub detectado: bool,
    /// Motivo por el que la dimensión calibrada quedó sin veredicto en este caso.
    #[serde(default)]
    pub sin_veredicto: Option<String>,
    /// Inyecciones inválidas reemplazadas antes de este caso. `0` si no hubo ninguna.
    #[serde(default)]
    pub reemplazos: u32,
    /// Si el entorno repitió este caso. Hoy ningún mecanismo repite casos: siempre `false`.
    #[serde(default)]
    pub repetido_por_entorno: bool,
    /// `Some(true)`: el caso reusó el `target` de la base. `Some(false)`: compiló en frío. `None`: renglón de antes
    /// de que la calibración midiera el `target` (Tarea 59).
    #[serde(default)]
    pub target_reusado: Option<bool>,
    /// `true`: el limpio salió del caché de las otras dimensiones con juez, sin evaluarse. `false` en los demás.
    #[serde(default)]
    pub limpio_reusado: bool,
    /// Por qué `detectado` es true. Estructura, Arquitectura y Diseño: `hallazgo_sonda`, `item_sonda:<item>`,
    /// `cita_juez` o `item_baja_2:<item>`. Las demás: `hallazgo_nuevo:<cita>`, `test_malo_nuevo:<clave>`,
    /// `valor_menor` o `item_bajo:<item>`. `<cita>` es la del hallazgo nuevo que disparó. `<clave>` es
    /// `oculto:<id>` o `contrato:<id>` del test malo nuevo, y solo aparece en Completitud y Funciona.
    /// `None` si no detectó. Un caso sin veredicto de la dimensión no detecta: su motivo está en `sin_veredicto`.
    #[serde(default)]
    pub motivo: Option<String>,
    /// Nivel de cada ítem de la dimensión calibrada en la base. Vacío si la base no tiene puntaje.
    #[serde(default)]
    pub niveles_base: BTreeMap<String, u8>,
    /// Nivel de cada ítem de la dimensión calibrada en este caso. Vacío si no hay puntaje.
    #[serde(default)]
    pub niveles: BTreeMap<String, u8>,
    /// `true`: el ítem del defecto ya estaba en piso en la base. Un caso limpio o sin nivel base vale `false`.
    #[serde(default)]
    pub piso: bool,
    /// Ítems estables de la base que el juez no puntuó en este caso. Vacío sin veredicto de la dimensión.
    #[serde(default)]
    pub omitidos: Vec<String>,
    /// Valor de la dimensión calibrada en la base. `None` si la base no tiene puntaje de la dimensión.
    #[serde(default)]
    pub valor_base: Option<f32>,
    /// Valor de la dimensión calibrada en este caso. `None` si el caso no tiene puntaje de la dimensión.
    #[serde(default)]
    pub valor: Option<f32>,
    /// Los extractos que leyó el juez en este caso (archivo, primera línea, última línea y motivo).
    #[serde(default)]
    pub extractos: Vec<ExtractoGuardado>,
    /// Medidas de Eficiencia de este caso, contra el estado inicial. Vacía si la dimensión no es Eficiencia o el
    /// caso no midió. Un renglón viejo sin el campo lo lee vacío.
    #[serde(default)]
    pub eficiencia: Vec<MedidaEficiencia>,
    /// Mayor carga ajena de las corridas medidas del caso, en núcleos. `None` si la dimensión no es Eficiencia, si
    /// no hubo control de carga, o en un renglón viejo.
    #[serde(default)]
    pub carga_ajena: Option<f64>,
    /// Motivo por el que el caso no aplica. Solo en el renglón de un caso no aplicable.
    #[serde(default)]
    pub no_aplicable: Option<String>,
    /// Dónde cayó el lastre: `sonda` (una función que la sonda vio correr) o `nombre` (la regla de la Tarea 136,
    /// sin sonda pedida). Solo en un caso con `LastreDeMemoria` medido. `None` en los demás.
    #[serde(default)]
    pub lugar_por: Option<String>,
    /// Nombre del mutante muerto que eligió `AssertBorrado`. `None` en los demás defectos.
    #[serde(default)]
    pub mutante: Option<String>,
    /// Estado de cada mutante de la muestra del caso, en orden. Vacío si el caso no midió mutación.
    #[serde(default)]
    pub mutantes: Vec<MutanteEstado>,
    /// Mutantes de la muestra cuyo estado cambió frente a la base y no lo explica el defecto: es ruido. Sin el
    /// mutante elegido. Vacío si no cambió ninguno.
    #[serde(default)]
    pub mutantes_cambiados: Vec<String>,
    /// Cambios de muerto a vivo que explican los tests que el defecto apagó. No son ruido. Vacío si no hubo.
    /// Una fila o un caso viejo lo lee vacío.
    #[serde(default)]
    pub mutantes_explicados: Vec<String>,
    /// `true` si `mutantes_cambiados` no está vacío: el caso movió mutantes que no son su defecto.
    #[serde(default)]
    pub ruidoso: bool,
    /// `-F` de cargo-mutants que midió el caso. Vacío si el caso no midió mutación.
    #[serde(default)]
    pub filtro: String,
    /// Nombres completos de los tests que `AssertBorrado` apagó. Vacío en los demás defectos.
    #[serde(default)]
    pub tests_apagados: Vec<String>,
    /// `true` si el defecto cayó dentro del cambio de `bootstrap/`.
    /// En `ComportamientoRoto`, la línea invertida es una línea tocada.
    /// En `ModuloBorrado`, el módulo borrado es un archivo tocado.
    /// Un archivo tocado tiene al menos una línea del cambio. Los casos limpios y sin cambio valen `false`.
    #[serde(default)]
    pub en_cambio: bool,
    /// Operador que cambió `ComportamientoRoto` con estado inicial (p. ej. `"> -> >="`). `None` en los demás casos.
    #[serde(default)]
    pub operador: Option<String>,
}

/// Resultado de `calibrar_tarea_con`: la fila y la ruta de los casos guardados, si hubo casos medidos.
#[derive(Debug, Clone)]
pub struct Calibrada {
    pub fila: Fila,
    pub casos: Option<PathBuf>,
    /// Avisos de la calibración que la salida debe mostrar. Vacío si no hay ninguno.
    pub avisos: Vec<String>,
}

/// Resultado de una medición: la fila (completa, o la de los casos hechos si el tope la detuvo) y, si el
/// tope la detuvo, su motivo. Sin casos medidos, la fila no existe.
struct Medida {
    fila: Option<Fila>,
    detencion: Option<Detencion>,
    /// Los casos medidos, en orden. Vacío si el tope detuvo la calibración antes del primero.
    casos: Vec<Caso>,
    /// Los casos con defecto que no se pudieron aplicar, en orden. No entran en `casos`.
    no_aplicables: Vec<NoAplicable>,
}

/// Un caso con defecto que no se pudo aplicar. No mide nada: su renglón en `.casos.jsonl` solo dice por qué.
#[derive(Debug, Clone, PartialEq)]
struct NoAplicable {
    indice: u32,
    defecto: Defecto,
    motivo: String,
}

/// Por qué el tope detuvo una calibración: el tope, el gasto medido, la cota del intento que no entró y los
/// casos medidos (decisión 48).
#[derive(Clone)]
struct Detencion {
    tope_usd: f64,
    gasto_usd: f64,
    peor_caso_usd: f64,
    casos: u32,
}

/// Tope de una medición: su límite de gasto. Los casos lo activan en su hilo, y el coordinador lo mira antes
/// de lanzar cada caso. El límite es `Sync`: sus casos corren en hilos distintos.
struct Tope {
    limite: Arc<LimiteCalibracion>,
}

/// Detención del límite de la medición, si ya recibió un rechazo. Sin tope o sin rechazo, `None`.
fn detencion_de_rechazo(tope: Option<&Tope>) -> Option<Detencion> {
    let limite = &tope?.limite;
    let rechazo = limite.rechazo()?;
    Some(Detencion {
        tope_usd: limite.usd,
        gasto_usd: rechazo.gasto_usd,
        peor_caso_usd: rechazo.cota_usd,
        casos: 0,
    })
}

/// Detención si el juez de este hilo recibió un rechazo del límite. Su caso no es un caso medido.
fn juez_rechazado(tope: Option<&Tope>) -> Option<Detencion> {
    if rechazo_en_este_hilo() {
        detencion_de_rechazo(tope)
    } else {
        None
    }
}

/// Corre `f` con el límite del tope activo en este hilo. Sin tope, corre `f` tal cual.
fn en_limite<R>(tope: Option<&Tope>, f: impl FnOnce() -> R) -> R {
    match tope {
        Some(tope) => con_limite(&tope.limite, f),
        None => f(),
    }
}

/// Medida que la detención corta: sin fila y sin casos.
fn medida_detenida(detencion: Detencion) -> Medida {
    Medida {
        fila: None,
        detencion: Some(detencion),
        casos: Vec::new(),
        no_aplicables: Vec::new(),
    }
}

/// Qué caso evalúa el evaluador de `calibrar_medida`. Un caso con defecto lleva la dimensión calibrada: de
/// ella sale qué sondas reusa de la base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TipoCaso {
    Base,
    /// Juicio extra de la base (Tarea 83, punto 2). Reusa las sondas deterministas de la base y no guarda `target`.
    BaseRepetida,
    Defecto(Dimension),
    Limpio,
}

/// Las sondas que un caso reusa del memo de la base. Un caso limpio es una copia idéntica: reusa las sondas
/// deterministas, incluida la mutación. Un defecto de Estructura, Arquitectura, Diseño, Seguridad,
/// Completitud o Entrega no cambia la muestra de mutantes: reusa solo la mutación. Pruebas mide la mutación,
/// y Eficiencia no la usa en su muestra: esos defectos corren todo. Entrega y Eficiencia nunca se reusan.
fn reuso_de(tipo: TipoCaso, memo: &std::sync::Arc<MemoSondas>) -> Option<ReusoSondas> {
    let alcance = match tipo {
        TipoCaso::Base => return None,
        TipoCaso::BaseRepetida | TipoCaso::Limpio => Alcance::Deterministas,
        TipoCaso::Defecto(dimension) => {
            let reusa_mutacion = matches!(
                dimension,
                Dimension::Estructura
                    | Dimension::Arquitectura
                    | Dimension::Diseno
                    | Dimension::Seguridad
                    | Dimension::Completitud
                    | Dimension::Entrega
            );
            if !reusa_mutacion {
                return None;
            }
            Alcance::SoloMutacion
        }
    };
    Some(ReusoSondas {
        memo: memo.clone(),
        alcance,
    })
}

/// Casos que corren a la vez con el juez (Tarea 48, parte 2). Los contenedores siguen en serie: cada
/// `podman` toma el turno de `contenedor::turno_de_contenedor`.
pub const CASOS_EN_PARALELO: usize = 4;

/// La medición de `calibrar_con` y de `calibrar_tarea_con`. Con tope, cada intento de juez lo revisa en
/// `reservar`. Si el límite rechaza uno, para: la fila queda con los casos hechos y marcada `incompleta`.
/// Sin casos hechos, no hay fila. `muertos_de_la_base` se llama una vez, después de la
/// base, y solo si la dimensión tiene `AssertBorrado`: sus muertos son los de todos los casos. Los casos
/// corren de a `CASOS_EN_PARALELO` hilos.
#[allow(clippy::too_many_arguments)]
fn calibrar_medida(
    tarea: &Tarea,
    dimension: Dimension,
    n: usize,
    semilla: u64,
    repo_bueno: &Path,
    evaluador: &(dyn Fn(&Path, TipoCaso, Target) -> Result<Veredicto, ErrorOraculo> + Sync),
    tope: Option<&Tope>,
    muertos_de_la_base: &dyn Fn() -> Vec<MutanteMuerto>,
    leer_digest: &(dyn Fn() -> Option<String> + Sync),
    compartidos: Option<&Compartidos>,
    home: Option<&Path>,
) -> Result<Medida, ErrorOraculo> {
    calibrar_medida_con_hilos(
        tarea,
        dimension,
        n,
        semilla,
        repo_bueno,
        evaluador,
        tope,
        muertos_de_la_base,
        leer_digest,
        CASOS_EN_PARALELO,
        compartidos,
        home,
    )
}

/// Nombre de la carpeta de mutación dentro de la temporal de una medición de Pruebas.
const NOMBRE_CARPETA_MUTACION: &str = "mutacion";

/// Carpeta de mutación de una medición de Pruebas, dentro de `raiz`. Pruebas es la única dimensión con mutación:
/// otras dimensiones no tienen carpeta. Al soltarse borra la carpeta, también al salir por error o pánico.
/// Declararlo después de la temporal hace que se suelte antes que ella.
struct CarpetaMutacion<'a> {
    raiz: &'a Path,
    ruta: Option<PathBuf>,
}

impl<'a> CarpetaMutacion<'a> {
    fn nueva(raiz: &'a Path, dimension: Dimension) -> Result<Self, ErrorOraculo> {
        let ruta = if dimension == Dimension::Pruebas {
            let ruta = raiz.join(NOMBRE_CARPETA_MUTACION);
            fs::create_dir_all(&ruta).map_err(|e| super::infra("carpeta de mutación", e))?;
            Some(ruta)
        } else {
            None
        };
        Ok(CarpetaMutacion { raiz, ruta })
    }

    fn ruta(&self) -> Option<&Path> {
        self.ruta.as_deref()
    }
}

impl Drop for CarpetaMutacion<'_> {
    fn drop(&mut self) {
        // Ignora el error: en Drop no hay a quién devolverlo.
        if let Some(ruta) = self.ruta.take() {
            let _ = borrado::borrar_dir_dentro(self.raiz, &ruta);
        }
    }
}

/// Nombre de la carpeta de Eficiencia dentro de la temporal de una medición de Eficiencia.
const NOMBRE_CARPETA_EFICIENCIA: &str = "eficiencia";

/// Carpeta de trabajo fija de una medición de Eficiencia, dentro de `raiz`. Así el `target` de cada lado sigue
/// de un caso al siguiente, en vez de partir vacío. Solo Eficiencia la tiene. Al soltarse borra la carpeta,
/// también al salir por error o pánico. Declararlo después de la temporal hace que se suelte antes que ella.
struct CarpetaEficiencia<'a> {
    raiz: &'a Path,
    ruta: Option<PathBuf>,
}

impl<'a> CarpetaEficiencia<'a> {
    fn nueva(raiz: &'a Path, dimension: Dimension) -> Result<Self, ErrorOraculo> {
        let ruta = if dimension == Dimension::Eficiencia {
            let ruta = raiz.join(NOMBRE_CARPETA_EFICIENCIA);
            fs::create_dir_all(&ruta).map_err(|e| super::infra("carpeta de eficiencia", e))?;
            Some(ruta)
        } else {
            None
        };
        Ok(CarpetaEficiencia { raiz, ruta })
    }

    fn ruta(&self) -> Option<&Path> {
        self.ruta.as_deref()
    }
}

impl Drop for CarpetaEficiencia<'_> {
    fn drop(&mut self) {
        // Ignora el error: en Drop no hay a quién devolverlo.
        if let Some(ruta) = self.ruta.take() {
            let _ = borrado::borrar_dir_dentro(self.raiz, &ruta);
        }
    }
}

/// Lo que comparten los casos de una medición. Solo se lee: los casos corren en hilos distintos.
struct Ronda<'a> {
    semilla: u64,
    dimension: Dimension,
    /// Defectos que rota `defecto_de`: los que pueden bajar su ítem, o todos si ninguno puede.
    rotacion: &'a [Defecto],
    repo_bueno: &'a Path,
    /// Carpeta temporal de la medición. Cada caso usa `caso-{i}` dentro.
    tmp: &'a Path,
    /// Carpeta de mutación de la medición (solo Pruebas). Los casos corren en otros hilos: por eso va aquí.
    carpeta_mutacion: Option<&'a Path>,
    /// Carpeta de trabajo fija de Eficiencia (solo Eficiencia). Los casos corren en otros hilos: por eso va aquí.
    carpeta_eficiencia: Option<&'a Path>,
    capas: &'a [Vec<String>],
    camino: &'a [String],
    muertos: &'a [MutanteMuerto],
    /// Rangos del cambio de `bootstrap/`. `None`: la tarea no trae `bootstrap/`.
    cambios: Option<&'a BTreeMap<String, Vec<(u32, u32)>>>,
    /// Carpeta de `bootstrap/` (estado inicial). `None`: la tarea no trae `bootstrap/`.
    inicial: Option<&'a Path>,
    base: &'a Veredicto,
    evaluador: &'a (dyn Fn(&Path, TipoCaso, Target) -> Result<Veredicto, ErrorOraculo> + Sync),
    /// Tope de la medición. Cada reemplazo lo revisa antes de correr.
    tope: Option<&'a Tope>,
    /// `target` de la base (Tarea 59): `Some` solo si la base dejó una carpeta. Los casos solo la leen.
    target_base: Option<PathBuf>,
    /// Digest de la imagen tras la base. Un caso que lo cambia compila en frío.
    digest_base: Option<String>,
    /// Digest de la imagen antes de cada evaluación de un caso.
    leer_digest: &'a (dyn Fn() -> Option<String> + Sync),
    /// Prefijo del id de cada caso: `calibra-{pid}-{inicio_ms}`. El caso `i` usa `{prefijo}-{i}`.
    prefijo: String,
    /// Veredictos de los limpios compartidos con las otras dimensiones con juez. `None` si la dimensión no comparte.
    compartidos: Option<&'a Compartidos>,
    /// Muestra de mutación de la base. Cada caso la compara para ver qué mutantes cambiaron.
    mutantes_base: &'a [MutanteEstado],
    /// Plazo fijo por mutante de los casos, de la duración de la base. `None`: la base no trajo duración.
    plazo_mutantes: Option<u64>,
    /// Plazo de cada suite en los casos, de la duración de la base (Tarea 107).
    plazos_suites: PlazosSuites,
    /// Principal y reservas de cada caso, por índice, en orden de intento. Vacía si el caso no tiene principal.
    /// Ver `preelegir`.
    candidatos: Vec<Vec<Candidato>>,
    /// Casos sin candidatos distintos (ver `preelegir`). Se miden como no aplicables, sin copiar.
    agotado: Vec<bool>,
    /// Equivalentes declarados en `tarea.toml`. Ningún caso los elige: se excluyen en cada elección.
    curadas: Excluidos,
    /// Ítems inestables de la base. Cada caso los excluye, como una evaluación normal (Tarea 83, punto 2).
    inestables: &'a [String],
    /// Lo que midió el lado inicial de Eficiencia en la base. Cada caso lo fija y no mide ese lado (Tarea 131).
    /// `None` en las otras dimensiones y si la base no lo midió.
    referencia_eficiencia: Option<super::eficiencia::Referencia>,
    /// Funciones que corrió la sonda de lastre de la base (Tarea 137). Vacía: la sonda no corrió o falló. Con la
    /// sonda pedida, el lastre no tiene lugar sin funciones (Tarea 143).
    corridas: &'a [(String, String)],
    /// La medición pidió la sonda de lastre (solo Eficiencia). Con ella, `LastreDeMemoria` no usa la regla de la 136.
    sonda_pedida: bool,
    /// Motivo del caso de lastre cuando la sonda pedida no dio funciones (Tarea 143). `None` en los demás casos.
    motivo_sonda: Option<String>,
}

impl Ronda<'_> {
    /// Id del caso `i`. Cada reserva que escribe el caso lo lleva en `extra.caso`.
    fn id_de(&self, i: usize) -> String {
        format!("{}-{i}", self.prefijo)
    }
}

/// Lo que midió un caso: los reemplazos de sus inyecciones inválidas y el caso (`None`: no aplicable).
/// Si el tope se alcanzó antes de un reemplazo, `caso` es `None` y `detencion` dice por qué.
struct Medido {
    reemplazos: u32,
    caso: Option<Caso>,
    detencion: Option<Detencion>,
    /// Lo que impide medir el caso: `Some` solo si no hay caso y el tope no lo detuvo.
    no_aplicable: Option<NoAplicable>,
}

impl Medido {
    /// Un caso que el límite detuvo: no mide nada y la detención lo dice.
    fn detenido(reemplazos: u32, detencion: Detencion) -> Medido {
        Medido {
            reemplazos,
            caso: None,
            detencion: Some(detencion),
            no_aplicable: None,
        }
    }
}

/// Lo que devuelve evaluar una copia: el veredicto, si reusó el `target`, la muestra de mutación que midió y
/// si una suite pasó su plazo (`vencio`).
struct Evaluada {
    veredicto: Veredicto,
    reusado: bool,
    mutantes: Vec<MutanteEstado>,
    filtro: String,
    vencio: bool,
}

/// Evalúa la copia `copia` del caso `i` como `tipo`. Reusa el `target` de la base si `puede_reusar` lo permite.
/// Devuelve el veredicto, si el caso reusó y la muestra de mutación: un aviso de `target` frío cuenta como
/// compilación en frío. La llamada corre con el id del caso fijado, para que sus reservas lo lleven.
fn evaluar_copia(
    r: &Ronda,
    copia: &Path,
    tipo: TipoCaso,
    i: usize,
) -> Result<Evaluada, ErrorOraculo> {
    let digest_ahora = (r.leer_digest)();
    let reusa = target::puede_reusar(
        r.repo_bueno,
        copia,
        r.target_base.as_deref(),
        r.digest_base.as_deref(),
        digest_ahora.as_deref(),
    );
    let target = match &r.target_base {
        Some(origen) if reusa => Target::Inicial(origen.clone()),
        _ => Target::Ninguno,
    };
    let id = r.id_de(i);
    // Vacía la muestra de una evaluación anterior: lo que quede en el hilo es de esta evaluación.
    let _ = super::mutacion::tomar_muestra();
    let _ = super::mutacion::tomar_filtro();
    // Vacía la referencia pendiente de una medición anterior: lo que quede en el hilo es de esta evaluación.
    let _ = super::eficiencia::tomar_referencia();
    // Los casos corren con el plazo de la base: un plazo automático cambiaría con los tests que se apagan.
    // Un test más débil no mata más mutantes. Por eso los vivos de la base no aportan.
    // Solo corren los muertos y vencidos de la base.
    let resultado = con_caso(&id, || {
        super::con_inestables_de_calibracion(r.inestables, || {
            super::mutacion::con_carpeta_de_mutacion(r.carpeta_mutacion, || {
                super::mutacion::con_muestra_de_base(r.mutantes_base, || {
                    super::mutacion::con_plazo_fijo(r.plazo_mutantes, || {
                        super::eficiencia::con_carpeta_de_eficiencia(r.carpeta_eficiencia, || {
                            super::eficiencia::con_referencia(
                                r.referencia_eficiencia.clone(),
                                || {
                                    con_plazos_suites(Some(r.plazos_suites), || {
                                        en_limite(r.tope, || (r.evaluador)(copia, tipo, target))
                                    })
                                },
                            )
                        })
                    })
                })
            })
        })
    });
    let mutantes = super::mutacion::tomar_muestra();
    let filtro = super::mutacion::tomar_filtro();
    match resultado {
        Ok(veredicto) => {
            let frio = veredicto
                .avisos
                .iter()
                .any(|aviso| aviso.starts_with(AVISO_TARGET_FRIO));
            let vencio = veredicto
                .avisos
                .iter()
                .any(|aviso| aviso.ends_with(MOTIVO_SUITE_PLAZO));
            let veredicto = if vencio {
                sin_veredicto_por_plazo(r.base, r.dimension)
            } else {
                veredicto
            };
            Ok(Evaluada {
                veredicto,
                reusado: reusa && !frio,
                mutantes,
                filtro,
                vencio,
            })
        }
        // Con junit presente, el plazo llega como error. Es un resultado de la copia, no un fallo de la calibración.
        Err(ErrorOraculo::PlazoVencido { .. }) => Ok(Evaluada {
            veredicto: sin_veredicto_por_plazo(r.base, r.dimension),
            reusado: false,
            mutantes: Vec::new(),
            filtro: String::new(),
            vencio: true,
        }),
        Err(otro) => Err(otro),
    }
}

/// `base` con la dimensión sin veredicto por el plazo de una suite. La copia que pasó su plazo no mide nada.
fn sin_veredicto_por_plazo(base: &Veredicto, dimension: Dimension) -> Veredicto {
    let mut veredicto = base.clone();
    if let Some(puntaje) = veredicto
        .puntajes
        .iter_mut()
        .find(|p| p.dimension == dimension)
    {
        puntaje.sin_veredicto = Some(format!("suite sin veredicto: {MOTIVO_SUITE_PLAZO}"));
    }
    veredicto
}

/// Separa los mutantes que cambiaron frente a la base en ruido y explicados, en orden de `caso`. Sin `elegido`,
/// el mutante del defecto no entra. Un cambio de muerto a vivo se explica si todos sus asesinos de la base
/// están en `apagados`. Cualquier otro cambio es ruido, también uno de vivo a muerto.
fn separar_cambios(
    base: &[MutanteEstado],
    caso: &[MutanteEstado],
    elegido: Option<&str>,
    muertos: &[MutanteMuerto],
    apagados: &[String],
) -> (Vec<String>, Vec<String>) {
    let mut ruido = Vec::new();
    let mut explicados = Vec::new();
    for nombre in super::mutacion::mutantes_cambiados(base, caso, elegido) {
        if explicado_por_apagados(base, caso, &nombre, muertos, apagados) {
            explicados.push(nombre);
        } else {
            ruido.push(nombre);
        }
    }
    (ruido, explicados)
}

/// Si `nombre` pasa de muerto a vivo y todos los tests que lo mataban en la base están en `apagados`.
/// Sin asesinos conocidos en `muertos`, no se explica: no hay prueba de que el defecto lo causó.
fn explicado_por_apagados(
    base: &[MutanteEstado],
    caso: &[MutanteEstado],
    nombre: &str,
    muertos: &[MutanteMuerto],
    apagados: &[String],
) -> bool {
    let estado_en =
        |lista: &[MutanteEstado]| lista.iter().find(|m| m.nombre == nombre).map(|m| m.estado);
    if estado_en(base) != Some(EstadoMutante::Muerto)
        || estado_en(caso) != Some(EstadoMutante::Vivo)
    {
        return false;
    }
    let Some(muerto) = muertos.iter().find(|m| m.nombre == nombre) else {
        return false;
    };
    !muerto.tests.is_empty() && muerto.tests.iter().all(|t| apagados.contains(t))
}

/// Una inyección elegida antes de medir. Al medir se aplica con su misma semilla y sus mismas exclusiones.
struct Candidato {
    semilla: u64,
    excluidos: Excluidos,
}

/// Lo que `preelegir` decide antes de medir: los candidatos de cada caso y cuáles se agotaron.
struct Preelegidas {
    /// Principal y reservas del caso `i`, en orden de intento. Vacía si el caso no tiene principal.
    candidatos: Vec<Vec<Candidato>>,
    /// `true` si el caso `i` no tiene principal y el defecto aplica con solo las curadas excluidas.
    agotado: Vec<bool>,
}

/// Aplica el defecto de `r` con `excluidos` sobre la copia `copia`. No evalúa nada: la copia se usa y se borra
/// en el mismo lugar que los casos. Sin sonda, `limites` son los de la sonda de estructura.
fn inyectar_en(
    r: &Ronda,
    defecto: Defecto,
    copia: &Path,
    excluidos: &Excluidos,
    limites: &crate::oracle::perfiles::rust::LimitesEstructura,
    semilla: u64,
) -> Result<Option<Inyeccion>, ErrorOraculo> {
    // Con la sonda pedida, el lastre solo cae en lo que la sonda vio correr. Sin funciones, no hay lugar (Tarea 143).
    if defecto == Defecto::LastreDeMemoria && r.sonda_pedida && r.corridas.is_empty() {
        return Ok(None);
    }
    let contexto = inyectar::Contexto {
        capas: r.capas,
        camino_caliente: r.camino,
        limites,
        muertos: r.muertos,
        cambios: r.cambios,
        inicial: r.inicial,
        excluidos,
        corridas: r.corridas,
    };
    inyectar::inyectar_con(defecto, copia, &contexto, semilla)
        .map_err(|e| super::infra("inyectar un defecto", e))
}

/// Elige en serie los candidatos de cada caso con defecto (los pares), antes de medir. Primero, la principal de
/// cada caso en orden de índice. Después, por turno (round-robin), la reserva `k` de cada caso con principal, hasta
/// `MAX_REEMPLAZOS`. Cada elección excluye las curadas y todo lo elegido antes: ningún caso repite una inyección.
/// Un caso sin principal no tiene reservas. Si el defecto aplica con solo las curadas excluidas, el caso se agota.
fn preelegir(r: &Ronda, n: usize) -> Result<Preelegidas, ErrorOraculo> {
    let mut pre = Preelegidas {
        candidatos: (0..n).map(|_| Vec::new()).collect(),
        agotado: vec![false; n],
    };
    let mut usadas = r.curadas.clone();
    let mut con_principal = Vec::new();
    for i in (0..n).step_by(2) {
        let defecto = defecto_de(r.rotacion, i);
        let semilla = semilla_de(r, i, 0);
        let copia = r.tmp.join(format!("pre-{i}"));
        let previo = usadas.clone();
        match elegir(r, defecto, &copia, &previo, semilla)? {
            Some(inyeccion) => {
                usadas.insert(inyeccion.identidad());
                pre.candidatos[i].push(Candidato {
                    semilla,
                    excluidos: previo,
                });
                con_principal.push(i);
            }
            None => {
                pre.agotado[i] = elegir(r, defecto, &copia, &r.curadas, semilla)?.is_some();
            }
        }
    }
    let mut vivos = con_principal;
    for k in 1..=MAX_REEMPLAZOS {
        let mut siguen = Vec::new();
        for i in vivos {
            let defecto = defecto_de(r.rotacion, i);
            let semilla = semilla_de(r, i, k);
            let copia = r.tmp.join(format!("pre-{i}"));
            let previo = usadas.clone();
            if let Some(inyeccion) = elegir(r, defecto, &copia, &previo, semilla)? {
                usadas.insert(inyeccion.identidad());
                pre.candidatos[i].push(Candidato {
                    semilla,
                    excluidos: previo,
                });
                siguen.push(i);
            }
        }
        vivos = siguen;
    }
    Ok(pre)
}

/// Defecto del caso `i`: el de `rotacion[(i / 2) % len]`, la misma rotación de los casos en serie.
fn defecto_de(rotacion: &[Defecto], i: usize) -> Defecto {
    rotacion[(i / 2) % rotacion.len()]
}

/// Defectos de `dimension` que aplican a `tarea`. Sin `[eficiencia]` el bucle no aplica: necesita el camino
/// caliente de esa sección, así que sale de la lista.
fn defectos_aplicables(tarea: &Tarea, dimension: Dimension) -> Vec<Defecto> {
    filtrar_aplicables(tarea, inyectar::de_dimension(dimension))
}

/// Quita de `defectos` los que `tarea` no puede recibir. Hoy solo el bucle, que pide `[eficiencia]`.
fn filtrar_aplicables(tarea: &Tarea, defectos: Vec<Defecto>) -> Vec<Defecto> {
    defectos
        .into_iter()
        .filter(|d| !(*d == Defecto::BucleCuadratico && tarea.eficiencia.is_none()))
        .collect()
}

/// Defectos que rota `defecto_de`: primero los que pueden bajar su ítem, en el orden de `defectos`. Si ninguno
/// puede, todos. Un defecto sin nivel base para su ítem puede bajar: `en_piso` da `false` en ese caso.
fn defectos_a_rotar(
    defectos: &[Defecto],
    niveles_base: &BTreeMap<String, u8>,
    dimension: Dimension,
) -> Vec<Defecto> {
    let aptos: Vec<Defecto> = defectos
        .iter()
        .copied()
        .filter(|d| !en_piso(niveles_base, Some(d.item()), dimension))
        .collect();
    if aptos.is_empty() {
        defectos.to_vec()
    } else {
        aptos
    }
}

/// Semilla del candidato `k` del caso `i`. `k` 0 es la principal. Cada reserva cambia la semilla.
fn semilla_de(r: &Ronda, i: usize, k: u32) -> u64 {
    r.semilla
        .wrapping_add(i as u64)
        .wrapping_add(u64::from(k) * 1_000_003)
}

/// Elige una inyección de `defecto` con `excluidos` en la copia `copia`, y borra la copia. No evalúa nada.
fn elegir(
    r: &Ronda,
    defecto: Defecto,
    copia: &Path,
    excluidos: &Excluidos,
    semilla: u64,
) -> Result<Option<Inyeccion>, ErrorOraculo> {
    super::copiar_repo(r.repo_bueno, copia).map_err(|e| super::infra("copia del repo", e))?;
    let limites = crate::oracle::perfiles::rust::LimitesEstructura::default();
    let elegida = inyectar_en(r, defecto, copia, excluidos, &limites, semilla)?;
    borrado::borrar_dir_dentro(r.tmp, copia).map_err(|e| super::infra("borrar una copia", e))?;
    Ok(elegida)
}

/// Lista declarada de `[calibracion].equivalentes`. Vacía sin `[calibracion]`.
fn equivalentes_de(tarea: &Tarea) -> &[Equivalente] {
    tarea
        .calibracion
        .as_ref()
        .map_or(&[], |c| c.equivalentes.as_slice())
}

/// Entradas distintas de `equivalentes_de`: dos con el mismo archivo, línea y edición cuentan una.
fn cuantos_equivalentes(tarea: &Tarea) -> u32 {
    equivalentes_de(tarea)
        .iter()
        .map(|e| (e.archivo.as_str(), e.linea, e.edicion.trim()))
        .collect::<BTreeSet<_>>()
        .len() as u32
}

/// Mide el caso `i`. Los pares llevan un defecto: el de `rotacion[(i / 2) % len]`, la misma rotación de los
/// casos en serie. Los impares son limpios. Un defecto sin candidato medible da un caso no aplicable.
fn medir_caso(r: &Ronda, i: usize) -> Result<Medido, ErrorOraculo> {
    if i % 2 == 1 {
        // Un limpio es la copia del repo bueno: la misma para Estructura, Arquitectura y Diseño. Si otra
        // dimensión con juez ya lo juzgó, se reusa su veredicto y no se copia ni se evalúa (Tarea 63, punto 6).
        let compartido = r.compartidos.filter(|_| regla::es_con_juez(r.dimension));
        if let Some(veredicto) = compartido.and_then(|c| c.leer(i as u32, r.dimension)) {
            let caso = Caso {
                limpio_reusado: true,
                ..Caso::nuevo(i as u32, None, veredicto)
            };
            return Ok(Medido {
                reemplazos: 0,
                caso: Some(caso),
                detencion: None,
                no_aplicable: None,
            });
        }
        let copia = r.tmp.join(format!("caso-{i}"));
        super::copiar_repo(r.repo_bueno, &copia).map_err(|e| super::infra("copia del repo", e))?;
        let Evaluada {
            veredicto,
            reusado,
            mutantes,
            filtro,
            vencio,
        } = evaluar_copia(r, &copia, TipoCaso::Limpio, i)?;
        borrado::borrar_dir_dentro(r.tmp, &copia)
            .map_err(|e| super::infra("borrar una copia", e))?;
        // Un juez rechazado por el límite no mide: su veredicto no se guarda ni cuenta.
        if let Some(detencion) = juez_rechazado(r.tope) {
            return Ok(Medido::detenido(0, detencion));
        }
        // Un limpio no tiene inyección que reemplazar. Si su suite pasó el plazo, queda sin veredicto: no lo
        // comparte con otras dimensiones, y el caso sigue.
        if let Some(c) = compartido.filter(|_| !vencio) {
            c.guardar(i as u32, &veredicto)?;
        }
        // Un limpio no tiene mutante elegido ni tests apagados: cualquier mutante que cambió es ruido.
        let (mutantes_cambiados, mutantes_explicados) =
            separar_cambios(r.mutantes_base, &mutantes, None, r.muertos, &[]);
        let caso = Caso {
            target_reusado: reusado,
            mutantes,
            mutantes_cambiados,
            mutantes_explicados,
            filtro,
            ..Caso::nuevo(i as u32, None, veredicto)
        };
        return Ok(Medido {
            reemplazos: 0,
            caso: Some(caso),
            detencion: None,
            no_aplicable: None,
        });
    }
    let defecto = defecto_de(r.rotacion, i);
    // Un caso agotado: todos sus candidatos distintos ya los inyectan otros casos. No copia ni evalúa.
    if r.agotado[i] {
        return Ok(Medido {
            reemplazos: 0,
            caso: None,
            detencion: None,
            no_aplicable: Some(NoAplicable {
                indice: i as u32,
                defecto,
                motivo: MOTIVO_DISTINTOS_AGOTADOS.to_string(),
            }),
        });
    }
    // La tarea no declara límites de estructura: se usan los de la sonda (`sondas_nativas`).
    let limites = crate::oracle::perfiles::rust::LimitesEstructura::default();
    // Cada candidato ya está elegido: la principal y sus reservas, en orden. Un candidato que no compila, o que
    // la suite no ejecuta, se descarta y sigue el próximo. Cada descarte inválido suma a `invalidos`.
    let mut invalidos = 0u32;
    // Si el último descarte fue por plazo de una suite. Decide el motivo al agotar los candidatos.
    let mut ultimo_plazo = false;
    let mut medido = None;
    // Sin candidatos, el defecto no tiene lugar. Con candidatos, si ninguno sirve, se agotan las reservas.
    // Lastre con la sonda pedida: sin funciones que la sonda vio correr, el motivo nombra la sonda (Tarea 143).
    let motivo_sin_caso: String = if !r.candidatos[i].is_empty() {
        MOTIVO_DISTINTOS_AGOTADOS.to_string()
    } else if let Some(motivo) = r
        .motivo_sonda
        .as_deref()
        .filter(|_| defecto == Defecto::LastreDeMemoria)
    {
        motivo.to_string()
    } else {
        motivo_sin_inyeccion(defecto, r.muertos.is_empty(), r.cambios.is_some()).to_string()
    };
    for (t, candidato) in r.candidatos[i].iter().enumerate() {
        // Antes de cada reemplazo (no antes de la primera inyección) se mira el límite. Si un juez ya lo
        // rechazó, no se gasta más.
        if t > 0
            && let Some(detencion) = detencion_de_rechazo(r.tope)
        {
            return Ok(Medido::detenido(invalidos, detencion));
        }
        let copia = r.tmp.join(format!("caso-{i}"));
        super::copiar_repo(r.repo_bueno, &copia).map_err(|e| super::infra("copia del repo", e))?;
        // Aplicar el candidato con su semilla y sus exclusiones da la misma inyección que al elegirlo.
        let Some(inyeccion) = inyectar_en(
            r,
            defecto,
            &copia,
            &candidato.excluidos,
            &limites,
            candidato.semilla,
        )?
        else {
            return Err(ErrorOraculo::Infra(format!(
                "la inyección elegida para el caso {i} no se volvió a aplicar"
            )));
        };
        // `AssertBorrado` acota la mutación al archivo de su mutante: solo ese archivo se vuelve a medir.
        let acotado = inyeccion.mutante_archivo.as_deref();
        let Evaluada {
            veredicto,
            reusado,
            mutantes,
            filtro,
            vencio,
        } = super::mutacion::con_archivo_acotado(acotado, || {
            evaluar_copia(r, &copia, TipoCaso::Defecto(r.dimension), i)
        })?;
        borrado::borrar_dir_dentro(r.tmp, &copia)
            .map_err(|e| super::infra("borrar una copia", e))?;
        if let Some(detencion) = juez_rechazado(r.tope) {
            return Ok(Medido::detenido(invalidos, detencion));
        }
        // La suite pasó su plazo sin junit: la inyección es inválida, como una que no compila.
        if vencio {
            invalidos += 1;
            ultimo_plazo = true;
            continue;
        }
        if rompe_la_compilacion(r.base, &veredicto, r.dimension) {
            invalidos += 1;
            ultimo_plazo = false;
            continue;
        }
        // Un comportamiento roto que no cambia nada frente a la base puede caer fuera de lo que la suite ejecuta.
        let sin_cambio = defecto == Defecto::ComportamientoRoto
            && motivo_de_deteccion(r.base, &veredicto, r.dimension, &BTreeSet::new()).is_none();
        if sin_cambio {
            let sin_efecto = la_suite_no_la_ejecuta(r, i, &inyeccion)?;
            if let Some(detencion) = juez_rechazado(r.tope) {
                return Ok(Medido::detenido(invalidos, detencion));
            }
            // `None`: la sonda pasó el plazo. Sin efecto o con plazo, la inyección se descarta.
            if sin_efecto != Some(false) {
                invalidos += 1;
                ultimo_plazo = sin_efecto.is_none();
                continue;
            }
        }
        medido = Some((inyeccion, veredicto, reusado, mutantes, filtro));
        break;
    }
    let Some((inyeccion, veredicto, reusado, mutantes, filtro)) = medido else {
        // Si el último candidato descartado pasó su plazo, el motivo lo dice.
        let motivo: &str = if ultimo_plazo {
            MOTIVO_SUITE_PLAZO
        } else {
            &motivo_sin_caso
        };
        return Ok(Medido {
            reemplazos: invalidos,
            caso: None,
            detencion: None,
            no_aplicable: Some(NoAplicable {
                indice: i as u32,
                defecto,
                motivo: motivo.to_string(),
            }),
        });
    };
    // El mutante elegido por `AssertBorrado` no cuenta: es el defecto. Los tests que apagó explican sus muertos.
    let (mutantes_cambiados, mutantes_explicados) = separar_cambios(
        r.mutantes_base,
        &mutantes,
        inyeccion.mutante.as_deref(),
        r.muertos,
        &inyeccion.tests_apagados,
    );
    let caso = Caso {
        reemplazos: invalidos,
        target_reusado: reusado,
        mutantes,
        mutantes_cambiados,
        mutantes_explicados,
        filtro,
        lugar_por: lugar_por_de(defecto, r.sonda_pedida),
        ..Caso::nuevo(i as u32, Some(inyeccion), veredicto)
    };
    Ok(Medido {
        reemplazos: invalidos,
        caso: Some(caso),
        detencion: None,
        no_aplicable: None,
    })
}

/// Si la suite no ejecuta la línea de `inyeccion` (Tarea 66, punto 4). Copia el repo bueno, inserta la sonda al
/// inicio de la fn que contiene la línea y evalúa esa copia. `Some(true)` si la sonda no cambia nada frente a la
/// base. `Some(false)` si la línea no está en una fn (no se puede probar) o si la sonda sí cambia el veredicto.
/// `None` si una suite de la sonda pasó su plazo (Tarea 107).
fn la_suite_no_la_ejecuta(
    r: &Ronda,
    i: usize,
    inyeccion: &Inyeccion,
) -> Result<Option<bool>, ErrorOraculo> {
    let copia = r.tmp.join(format!("caso-{i}-sonda"));
    super::copiar_repo(r.repo_bueno, &copia).map_err(|e| super::infra("copia del repo", e))?;
    let ruta = copia.join(&inyeccion.archivo);
    let fuente = fs::read_to_string(&ruta).map_err(|e| super::infra("leer una copia", e))?;
    let Some(sondada) = sonda::con_panic_en_funcion(&fuente, inyeccion.linea as usize) else {
        borrado::borrar_dir_dentro(r.tmp, &copia)
            .map_err(|e| super::infra("borrar una copia", e))?;
        return Ok(Some(false));
    };
    fs::write(&ruta, sondada).map_err(|e| super::infra("escribir la sonda", e))?;
    let Evaluada {
        veredicto, vencio, ..
    } = evaluar_copia(r, &copia, TipoCaso::Defecto(r.dimension), i)?;
    borrado::borrar_dir_dentro(r.tmp, &copia).map_err(|e| super::infra("borrar una copia", e))?;
    if vencio {
        return Ok(None);
    }
    Ok(Some(
        motivo_de_deteccion(r.base, &veredicto, r.dimension, &BTreeSet::new()).is_none(),
    ))
}

/// Como `calibrar_medida`, con `hilos` casos a la vez (1 corre en serie). Un coordinador lanza los casos en
/// orden. Antes de cada lanzamiento mira el límite: si un juez ya lo rechazó, para y los casos en vuelo terminan.
/// Antes de cada reemplazo de una inyección inválida, un caso hace lo mismo. Un juez rechazado no mide su caso.
/// Un error de caso deja de lanzar y espera a los que están en vuelo; devuelve el error del índice más bajo.
/// Los casos se ordenan por índice antes de armar la fila, así el resultado no depende del orden de término.
/// Un juicio de la base sin veredicto de la dimensión no mide casos: la fila lleva `base_sin_veredicto`.
#[allow(clippy::too_many_arguments)]
fn calibrar_medida_con_hilos(
    tarea: &Tarea,
    dimension: Dimension,
    n: usize,
    semilla: u64,
    repo_bueno: &Path,
    evaluador: &(dyn Fn(&Path, TipoCaso, Target) -> Result<Veredicto, ErrorOraculo> + Sync),
    tope: Option<&Tope>,
    muertos_de_la_base: &dyn Fn() -> Vec<MutanteMuerto>,
    leer_digest: &(dyn Fn() -> Option<String> + Sync),
    hilos: usize,
    compartidos: Option<&Compartidos>,
    home: Option<&Path>,
) -> Result<Medida, ErrorOraculo> {
    if inyectar::de_dimension(dimension).is_empty() {
        return Err(ErrorOraculo::Uso(format!(
            "la dimensión {} no tiene defectos inyectables",
            dimension.clave()
        )));
    }
    let defectos = defectos_aplicables(tarea, dimension);
    calibrar_medida_con_defectos(
        tarea,
        dimension,
        n,
        semilla,
        repo_bueno,
        evaluador,
        tope,
        muertos_de_la_base,
        leer_digest,
        hilos,
        compartidos,
        home,
        defectos,
    )
}

/// Pares (archivo, nombre) de las funciones que corrieron en la sonda de lastre. `Err` o sin resultado: ninguna.
fn corridas_de_la_sonda(
    resultado: Option<Result<BTreeSet<sonda_lastre::FuncionMarcada>, String>>,
) -> Vec<(String, String)> {
    match resultado {
        Some(Ok(funciones)) => funciones
            .into_iter()
            .map(|f| (f.archivo, f.nombre))
            .collect(),
        _ => Vec::new(),
    }
}

/// Cuerpo de `calibrar_medida_con_hilos` con los defectos ya filtrados por tarea. Sin defectos aplicables, da la
/// fila `no_aplica` antes de evaluar nada: ni base ni temporales.
#[allow(clippy::too_many_arguments)]
fn calibrar_medida_con_defectos(
    tarea: &Tarea,
    dimension: Dimension,
    n: usize,
    semilla: u64,
    repo_bueno: &Path,
    evaluador: &(dyn Fn(&Path, TipoCaso, Target) -> Result<Veredicto, ErrorOraculo> + Sync),
    tope: Option<&Tope>,
    muertos_de_la_base: &dyn Fn() -> Vec<MutanteMuerto>,
    leer_digest: &(dyn Fn() -> Option<String> + Sync),
    hilos: usize,
    compartidos: Option<&Compartidos>,
    home: Option<&Path>,
    defectos: Vec<Defecto>,
) -> Result<Medida, ErrorOraculo> {
    let tarea_hash = hash_de_tarea(tarea)?;
    if n == 0 {
        return Err(ErrorOraculo::Uso(
            "oraculo calibrar necesita n de 1 o más".into(),
        ));
    }
    if defectos.is_empty() {
        return Ok(Medida {
            fila: Some(fila_no_aplica(
                tarea,
                &tarea_hash,
                dimension,
                semilla,
                MOTIVO_SIN_DEFECTOS_APLICABLES,
            )),
            detencion: None,
            casos: Vec::new(),
            no_aplicables: Vec::new(),
        });
    }
    // La carpeta temporal va antes de la base: la base deja ahí su `target` (Tarea 59). Con `home` cae en
    // `home/tmp`, no en el `/tmp` del sistema (RAM en Fedora). Se borra al salir, también con error.
    let tmp = match home {
        Some(home) => {
            let raiz = home.join(CARPETA_TEMPORALES);
            fs::create_dir_all(&raiz)
                .map_err(|e| super::infra("directorio temporal de ROOT_HOME", e))?;
            temporal(&raiz).map_err(|e| super::infra("carpeta temporal", e))?
        }
        None => tempfile::tempdir().map_err(|e| super::infra("carpeta temporal", e))?,
    };
    // Pruebas: la carpeta de mutación va dentro de la temporal. Se borra al salir, también con error. Sin ella
    // (otras dimensiones) no se crea nada.
    let carpeta_mutacion = CarpetaMutacion::nueva(tmp.path(), dimension)?;
    // Eficiencia: una carpeta fija para la base y los casos. Se borra al salir, también con error (Tarea 133).
    let carpeta_eficiencia = CarpetaEficiencia::nueva(tmp.path(), dimension)?;
    let destino_target = tmp.path().join(NOMBRE_TARGET_BASE);
    // Vacía la muestra de mutación del hilo: lo que quede después es de la base.
    let _ = super::mutacion::tomar_muestra();
    let _ = super::mutacion::tomar_base_segundos();
    // Vacía la referencia de Eficiencia del hilo: lo que quede después es de la base (Tarea 131).
    let _ = super::eficiencia::tomar_referencia();
    // Vacía las duraciones de las suites del hilo: lo que quede después es de la base (Tarea 107).
    let _ = tomar_duraciones_suites();
    // Vacía la sonda de lastre del hilo: lo que quede después es de la base (Tarea 137).
    let _ = sonda_lastre::tomar_sonda_lastre();
    // La base corre con el límite activo: su juez también cuenta. Una base rechazada no mide nada.
    let base = en_limite(tope, || {
        super::mutacion::con_carpeta_de_mutacion(carpeta_mutacion.ruta(), || {
            super::eficiencia::con_carpeta_de_eficiencia(carpeta_eficiencia.ruta(), || {
                let evaluar_base = || {
                    evaluador(
                        repo_bueno,
                        TipoCaso::Base,
                        Target::Guardar(destino_target.clone()),
                    )
                };
                // Solo Eficiencia pide la sonda de lastre: dice qué funciones de la base corren.
                if dimension == Dimension::Eficiencia {
                    sonda_lastre::con_sonda_lastre(evaluar_base)
                } else {
                    evaluar_base()
                }
            })
        })
    });
    // Lo que dejó la sonda de la base. Solo Eficiencia la pide. Sin funciones, el lastre no tiene lugar (Tarea 143).
    let pedida = dimension == Dimension::Eficiencia;
    let resultado_sonda = sonda_lastre::tomar_sonda_lastre();
    let sonda = if pedida {
        SondaLastre {
            pedida,
            corrio: matches!(resultado_sonda, Some(Ok(_))),
            funciones: corridas_de_la_sonda(resultado_sonda.clone()).len() as u32,
            motivo: match &resultado_sonda {
                Some(Err(motivo)) => Some(motivo.clone()),
                None => Some(MOTIVO_SONDA_NO_CORRIO.to_string()),
                Some(Ok(_)) => None,
            },
        }
    } else {
        SondaLastre::default()
    };
    let motivo_sonda = if pedida {
        motivo_sin_funciones_de_la_sonda(&resultado_sonda)
    } else {
        None
    };
    // Funciones que corrieron en la base. Sin resultado, o con error, ninguna.
    let corridas = corridas_de_la_sonda(resultado_sonda);
    // Los casos comparan su muestra con la de la base. Las bases repetidas no la pisan.
    let mutantes_base = super::mutacion::tomar_muestra();
    // Solo Eficiencia fija la referencia de su lado inicial en los casos. Las bases repetidas no la usan.
    let referencia_eficiencia =
        super::eficiencia::tomar_referencia().filter(|_| dimension == Dimension::Eficiencia);
    // Plazo de los casos: el de la base, sin tocar. La base y las repetidas corren con el automático.
    let plazo_mutantes = super::mutacion::tomar_base_segundos().map(super::mutacion::plazo_de_base);
    // Duración de cada suite en la base: fija el plazo de sus casos y queda en la fila.
    let duraciones_base = tomar_duraciones_suites();
    let base = match (base, detencion_de_rechazo(tope)) {
        (_, Some(detencion)) => return Ok(medida_detenida(detencion)),
        (Err(error), None) => return Err(error),
        (Ok(veredicto), None) => veredicto,
    };
    // Eficiencia: la base que dice `no_aplica` (sin línea de referencia) no mide nada. Sale como fila no aplicable,
    // sin casos ni base repetida (Tarea 204).
    if let Some(motivo) = puntaje_de(&base, dimension)
        .and_then(|p| p.no_aplica.as_deref())
        .filter(|_| dimension == Dimension::Eficiencia)
    {
        return Ok(Medida {
            fila: Some(Fila {
                sonda_lastre: sonda.clone(),
                ..fila_no_aplica(tarea, &tarea_hash, dimension, semilla, motivo)
            }),
            detencion: None,
            casos: Vec::new(),
            no_aplicables: Vec::new(),
        });
    }
    // Base repetida (Tarea 83, punto 2): las dimensiones con ítems del juez juzgan la base dos veces más. Las
    // sondas no se repiten: `BaseRepetida` reusa las deterministas de la base. Sin juez (sin modelo), la base
    // no trae ítems del juez y no hay juicios que repetir.
    let pesos = inestables::pesos_de(&rubricas_de(dimension));
    let juez_corre = tiene_items_de_juez(dimension) && trae_juicio_del_juez(&base, dimension);
    let mut juicios = vec![base];
    // Un juicio sin veredicto de la dimensión no mide nada: sus números faltan. Corta y dice qué juicio falló.
    let mut fallo = motivo_de_juicio_base(&juicios[0], dimension).map(|motivo| (1, motivo));
    if fallo.is_none() && juez_corre {
        for _ in 0..inestables::JUICIOS_EXTRA {
            let repetida = en_limite(tope, || {
                super::mutacion::con_carpeta_de_mutacion(carpeta_mutacion.ruta(), || {
                    super::eficiencia::con_carpeta_de_eficiencia(carpeta_eficiencia.ruta(), || {
                        evaluador(repo_bueno, TipoCaso::BaseRepetida, Target::Ninguno)
                    })
                })
            });
            let veredicto = match (repetida, detencion_de_rechazo(tope)) {
                (_, Some(detencion)) => return Ok(medida_detenida(detencion)),
                (Err(error), None) => return Err(error),
                (Ok(veredicto), None) => veredicto,
            };
            let motivo = motivo_de_juicio_base(&veredicto, dimension);
            juicios.push(veredicto);
            if let Some(motivo) = motivo {
                fallo = Some((juicios.len(), motivo));
                break;
            }
        }
    }
    let extractos_base: Vec<Vec<ExtractoGuardado>> =
        juicios.iter().map(|j| j.extractos.clone()).collect();
    // Lo que dijo cada juicio de la base sobre la dimensión, en orden: un elemento por juicio.
    let juicios_base: Vec<JuicioBase> = juicios
        .iter()
        .map(|j| juicio_base_de(j, dimension))
        .collect();
    if let Some((k, motivo)) = fallo {
        let texto = format!("juicio {k} de la base sin veredicto: {motivo}");
        let fila = Fila {
            base_sin_veredicto: Some(texto.clone()),
            no_aplica: None,
            extractos_base,
            juicios_base,
            sonda_lastre: sonda.clone(),
            ..fila_no_aplica(tarea, &tarea_hash, dimension, semilla, &texto)
        };
        return Ok(Medida {
            fila: Some(fila),
            detencion: None,
            casos: Vec::new(),
            no_aplicables: Vec::new(),
        });
    }
    let refs: Vec<&Veredicto> = juicios.iter().collect();
    let inestables = inestables::inestables_de(&refs, dimension, &pesos.del_juez);
    let causas = inestables::causas_de(&refs, dimension, &pesos.del_juez);
    // Una dimensión cuyos ítems estables pesan menos de la mitad no mide casos: ahorra el gasto del juez.
    if inestables::dimension_inestable(&pesos, &inestables) {
        let motivo = inestables::motivo(&inestables);
        let fila = Fila {
            inestable: Some(motivo.clone()),
            no_aplica: None,
            inestables: inestables.iter().cloned().collect(),
            causas_inestables: causas,
            extractos_base,
            juicios_base,
            sonda_lastre: sonda.clone(),
            ..fila_no_aplica(tarea, &tarea_hash, dimension, semilla, &motivo)
        };
        return Ok(Medida {
            fila: Some(fila),
            detencion: None,
            casos: Vec::new(),
            no_aplicables: Vec::new(),
        });
    }
    let base = inestables::base_efectiva(&juicios[0], &refs, dimension, &inestables, &pesos.todos);
    // Sin carpeta, la base no dejó `target`: ningún caso reusa nada.
    let target_base = destino_target.is_dir().then_some(destino_target);
    let digest_base = leer_digest();
    let muertos = if defectos.contains(&Defecto::AssertBorrado) {
        muertos_de_la_base()
    } else {
        Vec::new()
    };
    let items: BTreeSet<&'static str> = defectos.iter().map(|d| d.item()).collect();
    // Los ítems inestables no entran a las métricas por ítem.
    let items: Vec<&'static str> = items
        .into_iter()
        .filter(|i| !inestables.contains(*i))
        .collect();
    let inestables_casos: Vec<String> = inestables.iter().cloned().collect();
    let capas: &[Vec<String>] = tarea
        .arquitectura
        .as_ref()
        .map_or(&[], |a| a.capas.as_slice());
    let camino: &[String] = tarea
        .calibracion
        .as_ref()
        .map_or(&[], |c| c.camino_caliente.as_slice());
    // Con `bootstrap/`, los defectos de línea y de módulo solo caen en lo que cambió el repo. Se calcula una vez.
    let bootstrap = tarea.dir.join("bootstrap");
    let cambios = bootstrap
        .is_dir()
        .then(|| crate::oracle::cambios::rangos_cambiados(&bootstrap, repo_bueno));
    let rotacion = defectos_a_rotar(
        &defectos,
        &niveles_de(puntaje_de(&base, dimension)),
        dimension,
    );
    let mut ronda = Ronda {
        semilla,
        dimension,
        rotacion: &rotacion,
        repo_bueno,
        tmp: tmp.path(),
        carpeta_mutacion: carpeta_mutacion.ruta(),
        carpeta_eficiencia: carpeta_eficiencia.ruta(),
        capas,
        camino,
        muertos: &muertos,
        cambios: cambios.as_ref(),
        inicial: cambios.as_ref().map(|_| bootstrap.as_path()),
        base: &base,
        evaluador,
        tope,
        target_base,
        digest_base,
        leer_digest,
        prefijo: format!(
            "calibra-{}-{}",
            std::process::id(),
            (ahora() * 1000.0) as u64
        ),
        compartidos,
        mutantes_base: &mutantes_base,
        plazo_mutantes,
        plazos_suites: plazos_de_base(duraciones_base),
        candidatos: Vec::new(),
        agotado: Vec::new(),
        curadas: identidades_de_equivalentes(equivalentes_de(tarea)),
        inestables: &inestables_casos,
        referencia_eficiencia,
        corridas: &corridas,
        sonda_pedida: pedida,
        motivo_sonda,
    };
    // Las elecciones de los casos se hacen antes de lanzar los hilos: así cada caso ya tiene su lista fija.
    let pre = preelegir(&ronda, n)?;
    ronda.candidatos = pre.candidatos;
    ronda.agotado = pre.agotado;
    // Con carpeta de Eficiencia, los casos van en serie. Compartirían su `target` entre hilos, y las corridas de
    // tiempo se solaparían. Por eso no se usan los hilos pedidos.
    let hilos = if carpeta_eficiencia.ruta().is_some() {
        1
    } else {
        hilos.max(1)
    };
    let (tx, rx) = mpsc::channel::<(usize, Result<Medido, ErrorOraculo>)>();
    // El coordinador suelta su envío cuando ya no lanza: si un hilo muere sin enviar, `recv` falla en vez de
    // esperar para siempre.
    let mut tx_abierto = Some(tx);
    let mut resultados: BTreeMap<usize, Medido> = BTreeMap::new();
    let mut error: Option<(usize, ErrorOraculo)> = None;
    let mut detencion = None;
    let mut siguiente = 0usize;
    let mut en_vuelo = 0usize;
    std::thread::scope(|s| -> Result<(), ErrorOraculo> {
        let ronda = &ronda;
        loop {
            while error.is_none() && siguiente < n && en_vuelo < hilos && detencion.is_none() {
                // Con el límite rechazado, no se lanza otro caso. Los que están en vuelo terminan.
                if let Some(d) = detencion_de_rechazo(tope) {
                    detencion = Some(d);
                    break;
                }
                let i = siguiente;
                siguiente += 1;
                en_vuelo += 1;
                let envio = tx_abierto
                    .clone()
                    .expect("hay canal mientras se lanzan casos");
                s.spawn(move || {
                    // Un error de un caso cuyo juez fue rechazado no es un error: el caso no se mide.
                    let resultado =
                        medir_caso(ronda, i).or_else(|error| match juez_rechazado(ronda.tope) {
                            Some(detencion) => Ok(Medido::detenido(0, detencion)),
                            None => Err(error),
                        });
                    let _ = envio.send((i, resultado));
                });
            }
            if siguiente == n || error.is_some() || detencion.is_some() {
                tx_abierto = None;
            }
            if en_vuelo == 0 {
                break;
            }
            let (i, resultado) = rx.recv().map_err(|_| {
                ErrorOraculo::Infra("un caso de calibración terminó sin resultado".into())
            })?;
            en_vuelo -= 1;
            match resultado {
                Ok(medido) => {
                    // Un reemplazo que no entró en el tope detiene los lanzamientos. Los casos en vuelo terminan.
                    if detencion.is_none() {
                        detencion = medido.detencion.clone();
                    }
                    resultados.insert(i, medido);
                }
                Err(e) => {
                    if error.as_ref().is_none_or(|(j, _)| i < *j) {
                        error = Some((i, e));
                    }
                }
            }
            // Un rechazo de cualquier caso detiene la medición, también si este caso terminó bien.
            if detencion.is_none() {
                detencion = detencion_de_rechazo(tope);
            }
        }
        Ok(())
    })?;
    if let Some((_, e)) = error {
        return Err(e);
    }
    let mut reemplazos = 0u32;
    let mut no_aplicables = Vec::new();
    let mut casos = Vec::with_capacity(resultados.len());
    for medido in resultados.into_values() {
        reemplazos += medido.reemplazos;
        match (medido.caso, medido.no_aplicable) {
            (Some(caso), _) => casos.push(caso),
            (None, Some(no)) => no_aplicables.push(no),
            // Un caso que el tope detuvo no es no aplicable: no se midió.
            (None, None) => {}
        }
    }
    // Los ítems inestables salen de los veredictos de los casos antes de detectar, puntuar y cubrir.
    // Los casos ya no los traen (se excluyeron al evaluarse). Esta pasada los quita si quedara alguno.
    for caso in &mut casos {
        inestables::sin_inestables(&mut caso.veredicto, dimension, &inestables, &pesos.todos);
    }
    // La detección se decide después de medir todos los casos, en orden de índice (Tarea 63, puntos 2 a 4).
    let ruidosos = finalizar_casos(&base, dimension, &defectos, &items, &muertos, &mut casos);
    if let Some(d) = detencion.as_mut() {
        d.casos = casos.len() as u32;
    }
    let incompleta = detencion.is_some();
    let fila = if incompleta && casos.is_empty() {
        None
    } else {
        Some(Fila {
            reemplazos,
            plazo_mutantes,
            duracion_contrato: duraciones_base.contrato,
            duracion_oculto: duraciones_base.oculto,
            ruidosos: ruidosos.into_iter().collect(),
            inestables: inestables.iter().cloned().collect(),
            causas_inestables: causas,
            extractos_base,
            juicios_base,
            eficiencia_base: juicios[0].eficiencia_auto.clone(),
            tarea_hash: Some(tarea_hash.clone()),
            sonda_lastre: sonda.clone(),
            ..fila_de(
                tarea,
                dimension,
                semilla,
                &casos,
                &items,
                no_aplicables.len() as u32,
                incompleta,
            )
        })
    };
    Ok(Medida {
        fila,
        detencion,
        casos,
        no_aplicables,
    })
}

/// Defectos medidos con identidad de inyección distinta. De cada identidad sale el caso de menor `indice`.
/// Un defecto sin inyección no tiene identidad que repetir: cuenta solo.
fn defectos_distintos(casos: &[Caso]) -> Vec<&Caso> {
    let mut defectos: Vec<&Caso> = casos.iter().filter(|c| c.es_defecto).collect();
    defectos.sort_by_key(|c| c.indice);
    let mut vistas = BTreeSet::new();
    defectos
        .into_iter()
        .filter(|c| match c.inyeccion.as_ref().map(Inyeccion::identidad) {
            Some(identidad) => vistas.insert(identidad),
            None => true,
        })
        .collect()
}

/// La fila de los casos medidos: sensibilidad, especificidad y exactitud por dimensión y por ítem.
/// Deja `tarea_hash` en `None`: quien la llama lo pone con el hash del `tarea.toml`.
fn fila_de(
    tarea: &Tarea,
    dimension: Dimension,
    semilla: u64,
    casos: &[Caso],
    items: &[&'static str],
    no_aplicables: u32,
    incompleta: bool,
) -> Fila {
    let defectos_medidos = casos.iter().filter(|c| c.es_defecto).count() as u32;
    let limpios = casos.len() as u32 - defectos_medidos;
    let limpios_sin_veredicto = casos
        .iter()
        .filter(|c| !c.es_defecto && c.sin_veredicto.is_some())
        .count() as u32;
    // La especificidad solo mira los limpios con veredicto. Un limpio sin veredicto no es un no detectado.
    let limpios_con_veredicto = casos
        .iter()
        .filter(|c| !c.es_defecto && c.sin_veredicto.is_none());
    let defectos_en_piso = casos.iter().filter(|c| c.es_defecto && c.piso).count() as u32;
    let omisiones: u32 = casos.iter().map(|c| c.omitidos.len() as u32).sum();
    // La sensibilidad cuenta inyecciones distintas con veredicto: un defecto repetido no suma dos veces, y uno
    // sin veredicto no es un no detectado. Los sin veredicto se cuentan aparte.
    let (defectos_unicos, sin_veredicto): (Vec<&Caso>, Vec<&Caso>) = defectos_distintos(casos)
        .into_iter()
        .partition(|c| c.sin_veredicto.is_none());
    let defectos_sin_veredicto = sin_veredicto.len() as u32;
    let inyecciones_distintas = defectos_unicos.len() as u32;
    let sensibilidad = proporcion(
        defectos_unicos.iter().filter(|c| c.detectado).count() as u32,
        inyecciones_distintas,
    );
    let especificidad = proporcion(
        limpios_con_veredicto
            .clone()
            .filter(|c| !c.detectado)
            .count() as u32,
        limpios_con_veredicto.count() as u32,
    );
    let mut items_medidos = BTreeMap::new();
    for item in items {
        let positivos: Vec<bool> = defectos_unicos
            .iter()
            .filter(|c| c.item_defecto == Some(*item))
            .filter_map(|c| c.detecta_en(item))
            .collect();
        let negativos: Vec<bool> = casos
            .iter()
            .filter(|c| !c.es_defecto && c.sin_veredicto.is_none())
            .filter_map(|c| c.detecta_en(item))
            .collect();
        let sens_item = proporcion(
            positivos.iter().filter(|d| **d).count() as u32,
            positivos.len() as u32,
        );
        let espec_item = proporcion(
            negativos.iter().filter(|d| !**d).count() as u32,
            negativos.len() as u32,
        );
        if let Some(exactitud) = exactitud_de(sens_item, espec_item) {
            items_medidos.insert(item.to_string(), exactitud);
        }
    }
    Fila {
        sonda_lastre: SondaLastre::default(),
        base_sin_veredicto: None,
        eficiencia_base: Vec::new(),
        tarea_hash: None,
        tarea: tarea.nombre.clone(),
        dimension,
        n: casos.len() as u32,
        defectos: defectos_medidos,
        limpios,
        limpios_sin_veredicto,
        no_aplicable: no_aplicables,
        defectos_en_piso,
        omisiones,
        semilla,
        ts: ahora(),
        sensibilidad,
        especificidad,
        exactitud_balanceada: exactitud_de(sensibilidad, especificidad),
        items: items_medidos,
        incompleta,
        no_aplica: None,
        inestable: None,
        reemplazos: 0,
        ruidosos: Vec::new(),
        casos_ruidosos: casos
            .iter()
            .filter(|c| !c.mutantes_cambiados.is_empty())
            .count() as u32,
        inestables: Vec::new(),
        huella: Some(huella_de(dimension)),
        extractos_base: Vec::new(),
        juicios_base: Vec::new(),
        causas_inestables: BTreeMap::new(),
        plazo_mutantes: None,
        duracion_contrato: None,
        duracion_oculto: None,
        repo_origen: None,
        inyecciones_distintas: Some(inyecciones_distintas),
        defectos_sin_veredicto,
        equivalentes_excluidos: cuantos_equivalentes(tarea),
    }
}

/// `oraculo calibrar`: resuelve la tarea y el repo bueno en `home`, calibra y agrega la fila a
/// `calibracion.json`. El repo sale de `repo_cli`, o de `[calibracion] repo` de `tarea.toml`. Sin tope.
pub fn calibrar_tarea(
    home: &Path,
    nombre: &str,
    dimension: &str,
    n: u32,
    semilla: u64,
    repo_cli: Option<&Path>,
    evaluador: &(dyn Fn(&Tarea, &Path, &OpcionesOraculo) -> Result<Veredicto, ErrorOraculo> + Sync),
) -> Result<Fila, ErrorOraculo> {
    calibrar_tarea_con(
        home, nombre, dimension, n, semilla, repo_cli, None, evaluador,
    )
    .map(|calibrada| calibrada.fila)
}

/// Tope de gasto de una calibración (decisión 48). Cada intento de juez se reserva con su cota: si el gasto
/// desde el inicio más la cota pasa `usd`, el intento no se envía y la calibración se detiene.
pub struct Presupuesto {
    /// Tope en USD. Debe ser finito y mayor que 0.
    pub usd: f64,
}

/// Elecciones de los jueces que un caso puede llamar. `None`: el juez no se arma y no llama.
#[derive(Debug, Clone, Copy, Default)]
pub struct JuecesCaso<'a> {
    /// Juez de diseño (Tarea 10): llama si las partes lo piden.
    pub diseno: Option<&'a Eleccion>,
    /// Juez de la configuración de Cargo (decisión 30): llama si las partes lo piden.
    pub config: Option<&'a Eleccion>,
}

/// Gasto de la calibración con tope: el `Gate` que registra su detención.
const CORRIDA_CALIBRACION: &str = "oraculo-calibracion";
/// Fase del `Gate` de tope de una calibración.
const FASE_TOPE_CALIBRACION: &str = "calibracion-tope";

/// Elecciones de juez que un caso llama: las que `partes` pide y `jueces` arma.
fn elecciones_de_jueces<'a>(jueces: &JuecesCaso<'a>, partes: &Partes) -> Vec<&'a Eleccion> {
    let mut elecciones = Vec::new();
    if partes.juez_diseno
        && let Some(eleccion) = jueces.diseno
    {
        elecciones.push(eleccion);
    }
    if partes.juez_config
        && let Some(eleccion) = jueces.config
    {
        elecciones.push(eleccion);
    }
    elecciones
}

/// Modelos de los jueces que `partes` pide y que no tienen precio en `cfg`.
pub fn modelos_sin_precio(cfg: &Config, jueces: &JuecesCaso, partes: &Partes) -> Vec<String> {
    elecciones_de_jueces(jueces, partes)
        .into_iter()
        .filter(|eleccion| {
            eleccion
                .modelo
                .as_deref()
                .is_none_or(|modelo| !cfg.precios.contains_key(modelo))
        })
        .map(|eleccion| {
            eleccion
                .modelo
                .clone()
                .unwrap_or_else(|| "(sin modelo)".into())
        })
        .collect()
}

/// Un modelo de juez sin precio es error de configuración: sin precio no hay cota de cada intento, y el
/// límite no puede contar el gasto. La calibración con tope no arranca. Sale con 2.
fn validar_precios_de_jueces(
    cfg: &Config,
    jueces: &JuecesCaso,
    partes: &Partes,
) -> Result<(), ErrorOraculo> {
    let sin_precio = modelos_sin_precio(cfg, jueces, partes);
    if sin_precio.is_empty() {
        return Ok(());
    }
    Err(ErrorOraculo::Eleccion(format!(
        "sin precio en root.toml para {}: no se puede estimar el costo de un intento y la calibración con --tope-usd no arranca. Agregá [precios.<modelo>]",
        sin_precio.join(", ")
    )))
}

/// Valida los precios de los jueces que `partes` pide, con el `root.toml` de `home`. Sin jueces, no lee nada.
fn validar_precios_de_home(home: &Path, partes: &Partes) -> Result<(), ErrorOraculo> {
    if !partes.juez_diseno && !partes.juez_config {
        return Ok(());
    }
    let cfg = Config::cargar(&home.join("root.toml"))
        .map_err(|e| ErrorOraculo::Configuracion(e.codigo_de_salida(), e.to_string()))?;
    let mut avisos = Vec::new();
    let diseno = partes
        .juez_diseno
        .then(|| super::juez_diseno_de_produccion(home, &mut avisos))
        .flatten();
    let config = partes
        .juez_config
        .then(|| super::juez_config_de_produccion(home, &cfg, &mut avisos))
        .flatten();
    let jueces = JuecesCaso {
        diseno: diseno.as_ref().map(|juez| &juez.eleccion),
        config: config.as_ref().map(|juez| &juez.eleccion),
    };
    validar_precios_de_jueces(&cfg, &jueces, partes)
}

/// `oraculo calibrar` con tope opcional (decisión 48): como `calibrar_tarea`, con las dependencias
/// inyectables. Con `presupuesto`, cada intento de juez se reserva con su cota: si el gasto más la cota no
/// entra en el tope, el intento no se envía. Si no entra, registra un `Gate` `calibracion-tope`, agrega la fila de los casos hechos
/// marcada `incompleta` (si hubo alguno) y sale con código 3. `evaluador` es `Sync` (Tarea 48, parte 2): los
/// casos corren de a `CASOS_EN_PARALELO` hilos.
#[allow(clippy::too_many_arguments)]
pub fn calibrar_tarea_con(
    home: &Path,
    nombre: &str,
    dimension: &str,
    n: u32,
    semilla: u64,
    repo_cli: Option<&Path>,
    presupuesto: Option<&Presupuesto>,
    evaluador: &(dyn Fn(&Tarea, &Path, &OpcionesOraculo) -> Result<Veredicto, ErrorOraculo> + Sync),
) -> Result<Calibrada, ErrorOraculo> {
    calibrar_tarea_con_lector(
        home,
        nombre,
        dimension,
        n,
        semilla,
        repo_cli,
        presupuesto,
        evaluador,
        &target::digest_de_imagen,
    )
}

/// Como `calibrar_tarea_con`, con el lector de digest inyectado. `leer_digest` recibe el nombre de la imagen
/// de la tarea. Los tests lo pasan falso para no llamar a podman.
#[allow(clippy::too_many_arguments)]
pub fn calibrar_tarea_con_lector(
    home: &Path,
    nombre: &str,
    dimension: &str,
    n: u32,
    semilla: u64,
    repo_cli: Option<&Path>,
    presupuesto: Option<&Presupuesto>,
    evaluador: &(dyn Fn(&Tarea, &Path, &OpcionesOraculo) -> Result<Veredicto, ErrorOraculo> + Sync),
    leer_digest: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Result<Calibrada, ErrorOraculo> {
    let dim = Dimension::desde_clave(dimension)
        .ok_or_else(|| ErrorOraculo::Uso(format!("dimensión desconocida: {dimension}")))?;
    let tarea = super::tarea::cargar_en(home, nombre)?;
    let tarea_hash = hash_de_tarea(&tarea)?;
    // Eficiencia sin `[eficiencia]` que la evaluación no mide: la fila lleva el motivo. Ni la base ni los
    // casos corren. El criterio espeja `puntaje_de_eficiencia`.
    if dim == Dimension::Eficiencia
        && let Some(motivo) = motivo_eficiencia_no_aplica(&tarea)
    {
        let fila = fila_no_aplica(&tarea, &tarea_hash, dim, semilla, motivo);
        agregar(home, &fila)?;
        return Ok(Calibrada {
            fila,
            casos: None,
            avisos: Vec::new(),
        });
    }
    // Pruebas con `con_tests/` en la tarea usa esa carpeta, aunque venga `--repo`. La fila guarda el origen.
    let (repo, repo_origen) = match carpeta_con_tests(&tarea, dim) {
        Some(carpeta) => (carpeta, Some(CON_TESTS.to_string())),
        None => (repo_de(&tarea, repo_cli)?, None),
    };
    // Con `--repo` y `con_tests/`, el repo de `--repo` no se usa: la salida avisa.
    let mut avisos = Vec::new();
    if repo_cli.is_some() && repo_origen.is_some() {
        avisos.push(AVISO_CON_TESTS_EN_VEZ_DE_REPO.to_string());
    }
    // Entrega sin `[entrega]` y sin Dockerfile que elegir: no hay nada que instalar ni levantar. Mismo
    // `containerfile` que usa la evaluación real.
    let sin_entrega = dim == Dimension::Entrega && tarea.entrega.is_none();
    if sin_entrega
        && matches!(
            super::entrega::elegir_dockerfile(&repo, tarea.containerfile.as_deref()),
            super::entrega::Eleccion::SinDockerfile
        )
    {
        let fila = fila_no_aplica(&tarea, &tarea_hash, dim, semilla, MOTIVO_NO_APLICA_ENTREGA);
        agregar(home, &fila)?;
        return Ok(Calibrada {
            fila,
            casos: None,
            avisos: Vec::new(),
        });
    }
    // La base y cada caso corren las mismas partes: solo la dimensión calibrada se mide.
    let rubricas = super::rubrica::cargar_embebidas()
        .map_err(|e| ErrorOraculo::Infra(format!("rúbricas embebidas: {e}")))?;
    let partes = partes_de(dim, &rubricas, &tarea);
    // Una calibración no escribe historial: cada caso es una versión distinta y se evalúa una vez.
    let opciones = OpcionesOraculo {
        partes: Some(partes),
        historial: false,
        ..OpcionesOraculo::default()
    };
    // La base graba las salidas de sus sondas en `memo`; los casos no graban. Un caso con defecto reusa de
    // `memo` lo que `reuso_de` dice (la mutación, en las dimensiones que no la cambian).
    let memo = std::sync::Arc::new(super::memo::MemoSondas::nuevo());
    let evaluar_caso = |ruta: &Path, tipo: TipoCaso, target: Target| {
        let opciones_de_caso = OpcionesOraculo {
            memo: (tipo == TipoCaso::Base).then(|| memo.clone()),
            reuso: reuso_de(tipo, &memo),
            target,
            ..opciones.clone()
        };
        evaluador(&tarea, ruta, &opciones_de_caso)
    };
    // El límite se fija antes de la base: su gasto se cuenta desde `inicio`. Un modelo sin precio no deja
    // arrancar: sin precio no hay cota, y el límite no puede contar el gasto.
    let inicio = ahora();
    let tope = match presupuesto {
        Some(p) => {
            if !p.usd.is_finite() || p.usd <= 0.0 {
                return Err(ErrorOraculo::Uso(format!(
                    "el tope debe ser un número finito mayor que 0, no {}",
                    p.usd
                )));
            }
            validar_precios_de_home(home, &partes)?;
            Some(Tope {
                limite: LimiteCalibracion::nuevo(p.usd, inicio),
            })
        }
        None => None,
    };
    // Los limpios de Estructura, Arquitectura y Diseño son la misma copia: sus veredictos se comparten entre las tres.
    let compartidos = regla::es_con_juez(dim)
        .then(|| {
            let modelo = compartidos::modelo_del_juez_diseno(home);
            Compartidos::nuevo(home, &tarea, &repo, &modelo, semilla)
        })
        .transpose()?;
    let mut medida = calibrar_medida(
        &tarea,
        dim,
        n as usize,
        semilla,
        &repo,
        &evaluar_caso,
        tope.as_ref(),
        &|| memo.mutantes_muertos(&tarea),
        &|| leer_digest(&tarea.imagen),
        compartidos.as_ref(),
        Some(home),
    )?;
    // Un error de la sonda de lastre avisa aquí. El veredicto de la base no se guarda, así que el aviso sale de la fila.
    if let Some(motivo) = medida
        .fila
        .as_ref()
        .and_then(|f| f.sonda_lastre.motivo.clone())
        && !avisos.contains(&motivo)
    {
        avisos.push(motivo);
    }
    if let Some(fila) = medida.fila.as_mut() {
        fila.repo_origen = repo_origen;
    }
    // Los casos se escriben antes de `agregar`, también si el tope detuvo la calibración.
    let casos = match &medida.fila {
        Some(fila) => escribir_casos(
            home,
            &tarea.nombre,
            dim,
            fila,
            &medida.casos,
            &medida.no_aplicables,
        )?,
        None => None,
    };
    if let Some(detencion) = medida.detencion {
        let gate = gate_de_tope(&tarea.nombre, dim, &detencion);
        observe::registrar_en(&observe::ruta_eventos_en(home), &gate)
            .map_err(|e| ErrorOraculo::Infra(format!("registrar el Gate de calibración: {e}")))?;
        if let Some(fila) = &medida.fila {
            agregar(home, fila)?;
        }
        let archivo =
            casos.map_or_else(|| "ninguno".to_string(), |ruta| ruta.display().to_string());
        return Err(ErrorOraculo::Tope(format!(
            "calibración de {}/{} detenida por el tope de {:.2} USD: gasto de API {:.2} USD y el intento siguiente cuesta como máximo {:.2} USD (cota). Casos medidos: {}. Archivo de casos: {}.",
            tarea.nombre,
            dim.clave(),
            detencion.tope_usd,
            detencion.gasto_usd,
            detencion.peor_caso_usd,
            detencion.casos,
            archivo
        )));
    }
    let fila = medida
        .fila
        .ok_or_else(|| ErrorOraculo::Infra("la calibración no dejó ninguna fila".into()))?;
    agregar(home, &fila)?;
    Ok(Calibrada {
        fila,
        casos,
        avisos,
    })
}

/// Motivo de no aplicar Eficiencia, o `None` si la evaluación la mide. Espeja `puntaje_de_eficiencia`: con
/// `[eficiencia]` siempre mide. Sin `[eficiencia]`, mide solo Rust con `bootstrap/` como estado inicial.
fn motivo_eficiencia_no_aplica(tarea: &Tarea) -> Option<&'static str> {
    if tarea.eficiencia.is_some() {
        return None;
    }
    if tarea.lenguaje != "rust" {
        return Some(super::perfiles::herramientas::MOTIVO_SIN_EFICIENCIA);
    }
    if !tarea.dir.join("bootstrap").is_dir() {
        return Some(super::perfiles::herramientas::MOTIVO_SIN_ESTADO_INICIAL);
    }
    None
}

/// Motivo de la fila de Entrega en una tarea sin `[entrega]` y con un repo sin Dockerfile.
const MOTIVO_NO_APLICA_ENTREGA: &str =
    "no aplica: la tarea no define [entrega] y el repo no tiene Dockerfile";

/// Fila de una dimensión que la tarea no aplica: sin casos ni métricas, con `motivo` en `no_aplica`.
fn fila_no_aplica(
    tarea: &Tarea,
    tarea_hash: &str,
    dimension: Dimension,
    semilla: u64,
    motivo: &str,
) -> Fila {
    Fila {
        sonda_lastre: SondaLastre::default(),
        base_sin_veredicto: None,
        eficiencia_base: Vec::new(),
        tarea_hash: Some(tarea_hash.into()),
        tarea: tarea.nombre.clone(),
        dimension,
        n: 0,
        defectos: 0,
        limpios: 0,
        limpios_sin_veredicto: 0,
        no_aplicable: 0,
        defectos_en_piso: 0,
        omisiones: 0,
        semilla,
        ts: ahora(),
        sensibilidad: None,
        especificidad: None,
        exactitud_balanceada: None,
        items: BTreeMap::new(),
        incompleta: false,
        no_aplica: Some(motivo.into()),
        inestable: None,
        reemplazos: 0,
        ruidosos: Vec::new(),
        casos_ruidosos: 0,
        inestables: Vec::new(),
        huella: Some(huella_de(dimension)),
        extractos_base: Vec::new(),
        juicios_base: Vec::new(),
        causas_inestables: BTreeMap::new(),
        plazo_mutantes: None,
        duracion_contrato: None,
        duracion_oculto: None,
        repo_origen: None,
        inyecciones_distintas: Some(0),
        defectos_sin_veredicto: 0,
        equivalentes_excluidos: cuantos_equivalentes(tarea),
    }
}

/// `Gate` de una calibración detenida por su tope: tarea, dimensión, tope, gasto, peor caso y casos hechos.
fn gate_de_tope(tarea: &str, dimension: Dimension, detencion: &Detencion) -> Evento {
    let extra = Map::from_iter([
        ("tarea".to_string(), json!(tarea)),
        ("dimension".to_string(), json!(dimension.clave())),
        ("tope_usd".to_string(), json!(detencion.tope_usd)),
        ("gasto_usd".to_string(), json!(detencion.gasto_usd)),
        ("peor_caso_usd".to_string(), json!(detencion.peor_caso_usd)),
        ("casos_hechos".to_string(), json!(detencion.casos)),
    ]);
    observe::evento_gate(CORRIDA_CALIBRACION, FASE_TOPE_CALIBRACION, extra)
}

/// Carpeta del repo bueno de Pruebas: `con_tests/` dentro de la carpeta de la tarea. Solo si existe.
/// Gana a `--repo` y a `[calibracion] repo`. Las demás dimensiones no la miran.
fn carpeta_con_tests(tarea: &Tarea, dimension: Dimension) -> Option<PathBuf> {
    if dimension != Dimension::Pruebas {
        return None;
    }
    let carpeta = tarea.dir.join(CON_TESTS);
    carpeta.is_dir().then_some(carpeta)
}

/// Nombre de la carpeta con tests de Pruebas. Es también el origen que guarda la fila.
const CON_TESTS: &str = "con_tests";

/// Aviso cuando `con_tests/` gana a `--repo` en una calibración de Pruebas.
const AVISO_CON_TESTS_EN_VEZ_DE_REPO: &str = "se usó con_tests/ en vez de --repo";

/// El repo bueno: `--repo`, o `[calibracion] repo` de la tarea (relativo a su carpeta). Debe existir.
fn repo_de(tarea: &Tarea, repo_cli: Option<&Path>) -> Result<PathBuf, ErrorOraculo> {
    let repo = match repo_cli {
        Some(ruta) => ruta.to_path_buf(),
        None => match tarea.calibracion.as_ref().and_then(|c| c.repo.as_deref()) {
            // `join` con una ruta absoluta devuelve esa ruta.
            Some(ruta) => tarea.dir.join(ruta),
            None => {
                return Err(ErrorOraculo::Uso(
                    "oraculo calibrar necesita --repo o [calibracion] repo en tarea.toml".into(),
                ));
            }
        },
    };
    if !repo.is_dir() {
        return Err(ErrorOraculo::Uso(format!(
            "el repo bueno no existe: {}",
            repo.display()
        )));
    }
    Ok(repo)
}

/// Agrega `fila` a `home/calibracion.json` bajo cerrojo. No reescribe las filas anteriores: relee el
/// archivo, agrega la fila y lo reemplaza con una escritura atómica.
pub fn agregar(home: &Path, fila: &Fila) -> Result<(), ErrorOraculo> {
    fs::create_dir_all(home).map_err(|e| super::infra("crear ROOT_HOME", e))?;
    let candado = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(home.join(CANDADO))
        .map_err(|e| super::infra("abrir el cerrojo de calibración", e))?;
    fs4::FileExt::lock(&candado).map_err(|e| super::infra("tomar el cerrojo de calibración", e))?;
    let mut calibracion = Calibraciones::cargar(home)?;
    calibracion.filas.push(fila.clone());
    let texto = serde_json::to_string_pretty(&calibracion)
        .map_err(|e| ErrorOraculo::Infra(format!("serializar calibracion.json: {e}")))?;
    let temporal = home.join(format!("{ARCHIVO}.tmp"));
    fs::write(&temporal, format!("{texto}\n"))
        .map_err(|e| super::infra("escribir calibracion.json", e))?;
    fs::rename(&temporal, home.join(ARCHIVO))
        .map_err(|e| super::infra("reemplazar calibracion.json", e))?;
    Ok(())
}

/// Reserva el primer nombre libre `<base>.casos.jsonl`, `<base>-2.casos.jsonl`, ... en `dir`. Crea el archivo
/// vacío con `create_new`: dos calibraciones no pueden elegir el mismo nombre.
fn reservar_destino(dir: &Path, base: &str) -> io::Result<(PathBuf, fs::File)> {
    let mut n = 1u32;
    loop {
        let nombre = if n == 1 {
            format!("{base}.casos.jsonl")
        } else {
            format!("{base}-{n}.casos.jsonl")
        };
        let ruta = dir.join(nombre);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&ruta)
        {
            Ok(archivo) => return Ok((ruta, archivo)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Un caso medido: si era un defecto (y cuál ítem apuntaba), si la dimensión lo detectó y, por ítem,
/// si cada ítem bajó (`None` si la base no mide ese ítem).
struct Caso {
    /// Índice `i` del bucle de la calibración.
    indice: u32,
    /// El defecto aplicado, completo (archivo y línea). `None` en un caso limpio.
    inyeccion: Option<Inyeccion>,
    /// El veredicto de la copia medida. `finalizar_casos` lo compara con la base.
    veredicto: Veredicto,
    es_defecto: bool,
    item_defecto: Option<&'static str>,
    detectado: bool,
    /// Motivo por el que la dimensión calibrada quedó sin veredicto en este caso.
    sin_veredicto: Option<String>,
    items: BTreeMap<&'static str, Option<bool>>,
    /// Inyecciones inválidas reemplazadas antes de este caso.
    reemplazos: u32,
    /// Si el caso compiló sobre el `target` de la base.
    target_reusado: bool,
    /// Si el limpio salió del caché `Compartidos`, sin evaluarse. Siempre `false` en un caso con defecto.
    limpio_reusado: bool,
    /// Por qué `detectado` es true. `None` si no detectó.
    motivo: Option<String>,
    /// Nivel de cada ítem de la dimensión calibrada en la base.
    niveles_base: BTreeMap<String, u8>,
    /// Nivel de cada ítem de la dimensión calibrada en este caso.
    niveles: BTreeMap<String, u8>,
    /// El ítem del defecto ya estaba en piso en la base. Ver `en_piso`.
    piso: bool,
    /// Ítems estables de la base que el juez dejó sin nivel en este caso. Ver `omitidos_de`.
    omitidos: Vec<String>,
    /// Valor de la dimensión calibrada en la base. `None` si la base no tiene puntaje de la dimensión.
    valor_base: Option<f32>,
    /// Valor de la dimensión calibrada en este caso. `None` si el caso no tiene puntaje de la dimensión.
    valor: Option<f32>,
    /// Extractos que leyó el juez en este caso. Vacío mientras el veredicto no los lleve.
    extractos: Vec<ExtractoGuardado>,
    /// Estado de cada mutante de la muestra de este caso. Vacío si el caso no midió mutación.
    mutantes: Vec<MutanteEstado>,
    /// Mutantes cuyo estado cambió frente a la base y no lo explica el defecto, sin el mutante elegido. Vacío en un caso reusado.
    mutantes_cambiados: Vec<String>,
    /// Cambios de muerto a vivo explicados por los tests que el defecto apagó. Vacío en un caso reusado.
    mutantes_explicados: Vec<String>,
    /// `-F` de cargo-mutants que midió el caso. Vacío si el caso no midió mutación.
    filtro: String,
    /// Dónde cayó el lastre (`sonda` o `nombre`). `None` si no es un caso de lastre medido.
    lugar_por: Option<&'static str>,
}

impl Caso {
    /// Un caso medido con su veredicto. Lo derivado (`detectado`, `motivo`, niveles, `items`) lo calcula
    /// `finalizar_casos` sobre todos los casos. Aquí queda en su valor neutro.
    fn nuevo(indice: u32, inyeccion: Option<Inyeccion>, veredicto: Veredicto) -> Caso {
        let extractos = veredicto.extractos.clone();
        Caso {
            indice,
            es_defecto: inyeccion.is_some(),
            item_defecto: inyeccion.as_ref().map(|i| i.defecto.item()),
            inyeccion,
            veredicto,
            detectado: false,
            motivo: None,
            sin_veredicto: None,
            items: BTreeMap::new(),
            niveles_base: BTreeMap::new(),
            niveles: BTreeMap::new(),
            valor_base: None,
            valor: None,
            extractos,
            reemplazos: 0,
            target_reusado: false,
            limpio_reusado: false,
            piso: false,
            omitidos: Vec::new(),
            mutantes: Vec::new(),
            mutantes_cambiados: Vec::new(),
            mutantes_explicados: Vec::new(),
            filtro: String::new(),
            lugar_por: None,
        }
    }

    fn detecta_en(&self, item: &str) -> Option<bool> {
        self.items.get(item).copied().flatten()
    }
}

impl CasoGuardado {
    fn de(caso: &Caso) -> CasoGuardado {
        CasoGuardado {
            caso: caso.indice,
            defecto: caso.inyeccion.as_ref().map(|i| nombre_defecto(i.defecto)),
            item: caso.item_defecto.map(str::to_string),
            archivo: caso.inyeccion.as_ref().map(|i| i.archivo.clone()),
            linea: caso.inyeccion.as_ref().map(|i| i.linea),
            es_defecto: caso.es_defecto,
            detectado: caso.detectado,
            sin_veredicto: caso.sin_veredicto.clone(),
            reemplazos: caso.reemplazos,
            // Ningún mecanismo repite casos hoy: el campo queda en `false` hasta que alguno lo haga.
            repetido_por_entorno: false,
            target_reusado: Some(caso.target_reusado),
            limpio_reusado: caso.limpio_reusado,
            motivo: caso.motivo.clone(),
            niveles_base: caso.niveles_base.clone(),
            niveles: caso.niveles.clone(),
            valor_base: caso.valor_base,
            valor: caso.valor,
            extractos: caso.extractos.clone(),
            eficiencia: caso.veredicto.eficiencia_auto.clone(),
            carga_ajena: caso.veredicto.carga_ajena,
            no_aplicable: None,
            piso: caso.piso,
            omitidos: caso.omitidos.clone(),
            mutante: caso.inyeccion.as_ref().and_then(|i| i.mutante.clone()),
            tests_apagados: caso
                .inyeccion
                .as_ref()
                .map(|i| i.tests_apagados.clone())
                .unwrap_or_default(),
            en_cambio: caso.inyeccion.as_ref().is_some_and(|i| i.en_cambio),
            operador: caso.inyeccion.as_ref().and_then(|i| i.operador.clone()),
            mutantes: caso.mutantes.clone(),
            mutantes_cambiados: caso.mutantes_cambiados.clone(),
            mutantes_explicados: caso.mutantes_explicados.clone(),
            ruidoso: !caso.mutantes_cambiados.is_empty(),
            filtro: caso.filtro.clone(),
            lugar_por: caso.lugar_por.map(str::to_string),
        }
    }

    /// Renglón de un caso con defecto que no se pudo aplicar: no mide, solo dice por qué.
    fn de_no_aplicable(no: &NoAplicable) -> CasoGuardado {
        CasoGuardado {
            lugar_por: None,
            caso: no.indice,
            defecto: Some(nombre_defecto(no.defecto)),
            item: Some(no.defecto.item().to_string()),
            archivo: None,
            linea: None,
            es_defecto: true,
            detectado: false,
            sin_veredicto: None,
            reemplazos: 0,
            repetido_por_entorno: false,
            target_reusado: None,
            limpio_reusado: false,
            motivo: None,
            niveles_base: BTreeMap::new(),
            niveles: BTreeMap::new(),
            valor_base: None,
            valor: None,
            extractos: Vec::new(),
            eficiencia: Vec::new(),
            carga_ajena: None,
            no_aplicable: Some(no.motivo.clone()),
            piso: false,
            omitidos: Vec::new(),
            mutante: None,
            tests_apagados: Vec::new(),
            en_cambio: false,
            operador: None,
            mutantes: Vec::new(),
            mutantes_cambiados: Vec::new(),
            mutantes_explicados: Vec::new(),
            ruidoso: false,
            filtro: String::new(),
        }
    }
}

/// Nombre en snake_case de un defecto, a partir de su `{:?}`: `SecretoEnCodigo` da `secreto_en_codigo`.
fn nombre_defecto(defecto: Defecto) -> String {
    let mut nombre = String::new();
    for (i, c) in format!("{defecto:?}").chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                nombre.push('_');
            }
            nombre.extend(c.to_lowercase());
        } else {
            nombre.push(c);
        }
    }
    nombre
}

/// Motivo por el que `dimension` quedó sin veredicto en `veredicto`. Sin puntaje de la dimensión, un motivo fijo.
fn motivo_sin_veredicto(veredicto: &Veredicto, dimension: Dimension) -> Option<String> {
    match puntaje_de(veredicto, dimension) {
        Some(puntaje) => puntaje.sin_veredicto.clone(),
        None => Some("sin puntaje de la dimensión".into()),
    }
}

/// Reemplazos máximos por caso con defecto. El primer candidato no cuenta: un caso prueba hasta
/// `MAX_REEMPLAZOS + 1` inyecciones. Si todas rompen la construcción, el caso es no aplicable.
pub const MAX_REEMPLAZOS: u32 = 5;

/// Motivo de un caso no aplicable: la inyección no dio ningún candidato.
const MOTIVO_SIN_CANDIDATO: &str = "sin candidato para inyectar";

/// Motivo de un defecto de línea o de módulo sin lugar dentro del cambio de `bootstrap/`.
const MOTIVO_FUERA_DEL_CAMBIO: &str = "ningún lugar del cambio admite este defecto";

/// Motivo de un `LastreDeMemoria` con estado inicial: la sonda no encontró función que corran los tests comunes.
const MOTIVO_LASTRE_SIN_LUGAR: &str =
    "la sonda no encontró ninguna función que corran los tests comunes";

/// Motivo de un caso de lastre cuando la sonda se pidió y no dio funciones (Tarea 143).
const MOTIVO_SONDA_SIN_FUNCIONES: &str = "la sonda de lastre no dio funciones";
/// Motivo de un caso de lastre cuando la sonda se pidió y no dejó resultado: no corrió (Tarea 143).
const MOTIVO_SONDA_NO_CORRIO: &str = "la sonda no corrió";

/// Motivo de los casos de lastre cuando la sonda pedida no dio funciones (Tarea 143). `None` si dio funciones.
/// Con error, el motivo del error va detrás de `MOTIVO_SONDA_SIN_FUNCIONES`.
fn motivo_sin_funciones_de_la_sonda(
    resultado: &Option<Result<BTreeSet<sonda_lastre::FuncionMarcada>, String>>,
) -> Option<String> {
    match resultado {
        Some(Ok(funciones)) if !funciones.is_empty() => None,
        Some(Ok(_)) => Some(MOTIVO_SONDA_SIN_FUNCIONES.to_string()),
        Some(Err(motivo)) => Some(format!("{MOTIVO_SONDA_SIN_FUNCIONES}: {motivo}")),
        None => Some(MOTIVO_SONDA_NO_CORRIO.to_string()),
    }
}

/// Dónde cayó el lastre de un caso con `defecto` (Tarea 143). Con la sonda pedida, cae en una función que la
/// sonda vio correr: `sonda`. Los demás casos no tienen lugar. Las filas viejas pueden traer `nombre`.
fn lugar_por_de(defecto: Defecto, sonda_pedida: bool) -> Option<&'static str> {
    match defecto {
        Defecto::LastreDeMemoria if sonda_pedida => Some("sonda"),
        _ => None,
    }
}

/// Motivo de un `ModuloBorrado` con estado inicial: borrar un módulo rompe el build y da una detección segura.
const MOTIVO_MODULO_CON_INICIAL: &str =
    "con estado inicial, borrar un módulo rompe el build y da una detección segura";

/// Motivo de un `AssertBorrado` no aplicable: la base no dejó mutantes muertos.
const MOTIVO_SIN_MUERTOS: &str = "la base no dio mutantes muertos";

/// Motivo de un `AssertBorrado` no aplicable: hay mutantes muertos, pero ninguno tiene un test fallido ubicable.
const MOTIVO_SIN_TEST_DE_MUERTO: &str = "ningún mutante muerto tiene tests fallidos ubicables";

/// Motivo de un caso sin inyección. `AssertBorrado` separa si la base no dio muertos de si ninguno tiene test.
/// Con `con_rangos`, `ModuloBorrado` dice que con estado inicial no aplica. `ComportamientoRoto` y `CuerpoVaciado`
/// dicen que ningún lugar del cambio los admite. `LastreDeMemoria` con `con_rangos` dice que la sonda no
/// encontró función que corran los tests comunes. Los demás defectos usan el motivo común.
fn motivo_sin_inyeccion(defecto: Defecto, sin_muertos: bool, con_rangos: bool) -> &'static str {
    match (defecto, sin_muertos) {
        (Defecto::AssertBorrado, true) => MOTIVO_SIN_MUERTOS,
        (Defecto::AssertBorrado, false) => MOTIVO_SIN_TEST_DE_MUERTO,
        (Defecto::ModuloBorrado, _) if con_rangos => MOTIVO_MODULO_CON_INICIAL,
        (Defecto::ComportamientoRoto | Defecto::CuerpoVaciado, _) if con_rangos => {
            MOTIVO_FUERA_DEL_CAMBIO
        }
        (Defecto::LastreDeMemoria, _) if con_rangos => MOTIVO_LASTRE_SIN_LUGAR,
        _ => MOTIVO_SIN_CANDIDATO,
    }
}

/// Motivo de un caso no aplicable: no quedan candidatos distintos. Ni la principal ni las reservas sirven.
const MOTIVO_DISTINTOS_AGOTADOS: &str = "no aplica: candidatos distintos agotados";

/// Marcadores de construcción fallida. Un veredicto con uno de ellos no mide su dimensión: el
/// texto es el de `perfiles/herramientas.rs` (sonda de clippy) y `mutacion.rs` (sonda de mutación).
const MOTIVOS_DE_CONSTRUCCION: [&str; 2] = ["no compila", "fallan sin mutaciones"];

/// Si el defecto rompe la construcción: `dimension` queda sin veredicto, o con ítems faltantes, por un
/// motivo de construcción fallida que la base no tiene. En Completitud y Funciona también cuenta un
/// `no_compila` que la base no tiene: un build roto da 0 con veredicto y no trae marcador en el puntaje.
/// Un corte de la descarga no cuenta: lo causa la descarga, no el código inyectado.
fn rompe_la_compilacion(base: &Veredicto, veredicto: &Veredicto, dimension: Dimension) -> bool {
    let sin_build =
        veredicto.no_compila && !base.no_compila && corte_del_veredicto(veredicto).is_none();
    if matches!(dimension, Dimension::Completitud | Dimension::Funciona) && sin_build {
        return true;
    }
    let en_base = motivos_de_construccion(base, dimension);
    motivos_de_construccion(veredicto, dimension)
        .iter()
        .any(|motivo| !en_base.contains(motivo))
}

/// Los marcadores de construcción fallida de `dimension` en `veredicto`: el de `sin_veredicto` y los de
/// `faltantes`. Se comparan marcadores, no textos: el error de rustc cambia de copia a copia.
fn motivos_de_construccion(veredicto: &Veredicto, dimension: Dimension) -> BTreeSet<&'static str> {
    let Some(puntaje) = puntaje_de(veredicto, dimension) else {
        return BTreeSet::new();
    };
    let textos = puntaje
        .sin_veredicto
        .iter()
        .map(String::as_str)
        .chain(puntaje.faltantes.iter().map(|f| f.motivo.as_str()));
    textos
        .flat_map(|texto| {
            MOTIVOS_DE_CONSTRUCCION
                .into_iter()
                .filter(move |marcador| texto.contains(*marcador))
        })
        .collect()
}

/// Escribe los casos medidos y los no aplicables en `home/calibracion/<tarea>-<dimension>-<ts>.casos.jsonl`: un
/// renglón JSON por caso, en orden de índice. Escritura atómica: un temporal junto al destino y un `rename`. Sin
/// renglones, no escribe y da `None`.
fn escribir_casos(
    home: &Path,
    tarea: &str,
    dimension: Dimension,
    fila: &Fila,
    casos: &[Caso],
    no_aplicables: &[NoAplicable],
) -> Result<Option<PathBuf>, ErrorOraculo> {
    let mut renglones: Vec<(u32, CasoGuardado)> = casos
        .iter()
        .map(|c| (c.indice, CasoGuardado::de(c)))
        .chain(
            no_aplicables
                .iter()
                .map(|n| (n.indice, CasoGuardado::de_no_aplicable(n))),
        )
        .collect();
    if renglones.is_empty() {
        return Ok(None);
    }
    renglones.sort_by_key(|(indice, _)| *indice);
    let carpeta = home.join(CARPETA_CASOS);
    fs::create_dir_all(&carpeta).map_err(|e| super::infra("crear la carpeta de casos", e))?;
    let base = format!("{tarea}-{}-{}", dimension.clave(), fila.ts as u64);
    let (destino, _) = reservar_destino(&carpeta, &base)
        .map_err(|e| super::infra("reservar el archivo de casos", e))?;
    let mut texto = String::new();
    for (_, guardado) in &renglones {
        let renglon = serde_json::to_string(guardado)
            .map_err(|e| ErrorOraculo::Infra(format!("serializar un caso: {e}")))?;
        texto.push_str(&renglon);
        texto.push('\n');
    }
    let temporal = PathBuf::from(format!("{}.tmp", destino.display()));
    if let Err(e) = fs::write(&temporal, texto).and_then(|()| fs::rename(&temporal, &destino)) {
        // Limpieza dentro de la carpeta de casos: el temporal y la reserva vacía.
        let _ = borrado::borrar_archivo_dentro(&carpeta, &temporal);
        let _ = borrado::borrar_archivo_dentro(&carpeta, &destino);
        return Err(super::infra("escribir los casos", e));
    }
    Ok(Some(destino))
}

/// Ítem y lugar con que `regla::detecta_con_juez` evalúa cada caso, en el orden de `casos`. Un defecto usa los
/// suyos. Un limpio `i` usa los del defecto `i-1`, que es el que le tocaba medir: el ítem sale de `rotacion`, con
/// `defecto_de`, así vale aunque ese defecto no esté en `casos`. El lugar sale de `casos`, y es
/// `None` si el defecto no se midió.
fn item_y_lugar_de(
    rotacion: &[Defecto],
    casos: &[Caso],
) -> Vec<(Option<&'static str>, Option<regla::Lugar>)> {
    let lugar_de = |i: &Inyeccion| regla::Lugar {
        archivo: i.archivo.clone(),
        linea: i.linea,
    };
    let por_indice: BTreeMap<u32, &Caso> = casos.iter().map(|c| (c.indice, c)).collect();
    casos
        .iter()
        .map(|caso| {
            if caso.es_defecto {
                return (caso.item_defecto, caso.inyeccion.as_ref().map(lugar_de));
            }
            // Los limpios son impares: el defecto `i-1` es el que `defecto_de` da a `i-1`.
            let anterior = caso.indice.saturating_sub(1);
            let item =
                (!rotacion.is_empty()).then(|| defecto_de(rotacion, anterior as usize).item());
            let lugar = por_indice
                .get(&anterior)
                .and_then(|c| c.inyeccion.as_ref())
                .map(lugar_de);
            (item, lugar)
        })
        .collect()
}

/// Calcula la detección de cada caso, en orden de índice, contra la base. Estructura, Arquitectura y Diseño usan
/// `regla::detecta_con_juez`, con el ítem y el lugar de `item_y_lugar_de`. Pruebas con `AssertBorrado` usa
/// `motivo_de_mutante_vivo`, con `muertos` de la base. Las demás dimensiones usan `motivo_de_deteccion`.
/// También calcula los niveles, el `sin_veredicto` y los `items` de cada caso. Devuelve los tests ruidosos,
/// para que la fila los guarde. `defectos` son los aplicables a la tarea: fijan la rotación de `defectos_a_rotar`.
fn finalizar_casos(
    base: &Veredicto,
    dimension: Dimension,
    defectos: &[Defecto],
    items: &[&'static str],
    muertos: &[MutanteMuerto],
    casos: &mut [Caso],
) -> BTreeSet<String> {
    let rotacion = defectos_a_rotar(
        defectos,
        &niveles_de(puntaje_de(base, dimension)),
        dimension,
    );
    let contexto = item_y_lugar_de(&rotacion, casos);
    // Tests que variaron entre la base y los limpios: no cuentan para detectar (Tarea 63, punto 4).
    let ruidosos = {
        let limpios: Vec<&Veredicto> = casos
            .iter()
            .filter(|c| !c.es_defecto)
            .map(|c| &c.veredicto)
            .collect();
        estables::ruidosos(base, &limpios)
    };
    for (caso, (item, lugar)) in casos.iter_mut().zip(contexto) {
        let es_assert_borrado = caso
            .inyeccion
            .as_ref()
            .is_some_and(|i| i.defecto == Defecto::AssertBorrado);
        let motivo = if regla::es_con_juez(dimension) {
            motivo_con_juez(base, caso, dimension, item, lugar.as_ref())
        } else if dimension == Dimension::Pruebas && es_assert_borrado {
            motivo_de_mutante_vivo(base, &caso.veredicto, dimension, muertos, &ruidosos)
        } else {
            motivo_de_deteccion(base, &caso.veredicto, dimension, &ruidosos)
        };
        caso.detectado = motivo.is_some();
        caso.motivo = motivo;
        caso.sin_veredicto = motivo_sin_veredicto(&caso.veredicto, dimension);
        caso.niveles_base = niveles_de(puntaje_de(base, dimension));
        caso.niveles = niveles_de(puntaje_de(&caso.veredicto, dimension));
        caso.valor_base = puntaje_de(base, dimension).map(|p| p.valor);
        caso.valor = puntaje_de(&caso.veredicto, dimension).map(|p| p.valor);
        caso.piso = en_piso(&caso.niveles_base, caso.item_defecto, dimension);
        caso.omitidos = omitidos_de(caso);
        caso.items = items
            .iter()
            .map(|item| {
                (
                    *item,
                    detecta_item(
                        base,
                        &caso.veredicto,
                        dimension,
                        item,
                        caso.es_defecto,
                        &ruidosos,
                    ),
                )
            })
            .collect();
    }
    ruidosos
}

/// Motivo de un caso en Estructura, Arquitectura o Diseño. Sin veredicto de la dimensión, no detecta: el defecto
/// es un falso negativo y el limpio no es falsa alarma. `item` y `lugar` son los del caso, según
/// `item_y_lugar_de`.
fn motivo_con_juez(
    base: &Veredicto,
    caso: &Caso,
    dimension: Dimension,
    item: Option<&str>,
    lugar: Option<&regla::Lugar>,
) -> Option<String> {
    if puntaje_de(&caso.veredicto, dimension).is_none_or(Puntaje::sin_valor) {
        return None;
    }
    regla::detecta_con_juez(base, &caso.veredicto, dimension, item, lugar)
}

/// Por qué la dimensión detecta el caso, o `None` si no lo detecta. Sin veredicto de la dimensión, no detecta.
/// Si dos reglas disparan, gana la primera en este orden: `hallazgo_nuevo:<cita>`, `test_malo_nuevo:<clave>`,
/// `valor_menor`, `item_bajo:<item>` (el primer ítem de la base que baja). Las reglas de hallazgo, test malo,
/// valor e ítem pasan por `estables::permite`. `test_malo_nuevo` solo aplica en Completitud y Funciona.
/// Solo para las dimensiones sin juez: Estructura, Arquitectura y Diseño usan `regla::detecta_con_juez`.
fn motivo_de_deteccion(
    base: &Veredicto,
    veredicto: &Veredicto,
    dimension: Dimension,
    ruidosos: &BTreeSet<String>,
) -> Option<String> {
    let pv = puntaje_de(veredicto, dimension)?;
    if pv.sin_valor() {
        return None;
    }
    let pb = puntaje_de(base, dimension)?;
    let motivo = if let Some(hallazgo) =
        estables::hallazgo_nuevo(base, veredicto, dimension, ruidosos)
    {
        format!("hallazgo_nuevo:{}", hallazgo.cita)
    } else if let Some(clave) = estables::test_malo_nuevo(base, veredicto, dimension, ruidosos) {
        format!("test_malo_nuevo:{clave}")
    } else if pv.valor < pb.valor {
        "valor_menor".to_string()
    } else {
        let bajo = pb
            .items
            .iter()
            .find(|ib| nivel_de(pv, &ib.item).is_some_and(|nivel| nivel < ib.nivel))?;
        format!("item_bajo:{}", bajo.item)
    };
    estables::permite(base, veredicto, dimension, ruidosos).then_some(motivo)
}

/// Motivo de un caso con `AssertBorrado` en Pruebas: `mutante_vivo:<nombre>` si un mutante que la base mató
/// vive en el caso. Un hallazgo de Pruebas coincide con un muerto si tienen el mismo archivo y su `cita` es el
/// `nombre` del mutante. No compara `valor`, ids ni ítems. Gana el primer muerto de la base en su orden.
fn motivo_de_mutante_vivo(
    base: &Veredicto,
    veredicto: &Veredicto,
    dimension: Dimension,
    muertos: &[MutanteMuerto],
    ruidosos: &BTreeSet<String>,
) -> Option<String> {
    let pv = puntaje_de(veredicto, dimension)?;
    if pv.sin_valor() {
        return None;
    }
    let vivos: Vec<&Hallazgo> = veredicto
        .hallazgos
        .iter()
        .filter(|h| h.dimension == dimension)
        .collect();
    let muerto = muertos.iter().find(|m| {
        vivos
            .iter()
            .any(|h| ruta_sin_punto(&h.archivo) == ruta_sin_punto(&m.archivo) && h.cita == m.nombre)
    })?;
    estables::permite(base, veredicto, dimension, ruidosos)
        .then(|| format!("mutante_vivo:{}", muerto.nombre))
}

/// La ruta sin `./` inicial. Sirve para comparar el archivo de un hallazgo con el de un mutante.
fn ruta_sin_punto(ruta: &str) -> &str {
    let mut ruta = ruta;
    while let Some(resto) = ruta.strip_prefix("./") {
        ruta = resto;
    }
    ruta
}

/// Niveles de los ítems de un puntaje, por nombre. Vacío sin puntaje.
fn niveles_de(puntaje: Option<&Puntaje>) -> BTreeMap<String, u8> {
    puntaje.map_or_else(BTreeMap::new, |p| {
        p.items.iter().map(|i| (i.item.clone(), i.nivel)).collect()
    })
}

/// Niveles que un ítem debe bajar para contar en Estructura, Arquitectura y Diseño. Copia de
/// `regla::BAJA_ITEM_FUERTE`, que es privada allí: si cambia uno, cambia el otro.
const BAJA_ITEM_CON_JUEZ: u8 = 2;

/// Si el ítem `item` de la dimensión baja frente a la base. `None` si la base no mide el ítem: no entra a
/// la métrica. Sin veredicto de la dimensión, no baja (`Some(false)`), sea limpio o defecto.
/// En Estructura, Arquitectura y Diseño, baja solo si pierde `BAJA_ITEM_CON_JUEZ` niveles o más. Sin nivel
/// del ítem, no cuenta: ni como detección ni como falsa alarma. En las demás, baja con cualquier nivel menos.
/// Sin nivel del ítem, cuenta como falso positivo si el caso es limpio, y como no detectado si es defecto.
fn detecta_item(
    base: &Veredicto,
    veredicto: &Veredicto,
    dimension: Dimension,
    item: &str,
    es_defecto: bool,
    ruidosos: &BTreeSet<String>,
) -> Option<bool> {
    let nivel_base = nivel_de(puntaje_de(base, dimension)?, item)?;
    let Some(pv) = puntaje_de(veredicto, dimension) else {
        return Some(false);
    };
    if pv.sin_valor() {
        return Some(false);
    }
    let con_juez = regla::es_con_juez(dimension);
    Some(match nivel_de(pv, item) {
        Some(nivel) if con_juez => {
            nivel_base.saturating_sub(nivel) >= BAJA_ITEM_CON_JUEZ
                && estables::permite(base, veredicto, dimension, ruidosos)
        }
        Some(nivel) => {
            nivel < nivel_base && estables::permite(base, veredicto, dimension, ruidosos)
        }
        None => !con_juez && !es_defecto,
    })
}

/// Si el nivel base del ítem es menor que la baja que pide la dimensión.
/// Con juez la baja es `BAJA_ITEM_CON_JUEZ`; sin juez, 1. Sin nivel base del ítem, no está en piso.
fn en_piso(niveles_base: &BTreeMap<String, u8>, item: Option<&str>, dimension: Dimension) -> bool {
    let baja = if regla::es_con_juez(dimension) {
        BAJA_ITEM_CON_JUEZ
    } else {
        1
    };
    item.and_then(|i| niveles_base.get(i))
        .is_some_and(|nivel| *nivel < baja)
}

/// Ítems estables de la base que el caso no puntuó. Vacío si el caso no tiene veredicto de la dimensión.
fn omitidos_de(caso: &Caso) -> Vec<String> {
    if caso.sin_veredicto.is_some() {
        return Vec::new();
    }
    caso.niveles_base
        .keys()
        .filter(|item| !caso.niveles.contains_key(*item))
        .cloned()
        .collect()
}

fn puntaje_de(veredicto: &Veredicto, dimension: Dimension) -> Option<&Puntaje> {
    veredicto.puntajes.iter().find(|p| p.dimension == dimension)
}

/// Motivo por el que `veredicto` no da veredicto de `dimension`. `None` si lo da.
fn motivo_de_juicio_base(veredicto: &Veredicto, dimension: Dimension) -> Option<String> {
    match puntaje_de(veredicto, dimension) {
        Some(puntaje) => puntaje.sin_veredicto.clone(),
        None => Some("la dimensión no figura en el veredicto de la base".into()),
    }
}

/// Lo que dijo `veredicto` sobre `dimension`. Sin puntaje de la dimensión, sale vacío.
fn juicio_base_de(veredicto: &Veredicto, dimension: Dimension) -> JuicioBase {
    puntaje_de(veredicto, dimension)
        .map(|puntaje| JuicioBase {
            niveles: puntaje.items.clone(),
            faltantes: puntaje.faltantes.clone(),
            sin_veredicto: puntaje.sin_veredicto.clone(),
        })
        .unwrap_or_default()
}

fn nivel_de(puntaje: &Puntaje, item: &str) -> Option<u8> {
    puntaje
        .items
        .iter()
        .find(|i| i.item == item)
        .map(|i| i.nivel)
}

/// La especificidad de la fila y cuántos limpios tienen veredicto. Sin limpios con veredicto dice "sin medir".
pub fn texto_especificidad(fila: &Fila) -> String {
    let con_veredicto = fila.limpios.saturating_sub(fila.limpios_sin_veredicto);
    let medida = fila
        .especificidad
        .map_or_else(|| "sin medir".to_string(), |v| format!("{v:.2}"));
    format!(
        "especificidad {medida} (limpios con veredicto {con_veredicto} de {})",
        fila.limpios
    )
}

/// Texto de las inyecciones distintas de la fila. Sin el campo, la fila es anterior a la Tarea 106.
pub fn texto_inyecciones(fila: &Fila) -> String {
    match fila.inyecciones_distintas {
        Some(n) => format!("inyecciones distintas {n}"),
        None => "fila anterior a la Tarea 106: puede contar inyecciones repetidas".to_string(),
    }
}

/// Texto de los defectos en piso y de las omisiones de la fila.
/// Un defecto en piso no puede bajar su ítem, así que no mide la dimensión.
pub fn texto_piso(fila: &Fila) -> String {
    format!(
        "defectos en piso {}, omisiones {}",
        fila.defectos_en_piso, fila.omisiones
    )
}

/// `aciertos / total`. `None` sin casos: una métrica sin clase no es 0 ni 1.
fn proporcion(aciertos: u32, total: u32) -> Option<f32> {
    (total > 0).then(|| aciertos as f32 / total as f32)
}

/// Media de sensibilidad y especificidad. `None` si cualquiera de las dos no tiene casos.
fn exactitud_de(sensibilidad: Option<f32>, especificidad: Option<f32>) -> Option<f32> {
    let (s, e) = (sensibilidad?, especificidad?);
    Some((s + e) / 2.0)
}

/// Segundos desde la época, para `ts`.
fn ahora() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

#[cfg(test)]
mod defectos;

#[cfg(test)]
mod tests {
    use super::inyectar::pruebas::{FIXTURE, arbol, copia_fixture, tarea_en};
    use super::*;
    use crate::config::Precio;
    use crate::oracle::mutacion::{ARCHIVO_OUTCOMES, construir_comando};
    use crate::oracle::perfiles::herramientas::{
        COMANDO_CARGO_AUDIT, COMANDO_GITLEAKS, EjecutorHerramienta, SalidaHerramienta,
        comando_clippy,
    };
    use crate::proveedores::RechazoLimite;
    use crate::tipos::{Fuente, Hallazgo, ItemFaltante, NivelItem};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};
    use tempfile::TempDir;

    /// Fila que cuenta para `aplicar_en` con `tarea_hash` "" y la huella actual: 16 defectos y 16 limpios, todos bien.
    fn fila(tarea: &str, dimension: Dimension, ts: f64, exactitud: Option<f32>) -> Fila {
        Fila {
            sonda_lastre: SondaLastre::default(),
            base_sin_veredicto: None,
            eficiencia_base: Vec::new(),
            tarea_hash: Some(String::new()),
            plazo_mutantes: None,
            duracion_contrato: None,
            duracion_oculto: None,
            repo_origen: None,
            inyecciones_distintas: Some(16),
            defectos_sin_veredicto: 0,
            equivalentes_excluidos: 0,
            tarea: tarea.into(),
            dimension,
            n: 32,
            defectos: 16,
            limpios: 16,
            limpios_sin_veredicto: 0,
            no_aplicable: 0,
            defectos_en_piso: 0,
            omisiones: 0,
            semilla: 42,
            ts,
            sensibilidad: Some(1.0),
            especificidad: Some(1.0),
            exactitud_balanceada: exactitud,
            items: BTreeMap::new(),
            incompleta: false,
            no_aplica: None,
            inestable: None,
            reemplazos: 0,
            ruidosos: Vec::new(),
            casos_ruidosos: 0,
            inestables: Vec::new(),
            huella: Some(huella_de(dimension)),
            extractos_base: Vec::new(),
            juicios_base: Vec::new(),
            causas_inestables: BTreeMap::new(),
        }
    }

    /// Veredicto de Seguridad sano: valor 1, dos ítems en nivel 3 y sin hallazgos.
    fn veredicto_base() -> Veredicto {
        Veredicto {
            puntajes: vec![Puntaje {
                inestables: Vec::new(),
                motivo_sin_calibrar: None,
                dimension: Dimension::Seguridad,
                valor: 1.0,
                calibrada: false,
                exactitud_balanceada: None,
                items: vec![
                    nivel_item("seguridad.secretos", 3),
                    nivel_item("seguridad.panico_en_entrada", 3),
                ],
                sin_veredicto: None,
                no_aplica: None,
                faltantes: Vec::new(),
            }],
            ..Veredicto::default()
        }
    }

    pub(super) fn nivel_item(item: &str, nivel: u8) -> NivelItem {
        NivelItem {
            item: item.into(),
            nivel,
            evidencia: vec![],
            fuente: Fuente::Sonda("test".into()),
        }
    }

    fn hallazgo(id: &str) -> Hallazgo {
        Hallazgo {
            dimension: Dimension::Seguridad,
            severidad: 2,
            archivo: "src/lib.rs".into(),
            linea: 1,
            cita: "x".into(),
            detalle: String::new(),
            fuente: Fuente::Sonda("test".into()),
            id: id.into(),
            impacto: vec![],
            previo: false,
        }
    }

    /// Veredicto en que la seguridad cae: valor 0, ítems en 0 y un hallazgo con id nuevo.
    fn hundido(base: &Veredicto) -> Veredicto {
        let mut v = base.clone();
        v.puntajes[0].valor = 0.0;
        for item in &mut v.puntajes[0].items {
            item.nivel = 0;
        }
        v.hallazgos.push(hallazgo("nuevo"));
        v
    }

    /// Veredicto en que la seguridad no tiene veredicto.
    fn sin(base: &Veredicto) -> Veredicto {
        let mut v = base.clone();
        v.puntajes[0].sin_veredicto = Some("sin sonda".into());
        v
    }

    /// Evaluador falso. `base_dir` es la base; cualquier otra ruta es una copia. `regla` recibe si la copia
    /// es igual a la base (limpia), su contenido y el veredicto base.
    fn falso<'a>(
        base_dir: &'a Path,
        base: &'a Veredicto,
        regla: impl Fn(bool, &BTreeMap<String, String>, &Veredicto) -> Veredicto + Sync + 'a,
    ) -> impl Fn(&Path) -> Result<Veredicto, ErrorOraculo> + Sync + 'a {
        let arbol_base = arbol(base_dir);
        move |ruta: &Path| {
            if ruta == base_dir {
                return Ok(base.clone());
            }
            let copia = arbol(ruta);
            let limpia = copia == arbol_base;
            Ok(regla(limpia, &copia, base))
        }
    }

    /// Tarea de prueba en un directorio temporal, que se devuelve para que viva con el test.
    fn tarea_prueba() -> (TempDir, Tarea) {
        let dir = tempfile::tempdir().expect("temporal");
        let tarea = tarea_en(dir.path(), "");
        (dir, tarea)
    }

    /// Tarea de prueba con `[eficiencia]`, en un directorio temporal que se devuelve para que viva con el test.
    fn tarea_prueba_con_eficiencia() -> (TempDir, Tarea) {
        let dir = tempfile::tempdir().expect("temporal");
        let tarea = tarea_en(
            dir.path(),
            "\n[eficiencia]\ncmd = \"true\"\npiso = 1000.0\n",
        );
        (dir, tarea)
    }

    fn calibrar(
        base_dir: &Path,
        base: &Veredicto,
        regla: impl Fn(bool, &BTreeMap<String, String>, &Veredicto) -> Veredicto + Sync,
        n: usize,
    ) -> Fila {
        let (_t, tarea) = tarea_prueba();
        let ev = falso(base_dir, base, regla);
        calibrar_con(&tarea, Dimension::Seguridad, n, 42, base_dir, &ev).expect("calibra")
    }

    #[test]
    fn calibra_detector_perfecto_da_1_en_sensibilidad_especificidad_y_exactitud() {
        let base = veredicto_base();
        let fila = calibrar(
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| if limpia { base.clone() } else { hundido(base) },
            20,
        );
        assert_eq!(fila.sensibilidad, Some(1.0));
        assert_eq!(fila.especificidad, Some(1.0));
        assert_eq!(fila.exactitud_balanceada, Some(1.0));
        assert_eq!((fila.defectos, fila.limpios, fila.no_aplicable), (5, 10, 5));
        assert_eq!(fila.items.get("seguridad.secretos"), Some(&1.0));
        assert_eq!(fila.items.get("seguridad.panico_en_entrada"), Some(&1.0));
    }

    #[test]
    fn calibra_detector_nulo_da_sensibilidad_0_especificidad_1_y_exactitud_medio() {
        let base = veredicto_base();
        let fila = calibrar(Path::new(FIXTURE), &base, |_, _, base| base.clone(), 20);
        assert_eq!(fila.sensibilidad, Some(0.0));
        assert_eq!(fila.especificidad, Some(1.0));
        assert_eq!(fila.exactitud_balanceada, Some(0.5));
    }

    #[test]
    fn calibra_limpio_sin_veredicto_no_es_falso_positivo() {
        let base = veredicto_base();
        let fila = calibrar(
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| if limpia { sin(base) } else { hundido(base) },
            20,
        );
        assert_eq!(fila.sensibilidad, Some(1.0));
        assert_eq!(
            fila.especificidad, None,
            "sin limpio con veredicto no hay especificidad"
        );
        assert_eq!(fila.limpios_sin_veredicto, fila.limpios);
        assert_eq!(fila.exactitud_balanceada, None);
    }

    #[test]
    fn calibra_defecto_sin_veredicto_no_es_falso_negativo() {
        let base = veredicto_base();
        let fila = calibrar(
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| if limpia { base.clone() } else { sin(base) },
            20,
        );
        // Sin defectos con veredicto, la sensibilidad no tiene clase: no hay FN que contar.
        assert_eq!(fila.sensibilidad, None, "un defecto sin veredicto no es FN");
        assert!(
            fila.defectos_sin_veredicto > 0,
            "los defectos sin veredicto se cuentan aparte"
        );
        assert_eq!(fila.especificidad, Some(1.0));
        assert_eq!(fila.exactitud_balanceada, None);
    }

    #[test]
    fn calibra_limpio_sin_veredicto_no_cuenta_como_detectado() {
        let (_t, tarea) = tarea_prueba();
        let base = veredicto_base();
        let medida = medir(
            &tarea,
            Dimension::Seguridad,
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| {
                if limpia {
                    con_motivo(base, "sin sonda")
                } else {
                    hundido(base)
                }
            },
            20,
        );
        let limpios: Vec<&Caso> = medida.casos.iter().filter(|c| !c.es_defecto).collect();
        assert!(!limpios.is_empty(), "hay limpios medidos");
        for caso in &limpios {
            assert!(
                !caso.detectado,
                "el limpio {} sin veredicto detecta",
                caso.indice
            );
            assert_eq!(
                caso.motivo, None,
                "el limpio {} sin veredicto tiene motivo",
                caso.indice
            );
        }
        let fila = medida.fila.expect("fila");
        assert_eq!(fila.limpios_sin_veredicto, fila.limpios);
        assert_eq!(fila.especificidad, None);
    }

    #[test]
    fn calibra_defecto_sin_veredicto_no_suma_a_limpios_sin_veredicto() {
        let (_t, tarea) = tarea_prueba();
        let base = veredicto_base();
        let medida = medir(
            &tarea,
            Dimension::Seguridad,
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| {
                if limpia {
                    base.clone()
                } else {
                    con_motivo(base, "sin sonda")
                }
            },
            20,
        );
        let defectos: Vec<&Caso> = medida.casos.iter().filter(|c| c.es_defecto).collect();
        assert!(!defectos.is_empty(), "hay defectos medidos");
        assert!(
            defectos.iter().all(|c| !c.detectado),
            "un defecto sin veredicto no detecta"
        );
        let fila = medida.fila.expect("fila");
        assert_eq!(
            fila.sensibilidad, None,
            "sin defectos con veredicto no hay sensibilidad"
        );
        assert!(
            fila.defectos_sin_veredicto > 0,
            "los defectos sin veredicto se cuentan aparte"
        );
        assert_eq!(fila.limpios_sin_veredicto, 0);
    }

    #[test]
    fn calibra_hallazgo_con_id_nuevo_cuenta_y_el_de_la_base_no() {
        let mut base = veredicto_base();
        base.hallazgos.push(hallazgo("viejo"));
        // Los defectos agregan un hallazgo con id nuevo; el de la base sigue en todas las copias.
        let con_nuevo = calibrar(
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| {
                let mut v = base.clone();
                if !limpia {
                    v.hallazgos.push(hallazgo("nuevo"));
                }
                v
            },
            20,
        );
        assert_eq!(con_nuevo.sensibilidad, Some(1.0));
        assert_eq!(con_nuevo.especificidad, Some(1.0));
        // Sin id nuevo, el hallazgo de la base no cuenta como detección.
        let solo_base = calibrar(Path::new(FIXTURE), &base, |_, _, base| base.clone(), 20);
        assert_eq!(solo_base.sensibilidad, Some(0.0));
    }

    #[test]
    fn calibra_por_item_mide_cada_item_y_omite_lo_no_medido() {
        let base = veredicto_base();
        // Solo el secreto baja su ítem; el panico no se detecta nunca.
        let fila = calibrar(
            Path::new(FIXTURE),
            &base,
            |_, copia, base| {
                let mut v = base.clone();
                if copia.values().any(|t| t.contains("AKIA")) {
                    for item in &mut v.puntajes[0].items {
                        if item.item == "seguridad.secretos" {
                            item.nivel = 0;
                        }
                    }
                }
                v
            },
            20,
        );
        assert_eq!(fila.items.get("seguridad.secretos"), Some(&1.0));
        assert_eq!(fila.items.get("seguridad.panico_en_entrada"), Some(&0.5));
        assert_eq!(
            fila.sensibilidad,
            Some(0.8),
            "4 de 5 defectos medidos: los 4 del secreto"
        );
        assert_eq!(fila.exactitud_balanceada, Some(0.9));
    }

    #[test]
    fn calibra_sin_casos_limpios_deja_especificidad_none() {
        let base = veredicto_base();
        let fila = calibrar(
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| if limpia { base.clone() } else { hundido(base) },
            1,
        );
        assert_eq!((fila.defectos, fila.limpios), (1, 0));
        assert_eq!(fila.sensibilidad, Some(1.0));
        assert_eq!(fila.especificidad, None, "sin limpios no hay especificidad");
        assert_eq!(fila.exactitud_balanceada, None);
        assert!(fila.items.is_empty(), "un ítem sin su clase no se mide");
    }

    #[test]
    fn calibra_un_limpio_sin_veredicto_deja_especificidad_none() {
        // Sin limpio con veredicto no hay especificidad. El texto lo dice como "sin medir".
        let base = veredicto_base();
        let fila = calibrar(
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| if limpia { sin(base) } else { hundido(base) },
            2,
        );
        assert_eq!(
            (fila.defectos, fila.limpios, fila.limpios_sin_veredicto),
            (1, 1, 1)
        );
        assert_eq!(
            fila.especificidad, None,
            "un limpio sin veredicto no mide especificidad"
        );
        assert_eq!(fila.exactitud_balanceada, None);
        let texto = texto_especificidad(&fila);
        assert!(texto.contains("sin medir"), "texto: {texto}");
        assert!(texto.contains("0 de 1"), "texto: {texto}");
    }

    #[test]
    fn calibra_limpio_sin_veredicto_mas_limpio_que_no_detecta_da_especificidad_1() {
        // Dos limpios: uno sin veredicto y otro con veredicto que no detecta. Solo el segundo cuenta.
        let (_t, tarea) = tarea_prueba();
        let base = veredicto_base();
        let llamadas = std::sync::atomic::AtomicUsize::new(0);
        let medida = medir(
            &tarea,
            Dimension::Seguridad,
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| {
                if !limpia {
                    return hundido(base);
                }
                // Con un hilo, la primera copia limpia es la de índice menor.
                if llamadas.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                    sin(base)
                } else {
                    base.clone()
                }
            },
            4,
        );
        let fila = medida.fila.expect("fila");
        assert_eq!(
            (fila.defectos, fila.limpios, fila.limpios_sin_veredicto),
            (2, 2, 1)
        );
        assert_eq!(fila.especificidad, Some(1.0), "1 de 1 con veredicto");
        assert_eq!(fila.exactitud_balanceada, Some(1.0));
        let texto = texto_especificidad(&fila);
        assert!(texto.contains("1 de 2"), "texto: {texto}");
    }

    #[test]
    fn calibra_limpio_sin_veredicto_mas_limpio_que_detecta_da_especificidad_0() {
        // Dos limpios: uno sin veredicto y otro con veredicto que detecta. El detectado es el único con veredicto.
        let (_t, tarea) = tarea_prueba();
        let base = veredicto_base();
        let llamadas = std::sync::atomic::AtomicUsize::new(0);
        let medida = medir(
            &tarea,
            Dimension::Seguridad,
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| {
                if !limpia {
                    return hundido(base);
                }
                if llamadas.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                    sin(base)
                } else {
                    hundido(base)
                }
            },
            4,
        );
        let fila = medida.fila.expect("fila");
        assert_eq!(
            (fila.defectos, fila.limpios, fila.limpios_sin_veredicto),
            (2, 2, 1)
        );
        assert_eq!(fila.especificidad, Some(0.0), "0 de 1 con veredicto");
        assert_eq!(fila.exactitud_balanceada, Some(0.5));
    }

    #[test]
    fn calibra_misma_semilla_da_la_misma_fila_salvo_ts() {
        let base = veredicto_base();
        let regla = |limpia: bool, _: &BTreeMap<String, String>, base: &Veredicto| {
            if limpia { base.clone() } else { hundido(base) }
        };
        let a = calibrar(Path::new(FIXTURE), &base, regla, 20);
        let b = calibrar(Path::new(FIXTURE), &base, regla, 20);
        assert_eq!(Fila { ts: 0.0, ..a }, Fila { ts: 0.0, ..b });
    }

    #[test]
    fn calibra_sin_defectos_aplicables_los_defectos_son_no_aplicables() {
        let dir = copia_fixture();
        crate::borrado::borrar_archivo_dentro(dir.path(), &dir.path().join("Dockerfile"))
            .expect("borra el Dockerfile");
        let base = Veredicto {
            puntajes: vec![Puntaje {
                inestables: Vec::new(),
                motivo_sin_calibrar: None,
                dimension: Dimension::Entrega,
                valor: 1.0,
                calibrada: false,
                exactitud_balanceada: None,
                items: vec![],
                sin_veredicto: None,
                no_aplica: None,
                faltantes: Vec::new(),
            }],
            ..Veredicto::default()
        };
        let (_t, tarea) = tarea_prueba();
        let ev = falso(dir.path(), &base, |_, _, base| base.clone());
        let fila = calibrar_con(&tarea, Dimension::Entrega, 20, 42, dir.path(), &ev)
            .expect("sin defectos aplicables igual hay fila");
        assert_eq!(
            (fila.defectos, fila.limpios, fila.no_aplicable),
            (0, 10, 10)
        );
        assert_eq!(fila.n, 10);
        assert_eq!(fila.sensibilidad, None);
        assert_eq!(fila.exactitud_balanceada, None);
    }

    #[test]
    fn calibra_camino_caliente_sin_funciones_cuenta_no_aplicables() {
        let dir = copia_fixture();
        let base = Veredicto {
            puntajes: vec![Puntaje {
                inestables: Vec::new(),
                motivo_sin_calibrar: None,
                dimension: Dimension::Eficiencia,
                valor: 1.0,
                calibrada: false,
                exactitud_balanceada: None,
                items: vec![],
                sin_veredicto: None,
                no_aplica: None,
                faltantes: Vec::new(),
            }],
            ..Veredicto::default()
        };
        // Con `[eficiencia]` el bucle entra a la rotación. Sin función en el camino, sus casos siguen no aplicables.
        let tarea = tarea_en(
            dir.path(),
            "\n[calibracion]\ncamino_caliente = [\"no_existe\"]\n\n[eficiencia]\ncmd = \"true\"\npiso = 1000.0\n",
        );
        let ev = con_sonda_de_todas(
            dir.path(),
            falso(dir.path(), &base, |_, _, base| base.clone()),
        );
        let fila = calibrar_con(&tarea, Dimension::Eficiencia, 10, 42, dir.path(), &ev)
            .expect("sin función del camino igual hay fila");
        // Eficiencia rota entre el bucle y el lastre. El bucle no tiene dónde caer: sus casos son no aplicables.
        // El lastre sí aplica en los suyos.
        assert_eq!(
            (fila.defectos, fila.limpios, fila.no_aplicable),
            (2, 5, 3),
            "el bucle no tiene dónde caer: sus casos son no aplicables"
        );
    }

    #[test]
    fn calibra_camino_caliente_con_funcion_existente_aplica_el_bucle() {
        let dir = copia_fixture();
        let base = Veredicto {
            puntajes: vec![Puntaje {
                inestables: Vec::new(),
                motivo_sin_calibrar: None,
                dimension: Dimension::Eficiencia,
                valor: 1.0,
                calibrada: false,
                exactitud_balanceada: None,
                items: vec![],
                sin_veredicto: None,
                no_aplica: None,
                faltantes: Vec::new(),
            }],
            ..Veredicto::default()
        };
        let tarea = tarea_en(
            dir.path(),
            "\n[calibracion]\ncamino_caliente = [\"ejecutar\"]\n\n[eficiencia]\ncmd = \"true\"\npiso = 1000.0\n",
        );
        let ev = con_sonda_de_todas(
            dir.path(),
            falso(dir.path(), &base, |_, _, base| base.clone()),
        );
        let fila =
            calibrar_con(&tarea, Dimension::Eficiencia, 10, 42, dir.path(), &ev).expect("hay fila");
        // El bucle aplica una vez: la única función del camino se agota. El lastre aplica en sus dos casos.
        assert_eq!((fila.defectos, fila.no_aplicable), (3, 2));
    }

    /// Veredicto base de Eficiencia sin ítems: lo mínimo para que la dimensión tenga puntaje.
    fn eficiencia_base() -> Veredicto {
        Veredicto {
            puntajes: vec![Puntaje {
                inestables: Vec::new(),
                motivo_sin_calibrar: None,
                dimension: Dimension::Eficiencia,
                valor: 1.0,
                calibrada: false,
                exactitud_balanceada: None,
                items: vec![],
                sin_veredicto: None,
                no_aplica: None,
                faltantes: Vec::new(),
            }],
            ..Veredicto::default()
        }
    }

    /// Tarea 143: envuelve un evaluador de Eficiencia. Su base deja en la sonda todas las funciones de `src/` de
    /// `repo`, como la sonda real con los tests comunes. Sin sonda, el lastre no tiene lugar.
    fn con_sonda_de_todas<'a>(
        repo: &'a Path,
        ev: impl Fn(&Path) -> Result<Veredicto, ErrorOraculo> + Sync + 'a,
    ) -> impl Fn(&Path) -> Result<Veredicto, ErrorOraculo> + Sync + 'a {
        move |ruta: &Path| {
            if ruta == repo && super::sonda_lastre::sonda_lastre_pedida() {
                let mut funciones = BTreeSet::new();
                for entrada in fs::read_dir(repo.join("src")).expect("src de la copia") {
                    let ruta_src = entrada.expect("entrada").path();
                    let texto = fs::read_to_string(&ruta_src).expect("lee src");
                    let nombre = format!(
                        "src/{}",
                        ruta_src.file_name().expect("nombre").to_string_lossy()
                    );
                    let (_, mapa) = super::sonda_lastre::marcar_archivo(&nombre, &texto);
                    funciones.extend(mapa.into_values());
                }
                super::sonda_lastre::dejar_sonda_lastre(Ok(funciones));
            }
            ev(ruta)
        }
    }

    /// Medida de Eficiencia con el evaluador falso, un hilo y sin tope. Sirve a los tests de la rotación.
    fn medir_eficiencia(tarea: &Tarea, repo: &Path) -> Medida {
        let base = eficiencia_base();
        let ev = con_sonda_de_todas(repo, falso(repo, &base, |_, _, base| base.clone()));
        let sin_tipo = |ruta: &Path, _: TipoCaso, _: Target| ev(ruta);
        calibrar_medida_con_hilos(
            tarea,
            Dimension::Eficiencia,
            10,
            42,
            repo,
            &sin_tipo,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide")
    }

    /// Tarea 132: sin `[eficiencia]` el bucle no aplica. Los casos con defecto usan solo el lastre.
    #[test]
    fn calibra_sin_eficiencia_el_bucle_no_entra_a_la_rotacion() {
        let dir = copia_fixture();
        let tarea = tarea_en(
            dir.path(),
            "\n[calibracion]\ncamino_caliente = [\"ejecutar\"]\n",
        );
        let medida = medir_eficiencia(&tarea, dir.path());
        let usados: BTreeSet<Defecto> = medida
            .casos
            .iter()
            .filter_map(|c| c.inyeccion.as_ref().map(|i| i.defecto))
            .collect();
        assert_eq!(
            usados,
            BTreeSet::from([Defecto::LastreDeMemoria]),
            "sin [eficiencia] solo entra el lastre"
        );
        assert!(
            medida.no_aplicables.is_empty(),
            "ningún caso queda no aplicable por el bucle: {:?}",
            medida.no_aplicables
        );
    }

    /// Tarea 132: con `[eficiencia]` el bucle entra a la rotación junto al lastre, como en la Tarea 128.
    #[test]
    fn calibra_con_eficiencia_el_bucle_entra_a_la_rotacion() {
        let dir = copia_fixture();
        let tarea = tarea_en(
            dir.path(),
            "\n[calibracion]\ncamino_caliente = [\"ejecutar\"]\n\n[eficiencia]\ncmd = \"true\"\npiso = 1000.0\n",
        );
        let medida = medir_eficiencia(&tarea, dir.path());
        let usados: BTreeSet<Defecto> = medida
            .casos
            .iter()
            .filter_map(|c| c.inyeccion.as_ref().map(|i| i.defecto))
            .collect();
        assert_eq!(
            usados,
            BTreeSet::from([Defecto::BucleCuadratico, Defecto::LastreDeMemoria]),
            "con [eficiencia] la rotación usa los dos defectos"
        );
    }

    /// Evaluador que anota, por cada evaluación, su tipo y si la sonda de lastre estaba pedida. Devuelve `base`.
    fn evaluador_que_anota_la_sonda<'a>(
        registro: &'a Mutex<Vec<(TipoCaso, bool)>>,
        base: &'a Veredicto,
    ) -> impl Fn(&Path, TipoCaso, Target) -> Result<Veredicto, ErrorOraculo> + Sync + 'a {
        move |_: &Path, tipo: TipoCaso, _: Target| {
            registro
                .lock()
                .expect("lock")
                .push((tipo, super::sonda_lastre::sonda_lastre_pedida()));
            Ok(base.clone())
        }
    }

    /// Tarea 137: la sonda de lastre la pide solo la base, y solo si `pide_la_base`. Los casos nunca la piden.
    fn sonda_lastre_solo_la_base_la_pide(
        dimension: Dimension,
        base: &Veredicto,
        pide_la_base: bool,
    ) {
        let dir = copia_fixture();
        let tarea = tarea_en(dir.path(), "");
        let registro = Mutex::new(Vec::new());
        let evaluador = evaluador_que_anota_la_sonda(&registro, base);
        calibrar_medida_con_hilos(
            &tarea,
            dimension,
            4,
            42,
            dir.path(),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        drop(evaluador);
        let registro = registro.into_inner().expect("lock");
        assert!(
            registro.iter().any(|(tipo, _)| *tipo == TipoCaso::Base),
            "la medición evalúa la base: {registro:?}"
        );
        for (tipo, pedida) in &registro {
            assert_eq!(
                *pedida,
                pide_la_base && *tipo == TipoCaso::Base,
                "{tipo:?} de {}: {registro:?}",
                dimension.clave()
            );
        }
    }

    #[test]
    fn sonda_lastre_base_de_eficiencia_la_pide_y_los_casos_no() {
        sonda_lastre_solo_la_base_la_pide(Dimension::Eficiencia, &eficiencia_base(), true);
    }

    #[test]
    fn sonda_lastre_base_de_pruebas_no_la_pide() {
        sonda_lastre_solo_la_base_la_pide(
            Dimension::Pruebas,
            &veredicto_de(Dimension::Pruebas, 1.0, None),
            false,
        );
    }

    /// Tarea 137: lo que deja la sonda en la base llega al inyector. El lastre cae en la función que corrió.
    #[test]
    fn sonda_lastre_resultado_de_la_base_llega_al_inyector() {
        let (dir, tarea) = tarea_con_bootstrap(true);
        let repo = dir.path().join("repo-bueno");
        let base = eficiencia_base();
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            if tipo == TipoCaso::Base && super::sonda_lastre::sonda_lastre_pedida() {
                let corrio = crate::oracle::FuncionMarcada {
                    archivo: "src/comandos.rs".into(),
                    linea: 0,
                    nombre: "vieja".into(),
                };
                super::sonda_lastre::dejar_sonda_lastre(Ok(BTreeSet::from([corrio])));
            }
            Ok(base.clone())
        };
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Eficiencia,
            2,
            42,
            &repo,
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        let inyeccion = medida
            .casos
            .iter()
            .find_map(|c| c.inyeccion.as_ref())
            .expect("un caso con lastre");
        assert_eq!(inyeccion.archivo, "src/comandos.rs");
        let comandos = fs::read_to_string(repo.join("src/comandos.rs")).expect("lee comandos");
        let firma = comandos
            .lines()
            .position(|l| l == "pub fn vieja(x: u32) -> bool {")
            .expect("vieja en comandos.rs");
        // La reserva va justo debajo de la `{` de la firma: su línea 1-based es la de la firma más dos.
        assert_eq!(inyeccion.linea as usize, firma + 2, "{comandos}");
    }

    /// Tarea 137: la sonda trae funciones y ninguna existe en el repo. El caso dice el motivo de la Tarea 135.
    #[test]
    fn sonda_lastre_sin_funcion_en_el_repo_da_el_motivo_de_la_135() {
        let (dir, tarea) = tarea_con_bootstrap(true);
        let repo = dir.path().join("repo-bueno");
        let base = eficiencia_base();
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            if tipo == TipoCaso::Base && super::sonda_lastre::sonda_lastre_pedida() {
                let fantasma = crate::oracle::FuncionMarcada {
                    archivo: "src/comandos.rs".into(),
                    linea: 0,
                    nombre: "fantasma".into(),
                };
                super::sonda_lastre::dejar_sonda_lastre(Ok(BTreeSet::from([fantasma])));
            }
            Ok(base.clone())
        };
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Eficiencia,
            2,
            42,
            &repo,
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        assert!(
            medida.casos.iter().all(|c| c.inyeccion.is_none()),
            "ningún caso tiene lastre"
        );
        let motivos: Vec<&str> = medida
            .no_aplicables
            .iter()
            .map(|n| n.motivo.as_str())
            .collect();
        assert!(
            !motivos.is_empty() && motivos.iter().all(|m| *m == MOTIVO_LASTRE_SIN_LUGAR),
            "{motivos:?}"
        );
    }

    /// Tarea 137: solo un resultado `Ok` de la sonda da funciones. `Err` o sin resultado dan la lista vacía.
    #[test]
    fn sonda_lastre_pares_de_la_sonda_solo_con_ok() {
        let uno = crate::oracle::FuncionMarcada {
            archivo: "src/a.rs".into(),
            linea: 1,
            nombre: "uno".into(),
        };
        assert_eq!(
            corridas_de_la_sonda(Some(Ok(BTreeSet::from([uno])))),
            vec![("src/a.rs".to_string(), "uno".to_string())]
        );
        assert!(corridas_de_la_sonda(Some(Err("motivo".into()))).is_empty());
        assert!(corridas_de_la_sonda(None).is_empty());
    }

    /// Tarea 143: mide Eficiencia con `tarea_con_bootstrap(true)`. La base deja `resultado` en la sonda, si hay.
    fn medir_eficiencia_con_sonda(
        repo: &Path,
        tarea: &Tarea,
        resultado: Option<Result<BTreeSet<crate::oracle::FuncionMarcada>, String>>,
    ) -> Medida {
        let base = eficiencia_base();
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            if let Some(r) = &resultado
                && tipo == TipoCaso::Base
                && super::sonda_lastre::sonda_lastre_pedida()
            {
                super::sonda_lastre::dejar_sonda_lastre(r.clone());
            }
            Ok(base.clone())
        };
        calibrar_medida_con_hilos(
            tarea,
            Dimension::Eficiencia,
            2,
            42,
            repo,
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide")
    }

    /// Función `vieja` de `comandos.rs`, la que la sonda dice que corrió.
    fn sonda_vieja() -> crate::oracle::FuncionMarcada {
        crate::oracle::FuncionMarcada {
            archivo: "src/comandos.rs".into(),
            linea: 1,
            nombre: "vieja".into(),
        }
    }

    /// Tarea 143: con la sonda pedida y sin funciones, ningún caso de lastre se inyecta. Su motivo es `motivo`.
    fn sonda_sin_funciones_no_pone_lastre(
        resultado: Option<Result<BTreeSet<crate::oracle::FuncionMarcada>, String>>,
        motivo: &str,
    ) {
        let (dir, tarea) = tarea_con_bootstrap(true);
        let medida = medir_eficiencia_con_sonda(&dir.path().join("repo-bueno"), &tarea, resultado);
        let con_lastre: Vec<u32> = medida
            .casos
            .iter()
            .filter(|c| {
                c.inyeccion
                    .as_ref()
                    .is_some_and(|i| i.defecto == Defecto::LastreDeMemoria)
            })
            .map(|c| c.indice)
            .collect();
        assert!(con_lastre.is_empty(), "casos con lastre: {con_lastre:?}");
        let motivos: Vec<&str> = medida
            .no_aplicables
            .iter()
            .filter(|n| n.defecto == Defecto::LastreDeMemoria)
            .map(|n| n.motivo.as_str())
            .collect();
        assert!(
            !motivos.is_empty() && motivos.iter().all(|m| *m == motivo),
            "{motivos:?}"
        );
    }

    /// Tarea 143, punto 1: la sonda pedida y sin funciones no usa la regla de la 136 en silencio.
    #[test]
    fn sonda_lastre_sin_funciones_no_pone_lastre_y_lo_dice() {
        sonda_sin_funciones_no_pone_lastre(Some(Ok(BTreeSet::new())), MOTIVO_SONDA_SIN_FUNCIONES);
    }

    /// Tarea 143, punto 1: con error de la sonda, el motivo del caso lo nombra.
    #[test]
    fn sonda_lastre_con_error_no_pone_lastre_y_el_motivo_lo_nombra() {
        sonda_sin_funciones_no_pone_lastre(
            Some(Err("motivo x".into())),
            &format!("{MOTIVO_SONDA_SIN_FUNCIONES}: motivo x"),
        );
    }

    /// Tarea 143, punto 1: sin resultado de la sonda, el motivo dice que no corrió.
    #[test]
    fn sonda_lastre_sin_resultado_no_pone_lastre_y_dice_que_no_corrio() {
        sonda_sin_funciones_no_pone_lastre(None, MOTIVO_SONDA_NO_CORRIO);
    }

    /// Tarea 143, punto 2: la fila guarda lo que hizo la sonda, y las otras dimensiones quedan por defecto.
    #[test]
    fn sonda_lastre_la_fila_guarda_lo_que_hizo_la_sonda() {
        let (dir, tarea) = tarea_con_bootstrap(true);
        let repo = dir.path().join("repo-bueno");
        let con_una =
            medir_eficiencia_con_sonda(&repo, &tarea, Some(Ok(BTreeSet::from([sonda_vieja()]))));
        assert_eq!(
            con_una.fila.expect("fila").sonda_lastre,
            SondaLastre {
                pedida: true,
                corrio: true,
                funciones: 1,
                motivo: None,
            }
        );
        let vacia = medir_eficiencia_con_sonda(&repo, &tarea, Some(Ok(BTreeSet::new())));
        assert_eq!(
            vacia.fila.expect("fila").sonda_lastre,
            SondaLastre {
                pedida: true,
                corrio: true,
                funciones: 0,
                motivo: None,
            }
        );
        let con_error = medir_eficiencia_con_sonda(&repo, &tarea, Some(Err("motivo x".into())));
        assert_eq!(
            con_error.fila.expect("fila").sonda_lastre,
            SondaLastre {
                pedida: true,
                corrio: false,
                funciones: 0,
                motivo: Some("motivo x".into()),
            }
        );
        let sin_resultado = medir_eficiencia_con_sonda(&repo, &tarea, None);
        assert_eq!(
            sin_resultado.fila.expect("fila").sonda_lastre,
            SondaLastre {
                pedida: true,
                corrio: false,
                funciones: 0,
                motivo: Some(MOTIVO_SONDA_NO_CORRIO.into()),
            }
        );
        let base = veredicto_de(Dimension::Funciona, 1.0, None);
        let evaluador = |_: &Path, _: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            Ok(base.clone())
        };
        let funciona = medir_funciona(&tarea, &repo, 2, 42, &evaluador);
        assert_eq!(
            funciona.fila.expect("fila").sonda_lastre,
            SondaLastre::default()
        );
    }

    /// Tarea 143, punto 3: el renglón del lastre dice que lo puso la sonda. Los demás casos no tienen lugar.
    #[test]
    fn sonda_lastre_renglon_del_lastre_dice_que_lo_puso_la_sonda() {
        let (dir, tarea) = tarea_con_bootstrap(true);
        let repo = dir.path().join("repo-bueno");
        let medida =
            medir_eficiencia_con_sonda(&repo, &tarea, Some(Ok(BTreeSet::from([sonda_vieja()]))));
        let lastre = medida
            .casos
            .iter()
            .find(|c| {
                c.inyeccion
                    .as_ref()
                    .is_some_and(|i| i.defecto == Defecto::LastreDeMemoria)
            })
            .expect("un caso con lastre");
        assert_eq!(CasoGuardado::de(lastre).lugar_por.as_deref(), Some("sonda"));
        for caso in medida.casos.iter().filter(|c| {
            c.inyeccion
                .as_ref()
                .is_none_or(|i| i.defecto != Defecto::LastreDeMemoria)
        }) {
            assert_eq!(
                CasoGuardado::de(caso).lugar_por,
                None,
                "caso {}",
                caso.indice
            );
        }
    }

    /// Tarea 143, punto 3: `lugar_por` nombra la regla que puso el lastre. Solo el lastre tiene lugar.
    #[test]
    fn sonda_lastre_lugar_por_nombra_quien_eligio_el_lastre() {
        assert_eq!(lugar_por_de(Defecto::LastreDeMemoria, true), Some("sonda"));
        assert_eq!(lugar_por_de(Defecto::LastreDeMemoria, false), None);
        assert_eq!(lugar_por_de(Defecto::BucleCuadratico, true), None);
        assert_eq!(lugar_por_de(Defecto::CuerpoVaciado, false), None);
    }

    /// Tarea 143, punto 5: un error de la sonda llega a los avisos que `calibrar` imprime.
    #[test]
    fn sonda_lastre_error_de_la_sonda_llega_a_los_avisos() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = home.path().join("oraculos").join("calibra-fixture");
        fs::create_dir_all(&carpeta).expect("carpeta de la tarea");
        let _ = tarea_en(&carpeta, "\n[eficiencia]\ncmd = \"true\"\npiso = 1000.0\n");
        let repo = copia_fixture();
        let base = eficiencia_base();
        let evaluador = |_: &Tarea, _: &Path, opciones: &OpcionesOraculo| {
            if matches!(opciones.target, Target::Guardar(_))
                && super::sonda_lastre::sonda_lastre_pedida()
            {
                super::sonda_lastre::dejar_sonda_lastre(Err("sonda de lastre: motivo".into()));
            }
            Ok(base.clone())
        };
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "eficiencia",
            2,
            42,
            Some(repo.path()),
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra eficiencia");
        assert_eq!(
            calibrada.avisos,
            vec!["sonda de lastre: motivo".to_string()]
        );
    }

    /// Tarea 143, punto 5: sin resultado de la sonda, el aviso dice que no corrió.
    #[test]
    fn sonda_lastre_sin_resultado_llega_a_los_avisos() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = home.path().join("oraculos").join("calibra-fixture");
        fs::create_dir_all(&carpeta).expect("carpeta de la tarea");
        let _ = tarea_en(&carpeta, "\n[eficiencia]\ncmd = \"true\"\npiso = 1000.0\n");
        let repo = copia_fixture();
        let base = eficiencia_base();
        let evaluador = |_: &Tarea, _: &Path, _: &OpcionesOraculo| Ok(base.clone());
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "eficiencia",
            2,
            42,
            Some(repo.path()),
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra eficiencia");
        assert_eq!(calibrada.avisos, vec![MOTIVO_SONDA_NO_CORRIO.to_string()]);
    }

    /// Tarea 143, punto 4: una fila y un renglón viejos, sin los campos nuevos, se leen con su valor por defecto.
    #[test]
    fn sonda_lastre_renglon_viejo_se_lee_con_el_valor_por_defecto() {
        let fila = fila_de_prueba("tarea", 1.0);
        let mut valor = serde_json::to_value(&fila).expect("fila a json");
        valor
            .as_object_mut()
            .expect("objeto")
            .remove("sonda_lastre");
        let vieja: Fila = serde_json::from_value(valor).expect("fila vieja");
        assert_eq!(vieja.sonda_lastre, SondaLastre::default());
        let caso: CasoGuardado = serde_json::from_str(
            r#"{"caso":0,"es_defecto":true,"detectado":false,"defecto":"lastre_de_memoria"}"#,
        )
        .expect("renglón viejo");
        assert_eq!(caso.lugar_por, None);
    }

    /// Tarea 132: sin defectos aplicables, la fila dice por qué y la base no se evalúa.
    #[test]
    fn calibra_lista_vacia_de_defectos_da_fila_no_aplica_sin_evaluar() {
        let dir = copia_fixture();
        let tarea = tarea_en(dir.path(), "");
        let llamadas = AtomicUsize::new(0);
        let base = eficiencia_base();
        let evaluador = |_: &Path, _: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            llamadas.fetch_add(1, Ordering::SeqCst);
            Ok(base.clone())
        };
        let medida = calibrar_medida_con_defectos(
            &tarea,
            Dimension::Eficiencia,
            10,
            42,
            dir.path(),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
            Vec::new(),
        )
        .expect("hay fila");
        let fila = medida.fila.expect("fila");
        assert_eq!(
            fila.no_aplica.as_deref(),
            Some(MOTIVO_SIN_DEFECTOS_APLICABLES)
        );
        assert_eq!(llamadas.load(Ordering::SeqCst), 0, "no llama al evaluador");
        assert!(medida.casos.is_empty() && medida.no_aplicables.is_empty());
    }

    /// Base de Eficiencia con `no_aplica` del puntaje: la fila sale no aplicable y no corre casos ni base repetida.
    fn eficiencia_base_no_aplica(motivo: &str) -> Veredicto {
        let mut base = eficiencia_base();
        base.puntajes[0].no_aplica = Some(motivo.into());
        base
    }

    /// Tarea 204: la base sin línea de referencia (no compila o sin tests) sale como fila no aplicable.
    fn calibra_eficiencia_con_base_no_aplica(motivo: &str) {
        let dir = copia_fixture();
        let tarea = tarea_en(dir.path(), "");
        let llamadas = AtomicUsize::new(0);
        let base = eficiencia_base_no_aplica(motivo);
        let evaluador = |_: &Path, _: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            llamadas.fetch_add(1, Ordering::SeqCst);
            Ok(base.clone())
        };
        let medida = calibrar_medida_con_defectos(
            &tarea,
            Dimension::Eficiencia,
            10,
            42,
            dir.path(),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
            vec![Defecto::LastreDeMemoria],
        )
        .expect("hay fila");
        let fila = medida.fila.expect("fila");
        assert_eq!(fila.no_aplica.as_deref(), Some(motivo));
        assert!(medida.casos.is_empty() && medida.no_aplicables.is_empty());
        assert_eq!(llamadas.load(Ordering::SeqCst), 1, "solo la base");
    }

    #[test]
    fn calibra_eficiencia_con_base_no_aplica_por_inicial_sin_tests_sale_no_aplica() {
        calibra_eficiencia_con_base_no_aplica(crate::oracle::eficiencia::MOTIVO_INICIAL_SIN_TESTS);
    }

    #[test]
    fn calibra_eficiencia_con_base_no_aplica_por_sin_linea_base_sale_no_aplica() {
        calibra_eficiencia_con_base_no_aplica(crate::oracle::eficiencia::MOTIVO_SIN_LINEA_BASE);
    }

    /// Regresión: con la base con valor la calibración sigue y corre los casos.
    #[test]
    fn calibra_eficiencia_con_base_con_valor_corre_los_casos() {
        let dir = copia_fixture();
        let tarea = tarea_en(dir.path(), "");
        let llamadas = AtomicUsize::new(0);
        let base = eficiencia_base();
        let evaluador = |_: &Path, _: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            llamadas.fetch_add(1, Ordering::SeqCst);
            Ok(base.clone())
        };
        let medida = calibrar_medida_con_defectos(
            &tarea,
            Dimension::Eficiencia,
            10,
            42,
            dir.path(),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
            vec![Defecto::LastreDeMemoria],
        )
        .expect("hay fila");
        let fila = medida.fila.expect("fila");
        assert_eq!(fila.no_aplica, None);
        assert!(
            llamadas.load(Ordering::SeqCst) > 1,
            "la base y los casos corren"
        );
    }

    /// Tarea 132: el filtro quita el bucle de una tarea sin `[eficiencia]` y deja el lastre.
    #[test]
    fn filtrar_aplicables_quita_el_bucle_sin_eficiencia() {
        let (_sin, sin) = tarea_prueba();
        assert_eq!(
            filtrar_aplicables(&sin, vec![Defecto::BucleCuadratico]),
            Vec::<Defecto>::new()
        );
        assert_eq!(
            filtrar_aplicables(
                &sin,
                vec![Defecto::BucleCuadratico, Defecto::LastreDeMemoria]
            ),
            vec![Defecto::LastreDeMemoria]
        );
        let (_con_dir, con) = tarea_prueba_con_eficiencia();
        assert_eq!(
            filtrar_aplicables(&con, vec![Defecto::BucleCuadratico]),
            vec![Defecto::BucleCuadratico]
        );
    }

    /// Ejecutor que cuenta sus llamadas y responde como un lado sano de Eficiencia: un paquete `app` y un test `a`.
    struct Contado<'a> {
        llamadas: &'a AtomicUsize,
    }

    impl EjecutorHerramienta for Contado<'_> {
        fn ejecutar(&self, cmd: &str) -> Result<SalidaHerramienta, ErrorOraculo> {
            self.llamadas.fetch_add(1, Ordering::SeqCst);
            let mut salida = SalidaHerramienta::default();
            if cmd.contains("cargo metadata") {
                salida.archivos.insert(
                    "metadata.json".into(),
                    r#"{"packages":[{"name":"app","targets":[{"kind":["bin"],"name":"app"}]}]}"#
                        .into(),
                );
            } else if cmd.contains("junit.xml") {
                salida.archivos.insert(
                    "lista.xml".into(),
                    r#"<testsuites><testsuite name="x"><testcase name="a" classname="c"/></testsuite></testsuites>"#
                        .into(),
                );
            } else if cmd.contains("cargo clean") {
                salida.stdout = "ROOT_NS 2000000000\nROOT_BUILD 0\nROOT_SIZE 500\n".into();
            } else if cmd.contains("--no-run") {
                salida.stdout = "ROOT_COMPILAR 0\n".into();
            } else if cmd.contains("ROOT_NS") {
                salida.stdout = "ROOT_NS 1500000000\nROOT_MEM 1000\n".into();
            }
            Ok(salida)
        }
    }

    /// Tarea 131, punto 4: la base mide los dos lados de Eficiencia y cada caso mide solo el repo.
    #[test]
    fn calibra_eficiencia_la_base_mide_los_dos_lados_y_cada_caso_mide_uno() {
        let dir = copia_fixture();
        let tmp = tempfile::tempdir().expect("temporal");
        let base = Veredicto {
            puntajes: vec![Puntaje {
                inestables: Vec::new(),
                motivo_sin_calibrar: None,
                dimension: Dimension::Eficiencia,
                valor: 1.0,
                calibrada: false,
                exactitud_balanceada: None,
                items: vec![],
                sin_veredicto: None,
                no_aplica: None,
                faltantes: Vec::new(),
            }],
            ..Veredicto::default()
        };
        let tarea = tarea_en(
            dir.path(),
            "\n[eficiencia]\ncmd = \"true\"\npiso = 1000.0\n\n[calibracion]\ncamino_caliente = [\"ejecutar\"]\n",
        );
        let ini_base = AtomicUsize::new(0);
        let rep_base = AtomicUsize::new(0);
        let ini_casos = AtomicUsize::new(0);
        let rep_casos = AtomicUsize::new(0);
        let ev_falso = falso(dir.path(), &base, |_, _, base| base.clone());
        let evaluador = |ruta: &Path, _: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            // La base es la ruta del repo bueno. Los casos son copias en otra carpeta.
            let (ini, rep) = if ruta == dir.path() {
                (&ini_base, &rep_base)
            } else {
                (&ini_casos, &rep_casos)
            };
            let mut avisos = Vec::new();
            crate::oracle::eficiencia::medir(
                &Contado { llamadas: ini },
                &Contado { llamadas: rep },
                tmp.path(),
                &mut avisos,
            );
            ev_falso(ruta)
        };
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Eficiencia,
            10,
            42,
            dir.path(),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        assert!(medida.fila.is_some());
        assert!(
            ini_base.load(Ordering::SeqCst) > 0,
            "la base mide el lado inicial"
        );
        assert!(rep_base.load(Ordering::SeqCst) > 0, "la base mide el repo");
        assert!(
            rep_casos.load(Ordering::SeqCst) > 0,
            "los casos miden el repo"
        );
        // Tarea 133: cada caso corre solo el ancla del lado inicial: compilar tests, tests y compilación.
        let llamadas_inicial = ini_casos.load(Ordering::SeqCst);
        assert!(
            llamadas_inicial > 0 && llamadas_inicial.is_multiple_of(3),
            "cada caso llama al lado inicial solo por el ancla: {llamadas_inicial}"
        );
    }

    /// Carpetas de `/salida` que recibe cada lado de Eficiencia en una calibración, y cuántas veces juzga el evaluador.
    #[derive(Default)]
    struct CarpetasEficiencia {
        ini: Mutex<Vec<PathBuf>>,
        rep: Mutex<Vec<PathBuf>>,
        llamadas: AtomicUsize,
        evaluaciones: AtomicUsize,
    }

    /// Ejecutor de un lado de Eficiencia que anota la carpeta de cada `ejecutar_en`. Responde como `Contado`.
    struct EnCarpeta<'a> {
        carpetas: &'a Mutex<Vec<PathBuf>>,
        llamadas: &'a AtomicUsize,
    }

    impl EjecutorHerramienta for EnCarpeta<'_> {
        fn ejecutar(&self, cmd: &str) -> Result<SalidaHerramienta, ErrorOraculo> {
            Contado {
                llamadas: self.llamadas,
            }
            .ejecutar(cmd)
        }

        fn ejecutar_en(&self, cmd: &str, salida: &Path) -> Result<SalidaHerramienta, ErrorOraculo> {
            self.carpetas
                .lock()
                .expect("carpetas")
                .push(salida.to_path_buf());
            self.ejecutar(cmd)
        }
    }

    const TAREA_EFICIENCIA_TOML: &str = "\n[eficiencia]\ncmd = \"true\"\npiso = 1000.0\n\n[calibracion]\ncamino_caliente = [\"ejecutar\"]\n";

    /// Base de Eficiencia sin ítems del juez: el evaluador la devuelve tal cual.
    fn veredicto_base_de_eficiencia() -> Veredicto {
        Veredicto {
            puntajes: vec![Puntaje {
                inestables: Vec::new(),
                motivo_sin_calibrar: None,
                dimension: Dimension::Eficiencia,
                valor: 1.0,
                calibrada: false,
                exactitud_balanceada: None,
                items: vec![],
                sin_veredicto: None,
                no_aplica: None,
                faltantes: Vec::new(),
            }],
            ..Veredicto::default()
        }
    }

    /// Mide los dos lados de Eficiencia como lo haría el evaluador de una calibración, anotando carpetas.
    fn medir_lados_de_prueba(carpetas: &CarpetasEficiencia, tmp: &Path) {
        carpetas.evaluaciones.fetch_add(1, Ordering::SeqCst);
        let _ = crate::oracle::eficiencia::medir(
            &EnCarpeta {
                carpetas: &carpetas.ini,
                llamadas: &carpetas.llamadas,
            },
            &EnCarpeta {
                carpetas: &carpetas.rep,
                llamadas: &carpetas.llamadas,
            },
            tmp,
            &mut Vec::new(),
        );
    }

    /// Punto 2 de la Tarea 133: la base y dos casos usan la misma carpeta fija en cada lado.
    #[test]
    fn calibra_eficiencia_la_base_y_dos_casos_reciben_la_misma_carpeta_del_repo() {
        let dir = copia_fixture();
        let tmp = tempfile::tempdir().expect("temporal");
        let base = veredicto_base_de_eficiencia();
        let tarea = tarea_en(dir.path(), TAREA_EFICIENCIA_TOML);
        let carpetas = CarpetasEficiencia::default();
        let ev_falso = falso(dir.path(), &base, |_, _, base| base.clone());
        let evaluador = |ruta: &Path, _: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            medir_lados_de_prueba(&carpetas, tmp.path());
            ev_falso(ruta)
        };
        calibrar_medida_con_hilos(
            &tarea,
            Dimension::Eficiencia,
            10,
            42,
            dir.path(),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            4,
            None,
            None,
        )
        .expect("mide");
        assert!(
            carpetas.evaluaciones.load(Ordering::SeqCst) >= 3,
            "la base y dos casos"
        );
        let rep = carpetas.rep.lock().expect("rep").clone();
        let ini = carpetas.ini.lock().expect("ini").clone();
        assert!(rep.iter().all(|c| *c == rep[0]), "repo: {rep:?}");
        assert!(ini.iter().all(|c| *c == ini[0]), "inicial: {ini:?}");
        assert_ne!(ini[0], rep[0]);
    }

    /// Punto 2 de la Tarea 133: al terminar la calibración, la carpeta fija de Eficiencia ya no existe.
    #[test]
    fn calibra_eficiencia_la_carpeta_no_existe_despues_de_calibrar() {
        let dir = copia_fixture();
        let tmp = tempfile::tempdir().expect("temporal");
        let base = veredicto_base_de_eficiencia();
        let tarea = tarea_en(dir.path(), TAREA_EFICIENCIA_TOML);
        let carpetas = CarpetasEficiencia::default();
        let ev_falso = falso(dir.path(), &base, |_, _, base| base.clone());
        let evaluador = |ruta: &Path, _: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            medir_lados_de_prueba(&carpetas, tmp.path());
            ev_falso(ruta)
        };
        calibrar_medida_con_hilos(
            &tarea,
            Dimension::Eficiencia,
            10,
            42,
            dir.path(),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        let rep = carpetas.rep.lock().expect("rep")[0].clone();
        let carpeta = rep.parent().expect("carpeta de Eficiencia");
        assert_eq!(
            carpeta.file_name(),
            Some("eficiencia".as_ref()),
            "{carpeta:?}"
        );
        assert!(!carpeta.exists(), "{carpeta:?}");
    }

    /// Punto 2 de la Tarea 133: un caso que da error no deja la carpeta fija de Eficiencia.
    #[test]
    fn calibra_eficiencia_la_carpeta_se_borra_tambien_si_un_caso_da_error() {
        let dir = copia_fixture();
        let tmp = tempfile::tempdir().expect("temporal");
        let base = veredicto_base_de_eficiencia();
        let tarea = tarea_en(dir.path(), TAREA_EFICIENCIA_TOML);
        let carpetas = CarpetasEficiencia::default();
        let ev_falso = falso(dir.path(), &base, |_, _, base| base.clone());
        let evaluador = |ruta: &Path, _: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            medir_lados_de_prueba(&carpetas, tmp.path());
            if ruta == dir.path() {
                ev_falso(ruta)
            } else {
                Err(ErrorOraculo::Infra("corte de prueba".into()))
            }
        };
        let error = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Eficiencia,
            10,
            42,
            dir.path(),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .err()
        .expect("un caso da error");
        assert!(matches!(error, ErrorOraculo::Infra(_)), "{error}");
        let rep = carpetas.rep.lock().expect("rep")[0].clone();
        let carpeta = rep.parent().expect("carpeta de Eficiencia");
        assert!(!carpeta.exists(), "{carpeta:?}");
    }

    /// Punto 4 de la Tarea 133: con carpeta fija los casos corren en serie aunque se pidan cuatro hilos.
    #[test]
    fn calibra_eficiencia_con_carpeta_fija_corre_los_casos_en_serie() {
        let dir = copia_fixture();
        let tmp = tempfile::tempdir().expect("temporal");
        let base = veredicto_base_de_eficiencia();
        let tarea = tarea_en(dir.path(), TAREA_EFICIENCIA_TOML);
        let carpetas = CarpetasEficiencia::default();
        let ev_falso = falso(dir.path(), &base, |_, _, base| base.clone());
        let en_vuelo = AtomicUsize::new(0);
        let maximo = AtomicUsize::new(0);
        let casos = AtomicUsize::new(0);
        let evaluador = |ruta: &Path, _: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            medir_lados_de_prueba(&carpetas, tmp.path());
            if ruta != dir.path() {
                casos.fetch_add(1, Ordering::SeqCst);
                let ahora = en_vuelo.fetch_add(1, Ordering::SeqCst) + 1;
                maximo.fetch_max(ahora, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(20));
                en_vuelo.fetch_sub(1, Ordering::SeqCst);
            }
            ev_falso(ruta)
        };
        calibrar_medida_con_hilos(
            &tarea,
            Dimension::Eficiencia,
            10,
            42,
            dir.path(),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            4,
            None,
            None,
        )
        .expect("mide");
        assert!(casos.load(Ordering::SeqCst) >= 2, "hay casos");
        assert_eq!(maximo.load(Ordering::SeqCst), 1, "los casos se solapan");
    }

    /// Punto 2 de la Tarea 121: una base sin veredicto da fila sin casos. Antes era `ErrorOraculo::Infra`.
    #[test]
    fn calibra_base_sin_veredicto_da_fila_sin_casos() {
        let base = sin(&veredicto_base());
        let (_t, tarea) = tarea_prueba();
        let ev = falso(Path::new(FIXTURE), &base, |_, _, base| base.clone());
        let fila = calibrar_con(
            &tarea,
            Dimension::Seguridad,
            20,
            42,
            Path::new(FIXTURE),
            &ev,
        )
        .expect("una base sin veredicto da fila");
        assert!(
            fila.base_sin_veredicto
                .as_deref()
                .is_some_and(|t| t.starts_with("juicio 1 de la base sin veredicto:")),
            "{fila:?}"
        );
        assert_eq!((fila.n, fila.defectos, fila.limpios), (0, 0, 0), "{fila:?}");
        assert_eq!(fila.no_aplica, None, "{fila:?}");
    }

    /// Punto 3: la fila de la base sin veredicto dice el motivo del puntaje. Sin puntaje, dice que no figura.
    #[test]
    fn calibra_base_sin_veredicto_dice_el_motivo() {
        let (_t, tarea) = tarea_prueba();
        let con_motivo_base = con_motivo(&veredicto_base(), "falta la sonda de seguridad");
        let ev = falso(Path::new(FIXTURE), &con_motivo_base, |_, _, base| {
            base.clone()
        });
        let fila = calibrar_con(
            &tarea,
            Dimension::Seguridad,
            20,
            42,
            Path::new(FIXTURE),
            &ev,
        )
        .expect("una base sin veredicto da fila");
        let texto = fila.base_sin_veredicto.clone().unwrap_or_default();
        assert!(
            texto.starts_with("juicio 1 de la base sin veredicto:"),
            "{texto}"
        );
        assert!(texto.contains(": falta la sonda de seguridad"), "{texto}");

        let sin_puntaje = Veredicto::default();
        let ev = falso(Path::new(FIXTURE), &sin_puntaje, |_, _, base| base.clone());
        let fila = calibrar_con(
            &tarea,
            Dimension::Seguridad,
            20,
            42,
            Path::new(FIXTURE),
            &ev,
        )
        .expect("una base sin puntaje da fila");
        let texto = fila.base_sin_veredicto.unwrap_or_default();
        assert!(
            texto.contains(": la dimensión no figura en el veredicto de la base"),
            "{texto}"
        );
    }

    #[test]
    fn calibra_funciona_tiene_defecto_y_n_cero_es_uso() {
        let base = veredicto_base();
        let (_t, tarea) = tarea_prueba();
        let ev = falso(Path::new(FIXTURE), &base, |_, _, base| base.clone());
        // Desde la Tarea 63 toda dimensión tiene al menos un defecto: Funciona tiene `ComportamientoRoto`.
        let funciona = calibrar_con(&tarea, Dimension::Funciona, 2, 42, Path::new(FIXTURE), &ev);
        assert!(
            !matches!(&funciona, Err(e) if e.codigo_de_salida() == 2),
            "Funciona ya no sale con 2 por falta de defectos"
        );
        let n_cero = calibrar_con(&tarea, Dimension::Seguridad, 0, 42, Path::new(FIXTURE), &ev)
            .expect_err("n cero");
        assert_eq!(n_cero.codigo_de_salida(), 2);
    }

    #[test]
    fn calibra_repo_de_tarea_se_resuelve_desde_su_carpeta() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = home.path().join("oraculos").join("calibra-fixture");
        std::fs::create_dir_all(&carpeta).expect("carpeta");
        let repo = carpeta.join("repo-bueno");
        std::fs::create_dir_all(&repo).expect("repo");
        super::inyectar::pruebas::copiar(Path::new(FIXTURE), &repo);
        let _ = tarea_en(&carpeta, "\n[calibracion]\nrepo = \"repo-bueno\"\n");
        let vistos = Mutex::new(Vec::<PathBuf>::new());
        let evaluador = |_: &Tarea, ruta: &Path, _: &OpcionesOraculo| {
            vistos.lock().expect("lock").push(ruta.to_path_buf());
            Ok(veredicto_base())
        };
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "seguridad",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .map(|c| c.fila)
        .expect("calibra con el repo de la tarea");
        assert_eq!(vistos.lock().expect("lock")[0], repo);
    }

    /// Lector de digest falso: no corre podman. Devuelve el mismo digest para cualquier imagen.
    fn digest_falso(_: &str) -> Option<String> {
        Some("sha256:fijo".to_string())
    }

    /// Home con la tarea `calibra-fixture` y su repo bueno en `repo-bueno`. El home vive con el test.
    fn home_de_calibracion() -> TempDir {
        let home = tempfile::tempdir().expect("home");
        let carpeta = home.path().join("oraculos").join("calibra-fixture");
        std::fs::create_dir_all(&carpeta).expect("carpeta");
        let repo = carpeta.join("repo-bueno");
        std::fs::create_dir_all(&repo).expect("repo");
        super::inyectar::pruebas::copiar(Path::new(FIXTURE), &repo);
        let _ = tarea_en(&carpeta, "\n[calibracion]\nrepo = \"repo-bueno\"\n");
        home
    }

    #[test]
    fn calibra_tarea_usa_el_digest_del_lector_para_decidir_el_reuso() {
        let home = home_de_calibracion();
        // La primera lectura es la de la base: `fijo`. Las demás dan otro digest, así que ningún caso reusa.
        let lecturas = AtomicUsize::new(0);
        let imagenes = Mutex::new(Vec::<String>::new());
        let lector = |imagen: &str| {
            imagenes.lock().expect("lock").push(imagen.to_string());
            let n = lecturas.fetch_add(1, Ordering::SeqCst);
            Some(if n == 0 { "sha256:fijo" } else { "sha256:otro" }.to_string())
        };
        let registro = Mutex::new(Vec::<&'static str>::new());
        let evaluador = |_: &Tarea, _: &Path, opciones: &OpcionesOraculo| {
            let quien = match &opciones.target {
                Target::Guardar(destino) => {
                    fs::create_dir_all(destino).expect("carpeta del target de la base");
                    "guardar"
                }
                Target::Inicial(_) => "inicial",
                Target::Ninguno => "ninguno",
            };
            registro.lock().expect("lock").push(quien);
            Ok(veredicto_base())
        };
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "seguridad",
            2,
            42,
            None,
            None,
            &evaluador,
            &lector,
        )
        .expect("calibra con el lector");
        assert_eq!(imagenes.lock().expect("lock")[0], "root-oraculo-rust:1");
        let registro = registro.into_inner().expect("lock");
        assert_eq!(registro[0], "guardar", "{registro:?}");
        assert!(registro.len() > 1, "hay casos: {registro:?}");
        assert!(
            registro[1..].iter().all(|q| *q == "ninguno"),
            "con otro digest ningún caso reusa el target: {registro:?}"
        );
    }

    #[test]
    fn calibra_tarea_lee_el_digest_una_vez_en_la_base_y_una_por_caso() {
        let home = home_de_calibracion();
        let llamadas = AtomicUsize::new(0);
        let lector = |_: &str| {
            llamadas.fetch_add(1, Ordering::SeqCst);
            Some("sha256:fijo".to_string())
        };
        let evaluador = |_: &Tarea, _: &Path, opciones: &OpcionesOraculo| {
            if let Target::Guardar(destino) = &opciones.target {
                fs::create_dir_all(destino).expect("carpeta del target de la base");
            }
            Ok(veredicto_base())
        };
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "seguridad",
            2,
            42,
            None,
            None,
            &evaluador,
            &lector,
        )
        .expect("calibra con el lector");
        // Hallazgo: no cambia el producto. El lector corre una vez en la base.
        // Después corre una vez por cada evaluación de caso (`evaluar_copia`).
        // Con n = 2 son 3 llamadas.
        assert_eq!(llamadas.load(Ordering::SeqCst), 1 + 2);
    }

    /// Pruebas con `con_tests/` en la tarea: usa esa carpeta aunque venga `--repo`, y la fila lo dice.
    #[test]
    fn calibra_pruebas_usa_con_tests_de_la_tarea_y_la_fila_lo_dice() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = home.path().join("oraculos").join("calibra-fixture");
        let con_tests = carpeta.join("con_tests");
        std::fs::create_dir_all(&con_tests).expect("con_tests");
        super::inyectar::pruebas::copiar(Path::new(FIXTURE), &con_tests);
        let repo_cli = home.path().join("repo-cli");
        std::fs::create_dir_all(&repo_cli).expect("repo cli");
        let _ = tarea_en(&carpeta, "");
        let vistos = Mutex::new(Vec::<PathBuf>::new());
        let evaluador = |_: &Tarea, ruta: &Path, _: &OpcionesOraculo| {
            vistos.lock().expect("lock").push(ruta.to_path_buf());
            Ok(veredicto_de_pruebas())
        };
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "pruebas",
            2,
            42,
            Some(repo_cli.as_path()),
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra Pruebas con con_tests");
        assert_eq!(vistos.lock().expect("lock")[0], con_tests);
        assert_eq!(calibrada.fila.repo_origen.as_deref(), Some("con_tests"));
        assert_eq!(
            calibrada.avisos,
            vec!["se usó con_tests/ en vez de --repo".to_string()]
        );
    }

    /// Pruebas con `con_tests/` y sin `--repo`: no hay nada que avisar, y la fila sí dice el origen.
    #[test]
    fn calibra_pruebas_con_con_tests_sin_repo_cli_no_avisa() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = home.path().join("oraculos").join("calibra-fixture");
        let con_tests = carpeta.join("con_tests");
        std::fs::create_dir_all(&con_tests).expect("con_tests");
        super::inyectar::pruebas::copiar(Path::new(FIXTURE), &con_tests);
        let _ = tarea_en(&carpeta, "");
        let evaluador = |_: &Tarea, _: &Path, _: &OpcionesOraculo| Ok(veredicto_de_pruebas());
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "pruebas",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra Pruebas con con_tests sin --repo");
        assert!(calibrada.avisos.is_empty(), "sin --repo no hay aviso");
        assert_eq!(calibrada.fila.repo_origen.as_deref(), Some("con_tests"));
    }

    /// Pruebas con `--repo` y sin `con_tests/`: usa `--repo`, sin aviso y sin origen en la fila.
    #[test]
    fn calibra_pruebas_con_repo_cli_sin_con_tests_no_avisa() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = carpeta_con_repo_bueno(home.path());
        let repo_cli = home.path().join("repo-cli");
        std::fs::create_dir_all(&repo_cli).expect("repo cli");
        let vistos = Mutex::new(Vec::<PathBuf>::new());
        let evaluador = |_: &Tarea, ruta: &Path, _: &OpcionesOraculo| {
            vistos.lock().expect("lock").push(ruta.to_path_buf());
            Ok(veredicto_de_pruebas())
        };
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "pruebas",
            2,
            42,
            Some(repo_cli.as_path()),
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra Pruebas con --repo sin con_tests");
        assert_eq!(vistos.lock().expect("lock")[0], repo_cli);
        assert!(calibrada.avisos.is_empty(), "sin con_tests no hay aviso");
        assert_eq!(calibrada.fila.repo_origen, None);
        let _ = carpeta;
    }

    /// Pruebas sin `con_tests/`: usa el repo de `[calibracion]` y la fila no dice de dónde salió.
    #[test]
    fn calibra_pruebas_sin_con_tests_la_fila_no_lo_dice() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = carpeta_con_repo_bueno(home.path());
        let repo = carpeta.join("repo-bueno");
        let vistos = Mutex::new(Vec::<PathBuf>::new());
        let evaluador = |_: &Tarea, ruta: &Path, _: &OpcionesOraculo| {
            vistos.lock().expect("lock").push(ruta.to_path_buf());
            Ok(veredicto_de_pruebas())
        };
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "pruebas",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra Pruebas sin con_tests");
        assert_eq!(vistos.lock().expect("lock")[0], repo);
        assert_eq!(calibrada.fila.repo_origen, None);
    }

    /// La carpeta temporal de la base vive dentro de `home/tmp`, no en el `/tmp` del sistema.
    #[test]
    fn calibra_carpeta_temporal_queda_dentro_de_home_tmp() {
        let home = tempfile::tempdir().expect("home");
        carpeta_con_repo_bueno(home.path());
        let destinos = Mutex::new(Vec::<PathBuf>::new());
        let evaluador = |_: &Tarea, _: &Path, opciones: &OpcionesOraculo| {
            if let Target::Guardar(destino) = &opciones.target {
                destinos.lock().expect("lock").push(destino.clone());
            }
            Ok(veredicto_base())
        };
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "seguridad",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra");
        let vistos = destinos.lock().expect("lock");
        assert_eq!(vistos.len(), 1, "la base recibe un target: {vistos:?}");
        assert!(
            vistos[0].starts_with(home.path().join("tmp")),
            "la carpeta temporal no está en home/tmp: {}",
            vistos[0].display()
        );
    }

    /// Al terminar la calibración, su carpeta temporal ya no existe. Pasa también si la base falla.
    #[test]
    fn calibra_carpeta_temporal_se_borra_al_terminar_aunque_falle() {
        let home = tempfile::tempdir().expect("home");
        carpeta_con_repo_bueno(home.path());
        let destinos = Mutex::new(Vec::<PathBuf>::new());
        let evaluador =
            |_: &Tarea, _: &Path, opciones: &OpcionesOraculo| -> Result<Veredicto, ErrorOraculo> {
                if let Target::Guardar(destino) = &opciones.target {
                    destinos.lock().expect("lock").push(destino.clone());
                }
                Err(ErrorOraculo::Infra("evaluador roto".into()))
            };
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "seguridad",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect_err("el evaluador falla");
        let vistos = destinos.lock().expect("lock");
        let destino = vistos.first().expect("la base recibe un target");
        let carpeta = destino.parent().expect("carpeta temporal");
        assert!(
            !carpeta.exists(),
            "la carpeta temporal sobrevive a la calibración: {}",
            carpeta.display()
        );
    }

    /// Entrega sin `[entrega]` y con un repo sin Dockerfile: la fila es no aplicable. Ni la base ni los casos corren.
    #[test]
    fn calibra_entrega_sin_entrega_ni_dockerfile_es_no_aplica() {
        let home = tempfile::tempdir().expect("home");
        // El fixture trae un Dockerfile en la raíz: se quita de la copia del repo bueno.
        let carpeta = carpeta_con_repo_bueno(home.path());
        std::fs::remove_file(carpeta.join("repo-bueno").join("Dockerfile"))
            .expect("sin Dockerfile");
        let llamadas = AtomicUsize::new(0);
        let evaluador = |_: &Tarea, _: &Path, _: &OpcionesOraculo| {
            llamadas.fetch_add(1, Ordering::SeqCst);
            Ok(Veredicto::default())
        };
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "entrega",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("una entrega no aplicable sale con Ok");
        assert_eq!(llamadas.load(Ordering::SeqCst), 0, "el evaluador no corre");
        assert_eq!(
            calibrada.fila.no_aplica.as_deref(),
            Some("no aplica: la tarea no define [entrega] y el repo no tiene Dockerfile")
        );
        assert!(calibrada.casos.is_none(), "sin casos");
        let guardadas = Calibraciones::cargar(home.path()).expect("carga");
        assert_eq!(guardadas.filas.len(), 1, "la fila se guarda");
        assert_eq!(guardadas.filas[0], calibrada.fila);
    }

    /// Entrega sin `[entrega]` pero con Dockerfile en la raíz del repo: no es no aplicable. El evaluador corre.
    #[test]
    fn calibra_entrega_sin_entrega_con_dockerfile_mide_como_siempre() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = carpeta_con_repo_bueno(home.path());
        std::fs::write(
            carpeta.join("repo-bueno").join("Dockerfile"),
            "FROM scratch\n",
        )
        .expect("dockerfile");
        let llamadas = AtomicUsize::new(0);
        let evaluador = |_: &Tarea, _: &Path, _: &OpcionesOraculo| {
            llamadas.fetch_add(1, Ordering::SeqCst);
            Ok(Veredicto::default())
        };
        let resultado = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "entrega",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        );
        assert!(
            llamadas.load(Ordering::SeqCst) > 0,
            "con Dockerfile el evaluador corre"
        );
        if let Ok(calibrada) = &resultado {
            assert_eq!(
                calibrada.fila.no_aplica, None,
                "con Dockerfile no hay no aplica"
            );
        }
    }

    /// Eficiencia en Rust con `bootstrap/` y sin `[eficiencia]`: la evaluación la mide. El evaluador corre.
    #[test]
    fn calibra_eficiencia_rust_con_bootstrap_sin_eficiencia_mide() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = carpeta_con_repo_bueno(home.path());
        std::fs::create_dir_all(carpeta.join("bootstrap")).expect("bootstrap");
        let llamadas = AtomicUsize::new(0);
        let evaluador = |_: &Tarea, _: &Path, _: &OpcionesOraculo| {
            llamadas.fetch_add(1, Ordering::SeqCst);
            Ok(Veredicto::default())
        };
        let resultado = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "eficiencia",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        );
        assert!(
            llamadas.load(Ordering::SeqCst) > 0,
            "con bootstrap/ el evaluador corre"
        );
        if let Ok(calibrada) = &resultado {
            assert_eq!(
                calibrada.fila.no_aplica, None,
                "con bootstrap/ no hay no aplica"
            );
        }
    }

    /// Eficiencia en Python sin `[eficiencia]`: la fila es no aplicable con el motivo de la sonda. Nada corre.
    #[test]
    fn calibra_eficiencia_python_sin_eficiencia_es_no_aplica_por_lenguaje() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = carpeta_con_repo_bueno(home.path());
        let ruta_tarea = carpeta.join("tarea.toml");
        let texto = std::fs::read_to_string(&ruta_tarea).expect("lee la tarea");
        std::fs::write(
            &ruta_tarea,
            texto.replace("lenguaje = \"rust\"", "lenguaje = \"python\""),
        )
        .expect("escribe la tarea");
        let llamadas = AtomicUsize::new(0);
        let evaluador = |_: &Tarea, _: &Path, _: &OpcionesOraculo| {
            llamadas.fetch_add(1, Ordering::SeqCst);
            Ok(Veredicto::default())
        };
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "eficiencia",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("una eficiencia no aplicable sale con Ok");
        assert_eq!(llamadas.load(Ordering::SeqCst), 0, "el evaluador no corre");
        assert_eq!(
            calibrada.fila.no_aplica.as_deref(),
            Some(crate::oracle::perfiles::herramientas::MOTIVO_SIN_EFICIENCIA)
        );
        assert!(calibrada.casos.is_none(), "sin casos");
    }

    /// Eficiencia en Rust sin `[eficiencia]` ni `bootstrap/`: no hay estado inicial. La fila lleva ese motivo.
    #[test]
    fn calibra_eficiencia_rust_sin_bootstrap_es_no_aplica_por_estado_inicial() {
        let home = tempfile::tempdir().expect("home");
        carpeta_con_repo_bueno(home.path());
        let llamadas = AtomicUsize::new(0);
        let evaluador = |_: &Tarea, _: &Path, _: &OpcionesOraculo| {
            llamadas.fetch_add(1, Ordering::SeqCst);
            Ok(Veredicto::default())
        };
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "eficiencia",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("una eficiencia no aplicable sale con Ok");
        assert_eq!(llamadas.load(Ordering::SeqCst), 0, "el evaluador no corre");
        assert_eq!(
            calibrada.fila.no_aplica.as_deref(),
            Some(crate::oracle::perfiles::herramientas::MOTIVO_SIN_ESTADO_INICIAL)
        );
        assert!(calibrada.casos.is_none(), "sin casos");
    }

    /// Eficiencia con `[eficiencia]`: se calibra como siempre. El evaluador corre y no hay no aplica.
    #[test]
    fn calibra_eficiencia_con_eficiencia_declarada_mide_como_siempre() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = carpeta_con_repo_bueno(home.path());
        let ruta_tarea = carpeta.join("tarea.toml");
        let texto = std::fs::read_to_string(&ruta_tarea).expect("lee la tarea");
        std::fs::write(
            &ruta_tarea,
            format!("{texto}\n[eficiencia]\ncmd = \"true\"\npiso = 1000.0\n"),
        )
        .expect("escribe la tarea");
        let llamadas = AtomicUsize::new(0);
        let evaluador = |_: &Tarea, _: &Path, _: &OpcionesOraculo| {
            llamadas.fetch_add(1, Ordering::SeqCst);
            Ok(Veredicto::default())
        };
        let resultado = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "eficiencia",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        );
        assert!(
            llamadas.load(Ordering::SeqCst) > 0,
            "con [eficiencia] el evaluador corre"
        );
        if let Ok(calibrada) = &resultado {
            assert_eq!(
                calibrada.fila.no_aplica, None,
                "con [eficiencia] no hay no aplica"
            );
        }
    }

    /// `tests/protocolo.rs` de la calibración de Pruebas: un test de `leer_numero` con dos asserts.
    const TEST_DE_LEER_NUMERO: &str = "use calibra_fixture::protocolo::leer_numero;\n\n#[test]\nfn leer_numero_lee_el_numero() {\n    assert!(leer_numero(\"42\").is_ok());\n    assert_eq!(leer_numero(\"7\").unwrap(), 7);\n}\n";
    /// Log del mutante de `leer_numero` en las salidas de prueba, y el `tests-fallidos.txt` que lo cita.
    const LOG_DE_PROTOCOLO: &str = "log/src__protocolo.rs_line_2_col_1.log";
    const TESTS_FALLIDOS_DE_PROTOCOLO: &str =
        "log/src__protocolo.rs_line_2_col_1.log:test leer_numero_lee_el_numero ... FAILED\n";

    /// Veredicto de Pruebas sano: valor 1 y el ítem de mutación en nivel 3.
    fn veredicto_de_pruebas() -> Veredicto {
        Veredicto {
            puntajes: vec![Puntaje {
                inestables: Vec::new(),
                motivo_sin_calibrar: None,
                dimension: Dimension::Pruebas,
                valor: 1.0,
                calibrada: false,
                exactitud_balanceada: None,
                items: vec![nivel_item("pruebas.mutacion", 3)],
                sin_veredicto: None,
                no_aplica: None,
                faltantes: Vec::new(),
            }],
            ..Veredicto::default()
        }
    }

    /// Los muertos de la base llegan al inyector de AssertBorrado: el memo se pasa solo a la base.
    #[test]
    fn calibra_pruebas_los_muertos_de_la_base_llegan_al_inyector() {
        use crate::oracle::mutacion::{ARCHIVO_OUTCOMES, construir_comando};
        use crate::oracle::perfiles::herramientas::SalidaHerramienta;
        const OUTCOMES: &str = r#"{"total_mutants":1,"outcomes":[{"scenario":"Baseline","summary":"Success"},{"scenario":{"Mutant":{"name":"src/protocolo.rs:2:1: replace leer_numero -> Result<u32, ParseIntError> with Ok(0)","file":"src/protocolo.rs","span":{"start":{"line":2,"column":1}}}},"summary":"CaughtMutant","log_path":"log/src__protocolo.rs_line_2_col_1.log"}]}"#;
        let home = tempfile::tempdir().expect("home");
        let carpeta = home.path().join("oraculos").join("calibra-fixture");
        std::fs::create_dir_all(&carpeta).expect("carpeta");
        let repo = carpeta.join("repo-bueno");
        std::fs::create_dir_all(&repo).expect("repo");
        super::inyectar::pruebas::copiar(Path::new(FIXTURE), &repo);
        std::fs::write(repo.join("tests/protocolo.rs"), TEST_DE_LEER_NUMERO).expect("test");
        let _ = tarea_en(&carpeta, "\n[calibracion]\nrepo = \"repo-bueno\"\n");
        let con_memo = Mutex::new(Vec::<bool>::new());
        let evaluador = |tarea: &Tarea, _: &Path, o: &OpcionesOraculo| {
            con_memo.lock().expect("lock").push(o.memo.is_some());
            if let Some(memo) = o.memo.as_deref() {
                let mut salida = SalidaHerramienta {
                    codigo: 0,
                    stdout: "salida".into(),
                    ..Default::default()
                };
                salida
                    .archivos
                    .insert(ARCHIVO_OUTCOMES.into(), OUTCOMES.into());
                salida.archivos.insert(
                    crate::oracle::mutacion::ARCHIVO_TESTS_FALLIDOS.into(),
                    TESTS_FALLIDOS_DE_PROTOCOLO.into(),
                );
                memo.anotar(&construir_comando(tarea), &salida);
            }
            Ok(veredicto_de_pruebas())
        };
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "pruebas",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra");
        let vistos = con_memo.lock().expect("lock");
        assert!(vistos[0], "la base lleva el memo");
        assert!(
            vistos[1..].iter().all(|m| !m),
            "los casos no graban: {vistos:?}"
        );
        let ruta = calibrada.casos.expect("hay casos guardados");
        let texto = fs::read_to_string(&ruta).expect("lee los casos");
        let casos: Vec<CasoGuardado> = texto
            .lines()
            .map(|l| serde_json::from_str(l).expect("un caso por línea"))
            .collect();
        let con_defecto = casos
            .iter()
            .find(|c| c.defecto.as_deref() == Some("assert_borrado"))
            .expect("un caso con AssertBorrado aplicado");
        assert_eq!(con_defecto.archivo.as_deref(), Some("tests/protocolo.rs"));
        assert_eq!(
            con_defecto.linea,
            Some(4),
            "la línea del #[ignore] del test"
        );
    }

    /// Calibra Pruebas de `calibra-fixture` con `outcomes` como salida grabada de la base. Devuelve los casos guardados.
    fn casos_de_pruebas_con(outcomes: &'static str) -> Vec<CasoGuardado> {
        use crate::oracle::mutacion::{ARCHIVO_OUTCOMES, construir_comando};
        use crate::oracle::perfiles::herramientas::SalidaHerramienta;
        let home = tempfile::tempdir().expect("home");
        let carpeta = home.path().join("oraculos").join("calibra-fixture");
        std::fs::create_dir_all(&carpeta).expect("carpeta");
        let repo = carpeta.join("repo-bueno");
        std::fs::create_dir_all(&repo).expect("repo");
        super::inyectar::pruebas::copiar(Path::new(FIXTURE), &repo);
        std::fs::write(repo.join("tests/protocolo.rs"), TEST_DE_LEER_NUMERO).expect("test");
        let _ = tarea_en(&carpeta, "\n[calibracion]\nrepo = \"repo-bueno\"\n");
        let evaluador = |tarea: &Tarea, _: &Path, o: &OpcionesOraculo| {
            if let Some(memo) = o.memo.as_deref() {
                let mut salida = SalidaHerramienta::default();
                salida
                    .archivos
                    .insert(ARCHIVO_OUTCOMES.into(), outcomes.into());
                memo.anotar(&construir_comando(tarea), &salida);
            }
            Ok(veredicto_de_pruebas())
        };
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "pruebas",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra");
        let ruta = calibrada.casos.expect("hay casos guardados");
        let texto = fs::read_to_string(&ruta).expect("lee los casos");
        texto
            .lines()
            .map(|l| serde_json::from_str(l).expect("un caso por línea"))
            .collect()
    }

    /// Sin mutantes muertos en la base, el AssertBorrado no aplicable dice que la base no dio muertos.
    #[test]
    fn calibra_pruebas_assert_borrado_sin_muertos_dice_que_la_base_no_dio_muertos() {
        const SIN_MUERTOS: &str = r#"{"total_mutants":1,"outcomes":[{"scenario":"Baseline","summary":"Success"},{"scenario":{"Mutant":{"name":"src/protocolo.rs:2:1: replace leer_numero -> Result<u32, ParseIntError> with Ok(0)","file":"src/protocolo.rs","span":{"start":{"line":2,"column":1}}}},"summary":"MissedMutant"}]}"#;
        let casos = casos_de_pruebas_con(SIN_MUERTOS);
        let motivos: Vec<&str> = casos
            .iter()
            .filter(|c| c.defecto.as_deref() == Some("assert_borrado"))
            .filter_map(|c| c.no_aplicable.as_deref())
            .collect();
        assert!(
            !motivos.is_empty(),
            "hay un AssertBorrado no aplicable: {casos:?}"
        );
        assert!(
            motivos
                .iter()
                .all(|m| *m == "la base no dio mutantes muertos"),
            "motivo de la base sin muertos: {motivos:?}"
        );
    }

    /// Con un mutante muerto que ningún test llama, el AssertBorrado no aplicable dice que ningún mutante muerto tiene tests fallidos ubicables.
    #[test]
    fn calibra_pruebas_assert_borrado_sin_tests_ubicables_de_muerto_dice_que_ninguno_tiene_tests_ubicables()
     {
        const MUERTO_SIN_TEST: &str = r#"{"total_mutants":1,"outcomes":[{"scenario":"Baseline","summary":"Success"},{"scenario":{"Mutant":{"name":"src/protocolo.rs:9:1: replace escribir_numero -> Result<u32, ParseIntError> with Ok(0)","file":"src/protocolo.rs","span":{"start":{"line":9,"column":1}}}},"summary":"CaughtMutant"}]}"#;
        let casos = casos_de_pruebas_con(MUERTO_SIN_TEST);
        let motivos: Vec<&str> = casos
            .iter()
            .filter(|c| c.defecto.as_deref() == Some("assert_borrado"))
            .filter_map(|c| c.no_aplicable.as_deref())
            .collect();
        assert!(
            !motivos.is_empty(),
            "hay un AssertBorrado no aplicable: {casos:?}"
        );
        assert!(
            motivos
                .iter()
                .all(|m| *m == "ningún mutante muerto tiene tests fallidos ubicables"),
            "motivo con muertos sin test: {motivos:?}"
        );
    }

    /// Un caso con AssertBorrado corre el evaluador acotado al archivo de su mutante. La base y el caso limpio no.
    #[test]
    fn calibra_pruebas_el_caso_con_assert_borrado_corre_acotado_al_mutante() {
        use crate::oracle::mutacion::{ARCHIVO_OUTCOMES, archivo_acotado, construir_comando};
        use crate::oracle::perfiles::herramientas::SalidaHerramienta;
        const OUTCOMES: &str = r#"{"total_mutants":1,"outcomes":[{"scenario":"Baseline","summary":"Success"},{"scenario":{"Mutant":{"name":"src/protocolo.rs:2:1: replace leer_numero -> Result<u32, ParseIntError> with Ok(0)","file":"src/protocolo.rs","span":{"start":{"line":2,"column":1}}}},"summary":"CaughtMutant","log_path":"log/src__protocolo.rs_line_2_col_1.log"}]}"#;
        let home = tempfile::tempdir().expect("home");
        let carpeta = home.path().join("oraculos").join("calibra-fixture");
        std::fs::create_dir_all(&carpeta).expect("carpeta");
        let repo = carpeta.join("repo-bueno");
        std::fs::create_dir_all(&repo).expect("repo");
        super::inyectar::pruebas::copiar(Path::new(FIXTURE), &repo);
        std::fs::write(repo.join("tests/protocolo.rs"), TEST_DE_LEER_NUMERO).expect("test");
        let _ = tarea_en(&carpeta, "\n[calibracion]\nrepo = \"repo-bueno\"\n");
        let acotados = Mutex::new(Vec::<Option<String>>::new());
        let evaluador = |tarea: &Tarea, _: &Path, o: &OpcionesOraculo| {
            acotados.lock().expect("lock").push(archivo_acotado());
            if let Some(memo) = o.memo.as_deref() {
                let mut salida = SalidaHerramienta::default();
                salida
                    .archivos
                    .insert(ARCHIVO_OUTCOMES.into(), OUTCOMES.into());
                salida.archivos.insert(
                    crate::oracle::mutacion::ARCHIVO_TESTS_FALLIDOS.into(),
                    TESTS_FALLIDOS_DE_PROTOCOLO.into(),
                );
                memo.anotar(&construir_comando(tarea), &salida);
            }
            Ok(veredicto_de_pruebas())
        };
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "pruebas",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra");
        let vistos = acotados.lock().expect("lock");
        let con_archivo: Vec<&String> = vistos.iter().flatten().collect();
        assert!(
            !con_archivo.is_empty(),
            "el caso con AssertBorrado va acotado: {vistos:?}"
        );
        assert!(
            con_archivo.iter().all(|a| a.as_str() == "src/protocolo.rs"),
            "solo el mutante elegido: {vistos:?}"
        );
        let sin_archivo = vistos.iter().filter(|a| a.is_none()).count();
        assert!(
            sin_archivo >= 2,
            "la base y el caso limpio no van acotados: {vistos:?}"
        );
    }

    /// Punto 3: el renglón del caso AssertBorrado en `.casos.jsonl` guarda el mutante y los tests que apagó.
    #[test]
    fn calibra_pruebas_el_renglon_de_assert_borrado_guarda_mutante_y_tests() {
        use crate::oracle::mutacion::{ARCHIVO_OUTCOMES, construir_comando};
        use crate::oracle::perfiles::herramientas::SalidaHerramienta;
        const OUTCOMES: &str = r#"{"total_mutants":1,"outcomes":[{"scenario":"Baseline","summary":"Success"},{"scenario":{"Mutant":{"name":"src/protocolo.rs:2:1: replace leer_numero -> Result<u32, ParseIntError> with Ok(0)","file":"src/protocolo.rs","span":{"start":{"line":2,"column":1}}}},"summary":"CaughtMutant","log_path":"log/src__protocolo.rs_line_2_col_1.log"}]}"#;
        let home = tempfile::tempdir().expect("home");
        let carpeta = home.path().join("oraculos").join("calibra-fixture");
        std::fs::create_dir_all(&carpeta).expect("carpeta");
        let repo = carpeta.join("repo-bueno");
        std::fs::create_dir_all(&repo).expect("repo");
        super::inyectar::pruebas::copiar(Path::new(FIXTURE), &repo);
        std::fs::write(repo.join("tests/protocolo.rs"), TEST_DE_LEER_NUMERO).expect("test");
        let _ = tarea_en(&carpeta, "\n[calibracion]\nrepo = \"repo-bueno\"\n");
        let evaluador = |tarea: &Tarea, _: &Path, o: &OpcionesOraculo| {
            if let Some(memo) = o.memo.as_deref() {
                let mut salida = SalidaHerramienta::default();
                salida
                    .archivos
                    .insert(ARCHIVO_OUTCOMES.into(), OUTCOMES.into());
                salida.archivos.insert(
                    crate::oracle::mutacion::ARCHIVO_TESTS_FALLIDOS.into(),
                    TESTS_FALLIDOS_DE_PROTOCOLO.into(),
                );
                memo.anotar(&construir_comando(tarea), &salida);
            }
            Ok(veredicto_de_pruebas())
        };
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "pruebas",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra");
        let ruta = calibrada.casos.expect("hay casos guardados");
        let texto = fs::read_to_string(&ruta).expect("lee los casos");
        let renglones: Vec<serde_json::Value> = texto
            .lines()
            .map(|l| serde_json::from_str(l).expect("un caso por línea"))
            .collect();
        let con_mutante: Vec<&serde_json::Value> = renglones
            .iter()
            .filter(|r| r["defecto"] == "assert_borrado" && r["mutante"].is_string())
            .collect();
        assert!(
            !con_mutante.is_empty(),
            "un renglón de AssertBorrado trae mutante: {renglones:?}"
        );
        let renglon = con_mutante[0];
        assert!(
            renglon["mutante"]
                .as_str()
                .is_some_and(|m| m.contains("leer_numero")),
            "el mutante elegido: {renglon}"
        );
        let apagados: Vec<&str> = renglon["tests_apagados"]
            .as_array()
            .expect("tests_apagados es una lista")
            .iter()
            .filter_map(|t| t.as_str())
            .collect();
        assert!(
            apagados
                .iter()
                .any(|t| t.contains("leer_numero_lee_el_numero")),
            "los tests apagados: {apagados:?}"
        );
        let limpios: Vec<&serde_json::Value> = renglones
            .iter()
            .filter(|r| r["es_defecto"] == false)
            .collect();
        assert!(
            limpios.iter().all(|r| r["mutante"].is_null()),
            "un limpio no trae mutante: {limpios:?}"
        );
    }

    /// Una llamada del evaluador de prueba: si era la base (lleva memo), su alcance de reuso y los comandos que corrió.
    struct Llamada {
        base: bool,
        /// Alcance del reuso de la llamada: `None` sin reuso (la base y los casos con defecto fuera de él).
        alcance: Option<Alcance>,
        cmds: Vec<String>,
        /// Cuántas veces corrió el juez y los tests en la llamada. Ni uno ni otro pasan por el ejecutor.
        juez: u32,
        tests: u32,
    }

    /// Ejecutor de prueba: anota cada comando. La mutación responde un mutante muerto, para `AssertBorrado`.
    struct Anota<'a> {
        cmds: &'a Mutex<Vec<String>>,
    }

    impl EjecutorHerramienta for Anota<'_> {
        fn ejecutar(&self, cmd: &str) -> Result<SalidaHerramienta, ErrorOraculo> {
            self.cmds.lock().expect("lock").push(cmd.to_string());
            let mut salida = SalidaHerramienta::default();
            if cmd.contains("cargo mutants") && cmd.contains("--list") {
                // Un solo mutante en el listado: la corrida lo filtra con `-F` y el fake la responde igual.
                salida.archivos.insert(
                    "listado.json".into(),
                    r#"[{"name":"src/protocolo.rs:2:1: replace leer_numero -> Result<u32, ParseIntError> with Ok(0)"}]"#
                        .into(),
                );
            } else if cmd.contains("cargo mutants") {
                salida
                    .archivos
                    .insert(ARCHIVO_OUTCOMES.into(), OUTCOMES_CON_MUERTO.into());
                salida.archivos.insert(
                    crate::oracle::mutacion::ARCHIVO_TESTS_FALLIDOS.into(),
                    TESTS_FALLIDOS_DE_PROTOCOLO.into(),
                );
            }
            Ok(salida)
        }

        fn tiene_rustsec(&self) -> bool {
            false
        }
    }

    const OUTCOMES_CON_MUERTO: &str = r#"{"total_mutants":1,"outcomes":[{"scenario":"Baseline","summary":"Success"},{"scenario":{"Mutant":{"name":"src/protocolo.rs:2:1: replace leer_numero -> Result<u32, ParseIntError> with Ok(0)","file":"src/protocolo.rs","span":{"start":{"line":2,"column":1}}}},"summary":"CaughtMutant","log_path":"log/src__protocolo.rs_line_2_col_1.log"}]}"#;

    /// Carpeta `calibra-fixture` de `home` con `repo-bueno` (copia del fixture) y la tarea que la usa.
    fn carpeta_con_repo_bueno(home: &Path) -> PathBuf {
        let carpeta = home.join("oraculos").join("calibra-fixture");
        std::fs::create_dir_all(&carpeta).expect("carpeta");
        let repo = carpeta.join("repo-bueno");
        std::fs::create_dir_all(&repo).expect("repo");
        super::inyectar::pruebas::copiar(Path::new(FIXTURE), &repo);
        tarea_en(&carpeta, "\n[calibracion]\nrepo = \"repo-bueno\"\n");
        carpeta
    }

    /// Evaluador de prueba que compone el ejecutor como `evaluar_con`: reuso, y el memo de la base. Corre una
    /// sonda estática y la mutación, y registra lo que corrió en cada llamada.
    fn evaluador_con_registro(
        llamadas: &Mutex<Vec<Llamada>>,
        veredicto: fn() -> Veredicto,
    ) -> impl Fn(&Tarea, &Path, &OpcionesOraculo) -> Result<Veredicto, ErrorOraculo> + '_ {
        move |tarea: &Tarea, _: &Path, o: &OpcionesOraculo| {
            let cmds = Mutex::new(Vec::<String>::new());
            let real = Anota { cmds: &cmds };
            let ejecutar = |cmd: &str| match o.reuso.as_ref() {
                Some(reuso) => {
                    crate::oracle::memo::EjecutorReusador { real: &real, reuso }.ejecutar(cmd)
                }
                None => real.ejecutar(cmd),
            };
            ejecutar("cargo clippy --version").expect("sonda estática");
            let mutacion = construir_comando(tarea);
            let salida = ejecutar(&mutacion).expect("mutación");
            if let Some(memo) = o.memo.as_deref() {
                memo.anotar(&mutacion, &salida);
            }
            llamadas.lock().expect("lock").push(Llamada {
                base: o.memo.is_some(),
                alcance: o.reuso.as_ref().map(|r| r.alcance),
                cmds: cmds.lock().expect("lock").clone(),
                juez: 0,
                tests: 0,
            });
            Ok(veredicto())
        }
    }

    /// Evaluador de prueba con sondas deterministas, juez y tests. Corre gitleaks, cargo audit, clippy,
    /// hadolint y la mutación. El juez y los tests los cuenta el fake: no pasan por el ejecutor. Con
    /// `usar_reuso` falso ignora `o.reuso` y corre todo: es la evaluación sin reuso.
    fn evaluador_con_juez_y_tests(
        llamadas: &Mutex<Vec<Llamada>>,
        veredicto: fn() -> Veredicto,
        usar_reuso: bool,
    ) -> impl Fn(&Tarea, &Path, &OpcionesOraculo) -> Result<Veredicto, ErrorOraculo> + '_ {
        move |tarea: &Tarea, _: &Path, o: &OpcionesOraculo| {
            let cmds = Mutex::new(Vec::<String>::new());
            let real = Anota { cmds: &cmds };
            let reuso = o.reuso.as_ref().filter(|_| usar_reuso);
            // Como `evaluar_con`: el reuso va dentro, y la base graba cada salida OK en el memo.
            let ejecutar = |cmd: &str| -> Result<SalidaHerramienta, ErrorOraculo> {
                let con_reuso = match reuso {
                    Some(reuso) => {
                        crate::oracle::memo::EjecutorReusador { real: &real, reuso }.ejecutar(cmd)
                    }
                    None => real.ejecutar(cmd),
                };
                match o.memo.as_deref() {
                    Some(memo) => {
                        let salida = con_reuso?;
                        memo.anotar(cmd, &salida);
                        Ok(salida)
                    }
                    None => con_reuso,
                }
            };
            let sondas = [
                COMANDO_GITLEAKS.to_string(),
                COMANDO_CARGO_AUDIT.to_string(),
                comando_clippy(),
                crate::oracle::configs::comando_hadolint("Dockerfile"),
            ];
            for cmd in &sondas {
                ejecutar(cmd).expect("sonda determinista");
            }
            ejecutar(&construir_comando(tarea)).expect("mutación");
            llamadas.lock().expect("lock").push(Llamada {
                base: o.memo.is_some(),
                alcance: reuso.map(|r| r.alcance),
                cmds: cmds.lock().expect("lock").clone(),
                juez: 1,
                tests: 1,
            });
            Ok(veredicto())
        }
    }

    /// Cuenta las corridas de mutación. El listado no cuenta: es otro comando de `cargo mutants`.
    fn cuenta_mutaciones(llamada: &Llamada) -> usize {
        llamada
            .cmds
            .iter()
            .filter(|c| c.contains("--output /salida/mutants"))
            .count()
    }

    /// Registro de una llamada del evaluador de una calibración: si era la base, la carpeta de mutación que
    /// veía el hilo, si esa carpeta existía y la temporal de la medición.
    struct VistaMutacion {
        base: bool,
        carpeta: Option<PathBuf>,
        existe: bool,
        tmp: PathBuf,
    }

    /// Evaluador que anota la carpeta de mutación de cada llamada. La base guarda su `target` en la temporal;
    /// cada caso corre en `temporal/caso-i`. En los dos casos la temporal es la carpeta padre.
    fn evaluador_que_mira_la_carpeta(
        vistas: &Mutex<Vec<VistaMutacion>>,
        veredicto: fn() -> Veredicto,
    ) -> impl Fn(&Path, TipoCaso, Target) -> Result<Veredicto, ErrorOraculo> + Sync + '_ {
        move |ruta: &Path, tipo: TipoCaso, target: Target| {
            let tmp = match &target {
                Target::Guardar(destino) if tipo == TipoCaso::Base => destino.parent(),
                _ => ruta.parent(),
            }
            .expect("la temporal es el padre")
            .to_path_buf();
            vistas.lock().expect("lock").push(VistaMutacion {
                base: tipo == TipoCaso::Base,
                carpeta: crate::oracle::mutacion::carpeta_de_mutacion_actual(),
                existe: tmp.join("mutacion").is_dir(),
                tmp,
            });
            Ok(veredicto())
        }
    }

    /// Pruebas: la base y cada caso reciben la misma carpeta de mutación, dentro de la temporal y ya creada.
    #[test]
    fn calibra_pruebas_la_base_y_los_casos_reciben_la_misma_carpeta_de_mutacion() {
        let home = tempfile::tempdir().expect("home");
        let (_t, tarea) = tarea_prueba();
        let vistas = Mutex::new(Vec::<VistaMutacion>::new());
        let evaluador =
            evaluador_que_mira_la_carpeta(&vistas, || veredicto_de(Dimension::Pruebas, 1.0, None));
        calibrar_medida_con_hilos(
            &tarea,
            Dimension::Pruebas,
            4,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            CASOS_EN_PARALELO,
            None,
            Some(home.path()),
        )
        .expect("calibra");
        let vistas = vistas.lock().expect("lock");
        let base = vistas.iter().find(|v| v.base).expect("hay base");
        let carpeta = base
            .carpeta
            .clone()
            .expect("la base corre con carpeta de mutación");
        assert_eq!(carpeta, base.tmp.join("mutacion"));
        assert!(base.existe, "la carpeta existe mientras corre la base");
        let casos: Vec<&VistaMutacion> = vistas.iter().filter(|v| !v.base).collect();
        assert!(!casos.is_empty(), "hay casos que llaman al evaluador");
        for caso in casos {
            assert_eq!(caso.carpeta.as_ref(), Some(&carpeta), "misma carpeta");
            assert!(caso.existe, "la carpeta existe mientras corre el caso");
        }
    }

    /// Pruebas: al terminar la calibración la carpeta de mutación ya no existe.
    #[test]
    fn calibra_pruebas_borra_la_carpeta_de_mutacion_al_terminar() {
        let home = tempfile::tempdir().expect("home");
        let (_t, tarea) = tarea_prueba();
        let vistas = Mutex::new(Vec::<VistaMutacion>::new());
        let evaluador =
            evaluador_que_mira_la_carpeta(&vistas, || veredicto_de(Dimension::Pruebas, 1.0, None));
        calibrar_medida_con_hilos(
            &tarea,
            Dimension::Pruebas,
            4,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            CASOS_EN_PARALELO,
            None,
            Some(home.path()),
        )
        .expect("calibra");
        let vistas = vistas.lock().expect("lock");
        let base = vistas.iter().find(|v| v.base).expect("hay base");
        assert!(base.existe, "la carpeta existió durante la base");
        assert!(
            !base.tmp.join("mutacion").exists(),
            "tras la calibración no queda"
        );
    }

    /// Pruebas: si un caso devuelve error, la calibración falla y la carpeta de mutación no queda.
    #[test]
    fn calibra_pruebas_no_deja_la_carpeta_de_mutacion_tras_un_error_de_caso() {
        let home = tempfile::tempdir().expect("home");
        let (_t, tarea) = tarea_prueba();
        let vistas = Mutex::new(Vec::<VistaMutacion>::new());
        let mira =
            evaluador_que_mira_la_carpeta(&vistas, || veredicto_de(Dimension::Pruebas, 1.0, None));
        let evaluador = |ruta: &Path, tipo: TipoCaso, target: Target| {
            if tipo != TipoCaso::Base {
                return Err(ErrorOraculo::Infra("caso roto".into()));
            }
            mira(ruta, tipo, target)
        };
        let resultado = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Pruebas,
            4,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            CASOS_EN_PARALELO,
            None,
            Some(home.path()),
        );
        assert!(
            resultado.is_err(),
            "el error del caso llega a la calibración"
        );
        let vistas = vistas.lock().expect("lock");
        let base = vistas.iter().find(|v| v.base).expect("hay base");
        assert!(base.existe, "la carpeta existió durante la base");
        assert!(
            !base.tmp.join("mutacion").exists(),
            "tras el error no queda"
        );
    }

    /// Completitud no mide mutación: el evaluador no recibe carpeta y la carpeta no se crea.
    #[test]
    fn calibra_completitud_no_recibe_carpeta_de_mutacion_ni_la_crea() {
        let home = tempfile::tempdir().expect("home");
        let (_t, tarea) = tarea_prueba();
        let vistas = Mutex::new(Vec::<VistaMutacion>::new());
        let evaluador = evaluador_que_mira_la_carpeta(&vistas, || {
            veredicto_de(Dimension::Completitud, 1.0, None)
        });
        calibrar_medida_con_hilos(
            &tarea,
            Dimension::Completitud,
            4,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            CASOS_EN_PARALELO,
            None,
            Some(home.path()),
        )
        .expect("calibra");
        let vistas = vistas.lock().expect("lock");
        assert!(!vistas.is_empty(), "la base llama al evaluador");
        for v in vistas.iter() {
            assert!(v.carpeta.is_none(), "Completitud no recibe carpeta");
            assert!(!v.existe, "Completitud no crea mutacion");
        }
    }

    /// El guardia crea la carpeta `mutacion` de la raíz en Pruebas y la borra al soltarse. La raíz queda.
    #[test]
    fn guardia_de_mutacion_borra_su_carpeta_al_soltarse_y_deja_la_raiz() {
        let raiz = tempfile::tempdir().expect("raiz");
        let ruta = raiz.path().join("mutacion");
        {
            let guardia = CarpetaMutacion::nueva(raiz.path(), Dimension::Pruebas).expect("guardia");
            assert_eq!(guardia.ruta(), Some(ruta.as_path()));
            assert!(ruta.is_dir(), "la carpeta existe mientras vive el guardia");
        }
        assert!(!ruta.exists(), "al soltarse, la carpeta se borra");
        assert!(raiz.path().is_dir(), "la raíz no se toca");
    }

    /// El guardia también borra su carpeta si el ámbito sale por pánico.
    #[test]
    fn guardia_de_mutacion_borra_su_carpeta_tambien_con_panico() {
        let raiz = tempfile::tempdir().expect("raiz");
        let ruta = raiz.path().join("mutacion");
        let panico = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guardia =
                CarpetaMutacion::nueva(raiz.path(), Dimension::Pruebas).expect("guardia");
            panic!("a propósito");
        }));
        assert!(panico.is_err());
        assert!(!ruta.exists(), "tras el pánico la carpeta se borra");
    }

    /// Fuera de Pruebas el guardia no tiene carpeta y no crea nada.
    #[test]
    fn guardia_de_mutacion_fuera_de_pruebas_no_crea_nada() {
        let raiz = tempfile::tempdir().expect("raiz");
        let guardia = CarpetaMutacion::nueva(raiz.path(), Dimension::Completitud).expect("guardia");
        assert_eq!(guardia.ruta(), None);
        assert!(!raiz.path().join("mutacion").exists());
    }

    /// Un caso de Diseño toma la mutación de la base y corre otra vez las sondas estáticas y el juez.
    #[test]
    fn calibra_un_caso_de_diseno_toma_la_mutacion_de_la_base() {
        let home = tempfile::tempdir().expect("home");
        carpeta_con_repo_bueno(home.path());
        let llamadas = Mutex::new(Vec::<Llamada>::new());
        let evaluador = evaluador_con_registro(&llamadas, || diseno_con(&[(ITEM_MODULARIDAD, 2)]));
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "diseno",
            4,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra");
        let llamadas = llamadas.lock().expect("lock");
        let casos = calibrada.casos.expect("hay casos guardados");
        let medidos = fs::read_to_string(&casos)
            .expect("lee los casos")
            .lines()
            .count();
        assert_eq!(
            llamadas.len(),
            medidos + 1 + inestables::JUICIOS_EXTRA,
            "la base (tres juicios) y cada caso llaman al evaluador"
        );
        assert!(llamadas[0].base, "la primera llamada es la base");
        assert_eq!(
            cuenta_mutaciones(&llamadas[0]),
            1,
            "la base corre la mutación"
        );
        assert!(
            llamadas[0]
                .cmds
                .iter()
                .any(|c| c == "cargo clippy --version"),
            "la base corre las sondas estáticas"
        );
        let con_defecto: Vec<&Llamada> = llamadas[1..]
            .iter()
            .filter(|l| l.alcance == Some(Alcance::SoloMutacion))
            .collect();
        assert!(!con_defecto.is_empty(), "hay un caso con defecto de Diseño");
        for l in con_defecto {
            assert_eq!(
                cuenta_mutaciones(l),
                0,
                "el defecto de Diseño reusa la mutación de la base"
            );
            assert!(
                l.cmds.iter().any(|c| c == "cargo clippy --version"),
                "el defecto de Diseño corre sus sondas: {:?}",
                l.cmds
            );
        }
        let limpios: Vec<&Llamada> = llamadas[1 + inestables::JUICIOS_EXTRA..]
            .iter()
            .filter(|l| l.alcance == Some(Alcance::Deterministas))
            .collect();
        assert!(!limpios.is_empty(), "hay un caso limpio");
        for l in limpios {
            assert_eq!(cuenta_mutaciones(l), 0, "un caso limpio toma la mutación");
        }
    }

    /// Un caso con defecto de Pruebas corre la mutación: Pruebas la mide, así que no la reusa. Un caso limpio
    /// sí la toma de la base: la copia es idéntica.
    #[test]
    fn calibra_un_caso_de_pruebas_corre_la_mutacion() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = carpeta_con_repo_bueno(home.path());
        let repo = carpeta.join("repo-bueno");
        std::fs::write(repo.join("tests/protocolo.rs"), TEST_DE_LEER_NUMERO).expect("test");
        let llamadas = Mutex::new(Vec::<Llamada>::new());
        let evaluador = evaluador_con_registro(&llamadas, veredicto_de_pruebas);
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "pruebas",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra");
        let llamadas = llamadas.lock().expect("lock");
        assert!(llamadas.len() >= 2, "la base y un caso con defecto");
        assert_eq!(
            cuenta_mutaciones(&llamadas[0]),
            1,
            "la base corre la mutación"
        );
        let con_defecto: Vec<&Llamada> = llamadas[1..]
            .iter()
            .filter(|l| l.alcance.is_none())
            .collect();
        assert!(
            !con_defecto.is_empty(),
            "hay un caso con defecto de Pruebas"
        );
        for l in con_defecto {
            assert_eq!(cuenta_mutaciones(l), 1, "Pruebas no reusa la mutación");
        }
        let limpios: Vec<&Llamada> = llamadas[1..]
            .iter()
            .filter(|l| l.alcance == Some(Alcance::Deterministas))
            .collect();
        assert!(!limpios.is_empty(), "hay un caso limpio");
        for l in limpios {
            assert_eq!(cuenta_mutaciones(l), 0, "un caso limpio toma la mutación");
        }
    }

    fn cuenta_comando(llamada: &Llamada, cmd: &str) -> usize {
        llamada.cmds.iter().filter(|c| c.as_str() == cmd).count()
    }

    /// Un caso limpio toma de la base las sondas deterministas y corre otra vez el juez y los tests. Un caso
    /// con defecto de Diseño solo toma la mutación: sus sondas deterministas corren otra vez.
    #[test]
    fn calibra_un_caso_limpio_toma_de_la_base_las_sondas_deterministas_y_corre_el_juez_y_los_tests()
    {
        let home = tempfile::tempdir().expect("home");
        let carpeta = carpeta_con_repo_bueno(home.path());
        std::fs::write(
            carpeta.join("repo-bueno").join("Dockerfile"),
            "FROM scratch\n",
        )
        .expect("Dockerfile");
        let llamadas = Mutex::new(Vec::<Llamada>::new());
        let evaluador =
            evaluador_con_juez_y_tests(&llamadas, || diseno_con(&[(ITEM_MODULARIDAD, 2)]), true);
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "diseno",
            4,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra");
        let llamadas = llamadas.lock().expect("lock");
        let casos = calibrada.casos.expect("hay casos guardados");
        let medidos = fs::read_to_string(&casos)
            .expect("lee los casos")
            .lines()
            .count();
        assert_eq!(
            llamadas.len(),
            medidos + 1 + inestables::JUICIOS_EXTRA,
            "la base (tres juicios) y cada caso llaman al evaluador"
        );
        assert!(
            llamadas.iter().all(|l| l.juez == 1),
            "el juez corre en la base y en cada caso"
        );
        assert!(
            llamadas.iter().all(|l| l.tests == 1),
            "los tests corren en la base y en cada caso"
        );
        let deterministas = [
            COMANDO_GITLEAKS.to_string(),
            COMANDO_CARGO_AUDIT.to_string(),
            comando_clippy(),
            crate::oracle::configs::comando_hadolint("Dockerfile"),
        ];
        assert!(llamadas[0].base, "la primera llamada es la base");
        for cmd in &deterministas {
            assert_eq!(cuenta_comando(&llamadas[0], cmd), 1, "la base corre {cmd}");
        }
        assert_eq!(
            cuenta_mutaciones(&llamadas[0]),
            1,
            "la base corre la mutación"
        );
        let limpios: Vec<&Llamada> = llamadas[1 + inestables::JUICIOS_EXTRA..]
            .iter()
            .filter(|l| l.alcance == Some(Alcance::Deterministas))
            .collect();
        assert!(!limpios.is_empty(), "hay casos limpios");
        for l in limpios {
            assert!(
                l.cmds.is_empty(),
                "un caso limpio no corre sondas: {:?}",
                l.cmds
            );
        }
        for l in llamadas[1..]
            .iter()
            .filter(|l| l.alcance == Some(Alcance::SoloMutacion))
        {
            assert_eq!(
                cuenta_mutaciones(l),
                0,
                "el defecto de Diseño reusa la mutación"
            );
            for cmd in &deterministas {
                assert_eq!(cuenta_comando(l, cmd), 1, "el defecto corre {cmd}");
            }
        }
    }

    /// Un caso limpio da la misma especificidad con y sin reuso: el veredicto del fake es el mismo.
    #[test]
    fn calibra_un_caso_limpio_da_la_misma_especificidad_con_y_sin_reuso() {
        let calibrar = |usar_reuso: bool| {
            let home = tempfile::tempdir().expect("home");
            carpeta_con_repo_bueno(home.path());
            let llamadas = Mutex::new(Vec::<Llamada>::new());
            let evaluador = evaluador_con_juez_y_tests(
                &llamadas,
                || veredicto_de(Dimension::Diseno, 1.0, None),
                usar_reuso,
            );
            calibrar_tarea_con_lector(
                home.path(),
                "calibra-fixture",
                "diseno",
                4,
                42,
                None,
                None,
                &evaluador,
                &digest_falso,
            )
            .expect("calibra")
            .fila
        };
        let con = calibrar(true);
        let sin = calibrar(false);
        assert!(con.limpios > 0, "hay casos limpios");
        assert_eq!(con.limpios, sin.limpios);
        assert_eq!(con.defectos, sin.defectos);
        assert_eq!(con.especificidad, sin.especificidad);
    }

    /// Una calibración no escribe historial: cada caso es una versión distinta y se evalúa una vez.
    #[test]
    fn calibra_evalua_sin_historial() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = home.path().join("oraculos").join("calibra-fixture");
        std::fs::create_dir_all(&carpeta).expect("carpeta");
        let _ = tarea_en(&carpeta, "");
        let historiales = Mutex::new(Vec::<bool>::new());
        let evaluador = |_: &Tarea, _: &Path, o: &OpcionesOraculo| {
            historiales.lock().expect("lock").push(o.historial);
            Ok(veredicto_base())
        };
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "seguridad",
            2,
            42,
            Some(Path::new(FIXTURE)),
            None,
            &evaluador,
            &digest_falso,
        )
        .map(|c| c.fila)
        .expect("calibra");
        let vistos = historiales.lock().expect("lock");
        assert!(!vistos.is_empty(), "el evaluador no recibió llamadas");
        assert!(vistos.iter().all(|h| !h), "{vistos:?}");
    }

    #[test]
    fn calibra_sin_repo_ni_calibracion_es_uso() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = home.path().join("oraculos").join("calibra-fixture");
        std::fs::create_dir_all(&carpeta).expect("carpeta");
        let _ = tarea_en(&carpeta, "");
        let evaluador = |_: &Tarea, _: &Path, _: &OpcionesOraculo| Ok(veredicto_base());
        let error = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "seguridad",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .map(|c| c.fila)
        .expect_err("sin repo no hay calibración");
        assert_eq!(error.codigo_de_salida(), 2);
        assert!(!home.path().join(ARCHIVO).exists(), "no escribe nada");
    }

    /// Veredicto con Arquitectura y Diseño, las dos con juez, con el mismo `valor`.
    fn veredicto_arq_dis(valor: f32) -> Veredicto {
        Veredicto {
            puntajes: vec![
                puntaje(Dimension::Arquitectura, valor),
                puntaje(Dimension::Diseno, valor),
            ],
            ..Veredicto::default()
        }
    }

    /// Evaluador de prueba. Cuenta las llamadas de los casos limpios (reuso `Deterministas`) y devuelve
    /// `veredicto(es_limpio)`.
    fn evaluador_con_limpios<'a>(
        limpios: &'a AtomicUsize,
        veredicto: fn(bool) -> Veredicto,
    ) -> impl Fn(&Tarea, &Path, &OpcionesOraculo) -> Result<Veredicto, ErrorOraculo> + 'a {
        move |_: &Tarea, ruta: &Path, o: &OpcionesOraculo| {
            let es_limpio = o
                .reuso
                .as_ref()
                .is_some_and(|r| r.alcance == Alcance::Deterministas)
                && es_copia_de_caso(ruta);
            if es_limpio {
                limpios.fetch_add(1, Ordering::SeqCst);
            }
            Ok(veredicto(es_limpio))
        }
    }

    /// Si `ruta` es una copia de un caso. Las repeticiones de la base evalúan el repo bueno, no una copia.
    fn es_copia_de_caso(ruta: &Path) -> bool {
        ruta.file_name()
            .is_some_and(|nombre| nombre.to_string_lossy().starts_with("caso-"))
    }

    /// Archivos de `home/calibracion/limpios/`. Falla si la carpeta no existe.
    fn archivos_limpios(home: &Path) -> Vec<PathBuf> {
        let carpeta = home.join(CARPETA_CASOS).join("limpios");
        let mut archivos: Vec<PathBuf> = fs::read_dir(&carpeta)
            .expect("hay carpeta de limpios")
            .map(|e| e.expect("entrada").path())
            .collect();
        archivos.sort();
        assert!(!archivos.is_empty(), "hay limpios guardados");
        archivos
    }

    /// Veredictos guardados de los limpios. Falla si alguno no parsea.
    fn veredictos_limpios(home: &Path) -> Vec<Veredicto> {
        archivos_limpios(home)
            .iter()
            .map(|ruta| {
                let texto = fs::read_to_string(ruta).expect("lee un limpio");
                serde_json::from_str(&texto).expect("veredicto de un limpio")
            })
            .collect()
    }

    /// Por caso limpio de la calibración: índice, `detectado` y `motivo`, en orden.
    fn limpios_medidos(calibrada: &Calibrada) -> Vec<(u32, bool, Option<String>)> {
        let ruta = calibrada.casos.as_ref().expect("hay casos guardados");
        fs::read_to_string(ruta)
            .expect("lee los casos")
            .lines()
            .map(|l| serde_json::from_str::<CasoGuardado>(l).expect("caso"))
            .filter(|c| !c.es_defecto)
            .map(|c| (c.caso, c.detectado, c.motivo))
            .collect()
    }

    /// Un limpio de Diseño sin veredicto del juez. Con esto, el limpio no detecta: su motivo queda en `sin_veredicto`.
    fn veredicto_limpio_sin_juez(es_limpio: bool) -> Veredicto {
        let mut v = veredicto_arq_dis(1.0);
        if es_limpio {
            v.puntajes[1].sin_veredicto = Some("juez caído".into());
        }
        v
    }

    #[test]
    fn calibra_diseno_reusa_los_limpios_que_arquitectura_ya_juzgo() {
        let home = tempfile::tempdir().expect("home");
        carpeta_con_repo_bueno(home.path());
        let arquitectura = AtomicUsize::new(0);
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "arquitectura",
            4,
            42,
            None,
            None,
            &evaluador_con_limpios(&arquitectura, |_| veredicto_arq_dis(1.0)),
            &digest_falso,
        )
        .expect("calibra arquitectura");
        assert_eq!(
            arquitectura.load(Ordering::SeqCst),
            2,
            "dos limpios con n 4"
        );
        let diseno = AtomicUsize::new(0);
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "diseno",
            4,
            42,
            None,
            None,
            &evaluador_con_limpios(&diseno, |_| veredicto_arq_dis(1.0)),
            &digest_falso,
        )
        .expect("calibra diseño");
        assert_eq!(
            diseno.load(Ordering::SeqCst),
            0,
            "los limpios de Diseño salen del cache de Arquitectura"
        );
    }

    /// Renglones de `.casos.jsonl` de una calibración. Falla si no hay casos guardados.
    fn renglones_guardados(calibrada: &Calibrada) -> Vec<CasoGuardado> {
        let ruta = calibrada.casos.as_ref().expect("hay casos guardados");
        fs::read_to_string(ruta)
            .expect("lee los casos")
            .lines()
            .map(|l| serde_json::from_str::<CasoGuardado>(l).expect("caso"))
            .collect()
    }

    /// Punto 2: cada caso medido guarda el `valor` de la dimensión calibrada y el de la base, como en el veredicto.
    #[test]
    fn calibra_el_caso_guardado_dice_su_valor_y_el_de_la_base() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = carpeta_con_repo_bueno(home.path());
        let repo = carpeta.join("repo-bueno");
        let base = veredicto_de(Dimension::Seguridad, 0.9, None);
        let ev = falso(&repo, &base, |limpia, _, _| {
            veredicto_de(Dimension::Seguridad, if limpia { 0.8 } else { 0.2 }, None)
        });
        let evaluador = |_: &Tarea, ruta: &Path, _: &OpcionesOraculo| ev(ruta);
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "seguridad",
            4,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra seguridad");
        let guardados = renglones_guardados(&calibrada);
        assert!(guardados.iter().any(|c| c.es_defecto), "hay defectos");
        assert!(guardados.iter().any(|c| !c.es_defecto), "hay limpios");
        for caso in &guardados {
            let esperado = if caso.es_defecto { 0.2 } else { 0.8 };
            assert_eq!(caso.valor, Some(esperado), "caso {}: valor", caso.caso);
            assert_eq!(
                caso.valor_base,
                Some(0.9),
                "caso {}: valor de la base",
                caso.caso
            );
        }
    }

    #[test]
    fn calibra_diseno_marca_limpio_reusado_solo_en_los_limpios_del_cache() {
        // Punto 5: los limpios que Diseño reusa de Arquitectura dicen `limpio_reusado`. Los de Arquitectura no.
        // Los casos con defecto siempre dicen `false`.
        let home = tempfile::tempdir().expect("home");
        carpeta_con_repo_bueno(home.path());
        let arquitectura = AtomicUsize::new(0);
        let primera = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "arquitectura",
            4,
            42,
            None,
            None,
            &evaluador_con_limpios(&arquitectura, |_| veredicto_arq_dis(1.0)),
            &digest_falso,
        )
        .expect("calibra arquitectura");
        let diseno = AtomicUsize::new(0);
        let segunda = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "diseno",
            4,
            42,
            None,
            None,
            &evaluador_con_limpios(&diseno, |_| veredicto_arq_dis(1.0)),
            &digest_falso,
        )
        .expect("calibra diseño");
        let de_arquitectura = renglones_guardados(&primera);
        let de_diseno = renglones_guardados(&segunda);
        assert!(
            de_diseno.iter().any(|c| !c.es_defecto),
            "hay limpios de Diseño"
        );
        for caso in de_diseno.iter().filter(|c| !c.es_defecto) {
            assert!(caso.limpio_reusado, "caso {}: sale del caché", caso.caso);
        }
        for caso in de_arquitectura.iter().filter(|c| !c.es_defecto) {
            assert!(
                !caso.limpio_reusado,
                "caso {}: Arquitectura evalúa",
                caso.caso
            );
        }
        for caso in de_arquitectura
            .iter()
            .chain(&de_diseno)
            .filter(|c| c.es_defecto)
        {
            assert!(!caso.limpio_reusado, "caso {}: con defecto", caso.caso);
        }
    }

    #[test]
    fn calibra_renglon_sin_limpio_reusado_se_lee_como_false() {
        // Guarda: un renglón de antes del caché carga sin el campo y queda en `false`.
        let viejo = r#"{"caso":1,"es_defecto":false,"detectado":false}"#;
        let caso: CasoGuardado = serde_json::from_str(viejo).expect("renglón sin el campo");
        assert!(!caso.limpio_reusado);
    }

    /// Veredicto de Arquitectura medida y de Diseño no medida (`NO_MEDIDA`), como el evaluador real cuando
    /// se calibró otra dimensión.
    fn veredicto_arq_con_diseno_no_medido(_es_limpio: bool) -> Veredicto {
        let mut v = veredicto_arq_dis(1.0);
        v.puntajes[1].sin_veredicto = Some(crate::oracle::NO_MEDIDA.into());
        v
    }

    #[test]
    fn calibra_diseno_no_reusa_un_limpio_que_arquitectura_no_midio_en_diseno() {
        let home = tempfile::tempdir().expect("home");
        carpeta_con_repo_bueno(home.path());
        let arquitectura = AtomicUsize::new(0);
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "arquitectura",
            4,
            42,
            None,
            None,
            &evaluador_con_limpios(&arquitectura, veredicto_arq_con_diseno_no_medido),
            &digest_falso,
        )
        .expect("calibra arquitectura");
        let diseno = AtomicUsize::new(0);
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "diseno",
            4,
            42,
            None,
            None,
            &evaluador_con_limpios(&diseno, |_| veredicto_arq_dis(1.0)),
            &digest_falso,
        )
        .expect("calibra diseño");
        assert_eq!(
            diseno.load(Ordering::SeqCst),
            2,
            "Diseño no reusa un limpio que no midió: evalúa los dos"
        );
    }

    #[test]
    fn calibra_diseno_no_reusa_un_cache_sin_su_puntaje_y_lo_sobrescribe() {
        let home = tempfile::tempdir().expect("home");
        carpeta_con_repo_bueno(home.path());
        let arquitectura = AtomicUsize::new(0);
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "arquitectura",
            4,
            42,
            None,
            None,
            &evaluador_con_limpios(&arquitectura, |_| {
                veredicto_de(Dimension::Arquitectura, 1.0, None)
            }),
            &digest_falso,
        )
        .expect("calibra arquitectura");
        let sin_diseno = veredictos_limpios(home.path());
        assert!(
            sin_diseno
                .iter()
                .all(|v| puntaje_de(v, Dimension::Diseno).is_none()),
            "el cache de Arquitectura no trae Diseño"
        );
        let diseno = AtomicUsize::new(0);
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "diseno",
            4,
            42,
            None,
            None,
            &evaluador_con_limpios(&diseno, |_| veredicto_arq_dis(1.0)),
            &digest_falso,
        )
        .expect("calibra diseño");
        assert_eq!(
            diseno.load(Ordering::SeqCst),
            2,
            "sin el puntaje de Diseño, los limpios se evalúan de nuevo"
        );
        assert!(
            veredictos_limpios(home.path())
                .iter()
                .all(|v| puntaje_de(v, Dimension::Diseno).is_some()),
            "el cache queda con el puntaje de Diseño"
        );
    }

    #[test]
    fn calibra_diseno_con_otra_version_del_repo_no_reusa_nada() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = carpeta_con_repo_bueno(home.path());
        let primera = AtomicUsize::new(0);
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "diseno",
            4,
            42,
            None,
            None,
            &evaluador_con_limpios(&primera, |_| veredicto_arq_dis(1.0)),
            &digest_falso,
        )
        .expect("calibra");
        std::fs::write(carpeta.join("repo-bueno").join("NOTA.txt"), "otra versión")
            .expect("cambia el repo");
        let segunda = AtomicUsize::new(0);
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "diseno",
            4,
            42,
            None,
            None,
            &evaluador_con_limpios(&segunda, |_| veredicto_arq_dis(1.0)),
            &digest_falso,
        )
        .expect("calibra con el repo cambiado");
        assert_eq!(
            segunda.load(Ordering::SeqCst),
            2,
            "otra versión del repo no reusa el cache"
        );
    }

    #[test]
    fn calibra_diseno_con_cache_corrupto_reevalua() {
        let home = tempfile::tempdir().expect("home");
        carpeta_con_repo_bueno(home.path());
        let primera = AtomicUsize::new(0);
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "diseno",
            4,
            42,
            None,
            None,
            &evaluador_con_limpios(&primera, |_| veredicto_arq_dis(1.0)),
            &digest_falso,
        )
        .expect("calibra");
        for ruta in archivos_limpios(home.path()) {
            std::fs::write(&ruta, "{ no es json").expect("corrompe el cache");
        }
        let segunda = AtomicUsize::new(0);
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "diseno",
            4,
            42,
            None,
            None,
            &evaluador_con_limpios(&segunda, |_| veredicto_arq_dis(1.0)),
            &digest_falso,
        )
        .expect("calibra con cache corrupto");
        assert_eq!(
            segunda.load(Ordering::SeqCst),
            2,
            "un cache corrupto no cuenta"
        );
        assert!(
            veredictos_limpios(home.path())
                .iter()
                .all(|v| puntaje_de(v, Dimension::Diseno).is_some()),
            "la reevaluación sobrescribe el cache corrupto"
        );
    }

    #[test]
    fn calibra_seguridad_no_escribe_ni_lee_la_carpeta_de_limpios() {
        let home = tempfile::tempdir().expect("home");
        carpeta_con_repo_bueno(home.path());
        let seguridad = AtomicUsize::new(0);
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "seguridad",
            4,
            42,
            None,
            None,
            &evaluador_con_limpios(&seguridad, |_| {
                veredicto_de(Dimension::Seguridad, 1.0, None)
            }),
            &digest_falso,
        )
        .expect("calibra seguridad");
        assert_eq!(
            seguridad.load(Ordering::SeqCst),
            2,
            "los limpios se evalúan"
        );
        assert!(
            !home.path().join(CARPETA_CASOS).join("limpios").exists(),
            "Seguridad no escribe cache de limpios"
        );
    }

    #[test]
    fn calibra_limpios_reusados_dan_los_mismos_casos_que_sin_cache() {
        let sin_cache = {
            let home = tempfile::tempdir().expect("home");
            carpeta_con_repo_bueno(home.path());
            let llamadas = AtomicUsize::new(0);
            limpios_medidos(
                &calibrar_tarea_con_lector(
                    home.path(),
                    "calibra-fixture",
                    "diseno",
                    4,
                    42,
                    None,
                    None,
                    &evaluador_con_limpios(&llamadas, veredicto_limpio_sin_juez),
                    &digest_falso,
                )
                .expect("calibra sin cache"),
            )
        };
        let con_cache = {
            let home = tempfile::tempdir().expect("home");
            carpeta_con_repo_bueno(home.path());
            let llamadas = AtomicUsize::new(0);
            calibrar_tarea_con_lector(
                home.path(),
                "calibra-fixture",
                "arquitectura",
                4,
                42,
                None,
                None,
                &evaluador_con_limpios(&llamadas, veredicto_limpio_sin_juez),
                &digest_falso,
            )
            .expect("calibra arquitectura");
            let segunda = AtomicUsize::new(0);
            let calibrada = calibrar_tarea_con_lector(
                home.path(),
                "calibra-fixture",
                "diseno",
                4,
                42,
                None,
                None,
                &evaluador_con_limpios(&segunda, veredicto_limpio_sin_juez),
                &digest_falso,
            )
            .expect("calibra diseño");
            assert_eq!(segunda.load(Ordering::SeqCst), 0, "usa el cache");
            limpios_medidos(&calibrada)
        };
        assert!(!sin_cache.is_empty(), "hay limpios medidos");
        assert!(
            sin_cache
                .iter()
                .all(|(_, detectado, motivo)| !*detectado && motivo.is_none()),
            "el limpio sin juez no detecta: {sin_cache:?}"
        );
        assert_eq!(con_cache, sin_cache);
    }

    fn fila_de_prueba(tarea: &str, ts: f64) -> Fila {
        fila(tarea, Dimension::Seguridad, ts, Some(0.95))
    }

    #[test]
    fn calibra_limpios_sin_veredicto_hasta_el_20_por_ciento_calibra() {
        let home = tempfile::tempdir().expect("home");
        let dentro = Fila {
            limpios: 10,
            limpios_sin_veredicto: 2,
            ..fila("memora", Dimension::Seguridad, 1.0, Some(1.0))
        };
        let fuera = Fila {
            limpios_sin_veredicto: 3,
            ..dentro.clone()
        };
        for (fila, calibrada) in [(dentro, true), (fuera, false)] {
            let c = Calibraciones {
                v: VERSION,
                filas: vec![fila],
            };
            let mut puntajes = vec![puntaje(Dimension::Seguridad, 0.8)];
            c.aplicar_en(home.path(), "memora", "", &mut puntajes);
            assert_eq!(puntajes[0].calibrada, calibrada);
        }
    }

    /// Fila de Seguridad con 10 limpios, `sin_veredicto` de ellos sin veredicto, exactitud 1.0 y el resto por defecto.
    fn fila_con_limpios_sin_veredicto(sin_veredicto: u32) -> Fila {
        Fila {
            limpios: 10,
            limpios_sin_veredicto: sin_veredicto,
            ..fila("memora", Dimension::Seguridad, 1.0, Some(1.0))
        }
    }

    /// Guarda: 2 de 10 limpios sin veredicto es el 20%, justo en el tope. Calibra.
    #[test]
    fn calibra_regla_del_20_por_ciento_dos_de_diez_calibra() {
        let fila = fila_con_limpios_sin_veredicto(2);
        assert!(calibra_con_una_fila(fila, Dimension::Seguridad));
    }

    /// Guarda: 3 de 10 limpios sin veredicto es el 30%, sobre el tope. No calibra, aunque la muestra alcance.
    #[test]
    fn calibra_regla_del_20_por_ciento_tres_de_diez_no_calibra() {
        let fila = fila_con_limpios_sin_veredicto(3);
        assert!(!calibra_con_una_fila(fila, Dimension::Seguridad));
    }

    #[test]
    fn fila_sin_limpios_sin_veredicto_carga_con_cero() {
        let fila = fila("memora", Dimension::Seguridad, 1.0, Some(0.95));
        let mut vieja = serde_json::to_value(&fila).expect("serializa");
        vieja
            .as_object_mut()
            .expect("objeto")
            .remove("limpios_sin_veredicto");
        let leida: Fila = serde_json::from_value(vieja).expect("un JSON viejo parsea");
        assert_eq!(leida.limpios_sin_veredicto, 0);
    }

    #[test]
    fn calibra_agregar_no_borra_las_filas_anteriores() {
        let home = tempfile::tempdir().expect("home");
        let anterior = fila_de_prueba("memora", 1.0);
        let inicial = Calibraciones {
            v: VERSION,
            filas: vec![anterior.clone()],
        };
        std::fs::write(
            home.path().join(ARCHIVO),
            serde_json::to_string(&inicial).expect("serializa"),
        )
        .expect("escribe");
        agregar(home.path(), &fila_de_prueba("memora", 2.0)).expect("agrega");
        let leido = Calibraciones::cargar(home.path()).expect("carga");
        assert_eq!(leido.filas.len(), 2);
        assert_eq!(leido.filas[0], anterior);
        assert_eq!(leido.filas[1].ts, 2.0);
    }

    #[test]
    fn calibra_agregar_crea_el_archivo_si_falta() {
        let home = tempfile::tempdir().expect("home");
        agregar(home.path(), &fila_de_prueba("memora", 1.0)).expect("agrega");
        let leido = Calibraciones::cargar(home.path()).expect("carga");
        assert_eq!(leido.filas.len(), 1);
    }

    #[test]
    fn calibra_tarea_escribe_una_fila_nueva_y_conserva_las_anteriores() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = home.path().join("oraculos").join("calibra-fixture");
        std::fs::create_dir_all(&carpeta).expect("carpeta");
        let _ = tarea_en(&carpeta, "");
        let evaluador = |_: &Tarea, _: &Path, _: &OpcionesOraculo| Ok(veredicto_base());
        for _ in 0..2 {
            calibrar_tarea_con_lector(
                home.path(),
                "calibra-fixture",
                "seguridad",
                2,
                42,
                Some(Path::new(FIXTURE)),
                None,
                &evaluador,
                &digest_falso,
            )
            .map(|c| c.fila)
            .expect("calibra");
        }
        let leido = Calibraciones::cargar(home.path()).expect("carga");
        assert_eq!(leido.filas.len(), 2, "una fila por corrida");
        assert_eq!(leido.filas[0].tarea, "calibra-fixture");
    }

    #[test]
    fn calibra_tarea_dimension_desconocida_es_uso() {
        let home = tempfile::tempdir().expect("home");
        let evaluador = |_: &Tarea, _: &Path, _: &OpcionesOraculo| Ok(veredicto_base());
        let error = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "magia",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .map(|c| c.fila)
        .expect_err("dimensión inventada");
        assert_eq!(error.codigo_de_salida(), 2);
    }

    pub(super) fn puntaje(dimension: Dimension, valor: f32) -> Puntaje {
        Puntaje {
            inestables: Vec::new(),
            motivo_sin_calibrar: None,
            dimension,
            valor,
            calibrada: false,
            exactitud_balanceada: None,
            items: Vec::new(),
            sin_veredicto: None,
            no_aplica: None,
            faltantes: Vec::new(),
        }
    }

    fn home_con(texto: &str) -> tempfile::TempDir {
        let home = tempfile::tempdir().expect("home");
        fs::write(home.path().join(ARCHIVO), texto).expect("escribe");
        home
    }

    #[test]
    fn calibra_sin_archivo_da_vacio() {
        let home = tempfile::tempdir().expect("home");
        let c = Calibraciones::cargar(home.path()).expect("sin archivo no es error");
        assert!(c.filas.is_empty());
        assert_eq!(c.v, VERSION);
    }

    #[test]
    fn calibra_json_roto_es_error_de_infraestructura() {
        let home = home_con("{\"v\": 1, \"filas\": [");
        let error = Calibraciones::cargar(home.path()).expect_err("JSON roto");
        assert!(matches!(error, ErrorOraculo::Infra(_)), "{error:?}");
        assert_eq!(error.codigo_de_salida(), 3);
    }

    #[test]
    fn calibra_version_desconocida_es_error_de_infraestructura() {
        let home = home_con("{\"v\": 9, \"filas\": []}");
        let error = Calibraciones::cargar(home.path()).expect_err("otra versión");
        assert_eq!(error.codigo_de_salida(), 3);
    }

    #[test]
    fn calibra_de_elige_la_fila_mas_reciente_por_ts() {
        let c = Calibraciones {
            v: VERSION,
            filas: vec![
                fila("memora", Dimension::Seguridad, 200.0, Some(0.5)),
                fila("memora", Dimension::Seguridad, 100.0, Some(0.95)),
                fila("brasa", Dimension::Seguridad, 300.0, Some(0.1)),
            ],
        };
        let f = c.de("memora", Dimension::Seguridad).expect("hay fila");
        assert_eq!(f.exactitud_balanceada, Some(0.5));
        assert!(c.de("memora", Dimension::Diseno).is_none());
    }

    /// La cota de Wilson decide, no la exactitud: 16 de 16 calibra una dimensión de juez; 15 de 16 no, aunque
    /// su exactitud pase de 0,9.
    #[test]
    fn calibra_cota_de_wilson_decide_no_la_exactitud() {
        let home = tempfile::tempdir().expect("home");
        let con_16 = fila_medida("memora", Dimension::Diseno, 16, 16, "");
        let con_15 = Fila {
            sensibilidad: Some(15.0 / 16.0),
            ..fila_medida("memora", Dimension::Diseno, 16, 16, "")
        };
        for (fila, calibrada) in [(con_16, true), (con_15, false)] {
            let c = Calibraciones {
                v: VERSION,
                filas: vec![fila],
            };
            let mut puntajes = vec![puntaje(Dimension::Diseno, 0.8)];
            c.aplicar_en(home.path(), "memora", "", &mut puntajes);
            assert_eq!(puntajes[0].calibrada, calibrada);
        }
    }

    #[test]
    fn calibra_global_promedia_solo_calibradas_con_veredicto() {
        let home = tempfile::tempdir().expect("home");
        let c = Calibraciones {
            v: VERSION,
            filas: vec![
                fila("memora", Dimension::Seguridad, 1.0, Some(0.95)),
                Fila {
                    sensibilidad: Some(0.5),
                    ..fila("memora", Dimension::Diseno, 1.0, Some(0.7))
                },
                fila("memora", Dimension::Funciona, 1.0, Some(0.99)),
            ],
        };
        let mut puntajes = vec![
            puntaje(Dimension::Seguridad, 0.6),
            puntaje(Dimension::Diseno, 0.2),
            Puntaje {
                valor: 0.0,
                sin_veredicto: Some("sin sondas".into()),
                ..puntaje(Dimension::Funciona, 0.0)
            },
        ];
        c.aplicar_en(home.path(), "memora", "", &mut puntajes);
        // Diseño no está calibrada; Funciona está calibrada pero sin veredicto.
        let global = global_de(&puntajes).expect("hay una calibrada");
        assert!((global - 0.6).abs() < 1e-6, "{global}");
    }

    #[test]
    fn calibra_global_sin_calibradas_es_none() {
        let home = tempfile::tempdir().expect("home");
        let mut puntajes = vec![puntaje(Dimension::Seguridad, 0.9)];
        Calibraciones::default().aplicar_en(home.path(), "memora", "", &mut puntajes);
        assert_eq!(global_de(&puntajes), None);
    }

    /// Guarda: una fila "no aplica" tiene 0 defectos y 0 limpios. Aunque su exactitud valga 1.0, no calibra.
    #[test]
    fn calibra_fila_no_aplica_no_calibra_aunque_tenga_exactitud() {
        let home = tempfile::tempdir().expect("home");
        let mut no_aplica = fila("memora", Dimension::Seguridad, 1.0, Some(1.0));
        no_aplica.defectos = 0;
        no_aplica.limpios = 0;
        no_aplica.no_aplica = Some("no aplica: la tarea no define [entrega]".into());
        let c = Calibraciones {
            v: VERSION,
            filas: vec![no_aplica],
        };
        let mut puntajes = vec![puntaje(Dimension::Seguridad, 0.9)];
        c.aplicar_en(home.path(), "memora", "", &mut puntajes);
        assert!(!puntajes[0].calibrada, "una fila no aplica no calibra");
        assert_eq!(puntajes[0].exactitud_balanceada, None);
    }

    /// Fila de Diseño con exactitud 1.0 y la huella dada. Sus conteos pasan la muestra mínima.
    fn fila_de_diseno_con_huella(huella: Option<String>) -> Fila {
        Fila {
            huella,
            ..fila("memora", Dimension::Diseno, 1.0, Some(1.0))
        }
    }

    /// Aplica una sola fila a un puntaje de `dimension` y dice si la calibra.
    fn calibra_con_una_fila(fila: Fila, dimension: Dimension) -> bool {
        let home = tempfile::tempdir().expect("home");
        let c = Calibraciones {
            v: VERSION,
            filas: vec![fila],
        };
        let mut puntajes = vec![puntaje(dimension, 0.8)];
        c.aplicar_en(home.path(), "memora", "", &mut puntajes);
        puntajes[0].calibrada
    }

    #[test]
    fn huella_vieja_no_calibra_diseno_aunque_la_muestra_alcance() {
        let vieja = fila_de_diseno_con_huella(Some("vieja".into()));
        assert_eq!(vieja.exactitud_balanceada, Some(1.0));
        assert!(!calibra_con_una_fila(vieja, Dimension::Diseno));
    }

    #[test]
    fn fila_sin_huella_no_calibra_diseno() {
        let sin = fila_de_diseno_con_huella(None);
        assert!(!calibra_con_una_fila(sin, Dimension::Diseno));
    }

    #[test]
    fn huella_actual_calibra_diseno() {
        let actual = fila_de_diseno_con_huella(Some(huella_de(Dimension::Diseno)));
        assert!(calibra_con_una_fila(actual, Dimension::Diseno));
    }

    /// Una fila sin huella no cuenta, tampoco en una dimensión de oráculo.
    #[test]
    fn fila_sin_huella_no_calibra_una_dimension_de_oraculo() {
        let sin = Fila {
            huella: None,
            ..fila("memora", Dimension::Seguridad, 1.0, Some(1.0))
        };
        assert!(!calibra_con_una_fila(sin, Dimension::Seguridad));
    }

    /// Crea una fila de Seguridad con exactitud 1.0 y el `tarea_hash` dado. Sus conteos pasan la muestra mínima.
    fn fila_con_tarea_hash(tarea_hash: Option<String>) -> Fila {
        Fila {
            tarea_hash,
            ..fila("memora", Dimension::Seguridad, 1.0, Some(1.0))
        }
    }

    #[test]
    fn fila_con_otro_tarea_toml_no_calibra_y_da_su_motivo() {
        let home = tempfile::tempdir().expect("home");
        let c = Calibraciones {
            v: VERSION,
            filas: vec![fila_con_tarea_hash(Some("tarea-vieja".into()))],
        };
        let mut puntajes = vec![puntaje(Dimension::Seguridad, 0.8)];
        c.aplicar_en(home.path(), "memora", "tarea-actual", &mut puntajes);
        assert!(!puntajes[0].calibrada);
        assert_eq!(
            c.motivo_sin_calibrar_en(home.path(), "memora", "tarea-actual", Dimension::Seguridad),
            Some("calibración con otro tarea.toml")
        );
    }

    #[test]
    fn fila_sin_tarea_hash_no_calibra() {
        let home = tempfile::tempdir().expect("home");
        let c = Calibraciones {
            v: VERSION,
            filas: vec![fila_con_tarea_hash(None)],
        };
        let mut puntajes = vec![puntaje(Dimension::Seguridad, 0.8)];
        c.aplicar_en(home.path(), "memora", "tarea-actual", &mut puntajes);
        assert!(!puntajes[0].calibrada);
        assert_eq!(
            c.motivo_sin_calibrar_en(home.path(), "memora", "tarea-actual", Dimension::Seguridad),
            Some(MOTIVO_SIN_CASOS)
        );
    }

    /// Fila que cuenta para `dimension` con `defectos` inyecciones distintas detectadas y `limpios` limpios bien,
    /// con la huella actual y el `tarea_hash` dado.
    fn fila_medida(
        tarea: &str,
        dimension: Dimension,
        defectos: u32,
        limpios: u32,
        tarea_hash: &str,
    ) -> Fila {
        Fila {
            defectos,
            inyecciones_distintas: Some(defectos),
            limpios,
            tarea_hash: Some(tarea_hash.into()),
            huella: Some(huella_de(dimension)),
            ..fila(tarea, dimension, 1.0, Some(1.0))
        }
    }

    /// Home temporal con `oraculos/<tarea>/tarea.toml` para cada `(tarea, texto)`.
    fn home_con_tomls(tomls: &[(&str, &str)]) -> tempfile::TempDir {
        let home = tempfile::tempdir().expect("home");
        for (tarea, texto) in tomls {
            let dir = home.path().join("oraculos").join(tarea);
            fs::create_dir_all(&dir).expect("carpeta de la tarea");
            fs::write(dir.join("tarea.toml"), texto).expect("escribe tarea.toml");
        }
        home
    }

    fn hash_de_texto(texto: &str) -> String {
        calcular_hash(texto.as_bytes())
    }

    #[test]
    fn wilson_inferior_16_de_16_y_5_de_5() {
        assert_eq!((wilson_inferior(16, 16) * 1000.0).round() / 1000.0, 0.806);
        assert_eq!((wilson_inferior(5, 5) * 1000.0).round() / 1000.0, 0.566);
        assert_eq!(wilson_inferior(0, 0), 0.0);
    }

    #[test]
    fn calibra_juez_cinco_de_cinco_en_una_tarea_no_calibra() {
        let home = tempfile::tempdir().expect("home");
        let c = Calibraciones {
            v: VERSION,
            filas: vec![fila_medida("memora", Dimension::Diseno, 5, 5, "")],
        };
        let mut puntajes = vec![puntaje(Dimension::Diseno, 0.8)];
        c.aplicar_en(home.path(), "memora", "", &mut puntajes);
        assert!(
            !puntajes[0].calibrada,
            "5 de 5 no alcanza la cota de Wilson"
        );
    }

    #[test]
    fn calibra_juez_16_de_16_repartido_en_cuatro_tareas_con_la_misma_huella_calibra() {
        let otras = [("brasa", "b"), ("cuarzo", "c"), ("dique", "d")];
        let home = home_con_tomls(&otras);
        let mut filas = vec![fila_medida("memora", Dimension::Diseno, 4, 4, "")];
        for (tarea, texto) in otras {
            filas.push(fila_medida(
                tarea,
                Dimension::Diseno,
                4,
                4,
                &hash_de_texto(texto),
            ));
        }
        let c = Calibraciones { v: VERSION, filas };
        let version = c.version_en(home.path(), "memora", "", Dimension::Diseno);
        assert_eq!(
            (
                version.defectos,
                version.detectados,
                version.limpios,
                version.limpios_bien
            ),
            (16, 16, 16, 16)
        );
        assert_eq!(version.tareas.len(), 4);
        let mut puntajes = vec![puntaje(Dimension::Diseno, 0.8)];
        c.aplicar_en(home.path(), "memora", "", &mut puntajes);
        assert!(puntajes[0].calibrada);
        assert_eq!(puntajes[0].exactitud_balanceada, Some(1.0));
    }

    #[test]
    fn fila_con_otra_huella_no_se_suma() {
        let home = home_con_tomls(&[("brasa", "b")]);
        let vieja = Fila {
            huella: Some("vieja".into()),
            ..fila_medida("brasa", Dimension::Diseno, 16, 16, &hash_de_texto("b"))
        };
        let c = Calibraciones {
            v: VERSION,
            filas: vec![fila_medida("memora", Dimension::Diseno, 16, 16, ""), vieja],
        };
        let version = c.version_en(home.path(), "memora", "", Dimension::Diseno);
        assert_eq!(version.defectos, 16);
        assert_eq!(version.tareas, ["memora".to_string()]);
    }

    #[test]
    fn fila_con_tarea_hash_de_otro_tarea_toml_no_se_suma() {
        let home = home_con_tomls(&[("brasa", "actual")]);
        let propia = fila_medida("memora", Dimension::Diseno, 16, 16, "vieja");
        let otra = fila_medida("brasa", Dimension::Diseno, 16, 16, &hash_de_texto("vieja"));
        let c = Calibraciones {
            v: VERSION,
            filas: vec![propia, otra],
        };
        assert!(
            c.version_en(home.path(), "memora", "", Dimension::Diseno)
                .tareas
                .is_empty()
        );
        // Control: con el hash actual de `brasa`, su fila sí cuenta.
        let vigente = fila_medida("brasa", Dimension::Diseno, 16, 16, &hash_de_texto("actual"));
        let c = Calibraciones {
            v: VERSION,
            filas: vec![vigente],
        };
        let version = c.version_en(home.path(), "memora", "", Dimension::Diseno);
        assert_eq!(version.tareas, ["brasa".to_string()]);
    }

    #[test]
    fn fila_de_otra_tarea_sin_tarea_toml_no_cuenta() {
        let home = home_con_tomls(&[]);
        let c = Calibraciones {
            v: VERSION,
            filas: vec![fila_medida(
                "brasa",
                Dimension::Diseno,
                16,
                16,
                &hash_de_texto("b"),
            )],
        };
        assert!(
            c.version_en(home.path(), "memora", "", Dimension::Diseno)
                .tareas
                .is_empty()
        );
    }

    #[test]
    fn por_tarea_cuenta_la_fila_mas_reciente_que_vale() {
        let home = tempfile::tempdir().expect("home");
        let nueva_incompleta = Fila {
            ts: 2.0,
            incompleta: true,
            ..fila_medida("memora", Dimension::Diseno, 4, 4, "")
        };
        let vieja_valida = Fila {
            ts: 1.0,
            ..fila_medida("memora", Dimension::Diseno, 16, 16, "")
        };
        let c = Calibraciones {
            v: VERSION,
            filas: vec![nueva_incompleta, vieja_valida],
        };
        let version = c.version_en(home.path(), "memora", "", Dimension::Diseno);
        assert_eq!(version.defectos, 16, "la incompleta no tapa a la válida");

        let nueva = Fila {
            ts: 2.0,
            ..fila_medida("memora", Dimension::Diseno, 4, 4, "")
        };
        let vieja = Fila {
            ts: 1.0,
            ..fila_medida("memora", Dimension::Diseno, 16, 16, "")
        };
        let c = Calibraciones {
            v: VERSION,
            filas: vec![vieja, nueva],
        };
        let version = c.version_en(home.path(), "memora", "", Dimension::Diseno);
        assert_eq!(
            version.defectos, 4,
            "dos filas válidas cuentan una vez: gana la reciente"
        );
    }

    #[test]
    fn oraculo_un_defecto_y_tres_limpios_bien_calibra() {
        let home = tempfile::tempdir().expect("home");
        let c = Calibraciones {
            v: VERSION,
            filas: vec![fila_medida("memora", Dimension::Seguridad, 1, 3, "")],
        };
        let mut puntajes = vec![puntaje(Dimension::Seguridad, 0.0)];
        c.aplicar_en(home.path(), "memora", "", &mut puntajes);
        assert!(puntajes[0].calibrada);
    }

    #[test]
    fn oraculo_un_limpio_mal_no_calibra() {
        let home = tempfile::tempdir().expect("home");
        let c = Calibraciones {
            v: VERSION,
            filas: vec![Fila {
                especificidad: Some(2.0 / 3.0),
                ..fila_medida("memora", Dimension::Seguridad, 1, 3, "")
            }],
        };
        let mut puntajes = vec![puntaje(Dimension::Seguridad, 0.0)];
        c.aplicar_en(home.path(), "memora", "", &mut puntajes);
        assert!(!puntajes[0].calibrada);
    }

    #[test]
    fn dimension_sin_casos_aplicables_da_motivo_sin_casos() {
        let home = tempfile::tempdir().expect("home");
        let vacio = Calibraciones::default();
        let mut puntajes = vec![puntaje(Dimension::Seguridad, 0.8)];
        vacio.aplicar_en(home.path(), "memora", "", &mut puntajes);
        assert!(!puntajes[0].calibrada);
        assert_eq!(
            vacio.motivo_sin_calibrar_en(home.path(), "memora", "", Dimension::Seguridad),
            Some(MOTIVO_SIN_CASOS)
        );
        // Una fila incompleta tampoco cuenta.
        let incompleta = Calibraciones {
            v: VERSION,
            filas: vec![Fila {
                incompleta: true,
                ..fila_medida("memora", Dimension::Seguridad, 16, 16, "")
            }],
        };
        assert_eq!(
            incompleta.motivo_sin_calibrar_en(home.path(), "memora", "", Dimension::Seguridad),
            Some(MOTIVO_SIN_CASOS)
        );
    }

    /// Guarda: el 20% va sobre los casos juntos. 3 de 20 limpios sin veredicto (15%) calibran, aunque una
    /// tarea sola pase de 20%.
    #[test]
    fn regla_del_20_por_ciento_sobre_casos_juntos_tres_de_veinte_calibra() {
        let home = home_con_tomls(&[("brasa", "b")]);
        let c = Calibraciones {
            v: VERSION,
            filas: vec![
                fila_medida("memora", Dimension::Diseno, 8, 10, ""),
                Fila {
                    limpios_sin_veredicto: 3,
                    ..fila_medida("brasa", Dimension::Diseno, 8, 10, &hash_de_texto("b"))
                },
            ],
        };
        let version = c.version_en(home.path(), "memora", "", Dimension::Diseno);
        assert_eq!((version.limpios, version.limpios_sin_veredicto), (20, 3));
        assert!(version.calibrada(true));
    }

    /// Guarda: 5 de 20 limpios sin veredicto (25%) no calibran, aunque cada dato de la dimensión esté bien.
    /// Se usa Seguridad (oráculo) para que solo la regla del 20% decida.
    #[test]
    fn regla_del_20_por_ciento_sobre_casos_juntos_cinco_de_veinte_no_calibra() {
        let home = home_con_tomls(&[("brasa", "b")]);
        let c = Calibraciones {
            v: VERSION,
            filas: vec![
                fila_medida("memora", Dimension::Seguridad, 8, 10, ""),
                Fila {
                    limpios_sin_veredicto: 5,
                    ..fila_medida("brasa", Dimension::Seguridad, 8, 10, &hash_de_texto("b"))
                },
            ],
        };
        let version = c.version_en(home.path(), "memora", "", Dimension::Seguridad);
        assert_eq!((version.limpios, version.limpios_sin_veredicto), (20, 5));
        assert!(!version.calibrada(false));
    }

    #[test]
    fn version_de_sondas_de_arquitectura_cambia_su_huella_y_no_la_de_seguridad() {
        let prompt = huella_del_prompt();
        assert_eq!(version_de_sondas(Dimension::Arquitectura), 3);
        assert_ne!(
            huella_con_version(Dimension::Arquitectura, &prompt, 1),
            huella_con_version(Dimension::Arquitectura, &prompt, 3)
        );
        assert_eq!(
            huella_de(Dimension::Arquitectura),
            huella_con_version(Dimension::Arquitectura, &prompt, 3)
        );
        // Seguridad subió a 2 en su propia versión. Su huella sigue sin depender de la de Arquitectura.
        assert_eq!(
            huella_de(Dimension::Seguridad),
            huella_con_version(Dimension::Seguridad, &prompt, 2)
        );
    }

    /// Huellas de la base (antes de la Tarea 169) de las seis dimensiones de oráculo: no cambian.
    #[test]
    fn huella_p169_las_seis_de_oraculo_no_cambian() {
        let base = [
            (Dimension::Funciona, "b4ec060a4cdeb4dc"),
            (Dimension::Seguridad, "6b15c7c7291f637e"),
            (Dimension::Completitud, "ce508b6314e2b5ca"),
            (Dimension::Pruebas, "cd85103d4cfb9aa1"),
            (Dimension::Eficiencia, "5aa7d3c6dcb51df4"),
            (Dimension::Entrega, "8a9975311af332d3"),
        ];
        for (dimension, literal) in base {
            assert_eq!(huella_de(dimension), literal, "{dimension:?}");
        }
    }

    /// Huellas de las tres dimensiones del juez: la Tarea 170 las vuelve a las de 2020ecc.
    #[test]
    fn huella_p170_las_tres_del_juez_son_las_de_2020ecc() {
        assert_eq!(huella_de(Dimension::Arquitectura), "60c5fb9b0d576398");
        assert_eq!(huella_de(Dimension::Diseno), "19b81dea4119d429");
        assert_eq!(huella_de(Dimension::Estructura), "afbc695e7b008336");
    }

    /// Una fila de Diseno con la huella de 2020ecc calibra; con la huella de la Tarea 169 no.
    #[test]
    fn huella_p170_fila_de_diseno_con_la_huella_nueva_calibra() {
        let home = tempfile::tempdir().expect("home");
        let con_huella = |huella: String| {
            let c = Calibraciones {
                v: VERSION,
                filas: vec![Fila {
                    huella: Some(huella),
                    ..fila_medida("memora", Dimension::Diseno, 16, 16, "")
                }],
            };
            c.version_en(home.path(), "memora", "", Dimension::Diseno)
        };
        let nueva = con_huella("19b81dea4119d429".into());
        assert!(nueva.calibrada(true));
        let de_169 = con_huella("9b2a621ebb5c4632".into());
        assert!(!de_169.calibrada(true));
    }

    /// Una fila `base_sin_veredicto` no mide: no pisa los inestables de la medición anterior.
    #[test]
    fn inestables_de_salta_la_fila_con_base_sin_veredicto() {
        let vieja = Fila {
            inestables: vec!["diseno.errores".into()],
            huella: Some(huella_de(Dimension::Diseno)),
            tarea_hash: Some("tarea-actual".into()),
            ..fila("memora", Dimension::Diseno, 1.0, Some(1.0))
        };
        let nueva = Fila {
            base_sin_veredicto: Some("juicio 2 de la base sin veredicto: x".into()),
            huella: Some(huella_de(Dimension::Diseno)),
            tarea_hash: Some("tarea-actual".into()),
            ..fila("memora", Dimension::Diseno, 2.0, Some(1.0))
        };
        let c = Calibraciones {
            v: VERSION,
            filas: vec![nueva, vieja],
        };
        assert_eq!(
            c.inestables_de("memora", "tarea-actual", Dimension::Diseno),
            ["diseno.errores".to_string()]
        );
    }

    #[test]
    fn inestables_de_da_los_de_la_fila_mas_reciente() {
        let vieja = Fila {
            inestables: vec!["diseno.errores".into()],
            huella: Some(huella_de(Dimension::Diseno)),
            tarea_hash: Some("tarea-actual".into()),
            ..fila("memora", Dimension::Diseno, 1.0, Some(1.0))
        };
        let nueva = Fila {
            inestables: vec!["diseno.ciclos".into()],
            huella: Some(huella_de(Dimension::Diseno)),
            tarea_hash: Some("tarea-actual".into()),
            ..fila("memora", Dimension::Diseno, 2.0, Some(1.0))
        };
        let c = Calibraciones {
            v: VERSION,
            filas: vec![nueva, vieja],
        };
        assert_eq!(
            c.inestables_de("memora", "tarea-actual", Dimension::Diseno),
            ["diseno.ciclos".to_string()]
        );
        assert!(
            c.inestables_de("otra", "tarea-actual", Dimension::Diseno)
                .is_empty()
        );
    }

    #[test]
    fn inestables_de_con_huella_vieja_no_los_da() {
        let vieja = Fila {
            inestables: vec!["diseno.errores".into()],
            huella: Some("vieja".into()),
            ..fila("memora", Dimension::Diseno, 1.0, Some(1.0))
        };
        let c = Calibraciones {
            v: VERSION,
            filas: vec![vieja],
        };
        assert!(
            c.inestables_de("memora", "tarea-actual", Dimension::Diseno)
                .is_empty()
        );
    }

    #[test]
    fn inestables_de_con_otro_tarea_toml_no_los_da() {
        let otra = Fila {
            inestables: vec!["diseno.ciclos".into()],
            huella: Some(huella_de(Dimension::Diseno)),
            tarea_hash: Some("tarea-vieja".into()),
            ..fila("memora", Dimension::Diseno, 1.0, Some(1.0))
        };
        let c = Calibraciones {
            v: VERSION,
            filas: vec![otra],
        };
        assert!(
            c.inestables_de("memora", "tarea-actual", Dimension::Diseno)
                .is_empty()
        );
    }

    #[test]
    fn inestables_de_con_mismo_tarea_toml_los_da() {
        let misma = Fila {
            inestables: vec!["diseno.ciclos".into()],
            huella: Some(huella_de(Dimension::Diseno)),
            tarea_hash: Some("tarea-actual".into()),
            ..fila("memora", Dimension::Diseno, 1.0, Some(1.0))
        };
        let c = Calibraciones {
            v: VERSION,
            filas: vec![misma],
        };
        assert_eq!(
            c.inestables_de("memora", "tarea-actual", Dimension::Diseno),
            ["diseno.ciclos".to_string()]
        );
    }

    #[test]
    fn inestables_de_sirve_la_fila_vigente_aunque_una_nueva_sea_de_otro_tarea_toml() {
        let vigente = Fila {
            inestables: vec!["diseno.ciclos".into()],
            huella: Some(huella_de(Dimension::Diseno)),
            tarea_hash: Some("tarea-actual".into()),
            ..fila("memora", Dimension::Diseno, 1.0, Some(1.0))
        };
        let otra = Fila {
            inestables: vec!["diseno.errores".into()],
            huella: Some(huella_de(Dimension::Diseno)),
            tarea_hash: Some("tarea-vieja".into()),
            ..fila("memora", Dimension::Diseno, 2.0, Some(1.0))
        };
        let c = Calibraciones {
            v: VERSION,
            filas: vec![otra, vigente],
        };
        assert_eq!(
            c.inestables_de("memora", "tarea-actual", Dimension::Diseno),
            ["diseno.ciclos".to_string()]
        );
    }

    #[test]
    fn inestables_de_sin_tarea_hash_no_los_da() {
        let sin_hash = Fila {
            inestables: vec!["diseno.ciclos".into()],
            huella: Some(huella_de(Dimension::Diseno)),
            tarea_hash: None,
            ..fila("memora", Dimension::Diseno, 1.0, Some(1.0))
        };
        let c = Calibraciones {
            v: VERSION,
            filas: vec![sin_hash],
        };
        assert!(
            c.inestables_de("memora", "tarea-actual", Dimension::Diseno)
                .is_empty()
        );
    }

    #[test]
    fn inestables_de_sin_huella_en_dimension_sin_juez_no_los_da() {
        assert!(!tiene_items_de_juez(Dimension::Seguridad));
        let sin_huella = Fila {
            inestables: vec!["seguridad.unsafe".into()],
            huella: None,
            tarea_hash: Some("tarea-actual".into()),
            ..fila("memora", Dimension::Seguridad, 1.0, Some(1.0))
        };
        let c = Calibraciones {
            v: VERSION,
            filas: vec![sin_huella],
        };
        assert!(
            c.inestables_de("memora", "tarea-actual", Dimension::Seguridad)
                .is_empty()
        );
    }

    #[test]
    fn calibra_fila_vieja_con_motivo_inestable_en_no_aplica_se_lee_como_inestable() {
        let texto = r#"{"v":1,"filas":[
            {"tarea":"memora","dimension":"diseno","n":0,"semilla":42,"ts":1.0,
             "no_aplica":"inestable en esta tarea: diseno.modularidad"},
            {"tarea":"memora","dimension":"seguridad","n":0,"semilla":42,"ts":1.0,
             "no_aplica":"no aplica: la tarea no define [entrega]"}
        ]}"#;
        let home = home_con(texto);
        let leida = Calibraciones::cargar(home.path()).expect("carga");
        let inestable = &leida.filas[0];
        assert_eq!(
            inestable.inestable.as_deref(),
            Some("inestable en esta tarea: diseno.modularidad")
        );
        assert_eq!(inestable.no_aplica, None);
        let no_aplica = &leida.filas[1];
        assert_eq!(no_aplica.inestable, None);
        assert_eq!(
            no_aplica.no_aplica.as_deref(),
            Some("no aplica: la tarea no define [entrega]")
        );
    }

    #[test]
    fn dimension_solo_de_sondas_con_huella_distinta_no_calibra() {
        let otra = Fila {
            inestables: Vec::new(),
            huella: Some("vieja".into()),
            ..fila("memora", Dimension::Seguridad, 1.0, Some(1.0))
        };
        assert!(!calibra_con_una_fila(otra, Dimension::Seguridad));
    }

    #[test]
    fn motivo_de_otro_juez_aparece_con_huella_vieja() {
        let home = tempfile::tempdir().expect("home");
        let c = Calibraciones {
            v: VERSION,
            filas: vec![fila_de_diseno_con_huella(Some("vieja".into()))],
        };
        assert_eq!(
            c.motivo_sin_calibrar_en(home.path(), "memora", "", Dimension::Diseno),
            Some("calibración de otro juez")
        );
        let vigente = Calibraciones {
            v: VERSION,
            filas: vec![fila_de_diseno_con_huella(Some(huella_de(
                Dimension::Diseno,
            )))],
        };
        assert_eq!(
            vigente.motivo_sin_calibrar_en(home.path(), "memora", "", Dimension::Diseno),
            None
        );
        assert_eq!(
            c.motivo_sin_calibrar_en(home.path(), "otra", "", Dimension::Diseno),
            Some(MOTIVO_SIN_CASOS)
        );
    }

    #[test]
    fn fila_vieja_sin_huella_en_json_se_lee_none() {
        let fila = fila("memora", Dimension::Diseno, 1.0, Some(1.0));
        let mut vieja = serde_json::to_value(&fila).expect("serializa");
        vieja.as_object_mut().expect("objeto").remove("huella");
        let leida: Fila = serde_json::from_value(vieja).expect("un JSON viejo parsea");
        assert_eq!(leida.huella, None);
    }

    #[test]
    fn calibra_huella_de_seguridad_no_depende_del_prompt() {
        assert_eq!(
            huella_con_version(
                Dimension::Seguridad,
                "a",
                version_de_sondas(Dimension::Seguridad)
            ),
            huella_con_version(
                Dimension::Seguridad,
                "b",
                version_de_sondas(Dimension::Seguridad)
            )
        );
    }

    #[test]
    fn calibra_huella_de_diseno_depende_del_prompt() {
        assert_ne!(
            huella_con_version(Dimension::Diseno, "a", version_de_sondas(Dimension::Diseno)),
            huella_con_version(Dimension::Diseno, "b", version_de_sondas(Dimension::Diseno))
        );
    }

    #[test]
    fn calibra_huella_de_diseno_incluye_su_version_de_sondas_2() {
        // Diseno subió a la versión 2 al leer el mapa sobre `limpia`. Su huella ya no es la de la versión base.
        let juntas: String = rubricas_de(Dimension::Diseno)
            .iter()
            .map(Rubrica::hash)
            .collect();
        let esperada =
            calcular_hash(format!("{}\n{juntas}\nsondas v2", huella_del_prompt()).as_bytes());
        assert_eq!(huella_de(Dimension::Diseno), esperada);
    }

    #[test]
    fn calibrar_con_escribe_la_huella_de_su_dimension() {
        let base = veredicto_base();
        let fila = calibrar(
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| if limpia { base.clone() } else { hundido(base) },
            20,
        );
        assert_eq!(fila.huella, Some(huella_de(Dimension::Seguridad)));
        assert_ne!(
            huella_de(Dimension::Seguridad),
            huella_de(Dimension::Diseno)
        );
    }

    #[test]
    fn calibrar_con_escribe_el_hash_del_tarea_toml() {
        let base = veredicto_base();
        let (_t, tarea) = tarea_prueba();
        let ev = falso(Path::new(FIXTURE), &base, |limpia, _, base| {
            if limpia { base.clone() } else { hundido(base) }
        });
        let fila = calibrar_con(
            &tarea,
            Dimension::Seguridad,
            20,
            42,
            Path::new(FIXTURE),
            &ev,
        )
        .expect("calibra");
        let esperado = calcular_hash(&fs::read(tarea.dir.join("tarea.toml")).expect("lee"));
        assert_eq!(fila.tarea_hash, Some(esperado));
    }

    #[test]
    fn calibra_n_dos_con_un_defecto_y_un_limpio_acertados_calibra_el_oraculo() {
        let home = tempfile::tempdir().expect("home");
        let base = veredicto_base();
        let fila = calibrar(
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| if limpia { base.clone() } else { hundido(base) },
            2,
        );
        assert_eq!((fila.defectos, fila.limpios), (1, 1));
        assert_eq!(fila.exactitud_balanceada, Some(1.0));
        let tarea = fila.tarea.clone();
        let hash = fila
            .tarea_hash
            .clone()
            .expect("calibrar deja el hash del tarea.toml");
        let c = Calibraciones {
            v: VERSION,
            filas: vec![fila],
        };
        let mut puntajes = vec![puntaje(Dimension::Seguridad, 0.0)];
        c.aplicar_en(home.path(), &tarea, &hash, &mut puntajes);
        assert!(
            puntajes[0].calibrada,
            "un defecto detectado y un limpio bien calibran un oráculo"
        );
        assert_eq!(puntajes[0].exactitud_balanceada, Some(1.0));
    }

    #[test]
    fn calibra_cinco_defectos_y_cinco_limpios_acertados_si_califica() {
        let home = tempfile::tempdir().expect("home");
        let base = veredicto_base();
        let fila = calibrar(
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| if limpia { base.clone() } else { hundido(base) },
            20,
        );
        // Con 10 casos Seguridad da 4 defectos: el fixture tiene 4 archivos con secretos y un solo parseo. Con 20, 5.
        assert_eq!((fila.defectos, fila.limpios), (5, 10));
        let tarea = fila.tarea.clone();
        let hash = fila
            .tarea_hash
            .clone()
            .expect("calibrar deja el hash del tarea.toml");
        let c = Calibraciones {
            v: VERSION,
            filas: vec![fila],
        };
        let mut puntajes = vec![puntaje(Dimension::Seguridad, 0.0)];
        c.aplicar_en(home.path(), &tarea, &hash, &mut puntajes);
        assert!(puntajes[0].calibrada);
        assert_eq!(puntajes[0].exactitud_balanceada, Some(1.0));
    }

    #[test]
    fn calibra_cuatro_de_cuatro_no_alcanza_la_cota_de_wilson() {
        let home = tempfile::tempdir().expect("home");
        for (defectos, limpios) in [(4, 16), (16, 4)] {
            let c = Calibraciones {
                v: VERSION,
                filas: vec![fila_medida(
                    "memora",
                    Dimension::Diseno,
                    defectos,
                    limpios,
                    "",
                )],
            };
            let mut puntajes = vec![puntaje(Dimension::Diseno, 0.8)];
            c.aplicar_en(home.path(), "memora", "", &mut puntajes);
            assert!(
                !puntajes[0].calibrada,
                "{defectos} defectos y {limpios} limpios"
            );
        }
    }

    #[test]
    fn calibra_ida_y_vuelta_del_archivo() {
        let c = Calibraciones {
            v: VERSION,
            filas: vec![fila("memora", Dimension::Seguridad, 1.5, Some(0.95))],
        };
        let texto = serde_json::to_string(&c).expect("serializa");
        let home = home_con(&texto);
        assert_eq!(Calibraciones::cargar(home.path()).expect("carga"), c);
    }

    #[test]
    fn calibra_esquema_lista_la_fila_con_sus_campos() {
        let esquema = crate::esquema::json("calibracion").expect("tipo conocido");
        assert!(esquema.contains("exactitud_balanceada"), "{esquema}");
        assert!(esquema.contains("items"), "{esquema}");
    }

    /// Elección de un juez por API con `modelo`.
    fn eleccion_juez(modelo: &str) -> Eleccion {
        Eleccion {
            via: crate::tipos::Via::Api,
            proveedor: Some(crate::tipos::Proveedor::Anthropic),
            modelo: Some(modelo.into()),
            razonamiento: true,
            motivo: "prueba".into(),
            rol: Some(crate::tipos::Rol::Juzga),
        }
    }

    const MODELO_JUEZ: &str = "claude-sonnet-5-5";

    #[test]
    fn calibra_validar_precios_sin_precio_nombra_el_modelo_y_sale_con_2() {
        let mut cfg = Config::default();
        cfg.precios.remove(MODELO_JUEZ);
        let eleccion = eleccion_juez(MODELO_JUEZ);
        let jueces = JuecesCaso {
            diseno: Some(&eleccion),
            config: None,
        };
        let partes = Partes {
            dimension: Some(Dimension::Diseno),
            juez_diseno: true,
            ..Partes::default()
        };
        let error = validar_precios_de_jueces(&cfg, &jueces, &partes).expect_err("sin precio");
        assert_eq!(error.codigo_de_salida(), 2);
        let texto = error.to_string();
        assert!(texto.contains(MODELO_JUEZ), "{texto}");
        assert!(texto.contains("sin precio"), "{texto}");
    }

    #[test]
    fn calibra_modelos_sin_precio_solo_mira_los_jueces_que_las_partes_piden() {
        let mut cfg = Config::default();
        cfg.precios.remove(MODELO_JUEZ);
        let eleccion = eleccion_juez(MODELO_JUEZ);
        let jueces = JuecesCaso {
            diseno: Some(&eleccion),
            config: Some(&eleccion),
        };
        let partes = Partes {
            dimension: Some(Dimension::Seguridad),
            nativas: true,
            ..Partes::default()
        };
        assert!(modelos_sin_precio(&cfg, &jueces, &partes).is_empty());
    }

    #[test]
    fn calibra_aplicar_fila_incompleta_no_calibra_aunque_la_exactitud_llegue_a_0_9() {
        let home = tempfile::tempdir().expect("home");
        let mut incompleta = fila("memora", Dimension::Seguridad, 2.0, Some(0.95));
        incompleta.incompleta = true;
        let c = Calibraciones {
            v: VERSION,
            filas: vec![incompleta],
        };
        let mut puntajes = vec![puntaje(Dimension::Seguridad, 0.8)];
        c.aplicar_en(home.path(), "memora", "", &mut puntajes);
        assert!(!puntajes[0].calibrada);
        assert!(global_de(&puntajes).is_none());
    }

    #[test]
    fn calibra_fila_sin_el_campo_incompleta_en_el_json_lee_completa() {
        let texto = r#"{"v":1,"filas":[{"tarea":"memora","dimension":"seguridad","n":20,"semilla":42,"ts":1.0,"exactitud_balanceada":0.95}]}"#;
        let c: Calibraciones = serde_json::from_str(texto).expect("parsea");
        assert!(!c.filas[0].incompleta);
        assert!(
            c.de("memora", Dimension::Seguridad)
                .is_some_and(|f| !f.incompleta)
        );
    }

    #[test]
    fn calibra_casos_reserva_el_nombre_base_si_esta_libre() {
        let dir = tempfile::tempdir().expect("dir");
        let (ruta, _) = reservar_destino(dir.path(), "x").expect("reserva");
        assert_eq!(ruta.file_name().expect("nombre"), "x.casos.jsonl");
    }

    #[test]
    fn calibra_casos_reserva_el_sufijo_si_el_nombre_ya_existe() {
        let dir = tempfile::tempdir().expect("dir");
        fs::write(dir.path().join("x.casos.jsonl"), "").expect("escribe");
        fs::write(dir.path().join("x-2.casos.jsonl"), "").expect("escribe");
        let (ruta, _) = reservar_destino(dir.path(), "x").expect("reserva");
        assert_eq!(ruta.file_name().expect("nombre"), "x-3.casos.jsonl");
    }

    /// Motivo que emite la sonda de clippy cuando el código no compila.
    const NO_COMPILA: &str = "el código no compila: error[E0432]: unresolved import";

    /// Veredicto de `dimension` con `valor` y, si `sin` es `Some`, sin veredicto con ese motivo.
    fn veredicto_de(dimension: Dimension, valor: f32, sin: Option<&str>) -> Veredicto {
        Veredicto {
            puntajes: vec![Puntaje {
                sin_veredicto: sin.map(str::to_string),
                ..puntaje(dimension, valor)
            }],
            ..Veredicto::default()
        }
    }

    /// La copia de `base` con su dimensión sin veredicto por `motivo`.
    fn con_motivo(base: &Veredicto, motivo: &str) -> Veredicto {
        let mut v = base.clone();
        v.puntajes[0].sin_veredicto = Some(motivo.into());
        v
    }

    /// La copia de `base` con su dimensión en cero: un defecto que la dimensión detecta.
    fn bajada(base: &Veredicto) -> Veredicto {
        let mut v = base.clone();
        v.puntajes[0].valor = 0.0;
        v
    }

    /// La copia de `base` con un hallazgo de sonda nuevo en `dimension`: un defecto que la regla con juez detecta.
    fn con_hallazgo_de_sonda(base: &Veredicto, dimension: Dimension) -> Veredicto {
        let mut v = base.clone();
        let mut nuevo = hallazgo("nuevo-sonda");
        nuevo.dimension = dimension;
        v.hallazgos.push(nuevo);
        v
    }

    fn faltante(motivo: &str) -> ItemFaltante {
        ItemFaltante {
            item: "pruebas.mutacion".into(),
            motivo: motivo.into(),
        }
    }

    #[test]
    fn rompe_la_compilacion_no_compila_nuevo_en_estructura_es_verdadero() {
        let base = veredicto_de(Dimension::Estructura, 1.0, None);
        let veredicto = con_motivo(&base, NO_COMPILA);
        assert!(rompe_la_compilacion(
            &base,
            &veredicto,
            Dimension::Estructura
        ));
    }

    #[test]
    fn rompe_la_compilacion_motivo_que_la_base_ya_tiene_es_falso() {
        let base = con_motivo(&veredicto_de(Dimension::Estructura, 1.0, None), NO_COMPILA);
        let veredicto = con_motivo(&base, NO_COMPILA);
        assert!(!rompe_la_compilacion(
            &base,
            &veredicto,
            Dimension::Estructura
        ));
    }

    #[test]
    fn rompe_la_compilacion_reconoce_fallan_sin_mutaciones_en_faltantes() {
        let base = veredicto_de(Dimension::Pruebas, 1.0, None);
        let mut veredicto = base.clone();
        veredicto.puntajes[0].faltantes =
            vec![faltante("los tests del proyecto fallan sin mutaciones")];
        assert!(rompe_la_compilacion(&base, &veredicto, Dimension::Pruebas));
    }

    #[test]
    fn rompe_la_compilacion_faltante_que_la_base_ya_tiene_es_falso() {
        let mut base = veredicto_de(Dimension::Pruebas, 1.0, None);
        base.puntajes[0].faltantes = vec![faltante("los tests del proyecto fallan sin mutaciones")];
        let veredicto = base.clone();
        assert!(!rompe_la_compilacion(&base, &veredicto, Dimension::Pruebas));
    }

    #[test]
    fn rompe_la_compilacion_funciona_y_completitud_con_marcador_nuevo_es_verdadero() {
        for dimension in [Dimension::Completitud, Dimension::Funciona] {
            let base = veredicto_de(dimension, 1.0, None);
            let veredicto = con_motivo(&base, NO_COMPILA);
            assert!(rompe_la_compilacion(&base, &veredicto, dimension));
        }
    }

    #[test]
    fn rompe_la_compilacion_funciona_y_completitud_con_no_compila_nuevo_es_verdadero() {
        // Un build roto da Funciona y Completitud en 0 y deja `no_compila`, sin marcador en el puntaje.
        for dimension in [Dimension::Completitud, Dimension::Funciona] {
            let base = veredicto_de(dimension, 1.0, None);
            let veredicto = Veredicto {
                no_compila: true,
                ..bajada(&base)
            };
            assert!(rompe_la_compilacion(&base, &veredicto, dimension));
        }
    }

    #[test]
    fn rompe_la_compilacion_no_compila_que_la_base_ya_tiene_es_falso() {
        for dimension in [Dimension::Completitud, Dimension::Funciona] {
            let base = Veredicto {
                no_compila: true,
                ..veredicto_de(dimension, 1.0, None)
            };
            let veredicto = bajada(&base);
            assert!(!rompe_la_compilacion(&base, &veredicto, dimension));
        }
    }

    #[test]
    fn rompe_la_compilacion_otro_motivo_es_falso() {
        let base = veredicto_de(Dimension::Estructura, 1.0, None);
        let veredicto = con_motivo(&base, "sin sonda");
        assert!(!rompe_la_compilacion(
            &base,
            &veredicto,
            Dimension::Estructura
        ));
    }

    #[test]
    fn rompe_la_compilacion_corte_de_descarga_no_cuenta() {
        // Un corte de la descarga deja `no_compila`, pero no lo causa el código inyectado.
        for dimension in [Dimension::Completitud, Dimension::Funciona] {
            let base = veredicto_de(dimension, 1.0, None);
            let veredicto = Veredicto {
                no_compila: true,
                ..con_motivo(&base, &crate::oracle::motivo_de_corte("no instala", "x"))
            };
            assert!(
                !rompe_la_compilacion(&base, &veredicto, dimension),
                "{dimension:?}"
            );
        }
    }

    fn mutante_estado(nombre: &str, estado: EstadoMutante) -> MutanteEstado {
        MutanteEstado {
            nombre: nombre.into(),
            estado,
            duracion_segundos: None,
        }
    }

    fn mutante_muerto(nombre: &str, tests: &[&str]) -> MutanteMuerto {
        MutanteMuerto {
            archivo: "src/lib.rs".into(),
            linea: 1,
            nombre: nombre.into(),
            tests: tests.iter().map(|t| t.to_string()).collect(),
        }
    }

    /// Tarea 101, A2: un mutante que pasa de muerto a vivo, con todos sus asesinos apagados, es explicado.
    #[test]
    fn separar_cambios_muerto_a_vivo_con_asesinos_apagados_no_es_ruido() {
        let base = [mutante_estado("x", EstadoMutante::Muerto)];
        let caso = [mutante_estado("x", EstadoMutante::Vivo)];
        let muertos = [mutante_muerto("x", &["t::a", "t::b"])];
        let apagados = ["t::a".to_string(), "t::b".to_string()];
        let (ruido, explicados) = separar_cambios(&base, &caso, None, &muertos, &apagados);
        assert!(ruido.is_empty(), "{ruido:?}");
        assert_eq!(explicados, vec!["x".to_string()]);
    }

    /// Tarea 101, A2: con un asesino activo, el mismo cambio de muerto a vivo sigue siendo ruido.
    #[test]
    fn separar_cambios_muerto_a_vivo_con_asesino_activo_es_ruido() {
        let base = [mutante_estado("x", EstadoMutante::Muerto)];
        let caso = [mutante_estado("x", EstadoMutante::Vivo)];
        let muertos = [mutante_muerto("x", &["t::a", "t::b"])];
        let apagados = ["t::a".to_string()];
        let (ruido, explicados) = separar_cambios(&base, &caso, None, &muertos, &apagados);
        assert_eq!(ruido, vec!["x".to_string()]);
        assert!(explicados.is_empty(), "{explicados:?}");
    }

    /// Tarea 101, A2: un mutante que pasa de vivo a muerto es ruido, aunque sus tests estén apagados.
    #[test]
    fn separar_cambios_vivo_a_muerto_es_ruido_siempre() {
        let base = [mutante_estado("x", EstadoMutante::Vivo)];
        let caso = [mutante_estado("x", EstadoMutante::Muerto)];
        let muertos = [mutante_muerto("x", &["t::a"])];
        let apagados = ["t::a".to_string()];
        let (ruido, explicados) = separar_cambios(&base, &caso, None, &muertos, &apagados);
        assert_eq!(ruido, vec!["x".to_string()]);
        assert!(explicados.is_empty(), "{explicados:?}");
    }

    /// Tarea 101, A2: sin tests apagados (un caso limpio o de otro defecto), todo cambio es ruido.
    #[test]
    fn separar_cambios_sin_tests_apagados_todo_cambio_es_ruido() {
        let base = [mutante_estado("x", EstadoMutante::Muerto)];
        let caso = [mutante_estado("x", EstadoMutante::Vivo)];
        let muertos = [mutante_muerto("x", &["t::a"])];
        let (ruido, explicados) = separar_cambios(&base, &caso, None, &muertos, &[]);
        assert_eq!(ruido, vec!["x".to_string()]);
        assert!(explicados.is_empty(), "{explicados:?}");
    }

    /// Tarea 101, A2: un mutante muerto sin asesinos conocidos no se explica: no hay prueba de que el defecto lo causó.
    #[test]
    fn separar_cambios_sin_asesinos_conocidos_es_ruido() {
        let base = [mutante_estado("x", EstadoMutante::Muerto)];
        let caso = [mutante_estado("x", EstadoMutante::Vivo)];
        let muertos = [mutante_muerto("x", &[])];
        let apagados = ["t::a".to_string()];
        let (ruido, explicados) = separar_cambios(&base, &caso, None, &muertos, &apagados);
        assert_eq!(ruido, vec!["x".to_string()]);
        assert!(explicados.is_empty(), "{explicados:?}");
    }

    /// Tarea 101, A2: el mutante elegido por el defecto no entra ni como ruido ni como explicado.
    #[test]
    fn separar_cambios_el_elegido_no_cuenta() {
        let base = [mutante_estado("e", EstadoMutante::Muerto)];
        let caso = [mutante_estado("e", EstadoMutante::Vivo)];
        let muertos = [mutante_muerto("e", &["t::a"])];
        let apagados = ["t::a".to_string()];
        let (ruido, explicados) = separar_cambios(&base, &caso, Some("e"), &muertos, &apagados);
        assert!(ruido.is_empty() && explicados.is_empty());
    }

    #[test]
    fn calibra_inyeccion_invalida_se_reemplaza_por_el_siguiente_candidato() {
        let base = veredicto_de(Dimension::Estructura, 1.0, None);
        let primera = Mutex::new(true);
        let (_t, tarea) = tarea_prueba();
        let ev = falso(Path::new(FIXTURE), &base, |limpia, _, base| {
            if limpia {
                base.clone()
            } else if std::mem::replace(&mut *primera.lock().expect("lock"), false) {
                con_motivo(base, NO_COMPILA)
            } else {
                // Estructura detecta por sondas o por el juez (Tarea 63): una baja de `valor` ya no cuenta.
                con_hallazgo_de_sonda(base, Dimension::Estructura)
            }
        });
        let fila = calibrar_con(
            &tarea,
            Dimension::Estructura,
            2,
            42,
            Path::new(FIXTURE),
            &ev,
        )
        .expect("calibra");
        assert_eq!(
            (
                fila.n,
                fila.defectos,
                fila.limpios,
                fila.no_aplicable,
                fila.reemplazos
            ),
            (2, 1, 1, 0, 1)
        );
        assert_eq!(fila.sensibilidad, Some(1.0));
        assert_eq!(fila.especificidad, Some(1.0));
    }

    #[test]
    fn calibra_inyeccion_invalida_agotada_es_no_aplicable_y_no_mide() {
        let base = veredicto_de(Dimension::Estructura, 1.0, None);
        let (_t, tarea) = tarea_prueba();
        let ev = falso(Path::new(FIXTURE), &base, |limpia, _, base| {
            if limpia {
                base.clone()
            } else {
                con_motivo(base, NO_COMPILA)
            }
        });
        let fila = calibrar_con(
            &tarea,
            Dimension::Estructura,
            2,
            42,
            Path::new(FIXTURE),
            &ev,
        )
        .expect("hay fila: queda el caso limpio");
        assert_eq!(
            (fila.n, fila.defectos, fila.limpios, fila.no_aplicable),
            (1, 0, 1, 1)
        );
        assert_eq!(fila.sensibilidad, None);
        // Tres archivos de módulo (`lib.rs` no cuenta): tres intentos inválidos. El cuarto no tiene candidato.
        assert_eq!(fila.reemplazos, 3);
    }

    /// Veredicto de una copia cuya suite pasó su plazo sin junit: sin veredicto y con el aviso de la suite.
    fn con_plazo(base: &Veredicto) -> Veredicto {
        let mut v = con_motivo(
            base,
            "suite del contrato sin veredicto: la suite pasó su plazo",
        );
        v.avisos.push(format!("contrato: {MOTIVO_SUITE_PLAZO}"));
        v
    }

    /// Mide como `calibrar_con`, pero devuelve la medida entera: su fila y sus casos no aplicables.
    fn medida_de(
        base_dir: &Path,
        base: &Veredicto,
        regla: impl Fn(bool, &BTreeMap<String, String>, &Veredicto) -> Veredicto + Sync,
        n: usize,
    ) -> Medida {
        let (_t, tarea) = tarea_prueba();
        let ev = falso(base_dir, base, regla);
        let sin_tipo = |ruta: &Path, _: TipoCaso, _: Target| ev(ruta);
        calibrar_medida(
            &tarea,
            Dimension::Estructura,
            n,
            42,
            base_dir,
            &sin_tipo,
            None,
            &Vec::new,
            &|| None,
            None,
            None,
        )
        .expect("calibra")
    }

    #[test]
    fn calibra_suite_que_pasa_su_plazo_se_reemplaza_como_inyeccion_invalida() {
        let base = veredicto_de(Dimension::Estructura, 1.0, None);
        let primera = Mutex::new(true);
        let (_t, tarea) = tarea_prueba();
        let ev = falso(Path::new(FIXTURE), &base, |limpia, _, base| {
            if limpia {
                base.clone()
            } else if std::mem::replace(&mut *primera.lock().expect("lock"), false) {
                con_plazo(base)
            } else {
                con_hallazgo_de_sonda(base, Dimension::Estructura)
            }
        });
        let fila = calibrar_con(
            &tarea,
            Dimension::Estructura,
            2,
            42,
            Path::new(FIXTURE),
            &ev,
        )
        .expect("calibra");
        assert_eq!(
            (
                fila.n,
                fila.defectos,
                fila.limpios,
                fila.no_aplicable,
                fila.reemplazos
            ),
            (2, 1, 1, 0, 1)
        );
        assert_eq!(fila.sensibilidad, Some(1.0));
    }

    #[test]
    fn calibra_suite_que_pasa_su_plazo_en_todos_los_candidatos_da_su_motivo() {
        let base = veredicto_de(Dimension::Estructura, 1.0, None);
        let medida = medida_de(
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| {
                if limpia {
                    base.clone()
                } else {
                    con_plazo(base)
                }
            },
            2,
        );
        assert_eq!(medida.no_aplicables.len(), 1);
        assert_eq!(medida.no_aplicables[0].motivo, MOTIVO_SUITE_PLAZO);
        assert_eq!(medida.fila.as_ref().expect("fila").reemplazos, 3);
    }

    #[test]
    fn calibra_limpio_que_pasa_su_plazo_queda_sin_veredicto_y_no_aborta() {
        let base = veredicto_de(Dimension::Estructura, 1.0, None);
        let (_t, tarea) = tarea_prueba();
        let ev = falso(Path::new(FIXTURE), &base, |limpia, _, base| {
            if limpia {
                con_plazo(base)
            } else {
                bajada(base)
            }
        });
        let fila = calibrar_con(
            &tarea,
            Dimension::Estructura,
            2,
            42,
            Path::new(FIXTURE),
            &ev,
        )
        .expect("la calibración sigue: el plazo de un limpio no la aborta");
        assert_eq!(fila.limpios_sin_veredicto, 1);
    }

    /// Error que devuelve el oráculo cuando vence el plazo de una suite con junit presente.
    fn plazo_vencido() -> ErrorOraculo {
        ErrorOraculo::PlazoVencido {
            segundos: 600.0,
            motor: "contenedor",
            contenedor: "x".into(),
        }
    }

    /// Mide `n` casos de `dimension` con un evaluador que puede fallar. `ev` recibe si la copia es limpia y
    /// el veredicto base. La base siempre responde bien: no pasa por `ev`.
    fn medir_con_error(
        dimension: Dimension,
        base: &Veredicto,
        n: usize,
        ev: impl Fn(bool, &Veredicto) -> Result<Veredicto, ErrorOraculo> + Sync,
    ) -> Result<Medida, ErrorOraculo> {
        let (_t, tarea) = tarea_prueba();
        let arbol_base = arbol(Path::new(FIXTURE));
        let sin_tipo = |ruta: &Path, _: TipoCaso, _: Target| {
            if ruta == Path::new(FIXTURE) {
                return Ok(base.clone());
            }
            ev(arbol(ruta) == arbol_base, base)
        };
        calibrar_medida(
            &tarea,
            dimension,
            n,
            42,
            Path::new(FIXTURE),
            &sin_tipo,
            None,
            &Vec::new,
            &|| None,
            None,
            None,
        )
    }

    #[test]
    fn calibra_defecto_con_plazo_vencido_con_junit_va_a_reemplazo() {
        let base = veredicto_de(Dimension::Estructura, 1.0, None);
        let medida = medir_con_error(Dimension::Estructura, &base, 2, |limpia, base| {
            if limpia {
                Ok(base.clone())
            } else {
                Err(plazo_vencido())
            }
        })
        .expect("la calibración sigue: el plazo de un defecto no la aborta");
        let fila = medida.fila.expect("fila");
        assert!(fila.reemplazos >= 1, "reemplazos: {}", fila.reemplazos);
    }

    #[test]
    fn calibra_limpio_con_plazo_vencido_con_junit_queda_sin_veredicto() {
        let base = veredicto_de(Dimension::Estructura, 1.0, None);
        let medida = medir_con_error(Dimension::Estructura, &base, 2, |limpia, base| {
            if limpia {
                Err(plazo_vencido())
            } else {
                Ok(bajada(base))
            }
        })
        .expect("la calibración sigue: el plazo de un limpio no la aborta");
        let fila = medida.fila.expect("fila");
        assert_eq!(fila.limpios_sin_veredicto, 1);
        let limpio = medida
            .casos
            .iter()
            .find(|c| !c.es_defecto)
            .expect("un caso limpio");
        assert!(
            limpio
                .sin_veredicto
                .as_deref()
                .is_some_and(|m| m.ends_with(MOTIVO_SUITE_PLAZO)),
            "{:?}",
            limpio.sin_veredicto
        );
    }

    #[test]
    fn calibra_limpio_con_plazo_vencido_en_diseno_queda_sin_veredicto_y_no_aborta() {
        let base = veredicto_de(Dimension::Diseno, 1.0, None);
        let medida = medir_con_error(Dimension::Diseno, &base, 2, |limpia, base| {
            if limpia {
                Err(plazo_vencido())
            } else {
                Ok(bajada(base))
            }
        })
        .expect("la calibración sigue: el plazo de un limpio no la aborta");
        let fila = medida.fila.expect("fila");
        assert_eq!(fila.limpios_sin_veredicto, 1);
        let limpio = medida
            .casos
            .iter()
            .find(|c| !c.es_defecto)
            .expect("un caso limpio");
        assert!(
            limpio
                .sin_veredicto
                .as_deref()
                .is_some_and(|m| m.ends_with(MOTIVO_SUITE_PLAZO)),
            "{:?}",
            limpio.sin_veredicto
        );
    }

    #[test]
    fn calibra_dos_limpios_de_cinco_con_plazo_vencido_no_calibra() {
        let home = tempfile::tempdir().expect("home");
        let base = veredicto_de(Dimension::Estructura, 1.0, None);
        let vencidos = std::sync::atomic::AtomicUsize::new(0);
        let medida = medir_con_error(Dimension::Estructura, &base, 10, |limpia, base| {
            let vence = limpia && vencidos.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2;
            if vence {
                Err(plazo_vencido())
            } else {
                Ok(if limpia { base.clone() } else { bajada(base) })
            }
        })
        .expect("la calibración sigue");
        let fila = medida.fila.expect("fila");
        assert_eq!((fila.limpios, fila.limpios_sin_veredicto), (5, 2));
        let calibraciones = Calibraciones {
            v: VERSION,
            filas: vec![fila.clone()],
        };
        let mut puntajes = vec![puntaje(Dimension::Estructura, 0.8)];
        calibraciones.aplicar_en(
            home.path(),
            &fila.tarea,
            fila.tarea_hash.as_deref().unwrap_or(""),
            &mut puntajes,
        );
        assert!(!puntajes[0].calibrada);
    }

    #[test]
    fn calibra_base_con_plazo_vencido_sigue_abortando() {
        let base = veredicto_de(Dimension::Estructura, 1.0, None);
        let (_t, tarea) = tarea_prueba();
        let ev = |ruta: &Path| {
            if ruta == Path::new(FIXTURE) {
                Err(plazo_vencido())
            } else {
                Ok(base.clone())
            }
        };
        let r = calibrar_con(
            &tarea,
            Dimension::Estructura,
            2,
            42,
            Path::new(FIXTURE),
            &ev,
        );
        assert!(
            matches!(&r, Err(ErrorOraculo::PlazoVencido { .. })),
            "{r:?}"
        );
    }

    #[test]
    fn calibra_plazo_de_suite_es_10_veces_la_base_con_piso_de_600() {
        assert_eq!(plazo_de_suite(Some(20)), Duration::from_secs(600));
        assert_eq!(plazo_de_suite(Some(120)), Duration::from_secs(1200));
        assert_eq!(plazo_de_suite(None), Duration::from_secs(600));
    }

    #[test]
    fn calibra_plazos_de_base_redondean_hacia_arriba_y_separan_las_suites() {
        let p = plazos_de_base(DuracionesSuites {
            contrato: Some(20.2),
            oculto: Some(120.0),
        });
        assert_eq!(
            p.contrato,
            Duration::from_secs(600),
            "20,2 s sube a 21: 210 s, piso 600"
        );
        assert_eq!(p.oculto, Duration::from_secs(1200));
    }

    const MUERTA: &str = "pub fn sin_uso(a: i32) -> bool {\n    a == 1\n}\n";
    /// La firma ocupa varias líneas: la sonda tiene que caer en el cuerpo (Tarea 66, punto 4).
    const VIVA: &str = "pub fn usada(\n    a: i32,\n) -> bool {\n    a == 2\n}\n";
    const FUERA_DE_FN: &str = "pub const EN_CONSTANTE: bool = 1 == 1;\n";

    /// Copia del fixture con los archivos `archivos` en `src/`. Cada uno tiene un `==` candidato.
    fn copia_con_sondas(archivos: &[(&str, &str)]) -> TempDir {
        let dir = copia_fixture();
        // La tarea va antes que cualquier `arbol` de la base: la base y las copias la tienen igual.
        tarea_en(dir.path(), "");
        for (ruta, texto) in archivos {
            fs::write(dir.path().join(ruta), texto).expect("escribe el archivo de prueba");
        }
        dir
    }

    /// Evaluador de sondas (Tarea 66, punto 4). Una copia con `root-sonda` cambia el veredicto solo si la
    /// sonda cae en `ejecutada`. Una inyección sin sonda detecta solo si `detecta`. Cuenta las copias con sonda.
    fn evaluador_de_sondas<'a>(
        base_dir: &'a Path,
        base: &'a Veredicto,
        ejecutada: &'a str,
        detecta: bool,
        sondas: &'a AtomicUsize,
    ) -> impl Fn(&Path, TipoCaso, Target) -> Result<Veredicto, ErrorOraculo> + Sync + 'a {
        let arbol_base = arbol(base_dir);
        move |ruta: &Path, _: TipoCaso, _: Target| {
            let copia = arbol(ruta);
            if copia == arbol_base {
                return Ok(base.clone());
            }
            let archivos_con_sonda: Vec<&String> = copia
                .iter()
                .filter(|(_, texto)| texto.contains("root-sonda"))
                .map(|(archivo, _)| archivo)
                .collect();
            if archivos_con_sonda.is_empty() {
                let detectada = detecta.then(|| con_hallazgo_de_sonda(base, Dimension::Funciona));
                return Ok(detectada.unwrap_or_else(|| base.clone()));
            }
            sondas.fetch_add(1, Ordering::SeqCst);
            let cambia = archivos_con_sonda.iter().any(|a| a.as_str() == ejecutada);
            Ok(if cambia {
                con_hallazgo_de_sonda(base, Dimension::Funciona)
            } else {
                base.clone()
            })
        }
    }

    /// Mide `n` casos de Funciona en `dir` con `ev`. La semilla fija la línea que se elige primero.
    fn medir_con_sondas(
        dir: &Path,
        n: usize,
        semilla: u64,
        ev: &(dyn Fn(&Path, TipoCaso, Target) -> Result<Veredicto, ErrorOraculo> + Sync),
    ) -> Medida {
        let tarea = tarea_en(dir, "");
        calibrar_medida_con_hilos(
            &tarea,
            Dimension::Funciona,
            n,
            semilla,
            dir,
            ev,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide")
    }

    /// El caso con defecto de una medición de Funciona.
    fn caso_con_defecto(medida: &Medida) -> &Caso {
        medida
            .casos
            .iter()
            .find(|c| c.inyeccion.is_some())
            .expect("un caso con defecto")
    }

    /// Carpeta de una tarea con `bootstrap/` y `repo-bueno` (copias del fixture). Las dos tienen una igualdad vieja
    /// en `comandos.rs`. `repo-bueno` tiene una igualdad nueva en `almacen.rs` solo si `con_cambio`.
    fn tarea_con_bootstrap(con_cambio: bool) -> (TempDir, Tarea) {
        const VIEJA: &str = "\npub fn vieja(x: u32) -> bool {\n    x == 9\n}\n";
        const NUEVA: &str = "\npub fn nueva(x: u32) -> bool {\n    x == 8\n}\n";
        fn anexar(ruta: &Path, extra: &str) {
            let mut texto = fs::read_to_string(ruta).expect("lee");
            texto.push_str(extra);
            fs::write(ruta, texto).expect("escribe");
        }
        let dir = tempfile::tempdir().expect("temporal");
        let boot = dir.path().join("bootstrap");
        let repo = dir.path().join("repo-bueno");
        for carpeta in [&boot, &repo] {
            fs::create_dir_all(carpeta).expect("carpeta");
            super::inyectar::pruebas::copiar(Path::new(FIXTURE), carpeta);
            anexar(&carpeta.join("src/comandos.rs"), VIEJA);
        }
        if con_cambio {
            anexar(&repo.join("src/almacen.rs"), NUEVA);
        }
        let tarea = tarea_en(dir.path(), "");
        (dir, tarea)
    }

    /// Mide `n` casos de Funciona de `repo` con `tarea`, con el evaluador `ev`. Hilos en 1, como `medir_con_sondas`.
    fn medir_funciona(
        tarea: &Tarea,
        repo: &Path,
        n: usize,
        semilla: u64,
        ev: &(dyn Fn(&Path, TipoCaso, Target) -> Result<Veredicto, ErrorOraculo> + Sync),
    ) -> Medida {
        calibrar_medida_con_hilos(
            tarea,
            Dimension::Funciona,
            n,
            semilla,
            repo,
            ev,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide")
    }

    /// Evaluador de copias: la base (igual al repo) da `base`; una copia cambiada da `base` con su valor en cero.
    fn evaluador_que_baja(
        repo: &Path,
        base: &Veredicto,
    ) -> impl Fn(&Path, TipoCaso, Target) -> Result<Veredicto, ErrorOraculo> + Sync {
        let arbol_base = arbol(repo);
        let base = base.clone();
        move |ruta: &Path, _: TipoCaso, _: Target| {
            if arbol(ruta) == arbol_base {
                Ok(base.clone())
            } else {
                Ok(bajada(&base))
            }
        }
    }

    /// Mide `n` casos de `dimension` en `repo` con `ev`, en un hilo. Sin muertos ni `bootstrap/`.
    fn medir_dimension(
        tarea: &Tarea,
        dimension: Dimension,
        repo: &Path,
        n: usize,
        semilla: u64,
        ev: &(dyn Fn(&Path, TipoCaso, Target) -> Result<Veredicto, ErrorOraculo> + Sync),
    ) -> Medida {
        calibrar_medida_con_hilos(
            tarea,
            dimension,
            n,
            semilla,
            repo,
            ev,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide")
    }

    /// Entrega con un solo candidato (el `USER` del Dockerfile): el primer caso con defecto lo usa y los
    /// siguientes quedan como agotados, no como copias iguales.
    #[test]
    fn un_solo_candidato_deja_los_casos_con_defecto_repetidos_como_agotados() {
        let dir = copia_fixture();
        let base = veredicto_de(Dimension::Entrega, 1.0, None);
        let tarea = tarea_en(dir.path(), "");
        let ev = evaluador_que_baja(dir.path(), &base);
        let medida = medir_dimension(&tarea, Dimension::Entrega, dir.path(), 6, 42, &ev);
        let con_defecto = medida
            .casos
            .iter()
            .filter(|c| c.inyeccion.is_some())
            .count();
        let agotados = medida
            .no_aplicables
            .iter()
            .filter(|no| no.motivo == MOTIVO_DISTINTOS_AGOTADOS)
            .count();
        assert_eq!(
            (con_defecto, agotados),
            (1, 2),
            "{:?} {:?}",
            (con_defecto, agotados),
            medida.no_aplicables
        );
    }

    /// Tres casos con defecto en Seguridad, con varias semillas: cada uno inyecta una identidad distinta.
    /// Con cuatro candidatos de secreto, dos casos pueden caer en el mismo archivo si no se excluyen.
    #[test]
    fn casos_con_defecto_inyectan_identidades_distintas() {
        let dir = copia_fixture();
        let base = veredicto_de(Dimension::Seguridad, 1.0, None);
        let tarea = tarea_en(dir.path(), "");
        let ev = evaluador_que_baja(dir.path(), &base);
        for semilla in 0..20u64 {
            let medida = medir_dimension(&tarea, Dimension::Seguridad, dir.path(), 6, semilla, &ev);
            let inyectadas: Vec<_> = medida
                .casos
                .iter()
                .filter_map(|c| c.inyeccion.as_ref())
                .map(Inyeccion::identidad)
                .collect();
            assert_eq!(inyectadas.len(), 3, "semilla {semilla}: {inyectadas:?}");
            let distintas: BTreeSet<_> = inyectadas.iter().collect();
            assert_eq!(distintas.len(), 3, "semilla {semilla}: {inyectadas:?}");
        }
    }

    /// Dos mediciones con la misma semilla inyectan lo mismo en cada caso.
    #[test]
    fn misma_semilla_inyecta_lo_mismo_en_cada_caso() {
        let dir = copia_fixture();
        let base = veredicto_de(Dimension::Seguridad, 1.0, None);
        let tarea = tarea_en(dir.path(), "");
        let ev = evaluador_que_baja(dir.path(), &base);
        let inyectados = |m: &Medida| -> Vec<(u32, Option<Inyeccion>)> {
            m.casos
                .iter()
                .map(|c| (c.indice, c.inyeccion.clone()))
                .collect()
        };
        let a = medir_dimension(&tarea, Dimension::Seguridad, dir.path(), 6, 42, &ev);
        let b = medir_dimension(&tarea, Dimension::Seguridad, dir.path(), 6, 42, &ev);
        assert_eq!(inyectados(&a), inyectados(&b));
    }

    /// Evaluador para reemplazos: el primer intento de cada copia no compila. Un caso `retrasado` espera 40 ms
    /// en ese intento, así su reemplazo llega después que el de los demás.
    fn evaluador_con_primer_intento_invalido(
        repo: &Path,
        base: &Veredicto,
        retrasado: &str,
    ) -> impl Fn(&Path, TipoCaso, Target) -> Result<Veredicto, ErrorOraculo> + Sync {
        let arbol_base = arbol(repo);
        let base = base.clone();
        let intentos = Mutex::new(BTreeMap::<PathBuf, u32>::new());
        let retrasado = retrasado.to_string();
        move |ruta: &Path, _: TipoCaso, _: Target| {
            if arbol(ruta) == arbol_base {
                return Ok(base.clone());
            }
            let intento = {
                let mut intentos = intentos.lock().expect("lock");
                let cuenta = intentos.entry(ruta.to_path_buf()).or_insert(0);
                *cuenta += 1;
                *cuenta
            };
            if intento > 1 {
                return Ok(bajada(&base));
            }
            if ruta.file_name().and_then(|f| f.to_str()) == Some(retrasado.as_str()) {
                std::thread::sleep(Duration::from_millis(40));
            }
            Ok(con_motivo(&base, NO_COMPILA))
        }
    }

    /// Mide `n` casos de `dimension` con 4 hilos y reemplazos, con `retrasado` como caso lento.
    fn medir_con_reemplazos(
        tarea: &Tarea,
        dimension: Dimension,
        repo: &Path,
        base: &Veredicto,
        n: usize,
        semilla: u64,
        retrasado: &str,
    ) -> Medida {
        let ev = evaluador_con_primer_intento_invalido(repo, base, retrasado);
        calibrar_medida_con_hilos(
            tarea,
            dimension,
            n,
            semilla,
            repo,
            &ev,
            None,
            &Vec::new,
            &|| None,
            4,
            None,
            None,
        )
        .expect("mide")
    }

    /// Con reemplazos y 4 hilos, dos corridas con la misma semilla inyectan lo mismo en cada caso. Entre corridas
    /// cambia qué caso llega tarde, así el orden de término no decide qué reserva toma cada caso.
    #[test]
    fn reemplazos_con_cuatro_hilos_dan_las_mismas_inyecciones_con_la_misma_semilla() {
        let dir = copia_fixture();
        let base = veredicto_de(Dimension::Seguridad, 1.0, None);
        let tarea = tarea_en(dir.path(), "");
        let inyectados = |m: &Medida| -> Vec<(u32, Option<Inyeccion>)> {
            m.casos
                .iter()
                .map(|c| (c.indice, c.inyeccion.clone()))
                .collect()
        };
        for semilla in 0..4u64 {
            let a = medir_con_reemplazos(
                &tarea,
                Dimension::Seguridad,
                dir.path(),
                &base,
                6,
                semilla,
                "caso-0",
            );
            let b = medir_con_reemplazos(
                &tarea,
                Dimension::Seguridad,
                dir.path(),
                &base,
                6,
                semilla,
                "caso-4",
            );
            assert_eq!(inyectados(&a), inyectados(&b), "semilla {semilla}");
        }
    }

    /// Con una principal y una reserva por caso, ningún caso comparte una inyección. Cada principal no compila,
    /// así que cada caso mide con su reserva. Completitud tiene cinco candidatos en el fixture: dos casos
    /// con defecto caben con sus reservas.
    #[test]
    fn con_una_principal_y_una_reserva_por_caso_ningun_caso_comparte_inyeccion() {
        let dir = copia_fixture();
        let base = veredicto_de(Dimension::Completitud, 1.0, None);
        let tarea = tarea_en(dir.path(), "");
        for semilla in 0..8u64 {
            let medida = medir_con_reemplazos(
                &tarea,
                Dimension::Completitud,
                dir.path(),
                &base,
                4,
                semilla,
                "caso-2",
            );
            let inyectadas: Vec<_> = medida
                .casos
                .iter()
                .filter_map(|c| c.inyeccion.as_ref())
                .map(Inyeccion::identidad)
                .collect();
            assert_eq!(inyectadas.len(), 2, "semilla {semilla}: {inyectadas:?}");
            let distintas: BTreeSet<_> = inyectadas.iter().collect();
            assert_eq!(distintas.len(), 2, "semilla {semilla}: {inyectadas:?}");
        }
    }

    /// Con una reserva sobrante, la toma el caso de menor índice por turno, sea cual sea el orden de llegada.
    /// Los casos 0, 4 y 8 tienen el mismo defecto (secreto). Cuatro candidatos: tres principales y una reserva.
    #[test]
    fn la_reserva_sobrante_va_al_caso_de_menor_indice_con_cualquier_orden() {
        let dir = copia_fixture();
        let base = veredicto_de(Dimension::Seguridad, 1.0, None);
        let tarea = tarea_en(dir.path(), "");
        for retrasado in ["caso-0", "caso-8"] {
            let medida = medir_con_reemplazos(
                &tarea,
                Dimension::Seguridad,
                dir.path(),
                &base,
                10,
                7,
                retrasado,
            );
            let medidos: Vec<u32> = medida
                .casos
                .iter()
                .filter(|c| c.inyeccion.is_some() && [0, 4, 8].contains(&c.indice))
                .map(|c| c.indice)
                .collect();
            assert_eq!(medidos, vec![0], "retrasado {retrasado}");
        }
    }

    #[test]
    fn calibra_con_bootstrap_los_defectos_de_linea_caen_en_el_cambio() {
        let (dir, tarea) = tarea_con_bootstrap(true);
        let repo = dir.path().join("repo-bueno");
        let base = veredicto_de(Dimension::Funciona, 1.0, None);
        let sondas = AtomicUsize::new(0);
        let ev = evaluador_de_sondas(&repo, &base, "", true, &sondas);
        let medida = medir_funciona(&tarea, &repo, 12, 42, &ev);
        let con_defecto: Vec<&Caso> = medida
            .casos
            .iter()
            .filter(|c| c.inyeccion.is_some())
            .collect();
        assert!(
            con_defecto.len() == 1,
            "casos con defecto: {}",
            con_defecto.len()
        );
        for caso in &con_defecto {
            let inyeccion = caso.inyeccion.as_ref().expect("con defecto");
            assert_eq!(inyeccion.archivo, "src/almacen.rs", "{inyeccion:?}");
            assert!(inyeccion.en_cambio, "{inyeccion:?}");
            assert!(CasoGuardado::de(caso).en_cambio);
        }
        assert!(
            medida
                .casos
                .iter()
                .filter(|c| c.inyeccion.is_none())
                .all(|c| !CasoGuardado::de(c).en_cambio),
            "los limpios no marcan en_cambio"
        );
    }

    #[test]
    fn calibra_con_bootstrap_sin_igualdad_en_el_cambio_dice_que_ningun_lugar_admite_el_defecto() {
        let (dir, tarea) = tarea_con_bootstrap(false);
        let repo = dir.path().join("repo-bueno");
        let base = veredicto_de(Dimension::Funciona, 1.0, None);
        let sondas = AtomicUsize::new(0);
        let ev = evaluador_de_sondas(&repo, &base, "", true, &sondas);
        let medida = medir_funciona(&tarea, &repo, 4, 42, &ev);
        assert!(
            medida.casos.iter().all(|c| c.inyeccion.is_none()),
            "sin cambio con igualdad no hay caso con defecto"
        );
        assert!(!medida.no_aplicables.is_empty(), "hay casos no aplicables");
        for no in &medida.no_aplicables {
            assert_eq!(
                no.motivo, "ningún lugar del cambio admite este defecto",
                "{no:?}"
            );
        }
    }

    #[test]
    fn motivo_de_defecto_de_linea_sin_candidato_dentro_del_cambio_lo_dice() {
        assert_eq!(
            motivo_sin_inyeccion(Defecto::ComportamientoRoto, false, true),
            "ningún lugar del cambio admite este defecto"
        );
        assert_eq!(
            motivo_sin_inyeccion(Defecto::CuerpoVaciado, false, true),
            "ningún lugar del cambio admite este defecto"
        );
        assert_eq!(
            motivo_sin_inyeccion(Defecto::ModuloBorrado, false, true),
            MOTIVO_MODULO_CON_INICIAL
        );
        assert_eq!(
            motivo_sin_inyeccion(Defecto::ComportamientoRoto, false, false),
            MOTIVO_SIN_CANDIDATO
        );
    }

    #[test]
    fn motivo_de_lastre_con_rangos_sin_lugar_lo_dice() {
        assert_eq!(
            motivo_sin_inyeccion(Defecto::LastreDeMemoria, false, true),
            MOTIVO_LASTRE_SIN_LUGAR
        );
        assert_eq!(
            motivo_sin_inyeccion(Defecto::LastreDeMemoria, false, false),
            MOTIVO_SIN_CANDIDATO
        );
    }

    #[test]
    fn motivo_de_lastre_sin_lugar_nombra_la_sonda_y_no_habla_de_funcion_vieja() {
        assert!(
            !MOTIVO_LASTRE_SIN_LUGAR.contains("vieja"),
            "{MOTIVO_LASTRE_SIN_LUGAR}"
        );
        assert!(
            MOTIVO_LASTRE_SIN_LUGAR.contains("sonda"),
            "{MOTIVO_LASTRE_SIN_LUGAR}"
        );
    }

    #[test]
    fn caso_guardado_de_antes_de_en_cambio_se_lee_con_false() {
        let viejo = r#"{"caso":0,"es_defecto":true,"detectado":false,"defecto":"comportamiento_roto","linea":5}"#;
        let caso: CasoGuardado = serde_json::from_str(viejo).expect("renglón sin en_cambio");
        assert!(!caso.en_cambio);
    }

    /// El operador cambiado llega al renglón guardado y hace ida y vuelta. Un renglón viejo lo lee como `None`.
    #[test]
    fn caso_guardado_lleva_el_operador_y_los_viejos_quedan_en_none() {
        let mut inyeccion = inyeccion_modulo();
        inyeccion.operador = Some("> -> >=".to_string());
        let caso = Caso::nuevo(
            0,
            Some(inyeccion),
            veredicto_de(Dimension::Seguridad, 0.9, None),
        );
        let guardado = CasoGuardado::de(&caso);
        assert_eq!(guardado.operador.as_deref(), Some("> -> >="));
        let texto = serde_json::to_string(&guardado).expect("serializa");
        let ida: CasoGuardado = serde_json::from_str(&texto).expect("lee");
        assert_eq!(ida.operador.as_deref(), Some("> -> >="));
        let viejo: CasoGuardado =
            serde_json::from_str(r#"{"caso":0,"es_defecto":true,"detectado":false}"#).expect("lee");
        assert_eq!(viejo.operador, None);
    }

    #[test]
    fn sonda_linea_no_ejecutada_se_reemplaza_y_mide_la_siguiente() {
        let dir = copia_con_sondas(&[("src/muerta.rs", MUERTA), ("src/viva.rs", VIVA)]);
        let base = veredicto_de(Dimension::Funciona, 1.0, None);
        let sondas = AtomicUsize::new(0);
        let ev = evaluador_de_sondas(dir.path(), &base, "src/viva.rs", false, &sondas);
        // Con la semilla 2 la primera elección es muerta.rs: se descarta una vez y se mide viva.rs.
        let medida = medir_con_sondas(dir.path(), 2, 2, &ev);
        let fila = medida.fila.as_ref().expect("fila");
        assert!(
            fila.reemplazos >= 1,
            "la línea de muerta.rs se descarta: {}",
            fila.reemplazos
        );
        let defecto = caso_con_defecto(&medida);
        assert_eq!(
            defecto.inyeccion.as_ref().map(|i| i.archivo.as_str()),
            Some("src/viva.rs"),
            "el caso mide la línea que sí ejecuta la suite"
        );
        assert!(!defecto.detectado);
    }

    #[test]
    fn sonda_linea_ejecutada_que_no_cambia_nada_es_falso_negativo_medido() {
        let dir = copia_con_sondas(&[("src/viva.rs", VIVA)]);
        let base = veredicto_de(Dimension::Funciona, 1.0, None);
        let sondas = AtomicUsize::new(0);
        let ev = evaluador_de_sondas(dir.path(), &base, "src/viva.rs", false, &sondas);
        let medida = medir_con_sondas(dir.path(), 2, 42, &ev);
        assert_eq!(sondas.load(Ordering::SeqCst), 1, "la sonda corre una vez");
        let defecto = caso_con_defecto(&medida);
        assert!(
            !defecto.detectado,
            "la inyección no detecta y la sonda sí cambia: medido"
        );
        assert_eq!(medida.fila.as_ref().expect("fila").reemplazos, 0);
    }

    #[test]
    fn sonda_caso_detectado_no_corre_la_sonda() {
        let dir = copia_con_sondas(&[("src/viva.rs", VIVA)]);
        let base = veredicto_de(Dimension::Funciona, 1.0, None);
        let sondas = AtomicUsize::new(0);
        let ev = evaluador_de_sondas(dir.path(), &base, "src/viva.rs", true, &sondas);
        let medida = medir_con_sondas(dir.path(), 2, 42, &ev);
        assert_eq!(
            sondas.load(Ordering::SeqCst),
            0,
            "un caso detectado no corre la sonda"
        );
        assert!(caso_con_defecto(&medida).detectado);
    }

    #[test]
    fn sonda_sin_fn_que_contenga_la_linea_mide_sin_sonda() {
        let dir = copia_con_sondas(&[("src/fuera.rs", FUERA_DE_FN)]);
        let base = veredicto_de(Dimension::Funciona, 1.0, None);
        let sondas = AtomicUsize::new(0);
        let ev = evaluador_de_sondas(dir.path(), &base, "src/fuera.rs", false, &sondas);
        let medida = medir_con_sondas(dir.path(), 2, 42, &ev);
        assert_eq!(
            sondas.load(Ordering::SeqCst),
            0,
            "sin fn no hay sonda: se mide igual"
        );
        let defecto = caso_con_defecto(&medida);
        assert_eq!(
            defecto.inyeccion.as_ref().map(|i| i.archivo.as_str()),
            Some("src/fuera.rs")
        );
        assert!(!defecto.detectado);
    }

    #[test]
    fn sonda_sin_candidatos_ejecutados_es_no_aplicable_con_motivo_de_sonda() {
        let dir = copia_con_sondas(&[("src/muerta.rs", MUERTA)]);
        let base = veredicto_de(Dimension::Funciona, 1.0, None);
        let sondas = AtomicUsize::new(0);
        let ev = evaluador_de_sondas(dir.path(), &base, "src/viva.rs", false, &sondas);
        let medida = medir_con_sondas(dir.path(), 2, 42, &ev);
        let fila = medida
            .fila
            .as_ref()
            .expect("hay fila: queda el caso limpio");
        assert_eq!(fila.no_aplicable, 1);
        assert_eq!(fila.reemplazos, 1);
        assert_eq!(sondas.load(Ordering::SeqCst), 1);
        assert_eq!(medida.no_aplicables.len(), 1);
        assert_eq!(medida.no_aplicables[0].motivo, MOTIVO_DISTINTOS_AGOTADOS);
    }

    /// Mide `n` casos de `dimension` con el evaluador falso `regla` (la base es `base_dir`, como en `falso`).
    /// Un hilo: los casos salen en orden de índice.
    fn medir(
        tarea: &Tarea,
        dimension: Dimension,
        base_dir: &Path,
        base: &Veredicto,
        regla: impl Fn(bool, &BTreeMap<String, String>, &Veredicto) -> Veredicto + Sync,
        n: usize,
    ) -> Medida {
        let ev = falso(base_dir, base, regla);
        let evaluador = |ruta: &Path, _: TipoCaso, _: Target| ev(ruta);
        calibrar_medida_con_hilos(
            tarea,
            dimension,
            n,
            42,
            base_dir,
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide")
    }

    #[test]
    fn calibra_caso_limpio_detectado_guarda_motivo_y_niveles() {
        let (_t, tarea) = tarea_prueba();
        let base = veredicto_base();
        // Las copias limpias ganan un hallazgo con id nuevo: el limpio cuenta como detectado por ese motivo.
        let medida = medir(
            &tarea,
            Dimension::Seguridad,
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| {
                let mut v = base.clone();
                if limpia {
                    v.hallazgos.push(hallazgo("nuevo"));
                }
                v
            },
            2,
        );
        let guardados: Vec<CasoGuardado> = medida.casos.iter().map(CasoGuardado::de).collect();
        let limpio = guardados.iter().find(|c| !c.es_defecto).expect("un limpio");
        assert!(limpio.detectado);
        assert_eq!(limpio.motivo.as_deref(), Some("hallazgo_nuevo:x"));
        let niveles = BTreeMap::from([
            ("seguridad.panico_en_entrada".to_string(), 3u8),
            ("seguridad.secretos".to_string(), 3u8),
        ]);
        assert_eq!(limpio.niveles_base, niveles);
        assert_eq!(limpio.niveles, niveles);
    }

    #[test]
    fn calibra_defecto_detectado_por_item_guarda_el_item_que_bajo() {
        let (_t, tarea) = tarea_prueba();
        let base = veredicto_base();
        // Solo el secreto baja su ítem: el valor de la dimensión no cambia.
        let medida = medir(
            &tarea,
            Dimension::Seguridad,
            Path::new(FIXTURE),
            &base,
            |_, copia, base| {
                let mut v = base.clone();
                if copia.values().any(|t| t.contains("AKIA")) {
                    for item in &mut v.puntajes[0].items {
                        if item.item == "seguridad.secretos" {
                            item.nivel = 0;
                        }
                    }
                }
                v
            },
            20,
        );
        let guardados: Vec<CasoGuardado> = medida.casos.iter().map(CasoGuardado::de).collect();
        let secretos: Vec<&CasoGuardado> = guardados
            .iter()
            .filter(|c| c.es_defecto && c.item.as_deref() == Some("seguridad.secretos"))
            .collect();
        assert!(!secretos.is_empty(), "hay defectos de secretos");
        for caso in &secretos {
            assert_eq!(
                caso.motivo.as_deref(),
                Some("item_bajo:seguridad.secretos"),
                "caso {}",
                caso.caso
            );
            assert_eq!(caso.niveles["seguridad.secretos"], 0);
            assert_eq!(caso.niveles_base["seguridad.secretos"], 3);
        }
        let panicos: Vec<&CasoGuardado> = guardados
            .iter()
            .filter(|c| c.es_defecto && c.item.as_deref() == Some("seguridad.panico_en_entrada"))
            .collect();
        assert!(!panicos.is_empty(), "hay defectos de pánico");
        for caso in &panicos {
            assert_eq!(caso.motivo, None, "caso {}: no bajó nada", caso.caso);
            assert!(!caso.detectado);
        }
    }

    /// Hallazgo de `dimension` que emite el juez, con `id`, en `archivo:linea`.
    fn hallazgo_del_juez(dimension: Dimension, id: &str, archivo: &str, linea: u32) -> Hallazgo {
        Hallazgo {
            dimension,
            severidad: 2,
            archivo: archivo.into(),
            linea,
            cita: "x".into(),
            detalle: String::new(),
            fuente: Fuente::Juez {
                modelo: "deepseek-reasoner".into(),
            },
            id: id.into(),
            impacto: vec![],
            previo: false,
        }
    }

    #[test]
    fn calibra_seguridad_item_que_baja_uno_sigue_detectando() {
        // Guarda: Seguridad no entra en la regla con juez. Un ítem de la sonda que baja 1 nivel detecta.
        let (_t, tarea) = tarea_prueba();
        let base = veredicto_base();
        let medida = medir(
            &tarea,
            Dimension::Seguridad,
            Path::new(FIXTURE),
            &base,
            |_, copia, base| {
                let mut v = base.clone();
                if copia.values().any(|t| t.contains("AKIA")) {
                    for item in &mut v.puntajes[0].items {
                        if item.item == "seguridad.secretos" {
                            item.nivel = 2;
                        }
                    }
                }
                v
            },
            20,
        );
        let guardados: Vec<CasoGuardado> = medida.casos.iter().map(CasoGuardado::de).collect();
        let secretos: Vec<&CasoGuardado> = guardados
            .iter()
            .filter(|c| c.es_defecto && c.item.as_deref() == Some("seguridad.secretos"))
            .collect();
        assert!(!secretos.is_empty(), "hay defectos de secretos");
        for caso in &secretos {
            assert!(caso.detectado, "caso {}: bajó 1 nivel", caso.caso);
            assert_eq!(
                caso.motivo.as_deref(),
                Some("item_bajo:seguridad.secretos"),
                "caso {}",
                caso.caso
            );
        }
    }

    #[test]
    fn calibra_arquitectura_hallazgo_del_juez_nuevo_en_un_limpio_no_detecta() {
        // Punto 2: un hallazgo del juez con id nuevo, en un caso limpio, ya no detecta en Arquitectura.
        let (_t, tarea) = tarea_prueba();
        let base = veredicto_de(Dimension::Arquitectura, 1.0, None);
        let medida = medir(
            &tarea,
            Dimension::Arquitectura,
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| {
                let mut v = base.clone();
                if limpia {
                    v.hallazgos.push(hallazgo_del_juez(
                        Dimension::Arquitectura,
                        "nuevo",
                        "src/lib.rs",
                        1,
                    ));
                }
                v
            },
            4,
        );
        let limpios: Vec<CasoGuardado> = medida
            .casos
            .iter()
            .filter(|c| !c.es_defecto)
            .map(CasoGuardado::de)
            .collect();
        assert!(!limpios.is_empty(), "hay casos limpios");
        for caso in &limpios {
            assert!(!caso.detectado, "caso {}: no detecta", caso.caso);
            assert_eq!(caso.motivo, None, "caso {}", caso.caso);
        }
    }

    const ITEM_ARQUITECTURA: &str = "arquitectura.dependencias";

    /// Arquitectura sana con su ítem del juez en `nivel`.
    fn arquitectura_con_item(nivel: u8) -> Veredicto {
        Veredicto {
            puntajes: vec![Puntaje {
                items: vec![NivelItem {
                    item: ITEM_ARQUITECTURA.into(),
                    nivel,
                    evidencia: vec![],
                    fuente: Fuente::Juez {
                        modelo: "deepseek-reasoner".into(),
                    },
                }],
                ..puntaje(Dimension::Arquitectura, 1.0)
            }],
            ..Veredicto::default()
        }
    }

    /// Archivo y línea 1-based del `use` que `CicloEntreCapas` agrega en la copia: la línea que termina en `as _;`.
    fn lugar_del_use(copia: &BTreeMap<String, String>) -> Option<(String, u32)> {
        copia.iter().find_map(|(archivo, texto)| {
            texto
                .lines()
                .position(|l| l.ends_with("as _;"))
                .map(|i| (archivo.clone(), i as u32 + 1))
        })
    }

    /// Mide Arquitectura con `n` casos y un evaluador que recuerda el `use` del último defecto. Cada copia limpia
    /// recibe `de_limpia(lugar, base)` con ese lugar. Un hilo: el defecto `i-1` se mide antes que el limpio `i`.
    fn medir_arquitectura(
        base: &Veredicto,
        de_limpia: impl Fn(&(String, u32), &Veredicto) -> Veredicto + Sync,
        n: usize,
    ) -> Medida {
        let (_t, tarea) = tarea_prueba();
        let ultimo: Mutex<Option<(String, u32)>> = Mutex::new(None);
        medir(
            &tarea,
            Dimension::Arquitectura,
            Path::new(FIXTURE),
            base,
            |limpia, copia, base| {
                if !limpia {
                    if let Some(lugar) = lugar_del_use(copia) {
                        *ultimo.lock().expect("lock") = Some(lugar);
                    }
                    return base.clone();
                }
                let previo = ultimo.lock().expect("lock").clone();
                match previo {
                    Some(lugar) => de_limpia(&lugar, base),
                    None => base.clone(),
                }
            },
            n,
        )
    }

    fn limpios_guardados(medida: &Medida) -> Vec<CasoGuardado> {
        medida
            .casos
            .iter()
            .filter(|c| !c.es_defecto)
            .map(CasoGuardado::de)
            .collect()
    }

    #[test]
    fn calibra_arquitectura_limpio_cita_del_juez_en_el_defecto_anterior_cuenta_falsa_alarma() {
        // Punto 3: el juez cita el `use` del defecto anterior en el limpio. Ese limpio cuenta como detectado.
        let medida = medir_arquitectura(
            &arquitectura_con_item(3),
            |(archivo, linea), base| {
                let mut v = base.clone();
                v.hallazgos.push(hallazgo_del_juez(
                    Dimension::Arquitectura,
                    "cita",
                    archivo,
                    *linea,
                ));
                v
            },
            4,
        );
        let limpios = limpios_guardados(&medida);
        assert!(!limpios.is_empty(), "hay casos limpios");
        for caso in &limpios {
            assert!(
                caso.detectado,
                "caso {}: el juez cita el defecto",
                caso.caso
            );
            assert_eq!(
                caso.motivo.as_deref(),
                Some("cita_juez"),
                "caso {}",
                caso.caso
            );
        }
    }

    #[test]
    fn calibra_arquitectura_limpio_cita_del_juez_en_otro_archivo_no_detecta() {
        // Punto 3: la misma cita, en otro archivo que el defecto anterior, no cuenta.
        let medida = medir_arquitectura(
            &arquitectura_con_item(3),
            |_, base| {
                let mut v = base.clone();
                v.hallazgos.push(hallazgo_del_juez(
                    Dimension::Arquitectura,
                    "cita",
                    "src/fuera.rs",
                    1,
                ));
                v
            },
            4,
        );
        let limpios = limpios_guardados(&medida);
        assert!(!limpios.is_empty(), "hay casos limpios");
        for caso in &limpios {
            assert!(!caso.detectado, "caso {}: otro archivo", caso.caso);
            assert_eq!(caso.motivo, None, "caso {}", caso.caso);
        }
    }

    #[test]
    fn calibra_arquitectura_limpio_con_item_del_defecto_que_baja_dos_detecta() {
        // Punto 3: el ítem del defecto anterior baja 2 niveles en el limpio: detecta.
        // Arquitectura rota dos defectos (Tarea 129): base y limpio traen el ítem de cada uno.
        let con_los_dos = |nivel: u8| {
            let mut v = arquitectura_con_item(nivel);
            let mut otro = v.puntajes[0].items[0].clone();
            otro.item = "arquitectura.adecuacion".into();
            v.puntajes[0].items.push(otro);
            v
        };
        let medida = medir_arquitectura(&con_los_dos(3), |_, _| con_los_dos(1), 4);
        let limpios = limpios_guardados(&medida);
        assert!(!limpios.is_empty(), "hay casos limpios");
        for caso in &limpios {
            assert!(caso.detectado, "caso {}: bajó 2 niveles", caso.caso);
            assert!(
                caso.motivo
                    .as_deref()
                    .is_some_and(|m| m.starts_with("item_baja_2:arquitectura.")),
                "caso {}: {:?}",
                caso.caso,
                caso.motivo
            );
        }
    }

    #[test]
    fn calibra_arquitectura_limpio_con_item_del_defecto_que_baja_uno_no_detecta() {
        // Punto 3: una baja de 1 nivel del ítem del defecto anterior no cuenta.
        let medida = medir_arquitectura(
            &arquitectura_con_item(3),
            |_, _| arquitectura_con_item(2),
            4,
        );
        let limpios = limpios_guardados(&medida);
        assert!(!limpios.is_empty(), "hay casos limpios");
        for caso in &limpios {
            assert!(!caso.detectado, "caso {}: bajó 1 nivel", caso.caso);
            assert_eq!(caso.motivo, None, "caso {}", caso.caso);
        }
    }

    #[test]
    fn detecta_item_con_juez_cuenta_solo_la_baja_de_dos_niveles() {
        // Punto 7: en Arquitectura, una baja de 1 nivel no cuenta. Una baja de 2 sí. Sin baja, no.
        let base = arquitectura_con_item(3);
        let item_de = |veredicto: Veredicto| -> Option<bool> {
            let mut casos = vec![Caso::nuevo(1, None, veredicto)];
            finalizar_casos(
                &base,
                Dimension::Arquitectura,
                &inyectar::de_dimension(Dimension::Arquitectura),
                &[ITEM_ARQUITECTURA],
                &[],
                &mut casos,
            );
            casos[0].detecta_en(ITEM_ARQUITECTURA)
        };
        assert_eq!(item_de(arquitectura_con_item(2)), Some(false), "baja 1");
        assert_eq!(item_de(arquitectura_con_item(1)), Some(true), "baja 2");
        assert_eq!(item_de(arquitectura_con_item(3)), Some(false), "sin baja");
    }

    #[test]
    fn detecta_item_con_juez_limpio_sin_nivel_del_item_no_es_falsa_alarma() {
        // Punto 7: un limpio sin nivel del ítem en Arquitectura no cuenta como falsa alarma.
        let base = arquitectura_con_item(3);
        let sin_item = Veredicto {
            puntajes: vec![puntaje(Dimension::Arquitectura, 1.0)],
            ..Veredicto::default()
        };
        let mut casos = vec![Caso::nuevo(1, None, sin_item)];
        finalizar_casos(
            &base,
            Dimension::Arquitectura,
            &inyectar::de_dimension(Dimension::Arquitectura),
            &[ITEM_ARQUITECTURA],
            &[],
            &mut casos,
        );
        assert_eq!(casos[0].detecta_en(ITEM_ARQUITECTURA), Some(false));
    }

    #[test]
    fn detecta_item_sin_juez_baja_de_un_nivel_sigue_contando() {
        // Control: Seguridad no usa la regla con juez. Una baja de 1 nivel cuenta.
        let base = veredicto_base();
        let mut baja = base.clone();
        baja.puntajes[0].items[0].nivel = 2;
        let mut casos = vec![Caso::nuevo(1, None, baja)];
        finalizar_casos(
            &base,
            Dimension::Seguridad,
            &inyectar::de_dimension(Dimension::Seguridad),
            &["seguridad.secretos"],
            &[],
            &mut casos,
        );
        assert_eq!(casos[0].detecta_en("seguridad.secretos"), Some(true));
    }

    /// Caso con defecto en `item`. Sin inyección: solo sirve a `finalizar_casos` y a `fila_de`.
    fn caso_defecto_en(item: &'static str, veredicto: Veredicto) -> Caso {
        Caso {
            es_defecto: true,
            item_defecto: Some(item),
            ..Caso::nuevo(1, None, veredicto)
        }
    }

    #[test]
    fn piso_defecto_en_diseno_con_nivel_base_0_guarda_true() {
        // Diseño usa juez: el ítem en 0 no puede bajar 2 niveles. Está en piso.
        let base = diseno_con(&[(ITEM_MODULARIDAD, 0), (ITEM_ROBUSTEZ, 3)]);
        let mut casos = vec![caso_defecto_en(ITEM_MODULARIDAD, base.clone())];
        finalizar_casos(
            &base,
            Dimension::Diseno,
            &inyectar::de_dimension(Dimension::Diseno),
            &[ITEM_MODULARIDAD, ITEM_ROBUSTEZ],
            &[],
            &mut casos,
        );
        assert!(CasoGuardado::de(&casos[0]).piso);
    }

    #[test]
    fn piso_defecto_en_diseno_con_nivel_base_3_guarda_false() {
        // Con nivel 3, un defecto puede bajarlo 2 niveles. No está en piso.
        let base = diseno_con(&[(ITEM_MODULARIDAD, 3), (ITEM_ROBUSTEZ, 3)]);
        let mut casos = vec![caso_defecto_en(ITEM_MODULARIDAD, base.clone())];
        finalizar_casos(
            &base,
            Dimension::Diseno,
            &inyectar::de_dimension(Dimension::Diseno),
            &[ITEM_MODULARIDAD, ITEM_ROBUSTEZ],
            &[],
            &mut casos,
        );
        assert!(!CasoGuardado::de(&casos[0]).piso);
    }

    #[test]
    fn piso_sin_juez_usa_la_baja_de_un_nivel() {
        // Seguridad no usa juez: la baja es de 1 nivel. Con nivel base 0 está en piso; con nivel base 1, no.
        let piso_de_base = |nivel: u8| -> bool {
            let mut base = veredicto_base();
            base.puntajes[0].items[0].nivel = nivel;
            let mut casos = vec![caso_defecto_en("seguridad.secretos", base.clone())];
            finalizar_casos(
                &base,
                Dimension::Seguridad,
                &inyectar::de_dimension(Dimension::Seguridad),
                &["seguridad.secretos"],
                &[],
                &mut casos,
            );
            CasoGuardado::de(&casos[0]).piso
        };
        assert!(piso_de_base(0), "nivel base 0");
        assert!(!piso_de_base(1), "nivel base 1");
    }

    #[test]
    fn piso_sin_nivel_base_del_item_guarda_false() {
        // El ítem del defecto no está en la base: su nivel base no se conoce.
        let base = veredicto_base();
        let mut casos = vec![caso_defecto_en("seguridad.inexistente", base.clone())];
        finalizar_casos(
            &base,
            Dimension::Seguridad,
            &inyectar::de_dimension(Dimension::Seguridad),
            &["seguridad.inexistente"],
            &[],
            &mut casos,
        );
        assert!(!CasoGuardado::de(&casos[0]).piso);
    }

    /// Niveles de base por ítem, para probar la rotación sin armar un veredicto entero.
    fn niveles(pares: &[(&str, u8)]) -> BTreeMap<String, u8> {
        pares
            .iter()
            .map(|(item, nivel)| ((*item).to_string(), *nivel))
            .collect()
    }

    /// Defectos que elige `defecto_de` para los casos con defecto 0, 2, 4 y 6.
    fn elegidos_en_pares(rotacion: &[Defecto]) -> Vec<Defecto> {
        (0..8).step_by(2).map(|i| defecto_de(rotacion, i)).collect()
    }

    #[test]
    fn rotacion_prefiere_el_defecto_cuyo_item_puede_bajar() {
        // Seguridad tiene dos defectos. Secretos está en piso (nivel 0); panico puede bajar (nivel 3).
        let defectos = inyectar::de_dimension(Dimension::Seguridad);
        assert_eq!(
            defectos,
            vec![Defecto::SecretoEnCodigo, Defecto::PanicoEnEntrada]
        );
        let base = niveles(&[
            ("seguridad.secretos", 0),
            ("seguridad.panico_en_entrada", 3),
        ]);
        let rotacion = defectos_a_rotar(&defectos, &base, Dimension::Seguridad);
        assert_eq!(
            elegidos_en_pares(&rotacion),
            vec![Defecto::PanicoEnEntrada; 4]
        );
    }

    #[test]
    fn rotacion_con_los_dos_items_en_piso_alterna_los_dos() {
        // Guarda: si ninguno puede bajar, la rotación usa todos, como hoy.
        let defectos = inyectar::de_dimension(Dimension::Seguridad);
        let base = niveles(&[
            ("seguridad.secretos", 0),
            ("seguridad.panico_en_entrada", 0),
        ]);
        let rotacion = defectos_a_rotar(&defectos, &base, Dimension::Seguridad);
        assert_eq!(
            elegidos_en_pares(&rotacion),
            vec![
                Defecto::SecretoEnCodigo,
                Defecto::PanicoEnEntrada,
                Defecto::SecretoEnCodigo,
                Defecto::PanicoEnEntrada,
            ]
        );
    }

    #[test]
    fn rotacion_con_un_solo_defecto_es_ese_defecto() {
        // Guarda: con un defecto, da igual que pueda bajar o no. La rotación es ese defecto.
        for nivel in [0, 3] {
            let base = niveles(&[("seguridad.secretos", nivel)]);
            let rotacion =
                defectos_a_rotar(&[Defecto::SecretoEnCodigo], &base, Dimension::Seguridad);
            assert_eq!(
                elegidos_en_pares(&rotacion),
                vec![Defecto::SecretoEnCodigo; 4],
                "nivel {nivel}"
            );
        }
    }

    #[test]
    fn rotacion_defecto_sin_nivel_base_cuenta_como_apto() {
        // Secretos no tiene nivel en la base: no está en piso, así que puede bajar. Panico sí está en piso.
        let defectos = inyectar::de_dimension(Dimension::Seguridad);
        let base = niveles(&[("seguridad.panico_en_entrada", 0)]);
        let rotacion = defectos_a_rotar(&defectos, &base, Dimension::Seguridad);
        assert_eq!(
            elegidos_en_pares(&rotacion),
            vec![Defecto::SecretoEnCodigo; 4]
        );
    }

    #[test]
    fn limpio_toma_el_item_del_defecto_que_le_toca_segun_la_rotacion() {
        // El limpio 1 mide el defecto del caso 0. Con la rotación [panico, secretos], ese defecto es panico.
        let casos = [Caso::nuevo(1, None, Veredicto::default())];
        let rotacion = [Defecto::PanicoEnEntrada, Defecto::SecretoEnCodigo];
        let contexto = item_y_lugar_de(&rotacion, &casos);
        assert_eq!(contexto[0].0, Some("seguridad.panico_en_entrada"));
    }

    #[test]
    fn omitidos_lista_el_item_estable_que_el_juez_dejo_sin_nivel() {
        // El juez no dio nivel a `secretos` en el caso 1. En el caso 2 sí lo dio: no hay omisión.
        let base = veredicto_base();
        let mut sin_secretos = base.clone();
        sin_secretos.puntajes[0]
            .items
            .retain(|i| i.item != "seguridad.secretos");
        let mut casos = vec![
            Caso::nuevo(1, None, sin_secretos),
            Caso::nuevo(2, None, base.clone()),
        ];
        finalizar_casos(
            &base,
            Dimension::Seguridad,
            &inyectar::de_dimension(Dimension::Seguridad),
            &["seguridad.secretos", "seguridad.panico_en_entrada"],
            &[],
            &mut casos,
        );
        assert_eq!(
            CasoGuardado::de(&casos[0]).omitidos,
            vec!["seguridad.secretos".to_string()]
        );
        assert!(CasoGuardado::de(&casos[1]).omitidos.is_empty());
    }

    #[test]
    fn fila_cuenta_defectos_en_piso_y_omisiones_y_el_texto_los_muestra() {
        let (_t, tarea) = tarea_prueba();
        let mut en_piso = Caso::nuevo(1, None, Veredicto::default());
        en_piso.es_defecto = true;
        en_piso.piso = true;
        en_piso.omitidos = vec!["a".into(), "b".into()];
        let mut fuera_de_piso = Caso::nuevo(2, None, Veredicto::default());
        fuera_de_piso.es_defecto = true;
        let mut limpio = Caso::nuevo(3, None, Veredicto::default());
        limpio.omitidos = vec!["a".into()];
        let fila = fila_de(
            &tarea,
            Dimension::Seguridad,
            1,
            &[en_piso, fuera_de_piso, limpio],
            &[],
            0,
            false,
        );
        assert_eq!((fila.defectos_en_piso, fila.omisiones), (1, 3));
        let texto = texto_piso(&fila);
        assert!(texto.contains("defectos en piso 1"), "texto: {texto}");
        assert!(texto.contains("omisiones 3"), "texto: {texto}");
    }

    #[test]
    fn piso_no_cambia_la_sensibilidad_de_un_defecto_detectado_por_cita() {
        // Guarda: un defecto en piso que el juez cita cuenta como detectado. La sensibilidad no cambia.
        let (_t, tarea) = tarea_prueba();
        let mut defecto = Caso::nuevo(1, None, Veredicto::default());
        defecto.es_defecto = true;
        defecto.piso = true;
        defecto.detectado = true;
        defecto.motivo = Some("cita_juez".into());
        let limpio = Caso::nuevo(2, None, Veredicto::default());
        let fila = fila_de(
            &tarea,
            Dimension::Seguridad,
            1,
            &[defecto, limpio],
            &[],
            0,
            false,
        );
        assert_eq!(fila.sensibilidad, Some(1.0));
        assert_eq!(fila.especificidad, Some(1.0));
    }

    #[test]
    fn caso_viejo_sin_piso_ni_omitidos_se_lee_con_cero() {
        // Guarda: un renglón sin los campos nuevos se lee con piso false y omitidos vacío.
        let base = diseno_con(&[(ITEM_MODULARIDAD, 0), (ITEM_ROBUSTEZ, 3)]);
        let mut casos = vec![caso_defecto_en(ITEM_MODULARIDAD, base.clone())];
        finalizar_casos(
            &base,
            Dimension::Diseno,
            &inyectar::de_dimension(Dimension::Diseno),
            &[ITEM_MODULARIDAD, ITEM_ROBUSTEZ],
            &[],
            &mut casos,
        );
        let guardado = CasoGuardado::de(&casos[0]);
        assert!(guardado.piso, "antes de quitar el campo, piso es true");
        let mut vieja = serde_json::to_value(&guardado).expect("serializa");
        let objeto = vieja.as_object_mut().expect("objeto");
        objeto.remove("piso");
        objeto.remove("omitidos");
        let leido: CasoGuardado = serde_json::from_value(vieja).expect("un JSON viejo parsea");
        assert!(!leido.piso);
        assert!(leido.omitidos.is_empty());
    }

    #[test]
    fn fila_vieja_sin_conteos_de_piso_se_lee_con_cero() {
        let fila = fila("memora", Dimension::Seguridad, 1.0, Some(0.95));
        let mut vieja = serde_json::to_value(&fila).expect("serializa");
        let objeto = vieja.as_object_mut().expect("objeto");
        objeto.remove("defectos_en_piso");
        objeto.remove("omisiones");
        let leida: Fila = serde_json::from_value(vieja).expect("un JSON viejo parsea");
        assert_eq!((leida.defectos_en_piso, leida.omisiones), (0, 0));
    }

    /// Caso con defecto de `inyeccion`. `detectado` dice si la dimensión lo cazó.
    fn caso_defecto_identidad(indice: u32, inyeccion: Inyeccion, detectado: bool) -> Caso {
        let mut caso = Caso::nuevo(indice, Some(inyeccion), Veredicto::default());
        caso.detectado = detectado;
        caso
    }

    #[test]
    fn fila_nueva_cuenta_inyecciones_distintas_igual_a_sus_defectos() {
        let base = veredicto_base();
        let fila = calibrar(
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| if limpia { base.clone() } else { hundido(base) },
            20,
        );
        assert!(fila.defectos > 0, "hay defectos medidos");
        assert_eq!(fila.inyecciones_distintas, Some(fila.defectos));
    }

    #[test]
    fn identidad_repetida_cuenta_una_vez_en_sensibilidad_y_en_distintas() {
        let (_t, tarea) = tarea_prueba();
        let x = inyeccion_modulo();
        let mut y = inyeccion_modulo();
        y.archivo = "src/otro.rs".into();
        // Dos casos con la identidad de `x`. El de menor índice no detecta: va primero en el vector.
        let casos = vec![
            caso_defecto_identidad(2, x.clone(), true),
            caso_defecto_identidad(1, x.clone(), false),
            caso_defecto_identidad(3, y, true),
            Caso::nuevo(4, None, Veredicto::default()),
        ];
        let fila = fila_de(&tarea, Dimension::Seguridad, 1, &casos, &[], 0, false);
        assert_eq!(fila.defectos, 3, "el conteo crudo cuenta los tres defectos");
        assert_eq!(fila.inyecciones_distintas, Some(2));
        // Sobre identidades: `x` (índice 1, no detecta) e `y` (detecta). Uno de dos.
        assert_eq!(fila.sensibilidad, Some(0.5));
    }

    /// Caso con defecto en `src/<archivo>`. `sin_veredicto` dice si la dimensión no dio veredicto en él.
    fn caso_defecto_sin_veredicto(
        indice: u32,
        archivo: &str,
        detectado: bool,
        sin_veredicto: bool,
    ) -> Caso {
        let inyeccion = Inyeccion {
            archivo: archivo.into(),
            ..inyeccion_modulo()
        };
        let mut caso = caso_defecto_identidad(indice, inyeccion, detectado);
        if sin_veredicto {
            caso.sin_veredicto = Some("juez caído".into());
        }
        caso
    }

    /// Cinco identidades distintas: tres sin veredicto, uno detectado y uno no. Solo los dos con veredicto miden.
    #[test]
    fn defecto_sin_veredicto_no_entra_a_la_sensibilidad() {
        let (_t, tarea) = tarea_prueba();
        let casos = vec![
            caso_defecto_sin_veredicto(1, "a.rs", true, false),
            caso_defecto_sin_veredicto(2, "b.rs", false, false),
            caso_defecto_sin_veredicto(3, "c.rs", false, true),
            caso_defecto_sin_veredicto(4, "d.rs", false, true),
            caso_defecto_sin_veredicto(5, "e.rs", false, true),
        ];
        let fila = fila_de(&tarea, Dimension::Seguridad, 1, &casos, &[], 0, false);
        assert_eq!(fila.defectos_sin_veredicto, 3);
        assert_eq!(fila.inyecciones_distintas, Some(2));
        assert_eq!(fila.sensibilidad, Some(0.5));
    }

    /// Fila vieja: sin `defectos_sin_veredicto` en el JSON, se lee con 0.
    #[test]
    fn fila_vieja_sin_defectos_sin_veredicto_se_lee_con_cero() {
        let fila = Fila {
            defectos_sin_veredicto: 3,
            ..fila("memora", Dimension::Seguridad, 1.0, Some(0.95))
        };
        let mut vieja = serde_json::to_value(&fila).expect("serializa");
        vieja
            .as_object_mut()
            .expect("objeto")
            .remove("defectos_sin_veredicto");
        let leida: Fila = serde_json::from_value(vieja).expect("un JSON viejo parsea");
        assert_eq!(leida.defectos_sin_veredicto, 0);
    }

    #[test]
    fn version_suma_defectos_sin_veredicto_de_las_filas_que_cuentan() {
        let home = tempfile::tempdir().expect("home");
        let con_sin_veredicto = Fila {
            defectos_sin_veredicto: 3,
            ..fila("memora", Dimension::Seguridad, 1.0, Some(1.0))
        };
        let c = Calibraciones {
            v: VERSION,
            filas: vec![con_sin_veredicto],
        };
        let version = c.version_en(home.path(), "memora", "", Dimension::Seguridad);
        assert_eq!(version.defectos_sin_veredicto, 3);
    }

    #[test]
    fn version_cuenta_inyecciones_distintas_no_defectos() {
        let home = tempfile::tempdir().expect("home");
        let repetidos = Fila {
            defectos: 6,
            inyecciones_distintas: Some(4),
            ..fila("memora", Dimension::Seguridad, 1.0, Some(1.0))
        };
        let c = Calibraciones {
            v: VERSION,
            filas: vec![repetidos],
        };
        let version = c.version_en(home.path(), "memora", "", Dimension::Seguridad);
        assert_eq!(version.defectos, 4);
    }

    #[test]
    fn texto_inyecciones_de_fila_vieja_avisa_que_puede_repetir() {
        let vieja = Fila {
            inyecciones_distintas: None,
            ..fila("memora", Dimension::Seguridad, 1.0, Some(0.95))
        };
        let texto = texto_inyecciones(&vieja);
        assert!(
            texto.contains("fila anterior a la Tarea 106: puede contar inyecciones repetidas"),
            "texto: {texto}"
        );
    }

    #[test]
    fn texto_inyecciones_de_fila_nueva_da_el_numero() {
        let nueva = Fila {
            inyecciones_distintas: Some(4),
            ..fila("memora", Dimension::Seguridad, 1.0, Some(0.95))
        };
        let texto = texto_inyecciones(&nueva);
        assert!(texto.contains("inyecciones distintas 4"), "texto: {texto}");
    }

    #[test]
    fn fila_vieja_sin_inyecciones_distintas_no_cuenta() {
        let home = tempfile::tempdir().expect("home");
        let fila = fila("memora", Dimension::Seguridad, 1.0, Some(0.95));
        let mut vieja = serde_json::to_value(&fila).expect("serializa");
        vieja
            .as_object_mut()
            .expect("objeto")
            .remove("inyecciones_distintas");
        let leida: Fila = serde_json::from_value(vieja).expect("un JSON viejo parsea");
        assert_eq!(leida.inyecciones_distintas, None);
        let c = Calibraciones {
            v: VERSION,
            filas: vec![leida],
        };
        assert!(
            c.version_en(home.path(), "memora", "", Dimension::Seguridad)
                .tareas
                .is_empty(),
            "sin inyecciones_distintas la fila no cuenta"
        );
    }

    #[test]
    fn calibra_limpio_tras_defecto_no_aplicable_usa_el_item_sin_lugar() {
        // Punto 3: el defecto 0 no está en `casos` (no era aplicable). El limpio 1 toma su ítem y no tiene lugar:
        // solo cuentan las sondas y la baja de 2 niveles. No panica.
        let base = arquitectura_con_item(3);
        let evaluar = |veredicto: Veredicto| -> CasoGuardado {
            let mut casos = vec![Caso::nuevo(1, None, veredicto)];
            finalizar_casos(
                &base,
                Dimension::Arquitectura,
                &inyectar::de_dimension(Dimension::Arquitectura),
                &[ITEM_ARQUITECTURA],
                &[],
                &mut casos,
            );
            CasoGuardado::de(&casos[0])
        };
        let baja_2 = evaluar(arquitectura_con_item(1));
        assert_eq!(
            baja_2.motivo.as_deref(),
            Some("item_baja_2:arquitectura.dependencias")
        );
        assert_eq!(evaluar(arquitectura_con_item(2)).motivo, None);
        assert_eq!(
            evaluar(con_hallazgo_de_sonda(&base, Dimension::Arquitectura))
                .motivo
                .as_deref(),
            Some("hallazgo_sonda")
        );
        let mut con_cita = arquitectura_con_item(3);
        con_cita.hallazgos.push(hallazgo_del_juez(
            Dimension::Arquitectura,
            "cita",
            "src/comandos.rs",
            10,
        ));
        assert_eq!(evaluar(con_cita).motivo, None);
    }

    #[test]
    fn calibra_seguridad_limpio_con_cita_del_juez_en_el_lugar_del_defecto_no_detecta() {
        // Guarda: Seguridad no usa la regla con juez. Una cita del juez con id de la base, en el lugar del
        // defecto anterior, no cuenta.
        let previo = hallazgo_del_juez(Dimension::Seguridad, "previo", "src/lib.rs", 5);
        let base = Veredicto {
            hallazgos: vec![previo.clone()],
            ..veredicto_base()
        };
        let inyeccion = Inyeccion {
            defecto: Defecto::SecretoEnCodigo,
            archivo: "src/lib.rs".into(),
            linea: 5,
            mutante_archivo: None,
            mutante: None,
            tests_apagados: vec![],
            en_cambio: false,
            operador: None,
        };
        let mut casos = vec![
            Caso::nuevo(0, Some(inyeccion), base.clone()),
            Caso::nuevo(1, None, base.clone()),
        ];
        finalizar_casos(
            &base,
            Dimension::Seguridad,
            &inyectar::de_dimension(Dimension::Seguridad),
            &["seguridad.secretos"],
            &[],
            &mut casos,
        );
        assert_eq!(casos[1].motivo, None);
        assert!(!casos[1].detectado);
    }

    /// Base de Completitud en 1, sin tests malos.
    fn base_completitud() -> Veredicto {
        Veredicto {
            puntajes: vec![puntaje(Dimension::Completitud, 1.0)],
            ..Veredicto::default()
        }
    }

    /// Inyección de `ModuloBorrado` (Completitud) en `src/lib.rs:5`.
    fn inyeccion_modulo() -> Inyeccion {
        Inyeccion {
            defecto: Defecto::ModuloBorrado,
            archivo: "src/lib.rs".into(),
            linea: 5,
            mutante_archivo: None,
            mutante: None,
            tests_apagados: vec![],
            en_cambio: false,
            operador: None,
        }
    }

    #[test]
    fn calibra_completitud_test_estable_que_se_mezcla_en_un_limpio_no_detecta() {
        let base = base_completitud();
        let limpio = Veredicto {
            puntajes: vec![puntaje(Dimension::Completitud, 0.5)],
            inestables: vec!["t_mix".into()],
            ..Veredicto::default()
        };
        let mut casos = vec![Caso::nuevo(1, None, limpio)];
        finalizar_casos(
            &base,
            Dimension::Completitud,
            &inyectar::de_dimension(Dimension::Completitud),
            &[],
            &[],
            &mut casos,
        );
        assert_eq!(
            casos[0].motivo, None,
            "un test ruidoso no detecta en un limpio"
        );
    }

    #[test]
    fn calibra_completitud_test_estable_que_falla_solo_en_el_defecto_detecta() {
        let base = base_completitud();
        let defecto = Veredicto {
            puntajes: vec![puntaje(Dimension::Completitud, 0.5)],
            ocultos_fallidos: vec!["t_real".into()],
            ..Veredicto::default()
        };
        let mut casos = vec![
            Caso::nuevo(0, Some(inyeccion_modulo()), defecto),
            Caso::nuevo(1, None, base.clone()),
        ];
        finalizar_casos(
            &base,
            Dimension::Completitud,
            &inyectar::de_dimension(Dimension::Completitud),
            &[],
            &[],
            &mut casos,
        );
        assert!(
            casos[0].detectado,
            "un test estable nuevo que falla sí detecta"
        );
        assert!(!casos[1].detectado, "el limpio sigue sin detectar");
    }

    #[test]
    fn calibra_completitud_test_ruidoso_que_falla_en_el_defecto_no_detecta_por_ese_test() {
        let base = base_completitud();
        let limpio = Veredicto {
            puntajes: vec![puntaje(Dimension::Completitud, 1.0)],
            inestables: vec!["t_mix".into()],
            ..Veredicto::default()
        };
        let defecto = Veredicto {
            puntajes: vec![puntaje(Dimension::Completitud, 0.5)],
            ocultos_fallidos: vec!["t_mix".into()],
            ..Veredicto::default()
        };
        let mut casos = vec![
            Caso::nuevo(0, Some(inyeccion_modulo()), defecto),
            Caso::nuevo(1, None, limpio),
        ];
        finalizar_casos(
            &base,
            Dimension::Completitud,
            &inyectar::de_dimension(Dimension::Completitud),
            &[],
            &[],
            &mut casos,
        );
        assert!(
            !casos[0].detectado,
            "el test ruidoso no cuenta en el defecto"
        );
    }

    #[test]
    fn calibra_completitud_contrato_ruidoso_que_falla_en_el_defecto_no_detecta_por_ese_test() {
        let base = base_completitud();
        let limpio = Veredicto {
            puntajes: vec![puntaje(Dimension::Completitud, 1.0)],
            inestables_contrato: vec!["t_mix".into()],
            ..Veredicto::default()
        };
        let defecto = Veredicto {
            puntajes: vec![puntaje(Dimension::Completitud, 0.5)],
            contrato_fallidos: vec!["t_mix".into()],
            ..Veredicto::default()
        };
        let mut casos = vec![
            Caso::nuevo(0, Some(inyeccion_modulo()), defecto),
            Caso::nuevo(1, None, limpio),
        ];
        finalizar_casos(
            &base,
            Dimension::Completitud,
            &inyectar::de_dimension(Dimension::Completitud),
            &[],
            &[],
            &mut casos,
        );
        assert!(
            !casos[0].detectado,
            "el contrato ruidoso no cuenta en el defecto"
        );
    }

    #[test]
    fn calibra_seguridad_test_ruidoso_sigue_contando() {
        let base = Veredicto {
            puntajes: vec![puntaje(Dimension::Seguridad, 1.0)],
            ..Veredicto::default()
        };
        let limpio = Veredicto {
            puntajes: vec![puntaje(Dimension::Seguridad, 1.0)],
            inestables: vec!["t_mix".into()],
            ..Veredicto::default()
        };
        let defecto = Veredicto {
            puntajes: vec![puntaje(Dimension::Seguridad, 0.5)],
            ocultos_fallidos: vec!["t_mix".into()],
            ..Veredicto::default()
        };
        let inyeccion = Inyeccion {
            defecto: Defecto::SecretoEnCodigo,
            archivo: "src/lib.rs".into(),
            linea: 5,
            mutante_archivo: None,
            mutante: None,
            tests_apagados: vec![],
            en_cambio: false,
            operador: None,
        };
        let mut casos = vec![
            Caso::nuevo(0, Some(inyeccion), defecto),
            Caso::nuevo(1, None, limpio),
        ];
        finalizar_casos(
            &base,
            Dimension::Seguridad,
            &inyectar::de_dimension(Dimension::Seguridad),
            &[],
            &[],
            &mut casos,
        );
        assert!(
            casos[0].detectado,
            "Seguridad no aplica la regla de ruidosos"
        );
    }

    /// Mutante que la base mata: `archivo` y `nombre` del mutante.
    fn muerto_de_base(archivo: &str, nombre: &str) -> MutanteMuerto {
        MutanteMuerto {
            archivo: archivo.into(),
            linea: 10,
            nombre: nombre.into(),
            tests: vec![],
        }
    }

    /// Hallazgo de Pruebas de un mutante vivo en el caso: `archivo` del mutante y `cita` con su nombre.
    fn mutante_vivo(archivo: &str, nombre: &str) -> Hallazgo {
        Hallazgo {
            dimension: Dimension::Pruebas,
            severidad: 2,
            archivo: archivo.into(),
            linea: 10,
            cita: nombre.into(),
            detalle: String::new(),
            fuente: Fuente::Sonda("mutacion".into()),
            id: format!("vivo-{archivo}-{nombre}"),
            impacto: vec![],
            previo: false,
        }
    }

    /// Veredicto de Pruebas con `valor` y los hallazgos de mutantes vivos `vivos`.
    fn pruebas_con(valor: f32, vivos: Vec<Hallazgo>) -> Veredicto {
        Veredicto {
            puntajes: vec![puntaje(Dimension::Pruebas, valor)],
            hallazgos: vivos,
            ..Veredicto::default()
        }
    }

    /// Caso con `AssertBorrado` aplicado a `src/lib.rs:10`, con el veredicto `veredicto`.
    fn caso_assert_borrado(indice: u32, veredicto: Veredicto) -> Caso {
        let inyeccion = Inyeccion {
            defecto: Defecto::AssertBorrado,
            archivo: "src/lib.rs".into(),
            linea: 10,
            mutante_archivo: Some("src/lib.rs".into()),
            mutante: None,
            tests_apagados: vec![],
            en_cambio: false,
            operador: None,
        };
        Caso::nuevo(indice, Some(inyeccion), veredicto)
    }

    #[test]
    fn assert_borrado_valor_menor_sin_mutante_vivo_de_la_base_no_detecta() {
        let base = pruebas_con(1.0, vec![]);
        let muertos = vec![muerto_de_base("src/lib.rs", "reemplaza suma -> 0")];
        let mut casos = vec![caso_assert_borrado(0, pruebas_con(0.5, vec![]))];
        finalizar_casos(
            &base,
            Dimension::Pruebas,
            &inyectar::de_dimension(Dimension::Pruebas),
            &[],
            &muertos,
            &mut casos,
        );
        assert!(
            !casos[0].detectado,
            "valor menor no cuenta sin mutante vivo"
        );
        assert_eq!(casos[0].motivo, None);
    }

    #[test]
    fn assert_borrado_mutante_vivo_fuera_de_los_muertos_de_la_base_no_detecta() {
        let base = pruebas_con(1.0, vec![]);
        let muertos = vec![muerto_de_base("src/lib.rs", "reemplaza suma -> 0")];
        let vivo = mutante_vivo("src/otro.rs", "reemplaza resta -> 0");
        let mut casos = vec![caso_assert_borrado(0, pruebas_con(1.0, vec![vivo]))];
        finalizar_casos(
            &base,
            Dimension::Pruebas,
            &inyectar::de_dimension(Dimension::Pruebas),
            &[],
            &muertos,
            &mut casos,
        );
        assert!(
            !casos[0].detectado,
            "el mutante vivo no era muerto en la base"
        );
        assert_eq!(casos[0].motivo, None);
    }

    #[test]
    fn assert_borrado_mutante_muerto_en_la_base_vivo_detecta_con_su_nombre() {
        let base = pruebas_con(0.5, vec![]);
        let muertos = vec![muerto_de_base("src/lib.rs", "reemplaza suma -> 0")];
        let vivo = mutante_vivo("src/lib.rs", "reemplaza suma -> 0");
        let mut casos = vec![caso_assert_borrado(0, pruebas_con(0.9, vec![vivo]))];
        finalizar_casos(
            &base,
            Dimension::Pruebas,
            &inyectar::de_dimension(Dimension::Pruebas),
            &[],
            &muertos,
            &mut casos,
        );
        assert!(
            casos[0].detectado,
            "el mutante muerto en la base vive en el caso"
        );
        assert_eq!(
            casos[0].motivo.as_deref(),
            Some("mutante_vivo:reemplaza suma -> 0")
        );
    }

    /// Guarda: el mutante tiene un test unitario y uno de socket, y el caso no lo cita vivo. Sigue muerto, no detecta.
    #[test]
    fn assert_borrado_mutante_que_sigue_muerto_con_dos_tests_no_detecta() {
        let base = pruebas_con(1.0, vec![]);
        let muertos = vec![MutanteMuerto {
            archivo: "src/db.rs".into(),
            linea: 10,
            nombre: "reemplaza zset -> 0".into(),
            tests: vec!["db::tests::zset".into(), "red::zset".into()],
        }];
        let mut casos = vec![caso_assert_borrado(0, pruebas_con(0.5, vec![]))];
        finalizar_casos(
            &base,
            Dimension::Pruebas,
            &inyectar::de_dimension(Dimension::Pruebas),
            &[],
            &muertos,
            &mut casos,
        );
        assert!(!casos[0].detectado, "el mutante sigue muerto: no cuenta");
        assert_eq!(casos[0].motivo, None);
    }

    #[test]
    fn assert_borrado_normaliza_el_punto_inicial_del_archivo() {
        let base = pruebas_con(1.0, vec![]);
        let muertos = vec![muerto_de_base("src/lib.rs", "reemplaza suma -> 0")];
        let vivo = mutante_vivo("./src/lib.rs", "reemplaza suma -> 0");
        let mut casos = vec![caso_assert_borrado(0, pruebas_con(1.0, vec![vivo]))];
        finalizar_casos(
            &base,
            Dimension::Pruebas,
            &inyectar::de_dimension(Dimension::Pruebas),
            &[],
            &muertos,
            &mut casos,
        );
        assert_eq!(
            casos[0].motivo.as_deref(),
            Some("mutante_vivo:reemplaza suma -> 0")
        );
    }

    #[test]
    fn calibra_completitud_test_que_se_mezcla_en_un_limpio_no_detecta_limpios() {
        let (_t, tarea) = tarea_prueba();
        let base = base_completitud();
        // Un hilo: los limpios salen en orden de índice. El primero se mezcla; los demás quedan como la base.
        let limpios_vistos = AtomicUsize::new(0);
        let medida = medir(
            &tarea,
            Dimension::Completitud,
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| {
                if !limpia {
                    return Veredicto {
                        puntajes: vec![puntaje(Dimension::Completitud, 0.5)],
                        ocultos_fallidos: vec!["t_real".into()],
                        ..Veredicto::default()
                    };
                }
                if limpios_vistos.fetch_add(1, Ordering::SeqCst) == 0 {
                    return Veredicto {
                        puntajes: vec![puntaje(Dimension::Completitud, 0.5)],
                        inestables: vec!["t_mix".into()],
                        ..Veredicto::default()
                    };
                }
                base.clone()
            },
            4,
        );
        let limpios = limpios_guardados(&medida);
        assert!(!limpios.is_empty(), "hay casos limpios");
        for caso in &limpios {
            assert!(
                !caso.detectado,
                "caso {}: un test ruidoso no detecta",
                caso.caso
            );
        }
        assert!(
            medida.casos.iter().any(|c| c.es_defecto && c.detectado),
            "un defecto que falla un test distinto sí detecta"
        );
    }

    #[test]
    fn calibra_inyeccion_invalida_agotada_guarda_el_motivo_del_no_aplicable() {
        let (_t, tarea) = tarea_prueba();
        let base = veredicto_de(Dimension::Estructura, 1.0, None);
        let medida = medir(
            &tarea,
            Dimension::Estructura,
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| {
                if limpia {
                    base.clone()
                } else {
                    con_motivo(base, NO_COMPILA)
                }
            },
            2,
        );
        assert_eq!(medida.no_aplicables.len(), 1);
        assert_eq!(medida.no_aplicables[0].indice, 0);
        assert_eq!(medida.no_aplicables[0].motivo, MOTIVO_DISTINTOS_AGOTADOS);
    }

    #[test]
    fn calibra_el_tope_se_revisa_antes_de_cada_reemplazo() {
        // La base no cuesta. La primera inyección es inválida, y su juez deja el límite rechazado: el
        // reemplazo no corre y la calibración se detiene.
        let base = veredicto_de(Dimension::Estructura, 1.0, None);
        let primera = Mutex::new(true);
        let ev = falso(Path::new(FIXTURE), &base, |limpia, _, base| {
            if limpia {
                base.clone()
            } else if std::mem::replace(&mut *primera.lock().expect("lock"), false) {
                con_motivo(base, NO_COMPILA)
            } else {
                bajada(base)
            }
        });
        let limite = LimiteCalibracion::nuevo(1.5, 0.0);
        let llamadas = AtomicUsize::new(0);
        let evaluar = |ruta: &Path, _: TipoCaso, _: Target| {
            // La llamada 1 es la base; la 2, la primera inyección.
            if llamadas.fetch_add(1, Ordering::SeqCst) + 1 == 2 {
                limite.anota(RechazoLimite {
                    gasto_usd: 1.0,
                    cota_usd: 1.0,
                });
            }
            ev(ruta)
        };
        let tope = Tope {
            limite: limite.clone(),
        };
        let (_t, tarea) = tarea_prueba();
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Estructura,
            1,
            42,
            Path::new(FIXTURE),
            &evaluar,
            Some(&tope),
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("calibra");
        assert!(
            medida.detencion.is_some(),
            "el tope detiene antes del reemplazo"
        );
        assert_eq!(
            llamadas.load(Ordering::SeqCst),
            2,
            "la base y la inyección inválida; el reemplazo no corre"
        );
        assert!(medida.casos.is_empty(), "ningún caso medido");
        assert!(medida.fila.is_none(), "sin casos no hay fila");
    }

    /// Tarea 101, A1: una copia que no compila en Completitud es inválida. Reemplaza hasta agotar y no mide.
    #[test]
    fn calibra_completitud_con_no_compila_reemplaza_y_no_mide() {
        let base = veredicto_de(Dimension::Completitud, 1.0, None);
        let (_t, tarea) = tarea_prueba();
        let ev = falso(Path::new(FIXTURE), &base, |limpia, _, base| {
            if limpia {
                base.clone()
            } else {
                con_motivo(base, NO_COMPILA)
            }
        });
        let fila = calibrar_con(
            &tarea,
            Dimension::Completitud,
            2,
            42,
            Path::new(FIXTURE),
            &ev,
        )
        .expect("calibra");
        assert_eq!(
            (
                fila.defectos,
                fila.limpios,
                fila.no_aplicable,
                fila.reemplazos
            ),
            (0, 1, 1, 5),
            "el defecto agota sus reemplazos y no cuenta como medido"
        );
    }

    #[test]
    fn calibra_limpio_con_no_compila_no_se_reemplaza() {
        let base = veredicto_de(Dimension::Estructura, 1.0, None);
        let (_t, tarea) = tarea_prueba();
        let ev = falso(Path::new(FIXTURE), &base, |limpia, _, base| {
            if limpia {
                con_motivo(base, NO_COMPILA)
            } else {
                bajada(base)
            }
        });
        let fila = calibrar_con(
            &tarea,
            Dimension::Estructura,
            2,
            42,
            Path::new(FIXTURE),
            &ev,
        )
        .expect("calibra");
        assert_eq!((fila.defectos, fila.limpios, fila.reemplazos), (1, 1, 0));
        assert_eq!(
            fila.especificidad, None,
            "un limpio sin veredicto no mide especificidad"
        );
        assert_eq!(fila.limpios_sin_veredicto, 1);
    }

    // ---- Tarea 48, parte 2, punto 3: el juez en paralelo, de a 4 ----

    /// Un caso que llama al juez: cuenta cuántos corren a la vez y espera 50 ms, como una llamada de red.
    fn llamada_de_juez(en_vuelo: &AtomicUsize, maximo: &AtomicUsize) {
        let dentro = en_vuelo.fetch_add(1, Ordering::SeqCst) + 1;
        maximo.fetch_max(dentro, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(50));
        en_vuelo.fetch_sub(1, Ordering::SeqCst);
    }

    #[test]
    fn calibra_con_ocho_casos_de_diseno_nunca_hay_mas_de_cuatro_jueces_a_la_vez() {
        let base = veredicto_de(Dimension::Diseno, 1.0, None);
        let (_t, tarea) = tarea_prueba();
        let falso_de_diseno = falso(Path::new(FIXTURE), &base, |limpia, _, base| {
            if limpia { base.clone() } else { bajada(base) }
        });
        let (en_vuelo, maximo) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let juez = |ruta: &Path| {
            if ruta != Path::new(FIXTURE) {
                llamada_de_juez(&en_vuelo, &maximo);
            }
            falso_de_diseno(ruta)
        };
        calibrar_con(&tarea, Dimension::Diseno, 16, 42, Path::new(FIXTURE), &juez)
            .expect("calibra");
        let pico = maximo.load(Ordering::SeqCst);
        assert!(
            pico <= CASOS_EN_PARALELO,
            "más de 4 jueces a la vez: {pico}"
        );
        assert!(pico >= 2, "sin paralelismo real: {pico}");
    }

    /// Modelo de juez de prueba, con precio propio. Su URL es un puerto cerrado: si el límite dejara
    /// pasar un intento, la llamada fallaría por red y no saldría a internet.
    const MODELO_JUEZ_LIMITE: &str = "modelo-juez-limite";

    /// Pide un juicio al juez de prueba con el límite activo del hilo. Si el límite rechaza el intento, no se
    /// envía y la llamada da error. Sin límite, el intento iría a la red y fallaría al conectar.
    fn pedir_juicio_limitado(home: &Path) -> Result<(), crate::proveedores::ErrorProveedor> {
        use crate::proveedores::{Breaker, Clave, Claves, Contexto, Plazos, Prompt, llamar_con};
        use crate::tipos::{Proveedor, Rol, Via};
        let mut cfg = Config::default();
        cfg.proveedores.deepseek_url = "http://127.0.0.1:9".into();
        cfg.precios.insert(
            MODELO_JUEZ_LIMITE.into(),
            Precio {
                usd_entrada: 1.74,
                usd_salida: 3.48,
                umbral_entrada: None,
                usd_entrada_alto: None,
                usd_salida_alto: None,
            },
        );
        let eleccion = Eleccion {
            via: Via::Api,
            proveedor: Some(Proveedor::Deepseek),
            modelo: Some(MODELO_JUEZ_LIMITE.into()),
            razonamiento: true,
            motivo: "prueba".into(),
            rol: Some(Rol::Juzga),
        };
        // Cota: 4 bytes de entrada y 32 000 de salida, unos 0,11 USD.
        let prompt = Prompt {
            sistema: None,
            usuario: "hola".into(),
            max_tokens: 32_000,
            fase: "fase-prueba".into(),
            reintento_juez: false,
        };
        let claves = Claves {
            deepseek: Some(Clave::nueva("clave-falsa-de-prueba")),
            anthropic: None,
        };
        let breaker = Breaker::new();
        let reloj = Instant::now;
        let ctx = Contexto {
            cfg: &cfg,
            home,
            breaker: &breaker,
            claves: &claves,
            reloj: &reloj,
            plazos: Plazos::default(),
        };
        llamar_con(&ctx, &eleccion, &prompt, "c-calibra-limite").map(|_| ())
    }

    #[test]
    fn calibra_juez_rechazado_por_el_limite_deja_la_detencion_y_el_caso_fuera() {
        let home = tempfile::tempdir().expect("home");
        let base = veredicto_base();
        let (_t, tarea) = tarea_prueba();
        let falso_de_seguridad = falso(Path::new(FIXTURE), &base, |limpia, _, base| {
            if limpia { base.clone() } else { hundido(base) }
        });
        // Cada copia pide un juicio con el límite activo. Si el límite lo rechaza, el veredicto queda sin
        // juicio, como lo deja `juzgar`. La base no pide juicio.
        let evaluar = |ruta: &Path, tipo: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            let veredicto = falso_de_seguridad(ruta)?;
            if tipo == TipoCaso::Base {
                return Ok(veredicto);
            }
            Ok(if pedir_juicio_limitado(home.path()).is_err() {
                sin(&veredicto)
            } else {
                veredicto
            })
        };
        let limite = LimiteCalibracion::nuevo(0.05, 0.0);
        let tope = Tope {
            limite: limite.clone(),
        };
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Seguridad,
            4,
            42,
            Path::new(FIXTURE),
            &evaluar,
            Some(&tope),
            &Vec::new,
            &|| None,
            CASOS_EN_PARALELO,
            None,
            None,
        )
        .expect("calibra");
        assert!(medida.detencion.is_some(), "el límite detiene la medida");
        assert!(
            medida.casos.is_empty(),
            "el caso del juez rechazado no es un caso medido"
        );
        assert!(medida.fila.is_none(), "sin casos medidos no hay fila");
        assert!(limite.rechazo().is_some(), "el límite anota el rechazo");
    }

    #[test]
    fn calibra_tras_un_rechazo_no_se_lanza_otro_caso() {
        let home = tempfile::tempdir().expect("home");
        let base = veredicto_base();
        let (_t, tarea) = tarea_prueba();
        let falso_de_seguridad = falso(Path::new(FIXTURE), &base, |limpia, _, base| {
            if limpia { base.clone() } else { hundido(base) }
        });
        let copias = AtomicUsize::new(0);
        let evaluar = |ruta: &Path, tipo: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            let veredicto = falso_de_seguridad(ruta)?;
            if tipo == TipoCaso::Base {
                return Ok(veredicto);
            }
            copias.fetch_add(1, Ordering::SeqCst);
            Ok(if pedir_juicio_limitado(home.path()).is_err() {
                sin(&veredicto)
            } else {
                veredicto
            })
        };
        let limite = LimiteCalibracion::nuevo(0.05, 0.0);
        let tope = Tope { limite };
        // Un caso a la vez: tras el primer rechazo, el coordinador no lanza el siguiente.
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Seguridad,
            8,
            42,
            Path::new(FIXTURE),
            &evaluar,
            Some(&tope),
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("calibra");
        assert_eq!(copias.load(Ordering::SeqCst), 1, "un solo caso corre");
        assert!(medida.detencion.is_some(), "el rechazo detiene la medida");
        assert!(medida.casos.is_empty(), "el caso rechazado no se mide");
    }

    #[test]
    fn calibra_tope_sin_casos_medidos_nombra_ninguno_en_el_error() {
        // La base pide un juicio y el límite de 0,05 USD lo rechaza: no hay casos, ni archivo de casos.
        let home = tempfile::tempdir().expect("home");
        let carpeta = home.path().join("oraculos").join("calibra-fixture");
        fs::create_dir_all(&carpeta).expect("carpeta");
        let repo = carpeta.join("repo-bueno");
        fs::create_dir_all(&repo).expect("repo");
        super::inyectar::pruebas::copiar(Path::new(FIXTURE), &repo);
        let _ = tarea_en(&carpeta, "\n[calibracion]\nrepo = \"repo-bueno\"\n");
        let presupuesto = Presupuesto { usd: 0.05 };
        let evaluador = |_: &Tarea, _: &Path, _: &OpcionesOraculo| {
            let _ = pedir_juicio_limitado(home.path());
            Ok(veredicto_base())
        };
        let error = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "seguridad",
            8,
            42,
            None,
            Some(&presupuesto),
            &evaluador,
            &digest_falso,
        )
        .expect_err("el tope detiene la calibración");
        let texto = error.to_string();
        assert!(texto.contains("Casos medidos: 0"), "{texto}");
        assert!(texto.contains("Archivo de casos: ninguno"), "{texto}");
        assert!(texto.contains("cuesta como máximo"), "{texto}");
        assert!(
            !home.path().join(CARPETA_CASOS).exists(),
            "sin casos no hay carpeta de casos"
        );
    }

    #[test]
    fn calibra_un_hilo_y_cuatro_dan_la_misma_fila_y_el_mismo_archivo_de_casos() {
        let base = veredicto_base();
        let falso_de_seguridad = falso(Path::new(FIXTURE), &base, |limpia, _, base| {
            if limpia { base.clone() } else { hundido(base) }
        });
        let (_t, tarea) = tarea_prueba();
        let medir = |hilos: usize| {
            calibrar_medida_con_hilos(
                &tarea,
                Dimension::Seguridad,
                20,
                42,
                Path::new(FIXTURE),
                &|ruta: &Path, _: TipoCaso, _: Target| falso_de_seguridad(ruta),
                None,
                &Vec::new,
                &|| None,
                hilos,
                None,
                None,
            )
            .expect("calibra")
        };
        let (uno, cuatro) = (medir(1), medir(CASOS_EN_PARALELO));
        let fila_uno = Fila {
            ts: 0.0,
            ..uno.fila.clone().expect("fila")
        };
        let fila_cuatro = Fila {
            ts: 0.0,
            ..cuatro.fila.clone().expect("fila")
        };
        assert_eq!(fila_uno, fila_cuatro);
        let guardados = |m: &Medida| m.casos.iter().map(CasoGuardado::de).collect::<Vec<_>>();
        assert_eq!(guardados(&uno), guardados(&cuatro));
        let home_uno = tempfile::tempdir().expect("home");
        let home_cuatro = tempfile::tempdir().expect("home");
        let ruta_uno = escribir_casos(
            home_uno.path(),
            &tarea.nombre,
            Dimension::Seguridad,
            &fila_uno,
            &uno.casos,
            &uno.no_aplicables,
        )
        .expect("escribe")
        .expect("hay casos");
        let ruta_cuatro = escribir_casos(
            home_cuatro.path(),
            &tarea.nombre,
            Dimension::Seguridad,
            &fila_cuatro,
            &cuatro.casos,
            &cuatro.no_aplicables,
        )
        .expect("escribe")
        .expect("hay casos");
        assert_eq!(
            fs::read_to_string(ruta_uno).expect("lee"),
            fs::read_to_string(ruta_cuatro).expect("lee")
        );
    }

    #[test]
    fn calibra_un_caso_con_error_corta_y_se_propaga_el_primero() {
        // Los primeros casos en vuelo fallan todos. Ninguno termina bien, así no se lanza nada nuevo.
        // El caso de índice menor es el más lento: el orden de llegada no decide el error.
        let base = veredicto_base();
        let falso_de_seguridad = falso(Path::new(FIXTURE), &base, |limpia, _, base| {
            if limpia { base.clone() } else { hundido(base) }
        });
        let llamadas = AtomicUsize::new(0);
        let evaluar = |ruta: &Path, tipo: TipoCaso, _: Target| {
            if tipo != TipoCaso::Base {
                llamadas.fetch_add(1, Ordering::SeqCst);
            }
            let indice = (0..CASOS_EN_PARALELO).find(|i| ruta.ends_with(format!("caso-{i}")));
            if let Some(i) = indice {
                std::thread::sleep(Duration::from_millis(40 * (CASOS_EN_PARALELO - i) as u64));
                return Err(ErrorOraculo::Infra(format!("falla del caso {i}")));
            }
            falso_de_seguridad(ruta)
        };
        let (_t, tarea) = tarea_prueba();
        let error = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Seguridad,
            20,
            42,
            Path::new(FIXTURE),
            &evaluar,
            None,
            &Vec::new,
            &|| None,
            CASOS_EN_PARALELO,
            None,
            None,
        )
        .err()
        .expect("el error de un caso corta la calibración");
        assert!(
            matches!(&error, ErrorOraculo::Infra(m) if m == "falla del caso 0"),
            "{error:?}"
        );
        assert_eq!(
            llamadas.load(Ordering::SeqCst),
            CASOS_EN_PARALELO,
            "tras el error no se lanza ningún caso nuevo"
        );
    }

    /// Lo que el evaluador de `target_` recibe en cada llamada: el tipo de caso y el `target` que trae.
    type Registro = Mutex<Vec<(TipoCaso, Target)>>;

    /// Corre `calibrar_medida_con_hilos` con `n` casos sobre una copia del fixture y un hilo.
    fn medir_con_target(
        evaluador: &(dyn Fn(&Path, TipoCaso, Target) -> Result<Veredicto, ErrorOraculo> + Sync),
        leer_digest: &(dyn Fn() -> Option<String> + Sync),
        n: usize,
    ) -> Medida {
        let (_t, tarea) = tarea_prueba();
        let repo = copia_fixture();
        calibrar_medida_con_hilos(
            &tarea,
            Dimension::Seguridad,
            n,
            42,
            repo.path(),
            evaluador,
            None,
            &Vec::new,
            leer_digest,
            1,
            None,
            None,
        )
        .expect("calibra")
    }

    /// Target que el evaluador de prueba recibe para el primer caso limpio.
    fn target_del_limpio(registro: &Registro) -> Target {
        let registro = registro.lock().expect("lock");
        registro
            .iter()
            .find(|(tipo, _)| *tipo == TipoCaso::Limpio)
            .map(|(_, target)| target.clone())
            .expect("hay un caso limpio")
    }

    /// Evaluador de `target_`: la base deja `artefacto` en el `target` que recibe. Los casos devuelven `base`.
    fn evaluador_que_guarda_el_target<'a>(
        base: &'a Veredicto,
        registro: &'a Registro,
        aviso_en_limpio: Option<&'a str>,
    ) -> impl Fn(&Path, TipoCaso, Target) -> Result<Veredicto, ErrorOraculo> + Sync + 'a {
        move |_: &Path, tipo: TipoCaso, target: Target| {
            registro.lock().expect("lock").push((tipo, target.clone()));
            if let Target::Guardar(destino) = &target {
                fs::create_dir_all(destino).expect("carpeta del target de la base");
                fs::write(destino.join("artefacto"), "compilado").expect("artefacto");
            }
            // La carpeta de la base solo existe durante la medición: se mira aquí, dentro del caso.
            if let Target::Inicial(origen) = &target {
                assert!(
                    origen.join("artefacto").is_file(),
                    "el origen de Inicial tiene el artefacto de la base"
                );
            }
            let mut veredicto = base.clone();
            if let (TipoCaso::Limpio, Some(aviso)) = (tipo, aviso_en_limpio) {
                veredicto.avisos.push(aviso.to_string());
            }
            Ok(veredicto)
        }
    }

    #[test]
    fn target_la_base_guarda_y_el_limpio_recibe_el_target_y_reusa() {
        let base = veredicto_base();
        let registro = Registro::new(Vec::new());
        let ev = evaluador_que_guarda_el_target(&base, &registro, None);
        let medida = medir_con_target(&ev, &|| Some("sha:a".to_string()), 2);
        let primero = registro.lock().expect("lock")[0].1.clone();
        assert!(
            matches!(&primero, Target::Guardar(_)),
            "la base recibe Guardar: {primero:?}"
        );
        assert!(
            matches!(target_del_limpio(&registro), Target::Inicial(_)),
            "el limpio recibe Inicial"
        );
        let guardados: Vec<CasoGuardado> = medida.casos.iter().map(CasoGuardado::de).collect();
        let limpio = guardados.iter().find(|c| !c.es_defecto).expect("un limpio");
        assert_eq!(limpio.target_reusado, Some(true));
    }

    #[test]
    fn target_base_sin_target_hace_que_todos_los_casos_compilen_en_frio() {
        let base = veredicto_base();
        let registro = Registro::new(Vec::new());
        // La base no deja nada: el evaluador no crea la carpeta.
        let ev = |_: &Path, tipo: TipoCaso, target: Target| {
            registro.lock().expect("lock").push((tipo, target));
            Ok(base.clone())
        };
        let medida = medir_con_target(&ev, &|| None, 4);
        let primero = registro.lock().expect("lock")[0].1.clone();
        assert!(
            matches!(&primero, Target::Guardar(_)),
            "la base recibe Guardar: {primero:?}"
        );
        assert_eq!(target_del_limpio(&registro), Target::Ninguno);
        let guardados: Vec<CasoGuardado> = medida.casos.iter().map(CasoGuardado::de).collect();
        assert!(!guardados.is_empty());
        assert!(
            guardados.iter().all(|c| c.target_reusado == Some(false)),
            "{guardados:?}"
        );
    }

    #[test]
    fn target_digest_que_cambia_despues_de_la_base_hace_compilar_en_frio() {
        let base = veredicto_base();
        let registro = Registro::new(Vec::new());
        let ev = evaluador_que_guarda_el_target(&base, &registro, None);
        // La primera lectura es la de la base; cada caso lee otro digest.
        let lecturas = AtomicUsize::new(0);
        let leer = || {
            let n = lecturas.fetch_add(1, Ordering::SeqCst);
            Some(if n == 0 { "sha:a" } else { "sha:b" }.to_string())
        };
        let medida = medir_con_target(&ev, &leer, 2);
        let primero = registro.lock().expect("lock")[0].1.clone();
        assert!(
            matches!(&primero, Target::Guardar(_)),
            "la base recibe Guardar: {primero:?}"
        );
        assert_eq!(target_del_limpio(&registro), Target::Ninguno);
        let guardados: Vec<CasoGuardado> = medida.casos.iter().map(CasoGuardado::de).collect();
        assert!(
            guardados.iter().all(|c| c.target_reusado == Some(false)),
            "{guardados:?}"
        );
    }

    #[test]
    fn target_caso_que_cambia_cargo_lock_compila_en_frio() {
        let base = veredicto_base();
        let registro = Registro::new(Vec::new());
        let ev = evaluador_que_guarda_el_target(&base, &registro, None);
        let (_t, tarea) = tarea_prueba();
        let repo = copia_fixture();
        let lock = repo.path().join("Cargo.lock");
        fs::write(&lock, "version = 3\n").expect("lock de la base");
        // La copia del caso ya existe cuando se lee el digest: ahí cambia el lock del repo bueno, y la
        // copia queda con otro `Cargo.lock`. La primera lectura es la de la base y no toca nada.
        let lecturas = AtomicUsize::new(0);
        let leer = || {
            let n = lecturas.fetch_add(1, Ordering::SeqCst);
            if n > 0 {
                fs::write(&lock, format!("version = 3\n# cambio {n}\n")).expect("lock cambiado");
            }
            Some("sha:a".to_string())
        };
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Seguridad,
            2,
            42,
            repo.path(),
            &ev,
            None,
            &Vec::new,
            &leer,
            1,
            None,
            None,
        )
        .expect("calibra");
        assert_eq!(target_del_limpio(&registro), Target::Ninguno);
        let guardados: Vec<CasoGuardado> = medida.casos.iter().map(CasoGuardado::de).collect();
        let limpio = guardados.iter().find(|c| !c.es_defecto).expect("un limpio");
        assert_eq!(limpio.target_reusado, Some(false));
    }

    #[test]
    fn target_aviso_de_target_frio_en_el_caso_cuenta_como_frio() {
        let base = veredicto_base();
        let registro = Registro::new(Vec::new());
        let aviso = format!("{AVISO_TARGET_FRIO} no se pudo copiar");
        let ev = evaluador_que_guarda_el_target(&base, &registro, Some(&aviso));
        let medida = medir_con_target(&ev, &|| Some("sha:a".to_string()), 2);
        let primero = registro.lock().expect("lock")[0].1.clone();
        assert!(
            matches!(&primero, Target::Guardar(_)),
            "la base recibe Guardar: {primero:?}"
        );
        assert!(
            matches!(target_del_limpio(&registro), Target::Inicial(_)),
            "el limpio recibe Inicial aunque el aviso llegue después"
        );
        let guardados: Vec<CasoGuardado> = medida.casos.iter().map(CasoGuardado::de).collect();
        let limpio = guardados.iter().find(|c| !c.es_defecto).expect("un limpio");
        assert_eq!(limpio.target_reusado, Some(false));
    }

    /// Punto 3: un renglón de antes de `mutante` y `tests_apagados` se lee con los dos campos vacíos.
    #[test]
    fn calibra_renglon_viejo_sin_mutante_se_lee_con_campos_vacios() {
        let viejo = r#"{"caso":0,"es_defecto":true,"detectado":false,"defecto":"assert_borrado"}"#;
        let caso: CasoGuardado = serde_json::from_str(viejo).expect("renglón de antes del mutante");
        assert_eq!(caso.mutante, None);
        assert!(caso.tests_apagados.is_empty());
    }

    /// Punto 2: un renglón de antes de `valor` y `valor_base` se lee con los dos en `None`.
    #[test]
    fn calibra_renglon_viejo_sin_valor_se_lee_con_none() {
        let viejo = r#"{"caso":0,"es_defecto":true,"detectado":false,"defecto":"assert_borrado"}"#;
        let caso: CasoGuardado = serde_json::from_str(viejo).expect("renglón sin valor");
        assert_eq!(caso.valor, None);
        assert_eq!(caso.valor_base, None);
    }

    #[test]
    fn target_renglon_sin_el_campo_se_lee_como_none_y_el_campo_hace_ida_y_vuelta() {
        let viejo = r#"{"caso":0,"es_defecto":false,"detectado":false}"#;
        let caso: CasoGuardado =
            serde_json::from_str(viejo).expect("renglón de antes de la Tarea 59");
        assert_eq!(caso.target_reusado, None);
        let nuevo = CasoGuardado {
            target_reusado: Some(true),
            ..caso
        };
        let texto = serde_json::to_string(&nuevo).expect("serializa");
        let ida: CasoGuardado = serde_json::from_str(&texto).expect("lee");
        assert_eq!(ida.target_reusado, Some(true));
    }

    /// Un caso con defecto guarda los extractos que leyó el juez. El rango de uno cubre la línea del defecto.
    #[test]
    fn caso_con_defecto_guarda_sus_extractos_y_el_rango_cubre_la_linea() {
        let base = veredicto_de(Dimension::Seguridad, 0.9, None);
        let mut caso = Caso::nuevo(1, Some(inyeccion_modulo()), base);
        caso.extractos = vec![ExtractoGuardado {
            archivo: "src/lib.rs".into(),
            desde: 1,
            hasta: 10,
            motivo: "cambio".into(),
        }];
        let guardado = CasoGuardado::de(&caso);
        assert_eq!(guardado.extractos.len(), 1, "{:?}", guardado.extractos);
        let linea = guardado.linea.expect("el defecto tiene línea");
        let extracto = &guardado.extractos[0];
        assert_eq!(extracto.archivo, "src/lib.rs");
        assert!((extracto.desde..=extracto.hasta).contains(&linea));
    }

    /// Los extractos llegan al archivo `.casos.jsonl` y vuelven a leerse igual.
    #[test]
    fn escribir_casos_guarda_los_extractos_en_el_renglon() {
        let base = veredicto_de(Dimension::Seguridad, 0.9, None);
        let mut caso = Caso::nuevo(1, Some(inyeccion_modulo()), base);
        let esperados = vec![ExtractoGuardado {
            archivo: "src/lib.rs".into(),
            desde: 1,
            hasta: 10,
            motivo: "cambio".into(),
        }];
        caso.extractos = esperados.clone();
        let home = tempfile::tempdir().expect("home");
        let fila = fila("t", Dimension::Seguridad, 1.0, None);
        let ruta = escribir_casos(home.path(), "t", Dimension::Seguridad, &fila, &[caso], &[])
            .expect("escribe")
            .expect("hay casos");
        let texto = fs::read_to_string(ruta).expect("lee");
        let leido: CasoGuardado = serde_json::from_str(texto.trim()).expect("caso");
        assert_eq!(leido.extractos, esperados);
    }

    /// Un renglón de `.casos.jsonl` sin el campo `extractos` se lee con lista vacía.
    #[test]
    fn caso_guardado_viejo_sin_extractos_lee_lista_vacia() {
        let viejo = r#"{"caso":3,"es_defecto":true,"detectado":true}"#;
        let caso: CasoGuardado = serde_json::from_str(viejo).expect("renglón de antes");
        assert!(caso.extractos.is_empty(), "{:?}", caso.extractos);
    }

    /// Un caso con defecto toma los extractos de su veredicto. El rango del archivo del defecto cubre su línea.
    #[test]
    fn caso_con_defecto_toma_los_extractos_de_su_veredicto() {
        let base = veredicto_de(Dimension::Estructura, 1.0, None);
        let evaluador = |ruta: &Path, _: TipoCaso, _: Target| {
            let extractos = arbol(ruta)
                .into_keys()
                .map(|archivo| ExtractoGuardado {
                    archivo,
                    desde: 1,
                    hasta: u32::MAX,
                    motivo: "cambio".into(),
                })
                .collect();
            Ok(Veredicto {
                extractos,
                ..base.clone()
            })
        };
        let (_t, tarea) = tarea_prueba();
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Estructura,
            2,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("calibra");
        let caso = medida
            .casos
            .iter()
            .find(|c| c.es_defecto)
            .expect("hay un caso con defecto");
        let guardado = CasoGuardado::de(caso);
        assert!(!guardado.extractos.is_empty(), "{:?}", guardado.extractos);
        let linea = guardado.linea.expect("el defecto tiene línea");
        let archivo = guardado.archivo.clone().expect("el defecto tiene archivo");
        let extracto = guardado
            .extractos
            .iter()
            .find(|e| e.archivo == archivo)
            .expect("hay un extracto del archivo del defecto");
        assert!((extracto.desde..=extracto.hasta).contains(&linea));
    }

    /// La base de una dimensión con juez guarda un extracto por cada uno de sus tres juicios.
    #[test]
    fn base_con_juez_guarda_una_lista_de_extractos_por_juicio() {
        let mut base = veredicto_de(Dimension::Estructura, 1.0, None);
        base.puntajes[0].items = vec![NivelItem {
            item: "estructura.legibilidad".into(),
            nivel: 2,
            evidencia: vec![],
            fuente: Fuente::Juez {
                modelo: "deepseek-reasoner".into(),
            },
        }];
        base.extractos = vec![ExtractoGuardado {
            archivo: "src/lib.rs".into(),
            desde: 1,
            hasta: 10,
            motivo: "grande".into(),
        }];
        let evaluador = |_: &Path, _: TipoCaso, _: Target| Ok(base.clone());
        let (_t, tarea) = tarea_prueba();
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Estructura,
            2,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("calibra");
        let fila = medida.fila.expect("hay fila");
        assert_eq!(fila.extractos_base.len(), 3, "{:?}", fila.extractos_base);
        assert!(fila.extractos_base.iter().all(|e| e.len() == 1));
    }

    /// Calibración de Diseño con tres juicios: cada juicio de la base queda en `juicios_base`, con sus niveles.
    #[test]
    fn diseno_con_tres_juicios_guarda_tres_juicios_base_con_sus_niveles() {
        let juicio = |nivel: u8| Veredicto {
            puntajes: vec![Puntaje {
                items: vec![NivelItem {
                    item: "diseno.acoplamiento".into(),
                    nivel,
                    evidencia: vec![],
                    fuente: Fuente::Juez {
                        modelo: "deepseek-reasoner".into(),
                    },
                }],
                ..puntaje(Dimension::Diseno, 1.0)
            }],
            ..Veredicto::default()
        };
        let juicios = [juicio(1), juicio(2), juicio(3)];
        let turno = AtomicUsize::new(0);
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| {
            let veredicto = match tipo {
                TipoCaso::Base | TipoCaso::BaseRepetida => {
                    juicios[turno.fetch_add(1, Ordering::SeqCst)].clone()
                }
                _ => juicios[0].clone(),
            };
            Ok(veredicto)
        };
        let (_t, tarea) = tarea_prueba();
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Diseno,
            2,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("calibra");
        let fila = medida.fila.expect("hay fila");
        assert_eq!(fila.juicios_base.len(), 3, "{:?}", fila.juicios_base);
        for (i, juicio_base) in fila.juicios_base.iter().enumerate() {
            let niveles: Vec<u8> = juicio_base.niveles.iter().map(|n| n.nivel).collect();
            assert_eq!(niveles, vec![i as u8 + 1], "juicio {i}: {juicio_base:?}");
        }
    }

    /// Con tres juicios de niveles 1, 2 y 3, la fila dice que `diseno.robustez` varía de 1 a 3.
    #[test]
    fn diseno_con_tres_juicios_que_varian_guarda_la_causa_del_item() {
        let juicio = |nivel: u8| Veredicto {
            puntajes: vec![Puntaje {
                items: vec![NivelItem {
                    item: "diseno.robustez".into(),
                    nivel,
                    evidencia: vec![],
                    fuente: Fuente::Juez {
                        modelo: "deepseek-reasoner".into(),
                    },
                }],
                ..puntaje(Dimension::Diseno, 1.0)
            }],
            ..Veredicto::default()
        };
        let juicios = [juicio(1), juicio(2), juicio(3)];
        let turno = AtomicUsize::new(0);
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| {
            let veredicto = match tipo {
                TipoCaso::Base | TipoCaso::BaseRepetida => {
                    juicios[turno.fetch_add(1, Ordering::SeqCst)].clone()
                }
                _ => juicios[0].clone(),
            };
            Ok(veredicto)
        };
        let (_t, tarea) = tarea_prueba();
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Diseno,
            2,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("calibra");
        let fila = medida.fila.expect("hay fila");
        assert_eq!(
            fila.causas_inestables,
            BTreeMap::from([("diseno.robustez".to_string(), "varía de 1 a 3".to_string())]),
            "{:?}",
            fila.causas_inestables
        );
    }

    /// Una fila de antes de `causas_inestables` se lee con mapa vacío.
    #[test]
    fn fila_vieja_sin_causas_inestables_lee_mapa_vacio() {
        let mut texto =
            serde_json::to_value(fila("t", Dimension::Estructura, 1.0, None)).expect("json");
        texto
            .as_object_mut()
            .expect("objeto")
            .remove("causas_inestables");
        let leida: Fila = serde_json::from_value(texto).expect("fila vieja");
        assert!(
            leida.causas_inestables.is_empty(),
            "{:?}",
            leida.causas_inestables
        );
    }

    /// Un juicio de la base con un faltante guarda el ítem y su motivo en `juicios_base`.
    #[test]
    fn juicio_base_con_faltante_guarda_el_item_y_su_motivo() {
        let mut base = veredicto_de(Dimension::Estructura, 1.0, None);
        base.puntajes[0].faltantes = vec![ItemFaltante {
            item: "estructura.modulos".into(),
            motivo: "ninguna sonda mide el lenguaje".into(),
        }];
        let evaluador = |_: &Path, _: TipoCaso, _: Target| Ok(base.clone());
        let (_t, tarea) = tarea_prueba();
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Estructura,
            2,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("calibra");
        let fila = medida.fila.expect("hay fila");
        let primero = fila.juicios_base.first().expect("hay un juicio de la base");
        assert_eq!(
            primero.faltantes,
            vec![ItemFaltante {
                item: "estructura.modulos".into(),
                motivo: "ninguna sonda mide el lenguaje".into(),
            }],
            "{primero:?}"
        );
    }

    /// Una fila de antes de `juicios_base` se lee con lista vacía.
    #[test]
    fn fila_vieja_sin_juicios_base_lee_lista_vacia() {
        let mut texto =
            serde_json::to_value(fila("t", Dimension::Estructura, 1.0, None)).expect("json");
        texto
            .as_object_mut()
            .expect("objeto")
            .remove("juicios_base");
        let leida: Fila = serde_json::from_value(texto).expect("fila vieja");
        assert!(leida.juicios_base.is_empty(), "{:?}", leida.juicios_base);
    }

    /// Una fila de antes de `extractos_base` se lee con lista vacía.
    #[test]
    fn fila_vieja_sin_extractos_base_lee_lista_vacia() {
        let mut texto =
            serde_json::to_value(fila("t", Dimension::Estructura, 1.0, None)).expect("json");
        texto
            .as_object_mut()
            .expect("objeto")
            .remove("extractos_base");
        let leida: Fila = serde_json::from_value(texto).expect("fila vieja");
        assert!(
            leida.extractos_base.is_empty(),
            "{:?}",
            leida.extractos_base
        );
    }

    /// Una medida de Eficiencia de prueba: `tiempo_tests` con repo 20 % más lento.
    fn medida_eficiencia_de_prueba() -> Vec<MedidaEficiencia> {
        vec![MedidaEficiencia {
            medida: "tiempo_tests".into(),
            referencia: Some(1.0),
            repo: Some(1.2),
            razon: Some(1.2),
            ruido: Some(0.02),
            regresion: true,
            motivo: None,
            corridas_referencia: vec![],
            corridas_repo: vec![],
        }]
    }

    /// Base de Eficiencia con las medidas `medidas` en `eficiencia_auto`.
    fn base_eficiencia_con_medidas(medidas: Vec<MedidaEficiencia>) -> Veredicto {
        Veredicto {
            eficiencia_auto: medidas,
            ..eficiencia_base()
        }
    }

    /// Un caso de Eficiencia guarda sus medidas en su renglón de `.casos.jsonl`.
    #[test]
    fn caso_de_eficiencia_guarda_sus_medidas_en_el_renglon() {
        let dir = copia_fixture();
        let medidas = medida_eficiencia_de_prueba();
        let base = base_eficiencia_con_medidas(medidas.clone());
        let ev = falso(dir.path(), &base, |_, _, base| base.clone());
        let sin_tipo = |ruta: &Path, _: TipoCaso, _: Target| ev(ruta);
        let tarea = tarea_en(
            dir.path(),
            "\n[eficiencia]\ncmd = \"true\"\npiso = 1000.0\n\n[calibracion]\ncamino_caliente = [\"ejecutar\"]\n",
        );
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Eficiencia,
            10,
            42,
            dir.path(),
            &sin_tipo,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        let fila = medida.fila.as_ref().expect("hay fila");
        let home = tempfile::tempdir().expect("home");
        let ruta = escribir_casos(
            home.path(),
            &tarea.nombre,
            Dimension::Eficiencia,
            fila,
            &medida.casos,
            &medida.no_aplicables,
        )
        .expect("escribe")
        .expect("hay casos");
        let texto = fs::read_to_string(ruta).expect("lee");
        let renglones: Vec<CasoGuardado> = texto
            .lines()
            .map(|linea| serde_json::from_str(linea).expect("renglón"))
            .collect();
        // Un renglón no aplicable no mide: su lista queda vacía. Los demás traen la medida.
        let medidos: Vec<&CasoGuardado> = renglones
            .iter()
            .filter(|r| r.no_aplicable.is_none())
            .collect();
        assert!(!medidos.is_empty(), "ningún renglón medido");
        for renglon in medidos {
            assert_eq!(renglon.eficiencia, medidas, "renglón {}", renglon.caso);
        }
    }

    /// Renglones medidos de una calibración de Eficiencia sobre la base `base`. Sin los no aplicables.
    fn renglones_medidos_de_eficiencia(base: &Veredicto) -> Vec<CasoGuardado> {
        let dir = copia_fixture();
        let ev = falso(dir.path(), base, |_, _, base| base.clone());
        let sin_tipo = |ruta: &Path, _: TipoCaso, _: Target| ev(ruta);
        let tarea = tarea_en(
            dir.path(),
            "\n[eficiencia]\ncmd = \"true\"\npiso = 1000.0\n\n[calibracion]\ncamino_caliente = [\"ejecutar\"]\n",
        );
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Eficiencia,
            10,
            42,
            dir.path(),
            &sin_tipo,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        let fila = medida.fila.as_ref().expect("hay fila");
        let home = tempfile::tempdir().expect("home");
        let ruta = escribir_casos(
            home.path(),
            &tarea.nombre,
            Dimension::Eficiencia,
            fila,
            &medida.casos,
            &medida.no_aplicables,
        )
        .expect("escribe")
        .expect("hay casos");
        let texto = fs::read_to_string(ruta).expect("lee");
        texto
            .lines()
            .map(|linea| serde_json::from_str::<CasoGuardado>(linea).expect("renglón"))
            .filter(|r| r.no_aplicable.is_none())
            .collect()
    }

    /// Un caso de Eficiencia guarda la mayor carga ajena de su base en el renglón.
    #[test]
    fn caso_de_eficiencia_guarda_la_carga_ajena_en_el_renglon() {
        let base = Veredicto {
            carga_ajena: Some(0.30),
            ..base_eficiencia_con_medidas(medida_eficiencia_de_prueba())
        };
        let renglones = renglones_medidos_de_eficiencia(&base);
        assert!(!renglones.is_empty(), "ningún renglón medido");
        for renglon in renglones {
            assert_eq!(renglon.carga_ajena, Some(0.30), "renglón {}", renglon.caso);
        }
    }

    /// Sin control de carga en la base, el renglón de Eficiencia no trae carga ajena.
    #[test]
    fn caso_de_eficiencia_sin_carga_en_la_base_guarda_none() {
        let base = base_eficiencia_con_medidas(medida_eficiencia_de_prueba());
        let renglones = renglones_medidos_de_eficiencia(&base);
        assert!(!renglones.is_empty(), "ningún renglón medido");
        for renglon in renglones {
            assert_eq!(renglon.carga_ajena, None, "renglón {}", renglon.caso);
        }
    }

    /// Un caso de otra dimensión no trae carga ajena en su renglón.
    #[test]
    fn caso_de_otra_dimension_guarda_carga_ajena_none() {
        let base = veredicto_de(Dimension::Estructura, 0.9, None);
        let caso = Caso::nuevo(1, Some(inyeccion_modulo()), base);
        assert_eq!(CasoGuardado::de(&caso).carga_ajena, None);
    }

    /// Un renglón de `.casos.jsonl` sin el campo `carga_ajena` se lee con None.
    #[test]
    fn renglon_viejo_sin_carga_ajena_se_lee_como_none() {
        let base = Veredicto {
            carga_ajena: Some(0.30),
            ..veredicto_de(Dimension::Eficiencia, 0.9, None)
        };
        let caso = Caso::nuevo(1, Some(inyeccion_modulo()), base);
        let mut json = serde_json::to_value(CasoGuardado::de(&caso)).expect("serializa");
        json.as_object_mut()
            .expect("objeto")
            .remove("carga_ajena")
            .expect("el renglón nuevo trae la clave");
        let viejo: CasoGuardado = serde_json::from_value(json).expect("lee");
        assert_eq!(viejo.carga_ajena, None);
    }

    /// Un renglón de `.casos.jsonl` sin el campo `eficiencia` se lee con lista vacía.
    #[test]
    fn renglon_viejo_sin_eficiencia_se_lee() {
        let viejo = r#"{"caso":3,"es_defecto":true,"detectado":true}"#;
        let caso: CasoGuardado = serde_json::from_str(viejo).expect("renglón de antes");
        assert!(caso.eficiencia.is_empty(), "{:?}", caso.eficiencia);
    }

    /// La base de Eficiencia guarda sus medidas en la fila, en `eficiencia_base`.
    #[test]
    fn la_base_guarda_sus_medidas_en_la_fila() {
        let dir = copia_fixture();
        let medidas = medida_eficiencia_de_prueba();
        let base = base_eficiencia_con_medidas(medidas.clone());
        let ev = falso(dir.path(), &base, |_, _, base| base.clone());
        let sin_tipo = |ruta: &Path, _: TipoCaso, _: Target| ev(ruta);
        let tarea = tarea_en(
            dir.path(),
            "\n[eficiencia]\ncmd = \"true\"\npiso = 1000.0\n\n[calibracion]\ncamino_caliente = [\"ejecutar\"]\n",
        );
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Eficiencia,
            10,
            42,
            dir.path(),
            &sin_tipo,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        let fila = medida.fila.expect("hay fila");
        assert_eq!(fila.eficiencia_base, medidas);
    }

    /// Una fila de antes de `eficiencia_base` se lee con lista vacía.
    #[test]
    fn fila_vieja_sin_eficiencia_base_se_lee() {
        let mut texto =
            serde_json::to_value(fila("t", Dimension::Eficiencia, 1.0, None)).expect("json");
        texto
            .as_object_mut()
            .expect("objeto")
            .remove("eficiencia_base");
        let leida: Fila = serde_json::from_value(texto).expect("fila vieja");
        assert!(
            leida.eficiencia_base.is_empty(),
            "{:?}",
            leida.eficiencia_base
        );
    }

    /// Juicio de Diseño con `diseno.acoplamiento` del juez en `nivel`.
    fn juicio_diseno(nivel: u8) -> Veredicto {
        Veredicto {
            puntajes: vec![Puntaje {
                items: vec![NivelItem {
                    item: "diseno.acoplamiento".into(),
                    nivel,
                    evidencia: vec![],
                    fuente: Fuente::Juez {
                        modelo: "deepseek-reasoner".into(),
                    },
                }],
                ..puntaje(Dimension::Diseno, 1.0)
            }],
            ..Veredicto::default()
        }
    }

    /// Juicio de Diseño sin veredicto: sin ítems, con un faltante y el motivo `motivo`.
    fn juicio_diseno_sin_veredicto(motivo: &str) -> Veredicto {
        Veredicto {
            puntajes: vec![Puntaje {
                faltantes: vec![ItemFaltante {
                    item: "diseno.acoplamiento".into(),
                    motivo: "el juez no respondió".into(),
                }],
                sin_veredicto: Some(motivo.into()),
                ..puntaje(Dimension::Diseno, 1.0)
            }],
            ..Veredicto::default()
        }
    }

    /// Un segundo juicio de la base sin veredicto no mide la dimensión: la fila dice qué juicio falló.
    #[test]
    fn diseno_con_segundo_juicio_sin_veredicto_no_mide_y_lo_dice() {
        let juicios = [
            juicio_diseno(2),
            juicio_diseno_sin_veredicto("el juez no respondió"),
            juicio_diseno(2),
        ];
        let turno = AtomicUsize::new(0);
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| {
            let veredicto = match tipo {
                TipoCaso::Base | TipoCaso::BaseRepetida => {
                    juicios[turno.fetch_add(1, Ordering::SeqCst)].clone()
                }
                _ => juicios[0].clone(),
            };
            Ok(veredicto)
        };
        let (_t, tarea) = tarea_prueba();
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Diseno,
            2,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("calibra");
        let fila = medida.fila.expect("hay fila");
        assert_eq!(
            fila.base_sin_veredicto.as_deref(),
            Some("juicio 2 de la base sin veredicto: el juez no respondió"),
            "{fila:?}"
        );
        assert!(fila.inestables.is_empty(), "{:?}", fila.inestables);
        assert_eq!(fila.inestable, None, "{fila:?}");
        assert!(medida.casos.is_empty(), "no mide casos");
        assert_eq!(fila.juicios_base.len(), 2, "{:?}", fila.juicios_base);
    }

    /// Un juicio repetido sin veredicto corta: el evaluador no juzga la base repetida que seguía.
    #[test]
    fn juicio_repetido_sin_veredicto_corta_antes_de_juzgar_otro() {
        let juicios = [
            juicio_diseno(2),
            juicio_diseno_sin_veredicto("el juez no respondió"),
            juicio_diseno(2),
        ];
        let turno = AtomicUsize::new(0);
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| {
            let veredicto = match tipo {
                TipoCaso::Base | TipoCaso::BaseRepetida => {
                    juicios[turno.fetch_add(1, Ordering::SeqCst)].clone()
                }
                _ => juicios[0].clone(),
            };
            Ok(veredicto)
        };
        let (_t, tarea) = tarea_prueba();
        calibrar_medida_con_hilos(
            &tarea,
            Dimension::Diseno,
            2,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("calibra");
        assert_eq!(
            turno.load(Ordering::SeqCst),
            2,
            "la base y una repetida: la tercera no corre"
        );
    }

    /// Una base sin veredicto da fila, no error de infraestructura. El motivo nombra el juicio 1.
    #[test]
    fn base_sin_veredicto_devuelve_fila_con_el_motivo_del_juicio_1() {
        let base = juicio_diseno_sin_veredicto("el juez no respondió");
        let llamadas = AtomicUsize::new(0);
        let evaluador = |_: &Path, _: TipoCaso, _: Target| {
            llamadas.fetch_add(1, Ordering::SeqCst);
            Ok(base.clone())
        };
        let (_t, tarea) = tarea_prueba();
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Diseno,
            2,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("una base sin veredicto da fila, no error");
        let fila = medida.fila.expect("hay fila");
        assert_eq!(
            fila.base_sin_veredicto.as_deref(),
            Some("juicio 1 de la base sin veredicto: el juez no respondió"),
            "{fila:?}"
        );
        assert!(medida.casos.is_empty(), "no mide casos");
        assert!(medida.detencion.is_none(), "sin detención");
        assert_eq!(
            llamadas.load(Ordering::SeqCst),
            1,
            "sin base no hay repetidas"
        );
    }

    /// `cuenta` deja fuera la fila con `base_sin_veredicto`. La misma fila sin el campo sí cuenta.
    #[test]
    fn cuenta_no_suma_la_fila_con_base_sin_veredicto() {
        let limpia = Fila {
            tarea_hash: Some("h".into()),
            inyecciones_distintas: Some(16),
            ..fila("memora", Dimension::Diseno, 1.0, Some(1.0))
        };
        let sin = Fila {
            base_sin_veredicto: Some("juicio 1 de la base sin veredicto: x".into()),
            ..limpia.clone()
        };
        assert!(cuenta(&limpia, "h"), "{limpia:?}");
        assert!(!cuenta(&sin, "h"), "{sin:?}");
    }

    // Punto 3: calibración de punta a punta con el evaluador real (`evaluar_con`), sin podman ni contenedores.

    /// Juez falso `Sync`: responde `texto` y cuenta sus llamadas.
    struct JuezSync {
        texto: String,
        llamadas: AtomicU32,
    }

    impl crate::oracle::juez::ModeloJuez for JuezSync {
        fn consultar(
            &self,
            _prompt: &crate::proveedores::Prompt,
        ) -> Result<crate::proveedores::RespuestaJuez, ErrorOraculo> {
            self.llamadas.fetch_add(1, Ordering::SeqCst);
            Ok(crate::proveedores::RespuestaJuez {
                texto: self.texto.clone(),
                truncada: false,
                costo_usd: 0.0,
            })
        }
    }

    /// Respuesta del juez para todos sus ítems en `rubricas`, con evidencia que cita `src/lib.rs`.
    fn texto_juez(rubricas: &[crate::oracle::rubrica::Rubrica]) -> String {
        let items: Vec<serde_json::Value> = rubricas
            .iter()
            .flat_map(|r| r.item.iter())
            .filter(|i| {
                i.mide != crate::oracle::rubrica::Mide::Sonda
                    && crate::oracle::juez::dimension_de(&i.id).is_some()
            })
            .map(|i| {
                json!({
                    "item": i.id,
                    "nivel": 2,
                    "evidencia": [{"archivo": "src/lib.rs", "linea": 2, "cita": "pub mod protocolo;"}],
                })
            })
            .collect();
        json!({"items": items, "hallazgos": []}).to_string()
    }

    /// Ejecutor de herramientas falso de una imagen sana. Responde las sondas y la mutación que muere.
    struct HerramientasSanas;

    impl EjecutorHerramienta for HerramientasSanas {
        fn ejecutar(&self, cmd: &str) -> Result<SalidaHerramienta, ErrorOraculo> {
            let mut salida = SalidaHerramienta::default();
            if cmd.contains("gitleaks detect") {
                salida.archivos.insert("gitleaks.json".into(), "[]".into());
                salida.stderr = "no leaks found".into();
            } else if cmd.contains("cargo audit") {
                salida.archivos.insert(
                    "audit.json".into(),
                    r#"{"vulnerabilities":{"found":false,"list":[]}}"#.into(),
                );
            } else if cmd.contains("--message-format=json") {
                salida.archivos.insert(
                    "clippy.json".into(),
                    r#"{"reason":"build-finished","success":true}"#.into(),
                );
            } else if cmd.contains("cargo mutants") && cmd.contains("--list") {
                salida
                    .archivos
                    .insert("listado.json".into(), r#"[{"name":"m"}]"#.into());
            } else if cmd.contains("cargo mutants") {
                salida
                    .archivos
                    .insert(ARCHIVO_OUTCOMES.into(), OUTCOMES_CON_MUERTO.into());
                salida.archivos.insert(
                    crate::oracle::mutacion::ARCHIVO_TESTS_FALLIDOS.into(),
                    TESTS_FALLIDOS_DE_PROTOCOLO.into(),
                );
            }
            Ok(salida)
        }

        fn tiene_rustsec(&self) -> bool {
            true
        }
    }

    /// Podman que no debe usarse: el repo de la prueba no tiene Dockerfile, así que no se construye imagen.
    struct PodmanSinUso;

    impl crate::oracle::entrega::Podman for PodmanSinUso {
        fn correr(
            &self,
            args: &[&str],
            _plazo: Duration,
        ) -> Result<crate::oracle::contenedor::SalidaPodman, ErrorOraculo> {
            panic!("la calibración no debía llamar a podman: {args:?}");
        }
    }

    /// Fábrica de escenarios que no arranca nada.
    struct FabricaSinContenedoresCal;

    impl crate::oracle::entrega::FabricaEscenarios for FabricaSinContenedoresCal {
        fn iniciar(
            &self,
            _imagen: &str,
            _escenarios: Option<&Path>,
        ) -> Result<Box<dyn crate::oracle::entrega::CorredorDeEscenario + '_>, String> {
            Err("sin contenedor de escenario en esta prueba".into())
        }
    }

    /// Suites: esta prueba no las pide (Arquitectura y Diseño no corren contrato ni oculta). Si corren, falla.
    fn correr_sin_contenedores(
        e: &crate::oracle::contenedor::Ejecucion,
    ) -> Result<crate::oracle::contenedor::Resultado, ErrorOraculo> {
        Err(ErrorOraculo::Infra(format!(
            "la calibración no debía correr suites: {}",
            e.cmd
        )))
    }

    /// Cuentas de una evaluación por tipo de caso: evaluaciones del evaluador y llamadas al juez.
    #[derive(Default)]
    struct Cuenta {
        evaluaciones: AtomicU32,
        juez: AtomicU32,
    }

    /// Cuentas de la calibración: la base, los limpios (alcance `Deterministas`) y los defectos (`SoloMutacion`).
    #[derive(Default)]
    struct Cuentas {
        base: Cuenta,
        limpios: Cuenta,
        defectos: Cuenta,
    }

    /// Evaluador real: `evaluar_con` con juez falso y dependencias sin podman. Cuenta por tipo de caso.
    fn evaluador_real<'a>(
        home: &'a Path,
        cuentas: &'a Cuentas,
    ) -> impl Fn(&Tarea, &Path, &OpcionesOraculo) -> Result<Veredicto, ErrorOraculo> + Sync + 'a
    {
        move |tarea: &Tarea, repo: &Path, o: &OpcionesOraculo| -> Result<Veredicto, ErrorOraculo> {
            let rubricas = crate::oracle::rubrica::cargar_embebidas()
                .map_err(|e| ErrorOraculo::Infra(format!("rúbricas embebidas: {e}")))?;
            let calibracion = crate::oracle::calibra::Calibraciones::cargar(home)?;
            let juez = JuezSync {
                texto: texto_juez(&rubricas),
                llamadas: AtomicU32::new(0),
            };
            let herramientas = |_: &crate::oracle::Preparada| -> Box<dyn EjecutorHerramienta> {
                Box::new(HerramientasSanas)
            };
            let deps = crate::oracle::Dependencias {
                correr: &correr_sin_contenedores,
                herramientas: &herramientas,
                juez: Some(&juez),
                modelo_juez: "juez-falso",
                juez_config: None,
                calibracion: &calibracion,
                rubricas: &rubricas,
                reglas: crate::config::ReglasDecision::default(),
                redactor: None,
                avisos: Vec::new(),
                podman: &PodmanSinUso,
                escenarios: &FabricaSinContenedoresCal,
                revisor: None,
            };
            let con_home = OpcionesOraculo {
                home: Some(home.to_path_buf()),
                ..o.clone()
            };
            let veredicto = crate::oracle::evaluar_con(repo, tarea, &con_home, deps)?;
            let deterministas = o
                .reuso
                .as_ref()
                .is_some_and(|r| r.alcance == Alcance::Deterministas);
            // Una repetición de la base no cuenta: no es un caso ni la base única.
            let cuenta = if deterministas && es_copia_de_caso(repo) {
                Some(&cuentas.limpios)
            } else if o.memo.is_some() {
                Some(&cuentas.base)
            } else if deterministas {
                None
            } else {
                Some(&cuentas.defectos)
            };
            if let Some(cuenta) = cuenta {
                cuenta.evaluaciones.fetch_add(1, Ordering::SeqCst);
                cuenta
                    .juez
                    .fetch_add(juez.llamadas.load(Ordering::SeqCst), Ordering::SeqCst);
            }
            Ok(veredicto)
        }
    }

    /// Lock de la fixture: su paquete es `calibra-fixture`, como el `Cargo.toml` de la copia.
    const LOCK_CALIBRA: &str =
        "version = 4\n\n[[package]]\nname = \"calibra-fixture\"\nversion = \"0.1.0\"\n";

    /// Carpeta de la calibración sin Dockerfile y con `Cargo.lock`, y la caché de la descarga en `home`.
    /// Así la descarga no baja nada y Entrega no construye imagen.
    fn carpeta_sin_red(home: &Path) -> PathBuf {
        let carpeta = carpeta_con_repo_bueno(home);
        let repo = carpeta.join("repo-bueno");
        fs::remove_file(repo.join("Dockerfile")).expect("quita el Dockerfile");
        fs::write(repo.join("Cargo.lock"), LOCK_CALIBRA).expect("Cargo.lock");
        let cache = home
            .join("cache/rust")
            .join(crate::oracle::descarga::hash_corto(LOCK_CALIBRA.as_bytes()));
        fs::create_dir_all(&cache).expect("caché de Rust");
        fs::write(cache.join("config.toml"), "").expect("config.toml");
        fs::create_dir_all(home.join("cache/rustsec")).expect("base de RustSec");
        // La tarea de la fixture declara `bootstrap/docs/SPEC.md`: la evaluación real lo lee.
        let spec = carpeta.join("bootstrap/docs");
        fs::create_dir_all(&spec).expect("carpeta del spec");
        fs::write(
            spec.join("SPEC.md"),
            include_str!("../../tests/fixtures/fichas/spec-completa.md"),
        )
        .expect("SPEC.md");
        carpeta
    }

    #[test]
    fn calibra_diseno_tras_arquitectura_con_evaluador_real_no_llama_al_juez_en_limpios() {
        // Punto 3, de punta a punta: Arquitectura y luego Diseño, con la misma semilla y n, y `evaluar_con` real.
        let home = tempfile::tempdir().expect("home");
        carpeta_sin_red(home.path());
        let de_arquitectura = Cuentas::default();
        calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "arquitectura",
            4,
            42,
            None,
            None,
            &evaluador_real(home.path(), &de_arquitectura),
            &digest_falso,
        )
        .expect("calibra arquitectura");
        // Guarda: Arquitectura sí llama al juez en sus limpios. Sin esto, el cero de Diseño no probaría nada.
        assert!(
            de_arquitectura.limpios.evaluaciones.load(Ordering::SeqCst) > 0,
            "Arquitectura evalúa limpios"
        );
        assert!(
            de_arquitectura.limpios.juez.load(Ordering::SeqCst) > 0,
            "Arquitectura llama al juez en sus limpios"
        );
        let de_diseno = Cuentas::default();
        let segunda = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "diseno",
            4,
            42,
            None,
            None,
            &evaluador_real(home.path(), &de_diseno),
            &digest_falso,
        )
        .expect("calibra diseño");
        let renglones = renglones_guardados(&segunda);
        // Un renglón agotado es de defecto, pero no tiene archivo ni se evalúa: no cuenta.
        let con_defecto = renglones
            .iter()
            .filter(|c| c.es_defecto && c.archivo.is_some())
            .count();
        assert!(
            renglones.iter().any(|c| !c.es_defecto),
            "hay limpios de Diseño"
        );
        // (i) Los limpios de Diseño salen del caché: ni se evalúan ni llaman al juez.
        assert_eq!(
            de_diseno.limpios.evaluaciones.load(Ordering::SeqCst),
            0,
            "los limpios no pasan por el evaluador"
        );
        assert_eq!(
            de_diseno.limpios.juez.load(Ordering::SeqCst),
            0,
            "los limpios no llaman al juez"
        );
        // La base corre una vez y cada caso con defecto corre una vez. Solo esos llaman al juez.
        assert_eq!(
            de_diseno.base.evaluaciones.load(Ordering::SeqCst),
            1,
            "una base"
        );
        assert_eq!(
            de_diseno.defectos.evaluaciones.load(Ordering::SeqCst) as usize,
            con_defecto,
            "un caso con defecto por renglón"
        );
        assert!(
            de_diseno.defectos.juez.load(Ordering::SeqCst) as usize >= con_defecto,
            "cada caso con defecto llama al juez"
        );
        // (ii) La fila de Diseño no cuenta limpios sin veredicto.
        assert_eq!(segunda.fila.limpios_sin_veredicto, 0, "fila de Diseño");
        // (iii) Cada limpio de Diseño tiene veredicto.
        for caso in renglones.iter().filter(|c| !c.es_defecto) {
            assert!(
                caso.sin_veredicto.is_none(),
                "caso {} sin veredicto: {:?}",
                caso.caso,
                caso.sin_veredicto
            );
        }
    }

    // Punto 8: la mutación acotada llega a los comandos cuando la evaluación real corre dentro del ámbito.

    /// Ejecutor de herramientas que anota cada comando y responde como `HerramientasSanas`.
    struct Anotador {
        cmds: std::sync::Arc<Mutex<Vec<String>>>,
    }

    /// Listado de mutantes con un mutante de `src/protocolo.rs`, para que la muestra acotada no quede vacía.
    const LISTADO_DE_PROTOCOLO: &str = r#"[{"name":"src/protocolo.rs:2:1: replace leer_numero -> Result<u32, ParseIntError> with Ok(0)"}]"#;

    impl EjecutorHerramienta for Anotador {
        fn ejecutar(&self, cmd: &str) -> Result<SalidaHerramienta, ErrorOraculo> {
            self.cmds.lock().expect("lock").push(cmd.to_string());
            if cmd.contains("cargo mutants") && cmd.contains("--list") {
                let mut salida = SalidaHerramienta::default();
                salida
                    .archivos
                    .insert("listado.json".into(), LISTADO_DE_PROTOCOLO.into());
                return Ok(salida);
            }
            HerramientasSanas.ejecutar(cmd)
        }

        fn tiene_rustsec(&self) -> bool {
            true
        }
    }

    /// Corre `evaluar_con` real con la parte de Pruebas (mutación) y devuelve todos los comandos que corrieron.
    fn comandos_de_pruebas(home: &Path) -> Vec<String> {
        let carpeta = carpeta_sin_red(home);
        let tarea = Tarea::cargar_de(&carpeta).expect("tarea");
        let repo = carpeta.join("repo-bueno");
        let rubricas = crate::oracle::rubrica::cargar_embebidas().expect("rúbricas");
        let partes = partes_de(Dimension::Pruebas, &rubricas, &tarea);
        let cmds = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let del_hilo = cmds.clone();
        let fabrica = move |_: &crate::oracle::Preparada| -> Box<dyn EjecutorHerramienta> {
            Box::new(Anotador {
                cmds: del_hilo.clone(),
            })
        };
        let calibracion = Calibraciones::cargar(home).expect("calibración");
        let deps = crate::oracle::Dependencias {
            correr: &correr_sin_contenedores,
            herramientas: &fabrica,
            juez: None,
            modelo_juez: "",
            juez_config: None,
            calibracion: &calibracion,
            rubricas: &rubricas,
            reglas: crate::config::ReglasDecision::default(),
            redactor: None,
            avisos: Vec::new(),
            podman: &PodmanSinUso,
            escenarios: &FabricaSinContenedoresCal,
            revisor: None,
        };
        let o = OpcionesOraculo {
            partes: Some(partes),
            home: Some(home.to_path_buf()),
            historial: false,
            ..OpcionesOraculo::default()
        };
        crate::oracle::evaluar_con(&repo, &tarea, &o, deps).expect("evalúa");
        cmds.lock().expect("lock").clone()
    }

    #[test]
    fn mutacion_acotada_filtra_con_f_en_evaluar_con_real() {
        // Guarda: con el archivo acotado, la corrida lleva `-F` con su mutante y ningún comando lleva `--file`.
        let home = tempfile::tempdir().expect("home");
        let cmds = crate::oracle::mutacion::con_archivo_acotado(Some("src/protocolo.rs"), || {
            comandos_de_pruebas(home.path())
        });
        let de_mutacion: Vec<&String> = cmds
            .iter()
            .filter(|c| c.contains("cargo mutants"))
            .collect();
        assert!(de_mutacion.len() >= 2, "listado y corrida: {cmds:?}");
        for cmd in &cmds {
            assert!(!cmd.contains("--file"), "{cmd}");
        }
        let corrida = de_mutacion
            .iter()
            .find(|c| c.contains("--output /salida/mutants"))
            .expect("hay una corrida");
        assert!(corrida.contains(" -F "), "{corrida}");
        assert!(corrida.contains("src/protocolo\\.rs:2:1:"), "{corrida}");
    }

    #[test]
    fn mutacion_sin_archivo_acotado_no_lleva_file() {
        // Control: sin el ámbito, los mismos comandos salen sin `--file`.
        let home = tempfile::tempdir().expect("home");
        let cmds = comandos_de_pruebas(home.path());
        let de_mutacion: Vec<&String> = cmds
            .iter()
            .filter(|c| c.contains("cargo mutants"))
            .collect();
        assert!(de_mutacion.len() >= 2, "listado y corrida: {cmds:?}");
        for cmd in &de_mutacion {
            assert!(!cmd.contains("--file"), "{cmd}");
        }
    }

    // Punto 4: Pruebas calibra con `evaluar_con` real. La muestra repartida llega a mutantes con test.

    /// Listado de la prueba: 60 mutantes de `src/otro.rs` que ningún test llama, y luego 20 de `leer_numero`.
    fn listado_de_prueba() -> Vec<String> {
        let otros =
            (1..=60).map(|i| format!("src/otro.rs:{i}:1: replace funcion_{i} -> u32 with 0"));
        let protocolo = (0..20).map(|k| {
            format!("src/protocolo.rs:2:1: replace leer_numero -> Result<u32, ParseIntError> with Ok({k})")
        });
        otros.chain(protocolo).collect()
    }

    /// Escapa como `escapar_regex` de `mutacion.rs`. El `-F` de la sonda usa esta misma regla.
    fn escapar_como_f(texto: &str) -> String {
        let mut escapado = String::new();
        for c in texto.chars() {
            if "\\.+*?()|[]{}^$".contains(c) {
                escapado.push('\\');
            }
            escapado.push(c);
        }
        escapado
    }

    /// Nombres que pide una corrida: los de su `-F` `^(?:a|b)$`, comparados escapados. Sin `-F`, todos.
    fn nombres_pedidos(cmd: &str, listado: &[String]) -> Vec<String> {
        let Some(inicio) = cmd.find(" -F '") else {
            return listado.to_vec();
        };
        let resto = &cmd[inicio + " -F '".len()..];
        let regex = &resto[..resto.find('\'').expect("cierra el -F")];
        let cuerpo = regex
            .strip_prefix("^(?:")
            .and_then(|r| r.strip_suffix(")$"))
            .expect("forma ^(?:...)$");
        // Ningún nombre del listado tiene `|`. Partir por `|` da las alternativas.
        let alternativas: Vec<&str> = cuerpo.split('|').collect();
        listado
            .iter()
            .filter(|n| alternativas.contains(&escapar_como_f(n).as_str()))
            .cloned()
            .collect()
    }

    /// Verdadero si un test que llama a `leer_numero` aún tiene asserts en la copia.
    fn test_de_leer_numero_con_asserts(repo: &Path) -> bool {
        fs::read_dir(repo.join("tests"))
            .expect("carpeta tests de la copia")
            .filter_map(Result::ok)
            .any(|e| {
                let texto = fs::read_to_string(e.path()).unwrap_or_default();
                texto.contains("leer_numero")
                    && texto.contains("assert")
                    && !texto.contains("#[ignore]")
            })
    }

    /// Ejecutor falso de `cargo mutants` que responde según el `-F` que recibe, como la herramienta real.
    /// Un mutante de `src/protocolo.rs` muere solo si su test aún tiene asserts y no está apagado con `#[ignore]`.
    struct MutantesSegunFiltro {
        repo: PathBuf,
        pedidos: std::sync::Arc<Mutex<Vec<Vec<String>>>>,
    }

    impl EjecutorHerramienta for MutantesSegunFiltro {
        fn ejecutar(&self, cmd: &str) -> Result<SalidaHerramienta, ErrorOraculo> {
            let mut salida = SalidaHerramienta::default();
            let listado = listado_de_prueba();
            if crate::oracle::mutacion::es_comando_de_listado(cmd) {
                let items: Vec<serde_json::Value> =
                    listado.iter().map(|n| json!({"name": n})).collect();
                let texto = serde_json::Value::Array(items).to_string();
                salida.archivos.insert("listado.json".into(), texto);
                return Ok(salida);
            }
            if crate::oracle::mutacion::es_comando_de_mutacion(cmd) {
                let pedidos = nombres_pedidos(cmd, &listado);
                self.pedidos.lock().expect("lock").push(pedidos.clone());
                let con_asserts = test_de_leer_numero_con_asserts(&self.repo);
                let mut outcomes = vec![json!({"scenario": "Baseline", "summary": "Success"})];
                for nombre in &pedidos {
                    let archivo = nombre.split(':').next().unwrap_or_default();
                    let linea: u32 = nombre
                        .split(':')
                        .nth(1)
                        .and_then(|l| l.parse().ok())
                        .expect("línea del nombre");
                    let vivo = archivo == "src/protocolo.rs" && !con_asserts;
                    let estado = if vivo { "MissedMutant" } else { "CaughtMutant" };
                    let mutante = json!({
                        "name": nombre,
                        "file": archivo,
                        "span": {"start": {"line": linea, "column": 1}},
                    });
                    let mut resultado = json!({"scenario": {"Mutant": mutante}, "summary": estado});
                    if archivo == "src/protocolo.rs" {
                        resultado["log_path"] = json!(LOG_DE_PROTOCOLO);
                    }
                    outcomes.push(resultado);
                }
                let reporte = json!({"total_mutants": pedidos.len(), "outcomes": outcomes});
                salida.archivos.insert(
                    crate::oracle::mutacion::ARCHIVO_OUTCOMES.into(),
                    reporte.to_string(),
                );
                salida.archivos.insert(
                    crate::oracle::mutacion::ARCHIVO_TESTS_FALLIDOS.into(),
                    TESTS_FALLIDOS_DE_PROTOCOLO.into(),
                );
                return Ok(salida);
            }
            HerramientasSanas.ejecutar(cmd)
        }
    }

    /// Punto 4: Pruebas con `evaluar_con` real. La base muestra un mutante de `protocolo.rs` y su AssertBorrado aplica.
    #[test]
    fn calibra_pruebas_con_evaluar_con_real_aplica_el_defecto_en_la_muestra_repartida() {
        let home = tempfile::tempdir().expect("home");
        let carpeta = carpeta_sin_red(home.path());
        fs::write(
            carpeta.join("repo-bueno/tests/protocolo.rs"),
            TEST_DE_LEER_NUMERO,
        )
        .expect("test de leer_numero");
        // Cuatro mutantes de muestra, repartidos sobre los 80 del listado.
        tarea_en(
            &carpeta,
            "\n[calibracion]\nrepo = \"repo-bueno\"\n\n[pruebas]\nmutantes_max = 4\nminutos_max = 20\n",
        );
        let log_pedidos = std::sync::Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
        let fabrica = |p: &crate::oracle::Preparada| -> Box<dyn EjecutorHerramienta> {
            Box::new(MutantesSegunFiltro {
                repo: p.repo.clone(),
                pedidos: log_pedidos.clone(),
            })
        };
        let rubricas = crate::oracle::rubrica::cargar_embebidas().expect("rúbricas");
        let calibracion = Calibraciones::cargar(home.path()).expect("calibración");
        let evaluador = |tarea: &Tarea, repo: &Path, o: &OpcionesOraculo| {
            let deps = crate::oracle::Dependencias {
                correr: &correr_sin_contenedores,
                herramientas: &fabrica,
                juez: None,
                modelo_juez: "",
                juez_config: None,
                calibracion: &calibracion,
                rubricas: &rubricas,
                reglas: crate::config::ReglasDecision::default(),
                redactor: None,
                avisos: Vec::new(),
                podman: &PodmanSinUso,
                escenarios: &FabricaSinContenedoresCal,
                revisor: None,
            };
            let con_home = OpcionesOraculo {
                home: Some(home.path().to_path_buf()),
                ..o.clone()
            };
            crate::oracle::evaluar_con(repo, tarea, &con_home, deps)
        };
        let calibrada = calibrar_tarea_con_lector(
            home.path(),
            "calibra-fixture",
            "pruebas",
            2,
            42,
            None,
            None,
            &evaluador,
            &digest_falso,
        )
        .expect("calibra Pruebas");
        let casos = renglones_guardados(&calibrada);
        let con_defecto: Vec<&CasoGuardado> = casos
            .iter()
            .filter(|c| c.defecto.as_deref() == Some("assert_borrado"))
            .collect();
        assert!(!con_defecto.is_empty(), "hay un AssertBorrado: {casos:?}");
        // El defecto aplica: ningún caso queda no aplicable.
        let no_aplicables: Vec<&str> = con_defecto
            .iter()
            .filter_map(|c| c.no_aplicable.as_deref())
            .collect();
        assert!(
            no_aplicables.is_empty(),
            "el AssertBorrado no debe quedar no aplicable: {no_aplicables:?}"
        );
        // Cada caso aplicado detecta el mutante que vive sin asserts.
        for caso in &con_defecto {
            assert!(
                caso.detectado,
                "caso {} sin detectar: {:?}",
                caso.caso, caso.motivo
            );
            assert!(
                caso.motivo
                    .as_deref()
                    .is_some_and(|m| m.starts_with("mutante_vivo:src/protocolo.rs:")),
                "motivo del caso {}: {:?}",
                caso.caso,
                caso.motivo
            );
        }
        // La muestra repartida de la base incluye un mutante de `protocolo.rs`.
        let pedidos = log_pedidos.lock().expect("lock");
        assert!(
            pedidos
                .first()
                .is_some_and(|p| p.iter().any(|n| n.starts_with("src/protocolo.rs:"))),
            "la muestra de la base: {pedidos:?}"
        );
    }

    /// Requisito con `prueba` como única prueba.
    fn requisito_con_prueba(id: &str, prueba: &str) -> crate::oracle::tarea::Requisito {
        crate::oracle::tarea::Requisito {
            id: id.into(),
            titulo: format!("Título de {id}"),
            seccion: String::new(),
            peso: 1,
            pruebas: vec![prueba.into()],
            bordes: Vec::new(),
            escenarios: Vec::new(),
            criterios: Vec::new(),
            modulos: Vec::new(),
        }
    }

    /// Resultados de las suites: `pasa` pasa y `inestables` varía entre corridas.
    fn resultados_con_inestables(
        pasa: &[&str],
        inestables: &[&str],
    ) -> crate::oracle::requisitos::ResultadosTests {
        crate::oracle::requisitos::ResultadosTests {
            tests: pasa
                .iter()
                .map(|t| (t.to_string(), crate::oracle::junit::ResultadoTest::Pasa))
                .collect(),
            inestables: inestables.iter().map(|t| t.to_string()).collect(),
            tasas: BTreeMap::new(),
        }
    }

    #[test]
    fn hallazgo_de_test_ruidoso_no_detecta_en_completitud() {
        // `t::a` pasa en la base y es inestable en el limpio: es ruidoso. Su hallazgo no cuenta.
        let reqs = [requisito_con_prueba("R1", "t::a")];
        let r = resultados_con_inestables(&[], &["t::a"]);
        let base = Veredicto {
            puntajes: vec![puntaje(Dimension::Completitud, 1.0)],
            ..Veredicto::default()
        };
        let limpio = Veredicto {
            puntajes: vec![puntaje(Dimension::Completitud, 1.0)],
            inestables: vec!["t::a".into()],
            hallazgos: crate::oracle::requisitos::hallazgos_inestables(&reqs, &r),
            ..Veredicto::default()
        };
        let mut casos = vec![Caso::nuevo(1, None, limpio)];
        finalizar_casos(
            &base,
            Dimension::Completitud,
            &inyectar::de_dimension(Dimension::Completitud),
            &[],
            &[],
            &mut casos,
        );
        assert!(
            !casos[0].detectado,
            "el hallazgo de un test ruidoso no cuenta: {:?}",
            casos[0].motivo
        );
    }

    #[test]
    fn hallazgo_de_test_que_no_es_ruidoso_detecta_en_completitud() {
        // `t::c` no cambia de estado entre la base y el limpio: no es ruidoso. Su hallazgo nuevo cuenta.
        let base = Veredicto {
            puntajes: vec![puntaje(Dimension::Completitud, 1.0)],
            ..Veredicto::default()
        };
        let limpio = Veredicto {
            puntajes: vec![puntaje(Dimension::Completitud, 1.0)],
            hallazgos: vec![hallazgo_de_completitud("h-t-c", "t::c")],
            ..Veredicto::default()
        };
        let mut casos = vec![Caso::nuevo(1, None, limpio)];
        finalizar_casos(
            &base,
            Dimension::Completitud,
            &inyectar::de_dimension(Dimension::Completitud),
            &[],
            &[],
            &mut casos,
        );
        assert!(casos[0].detectado, "un hallazgo nuevo sin ruido sí cuenta");
    }

    #[test]
    fn calibra_fila_guarda_la_lista_de_ruidosos() {
        // `t_var` falla solo en los limpios: varía entre la base y los limpios, así que es ruidoso.
        let base = veredicto_base();
        let fila = calibrar(
            Path::new(FIXTURE),
            &base,
            |limpia, _, base| {
                let mut v = if limpia { base.clone() } else { hundido(base) };
                if limpia {
                    v.inestables = vec!["t_var".into()];
                }
                v
            },
            20,
        );
        assert!(
            fila.ruidosos.contains(&"oculto:t_var".to_string()),
            "{:?}",
            fila.ruidosos
        );
    }

    #[test]
    fn fila_sin_ruidosos_carga_con_lista_vacia() {
        let fila = fila("memora", Dimension::Seguridad, 1.0, Some(0.95));
        let mut vieja = serde_json::to_value(&fila).expect("serializa");
        vieja.as_object_mut().expect("objeto").remove("ruidosos");
        let leida: Fila = serde_json::from_value(vieja).expect("un JSON viejo parsea");
        assert!(leida.ruidosos.is_empty());
    }

    /// Hallazgo de Completitud con `id` y `cita`.
    fn hallazgo_de_completitud(id: &str, cita: &str) -> Hallazgo {
        Hallazgo {
            dimension: Dimension::Completitud,
            severidad: 2,
            archivo: String::new(),
            linea: 0,
            cita: cita.into(),
            detalle: String::new(),
            fuente: Fuente::Sonda("test".into()),
            id: id.into(),
            impacto: vec![],
            previo: false,
        }
    }

    #[test]
    fn motivo_hallazgo_nuevo_nombra_la_cita_que_disparo() {
        let base = Veredicto {
            puntajes: vec![puntaje(Dimension::Completitud, 1.0)],
            ..Veredicto::default()
        };
        let mut veredicto = base.clone();
        veredicto
            .hallazgos
            .push(hallazgo_de_completitud("h-nuevo", "t::nuevo"));
        assert_eq!(
            motivo_de_deteccion(&base, &veredicto, Dimension::Completitud, &BTreeSet::new())
                .as_deref(),
            Some("hallazgo_nuevo:t::nuevo"),
        );
    }

    /// Puntaje de `dimension` que la tarea no pide: `valor` 0 y `no_aplica` puesto.
    fn no_aplica_de(dimension: Dimension, items: Vec<NivelItem>) -> Puntaje {
        Puntaje {
            valor: 0.0,
            items,
            no_aplica: Some("la tarea no pide la dimensión".into()),
            ..puntaje(dimension, 0.0)
        }
    }

    #[test]
    fn motivo_de_deteccion_no_aplica_con_valor_cero_no_detecta() {
        // Seguridad no tiene juez ni exige tests malos. La base mide 1.0 y el caso no pide la dimensión.
        let base = Veredicto {
            puntajes: vec![puntaje(Dimension::Seguridad, 1.0)],
            ..Veredicto::default()
        };
        let veredicto = Veredicto {
            puntajes: vec![no_aplica_de(Dimension::Seguridad, vec![])],
            ..Veredicto::default()
        };
        assert_eq!(
            motivo_de_deteccion(&base, &veredicto, Dimension::Seguridad, &BTreeSet::new()),
            None,
        );
    }

    #[test]
    fn global_no_cuenta_el_puntaje_con_no_aplica_aunque_este_calibrado() {
        let puntajes = vec![
            Puntaje {
                calibrada: true,
                ..puntaje(Dimension::Seguridad, 0.9)
            },
            Puntaje {
                calibrada: true,
                ..no_aplica_de(Dimension::Diseno, vec![])
            },
        ];
        let global = global_de(&puntajes).expect("hay una calibrada con valor");
        assert!((global - 0.9).abs() < 1e-6, "{global}");
    }

    #[test]
    fn motivo_con_juez_no_aplica_no_detecta_aunque_el_item_baje() {
        // La base tiene el ítem en 3. El caso lo pone en 0, pero la dimensión no se pide.
        let base = diseno_con(&[(ITEM_MODULARIDAD, 3)]);
        let mut veredicto = diseno_con(&[(ITEM_MODULARIDAD, 0)]);
        veredicto.puntajes[0].valor = 0.0;
        veredicto.puntajes[0].no_aplica = Some("la tarea no pide diseño".into());
        let caso = Caso::nuevo(1, None, veredicto);
        assert_eq!(
            motivo_con_juez(
                &base,
                &caso,
                Dimension::Diseno,
                Some(ITEM_MODULARIDAD),
                None
            ),
            None,
        );
    }

    #[test]
    fn mutante_vivo_no_aplica_no_detecta_aunque_el_hallazgo_coincida() {
        // El hallazgo coincide con un mutante muerto de la base. Sin puntaje pedido, no cuenta.
        let base = pruebas_con(1.0, vec![]);
        let muertos = vec![muerto_de_base("src/lib.rs", "reemplaza suma -> 0")];
        let mut veredicto =
            pruebas_con(0.0, vec![mutante_vivo("src/lib.rs", "reemplaza suma -> 0")]);
        veredicto.puntajes[0].no_aplica = Some("la tarea no pide pruebas".into());
        assert_eq!(
            motivo_de_mutante_vivo(
                &base,
                &veredicto,
                Dimension::Pruebas,
                &muertos,
                &BTreeSet::new(),
            ),
            None,
        );
    }

    #[test]
    fn detecta_item_no_aplica_no_detecta_aunque_el_nivel_baje() {
        // Diseño con juez: una baja de 3 niveles cuenta, salvo que la dimensión no se pida.
        let base = diseno_con(&[(ITEM_MODULARIDAD, 3)]);
        let mut veredicto = diseno_con(&[(ITEM_MODULARIDAD, 0)]);
        veredicto.puntajes[0].valor = 0.0;
        veredicto.puntajes[0].no_aplica = Some("la tarea no pide diseño".into());
        assert_eq!(
            detecta_item(
                &base,
                &veredicto,
                Dimension::Diseno,
                ITEM_MODULARIDAD,
                true,
                &BTreeSet::new(),
            ),
            Some(false),
        );
    }

    const ITEM_MODULARIDAD: &str = "diseno.modularidad";
    const ITEM_ROBUSTEZ: &str = "diseno.robustez";
    const ITEM_ERRORES: &str = "diseno.errores";
    const ITEM_OPERABILIDAD: &str = "diseno.operabilidad";

    /// Veredicto de Diseño con `items` del juez y valor 1.
    fn diseno_con(items: &[(&str, u8)]) -> Veredicto {
        Veredicto {
            puntajes: vec![Puntaje {
                items: items
                    .iter()
                    .map(|(item, nivel)| NivelItem {
                        item: (*item).into(),
                        nivel: *nivel,
                        evidencia: vec![],
                        fuente: Fuente::Juez {
                            modelo: "deepseek-reasoner".into(),
                        },
                    })
                    .collect(),
                ..puntaje(Dimension::Diseno, 1.0)
            }],
            ..Veredicto::default()
        }
    }

    /// Nivel alterno de la base: el juicio `k` pone `bajo` si `k` es par y `alto` si es impar.
    fn alterno(k: usize, bajo: u8, alto: u8) -> u8 {
        if k.is_multiple_of(2) { bajo } else { alto }
    }

    #[test]
    fn calibra_item_del_juez_que_alterna_en_la_base_queda_inestable_y_fuera_de_la_medicion() {
        let (_t, tarea) = tarea_prueba();
        let juicios = AtomicUsize::new(0);
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            if matches!(tipo, TipoCaso::Base | TipoCaso::BaseRepetida) {
                let k = juicios.fetch_add(1, Ordering::SeqCst);
                let nivel = alterno(k, 0, 2);
                return Ok(diseno_con(&[(ITEM_MODULARIDAD, nivel), (ITEM_ROBUSTEZ, 3)]));
            }
            Ok(diseno_con(&[(ITEM_MODULARIDAD, 0), (ITEM_ROBUSTEZ, 3)]))
        };
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Diseno,
            6,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        let fila = medida.fila.expect("hay fila");
        assert_eq!(fila.inestables, vec![ITEM_MODULARIDAD.to_string()]);
        assert!(!medida.casos.is_empty(), "hay casos medidos");
        for caso in &medida.casos {
            assert!(
                !caso.niveles_base.contains_key(ITEM_MODULARIDAD),
                "caso {}",
                caso.indice
            );
        }
    }

    #[test]
    fn calibra_casos_ven_los_inestables_de_la_base_y_la_base_no() {
        let (_t, tarea) = tarea_prueba();
        let juicios = AtomicUsize::new(0);
        let vistos: Mutex<Vec<(String, Vec<String>)>> = Mutex::new(Vec::new());
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            let excluidos = crate::oracle::inestables_de_calibracion();
            vistos
                .lock()
                .expect("lock")
                .push((format!("{tipo:?}"), excluidos));
            if matches!(tipo, TipoCaso::Base | TipoCaso::BaseRepetida) {
                // Robustez y operabilidad varían 3 niveles entre los tres juicios: ambos quedan inestables.
                let k = juicios.fetch_add(1, Ordering::SeqCst);
                let nivel = alterno(k, 0, 3);
                return Ok(diseno_con(&[
                    (ITEM_MODULARIDAD, 3),
                    (ITEM_ROBUSTEZ, nivel),
                    (ITEM_OPERABILIDAD, nivel),
                    (ITEM_ERRORES, 2),
                ]));
            }
            Ok(diseno_con(&[
                (ITEM_MODULARIDAD, 3),
                (ITEM_ROBUSTEZ, 3),
                (ITEM_OPERABILIDAD, 3),
                (ITEM_ERRORES, 2),
            ]))
        };
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Diseno,
            6,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        let fila = medida.fila.expect("hay fila");
        let esperados = vec![ITEM_OPERABILIDAD.to_string(), ITEM_ROBUSTEZ.to_string()];
        assert_eq!(
            fila.inestables, esperados,
            "la fila nombra los dos inestables"
        );
        let vistos = vistos.into_inner().expect("sin envenenar");
        assert!(
            vistos.iter().any(|(q, _)| q.starts_with("Limpio")),
            "hay limpios"
        );
        assert!(
            vistos.iter().any(|(q, _)| q.starts_with("Defecto")),
            "hay defectos"
        );
        for (quien, excluidos) in &vistos {
            if quien.starts_with("Base") {
                assert!(
                    excluidos.is_empty(),
                    "{quien} se evalúa sin exclusiones: {excluidos:?}"
                );
            } else {
                assert_eq!(
                    excluidos, &esperados,
                    "{quien} ve los inestables de la base"
                );
            }
        }
    }

    #[test]
    fn calibra_dimension_inestable_no_mide_casos_y_no_califica() {
        let (_t, tarea) = tarea_prueba();
        let llamadas = AtomicUsize::new(0);
        let evaluador = |_: &Path, _: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            let k = llamadas.fetch_add(1, Ordering::SeqCst);
            let nivel = alterno(k, 0, 2);
            Ok(diseno_con(&[
                (ITEM_MODULARIDAD, nivel),
                (ITEM_ROBUSTEZ, nivel),
                (ITEM_ERRORES, nivel),
            ]))
        };
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Diseno,
            6,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        // Tres juicios de la base y ningún caso: los ítems inestables pesan 8 de 13.
        assert_eq!(llamadas.load(Ordering::SeqCst), 3);
        assert!(medida.casos.is_empty());
        let fila = medida.fila.expect("hay fila");
        assert_eq!(fila.n, 0);
        assert_eq!(
            fila.inestables,
            vec![
                ITEM_ERRORES.to_string(),
                ITEM_MODULARIDAD.to_string(),
                ITEM_ROBUSTEZ.to_string()
            ]
        );
        let motivo = fila.inestable.clone().expect("motivo");
        assert_eq!(fila.no_aplica, None, "una inestable no va a no_aplica");
        assert!(motivo.starts_with("inestable en esta tarea"), "{motivo}");
        assert!(motivo.contains(ITEM_MODULARIDAD), "{motivo}");
        let home = tempfile::tempdir().expect("home");
        let hash = fila.tarea_hash.clone().unwrap_or_default();
        let c = Calibraciones {
            v: VERSION,
            filas: vec![fila.clone()],
        };
        let version = c.version_en(home.path(), &fila.tarea, &hash, Dimension::Diseno);
        assert!(version.tareas.is_empty(), "no califica");
    }

    #[test]
    fn calibra_dimension_inestable_va_a_inestable_y_no_a_no_aplica() {
        let (_t, tarea) = tarea_prueba();
        let llamadas = AtomicUsize::new(0);
        let evaluador = |_: &Path, _: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            let k = llamadas.fetch_add(1, Ordering::SeqCst);
            let nivel = alterno(k, 0, 2);
            Ok(diseno_con(&[
                (ITEM_MODULARIDAD, nivel),
                (ITEM_ROBUSTEZ, nivel),
                (ITEM_ERRORES, nivel),
            ]))
        };
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Diseno,
            6,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        let fila = medida.fila.expect("hay fila");
        let motivo = fila.inestable.as_deref().expect("la fila es inestable");
        assert!(motivo.contains(ITEM_MODULARIDAD), "{motivo}");
        assert_eq!(fila.no_aplica, None, "{fila:?}");
    }

    #[test]
    fn calibra_base_sin_items_del_juez_se_juzga_una_sola_vez() {
        // Sin modelo de juez, la base no trae ítems del juez: no hay juicios que repetir.
        let (_t, tarea) = tarea_prueba();
        let bases = AtomicUsize::new(0);
        let repetidas = AtomicUsize::new(0);
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            match tipo {
                TipoCaso::Base => {
                    bases.fetch_add(1, Ordering::SeqCst);
                }
                TipoCaso::BaseRepetida => {
                    repetidas.fetch_add(1, Ordering::SeqCst);
                }
                _ => {}
            }
            Ok(veredicto_de(Dimension::Diseno, 1.0, None))
        };
        calibrar_medida_con_hilos(
            &tarea,
            Dimension::Diseno,
            2,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        assert_eq!(bases.load(Ordering::SeqCst), 1, "la base se juzga una vez");
        assert_eq!(
            repetidas.load(Ordering::SeqCst),
            0,
            "sin juez no hay repeticiones"
        );
    }

    #[test]
    fn calibra_limpio_que_baja_dos_niveles_en_item_inestable_no_es_falsa_alarma() {
        let (_t, tarea) = tarea_prueba();
        let juicios = AtomicUsize::new(0);
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            if matches!(tipo, TipoCaso::Base | TipoCaso::BaseRepetida) {
                let k = juicios.fetch_add(1, Ordering::SeqCst);
                let nivel = alterno(k, 2, 0);
                return Ok(diseno_con(&[(ITEM_MODULARIDAD, nivel), (ITEM_ROBUSTEZ, 3)]));
            }
            // Las copias bajan el ítem inestable de 2 a 0, respecto del primer juicio.
            Ok(diseno_con(&[(ITEM_MODULARIDAD, 0), (ITEM_ROBUSTEZ, 3)]))
        };
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Diseno,
            6,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        let limpios: Vec<&Caso> = medida.casos.iter().filter(|c| !c.es_defecto).collect();
        assert!(!limpios.is_empty(), "hay limpios medidos");
        for caso in limpios {
            assert!(!caso.detectado, "caso {}: no es falsa alarma", caso.indice);
            assert!(
                !caso.niveles_base.contains_key(ITEM_MODULARIDAD),
                "caso {}",
                caso.indice
            );
        }
    }

    #[test]
    fn calibra_dimension_solo_de_sondas_mide_la_base_una_vez() {
        let (_t, tarea) = tarea_prueba();
        let base_llamadas = AtomicUsize::new(0);
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            if matches!(tipo, TipoCaso::Base | TipoCaso::BaseRepetida) {
                base_llamadas.fetch_add(1, Ordering::SeqCst);
            }
            Ok(veredicto_base())
        };
        calibrar_medida_con_hilos(
            &tarea,
            Dimension::Seguridad,
            2,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        assert_eq!(base_llamadas.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn fila_sin_inestables_en_el_json_se_lee_vacia() {
        let mut json = serde_json::to_value(fila_de_prueba("t", 1.0)).expect("serializa");
        json.as_object_mut().expect("objeto").remove("inestables");
        let fila: Fila = serde_json::from_value(json).expect("lee");
        assert!(fila.inestables.is_empty());
    }

    /// Listado de dos mutantes de `src/a.rs`, como lo deja `cargo mutants --list --json`.
    const LISTADO_DOS: &str = r#"[{"name":"src/a.rs:1:1: replace x -> u8 with 0"},{"name":"src/a.rs:2:1: replace y -> u8 with 1"}]"#;
    /// Base: `x` lo caza y `y` se escapa.
    const MUTANTES_BASE: &str = r#"{"total_mutants":2,"outcomes":[{"scenario":"Baseline","summary":"Success"},{"scenario":{"Mutant":{"name":"src/a.rs:1:1: replace x -> u8 with 0","file":"src/a.rs","span":{"start":{"line":1}}}},"summary":"CaughtMutant"},{"scenario":{"Mutant":{"name":"src/a.rs:2:1: replace y -> u8 with 1","file":"src/a.rs","span":{"start":{"line":2}}}},"summary":"MissedMutant"}]}"#;
    /// Defecto: `x` ya no lo caza. Es un mutante que cambió y no es el elegido.
    const MUTANTES_DEFECTO: &str = r#"{"total_mutants":2,"outcomes":[{"scenario":"Baseline","summary":"Success"},{"scenario":{"Mutant":{"name":"src/a.rs:1:1: replace x -> u8 with 0","file":"src/a.rs","span":{"start":{"line":1}}}},"summary":"MissedMutant"},{"scenario":{"Mutant":{"name":"src/a.rs:2:1: replace y -> u8 with 1","file":"src/a.rs","span":{"start":{"line":2}}}},"summary":"MissedMutant"}]}"#;

    /// Ejecutor de cargo-mutants que responde el listado y `outcomes` como reporte de la corrida.
    struct MutacionFalsa {
        outcomes: &'static str,
    }

    impl EjecutorHerramienta for MutacionFalsa {
        fn ejecutar(&self, cmd: &str) -> Result<SalidaHerramienta, ErrorOraculo> {
            let mut salida = SalidaHerramienta::default();
            if cmd.contains("--list") {
                salida
                    .archivos
                    .insert("listado.json".into(), LISTADO_DOS.into());
            } else if !cmd.starts_with("command -v") {
                salida
                    .archivos
                    .insert(ARCHIVO_OUTCOMES.into(), self.outcomes.into());
            }
            Ok(salida)
        }
    }

    #[test]
    fn calibra_caso_con_un_mutante_que_cambia_queda_ruidoso() {
        let (_t, tarea) = tarea_prueba();
        // Base y limpios miden `MUTANTES_BASE`; cada caso con defecto mide `MUTANTES_DEFECTO`.
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            let outcomes = match tipo {
                TipoCaso::Defecto(_) => MUTANTES_DEFECTO,
                _ => MUTANTES_BASE,
            };
            let _ = crate::oracle::mutacion::sonda_mutacion(&MutacionFalsa { outcomes }, &tarea);
            Ok(diseno_con(&[(ITEM_MODULARIDAD, 3), (ITEM_ROBUSTEZ, 3)]))
        };
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Diseno,
            4,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        let con_defecto = medida
            .casos
            .iter()
            .find(|c| c.es_defecto)
            .expect("hay un caso con defecto");
        let guardado = CasoGuardado::de(con_defecto);
        let esperado = vec!["src/a.rs:1:1: replace x -> u8 with 0".to_string()];
        assert_eq!(guardado.mutantes_cambiados, esperado);
        assert!(guardado.ruidoso, "{guardado:?}");
        assert_eq!(guardado.mutantes.len(), 2, "{:?}", guardado.mutantes);
        let limpio = medida
            .casos
            .iter()
            .find(|c| !c.es_defecto)
            .expect("hay un caso limpio");
        assert!(
            limpio.mutantes_cambiados.is_empty(),
            "{:?}",
            limpio.mutantes_cambiados
        );
    }

    #[test]
    fn calibra_caso_guarda_el_filtro_de_su_mutacion() {
        let (_t, tarea) = tarea_prueba();
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            let outcomes = match tipo {
                TipoCaso::Defecto(_) => MUTANTES_DEFECTO,
                _ => MUTANTES_BASE,
            };
            let _ = crate::oracle::mutacion::sonda_mutacion(&MutacionFalsa { outcomes }, &tarea);
            Ok(diseno_con(&[(ITEM_MODULARIDAD, 3), (ITEM_ROBUSTEZ, 3)]))
        };
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Diseno,
            4,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        let con_defecto = medida
            .casos
            .iter()
            .find(|c| c.es_defecto)
            .expect("hay un caso con defecto");
        let guardado = CasoGuardado::de(con_defecto);
        assert!(
            guardado.filtro.starts_with(" -F '^(?:"),
            "el filtro del caso: {:?}",
            guardado.filtro
        );
        assert!(
            guardado.filtro.contains("replace x -> u8 with 0"),
            "el filtro nombra el mutante medido: {:?}",
            guardado.filtro
        );
    }

    #[test]
    fn calibra_caso_viejo_sin_filtro_lee_vacio() {
        let caso = Caso::nuevo(0, None, Veredicto::default());
        let mut vieja = serde_json::to_value(CasoGuardado::de(&caso)).expect("serializa");
        vieja.as_object_mut().expect("objeto").remove("filtro");
        let leido: CasoGuardado = serde_json::from_value(vieja).expect("un JSON viejo parsea");
        assert!(leido.filtro.is_empty(), "{:?}", leido.filtro);
    }

    #[test]
    fn calibra_fila_cuenta_los_casos_ruidosos_sin_mover_las_metricas() {
        let (_t, tarea) = tarea_prueba();
        let limpio = Caso::nuevo(1, None, Veredicto::default());
        let mut ruidoso = Caso::nuevo(3, None, Veredicto::default());
        ruidoso.mutantes_cambiados = vec!["src/a.rs:1:1: replace x -> u8 with 0".into()];
        let fila = fila_de(
            &tarea,
            Dimension::Diseno,
            42,
            &[limpio, ruidoso],
            &[],
            0,
            false,
        );
        assert_eq!(fila.casos_ruidosos, 1);
        assert_eq!(
            (fila.n, fila.limpios),
            (2, 2),
            "el caso ruidoso sigue contando"
        );
        assert_eq!(fila.especificidad, Some(1.0));
    }

    #[test]
    fn calibra_caso_guardado_viejo_carga_sin_los_campos_de_mutacion() {
        let caso = Caso::nuevo(0, None, Veredicto::default());
        let mut vieja = serde_json::to_value(CasoGuardado::de(&caso)).expect("serializa");
        let objeto = vieja.as_object_mut().expect("objeto");
        for clave in [
            "mutantes",
            "mutantes_cambiados",
            "mutantes_explicados",
            "ruidoso",
        ] {
            objeto.remove(clave);
        }
        let leido: CasoGuardado = serde_json::from_value(vieja).expect("un JSON viejo parsea");
        assert!(leido.mutantes.is_empty());
        assert!(leido.mutantes_cambiados.is_empty());
        assert!(leido.mutantes_explicados.is_empty());
        assert!(!leido.ruidoso);
    }

    #[test]
    fn calibra_fila_vieja_sin_casos_ruidosos_lee_cero() {
        let fila = fila("memora", Dimension::Seguridad, 1.0, Some(0.95));
        let mut vieja = serde_json::to_value(&fila).expect("serializa");
        vieja
            .as_object_mut()
            .expect("objeto")
            .remove("casos_ruidosos");
        let leida: Fila = serde_json::from_value(vieja).expect("un JSON viejo parsea");
        assert_eq!(leida.casos_ruidosos, 0);
    }

    /// Base con fase Test de 10 segundos: su plazo de mutantes sale de aquí (5 por 10 da 50).
    const BASE_CON_DURACION: &str = r#"{"total_mutants":2,"outcomes":[{"scenario":"Baseline","summary":"Success","phase_results":[{"phase":"Build","duration":3.0,"summary":"Success"},{"phase":"Test","duration":10.0,"summary":"Success"}]},{"scenario":{"Mutant":{"name":"src/a.rs:1:1: replace x -> u8 with 0","file":"src/a.rs","span":{"start":{"line":1}}}},"summary":"CaughtMutant"},{"scenario":{"Mutant":{"name":"src/a.rs:2:1: replace y -> u8 with 1","file":"src/a.rs","span":{"start":{"line":2}}}},"summary":"MissedMutant"}]}"#;

    /// Ejecutor de cargo-mutants que anota cada corrida de mutación con la etiqueta de su caso.
    struct MutacionAnotada<'a> {
        outcomes: &'static str,
        etiqueta: String,
        cmds: &'a Mutex<Vec<(String, String)>>,
    }

    impl EjecutorHerramienta for MutacionAnotada<'_> {
        fn ejecutar(&self, cmd: &str) -> Result<SalidaHerramienta, ErrorOraculo> {
            let mut salida = SalidaHerramienta::default();
            if cmd.contains("--list") {
                salida
                    .archivos
                    .insert("listado.json".into(), LISTADO_DOS.into());
            } else if !cmd.starts_with("command -v") {
                if crate::oracle::mutacion::es_comando_de_mutacion(cmd) {
                    self.cmds
                        .lock()
                        .expect("lock")
                        .push((self.etiqueta.clone(), cmd.to_string()));
                }
                salida
                    .archivos
                    .insert(ARCHIVO_OUTCOMES.into(), self.outcomes.into());
            }
            Ok(salida)
        }
    }

    #[test]
    fn calibra_casos_corren_con_plazo_fijo_y_la_base_sin_el() {
        let (_t, tarea) = tarea_prueba();
        let cmds: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            let outcomes = match tipo {
                TipoCaso::Base | TipoCaso::BaseRepetida => BASE_CON_DURACION,
                _ => MUTANTES_DEFECTO,
            };
            let ej = MutacionAnotada {
                outcomes,
                etiqueta: format!("{tipo:?}"),
                cmds: &cmds,
            };
            let _ = crate::oracle::mutacion::sonda_mutacion(&ej, &tarea);
            Ok(diseno_con(&[(ITEM_MODULARIDAD, 3), (ITEM_ROBUSTEZ, 3)]))
        };
        let medida = calibrar_medida_con_hilos(
            &tarea,
            Dimension::Diseno,
            4,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        let fila = medida.fila.expect("hay fila");
        assert_eq!(fila.plazo_mutantes, Some(50));
        let cmds = cmds.into_inner().expect("sin envenenar");
        let base: Vec<&String> = cmds
            .iter()
            .filter(|(e, _)| e == "Base" || e == "BaseRepetida")
            .map(|(_, c)| c)
            .collect();
        assert!(!base.is_empty(), "la base corrió su sonda");
        for cmd in base {
            assert!(!cmd.contains("--timeout"), "la base sin plazo: {cmd}");
        }
        let casos: Vec<&String> = cmds
            .iter()
            .filter(|(e, _)| e.starts_with("Limpio") || e.starts_with("Defecto"))
            .map(|(_, c)| c)
            .collect();
        assert!(!casos.is_empty(), "los casos corrieron su sonda");
        for cmd in casos {
            assert!(cmd.contains(" --timeout 50 "), "caso con plazo 50: {cmd}");
        }
    }

    /// Mutante que la base de `BASE_CON_DURACION` mata (`CaughtMutant`).
    const MUERTO_DE_LA_BASE: &str = "src/a.rs:1:1: replace x -> u8 with 0";
    /// Mutante que la base de `BASE_CON_DURACION` deja vivo (`MissedMutant`).
    const VIVO_DE_LA_BASE: &str = "src/a.rs:2:1: replace y -> u8 with 1";

    /// Corre la calibración con la base de `BASE_CON_DURACION` y anota cada corrida de mutación con su etiqueta.
    fn corridas_con_base_parcial() -> Vec<(String, String)> {
        let (_t, tarea) = tarea_prueba();
        let cmds: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
        let evaluador = |_: &Path, tipo: TipoCaso, _: Target| -> Result<Veredicto, ErrorOraculo> {
            let outcomes = match tipo {
                TipoCaso::Base | TipoCaso::BaseRepetida => BASE_CON_DURACION,
                _ => MUTANTES_DEFECTO,
            };
            let ej = MutacionAnotada {
                outcomes,
                etiqueta: format!("{tipo:?}"),
                cmds: &cmds,
            };
            let _ = crate::oracle::mutacion::sonda_mutacion(&ej, &tarea);
            Ok(diseno_con(&[(ITEM_MODULARIDAD, 3), (ITEM_ROBUSTEZ, 3)]))
        };
        calibrar_medida_con_hilos(
            &tarea,
            Dimension::Diseno,
            4,
            42,
            Path::new(FIXTURE),
            &evaluador,
            None,
            &Vec::new,
            &|| None,
            1,
            None,
            None,
        )
        .expect("mide");
        cmds.into_inner().expect("sin envenenar")
    }

    #[test]
    fn calibra_caso_con_defecto_corre_solo_los_muertos_de_la_base() {
        let cmds = corridas_con_base_parcial();
        let defectos: Vec<&(String, String)> = cmds
            .iter()
            .filter(|(e, _)| e.starts_with("Defecto"))
            .collect();
        assert!(!defectos.is_empty(), "los casos con defecto corrieron");
        for (etiqueta, cmd) in defectos {
            assert_eq!(
                crate::oracle::mutacion::pedidos_del_comando(cmd),
                Some(vec![MUERTO_DE_LA_BASE.to_string()]),
                "{etiqueta}: {cmd}"
            );
        }
    }

    #[test]
    fn calibra_caso_limpio_corre_solo_los_muertos_de_la_base() {
        let cmds = corridas_con_base_parcial();
        let limpios: Vec<&(String, String)> = cmds
            .iter()
            .filter(|(e, _)| e.starts_with("Limpio"))
            .collect();
        assert!(!limpios.is_empty(), "los casos limpios corrieron");
        for (etiqueta, cmd) in limpios {
            assert_eq!(
                crate::oracle::mutacion::pedidos_del_comando(cmd),
                Some(vec![MUERTO_DE_LA_BASE.to_string()]),
                "{etiqueta}: {cmd}"
            );
        }
    }

    #[test]
    fn calibra_base_corre_la_muestra_entera() {
        let cmds = corridas_con_base_parcial();
        let base: Vec<&(String, String)> = cmds
            .iter()
            .filter(|(e, _)| e == "Base" || e == "BaseRepetida")
            .collect();
        assert!(!base.is_empty(), "la base corrió su sonda");
        for (etiqueta, cmd) in base {
            assert_eq!(
                crate::oracle::mutacion::pedidos_del_comando(cmd),
                Some(vec![
                    MUERTO_DE_LA_BASE.to_string(),
                    VIVO_DE_LA_BASE.to_string()
                ]),
                "{etiqueta}: {cmd}"
            );
        }
    }

    #[test]
    fn calibra_fila_vieja_sin_plazo_mutantes_lee_none() {
        let fila = fila("memora", Dimension::Seguridad, 1.0, Some(0.95));
        let mut vieja = serde_json::to_value(&fila).expect("serializa");
        vieja
            .as_object_mut()
            .expect("objeto")
            .remove("plazo_mutantes");
        let leida: Fila = serde_json::from_value(vieja).expect("un JSON viejo parsea");
        assert_eq!(leida.plazo_mutantes, None);
    }

    #[test]
    fn calibra_fila_vieja_sin_duraciones_de_suite_lee_none() {
        let fila = fila("memora", Dimension::Seguridad, 1.0, Some(0.95));
        let mut vieja = serde_json::to_value(&fila).expect("serializa");
        let objeto = vieja.as_object_mut().expect("objeto");
        objeto.remove("duracion_contrato");
        objeto.remove("duracion_oculto");
        let leida: Fila = serde_json::from_value(vieja).expect("un JSON viejo parsea");
        assert_eq!(
            (leida.duracion_contrato, leida.duracion_oculto),
            (None, None)
        );
    }

    const EQUIVALENTE_DE_PRUEBA: &str = "\n[calibracion]\n\n[[calibracion.equivalentes]]\n\
        archivo = \"src/lib.rs\"\nlinea = 2\nedicion = \"true -> false\"\nmotivo = \"x\"\n";

    /// La fila cuenta las entradas de `[calibracion].equivalentes`: una entrada da 1.
    #[test]
    fn fila_cuenta_los_equivalentes_declarados() {
        let dir = tempfile::tempdir().expect("temporal");
        let tarea = tarea_en(dir.path(), EQUIVALENTE_DE_PRUEBA);
        let fila = fila_de(&tarea, Dimension::Funciona, 42, &[], &[], 0, false);
        assert_eq!(fila.equivalentes_excluidos, 1);
    }

    /// La fila de una dimensión no aplicable también cuenta sus equivalentes.
    #[test]
    fn fila_no_aplica_cuenta_los_equivalentes_declarados() {
        let dir = tempfile::tempdir().expect("temporal");
        let tarea = tarea_en(dir.path(), EQUIVALENTE_DE_PRUEBA);
        let fila = fila_no_aplica(&tarea, "hash", Dimension::Funciona, 42, "motivo");
        assert_eq!(fila.equivalentes_excluidos, 1);
    }

    /// Dos funciones con cuerpo en `Completitud`: `uno` (línea 1) es un equivalente declarado. Cada caso con
    /// defecto cae en `dos` (línea 5). El caso sobrante queda agotado y nunca elige `uno`, con cualquier semilla.
    #[test]
    fn equivalente_declarado_nunca_se_inyecta_y_el_sobrante_queda_agotado() {
        let repo = tempfile::tempdir().expect("temporal");
        std::fs::create_dir_all(repo.path().join("src")).expect("carpeta src");
        std::fs::write(
            repo.path().join("src/lib.rs"),
            "pub fn uno(x: u32) -> u32 {\n    x + 1\n}\n\npub fn dos(x: u32) -> u32 {\n    x * 2\n}\n",
        )
        .expect("escribe lib.rs");
        let base = veredicto_de(Dimension::Completitud, 1.0, None);
        let extra = "\n[calibracion]\n\n[[calibracion.equivalentes]]\n\
            archivo = \"src/lib.rs\"\nlinea = 1\nedicion = \"cuerpo vaciado\"\nmotivo = \"x\"\n";
        let dir_tarea = tempfile::tempdir().expect("temporal");
        let tarea = tarea_en(dir_tarea.path(), extra);
        let ev = evaluador_que_baja(repo.path(), &base);
        for semilla in 0..10u64 {
            let medida =
                medir_dimension(&tarea, Dimension::Completitud, repo.path(), 6, semilla, &ev);
            let lineas: Vec<u32> = medida
                .casos
                .iter()
                .filter_map(|c| c.inyeccion.as_ref().map(|i| i.linea))
                .collect();
            assert_eq!(lineas, vec![5], "semilla {semilla}: solo `dos` se inyecta");
            let agotados = medida
                .no_aplicables
                .iter()
                .filter(|no| no.motivo == MOTIVO_DISTINTOS_AGOTADOS)
                .count();
            assert_eq!(agotados, 2, "semilla {semilla}");
        }
    }

    /// Guarda de la regla del 20 %: 3 de 10 defectos sin veredicto está sobre el tope. No calibra, con los
    /// limpios y los detectados perfectos. Juez apagado: la cota de Wilson no es el motivo.
    #[test]
    fn oraculo_tres_defectos_sin_veredicto_de_diez_no_calibra() {
        let version = Version {
            defectos: 7,
            detectados: 7,
            defectos_sin_veredicto: 3,
            limpios: 10,
            limpios_con_veredicto: 10,
            limpios_bien: 10,
            tareas: vec!["t".into()],
            ..Version::default()
        };
        assert!(
            !version.calibrada(false),
            "3 de 10 defectos sin veredicto superan el 20 %"
        );
    }

    /// Guarda de la regla del 20 %: 2 de 10 defectos sin veredicto es el tope exacto. Calibra.
    #[test]
    fn oraculo_dos_defectos_sin_veredicto_de_diez_calibra() {
        let version = Version {
            defectos: 8,
            detectados: 8,
            defectos_sin_veredicto: 2,
            limpios: 10,
            limpios_con_veredicto: 10,
            limpios_bien: 10,
            tareas: vec!["t".into()],
            ..Version::default()
        };
        assert!(version.calibrada(false), "2 de 10 es el 20 %, en el tope");
    }

    #[test]
    fn oraculo_sin_limpios_con_veredicto_no_calibra() {
        let version = Version {
            defectos: 1,
            detectados: 1,
            tareas: vec!["t".into()],
            ..Version::default()
        };
        assert!(!version.calibrada(false), "0 de 0 limpios no prueba nada");
    }

    /// Guarda: el módulo de pruebas no llama a la versión que lee `ROOT_HOME`. Las cadenas van partidas
    /// con `concat!` para que este test no se encuentre a sí mismo.
    #[test]
    fn calibra_pruebas_no_leen_root_home_implicito() {
        const FUENTE: &str = include_str!("calibra.rs");
        let inicio = FUENTE
            .find(concat!("mod ", "tests"))
            .expect("el módulo de pruebas está");
        let pruebas = &FUENTE[inicio..];
        let prohibidas = [
            concat!("root_", "home()"),
            concat!(".aplicar", "("),
            concat!(".motivo_sin_calibrar", "("),
        ];
        for prohibida in prohibidas {
            assert!(
                !pruebas.contains(prohibida),
                "las pruebas llaman `{prohibida}`: usen la versión `_en` con un home de prueba"
            );
        }
    }
}
