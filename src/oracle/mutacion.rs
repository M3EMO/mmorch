//! Calidad de los tests del proyecto por mutación (Tarea 9e). Corre `cargo-mutants` sobre una copia
//! del repo y mide qué cambios de comportamiento detectan los tests. El puntaje es la proporción
//! de mutantes muertos. Si la herramienta falta en la imagen, no hay veredicto (fail-closed).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::oracle::ErrorOraculo;
use crate::oracle::descarga::PRELUDIO;
use crate::oracle::filtro_excluyente;
use crate::oracle::perfiles::herramientas::{
    EjecutorHerramienta, SalidaHerramienta, con_cola, falta_herramienta, motivo_json, sin_veredicto,
};
use crate::oracle::perfiles::{ResultadoSonda, crear_hallazgo};
use crate::oracle::tarea::{MINUTOS_MAX_DEFECTO, MUTANTES_MAX_DEFECTO, Requisito, Tarea};
use crate::tipos::{Dimension, Hallazgo};

const DIMENSION: Dimension = Dimension::Pruebas;
const SONDA: &str = "cargo-mutants";

/// Motivo de "no aplica" cuando el listado no trae mutantes. El repo no tiene nada que mutar.
pub(crate) const MOTIVO_SIN_CODIGO_REPO: &str = "el repo no tiene código que mutar";
/// Motivo de "no aplica" cuando ningún mutante cae dentro del cambio.
pub(crate) const MOTIVO_SIN_CODIGO_CAMBIO: &str = "el cambio no tiene código que mutar";
/// Motivo de la base que falla con `cargo test`. Si nextest también la ve fallar, se suma `COLA_NEXTEST`.
const MOTIVO_BASE_FALLIDA: &str = "los tests del proyecto fallan sin mutaciones";
const COLA_NEXTEST: &str = ", también con nextest";
/// Args tras `--` de cargo-mutants con `--test-tool nextest`: los mismos que usa `eficiencia.rs`.
const ARGS_NEXTEST: &str = " --profile ci --tool-config-file root:/etc/root-oraculo/nextest.toml";
/// Motivo de "no aplica" cuando todos los mutantes de la muestra son Unviable (no compilan).
pub(crate) const MOTIVO_SIN_VIABLES: &str = "ningún mutante del cambio compila";
/// Reporte que deja el comando dentro de `/salida`. Ver `comando_de_corrida`.
pub(crate) const ARCHIVO_OUTCOMES: &str = "outcomes.json";
/// Líneas `test ... FAILED` de cada log de la corrida, con su ruta. Ver `comando_de_corrida`.
pub(crate) const ARCHIVO_TESTS_FALLIDOS: &str = "tests-fallidos.txt";
/// Listado JSON de los mutantes que deja `comando_de_listado` dentro de `/salida`.
const ARCHIVO_LISTADO: &str = "listado.json";
/// cargo-mutants 27.1.0 ignora `-F` y `--exclude-re` para los mutantes "delete field ... from struct ... expression".
/// Esos mutantes corren igual, aunque la muestra no los pida.
/// `fuera_de_la_muestra` los saca del puntaje.
/// `--exclude-re` se queda, para una versión de cargo-mutants que lo respete.
const EXCLUIR_DELETE_FIELD: &str = "delete field .* from struct .* expression";
const DETALLE_VIVO: &str = "este cambio de comportamiento no lo detecta ningún test";
const SEVERIDAD_VIVO: u8 = 2;

/// Resultado de la sonda de mutación. `muestra` es cuántos mutantes se midieron.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResultadoMutacion {
    pub sonda: ResultadoSonda,
    pub muertos: u32,
    pub vivos: u32,
    pub muestra: u32,
    /// Mutantes del listado (viables o no), si la muestra quedó corta.
    pub total_conocido: Option<u32>,
    pub truncado: bool,
    /// Mutantes de la muestra, en orden, con su estado. El puntaje no cambia: `Vencido` cuenta como muerto.
    #[serde(default)]
    pub mutantes: Vec<MutanteEstado>,
    /// Duración de la fase Test del Baseline, en segundos. `None` si el reporte no la trae o es una sonda sin reporte.
    #[serde(default)]
    pub base_segundos: Option<f64>,
    /// Mutantes que cargo-mutants corrió sin estar en la muestra pedida, en orden del reporte. No cuentan en el puntaje.
    #[serde(default)]
    pub fuera_de_la_muestra: Vec<String>,
    /// Pedidos que no llegaron al reporte, en el orden de los pedidos. No cuentan en el puntaje ni como medidos.
    #[serde(default)]
    pub sin_correr: Vec<String>,
}

/// Multiplicador del plazo por mutante sobre la duración de la fase Test de la base. Cita de cargo-mutants:
/// el plazo automático es 5 veces la duración de la base (https://mutants.rs/timeouts.html).
pub(crate) const MULTIPLICADOR_PLAZO: f64 = 5.0;
/// Plazo mínimo por mutante, en segundos. También de https://mutants.rs/timeouts.html.
pub(crate) const MINIMO_PLAZO_SEGUNDOS: u64 = 20;

/// Plazo por mutante en segundos: `MULTIPLICADOR_PLAZO` veces la duración de la base, con piso
/// `MINIMO_PLAZO_SEGUNDOS`. Redondea hacia arriba.
pub(crate) fn plazo_de_base(duracion_test_segundos: f64) -> u64 {
    let calculado = (MULTIPLICADOR_PLAZO * duracion_test_segundos).ceil() as u64;
    calculado.max(MINIMO_PLAZO_SEGUNDOS)
}

thread_local! {
    /// Duración de la fase Test de la base que midió la última `sonda_mutacion` de este hilo.
    static ULTIMA_BASE_SEGUNDOS: RefCell<Option<f64>> = const { RefCell::new(None) };
    /// Plazo fijo por mutante que usa `comando_de_corrida` en este hilo. `None`: plazo automático.
    static PLAZO_FIJO: RefCell<Option<u64>> = const { RefCell::new(None) };
    /// Carpeta de la calibración que usa la mutación de este hilo. `None`: los comandos de hoy.
    static CARPETA_DE_MUTACION: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// Muestra de la base que usa `medir_mutantes` en este hilo. `None` o vacía: mide la muestra entera.
    static MUESTRA_DE_BASE: RefCell<Option<Vec<MutanteEstado>>> = const { RefCell::new(None) };
    /// Evidencia de la mutación de este hilo: dónde guardar el listado y los reportes. `None`: no guarda.
    static EVIDENCIA: RefCell<Option<Evidencia>> = const { RefCell::new(None) };
}

/// Estado de la evidencia de una medición: la carpeta, cuántas corridas guardó y los avisos de lo que no se
/// pudo guardar.
struct Evidencia {
    carpeta: PathBuf,
    corridas: u32,
    avisos: Vec<String>,
}

/// Corre `f` guardando en `carpeta` el listado y los reportes de mutación que lee. Devuelve también los
/// avisos de lo que no se pudo guardar. Sin carpeta, no guarda nada. Al salir, también ante pánico, vuelve el
/// valor anterior.
pub(crate) fn con_evidencia_de_mutacion<T>(
    carpeta: Option<&Path>,
    f: impl FnOnce() -> T,
) -> (T, Vec<String>) {
    /// Devuelve la evidencia anterior al salir del ámbito.
    struct Restaura(Option<Evidencia>);
    impl Drop for Restaura {
        fn drop(&mut self) {
            let anterior = self.0.take();
            EVIDENCIA.with(|e| *e.borrow_mut() = anterior);
        }
    }
    let nueva = carpeta.map(|c| Evidencia {
        carpeta: c.to_path_buf(),
        corridas: 0,
        avisos: Vec::new(),
    });
    let anterior = EVIDENCIA.with(|e| e.replace(nueva));
    let restaura = Restaura(anterior);
    let resultado = f();
    let avisos = EVIDENCIA.with(|e| {
        e.borrow_mut()
            .as_mut()
            .map(|ev| std::mem::take(&mut ev.avisos))
            .unwrap_or_default()
    });
    drop(restaura);
    (resultado, avisos)
}

/// Guarda `contenido` en la carpeta de evidencia del ámbito, con el nombre que da `nombre` (que recibe el
/// contador de corridas). Sin carpeta en el ámbito, no hace nada. Un error de crear o escribir agrega un
/// aviso: no cambia el resultado de la medición.
fn guardar_en_evidencia(contenido: &str, nombre: impl FnOnce(&mut u32) -> String) {
    EVIDENCIA.with(|e| {
        let mut e = e.borrow_mut();
        let Some(ev) = e.as_mut() else {
            return;
        };
        let archivo = ev.carpeta.join(nombre(&mut ev.corridas));
        let escrito = fs::create_dir_all(&ev.carpeta).and_then(|()| fs::write(&archivo, contenido));
        if let Err(error) = escrito {
            ev.avisos.push(format!(
                "no se pudo guardar el reporte de mutación en {}: {error}",
                archivo.display()
            ));
        }
    });
}

/// Corre `f` con `muestra` como la muestra de la base. Al salir, también ante pánico, vuelve el valor
/// anterior. Una muestra vacía no fija nada: `medir_mutantes` mide como hoy.
pub(crate) fn con_muestra_de_base<T>(muestra: &[MutanteEstado], f: impl FnOnce() -> T) -> T {
    /// Devuelve la muestra anterior al salir del ámbito.
    struct Restaura(Option<Vec<MutanteEstado>>);
    impl Drop for Restaura {
        fn drop(&mut self) {
            let anterior = self.0.take();
            MUESTRA_DE_BASE.with(|m| *m.borrow_mut() = anterior);
        }
    }
    let nueva = (!muestra.is_empty()).then(|| muestra.to_vec());
    let anterior = MUESTRA_DE_BASE.with(|m| m.replace(nueva));
    let _restaura = Restaura(anterior);
    f()
}

/// Saca la duración de la base de la última `sonda_mutacion` de este hilo. Deja el valor vacío.
pub(crate) fn tomar_base_segundos() -> Option<f64> {
    ULTIMA_BASE_SEGUNDOS.with(|u| u.borrow_mut().take())
}

/// Corre `f` con el plazo fijo `segundos` en la corrida de mutación. Sin plazo, la corrida usa el automático.
pub(crate) fn con_plazo_fijo<T>(segundos: Option<u64>, f: impl FnOnce() -> T) -> T {
    /// Devuelve el plazo anterior al salir del ámbito.
    struct Restaura(Option<u64>);
    impl Drop for Restaura {
        fn drop(&mut self) {
            let anterior = self.0.take();
            PLAZO_FIJO.with(|p| *p.borrow_mut() = anterior);
        }
    }
    let anterior = PLAZO_FIJO.with(|p| p.replace(segundos));
    let _restaura = Restaura(anterior);
    f()
}

/// Corre `f` con `carpeta` como la carpeta de la calibración de mutación. Sin carpeta, los comandos son los
/// de hoy. Al salir, también ante pánico, vuelve el valor anterior.
pub(crate) fn con_carpeta_de_mutacion<T>(carpeta: Option<&Path>, f: impl FnOnce() -> T) -> T {
    /// Devuelve la carpeta anterior al salir del ámbito.
    struct Restaura(Option<PathBuf>);
    impl Drop for Restaura {
        fn drop(&mut self) {
            let anterior = self.0.take();
            CARPETA_DE_MUTACION.with(|c| *c.borrow_mut() = anterior);
        }
    }
    let anterior = CARPETA_DE_MUTACION.with(|c| c.replace(carpeta.map(Path::to_path_buf)));
    let _restaura = Restaura(anterior);
    f()
}

/// Carpeta de mutación que ve este hilo. Solo para los tests de la calibración.
#[cfg(test)]
pub(crate) fn carpeta_de_mutacion_actual() -> Option<PathBuf> {
    CARPETA_DE_MUTACION.with(|c| c.borrow().clone())
}

/// Hay carpeta fija en este hilo: la calibración corre en `/salida` sin copia extra.
fn hay_carpeta_fija() -> bool {
    CARPETA_DE_MUTACION.with(|c| c.borrow().is_some())
}

/// Ejecuta un comando de mutación. Con carpeta fija, `ejecutar_en` la monta en `/salida`. Si no, `ejecutar`.
fn ejecutar_mutacion(
    ej: &dyn EjecutorHerramienta,
    cmd: &str,
) -> Result<SalidaHerramienta, ErrorOraculo> {
    match CARPETA_DE_MUTACION.with(|c| c.borrow().clone()) {
        Some(carpeta) => ej.ejecutar_en(cmd, &carpeta),
        None => ej.ejecutar(cmd),
    }
}

/// Pasos antes de `cargo mutants`: copiar `/repo` a `/salida/work` y entrar. Con carpeta fija, antes borra
/// los reportes de la corrida anterior y `/salida/work` y `/salida/mutants`.
fn pasos_previos() -> String {
    if !hay_carpeta_fija() {
        return "cp -a /repo /salida/work && cd /salida/work".to_string();
    }
    // Corre DENTRO del contenedor, sobre una carpeta que Root creó para esta calibración; no es un borrado
    // del host; la regla de `src/borrado.rs` (todo borrado de Root en el host pasa por ahí) no aplica.
    format!(
        "rm -f /salida/{ARCHIVO_OUTCOMES} /salida/{ARCHIVO_TESTS_FALLIDOS} /salida/{ARCHIVO_LISTADO} && \
         rm -rf /salida/work /salida/mutants && cp -a /repo /salida/work && cd /salida/work"
    )
}

/// Flag `--in-place` con carpeta fija: cargo-mutants muta la copia de `/salida/work`. Vacío si no.
fn flag_in_place() -> &'static str {
    if hay_carpeta_fija() {
        " --in-place"
    } else {
        ""
    }
}

/// Estado de un mutante de la muestra. `Vencido` es un `Timeout`: cuenta como muerto en el puntaje.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EstadoMutante {
    Muerto,
    Vivo,
    Vencido,
}

/// Un mutante de la muestra y su estado. `nombre` es el `name` del reporte de cargo-mutants.
/// `duracion_segundos` es la suma de sus fases (`Build`, `Test`). `None` si el reporte no la trae.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MutanteEstado {
    pub nombre: String,
    pub estado: EstadoMutante,
    #[serde(default)]
    pub duracion_segundos: Option<f64>,
}

thread_local! {
    /// Última muestra que midió `sonda_mutacion` en este hilo. La toma `tomar_muestra`.
    static ULTIMA_MUESTRA: RefCell<Vec<MutanteEstado>> = const { RefCell::new(Vec::new()) };
}

/// Saca la muestra que midió la última `sonda_mutacion` de este hilo. Deja la muestra vacía.
pub(crate) fn tomar_muestra() -> Vec<MutanteEstado> {
    ULTIMA_MUESTRA.with(|u| std::mem::take(&mut *u.borrow_mut()))
}

thread_local! {
    /// Filtro `-F` de la última corrida que armó `sonda_mutacion` en este hilo. Vacío si no armó ninguno.
    static ULTIMO_FILTRO: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Saca el filtro `-F` de la última `sonda_mutacion` de este hilo. Deja el filtro vacío.
pub(crate) fn tomar_filtro() -> String {
    ULTIMO_FILTRO.with(|u| std::mem::take(&mut *u.borrow_mut()))
}

/// Nombres de todos los mutantes del reporte, en orden, si el reporte es medible. Si no, vacío.
/// Sirve de pedidos cuando la muestra es el reporte entero.
pub(crate) fn nombres_del_reporte(json: &str) -> Vec<String> {
    match leer_viables(json) {
        Ok(Lectura::Medible(_, _, nombres)) => nombres,
        _ => Vec::new(),
    }
}

/// Nombres exactos del `-F` de `cmd`, un comando de `comando_de_corrida`. None si no trae `-F`.
/// Invierte `filtro_de`: des-entrecomilla el shell y des-escapa cada alterno de la regex.
pub(crate) fn pedidos_del_comando(cmd: &str) -> Option<Vec<String>> {
    const ANCLA: &str = "/salida/mutants -F '";
    let inicio = cmd.find(ANCLA)? + ANCLA.len() - 1;
    let filtro = desentrecomilla(&cmd[inicio..])?;
    let cuerpo = filtro.strip_prefix("^(?:")?.strip_suffix(")$")?;
    if cuerpo.is_empty() {
        return Some(Vec::new());
    }
    separar_alternos(cuerpo)
}

/// Lee una cadena de `sh` entre comillas simples, desde su `'` inicial. Cada `'` interna va como `'\''`.
fn desentrecomilla(texto: &str) -> Option<String> {
    let mut resto = texto.strip_prefix('\'')?;
    let mut salida = String::new();
    loop {
        if let Some(r) = resto.strip_prefix("'\\''") {
            salida.push('\'');
            resto = r;
        } else if resto.starts_with('\'') {
            return Some(salida);
        } else {
            let c = resto.chars().next()?;
            salida.push(c);
            resto = &resto[c.len_utf8()..];
        }
    }
}

/// Parte `cuerpo` por sus `|` sin escapar y des-escapa cada alterno. None si termina en `\` suelto.
fn separar_alternos(cuerpo: &str) -> Option<Vec<String>> {
    let mut nombres = vec![String::new()];
    let mut escapado = false;
    for c in cuerpo.chars() {
        let actual = nombres.last_mut()?;
        if escapado {
            actual.push(c);
            escapado = false;
        } else if c == '\\' {
            escapado = true;
        } else if c == '|' {
            nombres.push(String::new());
        } else {
            actual.push(c);
        }
    }
    (!escapado).then_some(nombres)
}

/// Nombres, en orden de `caso`, de los mutantes que están en `base` y en `caso` con estado distinto.
/// No cuenta `elegido`. Un nombre que solo está en una de las dos listas no cuenta.
pub(crate) fn mutantes_cambiados(
    base: &[MutanteEstado],
    caso: &[MutanteEstado],
    elegido: Option<&str>,
) -> Vec<String> {
    caso.iter()
        .filter(|c| Some(c.nombre.as_str()) != elegido)
        .filter(|c| {
            base.iter()
                .find(|b| b.nombre == c.nombre)
                .is_some_and(|b| b.estado != c.estado)
        })
        .map(|c| c.nombre.clone())
        .collect()
}

/// Mutante muerto de la muestra: un cambio de comportamiento que algún test detecta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MutanteMuerto {
    pub archivo: String,
    pub linea: u32,
    pub nombre: String,
    /// Tests que fallaron con este mutante, en el orden de `tests-fallidos.txt`.
    pub tests: Vec<String>,
}

/// Reporte `outcomes.json` de cargo-mutants. Solo se leen los campos que Root usa.
#[derive(Deserialize)]
struct Informe {
    /// Sin esta clave el reporte no trae su marca de fin. `None` da `SinVeredicto`.
    outcomes: Option<Vec<Resultado>>,
    /// Mutantes que cargo-mutants encontró. Sin la clave vale 0.
    #[serde(default)]
    total_mutants: u32,
}

#[derive(Deserialize)]
struct Resultado {
    scenario: Escenario,
    #[serde(default)]
    summary: String,
    /// Ruta del log del mutante dentro de `log/`. `null` si no hay log.
    #[serde(default)]
    log_path: Option<String>,
    /// Fases de la corrida (`Build`, `Test`) con su duración. Sin la clave vale vacía.
    #[serde(default)]
    phase_results: Vec<FaseResultado>,
}

/// Una fase de la corrida. Solo se leen `phase` y `duration`, en segundos.
#[derive(Deserialize)]
struct FaseResultado {
    #[serde(default)]
    phase: String,
    /// Sin el campo, o si no es número, vale `None`: la fase no da duración.
    #[serde(default)]
    duration: Option<f64>,
}

/// Duración de la fase `Test` de una corrida, en segundos. `None` si falta o no es finita.
fn duracion_de_test(fases: &[FaseResultado]) -> Option<f64> {
    fases
        .iter()
        .find(|f| f.phase == "Test")
        .and_then(|f| f.duration)
        .filter(|d| d.is_finite())
}

/// Suma en segundos de las fases de una corrida, ignorando las no finitas. `None` si ninguna trae duración.
fn duracion_total(fases: &[FaseResultado]) -> Option<f64> {
    let finitas: Vec<f64> = fases
        .iter()
        .filter_map(|f| f.duration)
        .filter(|d| d.is_finite())
        .collect();
    (!finitas.is_empty()).then(|| finitas.iter().sum())
}

/// `"Baseline"` o `{"Mutant": {...}}`: forma externa de serde.
#[derive(Deserialize)]
enum Escenario {
    Baseline,
    Mutant(Mutante),
}

#[derive(Deserialize)]
struct Mutante {
    #[serde(default)]
    name: String,
    #[serde(default)]
    file: String,
    #[serde(default)]
    span: Span,
}

#[derive(Deserialize, Default)]
struct Span {
    #[serde(default)]
    start: Posicion,
}

#[derive(Deserialize, Default)]
struct Posicion {
    #[serde(default)]
    line: u32,
}

/// Mutante viable del reporte: su ubicación y si lo detectó algún test.
struct Viable {
    archivo: String,
    linea: u32,
    nombre: String,
    muerto: bool,
    /// Estado del mutante. `Vencido` (`Timeout`) también tiene `muerto` en verdadero.
    estado: EstadoMutante,
    /// Log del mutante, si el reporte lo trae. Lo usan los tests que fallaron con él.
    log_path: Option<String>,
    /// Verdadero si el resumen es `Timeout`: no se le atribuyen tests.
    timeout: bool,
    /// Suma de las fases de la corrida del mutante, en segundos. `None` si no trae duración.
    duracion_segundos: Option<f64>,
}

/// Lectura del reporte: los viables en orden del archivo y la duración de la base, o el motivo por el que
/// no hay muestra.
enum Lectura {
    Sin(String),
    /// Viables, duración de la base y los nombres de todos los mutantes del reporte (`Unviable` incluidos).
    Medible(Vec<Viable>, Option<f64>, Vec<String>),
}

/// Valida el reporte y lista sus viables. `Unviable` no compila: no cuenta. Es la base de la muestra
/// que miden `parsear_outcomes` y `mutantes_muertos`.
fn leer_viables(json: &str) -> Result<Lectura, ErrorOraculo> {
    if json.trim().is_empty() {
        return Ok(Lectura::Sin(
            "no dejó reporte: el archivo outcomes.json está vacío".into(),
        ));
    }
    let informe: Informe = serde_json::from_str(json)
        .map_err(|e| ErrorOraculo::Infra(format!("outcomes.json: {}", motivo_json(&e))))?;
    let Some(resultados) = informe.outcomes else {
        return Ok(Lectura::Sin("sin marca de fin: falta outcomes".into()));
    };
    let mut viables: Vec<Viable> = Vec::new();
    // `Baseline` es la marca de fin: sin él, la lista no prueba que la corrida terminó.
    let mut hay_baseline = false;
    let mut base_segundos = None;
    let mut nombres: Vec<String> = Vec::new();
    for resultado in &resultados {
        let de = |m: &Mutante, estado: EstadoMutante| Viable {
            archivo: m.file.clone(),
            linea: m.span.start.line,
            nombre: m.name.clone(),
            muerto: estado != EstadoMutante::Vivo,
            estado,
            log_path: resultado.log_path.clone(),
            timeout: resultado.summary == "Timeout",
            duracion_segundos: duracion_total(&resultado.phase_results),
        };
        match &resultado.scenario {
            Escenario::Baseline => match resultado.summary.as_str() {
                "Success" => {
                    hay_baseline = true;
                    base_segundos = duracion_de_test(&resultado.phase_results);
                }
                "Failure" => {
                    return Ok(Lectura::Sin(MOTIVO_BASE_FALLIDA.into()));
                }
                otro => {
                    return Err(ErrorOraculo::Infra(format!(
                        "resumen de Baseline desconocido: {otro}"
                    )));
                }
            },
            Escenario::Mutant(mutante) => {
                nombres.push(mutante.name.clone());
                match resultado.summary.as_str() {
                    "Unviable" => {}
                    "CaughtMutant" => viables.push(de(mutante, EstadoMutante::Muerto)),
                    "Timeout" => viables.push(de(mutante, EstadoMutante::Vencido)),
                    "MissedMutant" => viables.push(de(mutante, EstadoMutante::Vivo)),
                    otro => {
                        return Err(ErrorOraculo::Infra(format!(
                            "resumen de mutante desconocido: {otro}"
                        )));
                    }
                }
            }
        }
    }
    if !hay_baseline {
        return Ok(Lectura::Sin(
            "sin marca de fin: falta el escenario Baseline".into(),
        ));
    }
    // Un reporte vale solo si trae un resultado por cada mutante que cargo-mutants encontró (M13).
    let mutantes_en_reporte = resultados
        .iter()
        .filter(|r| matches!(r.scenario, Escenario::Mutant(_)))
        .count();
    if mutantes_en_reporte != informe.total_mutants as usize {
        return Ok(Lectura::Sin(format!(
            "reporte truncado: trae {mutantes_en_reporte} de {} mutantes",
            informe.total_mutants
        )));
    }
    Ok(Lectura::Medible(viables, base_segundos, nombres))
}

/// Primeros `mutantes_max` viables, en el orden del archivo. El `-F` ya filtra la muestra de la sonda.
fn muestra(viables: &[Viable], mutantes_max: u32) -> &[Viable] {
    &viables[..viables.len().min(mutantes_max as usize)]
}

/// Lee el reporte de mutantes. Cuenta los primeros `mutantes_max` viables, en el orden del archivo.
pub fn parsear_outcomes(
    json: &str,
    mutantes_max: u32,
    requisitos: &[Requisito],
    pedidos: &[String],
) -> Result<ResultadoMutacion, ErrorOraculo> {
    if mutantes_max == 0 {
        return Err(ErrorOraculo::Infra("mutantes_max debe ser 1 o más".into()));
    }
    let (viables, base_segundos, del_reporte) = match leer_viables(json)? {
        Lectura::Sin(motivo) => return Ok(desde_sonda(sin_veredicto(DIMENSION, motivo))),
        Lectura::Medible(viables, base_segundos, del_reporte) => {
            (viables, base_segundos, del_reporte)
        }
    };
    let fuera_de_la_muestra = fuera_de(&del_reporte, pedidos);
    if faltan_todos(pedidos, &del_reporte) {
        // Ningún pedido llegó al reporte: no hay nada que medir.
        let motivo = format!("el reporte no trae el mutante pedido {}", pedidos[0]);
        return Ok(ResultadoMutacion {
            fuera_de_la_muestra,
            sin_correr: faltantes(pedidos, &del_reporte),
            ..desde_sonda(sin_veredicto(DIMENSION, motivo))
        });
    }
    // cargo-mutants puede no correr un pedido por razón propia (chrono-557b: está en el listado y en el
    // `-F`, pero no en el reporte). Eso no invalida el resto de la muestra: se mide lo que sí vino. El
    // faltante va a `sin_correr`, aparte de `fuera_de_la_muestra`, y no cuenta como medido.
    let sin_correr = faltantes(pedidos, &del_reporte);
    let viables = de_la_muestra(viables, pedidos);
    if viables.is_empty() {
        // Sin mutantes en el reporte es un caso distinto de "todos no compilan".
        let motivo = if del_reporte.is_empty() {
            "sin mutantes para medir: ningún mutante es viable".into()
        } else {
            MOTIVO_SIN_VIABLES.into()
        };
        return Ok(ResultadoMutacion {
            base_segundos,
            fuera_de_la_muestra,
            sin_correr,
            ..desde_sonda(ResultadoSonda {
                dimension: DIMENSION,
                valor: None,
                motivo: Some(motivo),
                hallazgos: Vec::new(),
            })
        });
    }
    let total = u32::try_from(viables.len())
        .map_err(|_| ErrorOraculo::Infra("demasiados mutantes".into()))?;
    let muestra = muestra(&viables, mutantes_max);
    let muertos = muestra.iter().filter(|v| v.muerto).count() as u32;
    let vivos = muestra.len() as u32 - muertos;
    let hallazgos = muestra
        .iter()
        .filter(|v| !v.muerto)
        .map(|v| {
            crear_hallazgo(
                DIMENSION,
                SEVERIDAD_VIVO,
                &v.archivo,
                v.linea,
                &v.nombre,
                DETALLE_VIVO,
                SONDA,
                requisitos,
            )
        })
        .collect();
    let truncado = total > mutantes_max;
    Ok(ResultadoMutacion {
        sonda: ResultadoSonda {
            dimension: DIMENSION,
            valor: Some(muertos as f32 / muestra.len() as f32),
            motivo: None,
            hallazgos,
        },
        muertos,
        vivos,
        muestra: muestra.len() as u32,
        total_conocido: truncado.then_some(total),
        truncado,
        mutantes: muestra
            .iter()
            .map(|v| MutanteEstado {
                nombre: v.nombre.clone(),
                estado: v.estado,
                duracion_segundos: v.duracion_segundos,
            })
            .collect(),
        base_segundos,
        fuera_de_la_muestra,
        sin_correr,
    })
}

/// Nombres del reporte que no están en `pedidos`, en orden del reporte.
fn fuera_de(del_reporte: &[String], pedidos: &[String]) -> Vec<String> {
    del_reporte
        .iter()
        .filter(|n| !pedidos.contains(*n))
        .cloned()
        .collect()
}

/// Aviso del veredicto por los mutantes que cargo-mutants corrió fuera de la muestra. `None` si no hubo ninguno.
pub(crate) fn aviso_de_mas(fuera: &[String]) -> Option<String> {
    (!fuera.is_empty()).then(|| {
        if fuera.len() == 1 {
            "cargo-mutants corrió 1 mutante que no estaba en la muestra".to_string()
        } else {
            format!(
                "cargo-mutants corrió {} mutantes que no estaban en la muestra",
                fuera.len()
            )
        }
    })
}

/// Aviso del veredicto por los pedidos que cargo-mutants no corrió. `None` si no hubo ninguno.
pub(crate) fn aviso_de_sin_correr(sin_correr: &[String]) -> Option<String> {
    (!sin_correr.is_empty()).then(|| {
        if sin_correr.len() == 1 {
            "cargo-mutants no corrió 1 mutante pedido".to_string()
        } else {
            format!(
                "cargo-mutants no corrió {} mutantes pedidos",
                sin_correr.len()
            )
        }
    })
}

/// Pedidos que el reporte no trae, en el orden de `pedidos`. Un `Unviable` sí cuenta como traído.
fn faltantes(pedidos: &[String], del_reporte: &[String]) -> Vec<String> {
    pedidos
        .iter()
        .filter(|p| !del_reporte.contains(p))
        .cloned()
        .collect()
}

/// Verdadero si el reporte no trae ninguno de `pedidos`. Sin pedidos, no: eso es otro caso.
fn faltan_todos(pedidos: &[String], del_reporte: &[String]) -> bool {
    !pedidos.is_empty() && pedidos.iter().all(|p| !del_reporte.contains(p))
}

/// Viables que están en `pedidos`, en su orden. Los demás no forman la muestra.
fn de_la_muestra(viables: Vec<Viable>, pedidos: &[String]) -> Vec<Viable> {
    viables
        .into_iter()
        .filter(|v| pedidos.contains(&v.nombre))
        .collect()
}

/// Tests fallidos por log: la clave es la ruta `log/<archivo>.log`. Cada lista sigue el orden del archivo.
fn leer_tests_fallidos(texto: &str) -> BTreeMap<&str, Vec<&str>> {
    let mut por_log: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for linea in texto.lines() {
        // Formato de `grep -H`: `<ruta>:test <nombre> ... FAILED`. Otra línea no cuenta.
        let Some((ruta, resto)) = linea.split_once(":test ") else {
            continue;
        };
        let Some(nombre) = resto.strip_suffix(" ... FAILED") else {
            continue;
        };
        let tests = por_log.entry(ruta).or_default();
        if !tests.contains(&nombre) {
            tests.push(nombre);
        }
    }
    por_log
}

/// Tests que fallaron con `viable`. Un `Timeout` no tiene tests, aunque su log tenga líneas.
fn tests_de(viable: &Viable, por_log: &BTreeMap<&str, Vec<&str>>) -> Vec<String> {
    if viable.timeout {
        return Vec::new();
    }
    viable
        .log_path
        .as_deref()
        .and_then(|ruta| por_log.get(ruta))
        .map(|tests| tests.iter().map(|t| t.to_string()).collect())
        .unwrap_or_default()
}

/// Mutantes muertos de la muestra que mide `parsear_outcomes`, en el orden del archivo. Cada uno trae
/// los tests que fallaron con él, según `tests_fallidos` (el `tests-fallidos.txt` de la corrida). Un
/// reporte sin veredicto, ilegible o vacío no tiene muestra: da una lista vacía.
pub fn mutantes_muertos(
    json: &str,
    pedidos: &[String],
    mutantes_max: u32,
    tests_fallidos: &str,
) -> Vec<MutanteMuerto> {
    if mutantes_max == 0 {
        return Vec::new();
    }
    let Ok(Lectura::Medible(viables, _, del_reporte)) = leer_viables(json) else {
        return Vec::new();
    };
    // Misma regla que `parsear_outcomes`: solo sin muestra si faltan todos los pedidos.
    if faltan_todos(pedidos, &del_reporte) {
        return Vec::new();
    }
    let viables = de_la_muestra(viables, pedidos);
    let por_log = leer_tests_fallidos(tests_fallidos);
    muestra(&viables, mutantes_max)
        .iter()
        .filter(|v| v.muerto)
        .map(|v| MutanteMuerto {
            archivo: v.archivo.clone(),
            linea: v.linea,
            nombre: v.nombre.clone(),
            tests: tests_de(v, &por_log),
        })
        .collect()
}

/// Mutantes del listado, en orden de ejecución. Cada entrada trae el `name` que muestra `--list` y, si
/// el listado lo trae, su archivo, su género y su span.
#[derive(Deserialize)]
struct ItemListado {
    name: String,
    #[serde(default)]
    file: String,
    #[serde(default)]
    genre: String,
    #[serde(default)]
    span: Option<SpanListado>,
}

/// Span de un mutante del listado. `end` puede faltar: sin él no se supone el fin del mutante.
#[derive(Deserialize)]
struct SpanListado {
    #[serde(default)]
    start: Option<LineaListado>,
    #[serde(default)]
    end: Option<LineaListado>,
}

/// Línea de un extremo del span del listado.
#[derive(Deserialize)]
struct LineaListado {
    line: u32,
}

/// Mutantes del listado JSON de `cargo mutants --list --json`, en orden de ejecución, con sus campos.
fn leer_listado_completo(stdout: &str) -> Result<Vec<ItemListado>, String> {
    serde_json::from_str(stdout).map_err(|e| format!("listado ilegible: {}", motivo_json(&e)))
}

/// Mutantes de cuerpo ("reemplaza el cuerpo entero", género `FnValue`) del listado cuyo span cubre alguna
/// línea cambiada. Devuelve el nombre y la primera línea cambiada que cubre su span, en orden del listado.
/// Un mutante sin `span.end` no entra: no se supone el fin.
fn mutantes_de_cuerpo(
    items: &[ItemListado],
    cambios: &BTreeMap<String, Vec<(u32, u32)>>,
) -> Vec<(String, u32)> {
    items
        .iter()
        .filter(|item| item.genre == "FnValue")
        .filter_map(|item| {
            let span = item.span.as_ref()?;
            let inicio = span.start.as_ref()?.line;
            let fin = span.end.as_ref()?.line;
            let rangos = cambios.get(&item.file)?;
            // Primera línea cambiada del span: el mínimo de `max(desde, inicio)` sobre los rangos que se solapan.
            let primera = rangos
                .iter()
                .filter(|&&(desde, hasta)| desde <= fin && inicio <= hasta)
                .map(|&(desde, _)| desde.max(inicio))
                .min()?;
            Some((item.name.clone(), primera))
        })
        .collect()
}

thread_local! {
    /// Archivo al que se acota la corrida de mutación de este hilo. `None`: todo el repo.
    static ARCHIVO_ACOTADO: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Corre `f` con la mutación acotada a `archivo` (`None`: sin acotar). Al salir, también si `f` entra en
/// pánico, vuelve el valor anterior.
pub fn con_archivo_acotado<T>(archivo: Option<&str>, f: impl FnOnce() -> T) -> T {
    /// Devuelve el valor anterior al salir del ámbito.
    struct Restaura(Option<String>);
    impl Drop for Restaura {
        fn drop(&mut self) {
            let anterior = self.0.take();
            ARCHIVO_ACOTADO.with(|a| *a.borrow_mut() = anterior);
        }
    }
    let anterior = ARCHIVO_ACOTADO.with(|a| a.replace(archivo.map(str::to_string)));
    let _restaura = Restaura(anterior);
    f()
}

/// Archivo al que está acotada la mutación de este hilo, si hay uno.
pub(crate) fn archivo_acotado() -> Option<String> {
    ARCHIVO_ACOTADO.with(|a| a.borrow().clone())
}

/// Comando que lista los mutantes en orden de ejecución, sobre una copia de `/repo`. Escribe el
/// listado en `/salida`: el stdout del ejecutor se corta a sus últimos caracteres.
pub(crate) fn comando_de_listado(tarea: &Tarea) -> String {
    let exclusion = exclusion_de_mutantes();
    let pasos = pasos_previos();
    let in_place = flag_in_place();
    let alcance = tarea.alcance_mutants();
    format!(
        "{PRELUDIO}{pasos} && \
         cargo mutants --list --json --no-shuffle{alcance}{in_place}{exclusion} > /salida/{ARCHIVO_LISTADO}"
    )
}

/// Opción `--exclude-re` que saca `EXCLUIR_DELETE_FIELD` de los comandos de cargo-mutants. Empieza con
/// espacio. Va antes de `--output` en la corrida: `pedidos_del_comando` busca el `-F` después de ese flag.
fn exclusion_de_mutantes() -> String {
    format!(" --exclude-re {}", comilla_shell(EXCLUIR_DELETE_FIELD))
}

/// Filtro `-F` que deja solo los mutantes de `nombres`: su alternación exacta, escapada.
fn filtro_de(nombres: &[String]) -> String {
    let alternos: Vec<String> = nombres.iter().map(|n| escapar_regex(n)).collect();
    format!(
        " -F {}",
        comilla_shell(&format!("^(?:{})$", alternos.join("|")))
    )
}

/// Muestra repartida de `nombres`: `max` índices `i * total / max`, en orden. Si hay menos, toma todos.
/// Multiplica en u128 para que el producto no desborde.
fn muestra_repartida(nombres: &[String], max: usize) -> Vec<String> {
    let total = nombres.len();
    if total <= max {
        return nombres.to_vec();
    }
    (0..max)
        .map(|i| {
            let indice = (i as u128 * total as u128 / max as u128) as usize;
            nombres[indice].clone()
        })
        .collect()
}

/// Comando de la corrida de mutación. Corre sobre una copia de `/repo`.
/// Deja `outcomes.json` y `tests-fallidos.txt` en `/salida`: el ejecutor solo lee archivos sueltos ahí.
/// `filtro` es `""` (todos los mutantes) o el `-F` de `filtro_de`.
/// El último comando es el `cp`: su código de salida es el del comando.
fn comando_de_corrida(tarea: &Tarea, filtro: &str) -> String {
    comando_de_corrida_con(tarea, filtro, None)
}

/// `comando_de_corrida` con `nextest`: `Some(e)` corre con `--test-tool nextest` y `e` (vacío o el `-E`
/// de `filtro_excluyente`) tras los args de nextest. `None` deja el comando de `cargo test` tal cual.
fn comando_de_corrida_con(tarea: &Tarea, filtro: &str, nextest: Option<&str>) -> String {
    let minutos = tarea
        .pruebas
        .as_ref()
        .map_or(MINUTOS_MAX_DEFECTO, |p| p.minutos_max);
    let segundos = u64::from(minutos) * 60;
    // Con plazo fijo (la calibración), cada mutante corre con ese `--timeout`. Sin él, el automático.
    let plazo = PLAZO_FIJO
        .with(|p| *p.borrow())
        .map_or(String::new(), |s| format!(" --timeout {s}"));
    let exclusion = exclusion_de_mutantes();
    let pasos = pasos_previos();
    let in_place = flag_in_place();
    // cargo-mutants 27 rechaza `--in-place` con `--jobs`, y `--in-place` ya corre un solo trabajo.
    let jobs = if hay_carpeta_fija() { "" } else { " --jobs 1" };
    let (herramienta, args_nextest) = match nextest {
        Some(e) => (" --test-tool nextest", format!("{ARGS_NEXTEST}{e}")),
        None => ("", String::new()),
    };
    // El alcance va antes de `--`: cargo-mutants lo pasa a cargo; tras `--` iría a la herramienta de tests.
    let alcance = tarea.alcance_mutants();
    format!(
        "{PRELUDIO}{pasos} && \
         CARGO_TARGET_DIR=/salida/target timeout {segundos} cargo mutants --no-shuffle{alcance}{in_place}{jobs}{plazo}{exclusion} \
         --output /salida/mutants{filtro}{herramienta} -- --offline{args_nextest}; \
         (cd /salida/mutants/mutants.out && grep -H '^test .* \\.\\.\\. FAILED$' log/*.log) \
         > /salida/{ARCHIVO_TESTS_FALLIDOS} 2>/dev/null; \
         cp /salida/mutants/mutants.out/outcomes.json /salida/{ARCHIVO_OUTCOMES} 2>/dev/null"
    )
}

/// Comando de la corrida completa, sin filtro. Solo lo usan tests de otros módulos como clave del
/// memo. La sonda corre `comando_de_corrida` con la muestra.
#[cfg(test)]
pub fn construir_comando(tarea: &Tarea) -> String {
    comando_de_corrida(tarea, "")
}

/// Escapa los metacaracteres de regex de `texto`, para que `-F` lo busque tal cual.
fn escapar_regex(texto: &str) -> String {
    let mut escapado = String::with_capacity(texto.len());
    for c in texto.chars() {
        if "\\.+*?()|[]{}^$".contains(c) {
            escapado.push('\\');
        }
        escapado.push(c);
    }
    escapado
}

/// Entrecomilla `texto` para `sh -c`: entre comillas simples, con cada `'` escapada.
fn comilla_shell(texto: &str) -> String {
    format!("'{}'", texto.replace('\'', "'\\''"))
}

/// Verdadero si `cmd` es la corrida de mutación de la sonda, no el listado. El memo la busca así.
pub(crate) fn es_comando_de_mutacion(cmd: &str) -> bool {
    cmd.contains("cargo mutants ")
        && cmd.contains("--output /salida/mutants")
        && !cmd.contains("--list")
}

/// Verdadero si `cmd` es el listado de mutantes que arma `comando_de_listado`.
pub(crate) fn es_comando_de_listado(cmd: &str) -> bool {
    cmd.contains("cargo mutants ") && cmd.contains("--list")
}

/// Mutantes máximos de la muestra: los de `[pruebas]`, o el default.
pub(crate) fn mutantes_max(tarea: &Tarea) -> u32 {
    tarea
        .pruebas
        .as_ref()
        .map_or(MUTANTES_MAX_DEFECTO, |p| p.mutantes_max)
}

/// Envuelve un resultado sin mutantes medidos.
fn desde_sonda(sonda: ResultadoSonda) -> ResultadoMutacion {
    ResultadoMutacion {
        sonda,
        muertos: 0,
        vivos: 0,
        muestra: 0,
        total_conocido: None,
        truncado: false,
        mutantes: Vec::new(),
        base_segundos: None,
        fuera_de_la_muestra: Vec::new(),
        sin_correr: Vec::new(),
    }
}

/// Sonda de mutación. Solo Rust. Sin `cargo-mutants` en la imagen, no corre el comando largo.
pub fn sonda_mutacion(ej: &dyn EjecutorHerramienta, tarea: &Tarea) -> ResultadoMutacion {
    sonda_mutacion_en(ej, tarea, None)
}

/// Como `sonda_mutacion`, pero con `cambios` (rangos de `rangos_cambiados`), solo los mutantes que
/// caen dentro de ellos forman la muestra. Sin `cambios`, mide el listado entero.
pub fn sonda_mutacion_en(
    ej: &dyn EjecutorHerramienta,
    tarea: &Tarea,
    cambios: Option<&BTreeMap<String, Vec<(u32, u32)>>>,
) -> ResultadoMutacion {
    sonda_mutacion_con_rojos(ej, tarea, cambios, &[])
}

/// Como `sonda_mutacion_en`, con `rojos`: los nombres `name` de los tests rojos del contrato. Si la base
/// falla con `cargo test`, la repetición con nextest los deja fuera de la corrida.
pub fn sonda_mutacion_con_rojos(
    ej: &dyn EjecutorHerramienta,
    tarea: &Tarea,
    cambios: Option<&BTreeMap<String, Vec<(u32, u32)>>>,
    rojos: &[String],
) -> ResultadoMutacion {
    let mut filtro = String::new();
    let resultado = medir_mutantes(ej, tarea, cambios, rojos, &mut filtro);
    ULTIMA_MUESTRA.with(|u| *u.borrow_mut() = resultado.mutantes.clone());
    ULTIMA_BASE_SEGUNDOS.with(|u| *u.borrow_mut() = resultado.base_segundos);
    ULTIMO_FILTRO.with(|u| *u.borrow_mut() = filtro);
    resultado
}

/// Verdadero si `nombre` (`<archivo>:<línea>:<col>: ...`) cae en un rango de `cambios`.
/// Un nombre que no trae archivo y línea, o cuyo archivo no está en `cambios`, no cae dentro.
fn dentro_del_cambio(nombre: &str, cambios: &BTreeMap<String, Vec<(u32, u32)>>) -> bool {
    let mut partes = nombre.split(':');
    let (Some(archivo), Some(linea)) = (partes.next(), partes.next()) else {
        return false;
    };
    let Ok(linea) = linea.parse::<u32>() else {
        return false;
    };
    cambios.get(archivo).is_some_and(|rangos| {
        rangos
            .iter()
            .any(|&(desde, hasta)| desde <= linea && linea <= hasta)
    })
}

/// Archivo y línea de un nombre `<archivo>:<línea>:<col>: ...`. Sin línea válida, la línea es 0.
fn archivo_y_linea(nombre: &str) -> (&str, u32) {
    let mut partes = nombre.split(':');
    let archivo = partes.next().unwrap_or("");
    let linea = partes
        .next()
        .and_then(|l| l.parse::<u32>().ok())
        .unwrap_or(0);
    (archivo, linea)
}

/// Hallazgo de un mutante vivo que se copia de la base. Archivo y línea salen del nombre.
fn hallazgo_de_base(nombre: &str, requisitos: &[Requisito]) -> Hallazgo {
    let (archivo, linea) = archivo_y_linea(nombre);
    crear_hallazgo(
        DIMENSION,
        SEVERIDAD_VIVO,
        archivo,
        linea,
        nombre,
        DETALLE_VIVO,
        SONDA,
        requisitos,
    )
}

/// Nombres de `muestra` que la corrida debe medir: los muertos o vencidos en `base`, y los que `base`
/// no trae. Los vivos de `base` no se vuelven a correr.
fn pedidos_de_base(muestra: &[String], base: &[MutanteEstado]) -> Vec<String> {
    muestra
        .iter()
        .filter(|n| match base.iter().find(|b| b.nombre == **n) {
            Some(b) => b.estado != EstadoMutante::Vivo,
            None => true,
        })
        .cloned()
        .collect()
}

/// Corre `pedidos` y arma su resultado. Deja `pedidos` en `filtro`. El reporte se lee contra `pedidos`.
/// Si `cargo test` deja la base fallida, repite UNA vez con nextest, sin los `rojos` del contrato.
fn correr_pedidos(
    ej: &dyn EjecutorHerramienta,
    tarea: &Tarea,
    pedidos: &[String],
    max: u32,
    rojos: &[String],
    filtro: &mut String,
) -> ResultadoMutacion {
    *filtro = filtro_de(pedidos);
    let primera = leer_corrida(
        ej,
        &comando_de_corrida(tarea, filtro.as_str()),
        tarea,
        pedidos,
        max,
    );
    if !base_fallida(&primera) {
        return primera;
    }
    let excluyente = filtro_excluyente(rojos);
    let con_nextest = comando_de_corrida_con(tarea, filtro.as_str(), Some(&excluyente));
    let mut segunda = leer_corrida(ej, &con_nextest, tarea, pedidos, max);
    if base_fallida(&segunda) {
        segunda.sonda.motivo = Some(format!("{MOTIVO_BASE_FALLIDA}{COLA_NEXTEST}"));
    }
    segunda
}

/// Verdadero si el resultado es la base fallida de `cargo test`: sin valor y con su motivo exacto.
fn base_fallida(r: &ResultadoMutacion) -> bool {
    r.sonda.valor.is_none() && r.sonda.motivo.as_deref() == Some(MOTIVO_BASE_FALLIDA)
}

/// Ejecuta `cmd` de mutación y lee su reporte contra `pedidos`. Sin reporte, da sin veredicto con su código.
fn leer_corrida(
    ej: &dyn EjecutorHerramienta,
    cmd: &str,
    tarea: &Tarea,
    pedidos: &[String],
    max: u32,
) -> ResultadoMutacion {
    let salida = match ejecutar_mutacion(ej, cmd) {
        Ok(s) => s,
        Err(e) => return desde_sonda(sin_veredicto(DIMENSION, e.to_string())),
    };
    let Some(json) = salida.archivos.get(ARCHIVO_OUTCOMES) else {
        let base = format!("no dejó reporte (cargo-mutants código {})", salida.codigo);
        return desde_sonda(sin_veredicto(DIMENSION, con_cola(base, &salida.stderr)));
    };
    // Cada corrida con reporte es una evidencia numerada: la repetición con nextest es la segunda.
    guardar_en_evidencia(json, |n| {
        *n += 1;
        format!("outcomes-{n}.json")
    });
    parsear_outcomes(json, max, &tarea.requisito, pedidos)
        .unwrap_or_else(|e| desde_sonda(sin_veredicto(DIMENSION, e.to_string())))
}

/// Arma la muestra entera. Los mutantes que corrieron llevan su estado del reporte. Los demás llevan
/// el de `base`, con su duración. Sin veredicto de la corrida, devuelve `corrida` tal cual.
/// Los vivos copiados de la base suman hallazgo. Los de la corrida conservan los suyos.
fn mezclar_con_base(
    corrida: ResultadoMutacion,
    muestra: &[String],
    base: &[MutanteEstado],
    requisitos: &[Requisito],
) -> ResultadoMutacion {
    if corrida.sonda.valor.is_none() {
        return corrida;
    }
    let mutantes: Vec<MutanteEstado> = muestra
        .iter()
        .filter_map(|nombre| {
            corrida
                .mutantes
                .iter()
                .chain(base.iter())
                .find(|m| m.nombre == *nombre)
        })
        .cloned()
        .collect();
    let muertos = mutantes
        .iter()
        .filter(|m| m.estado != EstadoMutante::Vivo)
        .count() as u32;
    let total_muestra = mutantes.len() as u32;
    let mut sonda = corrida.sonda;
    sonda.hallazgos.extend(
        mutantes
            .iter()
            .filter(|m| {
                m.estado == EstadoMutante::Vivo
                    && !corrida.mutantes.iter().any(|c| c.nombre == m.nombre)
            })
            .map(|m| hallazgo_de_base(&m.nombre, requisitos)),
    );
    sonda.valor = Some(muertos as f32 / total_muestra as f32);
    ResultadoMutacion {
        sonda,
        muertos,
        vivos: total_muestra - muertos,
        muestra: total_muestra,
        mutantes,
        ..corrida
    }
}

/// Cuerpo de `sonda_mutacion_en`. Su resultado sale con la muestra de `mutantes`.
/// Con `cambios`, la muestra y el total son los mutantes que caen dentro del cambio.
/// `rojos` son los tests que nextest deja fuera si la base falla con `cargo test`.
/// `filtro` recibe el `-F` de la corrida, si llega a armarla.
fn medir_mutantes(
    ej: &dyn EjecutorHerramienta,
    tarea: &Tarea,
    cambios: Option<&BTreeMap<String, Vec<(u32, u32)>>>,
    rojos: &[String],
    filtro: &mut String,
) -> ResultadoMutacion {
    if tarea.lenguaje != "rust" {
        return desde_sonda(sin_veredicto(
            DIMENSION,
            "la sonda de mutación solo existe para Rust por ahora",
        ));
    }
    if let Some(r) = falta_herramienta(ej, DIMENSION, SONDA) {
        return desde_sonda(r);
    }
    // Primero el listado: da los nombres en orden. La corrida mide solo una muestra de `mutantes_max`.
    let listado = match ejecutar_mutacion(ej, &comando_de_listado(tarea)) {
        Ok(s) => s,
        Err(e) => return desde_sonda(sin_veredicto(DIMENSION, e.to_string())),
    };
    if listado.codigo != 0 {
        let base = format!(
            "no dejó listado de mutantes (cargo-mutants código {})",
            listado.codigo
        );
        return desde_sonda(sin_veredicto(DIMENSION, con_cola(base, &listado.stderr)));
    }
    let Some(json) = listado.archivos.get(ARCHIVO_LISTADO) else {
        let base = "no dejó listado de mutantes (falta listado.json)".to_string();
        return desde_sonda(sin_veredicto(DIMENSION, base));
    };
    guardar_en_evidencia(json, |_| ARCHIVO_LISTADO.to_string());
    let items = match leer_listado_completo(json) {
        Ok(items) => items,
        Err(motivo) => return desde_sonda(sin_veredicto(DIMENSION, motivo)),
    };
    let nombres: Vec<String> = items.iter().map(|i| i.name.clone()).collect();
    if nombres.is_empty() {
        return desde_sonda(ResultadoSonda {
            dimension: DIMENSION,
            valor: None,
            motivo: Some(MOTIVO_SIN_CODIGO_REPO.into()),
            hallazgos: Vec::new(),
        });
    }
    // Mutantes de cuerpo elegidos (nombre y primera línea cambiada). Solo entran si ningún mutante cae por línea.
    let mut cuerpo: Vec<(String, u32)> = Vec::new();
    let nombres = match cambios {
        Some(c) => {
            let dentro: Vec<String> = nombres
                .iter()
                .filter(|n| dentro_del_cambio(n, c))
                .cloned()
                .collect();
            if dentro.is_empty() {
                cuerpo = mutantes_de_cuerpo(&items, c);
                if cuerpo.is_empty() {
                    return desde_sonda(sin_veredicto(DIMENSION, MOTIVO_SIN_CODIGO_CAMBIO));
                }
                cuerpo.iter().map(|(n, _)| n.clone()).collect()
            } else {
                dentro
            }
        }
        None => nombres,
    };
    let max = mutantes_max(tarea);
    let total = nombres.len() as u32;
    let muestra = muestra_repartida(&nombres, max as usize);
    // Acotada a un archivo: la muestra se queda con sus mutantes. El total sigue siendo el del listado.
    let muestra = match archivo_acotado() {
        Some(archivo) => {
            let prefijo = format!("{archivo}:");
            let del_archivo: Vec<String> = muestra
                .into_iter()
                .filter(|n| n.starts_with(&prefijo))
                .collect();
            if del_archivo.is_empty() {
                let motivo =
                    format!("ningún mutante de la muestra es de {archivo}: no hay nada que medir");
                return desde_sonda(sin_veredicto(DIMENSION, motivo));
            }
            del_archivo
        }
        None => muestra,
    };
    let muestra_base = MUESTRA_DE_BASE.with(|m| m.borrow().clone());
    let mut resultado = match muestra_base {
        None => correr_pedidos(ej, tarea, &muestra, max, rojos, filtro),
        Some(base) => {
            // Hueco del Timeout: un test debilitado puede entrar en bucle con un mutante que la base dejaba
            // vivo. Ese mutante vence su plazo y el `Timeout` cuenta como muerto. Eso sube el valor del caso.
            // Nunca da una detección falsa: a lo sumo baja un poco la sensibilidad. El planner lo acepta.
            let pedidos = pedidos_de_base(&muestra, &base);
            let corrida = if pedidos.is_empty() && !muestra.is_empty() {
                desde_sonda(ResultadoSonda {
                    dimension: DIMENSION,
                    valor: Some(0.0),
                    motivo: None,
                    hallazgos: Vec::new(),
                })
            } else {
                correr_pedidos(ej, tarea, &pedidos, max, rojos, filtro)
            };
            // Los pedidos que cargo-mutants no corrió no entran a la muestra mezclada con la base: su
            // estado no lo midió la corrida. `sin_correr` y `fuera_de_la_muestra` de la corrida se conservan.
            let no_corridos: Vec<&String> = pedidos
                .iter()
                .filter(|p| corrida.sin_correr.contains(p))
                .collect();
            let medidos: Vec<String> = muestra
                .iter()
                .filter(|n| !no_corridos.contains(n))
                .cloned()
                .collect();
            mezclar_con_base(corrida, &medidos, &base, &tarea.requisito)
        }
    };
    // El reporte solo trae la muestra: el total real sale del listado.
    if resultado.sonda.valor.is_some() && total > max {
        resultado.truncado = true;
        resultado.total_conocido = Some(total);
    }
    // Un vivo de cuerpo se ubica en la primera línea cambiada que cubre su span, no en la del nombre.
    for hallazgo in resultado.sonda.hallazgos.iter_mut() {
        if let Some((_, linea)) = cuerpo.iter().find(|(n, _)| *n == hallazgo.cita) {
            hallazgo.linea = *linea;
            hallazgo.detalle = format!(
                "{DETALLE_VIVO} (mutante de cuerpo: reemplaza el cuerpo entero de la función)"
            );
        }
    }
    resultado
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::fs;

    const CON_ASSERTS: &str =
        include_str!("../../tests/fixtures/mutacion/outcomes-con-asserts.json");
    const SIN_ASSERTS: &str =
        include_str!("../../tests/fixtures/mutacion/outcomes-sin-asserts.json");
    const SIN_MUTANTES: &str =
        include_str!("../../tests/fixtures/mutacion/outcomes-sin-mutantes.json");

    /// Tarea mínima. `extra` agrega tablas al final, como `[pruebas]`.
    fn tarea_con(lenguaje: &str, extra: &str) -> Tarea {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = format!(
            "nombre = \"x\"\nlenguaje = \"{lenguaje}\"\nimagen = \"i\"\nspec = \"s\"\n\
             [contrato]\ncmd = \"c\"\n[oculto]\ncmd = \"o\"\n{extra}"
        );
        fs::write(dir.path().join("tarea.toml"), texto).expect("escribe tarea.toml");
        Tarea::cargar_de(dir.path()).expect("carga la tarea")
    }

    type Respuesta = Box<dyn Fn(&str) -> Result<SalidaHerramienta, ErrorOraculo>>;

    /// Ejecutor que registra los comandos y responde con `responde`.
    struct Falso {
        cmds: RefCell<Vec<String>>,
        responde: Respuesta,
    }

    impl Falso {
        fn nuevo(
            responde: impl Fn(&str) -> Result<SalidaHerramienta, ErrorOraculo> + 'static,
        ) -> Self {
            Falso {
                cmds: RefCell::new(Vec::new()),
                responde: Box::new(responde),
            }
        }
    }

    impl EjecutorHerramienta for Falso {
        fn ejecutar(&self, cmd: &str) -> Result<SalidaHerramienta, ErrorOraculo> {
            self.cmds.borrow_mut().push(cmd.to_string());
            (self.responde)(cmd)
        }
    }

    /// Listado en JSON, como `cargo mutants --list --json`, con estos nombres en orden.
    fn listado_json(nombres: &[&str]) -> String {
        let items: Vec<serde_json::Value> = nombres
            .iter()
            .map(|n| serde_json::json!({ "name": n }))
            .collect();
        serde_json::Value::Array(items).to_string()
    }

    /// Salida del listado: el JSON va en `listado.json`, como lo deja `comando_de_listado`.
    fn salida_listado(json: String) -> SalidaHerramienta {
        let mut s = SalidaHerramienta::default();
        s.archivos.insert(ARCHIVO_LISTADO.into(), json);
        s
    }

    /// Responde "presente" a `command -v cargo-mutants`, da los mutantes del reporte al listado y
    /// `json` a la corrida.
    fn con_reporte(json: &'static str) -> Falso {
        Falso::nuevo(move |cmd| {
            if cmd.starts_with("command -v") {
                return Ok(SalidaHerramienta::default());
            }
            if cmd.contains("--list") {
                // Un reporte que no se mide da un listado de un mutante: el motivo sale del reporte.
                let mut nombres = nombres_del_reporte(json);
                if nombres.is_empty() {
                    nombres.push("m".into());
                }
                let refs: Vec<&str> = nombres.iter().map(String::as_str).collect();
                return Ok(salida_listado(listado_json(&refs)));
            }
            let mut s = SalidaHerramienta::default();
            s.archivos.insert(ARCHIVO_OUTCOMES.into(), json.into());
            Ok(s)
        })
    }

    /// Listado de un mutante y una corrida que deja código 2 y ningún `outcomes.json`.
    fn sin_reporte() -> Falso {
        Falso::nuevo(|cmd| {
            if cmd.starts_with("command -v") {
                return Ok(SalidaHerramienta::default());
            }
            if cmd.contains("--list") {
                return Ok(salida_listado(listado_json(&["m"])));
            }
            Ok(SalidaHerramienta {
                codigo: 2,
                ..Default::default()
            })
        })
    }

    /// Nombres de la muestra de prueba. `->`, `+`, `(` y `.` son metacaracteres o flechas.
    const NOMBRES: [&str; 5] = [
        "src/a.rs:1:5: replace a -> u8 with 0",
        "src/a.rs:2:9: replace b + c with b - c",
        "src/a.rs:3:3: replace c(x) with d.e",
        "src/b.rs:4:1: replace d -> Vec<u8> with vec![]",
        "src/b.rs:5:1: replace e -> u8 with 7",
    ];

    /// Corrida con un mutante cazado por cada nombre.
    fn corrida_de(nombres: &[&str]) -> String {
        let mut outs = vec![serde_json::json!({"scenario": "Baseline", "summary": "Success"})];
        for (i, n) in nombres.iter().enumerate() {
            outs.push(serde_json::json!({
                "scenario": {"Mutant": {"name": n, "file": "src/a.rs",
                    "span": {"start": {"line": i + 1}}}},
                "summary": "CaughtMutant"
            }));
        }
        serde_json::json!({"total_mutants": nombres.len(), "outcomes": outs}).to_string()
    }

    /// Ejecutor que responde `listado` al listado y `corrida` a la corrida de mutación.
    fn con_listado_y_corrida(listado: String, corrida: String) -> Falso {
        Falso::nuevo(move |cmd| {
            if cmd.starts_with("command -v") {
                return Ok(SalidaHerramienta::default());
            }
            if cmd.contains("--list") {
                return Ok(salida_listado(listado.clone()));
            }
            let mut s = SalidaHerramienta::default();
            s.archivos.insert(ARCHIVO_OUTCOMES.into(), corrida.clone());
            Ok(s)
        })
    }

    /// Comandos registrados que son la corrida de mutación.
    fn corridas(ej: &Falso) -> Vec<String> {
        ej.cmds
            .borrow()
            .iter()
            .filter(|c| c.contains("--output /salida/mutants"))
            .cloned()
            .collect()
    }

    /// Tarea de Rust con `[pruebas]` de `mutantes_max`.
    fn tarea_pruebas(mutantes_max: u32) -> Tarea {
        tarea_con(
            "rust",
            &format!("\n[pruebas]\nmutantes_max = {mutantes_max}\nminutos_max = 20\n"),
        )
    }

    #[test]
    fn mutacion_escapa_metacaracteres_de_regex() {
        assert_eq!(
            escapar_regex("a+b(c).d->e<f|g[h]{i}^j$k*l?m\\n"),
            "a\\+b\\(c\\)\\.d->e<f\\|g\\[h\\]\\{i\\}\\^j\\$k\\*l\\?m\\\\n"
        );
    }

    #[test]
    fn mutacion_comilla_simple_no_rompe_el_shell() {
        let regex = format!("^(?:{})$", escapar_regex("src/a.rs: it's $HOME `x`"));
        let q = comilla_shell(&regex);
        let salida = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("printf %s {q}"))
            .output()
            .expect("corre sh");
        assert_eq!(String::from_utf8_lossy(&salida.stdout), regex);
    }

    /// Cien mutantes en tres archivos, 34/33/33, con nombres únicos.
    fn cien_mutantes() -> Vec<String> {
        (0..100)
            .map(|i| {
                let archivo = match i {
                    0..34 => "a",
                    34..67 => "b",
                    _ => "c",
                };
                format!("src/{archivo}.rs:{i}:1: replace f{i} -> u8 with 0")
            })
            .collect()
    }

    #[test]
    fn mutacion_corre_una_muestra_repartida_del_listado() {
        let t = tarea_pruebas(3);
        // Con 5 nombres y max 3, los índices son 0, 5/3=1 y 10/3=3.
        let elegidos = [NOMBRES[0], NOMBRES[1], NOMBRES[3]];
        let ej = con_listado_y_corrida(listado_json(&NOMBRES), corrida_de(&elegidos));
        let r = sonda_mutacion(&ej, &t);
        assert_eq!(r.muestra, 3);
        assert!(r.truncado);
        assert_eq!(r.total_conocido, Some(5));
        let cmds = corridas(&ej);
        assert_eq!(cmds.len(), 1, "una sola corrida: {cmds:?}");
        let esperado = "-F '^(?:src/a\\.rs:1:5: replace a -> u8 with 0|\
            src/a\\.rs:2:9: replace b \\+ c with b - c|\
            src/b\\.rs:4:1: replace d -> Vec<u8> with vec!\\[\\])$'";
        assert!(cmds[0].contains(esperado), "{}", cmds[0]);
        assert!(
            !cmds[0].contains("c\\(x\\)"),
            "no debe pedir el índice 2: {}",
            cmds[0]
        );
    }

    #[test]
    fn mutacion_muestra_de_cien_mutantes_cubre_los_tres_archivos() {
        let nombres = cien_mutantes();
        let refs: Vec<&str> = nombres.iter().map(String::as_str).collect();
        let t = tarea_pruebas(10);
        // Índices 0, 10, ..., 90: caen en a.rs, b.rs y c.rs.
        let elegidos: Vec<&str> = (0..10).map(|i| refs[i * 10]).collect();
        let ej = con_listado_y_corrida(listado_json(&refs), corrida_de(&elegidos));
        let _ = sonda_mutacion(&ej, &t);
        let cmds = corridas(&ej);
        assert_eq!(cmds.len(), 1, "una sola corrida: {cmds:?}");
        for archivo in ["src/a\\.rs", "src/b\\.rs", "src/c\\.rs"] {
            assert!(cmds[0].contains(archivo), "falta {archivo}: {}", cmds[0]);
        }
        assert!(
            !cmds[0].contains("src/a\\.rs:1:1:"),
            "la muestra no toma los primeros: {}",
            cmds[0]
        );
    }

    #[test]
    fn mutacion_muestra_repartida_toma_indices_i_por_total_sobre_max() {
        let nombres = cien_mutantes();
        let muestra = muestra_repartida(&nombres, 10);
        let esperada: Vec<String> = (0..10).map(|i| nombres[i * 10].clone()).collect();
        assert_eq!(muestra, esperada);
        // Total 5 y max 3: índices 0, 1 y 3.
        let cinco: Vec<String> = (0..5).map(|i| format!("m{i}")).collect();
        assert_eq!(muestra_repartida(&cinco, 3), ["m0", "m1", "m3"]);
    }

    #[test]
    fn mutacion_muestra_repartida_con_menos_mutantes_que_el_maximo_toma_todos() {
        let nombres: Vec<String> = (0..4).map(|i| format!("m{i}")).collect();
        assert_eq!(muestra_repartida(&nombres, 10), nombres);
        assert_eq!(muestra_repartida(&nombres, 4), nombres);
    }

    #[test]
    fn mutacion_listado_fallido_da_sin_veredicto_con_motivo() {
        let t = tarea_pruebas(3);
        let ej = Falso::nuevo(|cmd| {
            Ok(SalidaHerramienta {
                codigo: if cmd.starts_with("command -v") { 0 } else { 2 },
                ..Default::default()
            })
        });
        let r = sonda_mutacion(&ej, &t);
        assert_eq!(r.sonda.valor, None);
        let motivo = r.sonda.motivo.unwrap_or_default();
        assert!(motivo.starts_with("no dejó listado"), "{motivo}");
        assert!(corridas(&ej).is_empty(), "sin listado no corre la muestra");
    }

    #[test]
    fn mutacion_listado_ilegible_da_sin_veredicto_con_motivo() {
        let t = tarea_pruebas(3);
        let ej = con_listado_y_corrida("{no es json".into(), corrida_de(&NOMBRES[..1]));
        let r = sonda_mutacion(&ej, &t);
        assert_eq!(r.sonda.valor, None);
        let motivo = r.sonda.motivo.unwrap_or_default();
        assert!(motivo.contains("listado ilegible"), "{motivo}");
        assert!(corridas(&ej).is_empty());
    }

    #[test]
    fn mutacion_listado_vacio_es_sin_mutantes_para_medir() {
        let t = tarea_pruebas(3);
        let ej = con_listado_y_corrida("[]".into(), corrida_de(&NOMBRES[..1]));
        let r = sonda_mutacion(&ej, &t);
        assert_eq!(r.sonda.valor, None);
        assert_eq!(r.sonda.motivo.as_deref(), Some(MOTIVO_SIN_CODIGO_REPO));
        assert!(corridas(&ej).is_empty());
    }

    #[test]
    fn mutacion_listado_ilegible_no_usa_motivos_de_sin_codigo() {
        let t = tarea_pruebas(3);
        let ej = con_listado_y_corrida("{no es json".into(), corrida_de(&NOMBRES[..1]));
        let r = sonda_mutacion(&ej, &t);
        assert_eq!(r.sonda.valor, None);
        let motivo = r.sonda.motivo.unwrap_or_default();
        assert_ne!(motivo, MOTIVO_SIN_CODIGO_REPO);
        assert_ne!(motivo, MOTIVO_SIN_CODIGO_CAMBIO);
        assert!(corridas(&ej).is_empty());
    }

    #[test]
    fn mutacion_es_comando_de_mutacion_acepta_la_corrida_y_rechaza_el_resto() {
        let t = tarea_pruebas(3);
        let ej = con_listado_y_corrida(listado_json(&NOMBRES), corrida_de(&NOMBRES[..3]));
        let _ = sonda_mutacion(&ej, &t);
        let cmds = ej.cmds.borrow();
        let corrida = cmds
            .iter()
            .find(|c| c.contains("--output /salida/mutants"))
            .expect("hay corrida");
        let listado = cmds
            .iter()
            .find(|c| c.contains("--list"))
            .expect("hay listado");
        assert!(es_comando_de_mutacion(corrida), "{corrida}");
        assert!(!es_comando_de_mutacion(listado), "{listado}");
        assert!(!es_comando_de_mutacion("command -v cargo-mutants"));
        assert!(!es_comando_de_mutacion("echo hola"));
        assert!(es_comando_de_mutacion(&construir_comando(&t)));
    }

    fn falta_la_herramienta() -> Falso {
        Falso::nuevo(|cmd| {
            Ok(SalidaHerramienta {
                codigo: if cmd.starts_with("command -v") { 1 } else { 0 },
                ..Default::default()
            })
        })
    }

    #[test]
    fn mutacion_con_asserts_da_valor_uno_y_cero_hallazgos() {
        let r = parsear_outcomes(CON_ASSERTS, 60, &[], &nombres_del_reporte(CON_ASSERTS))
            .expect("parsea");
        assert_eq!(r.sonda.valor, Some(1.0));
        assert_eq!(r.sonda.motivo, None);
        assert!(r.sonda.hallazgos.is_empty());
        assert_eq!(r.muertos, 10);
        assert_eq!(r.vivos, 0);
        assert_eq!(r.muestra, 10);
        assert!(!r.truncado);
    }

    #[test]
    fn mutacion_sin_asserts_da_dos_novenos_y_siete_hallazgos_con_archivo_y_linea() {
        let r = parsear_outcomes(SIN_ASSERTS, 60, &[], &nombres_del_reporte(SIN_ASSERTS))
            .expect("parsea");
        let valor = r.sonda.valor.expect("valor");
        assert!((valor - 2.0 / 9.0).abs() < 1e-6, "valor {valor}");
        assert_eq!(r.muertos, 2);
        assert_eq!(r.vivos, 7);
        assert_eq!(r.sonda.hallazgos.len(), 7);
        for h in &r.sonda.hallazgos {
            assert_eq!(h.dimension, Dimension::Pruebas);
            assert_eq!(h.severidad, SEVERIDAD_VIVO);
            assert_eq!(h.archivo, "src/calc.rs");
            assert!(h.linea > 0, "la línea sale del span");
            assert_eq!(h.detalle, DETALLE_VIVO);
        }
    }

    #[test]
    fn mutacion_sin_asserts_puntaje_menor_que_con_asserts() {
        let con = parsear_outcomes(CON_ASSERTS, 60, &[], &nombres_del_reporte(CON_ASSERTS))
            .expect("parsea");
        let sin = parsear_outcomes(SIN_ASSERTS, 60, &[], &nombres_del_reporte(SIN_ASSERTS))
            .expect("parsea");
        assert!(sin.sonda.valor < con.sonda.valor);
    }

    #[test]
    fn mutacion_truncado_toma_los_primeros_cinco_en_orden() {
        // 20 mutantes viables: los 5 primeros se miden, en el orden del archivo.
        let mut outs = vec![r#"{"scenario":"Baseline","summary":"Success"}"#.to_string()];
        for i in 1..=20u32 {
            let resumen = if i <= 5 {
                "MissedMutant"
            } else {
                "CaughtMutant"
            };
            outs.push(format!(
                r#"{{"scenario":{{"Mutant":{{"name":"m{i}","file":"src/a.rs","span":{{"start":{{"line":{i},"column":1}}}}}}}},"summary":"{resumen}"}}"#
            ));
        }
        let json = format!(r#"{{"total_mutants":20,"outcomes":[{}]}}"#, outs.join(","));
        let r = parsear_outcomes(&json, 5, &[], &nombres_del_reporte(&json)).expect("parsea");
        assert_eq!(r.muestra, 5);
        assert!(r.truncado);
        assert_eq!(r.total_conocido, Some(20));
        // Los 5 primeros son los vivos: el hallazgo de cada uno sale de su línea.
        let lineas: Vec<u32> = r.sonda.hallazgos.iter().map(|h| h.linea).collect();
        assert_eq!(lineas, vec![1, 2, 3, 4, 5]);
        assert_eq!(r.sonda.valor, Some(0.0));
    }

    #[test]
    fn mutacion_baseline_failure_da_sin_veredicto_con_motivo() {
        let json = r#"{"outcomes":[{"scenario":"Baseline","summary":"Failure"}]}"#;
        let r = parsear_outcomes(json, 60, &[], &nombres_del_reporte(json)).expect("parsea");
        assert_eq!(r.sonda.valor, None);
        assert_eq!(
            r.sonda.motivo.as_deref(),
            Some("los tests del proyecto fallan sin mutaciones")
        );
    }

    #[test]
    fn mutacion_sin_viables_da_valor_none() {
        let json = r#"{"total_mutants":1,"outcomes":[{"scenario":"Baseline","summary":"Success"},
            {"scenario":{"Mutant":{"name":"m","file":"src/a.rs"}},"summary":"Unviable"}]}"#;
        let r = parsear_outcomes(json, 60, &[], &nombres_del_reporte(json)).expect("parsea");
        assert_eq!(r.sonda.valor, None);
        assert_eq!(r.sonda.motivo.as_deref(), Some(MOTIVO_SIN_VIABLES));
        assert_eq!(r.muestra, 0);
    }

    #[test]
    fn mutacion_todos_unviable_da_motivo_sin_viables() {
        let json = reporte_con(&[("m1", "Unviable"), ("m2", "Unviable")]);
        let r = parsear_outcomes(&json, 60, &[], &nombres_del_reporte(&json)).expect("parsea");
        assert_eq!(r.sonda.valor, None);
        assert_eq!(r.sonda.motivo.as_deref(), Some(MOTIVO_SIN_VIABLES));
        assert_eq!(r.muestra, 0);
    }

    #[test]
    fn mutacion_unviable_y_cazado_cuenta_solo_el_cazado() {
        let json = reporte_con(&[("u", "Unviable"), ("c", "CaughtMutant")]);
        let r = parsear_outcomes(&json, 60, &[], &nombres_del_reporte(&json)).expect("parsea");
        assert_eq!(r.muestra, 1);
        assert_eq!(r.sonda.valor, Some(1.0));
    }

    #[test]
    fn mutacion_unviable_y_timeout_cuenta_el_timeout() {
        // Un Timeout sigue siendo viable: entra en la muestra.
        let json = reporte_con(&[("u", "Unviable"), ("t", "Timeout")]);
        let r = parsear_outcomes(&json, 60, &[], &nombres_del_reporte(&json)).expect("parsea");
        assert_eq!(r.muestra, 1);
    }

    #[test]
    fn mutacion_sin_viables_con_listado_y_corrida_da_motivo_sin_viables() {
        let ej = con_listado_y_corrida(
            listado_json(&["a", "b"]),
            reporte_con(&[("a", "Unviable"), ("b", "Unviable")]),
        );
        let r = sonda_mutacion(&ej, &tarea_pruebas(10));
        assert_eq!(r.sonda.valor, None);
        assert_eq!(r.sonda.motivo.as_deref(), Some(MOTIVO_SIN_VIABLES));
    }

    #[test]
    fn mutacion_reporte_valido_sin_mutantes_da_motivo_sin_mutantes_para_medir() {
        let r = parsear_outcomes(SIN_MUTANTES, 60, &[], &nombres_del_reporte(SIN_MUTANTES))
            .expect("parsea");
        assert_eq!(r.sonda.valor, None);
        assert!(r.sonda.hallazgos.is_empty());
        let motivo = r.sonda.motivo.unwrap_or_default();
        assert!(motivo.starts_with("sin mutantes para medir"), "{motivo}");
    }

    #[test]
    fn mutacion_sin_reporte_motivo_empieza_con_no_dejo_reporte() {
        let t = tarea_con("rust", "");
        let r = sonda_mutacion(&sin_reporte(), &t);
        let motivo = r.sonda.motivo.unwrap_or_default();
        assert!(motivo.starts_with("no dejó reporte"), "{motivo}");
    }

    #[test]
    fn mutacion_los_dos_motivos_de_cero_mutantes_son_distintos() {
        let t = tarea_con("rust", "");
        let motivo_sin_reporte = sonda_mutacion(&sin_reporte(), &t)
            .sonda
            .motivo
            .unwrap_or_default();
        let motivo_sin_mutantes =
            parsear_outcomes(SIN_MUTANTES, 60, &[], &nombres_del_reporte(SIN_MUTANTES))
                .expect("parsea")
                .sonda
                .motivo
                .unwrap_or_default();
        assert!(!motivo_sin_reporte.is_empty());
        assert!(!motivo_sin_mutantes.is_empty());
        assert_ne!(motivo_sin_reporte, motivo_sin_mutantes);
    }

    #[test]
    fn mutacion_json_roto_es_error_de_infraestructura() {
        let r = parsear_outcomes("{no es json", 60, &[], &nombres_del_reporte("{no es json"));
        assert!(matches!(r, Err(ErrorOraculo::Infra(_))));
    }

    #[test]
    fn mutacion_mutantes_max_cero_es_error_de_infraestructura() {
        assert!(matches!(
            parsear_outcomes(CON_ASSERTS, 0, &[], &nombres_del_reporte(CON_ASSERTS)),
            Err(ErrorOraculo::Infra(_))
        ));
    }

    #[test]
    fn mutacion_construir_comando_usa_los_minutos_de_la_tarea() {
        let t = tarea_con("rust", "[pruebas]\nmutantes_max = 60\nminutos_max = 20\n");
        let cmd = construir_comando(&t);
        assert!(cmd.contains("timeout 1200"), "{cmd}");
        assert!(cmd.contains("cargo mutants"));
        assert!(cmd.contains("cp -a /repo /salida/work"));
        assert!(cmd.contains("--offline"));
        assert!(cmd.starts_with(PRELUDIO), "empieza con el preludio");
        assert!(cmd.contains("/salida/mutants/mutants.out/outcomes.json /salida/outcomes.json"));
    }

    #[test]
    fn mutacion_construir_comando_sin_pruebas_usa_los_defaults() {
        let t = tarea_con("rust", "");
        let cmd = construir_comando(&t);
        assert!(
            cmd.contains(&format!("timeout {}", MINUTOS_MAX_DEFECTO * 60)),
            "{cmd}"
        );
    }

    #[test]
    fn mutacion_con_alcance_lleva_package_y_features_en_listado_y_corrida() {
        let t = tarea_con(
            "rust",
            "[alcance]\npaquetes = [\"clap_complete\"]\nfeatures = [\"unstable-dynamic\"]\n",
        );
        let alcance = " --package clap_complete --features unstable-dynamic";
        let listado = comando_de_listado(&t);
        assert!(
            listado.contains(&format!("--no-shuffle{alcance}")),
            "{listado}"
        );
        assert!(es_comando_de_listado(&listado), "{listado}");
        let corrida = comando_de_corrida(&t, "");
        assert!(
            corrida.contains(&format!("--no-shuffle{alcance}")),
            "{corrida}"
        );
        assert!(es_comando_de_mutacion(&corrida), "{corrida}");
        assert!(
            corrida.contains("--output /salida/mutants -- --offline"),
            "{corrida}"
        );
        let filtrada = comando_de_corrida(&t, &filtro_de(&["a".to_string()]));
        assert_eq!(pedidos_del_comando(&filtrada), Some(vec!["a".to_string()]));
    }

    #[test]
    fn mutacion_con_alcance_todas_las_features_lleva_all_features_sin_tras_el_guion() {
        let t = tarea_con("rust", "[alcance]\ntodas_las_features = true\n");
        let listado = comando_de_listado(&t);
        assert!(listado.contains("--no-shuffle --all-features"), "{listado}");
        let corrida = comando_de_corrida(&t, "");
        assert!(corrida.contains("--no-shuffle --all-features"), "{corrida}");
        let tras_guion = corrida.split(" -- ").nth(1).unwrap_or("");
        assert!(!tras_guion.contains("--all-features"), "{corrida}");
        assert!(!tras_guion.contains("--package"), "{corrida}");
    }

    #[test]
    fn mutacion_acotada_no_lleva_file_en_listado_ni_corrida() {
        con_archivo_acotado(Some("src/a.rs"), || {
            let listado = comando_de_listado(&tarea_pruebas(5));
            assert!(!listado.contains("--file"), "{listado}");
            assert!(es_comando_de_listado(&listado), "{listado}");
            let corrida = comando_de_corrida(&tarea_pruebas(5), "");
            assert!(!corrida.contains("--file"), "{corrida}");
            assert!(es_comando_de_mutacion(&corrida), "{corrida}");
        });
    }

    #[test]
    fn mutacion_listado_y_corrida_excluyen_los_delete_field() {
        // cargo-mutants 27.1.0 ignora `-F` en los mutantes "delete field ... from struct ... expression".
        let exclusion = " --exclude-re 'delete field .* from struct .* expression'";
        let listado = comando_de_listado(&tarea_pruebas(5));
        assert!(listado.contains(exclusion), "{listado}");
        let corrida = comando_de_corrida(&tarea_pruebas(5), "");
        assert!(corrida.contains(exclusion), "{corrida}");
    }

    #[test]
    fn mutacion_sin_acotar_los_comandos_son_iguales_a_hoy() {
        assert_eq!(archivo_acotado(), None);
        let listado = comando_de_listado(&tarea_pruebas(5));
        assert_eq!(
            listado,
            format!(
                "{PRELUDIO}cp -a /repo /salida/work && cd /salida/work && \
                 cargo mutants --list --json --no-shuffle --exclude-re 'delete field .* from struct .* expression' > /salida/listado.json"
            )
        );
        let corrida = comando_de_corrida(&tarea_pruebas(5), "");
        assert!(!corrida.contains("--file"), "{corrida}");
        assert!(
            corrida.contains("--output /salida/mutants -- --offline"),
            "{corrida}"
        );
    }

    #[test]
    fn mutacion_con_archivo_acotado_restaura_tras_f_y_tras_un_panico() {
        assert_eq!(archivo_acotado(), None);
        con_archivo_acotado(Some("src/a.rs"), || {
            assert_eq!(archivo_acotado().as_deref(), Some("src/a.rs"));
            con_archivo_acotado(Some("src/b.rs"), || {
                assert_eq!(archivo_acotado().as_deref(), Some("src/b.rs"));
            });
            assert_eq!(archivo_acotado().as_deref(), Some("src/a.rs"));
        });
        assert_eq!(archivo_acotado(), None, "tras f vuelve el anterior");
        let panico = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            con_archivo_acotado(Some("src/c.rs"), || panic!("a propósito"));
        }));
        assert!(panico.is_err());
        assert_eq!(archivo_acotado(), None, "tras un pánico también vuelve");
    }

    #[test]
    fn mutacion_acotada_no_nombra_otro_archivo_en_ningun_comando() {
        let nombres = [
            "src/a.rs:1:5: replace a -> u8 with 0",
            "src/a.rs:2:9: replace b + c with b - c",
        ];
        let ej = con_listado_y_corrida(listado_json(&nombres), corrida_de(&nombres));
        let r = con_archivo_acotado(Some("src/a.rs"), || sonda_mutacion(&ej, &tarea_pruebas(5)));
        assert!(r.sonda.valor.is_some(), "{:?}", r.sonda.motivo);
        let cmds = ej.cmds.borrow();
        let de_mutantes: Vec<&String> = cmds
            .iter()
            .filter(|c| c.contains("cargo mutants"))
            .collect();
        assert_eq!(de_mutantes.len(), 2, "listado y corrida: {cmds:?}");
        for cmd in cmds.iter() {
            assert!(!cmd.contains("src/b.rs"), "nombra otro archivo: {cmd}");
            assert!(!cmd.contains("--file"), "{cmd}");
        }
        assert!(de_mutantes[1].contains("-F "), "{}", de_mutantes[1]);
    }

    #[test]
    fn mutacion_acotada_corre_solo_la_muestra_de_su_archivo() {
        let nombres = cien_mutantes();
        let refs: Vec<&str> = nombres.iter().map(String::as_str).collect();
        let t = tarea_pruebas(10);
        // Muestra de la base: índices 0, 10, ..., 90. De b.rs (índices 34..67) caen 40, 50 y 60.
        // El 60 queda lejos del inicio: el filtro debe mirar toda la muestra.
        // La corrida real solo trae los mutantes que pide `-F`: los tres de b.rs.
        let de_b = [refs[40], refs[50], refs[60]];
        let ej = con_listado_y_corrida(listado_json(&refs), corrida_de(&de_b));
        let r = con_archivo_acotado(Some("src/b.rs"), || sonda_mutacion(&ej, &t));
        assert!(r.sonda.valor.is_some(), "{:?}", r.sonda.motivo);
        assert_eq!(r.muestra, 3, "la muestra acotada tiene 3 mutantes");
        assert_eq!(
            r.total_conocido,
            Some(100),
            "el total sale del listado entero"
        );
        let cmds = corridas(&ej);
        assert_eq!(cmds.len(), 1, "una sola corrida: {cmds:?}");
        let pedidos = de_b.map(escapar_regex);
        let esperado = format!(
            " -F {}",
            comilla_shell(&format!("^(?:{})$", pedidos.join("|")))
        );
        assert!(cmds[0].contains(&esperado), "{esperado}\n{}", cmds[0]);
    }

    #[test]
    fn mutacion_ningun_comando_lleva_file_con_ni_sin_acotado() {
        let nombres = cien_mutantes();
        let refs: Vec<&str> = nombres.iter().map(String::as_str).collect();
        let base: Vec<&str> = (0..10).map(|i| refs[i * 10]).collect();
        for acotado in [None, Some("src/b.rs")] {
            let ej = con_listado_y_corrida(listado_json(&refs), corrida_de(&base));
            let _ = con_archivo_acotado(acotado, || sonda_mutacion(&ej, &tarea_pruebas(10)));
            let cmds = ej.cmds.borrow();
            assert_eq!(cmds.len(), 3, "sonda, listado y corrida: {cmds:?}");
            for cmd in cmds.iter() {
                assert!(!cmd.contains("--file"), "{acotado:?}: {cmd}");
            }
        }
    }

    #[test]
    fn mutacion_acotada_sin_mutantes_del_archivo_da_sin_veredicto() {
        let nombres = cien_mutantes();
        let refs: Vec<&str> = nombres.iter().map(String::as_str).collect();
        let ej = con_listado_y_corrida(listado_json(&refs), corrida_de(&refs[..1]));
        let r = con_archivo_acotado(Some("src/z.rs"), || sonda_mutacion(&ej, &tarea_pruebas(10)));
        assert_eq!(r.sonda.valor, None);
        let motivo = r.sonda.motivo.unwrap_or_default();
        assert!(motivo.contains("src/z.rs"), "{motivo}");
        assert!(
            corridas(&ej).is_empty(),
            "sin mutantes del archivo no corre la muestra"
        );
    }

    /// Rangos de `cambios` con un solo archivo y un solo rango.
    fn cambio_en(archivo: &str, desde: u32, hasta: u32) -> BTreeMap<String, Vec<(u32, u32)>> {
        BTreeMap::from([(archivo.to_string(), vec![(desde, hasta)])])
    }

    #[test]
    fn mutacion_con_cambios_filtra_la_corrida_a_los_mutantes_dentro() {
        let nombres = [
            "src/a.rs:9:5: replace x -> u8 with 0",
            "src/a.rs:10:5: replace y -> u8 with 0",
            "src/a.rs:20:1: replace z -> u8 with 0",
            "src/a.rs:21:1: replace w -> u8 with 0",
            "src/b.rs:12:1: replace v -> u8 with 0",
            "src/a.rs:15:2: replace u -> u8 with 0",
        ];
        let dentro = [nombres[1], nombres[2], nombres[5]];
        let t = tarea_pruebas(10);
        let ej = con_listado_y_corrida(listado_json(&nombres), corrida_de(&dentro));
        let cambios = cambio_en("src/a.rs", 10, 20);
        let r = sonda_mutacion_en(&ej, &t, Some(&cambios));
        assert!(r.sonda.valor.is_some(), "{:?}", r.sonda.motivo);
        assert_eq!(r.muestra, 3);
        let cmds = corridas(&ej);
        assert_eq!(cmds.len(), 1, "una sola corrida: {cmds:?}");
        let esperados: Vec<String> = dentro.iter().map(|n| n.to_string()).collect();
        assert!(cmds[0].contains(&filtro_de(&esperados)), "{}", cmds[0]);
        assert!(!cmds[0].contains("src/b"), "{}", cmds[0]);
        assert!(!cmds[0].contains("a\\.rs:9:"), "{}", cmds[0]);
        assert!(!cmds[0].contains("a\\.rs:21:"), "{}", cmds[0]);
    }

    #[test]
    fn mutacion_con_cambios_sin_mutantes_dentro_da_sin_veredicto() {
        let nombres = cien_mutantes();
        let refs: Vec<&str> = nombres.iter().map(String::as_str).collect();
        let ej = con_listado_y_corrida(listado_json(&refs), corrida_de(&refs[..1]));
        let cambios = cambio_en("src/a.rs", 500, 600);
        let r = sonda_mutacion_en(&ej, &tarea_pruebas(10), Some(&cambios));
        assert_eq!(r.sonda.valor, None);
        assert_eq!(
            r.sonda.motivo.as_deref(),
            Some(MOTIVO_SIN_CODIGO_CAMBIO),
            "{:?}",
            r.sonda.motivo
        );
        assert!(
            corridas(&ej).is_empty(),
            "sin mutantes dentro no corre la muestra"
        );
    }

    #[test]
    fn mutacion_sin_cambios_es_igual_a_sonda_mutacion() {
        let nombres = cien_mutantes();
        let refs: Vec<&str> = nombres.iter().map(String::as_str).collect();
        let base: Vec<&str> = (0..10).map(|i| refs[i * 10]).collect();
        let t = tarea_pruebas(10);
        let ej_a = con_listado_y_corrida(listado_json(&refs), corrida_de(&base));
        let a = sonda_mutacion(&ej_a, &t);
        let ej_b = con_listado_y_corrida(listado_json(&refs), corrida_de(&base));
        let b = sonda_mutacion_en(&ej_b, &t, None);
        assert_eq!(a.sonda.valor, b.sonda.valor);
        assert_eq!(a.muestra, b.muestra);
        assert_eq!(a.total_conocido, b.total_conocido);
        assert_eq!(a.truncado, b.truncado);
        assert_eq!(*ej_a.cmds.borrow(), *ej_b.cmds.borrow());
    }

    #[test]
    fn dentro_del_cambio_incluye_los_bordes_y_descarta_lo_de_afuera() {
        let cambios = BTreeMap::from([
            ("src/a.rs".to_string(), vec![(10, 20), (30, 30)]),
            ("src/b.rs".to_string(), vec![(5, 5)]),
        ]);
        assert!(
            dentro_del_cambio("src/a.rs:10:1: x", &cambios),
            "borde inferior"
        );
        assert!(
            dentro_del_cambio("src/a.rs:20:9: x", &cambios),
            "borde superior"
        );
        assert!(dentro_del_cambio("src/a.rs:15:1: x", &cambios), "interior");
        assert!(
            dentro_del_cambio("src/a.rs:30:1: x", &cambios),
            "rango de una línea"
        );
        assert!(
            dentro_del_cambio("src/b.rs:5:1: x", &cambios),
            "b.rs de una línea"
        );
        assert!(
            !dentro_del_cambio("src/a.rs:9:1: x", &cambios),
            "antes del rango"
        );
        assert!(
            !dentro_del_cambio("src/a.rs:21:1: x", &cambios),
            "entre rangos"
        );
        assert!(
            !dentro_del_cambio("src/a.rs:31:1: x", &cambios),
            "después del último"
        );
        assert!(
            !dentro_del_cambio("src/c.rs:12:1: x", &cambios),
            "archivo fuera del mapa"
        );
        assert!(
            !dentro_del_cambio("src/a.rs: sin línea", &cambios),
            "sin línea"
        );
        assert!(!dentro_del_cambio("src/a.rs", &cambios), "solo archivo");
        assert!(
            !dentro_del_cambio("src/a.rs:abc:1: x", &cambios),
            "línea no numérica"
        );
        assert!(!dentro_del_cambio("sin prefijo", &cambios), "sin archivo");
    }

    #[test]
    fn mutacion_con_cambios_mas_mutantes_que_el_tope_reparte_la_muestra_dentro() {
        // Listado: un mutante de b.rs, diez de a.rs (líneas 1..=10) y otro de b.rs.
        // Dentro del cambio son diez: con tope 3, índices 0, 3 y 6 de esos diez.
        let mut nombres: Vec<String> = vec!["src/b.rs:1:1: replace p -> u8 with 0".into()];
        nombres.extend((1..=10).map(|i| format!("src/a.rs:{i}:1: replace f{i} -> u8 with 0")));
        nombres.push("src/b.rs:2:1: replace q -> u8 with 0".into());
        let refs: Vec<&str> = nombres.iter().map(String::as_str).collect();
        let esperados: Vec<String> = [1, 4, 7]
            .iter()
            .map(|i| format!("src/a.rs:{i}:1: replace f{i} -> u8 with 0"))
            .collect();
        let refs_pedidos: Vec<&str> = esperados.iter().map(String::as_str).collect();
        let ej = con_listado_y_corrida(listado_json(&refs), corrida_de(&refs_pedidos));
        let cambios = cambio_en("src/a.rs", 1, 10);
        let r = sonda_mutacion_en(&ej, &tarea_pruebas(3), Some(&cambios));
        assert!(r.sonda.valor.is_some(), "{:?}", r.sonda.motivo);
        assert_eq!(r.muestra, 3);
        assert!(r.truncado, "10 dentro del cambio y tope 3");
        assert_eq!(r.total_conocido, Some(10));
        let cmds = corridas(&ej);
        assert_eq!(cmds.len(), 1, "una sola corrida: {cmds:?}");
        assert!(cmds[0].contains(&filtro_de(&esperados)), "{}", cmds[0]);
    }

    #[test]
    fn mutacion_sonda_ausente_no_corre_el_comando_largo() {
        let t = tarea_con("rust", "");
        let ej = falta_la_herramienta();
        let r = sonda_mutacion(&ej, &t);
        assert_eq!(r.sonda.valor, None);
        assert_eq!(
            r.sonda.motivo.as_deref(),
            Some("cargo-mutants no está en la imagen de evaluación")
        );
        let cmds = ej.cmds.borrow();
        assert!(
            !cmds.iter().any(|c| c.contains("cargo mutants")),
            "no debe correr cargo mutants: {cmds:?}"
        );
    }

    #[test]
    fn mutacion_sonda_presente_con_fixture_da_resultado_esperado() {
        let t = tarea_con("rust", "");
        let ej = con_reporte(SIN_ASSERTS);
        let r = sonda_mutacion(&ej, &t);
        let valor = r.sonda.valor.expect("valor");
        assert!((valor - 2.0 / 9.0).abs() < 1e-6);
        assert_eq!(r.sonda.hallazgos.len(), 7);
        assert!(ej.cmds.borrow().iter().any(|c| c.contains("cargo mutants")));
    }

    #[test]
    fn mutacion_lenguaje_no_rust_da_sin_veredicto() {
        let t = tarea_con("python", "");
        let ej = con_reporte(CON_ASSERTS);
        let r = sonda_mutacion(&ej, &t);
        assert_eq!(r.sonda.valor, None);
        assert!(ej.cmds.borrow().is_empty(), "no corre nada para Python");
    }

    #[test]
    fn mutacion_sin_reporte_da_sin_veredicto() {
        let t = tarea_con("rust", "");
        let r = sonda_mutacion(&sin_reporte(), &t);
        assert_eq!(r.sonda.valor, None);
        assert!(
            r.sonda
                .motivo
                .unwrap_or_default()
                .contains("no dejó reporte")
        );
    }

    #[test]
    fn mutacion_reporte_roto_da_sin_veredicto() {
        let t = tarea_con("rust", "");
        let ej = con_reporte("{roto");
        let r = sonda_mutacion(&ej, &t);
        assert_eq!(r.sonda.valor, None);
        assert!(r.sonda.motivo.is_some());
    }

    /// Motivo de la sonda cuando el reporte no da veredicto. Falla si no hay motivo.
    fn motivo_de(json: &'static str) -> (Option<f32>, String) {
        let t = tarea_con("rust", "");
        let r = sonda_mutacion(&con_reporte(json), &t);
        (r.sonda.valor, r.sonda.motivo.unwrap_or_default())
    }

    #[test]
    fn mutacion_reporte_vacio_es_sin_veredicto() {
        let (valor, motivo) = motivo_de("");
        assert_eq!(valor, None);
        assert!(motivo.starts_with("no dejó reporte"), "{motivo}");
    }

    #[test]
    fn mutacion_reporte_truncado_es_sin_veredicto() {
        let (valor, motivo) = motivo_de(r#"{"outcomes":[{"scenario":"Baseline""#);
        assert_eq!(valor, None);
        assert!(motivo.contains("JSON truncado"), "{motivo}");
    }

    #[test]
    fn mutacion_sin_clave_outcomes_es_sin_veredicto() {
        let (valor, motivo) = motivo_de("{}");
        assert_eq!(valor, None);
        assert!(motivo.contains("sin marca de fin"), "{motivo}");
    }

    #[test]
    fn mutacion_lista_outcomes_vacia_es_sin_veredicto() {
        let (valor, motivo) = motivo_de(r#"{"outcomes":[]}"#);
        assert_eq!(valor, None);
        assert!(motivo.contains("sin marca de fin"), "{motivo}");
    }

    #[test]
    fn mutacion_sin_baseline_es_sin_veredicto() {
        let json = r#"{"outcomes":[{"scenario":{"Mutant":{"name":"m","file":"src/a.rs"}},"summary":"CaughtMutant"}]}"#;
        let (valor, motivo) = motivo_de(json);
        assert_eq!(valor, None);
        assert!(motivo.contains("sin marca de fin"), "{motivo}");
    }

    #[test]
    fn mutacion_reporte_valido_con_asserts_sigue_dando_uno() {
        let r = sonda_mutacion(&con_reporte(CON_ASSERTS), &tarea_con("rust", ""));
        assert_eq!(r.sonda.valor, Some(1.0));
        assert_eq!(r.sonda.motivo, None);
    }

    #[test]
    fn mutacion_reporte_con_2_mutantes_de_50_es_reporte_truncado() {
        let json = r#"{"total_mutants":50,"outcomes":[{"scenario":"Baseline","summary":"Success"},{"scenario":{"Mutant":{"name":"m1","file":"src/a.rs","span":{"start":{"line":3}}}},"summary":"CaughtMutant"},{"scenario":{"Mutant":{"name":"m2","file":"src/a.rs","span":{"start":{"line":4}}}},"summary":"MissedMutant"}]}"#;
        let (valor, motivo) = motivo_de(json);
        assert_eq!(valor, None);
        assert!(motivo.contains("reporte truncado"), "{motivo}");
    }

    #[test]
    fn mutacion_reporte_sin_total_mutants_con_mutantes_es_reporte_truncado() {
        let json = r#"{"outcomes":[{"scenario":"Baseline","summary":"Success"},{"scenario":{"Mutant":{"name":"m1","file":"src/a.rs"}},"summary":"CaughtMutant"}]}"#;
        let (valor, motivo) = motivo_de(json);
        assert_eq!(valor, None);
        assert!(motivo.contains("reporte truncado"), "{motivo}");
    }

    /// Cinco mutantes viables y uno `Unviable`, con dos muertos (uno `Timeout`) y dos vivos.
    const MUERTOS_MIXTOS: &str = r#"{"total_mutants":5,"outcomes":[
        {"scenario":"Baseline","summary":"Success"},
        {"scenario":{"Mutant":{"name":"a1","file":"src/a.rs","span":{"start":{"line":1}}}},"summary":"CaughtMutant"},
        {"scenario":{"Mutant":{"name":"a2","file":"src/a.rs","span":{"start":{"line":2}}}},"summary":"Unviable"},
        {"scenario":{"Mutant":{"name":"b3","file":"src/b.rs","span":{"start":{"line":3}}}},"summary":"MissedMutant"},
        {"scenario":{"Mutant":{"name":"b4","file":"src/b.rs","span":{"start":{"line":4}}}},"summary":"Timeout"},
        {"scenario":{"Mutant":{"name":"c5","file":"src/c.rs","span":{"start":{"line":5}}}},"summary":"CaughtMutant"}]}"#;

    fn muerto(archivo: &str, linea: u32, nombre: &str) -> MutanteMuerto {
        MutanteMuerto {
            archivo: archivo.into(),
            linea,
            nombre: nombre.into(),
            tests: Vec::new(),
        }
    }

    #[test]
    fn mutantes_muertos_devuelve_los_muertos_de_la_muestra_en_orden() {
        let muertos =
            mutantes_muertos(MUERTOS_MIXTOS, &nombres_del_reporte(MUERTOS_MIXTOS), 60, "");
        assert_eq!(
            muertos,
            vec![
                muerto("src/a.rs", 1, "a1"),
                muerto("src/b.rs", 4, "b4"),
                muerto("src/c.rs", 5, "c5"),
            ]
        );
    }

    #[test]
    fn mutantes_muertos_recorta_a_la_muestra_de_mutantes_max() {
        // Los viables en orden: a1 (muerto), b3 (vivo), b4 (muerto), c5 (muerto).
        assert_eq!(
            mutantes_muertos(MUERTOS_MIXTOS, &nombres_del_reporte(MUERTOS_MIXTOS), 1, ""),
            vec![muerto("src/a.rs", 1, "a1")]
        );
        assert_eq!(
            mutantes_muertos(MUERTOS_MIXTOS, &nombres_del_reporte(MUERTOS_MIXTOS), 3, ""),
            vec![muerto("src/a.rs", 1, "a1"), muerto("src/b.rs", 4, "b4")]
        );
    }

    #[test]
    fn mutantes_muertos_coincide_con_los_muertos_de_parsear_outcomes() {
        let muertos = mutantes_muertos(SIN_ASSERTS, &nombres_del_reporte(SIN_ASSERTS), 60, "");
        let r = parsear_outcomes(SIN_ASSERTS, 60, &[], &nombres_del_reporte(SIN_ASSERTS))
            .expect("parsea");
        assert_eq!(muertos.len(), r.muertos as usize);
        assert!(muertos.iter().all(|m| m.archivo == "src/calc.rs"));
    }

    #[test]
    fn mutantes_muertos_json_ilegible_vacio_o_sin_veredicto_es_vacio() {
        assert!(mutantes_muertos("", &nombres_del_reporte(""), 60, "").is_empty());
        assert!(
            mutantes_muertos("{no es json", &nombres_del_reporte("{no es json"), 60, "").is_empty()
        );
        let sin_baseline = r#"{"outcomes":[{"scenario":{"Mutant":{"name":"m","file":"src/a.rs"}},"summary":"CaughtMutant"}]}"#;
        assert!(
            mutantes_muertos(sin_baseline, &nombres_del_reporte(sin_baseline), 60, "").is_empty()
        );
        assert!(
            mutantes_muertos(MUERTOS_MIXTOS, &nombres_del_reporte(MUERTOS_MIXTOS), 0, "")
                .is_empty()
        );
    }

    const CON_LOGS: &str = include_str!("../../tests/fixtures/mutacion/outcomes-con-logs.json");
    const TESTS_FALLIDOS: &str = include_str!("../../tests/fixtures/mutacion/tests-fallidos.txt");

    #[test]
    fn mutantes_muertos_cruza_log_path_con_los_tests_fallidos() {
        let muertos =
            mutantes_muertos(CON_LOGS, &nombres_del_reporte(CON_LOGS), 60, TESTS_FALLIDOS);
        assert_eq!(muertos.len(), 3, "{muertos:?}");
        assert_eq!(muertos[0].tests, vec!["t::ok"]);
        assert_eq!(
            muertos[2].tests,
            vec!["db::tests::zset", "db::tests::zset_vacio"]
        );
    }

    #[test]
    fn mutantes_muertos_timeout_queda_con_tests_vacios() {
        let muertos =
            mutantes_muertos(CON_LOGS, &nombres_del_reporte(CON_LOGS), 60, TESTS_FALLIDOS);
        let timeout = &muertos[1];
        assert_eq!(
            timeout.nombre,
            "src/lib.rs:9:5: replace resta -> i32 with 0"
        );
        assert!(timeout.tests.is_empty(), "{timeout:?}");
    }

    #[test]
    fn mutantes_muertos_sin_log_path_o_sin_entrada_da_tests_vacios() {
        let json = r#"{"total_mutants":1,"outcomes":[{"scenario":"Baseline","summary":"Success"},{"scenario":{"Mutant":{"name":"m","file":"src/a.rs","span":{"start":{"line":2}}}},"summary":"CaughtMutant"}]}"#;
        let muertos = mutantes_muertos(json, &nombres_del_reporte(json), 60, TESTS_FALLIDOS);
        assert_eq!(muertos.len(), 1);
        assert!(muertos[0].tests.is_empty(), "{muertos:?}");
    }

    #[test]
    fn mutantes_muertos_tests_en_orden_del_archivo_sin_duplicados() {
        let json = r#"{"total_mutants":1,"outcomes":[{"scenario":"Baseline","summary":"Success"},{"scenario":{"Mutant":{"name":"m","file":"src/a.rs","span":{"start":{"line":2}}}},"summary":"CaughtMutant","log_path":"log/a.log"}]}"#;
        let texto = "log/a.log:test z::uno ... FAILED\nlog/a.log:test a::dos ... FAILED\n\
                     log/a.log:test z::uno ... FAILED\n";
        let muertos = mutantes_muertos(json, &nombres_del_reporte(json), 60, texto);
        assert_eq!(muertos[0].tests, vec!["z::uno", "a::dos"]);
    }

    #[test]
    fn mutacion_comando_de_corrida_deja_tests_fallidos_antes_del_cp() {
        let cmd = comando_de_corrida(&tarea_pruebas(5), "");
        assert!(
            cmd.contains(
                "(cd /salida/mutants/mutants.out && grep -H '^test .* \\.\\.\\. FAILED$' log/*.log) > /salida/tests-fallidos.txt 2>/dev/null;"
            ),
            "{cmd}"
        );
        let grep = cmd.find("grep -H").expect("tiene el grep");
        let cp = cmd
            .find("cp /salida/mutants/mutants.out/outcomes.json")
            .expect("tiene el cp");
        assert!(grep < cp, "el grep va antes del cp: {cmd}");
        assert!(
            cmd.trim_end()
                .ends_with("/salida/outcomes.json 2>/dev/null"),
            "termina con el cp: {cmd}"
        );
        assert!(es_comando_de_mutacion(&cmd), "{cmd}");
    }

    /// Mutante de la muestra con su estado, para los tests de `mutantes_cambiados`.
    fn est(nombre: &str, estado: EstadoMutante) -> MutanteEstado {
        MutanteEstado {
            nombre: nombre.into(),
            estado,
            duracion_segundos: None,
        }
    }

    #[test]
    fn mutacion_muestra_da_muerto_vivo_y_vencido_en_orden() {
        // Los viables en orden: a1 caza, a2 no compila (no cuenta), b3 se escapa, b4 agota el tiempo, c5 caza.
        let r = parsear_outcomes(
            MUERTOS_MIXTOS,
            60,
            &[],
            &nombres_del_reporte(MUERTOS_MIXTOS),
        )
        .expect("parsea");
        assert_eq!(
            r.mutantes,
            vec![
                est("a1", EstadoMutante::Muerto),
                est("b3", EstadoMutante::Vivo),
                est("b4", EstadoMutante::Vencido),
                est("c5", EstadoMutante::Muerto),
            ]
        );
    }

    #[test]
    fn mutacion_sonda_deja_su_muestra_y_tomar_muestra_la_saca() {
        let r = sonda_mutacion(&con_reporte(MUERTOS_MIXTOS), &tarea_pruebas(60));
        assert_eq!(r.mutantes.len(), 4, "{:?}", r.mutantes);
        assert_eq!(tomar_muestra(), r.mutantes);
        assert!(tomar_muestra().is_empty(), "tras tomarla queda vacía");
        // Una sonda sin herramienta también sobrescribe la muestra: queda vacía.
        let _ = sonda_mutacion(&con_reporte(MUERTOS_MIXTOS), &tarea_pruebas(60));
        let _ = sonda_mutacion(&falta_la_herramienta(), &tarea_pruebas(60));
        assert!(tomar_muestra().is_empty(), "la sonda sin muestra la vacía");
    }

    #[test]
    fn mutacion_mutantes_cambiados_omite_el_elegido_y_lista_el_resto() {
        // `x` pasa de muerto a vivo, `y` de vencido a muerto, `q` solo está en la base, `w` solo en el caso.
        let base = vec![
            est("x", EstadoMutante::Muerto),
            est("y", EstadoMutante::Vencido),
            est("z", EstadoMutante::Vivo),
            est("q", EstadoMutante::Muerto),
        ];
        let caso = vec![
            est("x", EstadoMutante::Vivo),
            est("y", EstadoMutante::Muerto),
            est("z", EstadoMutante::Vivo),
            est("w", EstadoMutante::Vivo),
        ];
        assert_eq!(mutantes_cambiados(&base, &caso, Some("x")), vec!["y"]);
        assert_eq!(mutantes_cambiados(&base, &caso, Some("y")), vec!["x"]);
        assert_eq!(mutantes_cambiados(&base, &caso, None), vec!["x", "y"]);
        assert!(mutantes_cambiados(&base, &base, None).is_empty());
    }

    #[test]
    fn mutacion_puntaje_no_cambia_con_el_estado_vencido() {
        // `Vencido` cuenta como muerto: el valor sale igual que antes del estado nuevo.
        let r = parsear_outcomes(
            MUERTOS_MIXTOS,
            60,
            &[],
            &nombres_del_reporte(MUERTOS_MIXTOS),
        )
        .expect("parsea");
        assert_eq!((r.muertos, r.vivos, r.muestra), (3, 1, 4));
        assert_eq!(r.sonda.valor, Some(0.75));
        let r = parsear_outcomes(SIN_ASSERTS, 60, &[], &nombres_del_reporte(SIN_ASSERTS))
            .expect("parsea");
        assert_eq!((r.muertos, r.vivos, r.muestra), (2, 7, 9));
        assert!((r.sonda.valor.expect("valor") - 2.0 / 9.0).abs() < 1e-6);
    }

    /// Reporte con Baseline de fases Build 3.0 y Test 12.5, y un mutante cazado.
    const BASE_CON_FASES: &str = r#"{"total_mutants":1,"outcomes":[
        {"scenario":"Baseline","summary":"Success","phase_results":[
            {"phase":"Build","duration":3.0,"summary":"Success"},
            {"phase":"Test","duration":12.5,"summary":"Success"}]},
        {"scenario":{"Mutant":{"name":"a1","file":"src/a.rs","span":{"start":{"line":1}}}},"summary":"CaughtMutant"}]}"#;

    #[test]
    fn mutacion_plazo_de_base_multiplica_con_piso_y_redondea_hacia_arriba() {
        assert_eq!(plazo_de_base(10.0), 50);
        assert_eq!(plazo_de_base(1.0), 20, "el mínimo de 20 segundos");
        assert_eq!(plazo_de_base(4.2), 21, "5 por 4,2 da 21 y no pasa de ahí");
    }

    #[test]
    fn mutacion_parsear_outcomes_lee_la_duracion_de_test_del_baseline() {
        let r = parsear_outcomes(
            BASE_CON_FASES,
            60,
            &[],
            &nombres_del_reporte(BASE_CON_FASES),
        )
        .expect("parsea");
        assert_eq!(r.base_segundos, Some(12.5));
        let sin_fases = parsear_outcomes(
            MUERTOS_MIXTOS,
            60,
            &[],
            &nombres_del_reporte(MUERTOS_MIXTOS),
        )
        .expect("parsea");
        assert_eq!(
            sin_fases.base_segundos, None,
            "sin phase_results no hay duración"
        );
    }

    #[test]
    fn mutacion_sonda_deja_la_duracion_de_base_y_tomar_la_saca() {
        let _ = sonda_mutacion(&con_reporte(BASE_CON_FASES), &tarea_pruebas(60));
        assert_eq!(tomar_base_segundos(), Some(12.5));
        assert_eq!(tomar_base_segundos(), None, "tras tomarla queda vacía");
        let _ = sonda_mutacion(&con_reporte(BASE_CON_FASES), &tarea_pruebas(60));
        let _ = sonda_mutacion(&falta_la_herramienta(), &tarea_pruebas(60));
        assert_eq!(tomar_base_segundos(), None, "la sonda sin reporte la vacía");
    }

    /// Dos mutantes viables con fases Build y Test. `m1` suma 3,5 y `m2` suma 0,75.
    const DURACION_POR_MUTANTE: &str = r#"{"total_mutants":2,"outcomes":[
        {"scenario":"Baseline","summary":"Success","phase_results":[
            {"phase":"Build","duration":3.0,"summary":"Success"},
            {"phase":"Test","duration":12.5,"summary":"Success"}]},
        {"scenario":{"Mutant":{"name":"m1","file":"src/a.rs","span":{"start":{"line":1}}}},"summary":"CaughtMutant","phase_results":[
            {"phase":"Build","duration":1.5,"summary":"Success"},
            {"phase":"Test","duration":2.0,"summary":"Failure"}]},
        {"scenario":{"Mutant":{"name":"m2","file":"src/a.rs","span":{"start":{"line":2}}}},"summary":"MissedMutant","phase_results":[
            {"phase":"Build","duration":0.5,"summary":"Success"},
            {"phase":"Test","duration":0.25,"summary":"Success"}]}]}"#;

    #[test]
    fn mutante_estado_trae_la_duracion_de_cada_mutante() {
        let r = parsear_outcomes(
            DURACION_POR_MUTANTE,
            60,
            &[],
            &nombres_del_reporte(DURACION_POR_MUTANTE),
        )
        .expect("parsea");
        let duraciones: Vec<Option<f64>> = r.mutantes.iter().map(|m| m.duracion_segundos).collect();
        assert_eq!(duraciones, vec![Some(3.5), Some(0.75)], "{:?}", r.mutantes);
    }

    #[test]
    fn reporte_sin_duraciones_da_el_estado_de_hoy() {
        let r = parsear_outcomes(
            MUERTOS_MIXTOS,
            60,
            &[],
            &nombres_del_reporte(MUERTOS_MIXTOS),
        )
        .expect("parsea");
        assert_eq!(
            r.mutantes,
            vec![
                est("a1", EstadoMutante::Muerto),
                est("b3", EstadoMutante::Vivo),
                est("b4", EstadoMutante::Vencido),
                est("c5", EstadoMutante::Muerto),
            ]
        );
        assert!(r.mutantes.iter().all(|m| m.duracion_segundos.is_none()));
    }

    #[test]
    fn mutacion_con_plazo_fijo_el_comando_lleva_timeout_antes_de_output() {
        let cmd = con_plazo_fijo(Some(75), || comando_de_corrida(&tarea_pruebas(5), ""));
        assert!(
            cmd.contains(
                "--jobs 1 --timeout 75 --exclude-re 'delete field .* from struct .* expression' --output /salida/mutants"
            ),
            "{cmd}"
        );
        assert!(es_comando_de_mutacion(&cmd), "{cmd}");
    }

    #[test]
    fn mutacion_sin_plazo_fijo_el_comando_no_lleva_timeout() {
        let t = tarea_pruebas(5);
        assert!(!comando_de_corrida(&t, "").contains("--timeout"));
        let dentro = con_plazo_fijo(Some(75), || comando_de_corrida(&t, ""));
        assert!(dentro.contains("--timeout 75"), "{dentro}");
        assert!(
            !comando_de_corrida(&t, "").contains("--timeout"),
            "tras salir vuelve al plazo automático"
        );
        let panico = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            con_plazo_fijo(Some(75), || panic!("a propósito"));
        }));
        assert!(panico.is_err());
        assert!(
            !comando_de_corrida(&t, "").contains("--timeout"),
            "tras un pánico también vuelve"
        );
    }

    /// Ejecutor que anota `(carpeta, comando)` en `ejecutar_en`. Lo demás (`ejecutar`) va a `sin_carpeta`.
    struct FalsoEn {
        en: RefCell<Vec<(PathBuf, String)>>,
        sin_carpeta: Falso,
    }

    impl FalsoEn {
        fn desde(sin_carpeta: Falso) -> Self {
            FalsoEn {
                en: RefCell::new(Vec::new()),
                sin_carpeta,
            }
        }
    }

    impl EjecutorHerramienta for FalsoEn {
        fn ejecutar(&self, cmd: &str) -> Result<SalidaHerramienta, ErrorOraculo> {
            self.sin_carpeta.ejecutar(cmd)
        }

        fn ejecutar_en(&self, cmd: &str, salida: &Path) -> Result<SalidaHerramienta, ErrorOraculo> {
            self.en
                .borrow_mut()
                .push((salida.to_path_buf(), cmd.to_string()));
            (self.sin_carpeta.responde)(cmd)
        }
    }

    /// Valor de la carpeta de este hilo.
    fn carpeta_del_hilo() -> Option<PathBuf> {
        CARPETA_DE_MUTACION.with(|c| c.borrow().clone())
    }

    #[test]
    fn mutacion_con_carpeta_fija_listado_y_corrida_reciben_esa_carpeta() {
        let nombres = ["src/a.rs:1:5: replace a -> u8 with 0"];
        let ej = FalsoEn::desde(con_listado_y_corrida(
            listado_json(&nombres),
            corrida_de(&nombres),
        ));
        let carpeta = PathBuf::from("/tmp/calibracion");
        let r = con_carpeta_de_mutacion(Some(&carpeta), || sonda_mutacion(&ej, &tarea_pruebas(5)));
        assert!(r.sonda.valor.is_some(), "{:?}", r.sonda.motivo);
        let en = ej.en.borrow();
        assert_eq!(en.len(), 2, "listado y corrida van por ejecutar_en: {en:?}");
        assert!(en.iter().all(|(c, _)| *c == carpeta), "{en:?}");
        assert!(en[0].1.contains("--list"), "{}", en[0].1);
        assert!(en[1].1.contains("--output /salida/mutants"), "{}", en[1].1);
        let sin = ej.sin_carpeta.cmds.borrow();
        assert!(
            sin.iter().all(|c| c.starts_with("command -v")),
            "solo la sonda usa ejecutar: {sin:?}"
        );
    }

    #[test]
    fn mutacion_con_carpeta_fija_la_corrida_limpia_y_usa_in_place() {
        let t = tarea_pruebas(5);
        let cmd = con_carpeta_de_mutacion(Some(Path::new("/tmp/c")), || comando_de_corrida(&t, ""));
        assert!(cmd.contains("rm -rf /salida/work"), "{cmd}");
        assert!(cmd.contains("--in-place"), "{cmd}");
        assert!(cmd.contains("CARGO_TARGET_DIR=/salida/target"), "{cmd}");
        assert!(es_comando_de_mutacion(&cmd), "{cmd}");
    }

    #[test]
    fn mutacion_con_carpeta_fija_la_corrida_no_lleva_jobs() {
        let t = tarea_pruebas(5);
        let cmd = con_carpeta_de_mutacion(Some(Path::new("/tmp/c")), || comando_de_corrida(&t, ""));
        assert!(!cmd.contains("--jobs"), "{cmd}");
        assert!(es_comando_de_mutacion(&cmd), "{cmd}");
    }

    #[test]
    fn mutacion_con_carpeta_fija_el_listado_no_lleva_jobs() {
        let cmd = con_carpeta_de_mutacion(Some(Path::new("/tmp/c")), || {
            comando_de_listado(&tarea_pruebas(5))
        });
        assert!(!cmd.contains("--jobs"), "{cmd}");
        assert!(es_comando_de_listado(&cmd), "{cmd}");
    }

    #[test]
    fn mutacion_con_carpeta_fija_el_listado_limpia_y_usa_in_place() {
        let cmd = con_carpeta_de_mutacion(Some(Path::new("/tmp/c")), || {
            comando_de_listado(&tarea_pruebas(5))
        });
        assert!(cmd.contains("rm -rf /salida/work"), "{cmd}");
        assert!(cmd.contains("--in-place"), "{cmd}");
        assert!(es_comando_de_listado(&cmd), "{cmd}");
    }

    #[test]
    fn mutacion_con_carpeta_fija_borra_los_reportes_antes_de_cargo_mutants() {
        let t = tarea_pruebas(5);
        let rm = "rm -f /salida/outcomes.json /salida/tests-fallidos.txt /salida/listado.json";
        con_carpeta_de_mutacion(Some(Path::new("/tmp/c")), || {
            for cmd in [comando_de_corrida(&t, ""), comando_de_listado(&t)] {
                let pos_rm = cmd.find(rm).unwrap_or_else(|| panic!("falta el rm: {cmd}"));
                let pos_cargo = cmd.find("cargo mutants").expect("hay cargo mutants");
                assert!(pos_rm < pos_cargo, "el rm va antes de cargo: {cmd}");
            }
        });
    }

    #[test]
    fn mutacion_sin_carpeta_fija_los_comandos_son_los_de_hoy() {
        let t = tarea_pruebas(5);
        let listado = comando_de_listado(&tarea_pruebas(5));
        assert_eq!(
            listado,
            format!(
                "{PRELUDIO}cp -a /repo /salida/work && cd /salida/work && \
                 cargo mutants --list --json --no-shuffle --exclude-re 'delete field .* from struct .* expression' > /salida/listado.json"
            )
        );
        let corrida = comando_de_corrida(&t, "");
        assert_eq!(
            corrida,
            format!(
                "{PRELUDIO}cp -a /repo /salida/work && cd /salida/work && \
                 CARGO_TARGET_DIR=/salida/target timeout 1200 cargo mutants --no-shuffle --jobs 1 --exclude-re 'delete field .* from struct .* expression' --output /salida/mutants -- --offline; \
                 (cd /salida/mutants/mutants.out && grep -H '^test .* \\.\\.\\. FAILED$' log/*.log) \
                 > /salida/tests-fallidos.txt 2>/dev/null; \
                 cp /salida/mutants/mutants.out/outcomes.json /salida/outcomes.json 2>/dev/null"
            )
        );
        let ej = FalsoEn::desde(con_listado_y_corrida(
            listado_json(&["src/a.rs:1:5: replace a -> u8 with 0"]),
            corrida_de(&["src/a.rs:1:5: replace a -> u8 with 0"]),
        ));
        let _ = sonda_mutacion(&ej, &t);
        assert!(ej.en.borrow().is_empty(), "sin carpeta no hay ejecutar_en");
        let sin = ej.sin_carpeta.cmds.borrow();
        assert!(
            sin.contains(&listado),
            "el listado va por ejecutar: {sin:?}"
        );
        assert!(
            sin.iter().any(|c| c.contains("--output /salida/mutants")),
            "la corrida va por ejecutar: {sin:?}"
        );
    }

    #[test]
    fn mutacion_con_carpeta_de_mutacion_restaura_tras_f_y_tras_un_panico() {
        assert_eq!(carpeta_del_hilo(), None);
        con_carpeta_de_mutacion(Some(Path::new("/a")), || {
            assert_eq!(carpeta_del_hilo().as_deref(), Some(Path::new("/a")));
            con_carpeta_de_mutacion(Some(Path::new("/b")), || {
                assert_eq!(carpeta_del_hilo().as_deref(), Some(Path::new("/b")));
            });
            assert_eq!(carpeta_del_hilo().as_deref(), Some(Path::new("/a")));
        });
        assert_eq!(carpeta_del_hilo(), None, "tras f vuelve el anterior");
        let panico = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            con_carpeta_de_mutacion(Some(Path::new("/c")), || panic!("a propósito"));
        }));
        assert!(panico.is_err());
        assert_eq!(carpeta_del_hilo(), None, "tras un pánico también vuelve");
    }

    /// Carpeta de evidencia que ve este hilo. Solo para los tests de la evidencia.
    fn evidencia_del_hilo() -> Option<PathBuf> {
        EVIDENCIA.with(|e| e.borrow().as_ref().map(|ev| ev.carpeta.clone()))
    }

    /// Nombres de los archivos de `carpeta`, ordenados. Sin carpeta, no hay nombres.
    fn archivos_de(carpeta: &Path) -> Vec<String> {
        let mut nombres: Vec<String> = fs::read_dir(carpeta)
            .map(|it| {
                it.map(|e| {
                    e.expect("entrada")
                        .file_name()
                        .to_string_lossy()
                        .into_owned()
                })
                .collect()
            })
            .unwrap_or_default();
        nombres.sort();
        nombres
    }

    #[test]
    fn mutacion_evidencia_guarda_listado_y_reporte_y_no_guarda_tests_fallidos() {
        let nombres = ["src/a.rs:1:5: replace a -> u8 with 0"];
        let listado = listado_json(&nombres);
        let corrida = corrida_de(&nombres);
        let ej = con_listado_y_corrida(listado.clone(), corrida.clone());
        let dir = tempfile::tempdir().expect("temp dir");
        let carpeta = dir.path().join("mutacion");
        let (r, avisos) =
            con_evidencia_de_mutacion(Some(&carpeta), || sonda_mutacion(&ej, &tarea_pruebas(5)));
        assert!(r.sonda.valor.is_some(), "{:?}", r.sonda.motivo);
        assert!(avisos.is_empty(), "{avisos:?}");
        assert_eq!(
            fs::read_to_string(carpeta.join("listado.json")).expect("listado.json"),
            listado
        );
        assert_eq!(
            fs::read_to_string(carpeta.join("outcomes-1.json")).expect("outcomes-1.json"),
            corrida
        );
        assert_eq!(archivos_de(&carpeta), ["listado.json", "outcomes-1.json"]);
    }

    #[test]
    fn mutacion_evidencia_con_listado_sin_reporte_solo_guarda_el_listado() {
        let ej = sin_reporte();
        let dir = tempfile::tempdir().expect("temp dir");
        let carpeta = dir.path().join("mutacion");
        let (r, avisos) =
            con_evidencia_de_mutacion(Some(&carpeta), || sonda_mutacion(&ej, &tarea_pruebas(5)));
        assert_eq!(r.sonda.valor, None);
        assert!(avisos.is_empty(), "{avisos:?}");
        assert_eq!(
            fs::read_to_string(carpeta.join("listado.json")).expect("listado.json"),
            listado_json(&["m"])
        );
        assert_eq!(archivos_de(&carpeta), ["listado.json"]);
    }

    #[test]
    fn mutacion_evidencia_base_fallida_guarda_outcomes_1_y_2_de_cada_corrida() {
        let listado = listado_json(&["a", "b"]);
        let nextest = reporte_con(&[("a", "CaughtMutant"), ("b", "MissedMutant")]);
        let ej = con_base_y_nextest(listado.clone(), BASE_FALLIDA.into(), nextest.clone());
        let dir = tempfile::tempdir().expect("temp dir");
        let carpeta = dir.path().join("mutacion");
        let (r, avisos) = con_evidencia_de_mutacion(Some(&carpeta), || {
            sonda_mutacion_con_rojos(&ej, &tarea_pruebas(10), None, &strs(&["t1"]))
        });
        assert_eq!(r.sonda.valor, Some(0.5), "{:?}", r.sonda.motivo);
        assert!(avisos.is_empty(), "{avisos:?}");
        assert_eq!(
            fs::read_to_string(carpeta.join("outcomes-1.json")).expect("outcomes-1.json"),
            BASE_FALLIDA
        );
        assert_eq!(
            fs::read_to_string(carpeta.join("outcomes-2.json")).expect("outcomes-2.json"),
            nextest
        );
        assert_eq!(
            archivos_de(&carpeta),
            ["listado.json", "outcomes-1.json", "outcomes-2.json"]
        );
    }

    #[test]
    fn mutacion_evidencia_sin_poder_crear_la_carpeta_da_aviso_y_mismo_resultado() {
        let nombres = ["src/a.rs:1:5: replace a -> u8 with 0"];
        let dir = tempfile::tempdir().expect("temp dir");
        let padre = dir.path().join("archivo");
        fs::write(&padre, "no es carpeta").expect("archivo regular");
        let carpeta = padre.join("mutacion");
        let con = con_listado_y_corrida(listado_json(&nombres), corrida_de(&nombres));
        let (guardado, avisos) =
            con_evidencia_de_mutacion(Some(&carpeta), || sonda_mutacion(&con, &tarea_pruebas(5)));
        assert_eq!(avisos.len(), 2, "{avisos:?}");
        assert!(
            avisos[0].starts_with("no se pudo guardar el reporte de mutación en "),
            "{avisos:?}"
        );
        assert!(avisos[0].contains("listado.json"), "{avisos:?}");
        assert!(avisos[1].contains("outcomes-1.json"), "{avisos:?}");
        let sin = con_listado_y_corrida(listado_json(&nombres), corrida_de(&nombres));
        let igual = sonda_mutacion(&sin, &tarea_pruebas(5));
        assert_eq!(guardado, igual);
        assert!(
            guardado.sonda.valor.is_some(),
            "{:?}",
            guardado.sonda.motivo
        );
    }

    #[test]
    fn mutacion_evidencia_sin_carpeta_no_escribe_nada_y_da_el_mismo_resultado() {
        let nombres = ["src/a.rs:1:5: replace a -> u8 with 0"];
        let dir = tempfile::tempdir().expect("temp dir");
        let ej = con_listado_y_corrida(listado_json(&nombres), corrida_de(&nombres));
        let (con_ambito, avisos) =
            con_evidencia_de_mutacion(None, || sonda_mutacion(&ej, &tarea_pruebas(5)));
        assert!(avisos.is_empty(), "{avisos:?}");
        assert_eq!(evidencia_del_hilo(), None, "tras el ámbito no queda nada");
        let sin_ambito = sonda_mutacion(&ej, &tarea_pruebas(5));
        assert_eq!(con_ambito, sin_ambito);
        assert!(archivos_de(dir.path()).is_empty());
    }

    #[test]
    fn mutacion_evidencia_restaura_tras_f_y_tras_un_panico() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert_eq!(evidencia_del_hilo(), None);
        let (_, avisos) = con_evidencia_de_mutacion(Some(&dir.path().join("a")), || {
            assert_eq!(evidencia_del_hilo(), Some(dir.path().join("a")));
        });
        assert!(avisos.is_empty());
        assert_eq!(evidencia_del_hilo(), None, "tras f vuelve el anterior");
        let panico = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            con_evidencia_de_mutacion(Some(&dir.path().join("b")), || panic!("a propósito"));
        }));
        assert!(panico.is_err());
        assert_eq!(evidencia_del_hilo(), None, "tras un pánico también vuelve");
    }

    /// Reporte con un mutante por cada `(nombre, resumen)`, en orden. Cada uno tiene su línea.
    fn reporte_con(mutantes: &[(&str, &str)]) -> String {
        let mut outs = vec![serde_json::json!({"scenario": "Baseline", "summary": "Success"})];
        for (i, (nombre, resumen)) in mutantes.iter().enumerate() {
            outs.push(serde_json::json!({
                "scenario": {"Mutant": {"name": nombre, "file": "src/a.rs",
                    "span": {"start": {"line": i + 1}}}},
                "summary": resumen
            }));
        }
        serde_json::json!({"total_mutants": mutantes.len(), "outcomes": outs}).to_string()
    }

    /// Pasa nombres literales a `String`, como los pide `parsear_outcomes`.
    fn strs(nombres: &[&str]) -> Vec<String> {
        nombres.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn mutacion_aviso_de_mas_cuenta_los_fuera_de_la_muestra() {
        assert_eq!(
            aviso_de_mas(&strs(&["x1", "x2"])).as_deref(),
            Some("cargo-mutants corrió 2 mutantes que no estaban en la muestra")
        );
        assert_eq!(aviso_de_mas(&[]), None);
    }

    #[test]
    fn mutacion_aviso_de_mas_usa_singular_con_uno() {
        assert_eq!(
            aviso_de_mas(&strs(&["x1"])).as_deref(),
            Some("cargo-mutants corrió 1 mutante que no estaba en la muestra")
        );
    }

    #[test]
    fn mutacion_fuera_de_la_muestra_no_cuenta_y_se_lista_en_orden() {
        // Reporte: x1 cazado, p1 vivo, x2 cazado, p2 cazado, p3 vivo. Se pidieron p1, p2 y p3.
        let json = reporte_con(&[
            ("x1", "CaughtMutant"),
            ("p1", "MissedMutant"),
            ("x2", "CaughtMutant"),
            ("p2", "CaughtMutant"),
            ("p3", "MissedMutant"),
        ]);
        let r = parsear_outcomes(&json, 60, &[], &strs(&["p1", "p2", "p3"])).expect("parsea");
        assert_eq!((r.muestra, r.muertos, r.vivos), (3, 1, 2));
        let valor = r.sonda.valor.expect("valor");
        assert!((valor - 1.0 / 3.0).abs() < 1e-6, "valor {valor}");
        assert_eq!(r.sonda.hallazgos.len(), 2);
        assert_eq!(r.fuera_de_la_muestra, strs(&["x1", "x2"]));
        let medidos: Vec<&str> = r.mutantes.iter().map(|m| m.nombre.as_str()).collect();
        assert_eq!(medidos, vec!["p1", "p2", "p3"]);
    }

    #[test]
    fn mutacion_pedido_que_falta_en_el_reporte_va_a_sin_correr() {
        // `a` se mide. `falta1` y `falta2` no llegaron al reporte: van a `sin_correr`, no a `fuera_de_la_muestra`.
        let json = reporte_con(&[("a", "CaughtMutant"), ("u", "Unviable")]);
        let r =
            parsear_outcomes(&json, 60, &[], &strs(&["a", "falta1", "falta2"])).expect("parsea");
        assert_eq!(r.sonda.valor, Some(1.0));
        assert_eq!(r.sonda.motivo, None);
        assert_eq!((r.muestra, r.muertos, r.vivos), (1, 1, 0));
        assert_eq!(r.fuera_de_la_muestra, strs(&["u"]));
        assert_eq!(r.sin_correr, strs(&["falta1", "falta2"]));
        // Si faltan todos los pedidos, no hay nada que medir: sin veredicto con el motivo de siempre.
        let r = parsear_outcomes(&json, 60, &[], &strs(&["falta1", "falta2"])).expect("parsea");
        assert_eq!(r.sonda.valor, None);
        assert_eq!(
            r.sonda.motivo.as_deref(),
            Some("el reporte no trae el mutante pedido falta1")
        );
        assert_eq!(r.fuera_de_la_muestra, strs(&["a", "u"]));
        assert_eq!(r.sin_correr, strs(&["falta1", "falta2"]));
        // Un `Unviable` cuenta como presente: no falta, aunque no entre en la muestra.
        let r = parsear_outcomes(&json, 60, &[], &strs(&["a", "u"])).expect("parsea");
        assert_eq!(r.sonda.valor, Some(1.0));
        assert_eq!(r.sonda.motivo, None);
    }

    #[test]
    fn mutantes_muertos_no_devuelve_lo_que_no_estaba_en_la_muestra() {
        let json = reporte_con(&[
            ("a", "CaughtMutant"),
            ("b", "CaughtMutant"),
            ("c", "CaughtMutant"),
        ]);
        let muertos = mutantes_muertos(&json, &strs(&["a", "b"]), 60, "");
        let nombres: Vec<&str> = muertos.iter().map(|m| m.nombre.as_str()).collect();
        assert_eq!(nombres, vec!["a", "b"]);
        // Un pedido que el reporte no trae queda fuera: los demás se miden igual.
        let muertos = mutantes_muertos(&json, &strs(&["a", "falta"]), 60, "");
        let nombres: Vec<&str> = muertos.iter().map(|m| m.nombre.as_str()).collect();
        assert_eq!(nombres, vec!["a"]);
        // Si faltan todos los pedidos, no hay muestra: lista vacía.
        assert!(mutantes_muertos(&json, &strs(&["falta1", "falta2"]), 60, "").is_empty());
    }

    /// Reporte real de chrono-557b. No se incluye `listado.json` (pesa 8 MB).
    const CHRONO_557B: &str =
        include_str!("../../tests/fixtures/mutacion/chrono-557b/outcomes-1.json");

    #[test]
    fn mutacion_chrono_pedido_que_cargo_mutants_no_corre_va_a_sin_correr() {
        // Está en el listado y en el `-F`, pero cargo-mutants no lo corrió: no está en el reporte.
        let sin_correr = "src/offset/local/unix.rs:108:5: replace fallback_timezone -> Option<TimeZone> with Some(Default::default())";
        let pedidos = strs(&[
            sin_correr,
            "src/offset/local/unix.rs:108:5: replace fallback_timezone -> Option<TimeZone> with None",
            "src/format/mod.rs:532:59: delete ! in format_inner",
            "src/format/scan.rs:51:12: delete ! in number",
            "src/format/parsed.rs:235:12: delete ! in Parsed::set_hour12",
        ]);
        let r = parsear_outcomes(CHRONO_557B, 60, &[], &pedidos).expect("parsea");
        let valor = r.sonda.valor.expect("valor");
        assert!((valor - 0.75).abs() < 1e-6, "valor {valor}");
        assert_eq!((r.muestra, r.muertos, r.vivos), (4, 3, 1));
        assert_eq!(r.sonda.motivo, None);
        // 27 mutantes del reporte, menos los 4 pedidos que sí trae: los 23 que cargo-mutants corrió sin pedirlos.
        assert_eq!(r.fuera_de_la_muestra.len(), 23);
        // El pedido que no llegó al reporte va aparte, en `sin_correr`.
        assert_eq!(r.sin_correr, strs(&[sin_correr]));
        // Cada grupo tiene su aviso, con su cuenta.
        assert_eq!(
            aviso_de_mas(&r.fuera_de_la_muestra).as_deref(),
            Some("cargo-mutants corrió 23 mutantes que no estaban en la muestra")
        );
        assert_eq!(
            aviso_de_sin_correr(&r.sin_correr).as_deref(),
            Some("cargo-mutants no corrió 1 mutante pedido")
        );
    }

    #[test]
    fn mutacion_aviso_de_sin_correr_none_si_vacio() {
        assert_eq!(aviso_de_sin_correr(&[]), None);
    }

    #[test]
    fn mutacion_aviso_de_sin_correr_usa_singular_con_uno() {
        assert_eq!(
            aviso_de_sin_correr(&strs(&["x1"])).as_deref(),
            Some("cargo-mutants no corrió 1 mutante pedido")
        );
    }

    #[test]
    fn mutacion_aviso_de_sin_correr_cuenta_en_plural() {
        assert_eq!(
            aviso_de_sin_correr(&strs(&["x1", "x2", "x3"])).as_deref(),
            Some("cargo-mutants no corrió 3 mutantes pedidos")
        );
    }

    #[test]
    fn mutacion_resultado_sin_campo_sin_correr_se_lee_vacio() {
        // Un veredicto viejo, de antes de `sin_correr`, sigue leyéndose: el campo queda vacío.
        let mut viejo = serde_json::to_value(desde_sonda(sin_veredicto(DIMENSION, "x"))).unwrap();
        viejo.as_object_mut().unwrap().remove("sin_correr");
        let leido: ResultadoMutacion = serde_json::from_value(viejo).expect("lee");
        assert!(leido.sin_correr.is_empty());
        assert!(leido.fuera_de_la_muestra.is_empty());
    }

    #[test]
    fn mutacion_chrono_filtro_del_pedido_hace_ida_y_vuelta() {
        let pedido = "src/offset/local/unix.rs:108:5: replace fallback_timezone -> Option<TimeZone> with Some(Default::default())".to_string();
        let cmd = comando_de_corrida(
            &tarea_pruebas(60),
            &filtro_de(std::slice::from_ref(&pedido)),
        );
        assert_eq!(pedidos_del_comando(&cmd), Some(vec![pedido]));
    }

    #[test]
    fn mutacion_reporte_con_solo_la_muestra_da_el_mismo_puntaje() {
        let con = parsear_outcomes(CON_ASSERTS, 60, &[], &nombres_del_reporte(CON_ASSERTS))
            .expect("parsea");
        assert_eq!(
            (con.sonda.valor, con.muertos, con.vivos, con.muestra),
            (Some(1.0), 10, 0, 10)
        );
        assert!(con.fuera_de_la_muestra.is_empty());
        let sin = parsear_outcomes(SIN_ASSERTS, 60, &[], &nombres_del_reporte(SIN_ASSERTS))
            .expect("parsea");
        assert_eq!((sin.muertos, sin.vivos, sin.muestra), (2, 7, 9));
        assert_eq!(sin.sonda.hallazgos.len(), 7);
        assert!((sin.sonda.valor.expect("valor") - 2.0 / 9.0).abs() < 1e-6);
        assert!(sin.fuera_de_la_muestra.is_empty());
    }

    /// Ejecutor con dos reportes: `base` a la corrida con `cargo test` y `nextest` a la que lleva
    /// `--test-tool nextest`. El listado sale de `listado`.
    fn con_base_y_nextest(listado: String, base: String, nextest: String) -> Falso {
        Falso::nuevo(move |cmd| {
            if cmd.starts_with("command -v") {
                return Ok(SalidaHerramienta::default());
            }
            if cmd.contains("--list") {
                return Ok(salida_listado(listado.clone()));
            }
            let json = if cmd.contains("--test-tool nextest") {
                &nextest
            } else {
                &base
            };
            let mut s = SalidaHerramienta::default();
            s.archivos.insert(ARCHIVO_OUTCOMES.into(), json.clone());
            Ok(s)
        })
    }

    /// Reporte de una base que falla con `cargo test`: el Baseline sale `Failure` y no hay mutantes.
    const BASE_FALLIDA: &str = r#"{"outcomes":[{"scenario":"Baseline","summary":"Failure"}]}"#;

    #[test]
    fn base_fallida_con_cargo_test_y_verde_con_nextest_da_valor() {
        let ej = con_base_y_nextest(
            listado_json(&["a", "b"]),
            BASE_FALLIDA.into(),
            reporte_con(&[("a", "CaughtMutant"), ("b", "MissedMutant")]),
        );
        let r = sonda_mutacion_con_rojos(&ej, &tarea_pruebas(10), None, &strs(&["t1"]));
        assert_eq!(r.sonda.valor, Some(0.5), "{:?}", r.sonda.motivo);
        assert_eq!(r.muestra, 2);
        let cmds = corridas(&ej);
        assert_eq!(cmds.len(), 2, "cargo test y nextest: {cmds:?}");
        assert!(!cmds[0].contains("--test-tool"), "{}", cmds[0]);
        assert!(cmds[1].contains("--test-tool nextest"), "{}", cmds[1]);
    }

    #[test]
    fn base_fallida_lleva_a_nextest_los_rojos_fuera_con_e() {
        let ej = con_base_y_nextest(
            listado_json(&["a", "b"]),
            BASE_FALLIDA.into(),
            reporte_con(&[("a", "CaughtMutant"), ("b", "CaughtMutant")]),
        );
        let _ = sonda_mutacion_con_rojos(&ej, &tarea_pruebas(10), None, &strs(&["t1", "t2"]));
        let cmds = corridas(&ej);
        let nextest = cmds
            .iter()
            .find(|c| c.contains("--test-tool nextest"))
            .expect("corrida con nextest");
        assert!(
            nextest.contains(" -E 'not (test(=t1) | test(=t2))'"),
            "{nextest}"
        );
        assert!(
            nextest.contains(
                "-- --offline --profile ci --tool-config-file root:/etc/root-oraculo/nextest.toml -E '"
            ),
            "{nextest}"
        );
        assert!(es_comando_de_mutacion(nextest), "{nextest}");
        assert_eq!(
            pedidos_del_comando(nextest),
            Some(strs(&["a", "b"])),
            "{nextest}"
        );
    }

    #[test]
    fn base_verde_con_cargo_test_no_lanza_nextest_y_el_comando_no_cambia() {
        let ej = con_base_y_nextest(
            listado_json(&["a", "b"]),
            reporte_con(&[("a", "CaughtMutant"), ("b", "CaughtMutant")]),
            BASE_FALLIDA.into(),
        );
        let r = sonda_mutacion_con_rojos(&ej, &tarea_pruebas(10), None, &strs(&["t1"]));
        assert_eq!(r.sonda.valor, Some(1.0), "{:?}", r.sonda.motivo);
        let cmds = corridas(&ej);
        assert_eq!(cmds.len(), 1, "una sola corrida: {cmds:?}");
        assert!(
            !ej.cmds.borrow().iter().any(|c| c.contains("--test-tool")),
            "{:?}",
            ej.cmds.borrow()
        );
        assert_eq!(
            cmds[0],
            comando_de_corrida(&tarea_pruebas(10), &filtro_de(&strs(&["a", "b"])))
        );
    }

    #[test]
    fn base_fallida_con_cargo_test_y_con_nextest_da_motivo_con_cola() {
        let ej = con_base_y_nextest(
            listado_json(&["a"]),
            BASE_FALLIDA.into(),
            BASE_FALLIDA.into(),
        );
        let r = sonda_mutacion_con_rojos(&ej, &tarea_pruebas(10), None, &strs(&["t1"]));
        assert_eq!(r.sonda.valor, None);
        assert_eq!(
            r.sonda.motivo.as_deref(),
            Some("los tests del proyecto fallan sin mutaciones, también con nextest")
        );
        assert_eq!(corridas(&ej).len(), 2);
    }

    #[test]
    fn pedidos_del_comando_invierte_el_filtro_exacto() {
        let nombres = strs(&[
            "src/a.rs:1:5: replace a -> u8 with 0",
            "src/b.rs:2:9: replace x || y with x && y",
            "src/c.rs:3:1: replace it's \\ (q) . with 'x'",
            "src/d.rs:4:1: replace f.g+h with ^$ [z]{2}",
        ]);
        let cmd = comando_de_corrida(&tarea_pruebas(5), &filtro_de(&nombres));
        assert_eq!(pedidos_del_comando(&cmd), Some(nombres));
        assert_eq!(
            pedidos_del_comando(&comando_de_corrida(&tarea_pruebas(5), "")),
            None
        );
    }

    #[test]
    fn mutacion_sonda_deja_su_filtro_y_el_mutante_de_mas_queda_fuera() {
        // El listado trae a y b. La corrida devuelve además c, que no estaba en la muestra.
        let ej = con_listado_y_corrida(listado_json(&["a", "b"]), corrida_de(&["a", "b", "c"]));
        let r = sonda_mutacion(&ej, &tarea_pruebas(60));
        assert_eq!(r.muestra, 2);
        assert_eq!(r.fuera_de_la_muestra, strs(&["c"]));
        assert_eq!(tomar_filtro(), filtro_de(&strs(&["a", "b"])));
        assert!(tomar_filtro().is_empty(), "tras tomarlo queda vacío");
        // Una sonda sin herramienta no arma filtro.
        let _ = sonda_mutacion(&falta_la_herramienta(), &tarea_pruebas(60));
        assert!(tomar_filtro().is_empty(), "sin corrida no hay filtro");
    }

    #[test]
    fn mutacion_nombres_con_bang_flecha_y_angulos_van_y_vuelven() {
        // Nombres de cargo-mutants con `!`, `->`, `<` y `>`, más uno normal.
        const BANG: &str = "src/x.rs:389:8: delete ! in f";
        const FLECHA: &str = "src/x.rs:10:5: replace g -> Option<T> with None";
        const NORMAL: &str = "src/y.rs:7:3: replace h with 1";
        let nombres = strs(&[BANG, FLECHA, NORMAL]);
        let tarea = tarea_pruebas(60);

        // (i) `-F` ida y vuelta: el comando arma el filtro y `pedidos_del_comando` lo deshace.
        let filtro = filtro_de(&nombres);
        let cmd = comando_de_corrida(&tarea, &filtro);
        assert_eq!(pedidos_del_comando(&cmd), Some(nombres.clone()), "{cmd}");

        // (ii) La sonda completa mide los tres, sin el motivo de mutante faltante.
        let corrida = reporte_con(&[
            (BANG, "CaughtMutant"),
            (FLECHA, "MissedMutant"),
            (NORMAL, "CaughtMutant"),
        ]);
        let ej = con_listado_y_corrida(listado_json(&[BANG, FLECHA, NORMAL]), corrida.clone());
        let r = sonda_mutacion(&ej, &tarea);
        assert_eq!(r.muestra, 3, "{:?}", r.sonda.motivo);
        let valor = r.sonda.valor.expect("valor");
        assert!((valor - 2.0 / 3.0).abs() < 1e-6, "valor {valor}");
        assert!(
            r.sonda.motivo.as_deref() != Some("el reporte no trae el mutante pedido"),
            "{:?}",
            r.sonda.motivo
        );
        assert!(r.fuera_de_la_muestra.is_empty());
        assert_eq!(tomar_filtro(), filtro);

        // (iii) La lectura del reporte trae los tres nombres, y `parsear_outcomes` los mide.
        assert_eq!(nombres_del_reporte(&corrida), nombres);
        let leido = parsear_outcomes(&corrida, 60, &tarea.requisito, &nombres).expect("reporte");
        assert_eq!(leido.muestra, 3, "{:?}", leido.sonda.motivo);
        assert_eq!(leido.sonda.motivo, None);
    }

    /// Catorce mutantes de prueba, en orden. Su nombre tiene la forma de `cargo-mutants`.
    fn catorce() -> Vec<String> {
        (1..=14)
            .map(|i| format!("src/a.rs:{i}:1: replace f{i} with 0"))
            .collect()
    }

    /// Listado JSON de `nombres`, en orden.
    fn listado_de(nombres: &[String]) -> String {
        let refs: Vec<&str> = nombres.iter().map(String::as_str).collect();
        listado_json(&refs)
    }

    /// Muestra de base de `nombres`: todos Vivo, salvo los `(índice, estado)` dados. Duración 2.0.
    fn base_con(nombres: &[String], estados: &[(usize, EstadoMutante)]) -> Vec<MutanteEstado> {
        nombres
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let estado = estados
                    .iter()
                    .find(|(j, _)| *j == i)
                    .map_or(EstadoMutante::Vivo, |(_, e)| *e);
                MutanteEstado {
                    nombre: n.clone(),
                    estado,
                    duracion_segundos: Some(2.0),
                }
            })
            .collect()
    }

    /// Reporte en el que los catorce `nombres` están cazados.
    fn todos_cazados(nombres: &[String]) -> String {
        let pares: Vec<(&str, &str)> = nombres
            .iter()
            .map(|n| (n.as_str(), "CaughtMutant"))
            .collect();
        reporte_con(&pares)
    }

    /// Base de catorce: índices 2 y 6 muertos, 9 vencido. Los demás vivos.
    fn base_de_catorce(nombres: &[String]) -> Vec<MutanteEstado> {
        base_con(
            nombres,
            &[
                (2, EstadoMutante::Muerto),
                (6, EstadoMutante::Muerto),
                (9, EstadoMutante::Vencido),
            ],
        )
    }

    #[test]
    fn mutacion_con_muestra_de_base_corre_solo_los_muertos_y_vencidos() {
        let nombres = catorce();
        let base = base_de_catorce(&nombres);
        let reporte = reporte_con(&[
            (nombres[2].as_str(), "CaughtMutant"),
            (nombres[6].as_str(), "CaughtMutant"),
            (nombres[9].as_str(), "Timeout"),
        ]);
        let ej = con_listado_y_corrida(listado_de(&nombres), reporte);
        let _ = con_muestra_de_base(&base, || sonda_mutacion(&ej, &tarea_con("rust", "")));
        let cmd = corridas(&ej);
        assert_eq!(cmd.len(), 1, "{cmd:?}");
        assert_eq!(
            pedidos_del_comando(&cmd[0]),
            Some(vec![
                nombres[2].clone(),
                nombres[6].clone(),
                nombres[9].clone()
            ]),
            "{}",
            cmd[0]
        );
    }

    #[test]
    fn mutacion_con_muestra_de_base_trae_los_catorce_con_estado_de_cada_uno() {
        let nombres = catorce();
        let base = base_de_catorce(&nombres);
        let reporte = reporte_con(&[
            (nombres[2].as_str(), "CaughtMutant"),
            (nombres[6].as_str(), "CaughtMutant"),
            (nombres[9].as_str(), "Timeout"),
        ]);
        let ej = con_listado_y_corrida(listado_de(&nombres), reporte);
        let r = con_muestra_de_base(&base, || sonda_mutacion(&ej, &tarea_con("rust", "")));
        assert_eq!(r.mutantes.len(), 14);
        let en_orden: Vec<&str> = r.mutantes.iter().map(|m| m.nombre.as_str()).collect();
        let esperado: Vec<&str> = nombres.iter().map(String::as_str).collect();
        assert_eq!(en_orden, esperado);
        assert_eq!((r.muestra, r.muertos, r.vivos), (14, 3, 11));
        assert_eq!(r.mutantes[9].estado, EstadoMutante::Vencido);
        assert_eq!(r.mutantes[0].estado, EstadoMutante::Vivo);
        // Un vivo copiado de la base conserva su duración de la base.
        assert_eq!(r.mutantes[0].duracion_segundos, Some(2.0));
        assert_eq!(r.sonda.hallazgos.len(), 11);
        let valor = r.sonda.valor.expect("valor");
        assert!((valor - 3.0 / 14.0).abs() < 1e-6, "valor {valor}");
    }

    #[test]
    fn mutacion_con_muestra_de_base_un_muerto_que_sobrevive_baja_el_valor() {
        let nombres = catorce();
        let base = base_de_catorce(&nombres);
        let reporte = reporte_con(&[
            (nombres[2].as_str(), "CaughtMutant"),
            (nombres[6].as_str(), "MissedMutant"),
            (nombres[9].as_str(), "Timeout"),
        ]);
        let ej = con_listado_y_corrida(listado_de(&nombres), reporte);
        let r = con_muestra_de_base(&base, || sonda_mutacion(&ej, &tarea_con("rust", "")));
        assert_eq!((r.muestra, r.muertos, r.vivos), (14, 2, 12));
        let valor = r.sonda.valor.expect("valor");
        assert!((valor - 2.0 / 14.0).abs() < 1e-6, "valor {valor}");
        assert_eq!(r.sonda.hallazgos.len(), 12);
    }

    #[test]
    fn mutacion_con_muestra_de_base_sin_muertos_no_corre_la_mutacion() {
        let nombres = catorce();
        let base = base_con(&nombres, &[]);
        let ej = con_listado_y_corrida(listado_de(&nombres), String::new());
        let r = con_muestra_de_base(&base, || sonda_mutacion(&ej, &tarea_con("rust", "")));
        assert!(corridas(&ej).is_empty(), "{:?}", ej.cmds.borrow());
        assert_eq!(r.sonda.valor, Some(0.0));
        assert_eq!((r.muertos, r.vivos, r.muestra), (0, 14, 14));
        assert_eq!(r.mutantes, base);
        assert_eq!(r.base_segundos, None);
        assert_eq!(r.sonda.hallazgos.len(), 14);
        assert!(tomar_filtro().is_empty());
    }

    #[test]
    fn mutacion_con_muestra_de_base_pedido_que_falta_va_a_sin_correr() {
        let nombres = catorce();
        let base = base_de_catorce(&nombres);
        // Se piden 2, 6 y 9 (el vencido). El reporte solo trae 2 y 6: el 9 no llegó.
        let reporte = reporte_con(&[
            (nombres[2].as_str(), "CaughtMutant"),
            (nombres[6].as_str(), "CaughtMutant"),
        ]);
        let ej = con_listado_y_corrida(listado_de(&nombres), reporte);
        let r = con_muestra_de_base(&base, || sonda_mutacion(&ej, &tarea_con("rust", "")));
        // Mide el resto: 13 de la muestra, sin el 9. Muertos: 2 y 6. Vivos: los 11 de la base.
        assert_eq!(r.sonda.motivo, None);
        assert_eq!((r.muestra, r.muertos, r.vivos), (13, 2, 11));
        let valor = r.sonda.valor.expect("valor");
        assert!((valor - 2.0 / 13.0).abs() < 1e-6, "valor {valor}");
        assert_eq!(r.sonda.hallazgos.len(), 11);
        // El faltante no está entre los medidos, y va a `sin_correr`. No es un mutante de más.
        assert!(r.mutantes.iter().all(|m| m.nombre != nombres[9]));
        assert_eq!(r.sin_correr, vec![nombres[9].clone()]);
        assert!(r.fuera_de_la_muestra.is_empty());
    }

    #[test]
    fn mutacion_sin_muestra_de_base_el_comando_es_el_de_hoy() {
        let nombres = catorce();
        let t = tarea_con("rust", "");
        let esperado = vec![comando_de_corrida(&t, &filtro_de(&nombres))];
        let ej = con_listado_y_corrida(listado_de(&nombres), todos_cazados(&nombres));
        let _ = sonda_mutacion(&ej, &t);
        assert_eq!(corridas(&ej), esperado);
        // Una muestra vacía también equivale a no fijar nada.
        let vacia: Vec<MutanteEstado> = Vec::new();
        let ej = con_listado_y_corrida(listado_de(&nombres), todos_cazados(&nombres));
        let _ = con_muestra_de_base(&vacia, || sonda_mutacion(&ej, &t));
        assert_eq!(corridas(&ej), esperado);
    }

    #[test]
    fn mutacion_con_muestra_de_base_restaura_tras_f_y_tras_un_panico() {
        let base = base_de_catorce(&catorce());
        con_muestra_de_base(&base, || {
            assert!(MUESTRA_DE_BASE.with(|m| m.borrow().is_some()));
        });
        assert!(
            MUESTRA_DE_BASE.with(|m| m.borrow().is_none()),
            "tras salir vuelve al valor anterior"
        );
        let panico = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            con_muestra_de_base(&base, || panic!("a propósito"));
        }));
        assert!(panico.is_err());
        assert!(
            MUESTRA_DE_BASE.with(|m| m.borrow().is_none()),
            "tras un pánico también vuelve"
        );
    }

    #[test]
    fn mutacion_archivo_y_linea_saca_los_dos_campos_del_nombre() {
        assert_eq!(
            archivo_y_linea("src/a.rs:12:5: replace a -> u8 with 0"),
            ("src/a.rs", 12)
        );
        assert_eq!(archivo_y_linea("sin_formato"), ("sin_formato", 0));
        assert_eq!(archivo_y_linea("src/a.rs:x:1: replace"), ("src/a.rs", 0));
    }

    /// Listado de `cargo mutants --list --json` de un mutante de cuerpo de toml_edit (span 18..21).
    const LISTADO_TOML: &str =
        include_str!("../../tests/fixtures/mutacion/cuerpo/toml-9aacd69aa2.json");
    /// Listado de un mutante de cuerpo de clap (span 2808..2918).
    const LISTADO_CLAP: &str =
        include_str!("../../tests/fixtures/mutacion/cuerpo/clap-e962ad8ce6.json");
    const NOMBRE_TOML: &str = "src/ser/pretty.rs:18:9: replace <impl crate::visit_mut::VisitMut for Pretty>::visit_table_mut with ()";
    const NOMBRE_CLAP: &str =
        "src/build/app/mod.rs:2808:9: replace App<'help>::_check_help_and_version with ()";

    fn cuerpo_de(listado: &str) -> Vec<ItemListado> {
        leer_listado_completo(listado).expect("el listado es legible")
    }

    /// Entrada de listado como la de `cargo mutants --list --json`. Sin `fin`, el span no trae `end`.
    fn entrada_listado(
        nombre: &str,
        archivo: &str,
        genero: &str,
        inicio: u32,
        fin: Option<u32>,
    ) -> serde_json::Value {
        let mut span = serde_json::json!({"start": {"line": inicio, "column": 1}});
        if let Some(f) = fin {
            span["end"] = serde_json::json!({"line": f, "column": 1});
        }
        serde_json::json!({"name": nombre, "file": archivo, "genre": genero, "span": span})
    }

    #[test]
    fn mutacion_cuerpo_toml_entra_con_una_linea_de_su_span() {
        let items = cuerpo_de(LISTADO_TOML);
        let r = mutantes_de_cuerpo(&items, &cambio_en("src/ser/pretty.rs", 19, 19));
        assert_eq!(r, vec![(NOMBRE_TOML.to_string(), 19)]);
    }

    #[test]
    fn mutacion_cuerpo_toml_toma_la_primera_linea_cambiada_del_span() {
        let items = cuerpo_de(LISTADO_TOML);
        let r = mutantes_de_cuerpo(&items, &cambio_en("src/ser/pretty.rs", 18, 21));
        assert_eq!(r, vec![(NOMBRE_TOML.to_string(), 18)]);
    }

    #[test]
    fn mutacion_cuerpo_toml_fuera_del_span_o_de_otro_archivo_no_entra() {
        let items = cuerpo_de(LISTADO_TOML);
        assert!(mutantes_de_cuerpo(&items, &cambio_en("src/ser/pretty.rs", 17, 17)).is_empty());
        assert!(mutantes_de_cuerpo(&items, &cambio_en("src/ser/pretty.rs", 22, 22)).is_empty());
        assert!(mutantes_de_cuerpo(&items, &cambio_en("src/otro.rs", 19, 19)).is_empty());
    }

    #[test]
    fn mutacion_cuerpo_clap_usa_el_span_largo_con_fin_inclusivo() {
        let items = cuerpo_de(LISTADO_CLAP);
        let dentro = mutantes_de_cuerpo(&items, &cambio_en("src/build/app/mod.rs", 2900, 2900));
        assert_eq!(dentro, vec![(NOMBRE_CLAP.to_string(), 2900)]);
        let en_el_fin = mutantes_de_cuerpo(&items, &cambio_en("src/build/app/mod.rs", 2918, 2918));
        assert_eq!(en_el_fin, vec![(NOMBRE_CLAP.to_string(), 2918)]);
        let fuera = mutantes_de_cuerpo(&items, &cambio_en("src/build/app/mod.rs", 2919, 2919));
        assert!(fuera.is_empty(), "{fuera:?}");
    }

    #[test]
    fn mutacion_cuerpo_no_suma_mutantes_si_hay_mutante_por_linea_dentro_del_cambio() {
        let por_linea = "src/a.rs:9:5: replace x -> u8 with 0";
        let cuerpo = "src/a.rs:5:1: replace f -> u8 with 0";
        let listado = listado_completo(vec![
            entrada_listado(por_linea, "src/a.rs", "BinaryOperator", 9, Some(9)),
            entrada_listado(cuerpo, "src/a.rs", "FnValue", 5, Some(20)),
        ]);
        let ej = con_listado_y_corrida(listado, corrida_de(&[por_linea]));
        let cambios = cambio_en("src/a.rs", 9, 9);
        let r = sonda_mutacion_en(&ej, &tarea_pruebas(10), Some(&cambios));
        assert_eq!(r.muestra, 1, "{:?}", r.sonda.motivo);
        let cmds = corridas(&ej);
        assert_eq!(cmds.len(), 1, "{cmds:?}");
        assert!(
            cmds[0].contains(&filtro_de(&[por_linea.to_string()])),
            "{}",
            cmds[0]
        );
        assert!(!cmds[0].contains("src/a.rs:5:1"), "{}", cmds[0]);
    }

    #[test]
    fn mutacion_cuerpo_sin_span_end_o_de_otro_genero_no_entra() {
        let sin_fin = listado_completo(vec![entrada_listado(
            NOMBRE_TOML,
            "src/ser/pretty.rs",
            "FnValue",
            18,
            None,
        )]);
        let otro_genero = listado_completo(vec![entrada_listado(
            NOMBRE_TOML,
            "src/ser/pretty.rs",
            "BinaryOperator",
            18,
            Some(21),
        )]);
        for listado in [sin_fin, otro_genero] {
            let items = cuerpo_de(&listado);
            let cambios = cambio_en("src/ser/pretty.rs", 19, 19);
            assert!(mutantes_de_cuerpo(&items, &cambios).is_empty(), "{listado}");
        }
    }

    #[test]
    fn mutacion_cuerpo_integracion_da_hallazgo_en_la_linea_cambiada() {
        let corrida = serde_json::json!({"total_mutants": 1, "outcomes": [
            {"scenario": "Baseline", "summary": "Success"},
            {"scenario": {"Mutant": {"name": NOMBRE_TOML, "file": "src/ser/pretty.rs",
                "span": {"start": {"line": 18}}}},
             "summary": "MissedMutant"}
        ]})
        .to_string();
        let ej = con_listado_y_corrida(LISTADO_TOML.to_string(), corrida);
        let cambios = cambio_en("src/ser/pretty.rs", 19, 19);
        let r = sonda_mutacion_en(&ej, &tarea_pruebas(10), Some(&cambios));
        let cmds = corridas(&ej);
        assert_eq!(cmds.len(), 1, "{cmds:?}");
        assert!(
            cmds[0].contains(&filtro_de(&[NOMBRE_TOML.to_string()])),
            "{}",
            cmds[0]
        );
        assert_eq!(r.sonda.valor, Some(0.0), "{:?}", r.sonda.motivo);
        assert_eq!(r.sonda.hallazgos.len(), 1);
        let h = &r.sonda.hallazgos[0];
        assert_eq!(h.cita, NOMBRE_TOML);
        assert_eq!(h.linea, 19);
        assert!(h.detalle.contains("mutante de cuerpo"), "{}", h.detalle);
    }

    #[test]
    fn mutacion_cuerpo_integracion_sin_cuerpo_que_cubra_da_el_motivo_de_siempre() {
        let ej = con_listado_y_corrida(LISTADO_TOML.to_string(), corrida_de(&[]));
        let cambios = cambio_en("src/ser/pretty.rs", 17, 17);
        let r = sonda_mutacion_en(&ej, &tarea_pruebas(10), Some(&cambios));
        assert_eq!(r.sonda.valor, None);
        assert_eq!(r.sonda.motivo.as_deref(), Some(MOTIVO_SIN_CODIGO_CAMBIO));
        assert!(corridas(&ej).is_empty());
    }

    /// Listado JSON con estas entradas, en orden.
    fn listado_completo(entradas: Vec<serde_json::Value>) -> String {
        serde_json::Value::Array(entradas).to_string()
    }
}
