//! Carga la definición de una tarea del Oracle desde su `tarea.toml`.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::ErrorOraculo;
use crate::config::root_home;

/// Definición de una tarea. Los campos de etapas futuras se ignoran al parsear.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Tarea {
    pub nombre: String,
    pub lenguaje: String,
    pub imagen: String,
    pub containerfile: Option<String>,
    pub spec: String,
    /// Veces que corre cada suite completa (contrato y oculto). Cada corrida usa un contenedor nuevo.
    #[serde(default = "repeticiones_por_defecto")]
    pub repeticiones: u32,
    /// Corridas totales de un test inestable, contando las completas. No puede ser menor que `repeticiones`.
    #[serde(default = "repeticiones_inestable_por_defecto")]
    pub repeticiones_inestable: u32,
    pub contrato: Comando,
    pub oculto: Comando,
    /// Tests cuya diferencia viene del entorno (por ejemplo, lavapipe contra GPU).
    #[serde(default)]
    pub entorno: Vec<Exclusion>,
    /// Tests que dependen de una frase ambigua de la spec.
    #[serde(default)]
    pub oraculo_dudoso: Vec<Exclusion>,
    /// Lo que el producto promete, sección por sección de la spec (Tarea 9c).
    #[serde(default)]
    pub requisito: Vec<Requisito>,
    /// Capas de la arquitectura para la sonda de módulos (Tarea 9).
    #[serde(default)]
    pub arquitectura: Option<ArquitecturaTarea>,
    /// Comando de eficiencia y su piso (Tarea 9, se corre en 9-B).
    #[serde(default)]
    pub eficiencia: Option<EficienciaTarea>,
    /// Límites de la sonda de calidad de tests por mutación (Tarea 9e). Sin tabla, rigen los defaults.
    #[serde(default)]
    pub pruebas: Option<PruebasTarea>,
    /// Instalación, arranque y archivos de entrega (Tarea 9d).
    #[serde(default)]
    pub entrega: Option<EntregaTarea>,
    /// Flujos de usuario que corren contra el producto levantado (Tarea 9d).
    #[serde(default)]
    pub escenario: Vec<Escenario>,
    /// Calibración del Oracle (Tarea 12). Sin tabla, `oraculo calibrar` pide `--repo`.
    #[serde(default)]
    pub calibracion: Option<CalibracionTarea>,
    /// Paquetes y features con los que corren nextest y cargo-mutants. Sin tabla, corren sin esos argumentos.
    #[serde(default)]
    pub alcance: Option<AlcanceTarea>,
    /// Carpeta de la tarea. Se monta como `/oraculo`. No viene del TOML.
    #[serde(skip)]
    pub dir: PathBuf,
}

/// Un comando que corre dentro del contenedor con `sh -c`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Comando {
    pub cmd: String,
    /// Comando de las corridas extra de los tests inestables. `{tests}` se reemplaza por los node ids.
    /// Si falta, se deriva de `cmd`, que debe terminar en el directorio de la suite.
    #[serde(default)]
    pub reintento: Option<String>,
}

/// Un test excluido del cálculo, con su motivo. `test` tiene la forma `archivo::nombre`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Exclusion {
    pub test: String,
    pub motivo: String,
}

/// Un mutante equivalente declarado por una persona: cambia el código sin cambiar el comportamiento, así que
/// ningún test lo mata. `edicion` usa el formato de la Tarea 98 (p. ej. `true -> false`). `motivo` es obligatorio.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Equivalente {
    /// Ruta relativa a la raíz del repo, con `/`. Ej.: `src/composite_pattern.rs`.
    #[serde(default)]
    pub archivo: String,
    /// Línea 1-based de la edición.
    #[serde(default)]
    pub linea: u32,
    /// Operador de la edición (p. ej. `true -> false`), o `cuerpo vaciado` para vaciar la función.
    #[serde(default)]
    pub edicion: String,
    /// Por qué la edición es equivalente. Sin texto, la carga falla.
    #[serde(default)]
    pub motivo: String,
}

/// Un requisito del producto. `modulos` lo liga al código que lo implementa.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Requisito {
    pub id: String,
    pub titulo: String,
    #[serde(default)]
    pub seccion: String,
    /// Importancia para el usuario, de 1 a 3.
    #[serde(default = "peso_por_defecto")]
    pub peso: u8,
    #[serde(default)]
    pub pruebas: Vec<String>,
    #[serde(default)]
    pub bordes: Vec<String>,
    #[serde(default)]
    pub escenarios: Vec<String>,
    #[serde(default)]
    pub criterios: Vec<String>,
    /// Módulos del código que implementan el requisito. Ej.: `protocolo`.
    #[serde(default)]
    pub modulos: Vec<String>,
}

/// Capas de módulos. Una capa importa solo capas posteriores.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ArquitecturaTarea {
    pub capas: Vec<Vec<String>>,
}

/// Comando de eficiencia. Imprime JSON `{"ops_s": f64}` y debe llegar a `piso`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EficienciaTarea {
    pub cmd: String,
    pub piso: f64,
}

/// Mutantes y minutos de la sonda de mutación (Tarea 9e). Ambos deben ser mayores que cero.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PruebasTarea {
    #[serde(default = "mutantes_max_por_defecto")]
    pub mutantes_max: u32,
    #[serde(default = "minutos_max_por_defecto")]
    pub minutos_max: u32,
}

/// Mutantes que se miden si la tarea no define `[pruebas]`.
pub const MUTANTES_MAX_DEFECTO: u32 = 60;
/// Minutos de corrida que se usan si la tarea no define `[pruebas]`.
pub const MINUTOS_MAX_DEFECTO: u32 = 20;

fn mutantes_max_por_defecto() -> u32 {
    MUTANTES_MAX_DEFECTO
}

fn minutos_max_por_defecto() -> u32 {
    MINUTOS_MAX_DEFECTO
}

/// Instalación y arranque del producto, en un contenedor limpio (Tarea 9d).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EntregaTarea {
    /// Comando de instalación. Corre en una copia del repo.
    pub instalar: String,
    /// Comando que deja el producto arriba. Corre en segundo plano.
    pub correr: String,
    /// Archivos que el repo debe traer. Ej.: `README.md`.
    #[serde(default)]
    pub archivos: Vec<String>,
    /// Segundos que se espera antes de revisar que `correr` sigue vivo.
    #[serde(default = "espera_por_defecto")]
    pub espera_segundos: u64,
}

/// `[calibracion]` de `tarea.toml`: el repo bueno que `oraculo calibrar` usa sin `--repo`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CalibracionTarea {
    /// Repo bueno. Una ruta relativa se resuelve desde la carpeta de la tarea.
    #[serde(default)]
    pub repo: Option<String>,
    /// Funciones donde el bucle O(n²) de la calibración puede caer. Vacía: cualquier función de producción.
    #[serde(default)]
    pub camino_caliente: Vec<String>,
    /// Mutantes equivalentes que la calibración nunca inyecta. Las declara una persona: Root no escribe esta lista.
    #[serde(default)]
    pub equivalentes: Vec<Equivalente>,
}

/// `[alcance]` de `tarea.toml`: qué paquetes y features miden nextest y cargo-mutants. Sin tabla, el
/// proyecto corre con sus defaults.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AlcanceTarea {
    /// Paquetes del workspace. Solo `[A-Za-z0-9_-]`. Ej.: `clap_complete`.
    #[serde(default)]
    pub paquetes: Vec<String>,
    /// Features del paquete. Solo `[A-Za-z0-9_/+-]`. Se pasan separadas por coma.
    #[serde(default)]
    pub features: Vec<String>,
    /// Pasa `--all-features`. No puede combinarse con `features`.
    #[serde(default)]
    pub todas_las_features: bool,
}

impl AlcanceTarea {
    /// Argumentos de `cargo nextest`: ` -p <paquete>` por paquete, luego las features. Vacío si no hay nada.
    pub fn args_nextest(&self) -> String {
        self.args("-p")
    }

    /// Argumentos de `cargo mutants`: como `args_nextest`, con ` --package <paquete>`. Vacío si no hay nada.
    pub fn args_mutants(&self) -> String {
        self.args("--package")
    }

    /// Une los paquetes con `flag_paquete` y luego las features. Los nombres ya están validados.
    fn args(&self, flag_paquete: &str) -> String {
        let mut args = String::new();
        for paquete in &self.paquetes {
            args.push_str(&format!(" {flag_paquete} {paquete}"));
        }
        if self.todas_las_features {
            args.push_str(" --all-features");
        } else if !self.features.is_empty() {
            args.push_str(&format!(" --features {}", self.features.join(",")));
        }
        args
    }
}

/// Dice si `texto` no está vacío y solo trae ASCII alfanumérico o alguno de `extra`.
fn solo_con(texto: &str, extra: &[char]) -> bool {
    !texto.is_empty()
        && texto
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(&c))
}

/// Un flujo real de usuario. `cmd` sale 0 si el flujo funciona.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Escenario {
    /// Nombre estable. Solo `[A-Za-z0-9._-]`. Los requisitos lo citan por este id.
    pub id: String,
    pub cmd: String,
    /// El escenario pide red. Root no lo corre.
    #[serde(default)]
    pub red: bool,
}

fn espera_por_defecto() -> u64 {
    5
}

fn peso_por_defecto() -> u8 {
    1
}

fn repeticiones_por_defecto() -> u32 {
    1
}

fn repeticiones_inestable_por_defecto() -> u32 {
    10
}

impl Tarea {
    /// Lee `<dir>/tarea.toml`.
    pub fn cargar_de(dir: &Path) -> Result<Tarea, ErrorOraculo> {
        let ruta = dir.join("tarea.toml");
        let texto = fs::read_to_string(&ruta)
            .map_err(|e| ErrorOraculo::Tarea(format!("no se pudo leer {}: {e}", ruta.display())))?;
        let mut tarea: Tarea = toml::from_str(&texto)
            .map_err(|e| ErrorOraculo::Tarea(format!("{}: {e}", ruta.display())))?;
        tarea
            .validar()
            .map_err(|e| ErrorOraculo::Tarea(format!("{}: {e}", ruta.display())))?;
        tarea.dir = dir.to_path_buf();
        Ok(tarea)
    }

    /// Repeticiones de 1 o más. Cada test excluido tiene un motivo y aparece una sola vez.
    fn validar(&self) -> Result<(), String> {
        if self.repeticiones == 0 {
            return Err("repeticiones debe ser 1 o más".into());
        }
        if self.repeticiones_inestable < self.repeticiones {
            return Err(format!(
                "repeticiones_inestable ({}) es menor que repeticiones ({})",
                self.repeticiones_inestable, self.repeticiones
            ));
        }
        self.validar_escenarios()?;
        let mut vistos = std::collections::BTreeSet::new();
        for exclusion in self.entorno.iter().chain(&self.oraculo_dudoso) {
            if exclusion.motivo.trim().is_empty() {
                return Err(format!("exclusión de {} sin motivo", exclusion.test));
            }
            if !vistos.insert(exclusion.test.as_str()) {
                return Err(format!(
                    "el test {} está excluido dos veces",
                    exclusion.test
                ));
            }
        }
        self.validar_equivalentes()?;
        self.validar_pruebas()?;
        self.validar_alcance()?;
        self.validar_requisitos()
    }

    /// Paquetes con `[A-Za-z0-9_-]`, features con `[A-Za-z0-9_/+-]`. `todas_las_features` no combina con features.
    fn validar_alcance(&self) -> Result<(), String> {
        let Some(alcance) = &self.alcance else {
            return Ok(());
        };
        for paquete in &alcance.paquetes {
            if !solo_con(paquete, &['_', '-']) {
                return Err(format!("paquete de [alcance] inválido: {paquete:?}"));
            }
        }
        for feature in &alcance.features {
            if !solo_con(feature, &['_', '/', '+', '-']) {
                return Err(format!("feature de [alcance] inválida: {feature:?}"));
            }
        }
        if alcance.todas_las_features && !alcance.features.is_empty() {
            return Err("[alcance] con todas_las_features = true no puede traer features".into());
        }
        Ok(())
    }

    /// Cada equivalente declarado tiene un motivo con texto. El error dice el archivo y la línea.
    /// Dos entradas con el mismo archivo, línea y edición son un error: la segunda sobra.
    fn validar_equivalentes(&self) -> Result<(), String> {
        let Some(calibracion) = &self.calibracion else {
            return Ok(());
        };
        let mut vistos = std::collections::BTreeSet::new();
        for equivalente in &calibracion.equivalentes {
            if equivalente.motivo.trim().is_empty() {
                return Err(format!(
                    "un equivalente necesita su motivo ({}:{})",
                    equivalente.archivo, equivalente.linea
                ));
            }
            let clave = (
                equivalente.archivo.as_str(),
                equivalente.linea,
                equivalente.edicion.trim(),
            );
            if !vistos.insert(clave) {
                return Err(format!(
                    "equivalente repetido: {}:{} ({})",
                    equivalente.archivo, equivalente.linea, equivalente.edicion
                ));
            }
        }
        Ok(())
    }

    /// Los límites de `[pruebas]` deben ser mayores que cero.
    fn validar_pruebas(&self) -> Result<(), String> {
        if let Some(p) = &self.pruebas {
            if p.mutantes_max == 0 {
                return Err("pruebas.mutantes_max debe ser 1 o más".into());
            }
            if p.minutos_max == 0 {
                return Err("pruebas.minutos_max debe ser 1 o más".into());
            }
        }
        Ok(())
    }

    /// Cada escenario tiene id único, con solo `[A-Za-z0-9._-]`.
    fn validar_escenarios(&self) -> Result<(), String> {
        let mut ids = std::collections::BTreeSet::new();
        for escenario in &self.escenario {
            let valido = !escenario.id.is_empty()
                && escenario
                    .id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
            if !valido {
                return Err(format!("id de escenario inválido: {:?}", escenario.id));
            }
            if !ids.insert(escenario.id.as_str()) {
                return Err(format!("el escenario {} está repetido", escenario.id));
            }
        }
        Ok(())
    }

    /// Cada requisito tiene id único y peso de 1 a 3.
    fn validar_requisitos(&self) -> Result<(), String> {
        let mut ids = std::collections::BTreeSet::new();
        for requisito in &self.requisito {
            if !ids.insert(requisito.id.as_str()) {
                return Err(format!("el requisito {} está repetido", requisito.id));
            }
            if !(1..=3).contains(&requisito.peso) {
                return Err(format!(
                    "el peso de {} debe estar entre 1 y 3",
                    requisito.id
                ));
            }
        }
        Ok(())
    }

    /// Lee la tarea `nombre` de `<root_home()>/oraculos/<nombre>/`.
    pub fn cargar(nombre: &str) -> Result<Tarea, ErrorOraculo> {
        cargar_en(&root_home(), nombre)
    }

    /// Argumentos de alcance para `cargo nextest`. Vacío sin `[alcance]`.
    pub fn alcance_nextest(&self) -> String {
        self.alcance
            .as_ref()
            .map_or(String::new(), AlcanceTarea::args_nextest)
    }

    /// Argumentos de alcance para `cargo mutants`. Vacío sin `[alcance]`.
    pub fn alcance_mutants(&self) -> String {
        self.alcance
            .as_ref()
            .map_or(String::new(), AlcanceTarea::args_mutants)
    }
}

/// Carga la tarea desde una base dada. El nombre no puede traer rutas.
pub fn cargar_en(home: &Path, nombre: &str) -> Result<Tarea, ErrorOraculo> {
    let con_ruta =
        nombre.is_empty() || nombre.contains(['/', '\\']) || nombre == "." || nombre == "..";
    if con_ruta {
        return Err(ErrorOraculo::Tarea(format!(
            "nombre de tarea inválido: {nombre:?}"
        )));
    }
    let tarea = Tarea::cargar_de(&home.join("oraculos").join(nombre))?;
    // Una carpeta copiada con el `nombre` de otra tarea pisaría sus pendientes y su evidencia (M18).
    if tarea.nombre != nombre {
        return Err(ErrorOraculo::TareaDefinicion(format!(
            "la carpeta {nombre:?} declara nombre = {:?} en tarea.toml: los dos deben coincidir",
            tarea.nombre
        )));
    }
    Ok(tarea)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const MINIMO: &str = r#"
nombre = "memora"
lenguaje = "rust"
imagen = "root-oraculo-rust:1"
spec = "bootstrap/docs/SPEC.md"

[contrato]
cmd = "pytest -q"

[oculto]
cmd = "pytest -q /oraculo/oculto"
"#;

    /// `containerfile` es campo de la raíz: va antes de cualquier tabla.
    const CONTAINERFILE: &str = "containerfile = \"bootstrap/Dockerfile\"\n";

    const ETAPAS_FUTURAS: &str = r#"
[[requisito]]
id = "R1"
titulo = "Protocolo RESP2"

[[escenario]]
id = "e2e-set-get"
cmd = "/oraculo/escenarios/set_get.sh"

[[sonda]]
nombre = "gitleaks"

[pruebas]
mutantes_max = 60

[eficiencia]
cmd = "python /oraculo/bench.py /repo"
piso = 5000.0

[arquitectura]
capas = [["protocolo"], ["comandos"]]
"#;

    fn escribir(dir: &Path, texto: &str) {
        fs::write(dir.join("tarea.toml"), texto).expect("escribe tarea.toml");
    }

    #[test]
    fn tarea_toml_minimo_parsea() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(dir.path(), MINIMO);
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert_eq!(t.nombre, "memora");
        assert_eq!(t.lenguaje, "rust");
        assert_eq!(t.imagen, "root-oraculo-rust:1");
        assert_eq!(t.containerfile, None);
        assert_eq!(t.spec, "bootstrap/docs/SPEC.md");
        assert_eq!(t.contrato.cmd, "pytest -q");
        assert_eq!(t.oculto.cmd, "pytest -q /oraculo/oculto");
        assert_eq!(t.dir, dir.path());
    }

    #[test]
    fn tarea_secciones_de_etapas_futuras_se_ignoran() {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = format!("{CONTAINERFILE}{MINIMO}{ETAPAS_FUTURAS}");
        escribir(dir.path(), &texto);
        let t = Tarea::cargar_de(dir.path()).expect("parsea con secciones extra");
        assert_eq!(t.contrato.cmd, "pytest -q");
        assert_eq!(t.containerfile.as_deref(), Some("bootstrap/Dockerfile"));
    }

    #[test]
    fn tarea_falta_un_campo_obligatorio_da_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let sin_spec = MINIMO.replace("spec = \"bootstrap/docs/SPEC.md\"\n", "");
        escribir(dir.path(), &sin_spec);
        assert!(matches!(
            Tarea::cargar_de(dir.path()),
            Err(ErrorOraculo::Tarea(_))
        ));
    }

    #[test]
    fn tarea_toml_invalido_da_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(dir.path(), "nombre = ");
        assert!(matches!(
            Tarea::cargar_de(dir.path()),
            Err(ErrorOraculo::Tarea(_))
        ));
    }

    #[test]
    fn repeticiones_por_defecto_es_1() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(dir.path(), MINIMO);
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert_eq!(t.repeticiones, 1);
        assert!(t.entorno.is_empty());
        assert!(t.oraculo_dudoso.is_empty());
    }

    #[test]
    fn repeticiones_leen_exclusiones_de_entorno_y_oraculo() {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = MINIMO.replace("[contrato]", "repeticiones = 3\n\n[contrato]")
            + "\n[[entorno]]\ntest = \"a::b\"\nmotivo = \"lavapipe\"\n\
               \n[[oraculo_dudoso]]\ntest = \"c::d\"\nmotivo = \"orden de spin\"\n";
        escribir(dir.path(), &texto);
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert_eq!(t.repeticiones, 3);
        assert_eq!(t.entorno[0].test, "a::b");
        assert_eq!(t.oraculo_dudoso[0].motivo, "orden de spin");
    }

    #[test]
    fn repeticiones_cero_es_error_de_carga() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(
            dir.path(),
            &MINIMO.replace("[contrato]", "repeticiones = 0\n\n[contrato]"),
        );
        assert!(matches!(
            Tarea::cargar_de(dir.path()),
            Err(ErrorOraculo::Tarea(_))
        ));
    }

    #[test]
    fn repeticiones_inestable_por_defecto_es_10() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(dir.path(), MINIMO);
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert_eq!(t.repeticiones_inestable, 10);
    }

    #[test]
    fn repeticiones_inestable_menor_que_repeticiones_es_error_de_carga() {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = MINIMO.replace(
            "[contrato]",
            "repeticiones = 5\nrepeticiones_inestable = 4\n\n[contrato]",
        );
        escribir(dir.path(), &texto);
        assert!(matches!(
            Tarea::cargar_de(dir.path()),
            Err(ErrorOraculo::Tarea(_))
        ));
    }

    #[test]
    fn repeticiones_inestable_igual_a_repeticiones_carga() {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = MINIMO.replace(
            "[contrato]",
            "repeticiones = 5\nrepeticiones_inestable = 5\n\n[contrato]",
        );
        escribir(dir.path(), &texto);
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert_eq!((t.repeticiones, t.repeticiones_inestable), (5, 5));
    }

    #[test]
    fn repeticiones_reintento_se_lee_de_la_suite() {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = MINIMO.replace(
            "cmd = \"pytest -q /oraculo/oculto\"",
            "cmd = \"pytest -q /oraculo/oculto\"\nreintento = \"pytest -q {tests}\"",
        );
        escribir(dir.path(), &texto);
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert_eq!(t.oculto.reintento.as_deref(), Some("pytest -q {tests}"));
        assert_eq!(t.contrato.reintento, None);
    }

    #[test]
    fn exclusion_sin_motivo_es_error_de_carga() {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = format!("{MINIMO}\n[[entorno]]\ntest = \"a::b\"\nmotivo = \"  \"\n");
        escribir(dir.path(), &texto);
        assert!(matches!(
            Tarea::cargar_de(dir.path()),
            Err(ErrorOraculo::Tarea(_))
        ));
    }

    #[test]
    fn exclusion_del_mismo_test_dos_veces_es_error_de_carga() {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = format!(
            "{MINIMO}\n[[entorno]]\ntest = \"a::b\"\nmotivo = \"x\"\n\
             \n[[oraculo_dudoso]]\ntest = \"a::b\"\nmotivo = \"y\"\n"
        );
        escribir(dir.path(), &texto);
        assert!(matches!(
            Tarea::cargar_de(dir.path()),
            Err(ErrorOraculo::Tarea(_))
        ));
    }

    #[test]
    fn tarea_inexistente_da_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert!(matches!(
            Tarea::cargar_de(&dir.path().join("no-existe")),
            Err(ErrorOraculo::Tarea(_))
        ));
    }

    #[test]
    fn tarea_cargar_respeta_root_home() {
        let home = tempfile::tempdir().expect("temp dir");
        let dir = home.path().join("oraculos").join("memora");
        fs::create_dir_all(&dir).expect("crea la carpeta");
        escribir(&dir, MINIMO);
        let t = cargar_en(home.path(), "memora").expect("carga desde ROOT_HOME");
        assert_eq!(t.dir, dir);
    }

    #[test]
    fn tarea_nombre_distinto_de_la_carpeta_es_error_con_codigo_2() {
        let home = tempfile::tempdir().expect("temp dir");
        let dir = home.path().join("oraculos").join("copia");
        fs::create_dir_all(&dir).expect("crea la carpeta");
        escribir(&dir, MINIMO);
        let error = cargar_en(home.path(), "copia").expect_err("el nombre no coincide");
        assert!(matches!(error, ErrorOraculo::TareaDefinicion(_)), "{error}");
        assert_eq!(error.codigo_de_salida(), 2);
    }

    #[test]
    fn tarea_nombre_con_ruta_se_rechaza() {
        let home = tempfile::tempdir().expect("temp dir");
        for nombre in ["", ".", "..", "../otra", "a/b", "a\\b"] {
            assert!(
                matches!(cargar_en(home.path(), nombre), Err(ErrorOraculo::Tarea(_))),
                "debe rechazar {nombre:?}"
            );
        }
    }

    const REQUISITOS: &str = r###"
[[requisito]]
id = "R1"
titulo = "Protocolo RESP2"
seccion = "## Protocolo"
peso = 3
pruebas = ["test_m1_protocolo"]
bordes = ["test_m1_protocolo::test_trama_partida"]
escenarios = ["e2e-set-get"]
criterios = ["completitud.alcance"]
modulos = ["protocolo"]

[[requisito]]
id = "R2"
titulo = "Almacen"

[arquitectura]
capas = [["protocolo"], ["comandos"], ["almacen"]]

[eficiencia]
cmd = "python /oraculo/bench.py /repo"
piso = 5000.0
"###;

    #[test]
    fn requisitos_arquitectura_y_eficiencia_se_parsean() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(dir.path(), &format!("{MINIMO}{REQUISITOS}"));
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert_eq!(t.requisito.len(), 2);
        let r1 = &t.requisito[0];
        assert_eq!(r1.id, "R1");
        assert_eq!(r1.seccion, "## Protocolo");
        assert_eq!(r1.peso, 3);
        assert_eq!(r1.pruebas, ["test_m1_protocolo"]);
        assert_eq!(r1.bordes, ["test_m1_protocolo::test_trama_partida"]);
        assert_eq!(r1.escenarios, ["e2e-set-get"]);
        assert_eq!(r1.criterios, ["completitud.alcance"]);
        assert_eq!(r1.modulos, ["protocolo"]);
        let r2 = &t.requisito[1];
        assert_eq!(r2.peso, 1);
        assert!(r2.modulos.is_empty());
        let arq = t.arquitectura.expect("arquitectura");
        assert_eq!(arq.capas.len(), 3);
        assert_eq!(arq.capas[0], ["protocolo"]);
        let efi = t.eficiencia.expect("eficiencia");
        assert_eq!(efi.cmd, "python /oraculo/bench.py /repo");
        assert_eq!(efi.piso, 5000.0);
    }

    #[test]
    fn sin_requisitos_ni_secciones_quedan_vacios() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(dir.path(), MINIMO);
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert!(t.requisito.is_empty());
        assert!(t.arquitectura.is_none());
        assert!(t.eficiencia.is_none());
    }

    #[test]
    fn requisito_peso_fuera_de_rango_es_error_de_carga() {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = format!("{MINIMO}\n[[requisito]]\nid = \"R1\"\ntitulo = \"x\"\npeso = 4\n");
        escribir(dir.path(), &texto);
        assert!(matches!(
            Tarea::cargar_de(dir.path()),
            Err(ErrorOraculo::Tarea(_))
        ));
    }

    #[test]
    fn requisito_peso_cero_es_error_de_carga() {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = format!("{MINIMO}\n[[requisito]]\nid = \"R1\"\ntitulo = \"x\"\npeso = 0\n");
        escribir(dir.path(), &texto);
        assert!(matches!(
            Tarea::cargar_de(dir.path()),
            Err(ErrorOraculo::Tarea(_))
        ));
    }

    #[test]
    fn requisito_id_duplicado_es_error_de_carga() {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = format!(
            "{MINIMO}\n[[requisito]]\nid = \"R1\"\ntitulo = \"a\"\n\n[[requisito]]\nid = \"R1\"\ntitulo = \"b\"\n"
        );
        escribir(dir.path(), &texto);
        assert!(matches!(
            Tarea::cargar_de(dir.path()),
            Err(ErrorOraculo::Tarea(_))
        ));
    }

    const ENTREGA: &str = r#"
[entrega]
instalar = "cargo build --release"
correr = "./target/release/memora --config memora.conf.example"
archivos = ["README.md", "Dockerfile"]

[[escenario]]
id = "e2e-set-get"
cmd = "/oraculo/escenarios/set_get.sh"

[[escenario]]
id = "reinicio.v2_ok"
cmd = "exit 0"
"#;

    #[test]
    fn escenario_red_por_defecto_es_falso_y_con_red_true_es_verdadero() {
        let dir = tempfile::tempdir().expect("temp dir");
        // Un tarea.toml viejo: `[[escenario]]` sin `red`.
        escribir(
            dir.path(),
            &format!("{MINIMO}\n[[escenario]]\nid = \"a\"\ncmd = \"exit 0\"\n"),
        );
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert!(!t.escenario[0].red);
        escribir(
            dir.path(),
            &format!("{MINIMO}\n[[escenario]]\nid = \"a\"\ncmd = \"exit 0\"\nred = true\n"),
        );
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert!(t.escenario[0].red);
    }

    #[test]
    fn entrega_seccion_y_escenarios_se_parsean() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(dir.path(), &format!("{MINIMO}{ENTREGA}"));
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        let e = t.entrega.expect("entrega");
        assert_eq!(e.instalar, "cargo build --release");
        assert_eq!(
            e.correr,
            "./target/release/memora --config memora.conf.example"
        );
        assert_eq!(e.archivos, ["README.md", "Dockerfile"]);
        assert_eq!(e.espera_segundos, 5, "espera por defecto de 5 s");
        assert_eq!(t.escenario.len(), 2);
        assert_eq!(t.escenario[0].id, "e2e-set-get");
        assert_eq!(t.escenario[1].cmd, "exit 0");
    }

    #[test]
    fn entrega_sin_secciones_quedan_none_y_vacio() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(dir.path(), MINIMO);
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert!(t.entrega.is_none());
        assert!(t.escenario.is_empty());
    }

    #[test]
    fn entrega_espera_segundos_y_archivos_se_leen_si_estan() {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = format!(
            "{MINIMO}\n[entrega]\ninstalar = \"true\"\ncorrer = \"true\"\nespera_segundos = 2\n"
        );
        escribir(dir.path(), &texto);
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        let e = t.entrega.expect("entrega");
        assert_eq!(e.espera_segundos, 2);
        assert!(e.archivos.is_empty());
    }

    #[test]
    fn entrega_id_de_escenario_con_caracteres_raros_es_error_de_carga() {
        for id in ["a b", "a/b", "a;rm", "a$(x)", "", "ñu"] {
            let dir = tempfile::tempdir().expect("temp dir");
            let texto = format!("{MINIMO}\n[[escenario]]\nid = \"{id}\"\ncmd = \"exit 0\"\n");
            escribir(dir.path(), &texto);
            assert!(
                matches!(Tarea::cargar_de(dir.path()), Err(ErrorOraculo::Tarea(_))),
                "debe rechazar el id {id:?}"
            );
        }
    }

    const PRUEBAS: &str = "\n[pruebas]\nmutantes_max = 60\nminutos_max = 20\n";

    #[test]
    fn pruebas_tabla_se_parsea_con_sus_valores() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(dir.path(), &format!("{MINIMO}{PRUEBAS}"));
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        let p = t.pruebas.expect("pruebas");
        assert_eq!(p.mutantes_max, 60);
        assert_eq!(p.minutos_max, 20);
    }

    #[test]
    fn pruebas_sin_tabla_quedan_none() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(dir.path(), MINIMO);
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert!(t.pruebas.is_none());
    }

    #[test]
    fn pruebas_mutantes_max_cero_es_error_de_carga() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(
            dir.path(),
            &format!("{MINIMO}\n[pruebas]\nmutantes_max = 0\nminutos_max = 20\n"),
        );
        assert!(matches!(
            Tarea::cargar_de(dir.path()),
            Err(ErrorOraculo::Tarea(_))
        ));
    }

    #[test]
    fn pruebas_minutos_max_cero_es_error_de_carga() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(
            dir.path(),
            &format!("{MINIMO}\n[pruebas]\nmutantes_max = 60\nminutos_max = 0\n"),
        );
        assert!(matches!(
            Tarea::cargar_de(dir.path()),
            Err(ErrorOraculo::Tarea(_))
        ));
    }

    #[test]
    fn calibracion_camino_caliente_se_lee_de_la_tabla() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(
            dir.path(),
            &format!("{MINIMO}\n[calibracion]\ncamino_caliente = [\"procesar\"]\n"),
        );
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        let c = t.calibracion.expect("calibracion");
        assert_eq!(c.camino_caliente, vec!["procesar".to_string()]);
    }

    #[test]
    fn calibracion_tarea_vieja_sin_camino_caliente_carga() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(
            dir.path(),
            &format!("{MINIMO}\n[calibracion]\nrepo = \"repo-bueno\"\n"),
        );
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        let c = t.calibracion.expect("calibracion");
        assert!(c.camino_caliente.is_empty());
        assert_eq!(c.repo.as_deref(), Some("repo-bueno"));
    }

    #[test]
    fn entrega_id_de_escenario_repetido_es_error_de_carga() {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = format!(
            "{MINIMO}\n[[escenario]]\nid = \"a\"\ncmd = \"x\"\n\n[[escenario]]\nid = \"a\"\ncmd = \"y\"\n"
        );
        escribir(dir.path(), &texto);
        assert!(matches!(
            Tarea::cargar_de(dir.path()),
            Err(ErrorOraculo::Tarea(_))
        ));
    }

    const EQUIVALENTE_CON_MOTIVO: &str = "\n[calibracion]\n\n[[calibracion.equivalentes]]\n\
        archivo = \"src/composite_pattern.rs\"\nlinea = 113\nedicion = \"true -> false\"\n\
        motivo = \"la rama sin hijos da verdadero en ambos casos\"\n";

    #[test]
    fn equivalente_con_motivo_carga_con_sus_cuatro_campos() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(dir.path(), &format!("{MINIMO}{EQUIVALENTE_CON_MOTIVO}"));
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        let equivalentes = t.calibracion.expect("calibracion").equivalentes;
        assert_eq!(equivalentes.len(), 1);
        let e = &equivalentes[0];
        assert_eq!(e.archivo, "src/composite_pattern.rs");
        assert_eq!(e.linea, 113);
        assert_eq!(e.edicion, "true -> false");
        assert_eq!(e.motivo, "la rama sin hijos da verdadero en ambos casos");
    }

    #[test]
    fn equivalente_sin_motivo_es_error_de_carga_con_archivo_y_linea() {
        let dir = tempfile::tempdir().expect("temp dir");
        let sin_clave = EQUIVALENTE_CON_MOTIVO.replace(
            "motivo = \"la rama sin hijos da verdadero en ambos casos\"\n",
            "",
        );
        let solo_espacios = EQUIVALENTE_CON_MOTIVO.replace(
            "motivo = \"la rama sin hijos da verdadero en ambos casos\"",
            "motivo = \"   \"",
        );
        for texto in [sin_clave, solo_espacios] {
            escribir(dir.path(), &format!("{MINIMO}{texto}"));
            let error = Tarea::cargar_de(dir.path()).expect_err("debe rechazar el equivalente");
            assert!(
                matches!(&error, ErrorOraculo::Tarea(msg)
                    if msg.contains("un equivalente necesita su motivo")
                        && msg.contains("composite_pattern.rs:113")),
                "{error}"
            );
        }
    }

    /// Dos entradas iguales dan error de carga. El mensaje dice el archivo, la línea y la edición.
    #[test]
    fn equivalente_repetido_es_error_de_carga_con_archivo_linea_y_edicion() {
        let dir = tempfile::tempdir().expect("temp dir");
        // La segunda entrada repite la primera sin volver a abrir `[calibracion]`.
        let repetida = EQUIVALENTE_CON_MOTIVO.trim_start_matches("\n[calibracion]\n");
        escribir(
            dir.path(),
            &format!("{MINIMO}{EQUIVALENTE_CON_MOTIVO}{repetida}"),
        );
        let error =
            Tarea::cargar_de(dir.path()).expect_err("debe rechazar el equivalente repetido");
        assert!(
            matches!(&error, ErrorOraculo::Tarea(msg)
                if msg.contains("equivalente repetido")
                    && msg.contains("src/composite_pattern.rs:113")
                    && msg.contains("true -> false")),
            "{error}"
        );
    }

    #[test]
    fn calibracion_sin_tabla_queda_none() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(dir.path(), MINIMO);
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert!(t.calibracion.is_none());
    }

    const ALCANCE: &str = "\n[alcance]\npaquetes = [\"clap_complete\"]\n\
        features = [\"unstable-dynamic\"]\ntodas_las_features = false\n";

    fn alcance_de(paquetes: &[&str], features: &[&str], todas: bool) -> AlcanceTarea {
        AlcanceTarea {
            paquetes: paquetes.iter().map(|s| s.to_string()).collect(),
            features: features.iter().map(|s| s.to_string()).collect(),
            todas_las_features: todas,
        }
    }

    #[test]
    fn alcance_tabla_se_parsea_con_sus_valores() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(dir.path(), &format!("{MINIMO}{ALCANCE}"));
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        let a = t.alcance.expect("alcance");
        assert_eq!(a.paquetes, ["clap_complete"]);
        assert_eq!(a.features, ["unstable-dynamic"]);
        assert!(!a.todas_las_features);
    }

    #[test]
    fn alcance_sin_tabla_queda_none_y_los_metodos_dan_vacio() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(dir.path(), MINIMO);
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert!(t.alcance.is_none());
        assert_eq!(t.alcance_nextest(), "");
        assert_eq!(t.alcance_mutants(), "");
    }

    #[test]
    fn alcance_tabla_vacia_da_argumentos_vacios() {
        let a = alcance_de(&[], &[], false);
        assert_eq!(a.args_nextest(), "");
        assert_eq!(a.args_mutants(), "");
    }

    #[test]
    fn alcance_args_con_varios_paquetes_y_features_separadas_por_coma() {
        let a = alcance_de(
            &["clap_complete", "clap-lex"],
            &["unstable-dynamic", "serde/derive"],
            false,
        );
        assert_eq!(
            a.args_nextest(),
            " -p clap_complete -p clap-lex --features unstable-dynamic,serde/derive"
        );
        assert_eq!(
            a.args_mutants(),
            " --package clap_complete --package clap-lex --features unstable-dynamic,serde/derive"
        );
    }

    #[test]
    fn alcance_todas_las_features_da_all_features() {
        let a = alcance_de(&["clap_complete"], &[], true);
        assert_eq!(a.args_nextest(), " -p clap_complete --all-features");
        assert_eq!(a.args_mutants(), " --package clap_complete --all-features");
        let solo = alcance_de(&[], &[], true);
        assert_eq!(solo.args_nextest(), " --all-features");
    }

    #[test]
    fn alcance_metodos_de_tarea_usan_la_tabla() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(dir.path(), &format!("{MINIMO}{ALCANCE}"));
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert_eq!(
            t.alcance_nextest(),
            " -p clap_complete --features unstable-dynamic"
        );
        assert_eq!(
            t.alcance_mutants(),
            " --package clap_complete --features unstable-dynamic"
        );
    }

    #[test]
    fn alcance_paquete_invalido_es_error_de_carga() {
        for paquete in ["a b", "a;b", "", "a$(x)", "ñu", "a'b"] {
            let dir = tempfile::tempdir().expect("temp dir");
            let texto = format!("{MINIMO}\n[alcance]\npaquetes = [\"{paquete}\"]\n");
            escribir(dir.path(), &texto);
            assert!(
                matches!(Tarea::cargar_de(dir.path()), Err(ErrorOraculo::Tarea(_))),
                "debe rechazar el paquete {paquete:?}"
            );
        }
    }

    #[test]
    fn alcance_feature_invalida_es_error_de_carga() {
        for feature in ["x y", "$x", "", "a;b", "a'b", "ñu"] {
            let dir = tempfile::tempdir().expect("temp dir");
            let texto = format!("{MINIMO}\n[alcance]\nfeatures = [\"{feature}\"]\n");
            escribir(dir.path(), &texto);
            assert!(
                matches!(Tarea::cargar_de(dir.path()), Err(ErrorOraculo::Tarea(_))),
                "debe rechazar la feature {feature:?}"
            );
        }
    }

    #[test]
    fn alcance_nombres_validos_con_guion_barra_y_mas_cargan() {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = format!(
            "{MINIMO}\n[alcance]\npaquetes = [\"clap-lex_2\"]\nfeatures = [\"serde/derive\", \"c+x\"]\n"
        );
        escribir(dir.path(), &texto);
        assert!(Tarea::cargar_de(dir.path()).is_ok());
    }

    #[test]
    fn alcance_todas_las_features_con_features_es_error_de_carga() {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = format!("{MINIMO}\n[alcance]\nfeatures = [\"x\"]\ntodas_las_features = true\n");
        escribir(dir.path(), &texto);
        assert!(matches!(
            Tarea::cargar_de(dir.path()),
            Err(ErrorOraculo::Tarea(_))
        ));
    }

    #[test]
    fn alcance_todas_las_features_sin_features_carga() {
        let dir = tempfile::tempdir().expect("temp dir");
        let texto = format!("{MINIMO}\n[alcance]\ntodas_las_features = true\n");
        escribir(dir.path(), &texto);
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert_eq!(t.alcance_nextest(), " --all-features");
    }

    #[test]
    fn calibracion_sin_equivalentes_trae_lista_vacia() {
        let dir = tempfile::tempdir().expect("temp dir");
        escribir(
            dir.path(),
            &format!("{MINIMO}\n[calibracion]\ncamino_caliente = [\"procesar\"]\n"),
        );
        let t = Tarea::cargar_de(dir.path()).expect("parsea");
        assert!(t.calibracion.expect("calibracion").equivalentes.is_empty());
    }
}
