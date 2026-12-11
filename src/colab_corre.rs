//! Paquete de `corre` para Colab: `r00t colab empaquetar --corre`.
//!
//! El paquete lleva el binario, `GOAL.md`, `GOAL.hash`, `tools/colab/`, la config de la corrida, los plugins de
//! ECC que la config fija, los oráculos de las tareas pedidas y un manifiesto. Del ROOT_HOME solo
//! sale lo que la lista dice. Una revisión final frena claves, `.env` y `.credentials.json`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::borrado;
use crate::colab_calibra::{
    EXCLUIDOS, Imagen, PodmanReal, ROOT_PODMAN_BIN, Resumen, armar_oraculo_runtime, binario_podman,
    es_elf_x86_64, es_sha256_hex, revisar_root_toml, sha256_hex, version_de_rustc,
};
use crate::config::root_home;
use crate::corre::ErrorCorre;
use crate::corre::config::{ConfigCorrida, ruta_de};
use crate::goal::calcular_hash;
use crate::observe::ruta_eventos_en;
use crate::oracle::ErrorOraculo;
use crate::oracle::calibra::{Calibraciones, tiene_items_de_juez};
use crate::oracle::pendientes::nombre_de_tarea_valido;
use crate::tipos::{Estado, Evento, Fila, TODAS_LAS_DIMENSIONES, TipoEvento, Via};
use crate::track::agregar_en;
use serde_json::Value;

/// Imagen con `claude` y `rustc` que lee el paquete.
const IMAGEN_BUILDER: &str = "root-builder:1";
/// Imagen del oráculo: de ella salen `herramientas/`, `versiones.env` y `entorno.env`.
const IMAGEN_ORACULO: &str = "localhost/root-oraculo-rust:4";
/// Nombre del binario dentro del paquete.
const BINARIO: &str = "r00t";
/// Archivo de versiones del builder, en la raíz del paquete.
const VERSIONES: &str = "versiones-builder.env";
/// Manifiesto, en la raíz del paquete. Se escribe al final.
const MANIFIESTO: &str = "manifiesto.json";
/// Carpeta del ROOT_HOME que el paquete trae, con lo que el builder lee.
const RAIZ_HOME: &str = "root-home";
/// Carpeta de trabajo, dentro de ROOT_HOME. Se borra al salir.
const CARPETA_TMP: &str = "tmp";

/// Pedido de `colab empaquetar --corre`, tal como llega de la línea de comandos.
#[derive(Debug, Clone)]
pub struct PedidoEmpaquetarCorre {
    pub tareas: Vec<String>,
    pub config: String,
    pub pasada: u32,
    pub binario: PathBuf,
    pub raiz_root: Option<PathBuf>,
    pub salida: PathBuf,
    /// SHA-256 del instalador de rustup, en hexadecimal (64 caracteres).
    pub rustup_sha256: String,
}

/// Lee las versiones de `claude` y de `rustc` dentro de la imagen del builder.
pub trait ImagenBuilder {
    /// Salida de `claude --version`, por ejemplo `2.1.5 (Claude Code)`.
    fn version_claude(&self) -> Result<String, ErrorOraculo>;
    /// Salida de `rustc --version`.
    fn version_rustc(&self) -> Result<String, ErrorOraculo>;
    /// Salida de `node --version`, por ejemplo `v22.11.0`.
    fn version_node(&self) -> Result<String, ErrorOraculo>;
}

/// Imagen real: corre `claude` y `rustc` dentro de `root-builder:1` con podman.
/// Los tests no la usan.
pub struct PodmanBuilder;

impl PodmanBuilder {
    /// Corre `args` dentro de la imagen del builder y devuelve su salida, sin espacios al borde.
    fn correr(&self, args: &[&str]) -> Result<String, ErrorOraculo> {
        let binario = std::env::var_os(ROOT_PODMAN_BIN)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("podman"));
        let salida = Command::new(&binario)
            .args(["run", "--rm", IMAGEN_BUILDER])
            .args(args)
            .output()
            .map_err(|e| ErrorOraculo::Infra(format!("correr podman: {e}")))?;
        if !salida.status.success() {
            return Err(ErrorOraculo::Infra(format!(
                "{} falló en {IMAGEN_BUILDER}: {}",
                args.join(" "),
                String::from_utf8_lossy(&salida.stderr).trim()
            )));
        }
        Ok(String::from_utf8_lossy(&salida.stdout).trim().to_string())
    }
}

impl ImagenBuilder for PodmanBuilder {
    fn version_claude(&self) -> Result<String, ErrorOraculo> {
        self.correr(&["claude", "--version"])
    }
    fn version_rustc(&self) -> Result<String, ErrorOraculo> {
        self.correr(&["rustc", "--version"])
    }
    fn version_node(&self) -> Result<String, ErrorOraculo> {
        self.correr(&["node", "--version"])
    }
}

/// Manifiesto del paquete de `corre`. Lo lee quien corre el builder en Colab.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ManifiestoCorre {
    pub v: u32,
    pub tipo: String,
    pub pasada: u32,
    pub commit_root: String,
    pub config: String,
    pub binario_sha256: String,
    /// Id de la imagen del oráculo, que el runtime pasa al r00t.
    #[serde(default)]
    pub imagen_id: String,
    /// Tareas en el orden pedido.
    pub tareas: Vec<String>,
    /// Ruta absoluta original del plugin -> ruta relativa dentro del paquete.
    pub plugins: BTreeMap<String, String>,
    /// Ruta relativa -> SHA-256 de cada archivo del paquete, sin el manifiesto.
    pub archivos: BTreeMap<String, String>,
}

/// Punto de entrada de `colab empaquetar --corre`. Usa ROOT_HOME, git de la raíz y el builder real.
pub fn empaquetar_corre_cli(
    pedido: PedidoEmpaquetarCorre,
) -> Result<(Resumen, ParidadCorre), ErrorOraculo> {
    let raiz_root = match &pedido.raiz_root {
        Some(raiz) => raiz.clone(),
        None => std::env::current_dir()
            .map_err(|e| ErrorOraculo::Infra(format!("directorio actual: {e}")))?,
    };
    let commit = commit_de(&raiz_root)?;
    let oraculo = PodmanReal {
        binario: binario_podman(),
    };
    empaquetar_corre_con_paridad(
        &root_home(),
        &raiz_root,
        &commit,
        &pedido,
        &PodmanBuilder,
        &oraculo,
    )
}

/// Arma el paquete de `corre` con los datos dados y descarta la paridad. Solo lo usan los tests: el CLI
/// va por `empaquetar_corre_con_paridad`.
#[cfg(test)]
pub fn empaquetar_corre(
    home: &Path,
    raiz_root: &Path,
    commit: &str,
    pedido: &PedidoEmpaquetarCorre,
    imagen: &dyn ImagenBuilder,
    oraculo: &dyn Imagen,
) -> Result<Resumen, ErrorOraculo> {
    empaquetar_corre_con_paridad(home, raiz_root, commit, pedido, imagen, oraculo)
        .map(|(resumen, _)| resumen)
}

/// Igual que `empaquetar_corre`, y además devuelve la paridad de la calibración con la laptop. Si la
/// calibración del paquete no es la de la laptop, da `Uso` y no escribe el tar.
pub fn empaquetar_corre_con_paridad(
    home: &Path,
    raiz_root: &Path,
    commit: &str,
    pedido: &PedidoEmpaquetarCorre,
    imagen: &dyn ImagenBuilder,
    oraculo: &dyn Imagen,
) -> Result<(Resumen, ParidadCorre), ErrorOraculo> {
    if !es_sha256_hex(&pedido.rustup_sha256) {
        return Err(ErrorOraculo::Uso(
            "--rustup-sha256 debe tener 64 caracteres hexadecimales".into(),
        ));
    }
    validar_tareas(home, &pedido.tareas)?;
    let config = ConfigCorrida::cargar(home, &pedido.config).map_err(error_de_corre)?;
    let bytes = fs::read(&pedido.binario)
        .map_err(|e| ErrorOraculo::Infra(format!("leer {}: {e}", pedido.binario.display())))?;
    if !es_elf_x86_64(&bytes) {
        return Err(ErrorOraculo::Uso(format!(
            "{} no es un ELF x86-64",
            pedido.binario.display()
        )));
    }
    if !raiz_root.join("tools/colab").is_dir() {
        return Err(ErrorOraculo::Uso(format!(
            "falta tools/colab/ en {}",
            raiz_root.display()
        )));
    }
    if !raiz_root.join("GOAL.md").is_file() {
        return Err(ErrorOraculo::Uso(format!(
            "falta GOAL.md en {}",
            raiz_root.display()
        )));
    }
    if !raiz_root.join("GOAL.hash").is_file() {
        return Err(ErrorOraculo::Uso(format!(
            "falta GOAL.hash en {}",
            raiz_root.display()
        )));
    }
    let root_toml = home.join("root.toml");
    if root_toml.is_file() {
        let texto = fs::read_to_string(&root_toml)
            .map_err(|e| ErrorOraculo::Infra(format!("leer root.toml: {e}")))?;
        revisar_root_toml(&texto).map_err(ErrorOraculo::Uso)?;
    }
    let plugins = plugins_de(&config)?;

    // La carpeta de trabajo vive en ROOT_HOME/tmp y se borra al salir, también ante error.
    let tmp = home.join(CARPETA_TMP);
    fs::create_dir_all(&tmp)
        .map_err(|e| ErrorOraculo::Infra(format!("crear {}: {e}", tmp.display())))?;
    let staging = tmp.join(format!("colab-empaquetar-corre-{}", std::process::id()));
    borrado::borrar_dir_dentro(&tmp, &staging)
        .map_err(|e| ErrorOraculo::Infra(format!("limpiar {}: {e}", staging.display())))?;
    fs::create_dir_all(&staging)
        .map_err(|e| ErrorOraculo::Infra(format!("crear {}: {e}", staging.display())))?;
    let resultado = armar(
        &Armado {
            home,
            raiz_root,
            commit,
            pedido,
            bytes: &bytes,
            plugins: &plugins,
            staging: &staging,
        },
        imagen,
        oraculo,
    );
    let limpieza = borrado::borrar_dir_dentro(&tmp, &staging);
    let (resumen, paridad) = resultado?;
    limpieza.map_err(|e| ErrorOraculo::Infra(format!("borrar la carpeta de trabajo: {e}")))?;
    Ok((resumen, paridad))
}

/// Paridad de la calibración del paquete con la de la laptop: cuántas tareas y dimensiones se compararon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParidadCorre {
    pub tareas: usize,
    pub dimensiones: usize,
}

/// Compara, por tarea pedida y por dimensión, la calibración de `home_laptop` con la de `home_paquete`.
/// Cada `version_en` se calcula en su home, con el hash del `tarea.toml` de la tarea en ese home (`""` si no
/// lo tiene). Si algo difiere, da `Uso` con la tarea, la dimensión y los valores que no coinciden.
pub fn comparar_calibracion(
    home_laptop: &Path,
    home_paquete: &Path,
    tareas: &[String],
) -> Result<ParidadCorre, ErrorOraculo> {
    let cal_laptop = Calibraciones::cargar(home_laptop)?;
    let cal_paquete = Calibraciones::cargar(home_paquete)?;
    for tarea in tareas {
        let hash_laptop = hash_de_tarea_en(home_laptop, tarea)?;
        let hash_paquete = hash_de_tarea_en(home_paquete, tarea)?;
        for dimension in TODAS_LAS_DIMENSIONES {
            let laptop = cal_laptop.version_en(home_laptop, tarea, &hash_laptop, dimension);
            let paquete = cal_paquete.version_en(home_paquete, tarea, &hash_paquete, dimension);
            if laptop == paquete {
                continue;
            }
            let juez = tiene_items_de_juez(dimension);
            let mut difiere = Vec::new();
            if laptop.tareas != paquete.tareas {
                difiere.push(format!(
                    "tareas: laptop={:?} paquete={:?}",
                    laptop.tareas, paquete.tareas
                ));
            }
            for (nombre, valor_laptop, valor_paquete) in [
                ("defectos", laptop.defectos, paquete.defectos),
                ("detectados", laptop.detectados, paquete.detectados),
                (
                    "limpios_con_veredicto",
                    laptop.limpios_con_veredicto,
                    paquete.limpios_con_veredicto,
                ),
                ("limpios_bien", laptop.limpios_bien, paquete.limpios_bien),
                ("limpios", laptop.limpios, paquete.limpios),
                (
                    "limpios_sin_veredicto",
                    laptop.limpios_sin_veredicto,
                    paquete.limpios_sin_veredicto,
                ),
                (
                    "defectos_sin_veredicto",
                    laptop.defectos_sin_veredicto,
                    paquete.defectos_sin_veredicto,
                ),
            ] {
                if valor_laptop != valor_paquete {
                    difiere.push(format!(
                        "{nombre}: laptop={valor_laptop} paquete={valor_paquete}"
                    ));
                }
            }
            let (calibrada_laptop, calibrada_paquete) =
                (laptop.calibrada(juez), paquete.calibrada(juez));
            if calibrada_laptop != calibrada_paquete {
                difiere.push(format!(
                    "calibrada: laptop={calibrada_laptop} paquete={calibrada_paquete}"
                ));
            }
            if difiere.is_empty() {
                // `Version` difiere en algo que no mostramos: no debe pasar, pero no se calla.
                difiere.push("la versión no coincide".into());
            }
            return Err(ErrorOraculo::Uso(format!(
                "la calibración de {tarea} en {dimension:?} no es igual a la de la laptop: {}",
                difiere.join("; ")
            )));
        }
    }
    Ok(ParidadCorre {
        tareas: tareas.len(),
        dimensiones: TODAS_LAS_DIMENSIONES.len(),
    })
}

/// Hash del `tarea.toml` de `tarea` en `home`. `""` si el archivo no existe: la calibración de esa tarea
/// queda sin filas que cuenten. Otro error de lectura es de infraestructura.
fn hash_de_tarea_en(home: &Path, tarea: &str) -> Result<String, ErrorOraculo> {
    let ruta = home.join("oraculos").join(tarea).join("tarea.toml");
    match fs::read(&ruta) {
        Ok(bytes) => Ok(calcular_hash(&bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(ErrorOraculo::Infra(format!("leer {}: {e}", ruta.display()))),
    }
}

/// Datos fijos de un armado. Viajan juntos para no alargar las firmas.
struct Armado<'a> {
    home: &'a Path,
    raiz_root: &'a Path,
    commit: &'a str,
    pedido: &'a PedidoEmpaquetarCorre,
    bytes: &'a [u8],
    /// Ruta absoluta original del plugin -> ruta relativa dentro del paquete.
    plugins: &'a BTreeMap<PathBuf, String>,
    staging: &'a Path,
}

/// Revisa las tareas pedidas: no vacías, sin repetir, con nombre válido y con oráculo en ROOT_HOME.
fn validar_tareas(home: &Path, tareas: &[String]) -> Result<(), ErrorOraculo> {
    if tareas.is_empty() {
        return Err(ErrorOraculo::Uso(
            "hace falta al menos una tarea en --tareas".into(),
        ));
    }
    let mut vistas = BTreeSet::new();
    for tarea in tareas {
        nombre_de_tarea_valido(tarea).map_err(ErrorOraculo::Uso)?;
        if !vistas.insert(tarea) {
            return Err(ErrorOraculo::Uso(format!(
                "la tarea {tarea} está repetida en --tareas"
            )));
        }
        if !home.join("oraculos").join(tarea).is_dir() {
            return Err(ErrorOraculo::Uso(format!(
                "la tarea {tarea} no existe en ROOT_HOME"
            )));
        }
    }
    Ok(())
}

/// Convierte el error de leer la config: un error de uso sigue siendo de uso.
fn error_de_corre(error: ErrorCorre) -> ErrorOraculo {
    match error {
        ErrorCorre::Uso(mensaje) => ErrorOraculo::Uso(mensaje),
        otro => ErrorOraculo::Infra(otro.to_string()),
    }
}

/// Carpetas de plugin que la config fija, sin repetir rutas. Cada una lleva su nombre relativo.
/// Un plugin que no existe es error de uso.
fn plugins_de(config: &ConfigCorrida) -> Result<BTreeMap<PathBuf, String>, ErrorOraculo> {
    let mut plugins: BTreeMap<PathBuf, String> = BTreeMap::new();
    for rol in config.claude.rol.keys() {
        let Some(origen) = config.claude.plugin_de(*rol) else {
            continue;
        };
        if plugins.contains_key(origen) {
            continue;
        }
        if !origen.is_dir() {
            return Err(ErrorOraculo::Uso(format!(
                "el plugin {} no existe",
                origen.display()
            )));
        }
        let nombre = origen
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "plugin".into());
        let relativa = format!("plugins/{}-{nombre}", plugins.len());
        plugins.insert(origen.to_path_buf(), relativa);
    }
    Ok(plugins)
}

/// Saca la versión de `node --version` sin la `v` inicial: `v22.11.0` da `22.11.0`.
/// Si la salida está vacía o no tiene la forma `vN.N.N`, da Infra.
fn version_de_node(salida: &str) -> Result<String, ErrorOraculo> {
    let limpia = salida.trim();
    if limpia.is_empty() {
        return Err(ErrorOraculo::Infra("salida de node vacía".into()));
    }
    let numero = limpia.strip_prefix('v').unwrap_or("");
    let partes: Vec<&str> = numero.split('.').collect();
    let valida = partes.len() == 3
        && partes
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    if !valida {
        return Err(ErrorOraculo::Infra(format!(
            "salida de node no reconocida: {limpia}"
        )));
    }
    Ok(numero.to_string())
}

/// Llena la carpeta de trabajo, la revisa, escribe el manifiesto y empaqueta con `tar`.
fn armar(
    a: &Armado,
    imagen: &dyn ImagenBuilder,
    oraculo: &dyn Imagen,
) -> Result<(Resumen, ParidadCorre), ErrorOraculo> {
    let staging = a.staging;
    let claude = imagen.version_claude()?;
    let version_claude = claude
        .split_whitespace()
        .next()
        .ok_or_else(|| ErrorOraculo::Infra(format!("salida de claude vacía: {claude}")))?;
    let salida_rustc = imagen.version_rustc()?;
    let version_rust = version_de_rustc(&salida_rustc).ok_or_else(|| {
        ErrorOraculo::Infra(format!(
            "salida de rustc no reconocida: {}",
            salida_rustc.trim()
        ))
    })?;
    let version_node = version_de_node(&imagen.version_node()?)?;

    escribir(&staging.join(BINARIO), a.bytes)?;
    fijar_ejecutable(&staging.join(BINARIO))?;
    let binario_sha256 = sha256_hex(a.bytes);
    let imagen_id =
        armar_oraculo_runtime(staging, &a.pedido.rustup_sha256, oraculo, IMAGEN_ORACULO)?;
    escribir(
        &staging.join(VERSIONES),
        format!(
            "CLAUDE_VERSION={version_claude}\nRUST_VERSION={version_rust}\nNODE_VERSION={version_node}\n"
        )
        .as_bytes(),
    )?;

    copiar_arbol(
        &a.raiz_root.join("tools/colab"),
        &staging.join("tools/colab"),
    )?;
    copiar_archivo(&a.raiz_root.join("GOAL.md"), &staging.join("GOAL.md"))?;
    copiar_archivo(&a.raiz_root.join("GOAL.hash"), &staging.join("GOAL.hash"))?;

    let raiz_home = staging.join(RAIZ_HOME);
    let configs = raiz_home.join("configs");
    fs::create_dir_all(&configs)
        .map_err(|e| ErrorOraculo::Infra(format!("crear {}: {e}", configs.display())))?;
    copiar_archivo(
        &ruta_de(a.home, &a.pedido.config),
        &configs.join(format!("{}.toml", a.pedido.config)),
    )?;
    copiar_si_existe(&a.home.join("root.toml"), &raiz_home.join("root.toml"))?;
    copiar_si_existe(
        &a.home.join("calibracion.json"),
        &raiz_home.join("calibracion.json"),
    )?;
    let calibracion = a.home.join("calibracion");
    if calibracion.is_dir() {
        copiar_arbol(&calibracion, &raiz_home.join("calibracion"))?;
    }
    copiar_si_existe(&ruta_eventos_en(a.home), &raiz_home.join("eventos.jsonl"))?;
    copiar_oraculos(a.home, &raiz_home.join("oraculos"), &a.pedido.tareas)?;
    for (origen, relativa) in a.plugins {
        copiar_arbol(origen, &staging.join(relativa))?;
    }

    // Antes del manifiesto y del tar: nada con secretos sale del paquete.
    revisar_paquete(staging)?;
    // Antes del tar: la calibración del paquete tiene que ser la de la laptop.
    let paridad = comparar_calibracion(a.home, &raiz_home, &a.pedido.tareas)?;

    let archivos = archivos_de(staging)?;
    // Cuenta también `manifiesto.json`, que todavía no existe.
    let contados = archivos.len() + 1;
    let manifiesto = ManifiestoCorre {
        v: 1,
        tipo: "corre".into(),
        pasada: a.pedido.pasada,
        commit_root: a.commit.into(),
        config: a.pedido.config.clone(),
        binario_sha256,
        imagen_id,
        tareas: a.pedido.tareas.clone(),
        plugins: a
            .plugins
            .iter()
            .map(|(origen, relativa)| (origen.display().to_string(), relativa.clone()))
            .collect(),
        archivos,
    };
    let json = serde_json::to_string_pretty(&manifiesto)
        .map_err(|e| ErrorOraculo::Infra(format!("serializar el manifiesto: {e}")))?;
    escribir(&staging.join(MANIFIESTO), format!("{json}\n").as_bytes())?;

    // `tar` recibe la salida absoluta: con `-C`, una ruta relativa se resolvería mal.
    let salida = std::path::absolute(&a.pedido.salida)
        .map_err(|e| ErrorOraculo::Infra(format!("ruta de salida: {e}")))?;
    let estado = Command::new("tar")
        .arg("-czf")
        .arg(&salida)
        .arg("-C")
        .arg(staging)
        .arg(".")
        .output()
        .map_err(|e| ErrorOraculo::Infra(format!("correr tar: {e}")))?;
    if !estado.status.success() {
        return Err(ErrorOraculo::Infra(format!(
            "tar falló: {}",
            String::from_utf8_lossy(&estado.stderr).trim()
        )));
    }
    let tar = fs::read(&salida)
        .map_err(|e| ErrorOraculo::Infra(format!("leer {}: {e}", salida.display())))?;
    let resumen = Resumen {
        salida,
        archivos: contados,
        trabajos: a.pedido.tareas.len(),
        sha256: sha256_hex(&tar),
    };
    Ok((resumen, paridad))
}

/// Copia `oraculos/` de la home. Cada carpeta de tarea (en orden alfabético) entra entera si
/// es pedida; si no, entra solo su `tarea.toml`, y si no lo tiene, no entra nada de ella.
/// Los archivos sueltos de `oraculos/` se ignoran. Un `tarea.toml` que sea enlace simbólico
/// falla con `Uso`, igual que en `copiar_arbol`.
fn copiar_oraculos(home: &Path, destino: &Path, pedidas: &[String]) -> Result<(), ErrorOraculo> {
    let oraculos = home.join("oraculos");
    if !oraculos.is_dir() {
        return Ok(());
    }
    let error = |e: io::Error| ErrorOraculo::Infra(format!("leer {}: {e}", oraculos.display()));
    let mut tareas = Vec::new();
    for entrada in fs::read_dir(&oraculos).map_err(error)? {
        let entrada = entrada.map_err(error)?;
        if entrada.file_type().map_err(error)?.is_dir() {
            tareas.push(entrada.file_name().to_string_lossy().into_owned());
        }
    }
    tareas.sort();
    for tarea in &tareas {
        let origen = oraculos.join(tarea);
        let destino_tarea = destino.join(tarea);
        if pedidas.contains(tarea) {
            copiar_arbol(&origen, &destino_tarea)?;
            continue;
        }
        let toml = origen.join("tarea.toml");
        let es_enlace = fs::symlink_metadata(&toml).is_ok_and(|m| m.file_type().is_symlink());
        if es_enlace {
            return Err(ErrorOraculo::Uso(format!(
                "{} es un enlace simbólico; no se empaqueta, quítalo",
                toml.display()
            )));
        }
        if toml.is_file() {
            fs::create_dir_all(&destino_tarea).map_err(|e| {
                ErrorOraculo::Infra(format!("crear {}: {e}", destino_tarea.display()))
            })?;
            copiar_archivo(&toml, &destino_tarea.join("tarea.toml"))?;
        }
    }
    Ok(())
}

/// Revisión final del paquete armado. Falla con `Uso` que nombra la ruta, nunca el valor.
/// Frena `.env*`, `.credentials.json` y texto con forma de clave `sk-`. Salta `r00t`.
fn revisar_paquete(raiz: &Path) -> Result<(), ErrorOraculo> {
    let mut rutas = Vec::new();
    archivos_relativos(raiz, raiz, &mut rutas)?;
    for relativa in rutas {
        if relativa == BINARIO {
            continue;
        }
        let nombre = relativa.rsplit('/').next().unwrap_or(&relativa);
        if nombre.starts_with(".env") || nombre == ".credentials.json" {
            return Err(ErrorOraculo::Uso(format!(
                "{relativa} parece un secreto (.env o .credentials.json); quítalo antes de empaquetar"
            )));
        }
        let bytes = fs::read(raiz.join(&relativa))
            .map_err(|e| ErrorOraculo::Infra(format!("leer {relativa}: {e}")))?;
        // Los archivos que no son UTF-8 no son texto con claves: se saltan.
        match std::str::from_utf8(&bytes) {
            Ok(texto) if tiene_forma_de_clave(texto) => {
                return Err(ErrorOraculo::Uso(format!(
                    "{relativa} parece traer una clave sk-; quítala antes de empaquetar"
                )));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Dice si el texto trae `sk-` precedido de un no alfanumérico (o al inicio) y seguido de
/// al menos 16 caracteres de `[A-Za-z0-9_-]`.
fn tiene_forma_de_clave(texto: &str) -> bool {
    let bytes = texto.as_bytes();
    (0..bytes.len().saturating_sub(2)).any(|i| {
        bytes[i..].starts_with(b"sk-")
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && bytes[i + 3..]
                .iter()
                .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_' || **b == b'-')
                .count()
                >= 16
    })
}

/// Commit de `HEAD` en el repo de Root. Falla si git no responde.
fn commit_de(raiz: &Path) -> Result<String, ErrorOraculo> {
    let salida = Command::new("git")
        .arg("-C")
        .arg(raiz)
        .args(["rev-parse", "HEAD"])
        .output()
        .map_err(|e| ErrorOraculo::Infra(format!("correr git: {e}")))?;
    if !salida.status.success() {
        return Err(ErrorOraculo::Infra(format!(
            "git rev-parse HEAD falló en {}",
            raiz.display()
        )));
    }
    Ok(String::from_utf8_lossy(&salida.stdout).trim().to_string())
}

/// Copia `origen` a `destino` en cualquier nivel. Omite los nombres de `EXCLUIDOS`.
/// Un enlace simbólico falla con `Uso` que nombra su ruta.
fn copiar_arbol(origen: &Path, destino: &Path) -> Result<(), ErrorOraculo> {
    let error = |e: io::Error| ErrorOraculo::Infra(format!("copiar {}: {e}", origen.display()));
    fs::create_dir_all(destino)
        .map_err(|e| ErrorOraculo::Infra(format!("crear {}: {e}", destino.display())))?;
    for entrada in fs::read_dir(origen).map_err(error)? {
        let entrada = entrada.map_err(error)?;
        let nombre_os = entrada.file_name();
        let nombre = nombre_os.to_string_lossy();
        if EXCLUIDOS.iter().any(|(excluido, _)| *excluido == &*nombre) {
            continue;
        }
        let ruta = entrada.path();
        let tipo = entrada.file_type().map_err(error)?;
        if tipo.is_symlink() {
            return Err(ErrorOraculo::Uso(format!(
                "{} es un enlace simbólico; no se empaqueta, quítalo",
                ruta.display()
            )));
        }
        let destino_entrada = destino.join(&*nombre);
        if tipo.is_dir() {
            copiar_arbol(&ruta, &destino_entrada)?;
        } else if tipo.is_file() {
            fs::copy(&ruta, &destino_entrada)
                .map_err(|e| ErrorOraculo::Infra(format!("copiar {}: {e}", ruta.display())))?;
        }
    }
    Ok(())
}

/// Copia un archivo. Si no existe, falla con `Infra`.
fn copiar_archivo(origen: &Path, destino: &Path) -> Result<(), ErrorOraculo> {
    fs::copy(origen, destino)
        .map(|_| ())
        .map_err(|e| ErrorOraculo::Infra(format!("copiar {}: {e}", origen.display())))
}

/// Copia un archivo si existe. Si no existe, no hace nada.
fn copiar_si_existe(origen: &Path, destino: &Path) -> Result<(), ErrorOraculo> {
    if !origen.is_file() {
        return Ok(());
    }
    copiar_archivo(origen, destino)
}

/// Escribe `bytes` en `ruta`.
fn escribir(ruta: &Path, bytes: &[u8]) -> Result<(), ErrorOraculo> {
    fs::write(ruta, bytes)
        .map_err(|e| ErrorOraculo::Infra(format!("escribir {}: {e}", ruta.display())))
}

/// Pone permisos 0755 al archivo.
fn fijar_ejecutable(ruta: &Path) -> Result<(), ErrorOraculo> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(ruta, fs::Permissions::from_mode(0o755))
        .map_err(|e| ErrorOraculo::Infra(format!("permisos de {}: {e}", ruta.display())))
}

/// Rutas relativas de los archivos bajo `dir`, con `/` como separador.
fn archivos_relativos(
    raiz: &Path,
    dir: &Path,
    salida: &mut Vec<String>,
) -> Result<(), ErrorOraculo> {
    let error = |e: io::Error| ErrorOraculo::Infra(format!("leer {}: {e}", dir.display()));
    for entrada in fs::read_dir(dir).map_err(error)? {
        let ruta = entrada.map_err(error)?.path();
        if ruta.is_dir() {
            archivos_relativos(raiz, &ruta, salida)?;
        } else if ruta.is_file() {
            let relativa = ruta
                .strip_prefix(raiz)
                .map_err(|e| ErrorOraculo::Infra(format!("ruta del paquete: {e}")))?;
            let clave = relativa
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            salida.push(clave);
        }
    }
    Ok(())
}

/// SHA-256 de cada archivo bajo `raiz`, con la ruta relativa como clave.
fn archivos_de(raiz: &Path) -> Result<BTreeMap<String, String>, ErrorOraculo> {
    let mut rutas = Vec::new();
    archivos_relativos(raiz, raiz, &mut rutas)?;
    rutas
        .into_iter()
        .map(|relativa| {
            let bytes = fs::read(raiz.join(&relativa))
                .map_err(|e| ErrorOraculo::Infra(format!("leer {relativa}: {e}")))?;
            Ok((relativa, sha256_hex(&bytes)))
        })
        .collect()
}

/// Pedido de `colab importar --corre`, tal como llega de la línea de comandos.
#[derive(Debug, Clone)]
pub struct PedidoImportarCorre {
    /// Vuelta de una tarea: `vuelta-<tarea>.tar.gz`.
    pub vuelta: PathBuf,
    /// SHA-256 en hexadecimal de la vuelta, tal como lo dio quien la trajo.
    pub sha: String,
    /// Paquete de ida de `colab empaquetar --corre`. De ahí salen la pasada y el commit.
    pub ida: PathBuf,
    /// Repo de Root: de ahí sale el commit de la laptop. Por defecto, el directorio actual.
    pub raiz_root: Option<PathBuf>,
}

/// Clase de una corrida de la vuelta. `Completa` tiene fila, sin plazo vencido y sin cupo agotado,
/// y entra a `runs.jsonl`. Su veredicto puede ser `Verde`, `Rojo` o `SinVeredicto`: `SinVeredicto`
/// es una respuesta de Root (una abstención que hay que medir), no un corte.
/// `Cortada` no trae fila, venció el plazo o tuvo cupo agotado: solo suma su gasto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClaseCorrida {
    Completa,
    Cortada,
}

/// Lo que devuelve `colab importar --corre`. No trae nombres de tests ni nada de `oculto/`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResumenImportarCorre {
    pub tarea: String,
    pub pasada: u32,
    /// Si la vuelta entró.
    pub entro: bool,
    /// Por qué no entró. `None` si entró.
    pub motivo: Option<String>,
    pub clase: ClaseCorrida,
    /// Estado de la fila: `verde`, `rojo` o `sin_veredicto`. `None` si la vuelta no trae fila.
    pub veredicto: Option<String>,
    /// Pasan y total del contrato.
    pub contrato: Option<(u32, u32)>,
    /// Pasan y total del oculto.
    pub oculto: Option<(u32, u32)>,
    pub minutos: Option<f64>,
    /// Gasto de API de la vuelta: suma de `cost_usd` de sus llamadas con `via == Api`, en
    /// completa y cortada. No suma reservas y no usa `usd_api` de la fila.
    pub gasto_usd: f64,
    /// Cuántos registros del oráculo (`oculto/registros/*.stderr`) se guardaron en
    /// `corridas-colab/<id>/registros/`. Cero si la vuelta no entró, no trae fila o no trae registros.
    /// No dice nada del contenido.
    pub registros_guardados: usize,
    /// Si el diff del builder (`oculto/repo.diff`) se guardó en `corridas-colab/<id>/repo.diff`.
    /// Falso si la vuelta no entró, no trae fila o no trae el diff. No dice nada del contenido.
    pub diff_guardado: bool,
}

/// Archivo de registro en ROOT_HOME: qué vueltas entraron, por pasada y tarea.
const REGISTRO_CORRE: &str = "colab-corre.json";
/// Prefijo del motivo de un `Gate` de cupo agotado. Lo escribe `corre::corrida`.
const MOTIVO_CUPO: &str = "cupo agotado antes del rol";
/// Origen que se marca en los eventos importados desde la vuelta.
const ORIGEN_COLAB: &str = "colab";

/// Una entrada del registro: la vuelta por su SHA, su clase y el id de su fila (`""` sin fila).
/// `anulacion` solo existe si alguien anuló la corrida con `colab importar --anular`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct EntradaRegistro {
    sha: String,
    clase: ClaseCorrida,
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    anulacion: Option<Anulacion>,
}

/// Quién anuló una corrida completa: la hora (epoch s) y el motivo que dio el humano.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Anulacion {
    pub ts: f64,
    pub motivo: String,
}

/// Lo que devuelve `colab importar --corre --anular`. No borra nada: la fila y los eventos siguen.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResumenAnularCorre {
    pub tarea: String,
    pub pasada: u32,
    /// Id de la fila de la corrida anulada.
    pub id: String,
    pub motivo: String,
}

/// Marca como anulada la corrida completa de `tarea` en `pasada`. Sin motivo o sin corrida completa no anulable, es `Uso`.
pub fn anular_corre(
    home: &Path,
    tarea: &str,
    pasada: u32,
    motivo: &str,
) -> Result<ResumenAnularCorre, ErrorOraculo> {
    let motivo = motivo.trim();
    if motivo.is_empty() {
        return Err(ErrorOraculo::Uso("anular exige --motivo con texto".into()));
    }
    let mut registro = leer_registro(&home.join(REGISTRO_CORRE))?;
    let completa = registro
        .pasadas
        .get_mut(&pasada.to_string())
        .and_then(|tareas| tareas.get_mut(tarea))
        .and_then(|entradas| {
            entradas
                .iter_mut()
                .find(|e| e.clase == ClaseCorrida::Completa && e.anulacion.is_none())
        });
    let Some(entrada) = completa else {
        return Err(ErrorOraculo::Uso(format!(
            "no hay corrida completa de {tarea} en la pasada {pasada} para anular"
        )));
    };
    let (ts, _) = crate::observe::ahora();
    entrada.anulacion = Some(Anulacion {
        ts,
        motivo: motivo.to_string(),
    });
    let resumen = ResumenAnularCorre {
        tarea: tarea.to_string(),
        pasada,
        id: entrada.id.clone(),
        motivo: motivo.to_string(),
    };
    escribir_registro(home, &registro)?;
    Ok(resumen)
}

/// Punto de entrada de `colab importar --corre --anular`. Usa el ROOT_HOME real.
pub fn anular_corre_cli(
    tarea: &str,
    pasada: u32,
    motivo: &str,
) -> Result<ResumenAnularCorre, ErrorOraculo> {
    anular_corre(&root_home(), tarea, pasada, motivo)
}

/// Registro de `colab-corre.json`: `pasada` -> tarea -> entradas.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Registro {
    #[serde(default)]
    pasadas: BTreeMap<String, BTreeMap<String, Vec<EntradaRegistro>>>,
}

/// Punto de entrada de `colab importar --corre`. Toma el commit de la laptop de `raiz_root` y el ROOT_HOME real.
pub fn importar_corre_cli(
    pedido: PedidoImportarCorre,
) -> Result<ResumenImportarCorre, ErrorOraculo> {
    let raiz_root = match &pedido.raiz_root {
        Some(raiz) => raiz.clone(),
        None => std::env::current_dir()
            .map_err(|e| ErrorOraculo::Infra(format!("directorio actual: {e}")))?,
    };
    let commit = commit_de(&raiz_root)?;
    importar_corre(&root_home(), &pedido, &commit)
}

/// Importa una vuelta de `corre` en `home`. Revisa todo antes de escribir. `commit_laptop` llega como argumento.
/// Una vuelta que no entra no escribe nada en `home`; el resumen dice por qué.
pub fn importar_corre(
    home: &Path,
    pedido: &PedidoImportarCorre,
    commit_laptop: &str,
) -> Result<ResumenImportarCorre, ErrorOraculo> {
    if !es_sha256_hex(&pedido.sha) {
        return Err(ErrorOraculo::Uso(format!(
            "--sha quiere 64 caracteres hexadecimales, llegó {}",
            pedido.sha
        )));
    }
    verificar_sha_de_la_vuelta(&pedido.sha, &pedido.vuelta)?;

    // Las carpetas de trabajo viven en ROOT_HOME/tmp y se borran al salir, también ante error.
    let tmp = home.join(CARPETA_TMP);
    fs::create_dir_all(&tmp)
        .map_err(|e| ErrorOraculo::Infra(format!("crear {}: {e}", tmp.display())))?;
    let id = std::process::id();
    let ida_dir = tmp.join(format!("colab-importar-corre-{id}"));
    let vuelta_dir = tmp.join(format!("colab-importar-corre-{id}-vuelta"));
    for dir in [&ida_dir, &vuelta_dir] {
        borrado::borrar_dir_dentro(&tmp, dir)
            .map_err(|e| ErrorOraculo::Infra(format!("limpiar {}: {e}", dir.display())))?;
        fs::create_dir_all(dir)
            .map_err(|e| ErrorOraculo::Infra(format!("crear {}: {e}", dir.display())))?;
    }
    let resultado = importar_corre_desde(home, pedido, &ida_dir, &vuelta_dir, commit_laptop);
    let limpieza_ida = borrado::borrar_dir_dentro(&tmp, &ida_dir);
    let limpieza_vuelta = borrado::borrar_dir_dentro(&tmp, &vuelta_dir);
    let resumen = resultado?;
    limpieza_ida
        .and(limpieza_vuelta)
        .map_err(|e| ErrorOraculo::Infra(format!("borrar la carpeta de trabajo: {e}")))?;
    Ok(resumen)
}

/// Cuerpo de `importar_corre`: extrae ida y vuelta, decide y escribe. Las carpetas de trabajo ya existen y están vacías.
fn importar_corre_desde(
    home: &Path,
    pedido: &PedidoImportarCorre,
    ida_dir: &Path,
    vuelta_dir: &Path,
    commit_laptop: &str,
) -> Result<ResumenImportarCorre, ErrorOraculo> {
    extraer_seguro(&pedido.ida, ida_dir)?;
    let manifiesto = leer_manifiesto_de_ida(ida_dir)?;

    extraer_seguro(&pedido.vuelta, vuelta_dir)?;
    let meta: VueltaMeta = leer_json_de_vuelta(&vuelta_dir.join(VUELTA_META))?;
    if !manifiesto.tareas.contains(&meta.tarea) {
        return Err(ErrorOraculo::Uso(format!(
            "la tarea {} no está en el paquete de ida: {}",
            meta.tarea,
            manifiesto.tareas.join(", ")
        )));
    }
    if manifiesto.commit_root != commit_laptop {
        return Err(ErrorOraculo::Uso(format!(
            "el commit del paquete es {}; la laptop está en {}",
            manifiesto.commit_root, commit_laptop
        )));
    }

    let filas: Vec<Fila> = lineas_de_vuelta(&vuelta_dir.join(VUELTA_RUNS))?;
    let de_la_tarea: Vec<&Fila> = filas.iter().filter(|f| f.tarea == meta.tarea).collect();
    if de_la_tarea.len() > 1 {
        return Err(ErrorOraculo::Uso(format!(
            "la vuelta trae {} filas de {}; se espera una",
            de_la_tarea.len(),
            meta.tarea
        )));
    }
    let fila = de_la_tarea.first().map(|f| (*f).clone());
    let eventos: Vec<Evento> = lineas_de_vuelta(&vuelta_dir.join(VUELTA_EVENTOS))?;

    // Completa: trae fila, sin plazo vencido y sin cupo agotado. El veredicto no cuenta.
    let completa = fila.is_some() && meta.cortada.is_none() && !cupo_agotado(&eventos);
    let clase = if completa {
        ClaseCorrida::Completa
    } else {
        ClaseCorrida::Cortada
    };
    // Gasto impreso: llamadas de API de los eventos de la vuelta, sin reservas ni `usd_api`.
    let gasto_usd = eventos
        .iter()
        .filter(|ev| ev.tipo == TipoEvento::Llamada && ev.via == Some(Via::Api))
        .fold(0.0, |total, ev| total + ev.cost_usd);
    let mut resumen = ResumenImportarCorre {
        tarea: meta.tarea.clone(),
        pasada: manifiesto.pasada,
        entro: false,
        motivo: None,
        clase,
        veredicto: fila
            .as_ref()
            .map(|f| etiqueta_estado(f.veredicto.estado).to_string()),
        contrato: fila
            .as_ref()
            .map(|f| (f.veredicto.contrato.pasa, f.veredicto.contrato.total)),
        oculto: fila
            .as_ref()
            .map(|f| (f.veredicto.oculto.pasa, f.veredicto.oculto.total)),
        minutos: fila.as_ref().map(|f| f.resumen.minutos),
        gasto_usd,
        registros_guardados: 0,
        diff_guardado: false,
    };

    let sha = pedido.sha.to_ascii_lowercase();
    let mut registro = leer_registro(&home.join(REGISTRO_CORRE))?;
    let previas: Vec<EntradaRegistro> = registro
        .pasadas
        .get(&manifiesto.pasada.to_string())
        .and_then(|tareas| tareas.get(&meta.tarea))
        .cloned()
        .unwrap_or_default();
    if previas.iter().any(|e| e.sha == sha) {
        resumen.motivo = Some("ya estaba".into());
        return Ok(resumen);
    }
    // Una completa anulada no cuenta: otra vuelta completa de la misma tarea y pasada puede entrar.
    if clase == ClaseCorrida::Completa
        && previas
            .iter()
            .any(|e| e.clase == ClaseCorrida::Completa && e.anulacion.is_none())
    {
        resumen.motivo = Some("ya hay una corrida completa".into());
        return Ok(resumen);
    }

    // Revisado todo: a partir de aquí se escribe. Un transcript distinto ya en la laptop frena aquí.
    let id = fila.as_ref().map(|f| f.id.clone()).unwrap_or_default();
    if clase == ClaseCorrida::Completa {
        if !id_de_carpeta_valido(&id) {
            return Err(ErrorOraculo::Uso(format!(
                "el id de la fila no sirve como nombre de carpeta: {id}"
            )));
        }
        let origen = vuelta_dir.join(CARPETA_TRANSCRIPTS).join(&id);
        if origen.is_dir() {
            transcripts_ya_copiados(&origen, &home.join(CARPETA_TRANSCRIPTS).join(&id), &id)?;
        }
    }
    let a_importar: Vec<Evento> = eventos
        .into_iter()
        .filter(|ev| clase == ClaseCorrida::Completa || es_gasto(ev.tipo))
        .map(|mut ev| {
            ev.extra
                .insert("origen".into(), Value::String(ORIGEN_COLAB.into()));
            ev
        })
        .collect();
    // Orden: transcripts, eventos, fila, registro. Un fallo en medio se reintenta sin duplicar nada.
    if let (ClaseCorrida::Completa, Some(fila)) = (clase, &fila) {
        copiar_transcripts(vuelta_dir, home, &id)?;
        agregar_eventos(home, &a_importar)?;
        agregar_fila_si_falta(home, fila)?;
    } else {
        agregar_eventos(home, &a_importar)?;
    }
    // Lo privado de la vuelta, solo con fila. Va antes del registro: si falla, el reintento lo vuelve a copiar.
    if fila.is_some() && id_de_carpeta_valido(&id) {
        let (registros, diff) = guardar_oculto_de_la_vuelta(vuelta_dir, home, &id)?;
        resumen.registros_guardados = registros;
        resumen.diff_guardado = diff;
    }
    registro
        .pasadas
        .entry(manifiesto.pasada.to_string())
        .or_default()
        .entry(meta.tarea.clone())
        .or_default()
        .push(EntradaRegistro {
            sha,
            clase,
            id,
            anulacion: None,
        });
    escribir_registro(home, &registro)?;
    resumen.entro = true;
    Ok(resumen)
}

/// Nombre del `vuelta.json` dentro de la vuelta.
const VUELTA_META: &str = "vuelta.json";
/// Filas nuevas de la vuelta.
const VUELTA_RUNS: &str = "runs.jsonl";
/// Eventos nuevos de la vuelta.
const VUELTA_EVENTOS: &str = "eventos.jsonl";
/// Carpeta de transcripts dentro de la vuelta y dentro de ROOT_HOME.
const CARPETA_TRANSCRIPTS: &str = "transcripts";
/// Carpeta de lo privado de la vuelta: registros del oráculo y diff del builder.
const CARPETA_OCULTO: &str = "oculto";
/// Carpeta dentro de ROOT_HOME con lo privado de cada corrida: `<id>/registros/` y `<id>/repo.diff`.
const CARPETA_CORRIDAS_COLAB: &str = "corridas-colab";

/// Lo que la importación lee de `vuelta.json`. Lo demás del archivo no hace falta.
#[derive(Debug, Clone, Deserialize)]
struct VueltaMeta {
    tarea: String,
    /// Motivo del corte: `plazo`, o `null` si la corrida terminó.
    cortada: Option<String>,
}

/// Revisa el SHA-256 de la vuelta contra `--sha`. Sin coincidencia, la vuelta no se abre.
fn verificar_sha_de_la_vuelta(esperado: &str, vuelta: &Path) -> Result<(), ErrorOraculo> {
    if !vuelta.is_file() {
        return Err(ErrorOraculo::Uso(format!(
            "no existe la vuelta {}",
            vuelta.display()
        )));
    }
    let bytes = fs::read(vuelta)
        .map_err(|e| ErrorOraculo::Infra(format!("leer {}: {e}", vuelta.display())))?;
    let real = sha256_hex(&bytes);
    if real == esperado.to_ascii_lowercase() {
        return Ok(());
    }
    Err(ErrorOraculo::Infra(format!(
        "el SHA-256 de la vuelta es {real}, --sha dio {esperado}; no se importó nada"
    )))
}

/// Extrae un tar.gz en `dir` con el `tar` del sistema. Antes revisa la lista: rechaza enlaces
/// y rutas absolutas o con `..`. El error nombra la entrada, nunca su contenido.
fn extraer_seguro(archivo: &Path, dir: &Path) -> Result<(), ErrorOraculo> {
    if !archivo.is_file() {
        return Err(ErrorOraculo::Uso(format!(
            "no existe el paquete {}",
            archivo.display()
        )));
    }
    let absoluto = std::path::absolute(archivo)
        .map_err(|e| ErrorOraculo::Infra(format!("ruta del paquete: {e}")))?;
    let nombres = tar_listado(&absoluto, &["-tzf"])?;
    for nombre in &nombres {
        if nombre.starts_with('/') || nombre.split('/').any(|c| c == "..") {
            return Err(ErrorOraculo::Uso(format!(
                "el paquete trae una ruta no permitida: {nombre}"
            )));
        }
    }
    // `-tvzf` da el tipo de cada entrada en el mismo orden que `-tzf`: `l` enlace, `h` enlace duro.
    let detalle = tar_listado(&absoluto, &["-tvzf"])?;
    for (nombre, linea) in nombres.iter().zip(&detalle) {
        if linea.starts_with('l') || linea.starts_with('h') {
            return Err(ErrorOraculo::Uso(format!(
                "el paquete trae un enlace: {nombre}; no se importa"
            )));
        }
    }
    let salida = Command::new("tar")
        .arg("-xzf")
        .arg(&absoluto)
        .arg("-C")
        .arg(dir)
        .output()
        .map_err(|e| ErrorOraculo::Infra(format!("correr tar: {e}")))?;
    if !salida.status.success() {
        return Err(ErrorOraculo::Uso(format!(
            "no se pudo leer el paquete: {}",
            String::from_utf8_lossy(&salida.stderr).trim()
        )));
    }
    Ok(())
}

/// Líneas de `tar` con `modo` sobre `archivo`, sin líneas vacías.
fn tar_listado(archivo: &Path, modo: &[&str]) -> Result<Vec<String>, ErrorOraculo> {
    let salida = Command::new("tar")
        .args(modo)
        .arg(archivo)
        .output()
        .map_err(|e| ErrorOraculo::Infra(format!("correr tar: {e}")))?;
    if !salida.status.success() {
        return Err(ErrorOraculo::Uso(format!(
            "no se pudo leer el paquete: {}",
            String::from_utf8_lossy(&salida.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&salida.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_string)
        .collect())
}

/// Lee `manifiesto.json` de la ida. Debe ser un manifiesto de `corre`.
fn leer_manifiesto_de_ida(ida_dir: &Path) -> Result<ManifiestoCorre, ErrorOraculo> {
    let ruta = ida_dir.join(MANIFIESTO);
    let texto = fs::read_to_string(&ruta)
        .map_err(|_| ErrorOraculo::Uso("falta manifiesto.json en el paquete de ida".into()))?;
    let valor: Value = serde_json::from_str(&texto)
        .map_err(|e| ErrorOraculo::Uso(format!("manifiesto.json ilegible: {e}")))?;
    if valor.get("tipo").and_then(Value::as_str) != Some("corre") {
        return Err(ErrorOraculo::Uso(
            "el paquete de ida no es de corre (tipo distinto de \"corre\")".into(),
        ));
    }
    serde_json::from_value(valor)
        .map_err(|e| ErrorOraculo::Uso(format!("manifiesto.json ilegible: {e}")))
}

/// Lee un JSON de la vuelta. Un archivo que falta o no parsea es error de uso.
fn leer_json_de_vuelta<T: serde::de::DeserializeOwned>(ruta: &Path) -> Result<T, ErrorOraculo> {
    let nombre = ruta
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let texto = fs::read_to_string(ruta)
        .map_err(|_| ErrorOraculo::Uso(format!("falta {nombre} en la vuelta")))?;
    serde_json::from_str(&texto).map_err(|e| ErrorOraculo::Uso(format!("{nombre} ilegible: {e}")))
}

/// Lee un `.jsonl` de la vuelta. Sin archivo, lista vacía. Una línea que no parsea es error de uso.
fn lineas_de_vuelta<T: serde::de::DeserializeOwned>(ruta: &Path) -> Result<Vec<T>, ErrorOraculo> {
    let texto = match fs::read_to_string(ruta) {
        Ok(texto) => texto,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(ErrorOraculo::Infra(format!("leer {}: {e}", ruta.display()))),
    };
    let nombre = ruta
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    texto
        .lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(indice, linea)| {
            serde_json::from_str(linea)
                .map_err(|_| ErrorOraculo::Uso(format!("{nombre} línea {} ilegible", indice + 1)))
        })
        .collect()
}

/// Dice si hay un `Gate` de cupo agotado antes de un rol. Lo escribe `corre::corrida` en `extra.motivo`.
fn cupo_agotado(eventos: &[Evento]) -> bool {
    eventos.iter().any(|ev| {
        ev.tipo == TipoEvento::Gate
            && ev
                .extra
                .get("motivo")
                .and_then(Value::as_str)
                .is_some_and(|motivo| motivo.starts_with(MOTIVO_CUPO))
    })
}

/// Dice si un tipo de evento es gasto de API de la vuelta: solo llamadas y reservas.
fn es_gasto(tipo: TipoEvento) -> bool {
    matches!(tipo, TipoEvento::Llamada | TipoEvento::Reserva)
}

/// Etiqueta de un estado de la fila, como se muestra en el resumen.
fn etiqueta_estado(estado: Estado) -> &'static str {
    match estado {
        Estado::Verde => "verde",
        Estado::Rojo => "rojo",
        Estado::SinVeredicto => "sin_veredicto",
    }
}

/// Dice si un id de fila sirve como nombre de carpeta: no vacío, sin separadores, sin NUL y sin `..`.
fn id_de_carpeta_valido(id: &str) -> bool {
    !id.is_empty() && !id.contains(['/', '\\', '\0']) && id != "." && id != ".."
}

/// Clave de un evento para no duplicarlo: corrida, `extra.reserva` (o ausente), `ts` y tipo.
type ClaveEvento = (String, Option<String>, u64, &'static str);

fn clave_de_evento(ev: &Evento) -> ClaveEvento {
    (
        ev.corrida.clone(),
        ev.extra.get("reserva").map(Value::to_string),
        ev.ts.to_bits(),
        etiqueta_tipo(ev.tipo),
    )
}

/// Nombre del tipo de evento, igual que en el JSON (serde `snake_case`).
fn etiqueta_tipo(tipo: TipoEvento) -> &'static str {
    match tipo {
        TipoEvento::Llamada => "llamada",
        TipoEvento::Sesion => "sesion",
        TipoEvento::Humano => "humano",
        TipoEvento::PlanAprobado => "plan_aprobado",
        TipoEvento::Gate => "gate",
        TipoEvento::OraculoLeido => "oraculo_leido",
        TipoEvento::Reserva => "reserva",
    }
}

/// Eventos de `nuevos` que `existentes` no tiene. Una clave repetida cuenta una vez.
fn pendientes_de(existentes: &[Evento], nuevos: &[Evento]) -> Vec<Evento> {
    let mut vistos: BTreeSet<ClaveEvento> = existentes.iter().map(clave_de_evento).collect();
    nuevos
        .iter()
        .filter(|ev| vistos.insert(clave_de_evento(ev)))
        .cloned()
        .collect()
}

/// Agrega a `eventos.jsonl` de `home` los eventos que faltan. Devuelve cuántos agregó.
/// Lee y escribe bajo el mismo lock, como `agregar_gasto`.
fn agregar_eventos(home: &Path, eventos: &[Evento]) -> Result<usize, ErrorOraculo> {
    let ruta = ruta_eventos_en(home);
    crate::observe::uso::con_eventos_bloqueados(
        &ruta,
        |existentes, log| -> Result<usize, crate::observe::ErrorObserve> {
            let pendientes = pendientes_de(existentes, eventos);
            for ev in &pendientes {
                let linea = serde_json::to_string(ev)?;
                log.agregar(&linea, crate::observe::jsonl::UMBRAL_POR_DEFECTO)?;
            }
            Ok(pendientes.len())
        },
    )
    .map_err(|e| ErrorOraculo::Infra(format!("escribir eventos en eventos.jsonl: {e}")))
}

/// Copia `transcripts/<id>` de la vuelta a `home/transcripts/<id>`. Sin carpeta en la vuelta, no hace nada.
/// Copia primero a `<id>.parcial` y renombra al final: una copia a medias nunca tiene el nombre final.
/// Si `<id>` ya está con el mismo contenido, no copia; si difiere, es error.
fn copiar_transcripts(vuelta_dir: &Path, home: &Path, id: &str) -> Result<(), ErrorOraculo> {
    let origen = vuelta_dir.join(CARPETA_TRANSCRIPTS).join(id);
    if !origen.is_dir() {
        return Ok(());
    }
    let padre = home.join(CARPETA_TRANSCRIPTS);
    fs::create_dir_all(&padre)
        .map_err(|e| ErrorOraculo::Infra(format!("crear {}: {e}", padre.display())))?;
    let destino = padre.join(id);
    if transcripts_ya_copiados(&origen, &destino, id)? {
        return Ok(());
    }
    let parcial = padre.join(format!("{id}.parcial"));
    borrado::borrar_dir_dentro(&padre, &parcial)
        .map_err(|e| ErrorOraculo::Infra(format!("limpiar {}: {e}", parcial.display())))?;
    let copia = copiar_carpeta(&origen, &parcial).and_then(|()| {
        fs::rename(&parcial, &destino)
            .map_err(|e| ErrorOraculo::Infra(format!("renombrar {}: {e}", parcial.display())))
    });
    if copia.is_err() {
        let _ = borrado::borrar_dir_dentro(&padre, &parcial);
    }
    copia
}

/// Dice si `destino` ya tiene los transcripts de `origen`: mismos archivos relativos y mismos bytes.
/// Sin nada en `destino`, da `false`. Si hay algo distinto, es error: no se importó nada.
fn transcripts_ya_copiados(origen: &Path, destino: &Path, id: &str) -> Result<bool, ErrorOraculo> {
    if fs::symlink_metadata(destino).is_err() {
        return Ok(false);
    }
    if destino.is_dir() && bytes_de_arbol(origen)? == bytes_de_arbol(destino)? {
        return Ok(true);
    }
    Err(ErrorOraculo::Infra(format!(
        "ya existe transcripts/{id} en la laptop; no se importó nada"
    )))
}

/// Contenido de cada archivo bajo `raiz`, con la ruta relativa como clave.
fn bytes_de_arbol(raiz: &Path) -> Result<BTreeMap<String, Vec<u8>>, ErrorOraculo> {
    let mut rutas = Vec::new();
    archivos_relativos(raiz, raiz, &mut rutas)?;
    rutas
        .into_iter()
        .map(|relativa| {
            let bytes = fs::read(raiz.join(&relativa))
                .map_err(|e| ErrorOraculo::Infra(format!("leer {relativa}: {e}")))?;
            Ok((relativa, bytes))
        })
        .collect()
}

/// Agrega la fila a `runs.jsonl` de `home`, salvo que su id ya esté. Un reintento no la escribe dos veces.
fn agregar_fila_si_falta(home: &Path, fila: &Fila) -> Result<(), ErrorOraculo> {
    let ruta = home.join("runs.jsonl");
    let filas = crate::track::filas_de(&ruta, &crate::track::Filtro::default())
        .map_err(|e| ErrorOraculo::Infra(format!("leer runs.jsonl: {e}")))?;
    if filas.iter().any(|f| f.id == fila.id) {
        return Ok(());
    }
    agregar_en(&ruta, fila).map_err(|e| ErrorOraculo::Infra(format!("escribir runs.jsonl: {e}")))
}

/// Copia el contenido de `origen` a `destino`, en cualquier nivel. Un enlace no se copia.
fn copiar_carpeta(origen: &Path, destino: &Path) -> Result<(), ErrorOraculo> {
    let error = |e: io::Error| ErrorOraculo::Infra(format!("copiar {}: {e}", origen.display()));
    fs::create_dir_all(destino)
        .map_err(|e| ErrorOraculo::Infra(format!("crear {}: {e}", destino.display())))?;
    for entrada in fs::read_dir(origen).map_err(error)? {
        let entrada = entrada.map_err(error)?;
        let ruta = entrada.path();
        let tipo = entrada.file_type().map_err(error)?;
        let destino_entrada = destino.join(entrada.file_name());
        if tipo.is_dir() {
            copiar_carpeta(&ruta, &destino_entrada)?;
        } else if tipo.is_file() {
            fs::copy(&ruta, &destino_entrada)
                .map_err(|e| ErrorOraculo::Infra(format!("copiar {}: {e}", ruta.display())))?;
        }
    }
    Ok(())
}

/// Guarda lo privado de la vuelta en `home/corridas-colab/<id>/`: `oculto/registros/*.stderr` en
/// `registros/` y `oculto/repo.diff`. Sin nada que guardar, no crea carpetas. Devuelve cuántos
/// registros copió y si copió el diff. Sobrescribe lo que ya esté. Nunca lee ni imprime el contenido.
fn guardar_oculto_de_la_vuelta(
    vuelta_dir: &Path,
    home: &Path,
    id: &str,
) -> Result<(usize, bool), ErrorOraculo> {
    let oculto = vuelta_dir.join(CARPETA_OCULTO);
    if !es_carpeta(&oculto) {
        return Ok((0, false));
    }
    let mut registros: Vec<(PathBuf, String)> = Vec::new();
    let carpeta_registros = oculto.join("registros");
    if es_carpeta(&carpeta_registros) {
        let entradas = fs::read_dir(&carpeta_registros).map_err(|e| {
            ErrorOraculo::Infra(format!("leer {}: {e}", carpeta_registros.display()))
        })?;
        for entrada in entradas {
            let entrada = entrada.map_err(|e| {
                ErrorOraculo::Infra(format!("leer {}: {e}", carpeta_registros.display()))
            })?;
            let nombre = entrada.file_name().to_string_lossy().into_owned();
            let es_archivo = entrada.file_type().map(|t| t.is_file()).unwrap_or(false);
            if es_archivo && nombre.ends_with(".stderr") {
                registros.push((entrada.path(), nombre));
            }
        }
    }
    registros.sort_by(|a, b| a.1.cmp(&b.1));
    let diff = oculto.join("repo.diff");
    let hay_diff = fs::symlink_metadata(&diff)
        .map(|m| m.file_type().is_file())
        .unwrap_or(false);
    if registros.is_empty() && !hay_diff {
        return Ok((0, false));
    }

    let padre = home.join(CARPETA_CORRIDAS_COLAB);
    let destino = padre.join(id);
    crear_carpeta_privada(&padre)?;
    crear_carpeta_privada(&destino)?;
    if !registros.is_empty() {
        let carpeta = destino.join("registros");
        crear_carpeta_privada(&carpeta)?;
        for (origen, nombre) in &registros {
            copiar_privado(origen, &carpeta.join(nombre))?;
        }
    }
    if hay_diff {
        copiar_privado(&diff, &destino.join("repo.diff"))?;
    }
    Ok((registros.len(), hay_diff))
}

/// Dice si `ruta` es una carpeta real. Un enlace no cuenta.
fn es_carpeta(ruta: &Path) -> bool {
    fs::symlink_metadata(ruta)
        .map(|m| m.file_type().is_dir())
        .unwrap_or(false)
}

/// Crea una carpeta con modo 0700 si falta, y deja el modo 0700 aunque ya existiera.
fn crear_carpeta_privada(ruta: &Path) -> Result<(), ErrorOraculo> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let error = |e: io::Error| ErrorOraculo::Infra(format!("crear {}: {e}", ruta.display()));
    if !es_carpeta(ruta) {
        fs::DirBuilder::new()
            .mode(0o700)
            .create(ruta)
            .map_err(error)?;
    }
    fs::set_permissions(ruta, fs::Permissions::from_mode(0o700)).map_err(error)
}

/// `O_NOFOLLOW` (std no lo expone y `libc` no es dependencia directa del proyecto).
#[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
const O_NOFOLLOW: i32 = 0o100000;
#[cfg(all(
    target_os = "linux",
    not(any(target_arch = "aarch64", target_arch = "arm"))
))]
const O_NOFOLLOW: i32 = 0o400000;
#[cfg(target_os = "macos")]
const O_NOFOLLOW: i32 = 0x0100;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
compile_error!("falta el valor de O_NOFOLLOW para este sistema");

/// Copia `origen` a `destino` con modo 0600. Sobrescribe si ya existe. Si `destino` es un enlace
/// simbólico, da error y no escribe donde apunta (`O_NOFOLLOW`). Los errores solo dan rutas.
fn copiar_privado(origen: &Path, destino: &Path) -> Result<(), ErrorOraculo> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let error = |e: io::Error| {
        ErrorOraculo::Infra(format!(
            "copiar {} a {}: {e}",
            origen.display(),
            destino.display()
        ))
    };
    let mut entrada = fs::File::open(origen).map_err(error)?;
    let mut salida = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .custom_flags(O_NOFOLLOW)
        .open(destino)
        .map_err(error)?;
    io::copy(&mut entrada, &mut salida).map_err(error)?;
    // Por el descriptor (fchmod), no por la ruta: tampoco sigue un enlace que aparezca después del open.
    salida
        .set_permissions(fs::Permissions::from_mode(0o600))
        .map_err(error)
}

/// Lee `colab-corre.json`. Sin archivo, el registro está vacío. Un archivo ilegible es error de infraestructura.
fn leer_registro(ruta: &Path) -> Result<Registro, ErrorOraculo> {
    match fs::read_to_string(ruta) {
        Ok(texto) => serde_json::from_str(&texto)
            .map_err(|e| ErrorOraculo::Infra(format!("{REGISTRO_CORRE} ilegible: {e}"))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Registro::default()),
        Err(e) => Err(ErrorOraculo::Infra(format!("leer {}: {e}", ruta.display()))),
    }
}

/// Escribe `colab-corre.json` de forma atómica: primero un temporal en el mismo directorio, luego rename.
fn escribir_registro(home: &Path, registro: &Registro) -> Result<(), ErrorOraculo> {
    let ruta = home.join(REGISTRO_CORRE);
    let temporal = home.join(format!("{REGISTRO_CORRE}.{}.tmp", std::process::id()));
    let json = serde_json::to_string_pretty(registro)
        .map_err(|e| ErrorOraculo::Infra(format!("serializar {REGISTRO_CORRE}: {e}")))?;
    fs::write(&temporal, format!("{json}\n"))
        .map_err(|e| ErrorOraculo::Infra(format!("escribir {}: {e}", temporal.display())))?;
    fs::rename(&temporal, &ruta).map_err(|e| {
        let _ = fs::remove_file(&temporal);
        ErrorOraculo::Infra(format!("cerrar {}: {e}", ruta.display()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal::calcular_hash;
    use crate::oracle::calibra::{self as cal, Calibraciones, Fila as FilaCal};
    use crate::tipos::{Dimension, TODAS_LAS_DIMENSIONES};
    use std::collections::BTreeSet;
    use std::os::unix::fs::symlink;

    /// Doble del builder. Devuelve versiones fijas y no llama a podman.
    struct Falso;

    impl ImagenBuilder for Falso {
        fn version_claude(&self) -> Result<String, ErrorOraculo> {
            Ok("2.1.5 (Claude Code)\n".into())
        }
        fn version_rustc(&self) -> Result<String, ErrorOraculo> {
            Ok("rustc 1.91.0 (abc 2026-01-01)\n".into())
        }
        fn version_node(&self) -> Result<String, ErrorOraculo> {
            Ok("v22.11.0\n".into())
        }
    }

    /// Doble con `node --version` fijo en `salida`. El resto de las versiones son las de `Falso`.
    struct NodeFijo(&'static str);

    impl ImagenBuilder for NodeFijo {
        fn version_claude(&self) -> Result<String, ErrorOraculo> {
            Falso.version_claude()
        }
        fn version_rustc(&self) -> Result<String, ErrorOraculo> {
            Falso.version_rustc()
        }
        fn version_node(&self) -> Result<String, ErrorOraculo> {
            Ok(self.0.into())
        }
    }

    /// Bytes de un ELF de 64 bits, little endian, x86-64 (e_machine 0x3E).
    const ELF_X86_64: &[u8] = &[
        0x7f, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0x3e, 0,
    ];

    /// Config válida de una sola fase.
    const CONFIG: &str = "roles = [\"construye\"]\n\n[prompt]\nconstruye = \"haz el trabajo\"\n";

    /// Un ROOT_HOME falso con tres oráculos, una config y una raíz de Root con su binario.
    struct Escenario {
        home: tempfile::TempDir,
        raiz: tempfile::TempDir,
        salida: tempfile::TempDir,
        binario: PathBuf,
    }

    impl Escenario {
        fn nuevo() -> Self {
            let raiz = tempfile::tempdir().expect("raiz");
            let binario = raiz.path().join("r00t-bin");
            fs::write(&binario, ELF_X86_64).expect("escribe");
            fs::create_dir_all(raiz.path().join("tools/colab")).expect("dir");
            fs::write(raiz.path().join("tools/colab/prepara.py"), "print()\n").expect("escribe");
            fs::write(raiz.path().join("GOAL.md"), "# meta\n").expect("escribe");
            fs::write(raiz.path().join("GOAL.hash"), "hash-de-prueba\n").expect("escribe");
            let e = Escenario {
                home: tempfile::tempdir().expect("home"),
                raiz,
                salida: tempfile::tempdir().expect("salida"),
                binario,
            };
            for tarea in ["tarea-a", "tarea-b", "tarea-c"] {
                e.oraculo(tarea, "docs/SPEC.md", "# spec\n");
            }
            e.escribe("configs/corrida.toml", CONFIG);
            e
        }

        fn escribe(&self, relativa: &str, texto: &str) {
            let ruta = self.home.path().join(relativa);
            fs::create_dir_all(ruta.parent().expect("padre")).expect("dir");
            fs::write(ruta, texto).expect("escribe");
        }

        fn oraculo(&self, tarea: &str, relativa: &str, texto: &str) {
            self.escribe(&format!("oraculos/{tarea}/{relativa}"), texto);
        }

        fn pedido(&self, tareas: &[&str]) -> PedidoEmpaquetarCorre {
            PedidoEmpaquetarCorre {
                tareas: tareas.iter().map(|t| t.to_string()).collect(),
                config: "corrida".into(),
                pasada: 2,
                binario: self.binario.clone(),
                raiz_root: Some(self.raiz.path().to_path_buf()),
                salida: self.salida.path().join("paquete-corre.tar.gz"),
                rustup_sha256: "a".repeat(64),
            }
        }

        fn empaqueta(&self, pedido: &PedidoEmpaquetarCorre) -> Result<Resumen, ErrorOraculo> {
            empaquetar_corre(
                self.home.path(),
                self.raiz.path(),
                "abc123",
                pedido,
                &Falso,
                &DobleOraculo,
            )
        }
    }

    /// Doble de la imagen del oráculo. Devuelve datos fijos y no llama a podman.
    struct DobleOraculo;

    impl Imagen for DobleOraculo {
        fn extraer_herramienta(
            &self,
            _imagen: &str,
            nombre: &str,
            destino: &Path,
        ) -> Result<(), ErrorOraculo> {
            fs::write(destino, format!("herramienta {nombre}\n"))
                .map_err(|e| ErrorOraculo::Infra(e.to_string()))
        }
        fn version_rustc(&self, _imagen: &str) -> Result<String, ErrorOraculo> {
            Ok("rustc 1.91.0 (abc 2026-01-01)".into())
        }
        fn entorno(&self, _imagen: &str) -> Result<Vec<String>, ErrorOraculo> {
            Ok(vec![
                "PATH=/usr/bin".into(),
                "GITHUB_TOKEN=abc".into(),
                "LANG=C.UTF-8".into(),
            ])
        }
        fn id(&self, _imagen: &str) -> Result<String, ErrorOraculo> {
            Ok("sha256:imagen-doble".into())
        }
    }

    /// Mensaje de un error de uso. Otro tipo de error hace fallar el test.
    fn uso(r: Result<Resumen, ErrorOraculo>) -> String {
        match r {
            Err(ErrorOraculo::Uso(mensaje)) => mensaje,
            otro => panic!("se esperaba Uso, llegó {otro:?}"),
        }
    }

    /// Lista las entradas de archivo del tar, sin `./` ni carpetas.
    fn listar(tgz: &Path) -> BTreeSet<String> {
        let salida = Command::new("tar")
            .arg("-tzf")
            .arg(tgz)
            .output()
            .expect("tar");
        String::from_utf8_lossy(&salida.stdout)
            .lines()
            .filter(|l| !l.ends_with('/'))
            .map(|l| l.trim_start_matches("./").to_string())
            .collect()
    }

    /// Extrae el tar en una carpeta temporal nueva.
    fn extraer(tgz: &Path) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("extraido");
        let estado = Command::new("tar")
            .arg("-xzf")
            .arg(tgz)
            .arg("-C")
            .arg(dir.path())
            .status()
            .expect("tar");
        assert!(estado.success(), "tar falló");
        dir
    }

    /// Rutas relativas de todos los archivos bajo `dir`, con `/`.
    fn archivos_bajo(dir: &Path) -> Vec<String> {
        fn recorre(raiz: &Path, dir: &Path, salida: &mut Vec<String>) {
            for entrada in fs::read_dir(dir).expect("lee dir") {
                let ruta = entrada.expect("entrada").path();
                if ruta.is_dir() {
                    recorre(raiz, &ruta, salida);
                } else {
                    let relativa = ruta.strip_prefix(raiz).expect("prefijo");
                    salida.push(relativa.to_string_lossy().into_owned());
                }
            }
        }
        let mut salida = Vec::new();
        recorre(dir, dir, &mut salida);
        salida
    }

    /// Todo el texto del paquete extraído, concatenado. Sirve para buscar valores.
    fn texto_del_paquete(dir: &Path) -> String {
        archivos_bajo(dir)
            .iter()
            .map(|rel| String::from_utf8_lossy(&fs::read(dir.join(rel)).expect("lee")).into_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Lee el manifiesto de la carpeta extraída.
    fn manifiesto_de(extraido: &Path) -> ManifiestoCorre {
        let texto = fs::read_to_string(extraido.join("manifiesto.json")).expect("lee manifiesto");
        serde_json::from_str(&texto).expect("manifiesto válido")
    }

    #[test]
    fn corre_paquete_trae_herramientas_versiones_y_entorno_del_oraculo() {
        let e = Escenario::nuevo();
        let resumen = e.empaqueta(&e.pedido(&["tarea-a"])).expect("empaqueta");
        let nombres = listar(&resumen.salida);
        for herramienta in [
            "cargo-audit",
            "cargo-mutants",
            "cargo-nextest",
            "gitleaks",
            "hadolint",
        ] {
            assert!(
                nombres.contains(&format!("herramientas/{herramienta}")),
                "falta herramientas/{herramienta}"
            );
        }
        assert!(nombres.contains("versiones.env"), "falta versiones.env");
        assert!(nombres.contains("entorno.env"), "falta entorno.env");
        // El builder sigue con su propio archivo de versiones.
        assert!(nombres.contains("versiones-builder.env"));

        let dir = extraer(&resumen.salida);
        let versiones = fs::read_to_string(dir.path().join("versiones.env")).expect("lee");
        assert!(versiones.contains("RUST_VERSION=1.91.0\n"), "{versiones}");
        assert!(versiones.contains(&format!("RUSTUP_SHA256={}\n", "a".repeat(64))));
        let entorno = fs::read_to_string(dir.path().join("entorno.env")).expect("lee");
        assert!(entorno.contains("PATH=/usr/bin\n"), "{entorno}");
        assert!(!entorno.contains("GITHUB_TOKEN"), "entorno trae un secreto");
    }

    #[test]
    fn corre_manifiesto_trae_el_id_de_la_imagen_del_oraculo() {
        let e = Escenario::nuevo();
        let resumen = e.empaqueta(&e.pedido(&["tarea-a"])).expect("empaqueta");
        let dir = extraer(&resumen.salida);
        assert_eq!(manifiesto_de(dir.path()).imagen_id, "sha256:imagen-doble");
    }

    #[test]
    fn empaquetar_corre_con_sha_invalido_da_uso_antes_de_armar() {
        let e = Escenario::nuevo();
        let mut pedido = e.pedido(&["tarea-a"]);
        pedido.rustup_sha256 = "corto".into();
        let mensaje = uso(e.empaqueta(&pedido));
        assert!(
            mensaje.contains("--rustup-sha256 debe tener 64 caracteres hexadecimales"),
            "{mensaje}"
        );
        assert!(!pedido.salida.exists(), "no debe escribir el paquete");
    }

    #[test]
    fn corre_paquete_trae_oraculos_de_las_pedidas_y_solo_el_tarea_toml_de_las_demas() {
        let e = Escenario::nuevo();
        for tarea in ["tarea-a", "tarea-b", "tarea-c"] {
            e.oraculo(tarea, "tarea.toml", "id = \"x\"\n");
        }
        let resumen = e
            .empaqueta(&e.pedido(&["tarea-a", "tarea-b"]))
            .expect("empaqueta");
        assert_eq!(resumen.trabajos, 2);
        let extraido = extraer(&resumen.salida);
        assert!(
            extraido
                .path()
                .join("root-home/oraculos/tarea-a/docs/SPEC.md")
                .is_file()
        );
        assert!(
            extraido
                .path()
                .join("root-home/oraculos/tarea-b/docs/SPEC.md")
                .is_file()
        );
        assert!(
            extraido
                .path()
                .join("root-home/oraculos/tarea-c/tarea.toml")
                .is_file()
        );
        assert!(
            !extraido
                .path()
                .join("root-home/oraculos/tarea-c/docs")
                .exists()
        );
        assert!(
            listar(&resumen.salida)
                .iter()
                .filter(|r| r.contains("tarea-c"))
                .all(|r| r == "root-home/oraculos/tarea-c/tarea.toml")
        );
    }

    #[test]
    fn corre_paquete_trae_tarea_toml_de_todas_las_tareas() {
        let e = Escenario::nuevo();
        for tarea in ["tarea-a", "tarea-b", "tarea-c"] {
            e.oraculo(tarea, "tarea.toml", "id = \"x\"\n");
        }
        let resumen = e.empaqueta(&e.pedido(&["tarea-a"])).expect("empaqueta");
        let extraido = extraer(&resumen.salida);
        for tarea in ["tarea-a", "tarea-b", "tarea-c"] {
            assert!(
                extraido
                    .path()
                    .join(format!("root-home/oraculos/{tarea}/tarea.toml"))
                    .is_file(),
                "falta el tarea.toml de {tarea}"
            );
        }
        assert!(
            extraido
                .path()
                .join("root-home/oraculos/tarea-a/docs/SPEC.md")
                .is_file()
        );
        assert!(
            !extraido
                .path()
                .join("root-home/oraculos/tarea-b/docs")
                .exists()
        );
        assert!(
            !extraido
                .path()
                .join("root-home/oraculos/tarea-c/docs")
                .exists()
        );
    }

    #[test]
    fn corre_paquete_no_pedida_no_trae_oculto_ni_bootstrap() {
        let e = Escenario::nuevo();
        e.oraculo("tarea-c", "tarea.toml", "id = \"x\"\n");
        e.oraculo("tarea-c", "oculto/x.txt", "secreto de oraculo\n");
        e.oraculo("tarea-c", "bootstrap/y.txt", "bootstrap\n");
        e.oraculo("tarea-c", "contrato/z.txt", "contrato\n");
        let resumen = e.empaqueta(&e.pedido(&["tarea-a"])).expect("empaqueta");
        let extraido = extraer(&resumen.salida);
        assert_eq!(
            archivos_bajo(&extraido.path().join("root-home/oraculos/tarea-c")),
            vec!["tarea.toml".to_string()]
        );
        assert!(
            listar(&resumen.salida)
                .iter()
                .filter(|r| r.contains("tarea-c"))
                .all(|r| r == "root-home/oraculos/tarea-c/tarea.toml")
        );
    }

    #[test]
    fn corre_paquete_no_pedida_sin_tarea_toml_no_trae_nada() {
        let e = Escenario::nuevo();
        e.oraculo("tarea-c", "oculto/x.txt", "oculto\n");
        let resumen = e.empaqueta(&e.pedido(&["tarea-a"])).expect("empaqueta");
        assert!(
            listar(&resumen.salida)
                .iter()
                .all(|r| !r.contains("tarea-c"))
        );
        let extraido = extraer(&resumen.salida);
        assert!(!extraido.path().join("root-home/oraculos/tarea-c").exists());
    }

    #[test]
    fn corre_paquete_frena_con_clave_sk_en_el_tarea_toml_de_una_no_pedida() {
        let e = Escenario::nuevo();
        e.oraculo(
            "tarea-c",
            "tarea.toml",
            "clave = \"sk-abcdefghijklmnopqrstuvwxyz0123\"\n",
        );
        let mensaje = uso(e.empaqueta(&e.pedido(&["tarea-a"])));
        assert!(mensaje.contains("oraculos/tarea-c/tarea.toml"), "{mensaje}");
        assert!(
            !mensaje.contains("sk-abcdefghijklmnopqrstuvwxyz0123"),
            "{mensaje}"
        );
    }

    #[test]
    fn corre_paquete_no_mete_env_ni_credenciales_del_root_home() {
        let e = Escenario::nuevo();
        e.escribe(".env", "DEEPSEEK_API_KEY=falsa-no-usar\n");
        e.escribe(".credentials.json", "{\"token\": \"falso-no-usar\"}\n");
        let resumen = e.empaqueta(&e.pedido(&["tarea-a"])).expect("empaqueta");
        let extraido = extraer(&resumen.salida);
        let texto = texto_del_paquete(extraido.path());
        assert!(!texto.contains("falsa-no-usar"));
        assert!(!texto.contains("falso-no-usar"));
        assert!(archivos_bajo(extraido.path()).iter().all(|r| {
            let nombre = r.rsplit('/').next().unwrap_or(r);
            !nombre.starts_with(".env") && nombre != ".credentials.json"
        }));
    }

    #[test]
    fn corre_paquete_no_trae_nombres_de_claves_de_entorno_como_valor() {
        let e = Escenario::nuevo();
        e.escribe(".env", "ANTHROPIC_API_KEY=falsa-no-usar\n");
        let resumen = e.empaqueta(&e.pedido(&["tarea-a"])).expect("empaqueta");
        let texto = texto_del_paquete(extraer(&resumen.salida).path());
        assert!(!texto.contains("ANTHROPIC_API_KEY"));
        assert!(!texto.contains("DEEPSEEK_API_KEY"));
    }

    #[test]
    fn corre_paquete_frena_con_clave_sk_en_una_tarea() {
        let e = Escenario::nuevo();
        e.oraculo(
            "tarea-a",
            "docs/notas.md",
            "clave sk-abcdefghijklmnopqrstuvwx\n",
        );
        let mensaje = uso(e.empaqueta(&e.pedido(&["tarea-a"])));
        assert!(
            mensaje.contains("oraculos/tarea-a/docs/notas.md"),
            "{mensaje}"
        );
        assert!(
            !mensaje.contains("sk-abcdefghijklmnopqrstuvwx"),
            "{mensaje}"
        );
    }

    #[test]
    fn corre_paquete_frena_con_env_dentro_de_una_tarea() {
        let e = Escenario::nuevo();
        e.oraculo("tarea-a", ".env", "CLAVE=valor-secreto-x\n");
        let mensaje = uso(e.empaqueta(&e.pedido(&["tarea-a"])));
        assert!(mensaje.contains("oraculos/tarea-a/.env"), "{mensaje}");
        assert!(!mensaje.contains("valor-secreto-x"), "{mensaje}");
    }

    #[test]
    fn corre_manifiesto_trae_pasada_commit_y_tareas_en_orden() {
        let e = Escenario::nuevo();
        let resumen = e
            .empaqueta(&e.pedido(&["tarea-b", "tarea-a"]))
            .expect("empaqueta");
        let extraido = extraer(&resumen.salida);
        let m = manifiesto_de(extraido.path());
        assert_eq!(m.v, 1);
        assert_eq!(m.tipo, "corre");
        assert_eq!(m.pasada, 2);
        assert_eq!(m.commit_root, "abc123");
        assert_eq!(m.config, "corrida");
        assert_eq!(m.tareas, vec!["tarea-b".to_string(), "tarea-a".to_string()]);
        assert_eq!(m.binario_sha256, sha256_hex(ELF_X86_64));
        assert!(m.archivos.contains_key("r00t"));
        assert!(!m.archivos.contains_key("manifiesto.json"));
        assert_eq!(m.archivos["r00t"], sha256_hex(ELF_X86_64));
    }

    #[test]
    fn corre_tarea_inexistente_da_uso_con_su_id() {
        let e = Escenario::nuevo();
        let mensaje = uso(e.empaqueta(&e.pedido(&["tarea-a", "no-existe"])));
        assert!(
            mensaje.contains("la tarea no-existe no existe en ROOT_HOME"),
            "{mensaje}"
        );
    }

    #[test]
    fn corre_lista_vacia_da_uso() {
        let e = Escenario::nuevo();
        let mensaje = uso(e.empaqueta(&e.pedido(&[])));
        assert!(mensaje.contains("tareas"), "{mensaje}");
    }

    #[test]
    fn corre_tarea_repetida_da_uso_con_su_id() {
        let e = Escenario::nuevo();
        let mensaje = uso(e.empaqueta(&e.pedido(&["tarea-a", "tarea-a"])));
        assert!(mensaje.contains("tarea-a"), "{mensaje}");
    }

    #[test]
    fn corre_id_de_tarea_invalido_da_uso() {
        let e = Escenario::nuevo();
        let mensaje = uso(e.empaqueta(&e.pedido(&["../tarea-a"])));
        assert!(mensaje.contains("nombre inválido"), "{mensaje}");
    }

    #[test]
    fn corre_config_con_plugin_entra_y_el_manifiesto_lo_mapea() {
        let e = Escenario::nuevo();
        let plugins = tempfile::tempdir().expect("plugins");
        let plugin = plugins.path().join("ecc-plugin");
        fs::create_dir_all(plugin.join("skills")).expect("dir");
        fs::write(plugin.join("plugin.json"), "{\"name\": \"ecc\"}\n").expect("escribe");
        fs::write(plugin.join("skills/x.md"), "# skill\n").expect("escribe");
        e.escribe(
            "configs/con-plugin.toml",
            &format!(
                "roles = [\"construye\"]\n\n[prompt]\nconstruye = \"haz\"\n\n[claude.rol.construye]\nplugin_dir = \"{}\"\n",
                plugin.display()
            ),
        );
        let mut pedido = e.pedido(&["tarea-a"]);
        pedido.config = "con-plugin".into();
        let resumen = e.empaqueta(&pedido).expect("empaqueta");
        let extraido = extraer(&resumen.salida);
        assert!(
            extraido
                .path()
                .join("plugins/0-ecc-plugin/plugin.json")
                .is_file()
        );
        assert!(
            extraido
                .path()
                .join("plugins/0-ecc-plugin/skills/x.md")
                .is_file()
        );
        let m = manifiesto_de(extraido.path());
        assert_eq!(
            m.plugins.get(&plugin.display().to_string()),
            Some(&"plugins/0-ecc-plugin".to_string())
        );
    }

    #[test]
    fn corre_plugin_inexistente_da_uso_con_la_ruta() {
        let e = Escenario::nuevo();
        e.escribe(
            "configs/falta-plugin.toml",
            "roles = [\"construye\"]\n\n[prompt]\nconstruye = \"haz\"\n\n[claude.rol.construye]\nplugin_dir = \"/no/existe/plugin-x\"\n",
        );
        let mut pedido = e.pedido(&["tarea-a"]);
        pedido.config = "falta-plugin".into();
        let mensaje = uso(e.empaqueta(&pedido));
        assert!(mensaje.contains("/no/existe/plugin-x"), "{mensaje}");
    }

    #[test]
    fn corre_versiones_builder_env_trae_las_tres_claves() {
        let e = Escenario::nuevo();
        let resumen = e.empaqueta(&e.pedido(&["tarea-a"])).expect("empaqueta");
        let extraido = extraer(&resumen.salida);
        let texto = fs::read_to_string(extraido.path().join("versiones-builder.env"))
            .expect("lee versiones");
        assert_eq!(
            texto,
            "CLAUDE_VERSION=2.1.5\nRUST_VERSION=1.91.0\nNODE_VERSION=22.11.0\n"
        );
    }

    #[test]
    fn corre_node_sin_version_da_infra() {
        let e = Escenario::nuevo();
        let resultado = empaquetar_corre(
            e.home.path(),
            e.raiz.path(),
            "abc123",
            &e.pedido(&["tarea-a"]),
            &NodeFijo("\n"),
            &DobleOraculo,
        );
        match resultado {
            Err(ErrorOraculo::Infra(mensaje)) => {
                assert!(mensaje.contains("node"), "{mensaje}");
            }
            _ => panic!("node vacío debe dar Infra"),
        }
    }

    #[test]
    fn corre_node_raro_da_infra() {
        let e = Escenario::nuevo();
        let resultado = empaquetar_corre(
            e.home.path(),
            e.raiz.path(),
            "abc123",
            &e.pedido(&["tarea-a"]),
            &NodeFijo("Node 22 (no es v)\n"),
            &DobleOraculo,
        );
        match resultado {
            Err(ErrorOraculo::Infra(mensaje)) => {
                assert!(mensaje.contains("Node 22"), "{mensaje}");
            }
            _ => panic!("node raro debe dar Infra"),
        }
    }

    #[test]
    fn corre_config_inexistente_da_uso() {
        let e = Escenario::nuevo();
        let mut pedido = e.pedido(&["tarea-a"]);
        pedido.config = "no-hay".into();
        let mensaje = uso(e.empaqueta(&pedido));
        assert!(
            mensaje.contains("no-hay") || mensaje.contains("config"),
            "{mensaje}"
        );
    }

    #[test]
    fn corre_root_toml_con_secreto_frena_sin_mostrar_el_valor() {
        let e = Escenario::nuevo();
        e.escribe("root.toml", "[x]\napi_key = \"clave-falsa-123\"\n");
        let mensaje = uso(e.empaqueta(&e.pedido(&["tarea-a"])));
        assert!(mensaje.contains("root.toml"), "{mensaje}");
        assert!(!mensaje.contains("clave-falsa-123"), "{mensaje}");
    }

    #[test]
    fn corre_enlace_simbolico_en_tools_colab_da_uso_que_nombra_la_ruta() {
        let e = Escenario::nuevo();
        symlink(
            e.raiz.path().join("tools/colab/prepara.py"),
            e.raiz.path().join("tools/colab/enlace.py"),
        )
        .expect("enlace");
        let mensaje = uso(e.empaqueta(&e.pedido(&["tarea-a"])));
        assert!(mensaje.contains("enlace.py"), "{mensaje}");
    }

    #[test]
    fn corre_binario_que_no_es_elf_da_uso() {
        let e = Escenario::nuevo();
        fs::write(&e.binario, b"texto plano, no es un binario").expect("escribe");
        let mensaje = uso(e.empaqueta(&e.pedido(&["tarea-a"])));
        assert!(mensaje.contains("ELF"), "{mensaje}");
    }

    #[test]
    fn corre_paquete_trae_goal_hash_igual_al_de_la_raiz() {
        let e = Escenario::nuevo();
        let resumen = e.empaqueta(&e.pedido(&["tarea-a"])).expect("empaqueta");
        let extraido = extraer(&resumen.salida);
        let del_paquete = extraido.path().join("GOAL.hash");
        assert!(del_paquete.is_file(), "falta GOAL.hash en el paquete");
        assert_eq!(
            fs::read(&del_paquete).expect("lee"),
            fs::read(e.raiz.path().join("GOAL.hash")).expect("lee raiz")
        );
    }

    #[test]
    fn corre_sin_goal_hash_en_la_raiz_es_error_de_uso() {
        let e = Escenario::nuevo();
        fs::remove_file(e.raiz.path().join("GOAL.hash")).expect("borra");
        let mensaje = uso(e.empaqueta(&e.pedido(&["tarea-a"])));
        assert!(mensaje.contains("GOAL.hash"), "{mensaje}");
    }

    // ----- colab importar --corre -----

    /// Commit de la laptop en los tests de importación. Es el que trae el `Escenario`.
    const COMMIT_LAPTOP: &str = "abc123";

    /// Un momento posterior al corte de S2: los eventos de gasto de los tests cuentan para `gasto_s2`.
    fn ts_de_prueba() -> f64 {
        crate::colab_calibra::corte_s2_epoch(crate::colab_calibra::CORTE_S2).expect("corte")
            + 3600.0
    }

    /// Fila de la vuelta, con contrato 3/4, oculto 5/6, 12.5 minutos y 0.25 USD de API.
    fn fila(id: &str, tarea: &str, estado: crate::tipos::Estado) -> Fila {
        fila_con_usd_api(id, tarea, estado, 0.25)
    }

    /// Como `fila`, con `usd_api` dado en el resumen de la fila.
    fn fila_con_usd_api(id: &str, tarea: &str, estado: crate::tipos::Estado, usd_api: f64) -> Fila {
        Fila {
            id: id.into(),
            tarea: tarea.into(),
            ts: ts_de_prueba(),
            veredicto: crate::tipos::Veredicto {
                estado,
                contrato: crate::tipos::Conteo { pasa: 3, total: 4 },
                oculto: crate::tipos::Conteo { pasa: 5, total: 6 },
                ..crate::tipos::Veredicto::default()
            },
            resumen: crate::tipos::Resumen {
                usd_api,
                minutos: 12.5,
                ..Default::default()
            },
            ..Fila::default()
        }
    }

    /// Llamada de API con costo `costo`, en la corrida `corrida`, `desfase` segundos después del corte.
    fn gasto(corrida: &str, desfase: f64, costo: f64) -> Evento {
        Evento {
            ts: ts_de_prueba() + desfase,
            corrida: corrida.into(),
            tipo: crate::tipos::TipoEvento::Llamada,
            via: Some(crate::tipos::Via::Api),
            cost_usd: costo,
            ..Evento::default()
        }
    }

    /// Reserva de `costo` USD, en la corrida `corrida`, `desfase` segundos después del corte.
    fn reserva(corrida: &str, desfase: f64, costo: f64) -> Evento {
        Evento {
            ts: ts_de_prueba() + desfase,
            corrida: corrida.into(),
            tipo: crate::tipos::TipoEvento::Reserva,
            cost_usd: costo,
            ..Evento::default()
        }
    }

    /// Evento que no es gasto.
    fn sesion(corrida: &str, desfase: f64) -> Evento {
        Evento {
            ts: ts_de_prueba() + desfase,
            corrida: corrida.into(),
            tipo: crate::tipos::TipoEvento::Sesion,
            ..Evento::default()
        }
    }

    /// `Gate` de cupo agotado antes de un rol, con el motivo que escribe `corre::corrida`.
    fn gate_de_cupo(corrida: &str) -> Evento {
        let mut extra = serde_json::Map::new();
        extra.insert(
            "motivo".into(),
            serde_json::json!("cupo agotado antes del rol construye, vuelta 1: va por api"),
        );
        Evento {
            ts: ts_de_prueba() + 5.0,
            corrida: corrida.into(),
            fase: "rol".into(),
            tipo: crate::tipos::TipoEvento::Gate,
            extra,
            ..Evento::default()
        }
    }

    /// Una línea de JSON por elemento.
    fn lineas<T: Serialize>(items: &[T]) -> String {
        items
            .iter()
            .map(|i| format!("{}\n", serde_json::to_string(i).expect("serializa")))
            .collect()
    }

    /// Arma una vuelta falsa en `dir` con `tar`: `vuelta.json`, `runs.jsonl`, `eventos.jsonl`,
    /// `salida.txt`, los transcripts y los enlaces simbólicos pedidos (nombre, destino).
    /// `oculto` son archivos bajo `oculto/` (ruta relativa, texto).
    #[allow(clippy::too_many_arguments)]
    fn armar_vuelta(
        dir: &Path,
        nombre: &str,
        meta: &str,
        runs: &str,
        eventos: &str,
        transcripts: &[(&str, &str)],
        enlaces: &[(&str, &str)],
        oculto: &[(&str, &str)],
    ) -> PathBuf {
        let raiz = dir.join(format!("stage-{nombre}"));
        fs::create_dir_all(&raiz).expect("dir");
        fs::write(raiz.join("vuelta.json"), meta).expect("escribe");
        fs::write(raiz.join("runs.jsonl"), runs).expect("escribe");
        fs::write(raiz.join("eventos.jsonl"), eventos).expect("escribe");
        fs::write(raiz.join("salida.txt"), "salida\n").expect("escribe");
        for (relativa, texto) in transcripts {
            let ruta = raiz.join("transcripts").join(relativa);
            fs::create_dir_all(ruta.parent().expect("padre")).expect("dir");
            fs::write(ruta, texto).expect("escribe");
        }
        for (nombre_enlace, destino) in enlaces {
            symlink(destino, raiz.join(nombre_enlace)).expect("enlace");
        }
        for (relativa, texto) in oculto {
            let ruta = raiz.join("oculto").join(relativa);
            fs::create_dir_all(ruta.parent().expect("padre")).expect("dir");
            fs::write(ruta, texto).expect("escribe");
        }
        let salida = dir.join(nombre);
        let estado = Command::new("tar")
            .arg("-czf")
            .arg(&salida)
            .arg("-C")
            .arg(&raiz)
            .arg(".")
            .status()
            .expect("tar");
        assert!(estado.success(), "tar falló");
        salida
    }

    /// Un ROOT_HOME de importación, el paquete de ida de `corre` (tareas a y b, pasada 2) y
    /// una carpeta para las vueltas.
    struct Importa {
        /// Dueño de las carpetas del paquete de ida: vive mientras viva `Importa`.
        _origen: Escenario,
        ida: PathBuf,
        destino: tempfile::TempDir,
        vueltas: tempfile::TempDir,
    }

    impl Importa {
        fn nuevo() -> Self {
            let origen = Escenario::nuevo();
            let ida = origen
                .empaqueta(&origen.pedido(&["tarea-a", "tarea-b"]))
                .expect("empaqueta la ida")
                .salida;
            Importa {
                _origen: origen,
                ida,
                destino: tempfile::tempdir().expect("destino"),
                vueltas: tempfile::tempdir().expect("vueltas"),
            }
        }

        fn home(&self) -> &Path {
            self.destino.path()
        }

        /// Vuelta de `tarea` con las filas, eventos y transcripts dados. `cortada` es el motivo del corte.
        fn vuelta(
            &self,
            nombre: &str,
            tarea: &str,
            cortada: Option<&str>,
            filas: &[Fila],
            eventos: &[Evento],
            transcripts: &[(&str, &str)],
        ) -> PathBuf {
            let meta = serde_json::json!({
                "tarea": tarea,
                "codigo": 0,
                "cortada": cortada,
                "inicio": 1.0,
                "fin": 2.0,
            })
            .to_string();
            armar_vuelta(
                self.vueltas.path(),
                nombre,
                &meta,
                &lineas(filas),
                &lineas(eventos),
                transcripts,
                &[],
                &[],
            )
        }

        /// Pedido con el SHA real de la vuelta.
        fn pedido_de(&self, vuelta: &Path) -> PedidoImportarCorre {
            PedidoImportarCorre {
                vuelta: vuelta.to_path_buf(),
                sha: sha_de(vuelta),
                ida: self.ida.clone(),
                raiz_root: None,
            }
        }

        fn importa(
            &self,
            pedido: &PedidoImportarCorre,
        ) -> Result<ResumenImportarCorre, ErrorOraculo> {
            importar_corre(self.home(), pedido, COMMIT_LAPTOP)
        }
    }

    /// SHA-256 real del archivo.
    fn sha_de(ruta: &Path) -> String {
        crate::colab_calibra::sha256_hex(&fs::read(ruta).expect("lee la vuelta"))
    }

    /// Todos los archivos bajo `home`, con su contenido. Las carpetas vacías no cuentan.
    fn instantanea(home: &Path) -> BTreeMap<String, Vec<u8>> {
        fn recorre(raiz: &Path, dir: &Path, salida: &mut BTreeMap<String, Vec<u8>>) {
            let Ok(entradas) = fs::read_dir(dir) else {
                return;
            };
            for entrada in entradas {
                let ruta = entrada.expect("entrada").path();
                if ruta.is_dir() {
                    recorre(raiz, &ruta, salida);
                } else {
                    let relativa = ruta.strip_prefix(raiz).expect("prefijo");
                    let clave = relativa.to_string_lossy().into_owned();
                    salida.insert(clave, fs::read(&ruta).expect("lee"));
                }
            }
        }
        let mut salida = BTreeMap::new();
        recorre(home, home, &mut salida);
        salida
    }

    /// Ids de las filas de `runs.jsonl` de `home`. Sin archivo, lista vacía.
    fn ids_de_runs(home: &Path) -> Vec<String> {
        fs::read_to_string(home.join("runs.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str::<Fila>(l).expect("fila").id)
            .collect()
    }

    /// Eventos de `eventos.jsonl` de `home`.
    fn eventos_de(home: &Path) -> Vec<Evento> {
        fs::read_to_string(home.join("eventos.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str::<Evento>(l).expect("evento"))
            .collect()
    }

    /// Registro de `colab-corre.json` de `home`.
    fn registro_de(home: &Path) -> Registro {
        let texto = fs::read_to_string(home.join(REGISTRO_CORRE)).expect("hay registro");
        serde_json::from_str(&texto).expect("registro válido")
    }

    #[test]
    fn importar_corre_vuelta_completa_entra_y_el_registro_la_marca() {
        let i = Importa::nuevo();
        let vuelta = i.vuelta(
            "v1.tar.gz",
            "tarea-a",
            None,
            &[fila("f1", "tarea-a", crate::tipos::Estado::Verde)],
            &[gasto("c1", 10.0, 0.5)],
            &[("f1/1-construye.jsonl", "{}\n")],
        );
        let r = i.importa(&i.pedido_de(&vuelta)).expect("importa");
        assert!(r.entro, "{r:?}");
        assert_eq!(r.motivo, None);
        assert_eq!(r.clase, ClaseCorrida::Completa);
        assert_eq!(r.veredicto.as_deref(), Some("verde"));
        assert_eq!(r.contrato, Some((3, 4)));
        assert_eq!(r.oculto, Some((5, 6)));
        assert_eq!(r.minutos, Some(12.5));
        assert_eq!(ids_de_runs(i.home()), vec!["f1".to_string()]);
        assert!(i.home().join("transcripts/f1/1-construye.jsonl").is_file());
        let registro = registro_de(i.home());
        let entradas = &registro.pasadas["2"]["tarea-a"];
        assert_eq!(entradas.len(), 1, "{entradas:?}");
        assert_eq!(entradas[0].clase, ClaseCorrida::Completa);
        assert_eq!(entradas[0].id, "f1");
        assert_eq!(entradas[0].sha, sha_de(&vuelta));
        let eventos = eventos_de(i.home());
        assert_eq!(eventos.len(), 1, "{eventos:?}");
        assert_eq!(
            eventos[0].extra.get("origen"),
            Some(&serde_json::json!("colab"))
        );
    }

    /// Vuelta de `tarea-a` con `oculto/` dado. Trae la fila f1 si `con_fila`; `cortada` es el motivo del corte.
    fn vuelta_con_oculto(
        i: &Importa,
        nombre: &str,
        cortada: Option<&str>,
        con_fila: bool,
        oculto: &[(&str, &str)],
    ) -> PathBuf {
        let meta = serde_json::json!({
            "tarea": "tarea-a",
            "codigo": 0,
            "cortada": cortada,
            "inicio": 1.0,
            "fin": 2.0,
        })
        .to_string();
        let runs = if con_fila {
            lineas(&[fila("f1", "tarea-a", crate::tipos::Estado::Verde)])
        } else {
            String::new()
        };
        armar_vuelta(i.vueltas.path(), nombre, &meta, &runs, "", &[], &[], oculto)
    }

    /// Modo de permisos de `ruta`, sin los bits de tipo.
    fn modo(ruta: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(ruta).expect("metadatos").permissions().mode() & 0o777
    }

    #[test]
    fn importar_corre_guarda_registros_y_diff_en_corridas_colab() {
        let i = Importa::nuevo();
        let vuelta = vuelta_con_oculto(
            &i,
            "o.tar.gz",
            None,
            true,
            &[
                ("registros/oculto-1.stderr", "uno\n"),
                ("registros/oculto-2.stderr", "dos\n"),
                ("repo.diff", "diff\n"),
            ],
        );
        let r = i.importa(&i.pedido_de(&vuelta)).expect("importa");
        assert!(r.entro, "{r:?}");
        assert_eq!(r.registros_guardados, 2, "{r:?}");
        assert!(r.diff_guardado, "{r:?}");
        let carpeta = i.home().join("corridas-colab").join("f1");
        assert!(carpeta.join("registros/oculto-1.stderr").is_file());
        assert!(carpeta.join("registros/oculto-2.stderr").is_file());
        assert!(carpeta.join("repo.diff").is_file());
        assert_eq!(modo(&i.home().join("corridas-colab")), 0o700);
        assert_eq!(modo(&carpeta), 0o700);
        assert_eq!(modo(&carpeta.join("registros")), 0o700);
        assert_eq!(modo(&carpeta.join("registros/oculto-1.stderr")), 0o600);
        assert_eq!(modo(&carpeta.join("repo.diff")), 0o600);
    }

    #[test]
    fn importar_corre_no_imprime_el_texto_de_un_registro() {
        let i = Importa::nuevo();
        let vuelta = vuelta_con_oculto(
            &i,
            "s.tar.gz",
            None,
            true,
            &[("registros/oculto-1.stderr", "TEXTO-SECRETO-DEL-REGISTRO\n")],
        );
        let r = i.importa(&i.pedido_de(&vuelta)).expect("importa");
        assert!(!format!("{r:?}").contains("TEXTO-SECRETO-DEL-REGISTRO"));
        let json = serde_json::to_string(&r).expect("serializa");
        assert!(!json.contains("TEXTO-SECRETO-DEL-REGISTRO"));
    }

    #[test]
    fn importar_corre_vuelta_sin_oculto_se_importa_como_hoy() {
        let i = Importa::nuevo();
        let vuelta = vuelta_con_oculto(&i, "n.tar.gz", None, true, &[]);
        let r = i.importa(&i.pedido_de(&vuelta)).expect("importa");
        assert!(r.entro, "{r:?}");
        assert!(!i.home().join("corridas-colab").exists());
        assert_eq!(r.registros_guardados, 0, "{r:?}");
        assert!(!r.diff_guardado, "{r:?}");
    }

    #[test]
    fn importar_corre_cortada_con_fila_guarda_registros_y_diff() {
        let i = Importa::nuevo();
        let vuelta = vuelta_con_oculto(
            &i,
            "cf.tar.gz",
            Some("plazo"),
            true,
            &[
                ("registros/oculto-1.stderr", "uno\n"),
                ("repo.diff", "diff\n"),
            ],
        );
        let r = i.importa(&i.pedido_de(&vuelta)).expect("importa");
        assert!(r.entro, "{r:?}");
        assert_eq!(r.clase, ClaseCorrida::Cortada);
        assert_eq!(r.registros_guardados, 1, "{r:?}");
        assert!(r.diff_guardado, "{r:?}");
        let carpeta = i.home().join("corridas-colab").join("f1");
        assert!(carpeta.join("registros/oculto-1.stderr").is_file());
        assert!(carpeta.join("repo.diff").is_file());
    }

    #[test]
    fn importar_corre_cortada_sin_fila_no_guarda_nada() {
        let i = Importa::nuevo();
        let vuelta = vuelta_con_oculto(
            &i,
            "sf.tar.gz",
            Some("plazo"),
            false,
            &[
                ("registros/oculto-1.stderr", "uno\n"),
                ("repo.diff", "diff\n"),
            ],
        );
        let r = i.importa(&i.pedido_de(&vuelta)).expect("importa");
        assert!(r.entro, "{r:?}");
        assert_eq!(r.clase, ClaseCorrida::Cortada);
        assert!(!i.home().join("corridas-colab").exists());
        assert_eq!(r.registros_guardados, 0, "{r:?}");
        assert!(!r.diff_guardado, "{r:?}");
    }

    #[test]
    fn importar_corre_segunda_completa_misma_tarea_y_pasada_no_entra() {
        let i = Importa::nuevo();
        let v1 = i.vuelta(
            "v1.tar.gz",
            "tarea-a",
            None,
            &[fila("f1", "tarea-a", crate::tipos::Estado::Verde)],
            &[],
            &[],
        );
        i.importa(&i.pedido_de(&v1)).expect("la primera entra");
        let antes = instantanea(i.home());
        let v2 = i.vuelta(
            "v2.tar.gz",
            "tarea-a",
            None,
            &[fila("f2", "tarea-a", crate::tipos::Estado::Rojo)],
            &[gasto("c2", 20.0, 0.1)],
            &[],
        );
        let r = i.importa(&i.pedido_de(&v2)).expect("la segunda no falla");
        assert!(!r.entro, "{r:?}");
        assert_eq!(r.motivo.as_deref(), Some("ya hay una corrida completa"));
        assert_eq!(r.clase, ClaseCorrida::Completa);
        assert_eq!(ids_de_runs(i.home()), vec!["f1".to_string()]);
        assert_eq!(instantanea(i.home()), antes, "ROOT_HOME no cambia");
    }

    #[test]
    fn importar_corre_cortada_y_despues_completa_entran_las_dos_y_solo_cuenta_la_completa() {
        let i = Importa::nuevo();
        let cortada = i.vuelta(
            "c.tar.gz",
            "tarea-a",
            Some("plazo"),
            &[],
            &[gasto("c1", 10.0, 0.5), sesion("c1", 11.0)],
            &[("c1/1-construye.jsonl", "{}\n")],
        );
        let r1 = i.importa(&i.pedido_de(&cortada)).expect("la cortada");
        assert!(r1.entro, "{r1:?}");
        assert_eq!(r1.clase, ClaseCorrida::Cortada);
        assert_eq!(r1.veredicto, None);
        assert!(
            !i.home().join("transcripts").exists(),
            "una cortada no copia transcripts"
        );
        let completa = i.vuelta(
            "f.tar.gz",
            "tarea-a",
            None,
            &[fila("f1", "tarea-a", crate::tipos::Estado::Verde)],
            &[gasto("c2", 20.0, 0.25), sesion("c2", 21.0)],
            &[("f1/1-construye.jsonl", "{}\n")],
        );
        let r2 = i.importa(&i.pedido_de(&completa)).expect("la completa");
        assert!(r2.entro, "{r2:?}");
        assert_eq!(r2.clase, ClaseCorrida::Completa);
        assert_eq!(ids_de_runs(i.home()), vec!["f1".to_string()]);
        let registro = registro_de(i.home());
        let clases: Vec<ClaseCorrida> = registro.pasadas["2"]["tarea-a"]
            .iter()
            .map(|e| e.clase)
            .collect();
        assert_eq!(clases, vec![ClaseCorrida::Cortada, ClaseCorrida::Completa]);
        // La cortada trae solo su gasto; la completa trae sus dos eventos.
        assert_eq!(eventos_de(i.home()).len(), 3);
    }

    #[test]
    fn importar_corre_gasto_de_una_cortada_entra_y_sube_el_gasto_s2() {
        let i = Importa::nuevo();
        let antes = crate::colab_calibra::gasto_s2(i.home()).expect("gasto antes");
        let cortada = i.vuelta(
            "c.tar.gz",
            "tarea-a",
            Some("plazo"),
            &[],
            &[gasto("c1", 10.0, 1.5)],
            &[],
        );
        let r = i.importa(&i.pedido_de(&cortada)).expect("importa");
        assert!(r.entro, "{r:?}");
        assert_eq!(r.clase, ClaseCorrida::Cortada);
        assert!((r.gasto_usd - 1.5).abs() < 1e-9, "{}", r.gasto_usd);
        let despues = crate::colab_calibra::gasto_s2(i.home()).expect("gasto después");
        assert!(
            (despues.desde_corte_usd - antes.desde_corte_usd - 1.5).abs() < 1e-9,
            "{despues:?}"
        );
        assert!((despues.total_usd - antes.total_usd - 1.5).abs() < 1e-9);
    }

    #[test]
    fn importar_corre_cortada_con_fila_usa_el_gasto_de_los_eventos_no_usd_api() {
        let i = Importa::nuevo();
        let antes = crate::colab_calibra::gasto_s2(i.home()).expect("gasto antes");
        // La fila trae usd_api 0: el gasto real está en los eventos de la vuelta.
        let cortada = i.vuelta(
            "c.tar.gz",
            "tarea-a",
            Some("plazo"),
            &[fila_con_usd_api(
                "c1",
                "tarea-a",
                crate::tipos::Estado::SinVeredicto,
                0.0,
            )],
            &[gasto("c1", 10.0, 0.094), gasto("c1", 20.0, 0.001)],
            &[],
        );
        let r = i.importa(&i.pedido_de(&cortada)).expect("importa");
        assert!(r.entro, "{r:?}");
        assert_eq!(r.clase, ClaseCorrida::Cortada);
        assert!((r.gasto_usd - 0.095).abs() < 1e-9, "{}", r.gasto_usd);
        let despues = crate::colab_calibra::gasto_s2(i.home()).expect("gasto después");
        assert!(
            (despues.desde_corte_usd - antes.desde_corte_usd - 0.095).abs() < 1e-9,
            "{despues:?}"
        );
        assert!((despues.total_usd - antes.total_usd - 0.095).abs() < 1e-9);
    }

    #[test]
    fn importar_corre_completa_imprime_el_gasto_de_las_llamadas_de_api_no_usd_api() {
        let i = Importa::nuevo();
        // La fila dice usd_api 0: el gasto impreso son las llamadas de API de la vuelta.
        let completa = i.vuelta(
            "f.tar.gz",
            "tarea-a",
            None,
            &[fila_con_usd_api(
                "f1",
                "tarea-a",
                crate::tipos::Estado::Verde,
                0.0,
            )],
            &[gasto("f1", 10.0, 0.0802)],
            &[("f1/1-construye.jsonl", "{}\n")],
        );
        let r = i.importa(&i.pedido_de(&completa)).expect("importa");
        assert!(r.entro, "{r:?}");
        assert_eq!(r.clase, ClaseCorrida::Completa);
        assert!((r.gasto_usd - 0.0802).abs() < 1e-9, "{}", r.gasto_usd);
    }

    #[test]
    fn importar_corre_cortada_con_reserva_y_su_llamada_imprime_solo_la_llamada() {
        let i = Importa::nuevo();
        let cortada = i.vuelta(
            "c.tar.gz",
            "tarea-a",
            Some("plazo"),
            &[],
            &[reserva("c1", 9.0, 0.22), gasto("c1", 10.0, 0.094)],
            &[],
        );
        let r = i.importa(&i.pedido_de(&cortada)).expect("importa");
        assert!(r.entro, "{r:?}");
        assert_eq!(r.clase, ClaseCorrida::Cortada);
        assert!((r.gasto_usd - 0.094).abs() < 1e-9, "{}", r.gasto_usd);
    }

    #[test]
    fn importar_corre_el_gasto_impreso_no_cambia_lo_que_entra_al_real() {
        let i = Importa::nuevo();
        // Completa en tarea-a: entran sus tres eventos, la sesión incluida.
        let completa = i.vuelta(
            "f.tar.gz",
            "tarea-a",
            None,
            &[fila("f1", "tarea-a", crate::tipos::Estado::Verde)],
            &[
                reserva("f1", 9.0, 0.03),
                gasto("f1", 10.0, 0.25),
                sesion("f1", 11.0),
            ],
            &[("f1/1-construye.jsonl", "{}\n")],
        );
        let r1 = i.importa(&i.pedido_de(&completa)).expect("la completa");
        assert!(r1.entro, "{r1:?}");
        assert_eq!(r1.clase, ClaseCorrida::Completa);
        let cuenta = |home: &Path, tipo: crate::tipos::TipoEvento| {
            eventos_de(home).iter().filter(|e| e.tipo == tipo).count()
        };
        let total = |home: &Path| eventos_de(home).len();
        use crate::tipos::TipoEvento::{Llamada, Reserva, Sesion};
        assert_eq!(total(i.home()), 3, "la completa entra con sus tres eventos");
        assert_eq!(cuenta(i.home(), Llamada), 1);
        assert_eq!(cuenta(i.home(), Reserva), 1);
        assert_eq!(cuenta(i.home(), Sesion), 1);
        // Cortada en tarea-b: entran solo su llamada y su reserva, sin la sesión.
        let cortada = i.vuelta(
            "c.tar.gz",
            "tarea-b",
            Some("plazo"),
            &[],
            &[
                gasto("c1", 10.0, 0.094),
                reserva("c1", 9.0, 0.22),
                sesion("c1", 11.0),
            ],
            &[],
        );
        let r2 = i.importa(&i.pedido_de(&cortada)).expect("la cortada");
        assert!(r2.entro, "{r2:?}");
        assert_eq!(r2.clase, ClaseCorrida::Cortada);
        assert_eq!(total(i.home()), 5, "la cortada suma dos: llamada y reserva");
        assert_eq!(cuenta(i.home(), Llamada), 2);
        assert_eq!(cuenta(i.home(), Reserva), 2);
        assert_eq!(
            cuenta(i.home(), Sesion),
            1,
            "la sesión de la cortada no entra"
        );
    }

    #[test]
    fn importar_corre_sha_distinto_no_entra_y_no_escribe_nada() {
        let i = Importa::nuevo();
        let vuelta = i.vuelta(
            "v.tar.gz",
            "tarea-a",
            None,
            &[fila("f1", "tarea-a", crate::tipos::Estado::Verde)],
            &[gasto("c1", 10.0, 0.5)],
            &[("f1/1-construye.jsonl", "{}\n")],
        );
        let antes = instantanea(i.home());
        let otro = "0".repeat(64);
        let pedido = PedidoImportarCorre {
            sha: otro.clone(),
            ..i.pedido_de(&vuelta)
        };
        match i.importa(&pedido) {
            Err(ErrorOraculo::Infra(mensaje)) => {
                assert!(mensaje.contains("no se importó nada"), "{mensaje}");
                assert!(mensaje.contains(&otro), "{mensaje}");
            }
            otro => panic!("se esperaba Infra, llegó {otro:?}"),
        }
        assert_eq!(instantanea(i.home()), antes);
        let pedido = PedidoImportarCorre {
            sha: "no-hex".into(),
            ..i.pedido_de(&vuelta)
        };
        assert!(matches!(i.importa(&pedido), Err(ErrorOraculo::Uso(_))));
        assert_eq!(instantanea(i.home()), antes);
    }

    #[test]
    fn importar_corre_tarea_fuera_del_manifiesto_no_entra() {
        let i = Importa::nuevo();
        let vuelta = i.vuelta(
            "v.tar.gz",
            "tarea-c",
            None,
            &[fila("f1", "tarea-c", crate::tipos::Estado::Verde)],
            &[],
            &[],
        );
        let antes = instantanea(i.home());
        match i.importa(&i.pedido_de(&vuelta)) {
            Err(ErrorOraculo::Uso(mensaje)) => assert!(mensaje.contains("tarea-c"), "{mensaje}"),
            otro => panic!("se esperaba Uso, llegó {otro:?}"),
        }
        assert_eq!(instantanea(i.home()), antes);
    }

    #[test]
    fn importar_corre_la_misma_vuelta_dos_veces_ya_estaba() {
        let i = Importa::nuevo();
        let vuelta = i.vuelta(
            "v.tar.gz",
            "tarea-a",
            None,
            &[fila("f1", "tarea-a", crate::tipos::Estado::Verde)],
            &[gasto("c1", 10.0, 0.5)],
            &[],
        );
        let pedido = i.pedido_de(&vuelta);
        assert!(i.importa(&pedido).expect("la primera").entro);
        let antes = instantanea(i.home());
        let r = i.importa(&pedido).expect("la segunda no falla");
        assert!(!r.entro, "{r:?}");
        assert_eq!(r.motivo.as_deref(), Some("ya estaba"));
        assert_eq!(instantanea(i.home()), antes);
    }

    #[test]
    fn importar_corre_commit_distinto_no_entra() {
        let i = Importa::nuevo();
        let vuelta = i.vuelta(
            "v.tar.gz",
            "tarea-a",
            None,
            &[fila("f1", "tarea-a", crate::tipos::Estado::Verde)],
            &[],
            &[],
        );
        let antes = instantanea(i.home());
        match importar_corre(i.home(), &i.pedido_de(&vuelta), "otro999") {
            Err(ErrorOraculo::Uso(mensaje)) => {
                assert!(mensaje.contains(COMMIT_LAPTOP), "{mensaje}");
                assert!(mensaje.contains("otro999"), "{mensaje}");
            }
            otro => panic!("se esperaba Uso, llegó {otro:?}"),
        }
        assert_eq!(instantanea(i.home()), antes);
    }

    #[test]
    fn importar_corre_no_imprime_nombres_de_tests() {
        let i = Importa::nuevo();
        let mut f = fila("f1", "tarea-a", crate::tipos::Estado::Rojo);
        f.veredicto.inestables = vec!["oculto:test_secreto_zeta_42".into()];
        let vuelta = i.vuelta("v.tar.gz", "tarea-a", None, &[f], &[], &[]);
        let r = i.importa(&i.pedido_de(&vuelta)).expect("importa");
        let texto = serde_json::to_string(&r).expect("json");
        assert!(!texto.contains("test_secreto_zeta_42"), "{texto}");
        assert!(!texto.contains("oculto:"), "{texto}");
        assert!(!texto.contains("oculto/"), "{texto}");
    }

    #[test]
    fn importar_corre_gate_de_cupo_hace_cortada_aunque_haya_fila() {
        let i = Importa::nuevo();
        let vuelta = i.vuelta(
            "g.tar.gz",
            "tarea-a",
            None,
            &[fila("f1", "tarea-a", crate::tipos::Estado::Verde)],
            &[gate_de_cupo("c1")],
            &[("f1/1-construye.jsonl", "{}\n")],
        );
        let r = i.importa(&i.pedido_de(&vuelta)).expect("importa");
        assert!(r.entro, "{r:?}");
        assert_eq!(r.clase, ClaseCorrida::Cortada);
        assert_eq!(r.veredicto.as_deref(), Some("verde"));
        assert!(ids_de_runs(i.home()).is_empty());
        assert!(!i.home().join("transcripts").exists());
    }

    /// `SinVeredicto` es una respuesta de Root: la vuelta con fila, sin plazo ni cupo agotado, es completa.
    #[test]
    fn importar_corre_sin_veredicto_con_fila_entra_como_completa() {
        let i = Importa::nuevo();
        let vuelta = i.vuelta(
            "sv.tar.gz",
            "tarea-a",
            None,
            &[fila("f1", "tarea-a", crate::tipos::Estado::SinVeredicto)],
            &[gasto("c1", 10.0, 0.5)],
            &[("f1/1-construye.jsonl", "{}\n")],
        );
        let r = i.importa(&i.pedido_de(&vuelta)).expect("importa");
        assert!(r.entro, "{r:?}");
        assert_eq!(r.clase, ClaseCorrida::Completa);
        assert_eq!(r.veredicto.as_deref(), Some("sin_veredicto"));
        assert_eq!(ids_de_runs(i.home()), vec!["f1".to_string()]);
        assert!(i.home().join("transcripts/f1/1-construye.jsonl").is_file());
    }

    /// Sin fila, la vuelta es cortada aunque no tenga plazo ni cupo agotado.
    #[test]
    fn importar_corre_sin_fila_entra_como_cortada() {
        let i = Importa::nuevo();
        let vuelta = i.vuelta(
            "sf.tar.gz",
            "tarea-a",
            None,
            &[],
            &[gasto("c1", 10.0, 0.5)],
            &[],
        );
        let r = i.importa(&i.pedido_de(&vuelta)).expect("importa");
        assert!(r.entro, "{r:?}");
        assert_eq!(r.clase, ClaseCorrida::Cortada);
        assert_eq!(r.veredicto, None);
        assert!(ids_de_runs(i.home()).is_empty());
        assert!(!i.home().join("transcripts").exists());
    }

    /// Plazo vencido: cortada aunque la fila sea verde.
    #[test]
    fn importar_corre_plazo_vencido_con_fila_verde_entra_como_cortada() {
        let i = Importa::nuevo();
        let vuelta = i.vuelta(
            "pv.tar.gz",
            "tarea-a",
            Some("plazo"),
            &[fila("f1", "tarea-a", crate::tipos::Estado::Verde)],
            &[gasto("c1", 10.0, 0.5)],
            &[("f1/1-construye.jsonl", "{}\n")],
        );
        let r = i.importa(&i.pedido_de(&vuelta)).expect("importa");
        assert!(r.entro, "{r:?}");
        assert_eq!(r.clase, ClaseCorrida::Cortada);
        assert!(ids_de_runs(i.home()).is_empty());
        assert!(!i.home().join("transcripts").exists());
    }

    #[test]
    fn importar_corre_vuelta_con_enlace_simbolico_da_uso() {
        let i = Importa::nuevo();
        let meta =
            serde_json::json!({"tarea": "tarea-a", "codigo": 0, "cortada": null}).to_string();
        let vuelta = armar_vuelta(
            i.vueltas.path(),
            "e.tar.gz",
            &meta,
            "",
            "",
            &[],
            &[("liga", "/etc/hosts")],
            &[],
        );
        match i.importa(&i.pedido_de(&vuelta)) {
            Err(ErrorOraculo::Uso(mensaje)) => assert!(mensaje.contains("liga"), "{mensaje}"),
            otro => panic!("se esperaba Uso, llegó {otro:?}"),
        }
        assert!(instantanea(i.home()).is_empty());
    }

    #[test]
    fn id_de_carpeta_valido_rechaza_nul() {
        assert!(!id_de_carpeta_valido("a\0b"));
        assert!(!id_de_carpeta_valido("\0"));
        assert!(id_de_carpeta_valido("f1"));
    }

    #[test]
    fn importar_corre_id_con_nul_da_uso_y_no_escribe_nada() {
        let i = Importa::nuevo();
        let vuelta = i.vuelta(
            "nul.tar.gz",
            "tarea-a",
            None,
            &[fila("a\0b", "tarea-a", crate::tipos::Estado::Verde)],
            &[gasto("c1", 10.0, 0.5)],
            &[],
        );
        match i.importa(&i.pedido_de(&vuelta)) {
            Err(ErrorOraculo::Uso(mensaje)) => assert!(mensaje.contains("carpeta"), "{mensaje}"),
            otro => panic!("se esperaba Uso, llegó {otro:?}"),
        }
        assert!(instantanea(i.home()).is_empty());
    }

    #[test]
    fn copiar_privado_no_escribe_a_traves_de_un_enlace_simbolico() {
        let dir = tempfile::tempdir().expect("dir");
        let origen = dir.path().join("origen");
        fs::write(&origen, "nuevo\n").expect("origen");
        let objetivo = dir.path().join("objetivo");
        fs::write(&objetivo, "original\n").expect("objetivo");
        let destino = dir.path().join("destino");
        symlink(&objetivo, &destino).expect("enlace");
        assert!(copiar_privado(&origen, &destino).is_err());
        assert_eq!(fs::read_to_string(&objetivo).expect("lee"), "original\n");
    }

    /// Importa la vuelta completa de `tarea-a` (fila f1, un gasto, un transcript) y devuelve su ruta.
    fn importa_completa_f1(i: &Importa) -> PathBuf {
        let vuelta = vuelta_completa(i, "v1.tar.gz", &[gasto("c1", 10.0, 0.5)]);
        assert!(i.importa(&i.pedido_de(&vuelta)).expect("la completa").entro);
        vuelta
    }

    #[test]
    fn importar_corre_despues_de_anular_entra_otra_completa_de_la_misma_tarea_y_pasada() {
        let i = Importa::nuevo();
        importa_completa_f1(&i);
        anular_corre(i.home(), "tarea-a", 2, "la vuelta usó el tarea.toml viejo").expect("anula");
        let v2 = i.vuelta(
            "v2.tar.gz",
            "tarea-a",
            None,
            &[fila("f2", "tarea-a", crate::tipos::Estado::Verde)],
            &[gasto("c2", 20.0, 0.25)],
            &[("f2/1-construye.jsonl", "{}\n")],
        );
        let r = i.importa(&i.pedido_de(&v2)).expect("la nueva completa");
        assert!(r.entro, "{r:?}");
        assert_eq!(r.motivo, None);
        assert_eq!(r.clase, ClaseCorrida::Completa);
        assert_eq!(
            ids_de_runs(i.home()),
            vec!["f1".to_string(), "f2".to_string()]
        );
        let entradas = &registro_de(i.home()).pasadas["2"]["tarea-a"];
        let marcas: Vec<(ClaseCorrida, bool)> = entradas
            .iter()
            .map(|e| (e.clase, e.anulacion.is_some()))
            .collect();
        assert_eq!(
            marcas,
            vec![
                (ClaseCorrida::Completa, true),
                (ClaseCorrida::Completa, false)
            ]
        );
    }

    #[test]
    fn anular_corre_deja_la_entrada_en_el_registro_con_motivo_y_hora() {
        let i = Importa::nuevo();
        let vuelta = importa_completa_f1(&i);
        let filas_antes = ids_de_runs(i.home());
        let eventos_antes = eventos_de(i.home()).len();
        let ts_antes = crate::observe::ahora().0;
        let r = anular_corre(i.home(), "tarea-a", 2, "  tarea.toml viejo  ").expect("anula");
        let ts_despues = crate::observe::ahora().0;
        assert_eq!(r.id, "f1");
        assert_eq!(
            ids_de_runs(i.home()),
            filas_antes,
            "la fila de runs.jsonl sigue"
        );
        assert_eq!(
            eventos_de(i.home()).len(),
            eventos_antes,
            "los eventos siguen"
        );
        assert!(
            i.home().join("transcripts/f1/1-construye.jsonl").is_file(),
            "el transcript sigue"
        );
        let entrada = &registro_de(i.home()).pasadas["2"]["tarea-a"][0];
        assert_eq!(entrada.id, "f1");
        assert_eq!(entrada.sha, sha_de(&vuelta));
        assert_eq!(entrada.clase, ClaseCorrida::Completa);
        let anulacion = entrada
            .anulacion
            .as_ref()
            .expect("la entrada queda anulada");
        assert_eq!(anulacion.motivo, "tarea.toml viejo");
        assert!(
            anulacion.ts >= ts_antes && anulacion.ts <= ts_despues,
            "{anulacion:?}"
        );
    }

    #[test]
    fn registro_sin_anulacion_se_escribe_como_antes_y_el_viejo_sigue_leyendo() {
        let viejo = r#"{"pasadas":{"2":{"tarea-a":[{"sha":"abc","clase":"completa","id":"f1"}]}}}"#;
        let registro: Registro = serde_json::from_str(viejo).expect("el registro viejo se lee");
        assert_eq!(registro.pasadas["2"]["tarea-a"][0].anulacion, None);
        let nuevo = serde_json::to_value(&registro).expect("serializa");
        let esperado: Value = serde_json::from_str(viejo).expect("json");
        assert_eq!(nuevo, esperado);
        assert!(
            !serde_json::to_string(&registro)
                .expect("texto")
                .contains("anulacion")
        );
    }

    #[test]
    fn anular_corre_sin_motivo_es_error_de_uso() {
        let i = Importa::nuevo();
        importa_completa_f1(&i);
        let antes = instantanea(i.home());
        for motivo in ["", "   "] {
            match anular_corre(i.home(), "tarea-a", 2, motivo) {
                Err(ErrorOraculo::Uso(_)) => {}
                otro => panic!("con motivo {motivo:?} se esperaba Uso, llegó {otro:?}"),
            }
        }
        assert_eq!(instantanea(i.home()), antes);
        // Con el mismo corte y un motivo real, sí anula: el Uso era por el motivo.
        anular_corre(i.home(), "tarea-a", 2, "motivo real").expect("con motivo sí anula");
    }

    #[test]
    fn anular_corre_sin_corrida_completa_es_error_de_uso() {
        let i = Importa::nuevo();
        // Sin registro no hay nada que anular.
        assert!(matches!(
            anular_corre(i.home(), "tarea-a", 2, "motivo"),
            Err(ErrorOraculo::Uso(_))
        ));
        assert!(instantanea(i.home()).is_empty());
        // Solo una cortada: tampoco es anulable.
        let cortada = i.vuelta(
            "c.tar.gz",
            "tarea-a",
            Some("plazo"),
            &[],
            &[gasto("c1", 10.0, 0.5)],
            &[],
        );
        i.importa(&i.pedido_de(&cortada)).expect("la cortada entra");
        let antes = instantanea(i.home());
        assert!(matches!(
            anular_corre(i.home(), "tarea-a", 2, "motivo"),
            Err(ErrorOraculo::Uso(_))
        ));
        assert_eq!(instantanea(i.home()), antes);
        // Una completa ya anulada no se anula otra vez.
        let completa = i.vuelta(
            "v.tar.gz",
            "tarea-a",
            None,
            &[fila("f1", "tarea-a", crate::tipos::Estado::Verde)],
            &[],
            &[],
        );
        i.importa(&i.pedido_de(&completa))
            .expect("la completa entra");
        anular_corre(i.home(), "tarea-a", 2, "primera").expect("anula la completa");
        let antes = instantanea(i.home());
        assert!(matches!(
            anular_corre(i.home(), "tarea-a", 2, "segunda"),
            Err(ErrorOraculo::Uso(_))
        ));
        assert_eq!(instantanea(i.home()), antes);
    }

    #[test]
    fn anular_corre_dice_tarea_pasada_id_y_motivo() {
        let i = Importa::nuevo();
        importa_completa_f1(&i);
        let r = anular_corre(i.home(), "tarea-a", 2, "rompe el oculto").expect("anula");
        assert_eq!(
            r,
            ResumenAnularCorre {
                tarea: "tarea-a".into(),
                pasada: 2,
                id: "f1".into(),
                motivo: "rompe el oculto".into(),
            }
        );
        let json = serde_json::to_value(&r).expect("json");
        assert_eq!(json["tarea"], "tarea-a");
        assert_eq!(json["pasada"], 2);
        assert_eq!(json["id"], "f1");
        assert_eq!(json["motivo"], "rompe el oculto");
    }

    #[test]
    fn importar_corre_vuelta_anulada_con_el_mismo_sha_sigue_ya_estaba() {
        let i = Importa::nuevo();
        let vuelta = importa_completa_f1(&i);
        anular_corre(i.home(), "tarea-a", 2, "motivo").expect("anula");
        let antes = instantanea(i.home());
        let r = i.importa(&i.pedido_de(&vuelta)).expect("no falla");
        assert!(!r.entro, "{r:?}");
        assert_eq!(r.motivo.as_deref(), Some("ya estaba"));
        assert_eq!(instantanea(i.home()), antes);
    }

    /// Vuelta completa de `tarea-a` con la fila f1, un gasto y un transcript. Para los reintentos.
    fn vuelta_completa(i: &Importa, nombre: &str, eventos: &[Evento]) -> PathBuf {
        i.vuelta(
            nombre,
            "tarea-a",
            None,
            &[fila("f1", "tarea-a", crate::tipos::Estado::Verde)],
            eventos,
            &[("f1/1-construye.jsonl", "{}\n")],
        )
    }

    #[test]
    fn importar_corre_reintento_tras_fallar_la_copia_no_duplica_la_fila() {
        let i = Importa::nuevo();
        let vuelta = vuelta_completa(&i, "v.tar.gz", &[gasto("c1", 10.0, 0.5)]);
        let pedido = i.pedido_de(&vuelta);
        // Un archivo en `transcripts` hace fallar la carpeta de la copia, después de la fila en el orden viejo.
        fs::write(i.home().join("transcripts"), "estorbo\n").expect("estorbo");
        assert!(i.importa(&pedido).is_err(), "el primer intento debe fallar");
        fs::remove_file(i.home().join("transcripts")).expect("quita el estorbo");
        let r = i.importa(&pedido).expect("el reintento");
        assert!(r.entro, "{r:?}");
        assert_eq!(ids_de_runs(i.home()), vec!["f1".to_string()]);
        assert!(i.home().join("transcripts/f1/1-construye.jsonl").is_file());
        let registro = registro_de(i.home());
        assert_eq!(registro.pasadas["2"]["tarea-a"].len(), 1);
        assert_eq!(eventos_de(i.home()).len(), 1);
    }

    #[test]
    fn importar_corre_fallo_despues_de_los_eventos_el_reintento_no_los_duplica() {
        let i = Importa::nuevo();
        let vuelta = vuelta_completa(
            &i,
            "v.tar.gz",
            &[gasto("c1", 10.0, 0.5), sesion("c1", 11.0)],
        );
        let pedido = i.pedido_de(&vuelta);
        // `runs.jsonl` como carpeta: la fila no se escribe, pero los eventos ya quedaron.
        fs::create_dir(i.home().join("runs.jsonl")).expect("estorbo");
        assert!(i.importa(&pedido).is_err(), "el primer intento debe fallar");
        assert_eq!(
            eventos_de(i.home()).len(),
            2,
            "los eventos ya estaban escritos"
        );
        fs::remove_dir(i.home().join("runs.jsonl")).expect("quita el estorbo");
        let r = i.importa(&pedido).expect("el reintento");
        assert!(r.entro, "{r:?}");
        let eventos = eventos_de(i.home());
        assert_eq!(eventos.len(), 2, "{eventos:?}");
        assert_eq!(ids_de_runs(i.home()), vec!["f1".to_string()]);
    }

    #[test]
    fn importar_corre_evento_con_misma_corrida_ts_y_tipo_no_entra_dos_veces() {
        let ev = gasto("c1", 10.0, 0.5);
        assert!(pendientes_de(std::slice::from_ref(&ev), std::slice::from_ref(&ev)).is_empty());
        assert_eq!(pendientes_de(&[], &[ev.clone(), ev.clone()]).len(), 1);
    }

    #[test]
    fn importar_corre_mismo_ts_y_corrida_con_tipo_distinto_entran_los_dos() {
        let llamada = gasto("c1", 10.0, 0.5);
        let sesion_mismo_ts = Evento {
            tipo: crate::tipos::TipoEvento::Sesion,
            ..llamada.clone()
        };
        let pendientes = pendientes_de(
            std::slice::from_ref(&llamada),
            std::slice::from_ref(&sesion_mismo_ts),
        );
        assert_eq!(pendientes.len(), 1, "{pendientes:?}");
        assert_eq!(pendientes_de(&[], &[llamada, sesion_mismo_ts]).len(), 2);
    }

    #[test]
    fn importar_corre_transcripts_ya_copiados_e_iguales_se_aceptan() {
        let i = Importa::nuevo();
        let vuelta = vuelta_completa(&i, "v.tar.gz", &[gasto("c1", 10.0, 0.5)]);
        // Quedó de un intento que se cortó después de copiar los transcripts.
        let previo = i.home().join("transcripts/f1");
        fs::create_dir_all(&previo).expect("previo");
        fs::write(previo.join("1-construye.jsonl"), "{}\n").expect("previo");
        let r = i.importa(&i.pedido_de(&vuelta)).expect("entra");
        assert!(r.entro, "{r:?}");
        assert_eq!(ids_de_runs(i.home()), vec!["f1".to_string()]);
        assert_eq!(registro_de(i.home()).pasadas["2"]["tarea-a"].len(), 1);
        assert_eq!(
            fs::read_to_string(previo.join("1-construye.jsonl")).expect("lee"),
            "{}\n"
        );
    }

    #[test]
    fn importar_corre_transcripts_distintos_frenan_antes_de_escribir() {
        let i = Importa::nuevo();
        let vuelta = vuelta_completa(&i, "v.tar.gz", &[gasto("c1", 10.0, 0.5)]);
        let previo = i.home().join("transcripts/f1");
        fs::create_dir_all(&previo).expect("previo");
        fs::write(previo.join("1-construye.jsonl"), "otro contenido\n").expect("previo");
        let antes = instantanea(i.home());
        match i.importa(&i.pedido_de(&vuelta)) {
            Err(ErrorOraculo::Infra(mensaje)) => {
                assert!(
                    mensaje.contains("ya existe transcripts/f1 en la laptop"),
                    "{mensaje}"
                );
                assert!(mensaje.contains("no se importó nada"), "{mensaje}");
            }
            otro => panic!("se esperaba Infra, llegó {otro:?}"),
        }
        assert_eq!(instantanea(i.home()), antes);
    }

    #[test]
    fn importar_corre_copia_a_medias_previa_se_borra_y_no_queda_parcial() {
        let i = Importa::nuevo();
        let vuelta = vuelta_completa(&i, "v.tar.gz", &[gasto("c1", 10.0, 0.5)]);
        let parcial = i.home().join("transcripts/f1.parcial");
        fs::create_dir_all(&parcial).expect("parcial");
        fs::write(parcial.join("basura.jsonl"), "a medias\n").expect("parcial");
        let r = i.importa(&i.pedido_de(&vuelta)).expect("entra");
        assert!(r.entro, "{r:?}");
        assert!(!parcial.exists(), "no queda transcripts/f1.parcial");
        assert_eq!(
            fs::read_to_string(i.home().join("transcripts/f1/1-construye.jsonl")).expect("copiado"),
            "{}\n"
        );
    }

    // ----- paridad de la calibración de corre con la laptop -----

    /// Fila de calibración de `tarea` en `dimension`, medida con `hash` y la huella actual de la dimensión.
    fn fila_cal(
        tarea: &str,
        dimension: Dimension,
        hash: &str,
        inyecciones: u32,
        sensibilidad: Option<f32>,
        ts: f64,
    ) -> FilaCal {
        serde_json::from_value(serde_json::json!({
            "tarea": tarea,
            "dimension": dimension,
            "n": inyecciones + 16,
            "defectos": inyecciones,
            "limpios": 16,
            "semilla": 42,
            "ts": ts,
            "sensibilidad": sensibilidad,
            "especificidad": 1.0,
            "huella": cal::huella_de(dimension),
            "tarea_hash": hash,
            "inyecciones_distintas": inyecciones,
        }))
        .expect("fila de calibración válida")
    }

    /// Escribe `calibracion.json` en `home`: tres tareas en las 9 dimensiones.
    /// `tarea-a` tiene una fila vieja con 16 inyecciones y otra más reciente sin inyecciones.
    /// `tarea-b` y `tarea-c` detectan las 16 inyecciones.
    fn escribe_calibracion_de_tres(e: &Escenario) {
        let mut filas = Vec::new();
        for dimension in TODAS_LAS_DIMENSIONES {
            let hash_a = hash_de(e.home.path(), "tarea-a");
            filas.push(fila_cal(
                "tarea-a",
                dimension,
                &hash_a,
                16,
                Some(1.0),
                1000.0,
            ));
            filas.push(fila_cal("tarea-a", dimension, &hash_a, 0, None, 2000.0));
            for tarea in ["tarea-b", "tarea-c"] {
                let hash = hash_de(e.home.path(), tarea);
                filas.push(fila_cal(tarea, dimension, &hash, 16, Some(1.0), 1000.0));
            }
        }
        let calibracion = Calibraciones {
            v: cal::VERSION,
            filas,
        };
        e.escribe(
            "calibracion.json",
            &serde_json::to_string(&calibracion).expect("serializa"),
        );
    }

    /// Hash del `tarea.toml` de `tarea` en `home`, como lo calcula la calibración.
    fn hash_de(home: &Path, tarea: &str) -> String {
        let bytes = fs::read(home.join("oraculos").join(tarea).join("tarea.toml")).expect("toml");
        calcular_hash(&bytes)
    }

    /// Escenario con `tarea.toml` en las tres tareas y su calibración. Empaqueta solo `tarea-a`.
    fn paquete_de_tres(e: &Escenario) -> tempfile::TempDir {
        for tarea in ["tarea-a", "tarea-b", "tarea-c"] {
            e.oraculo(tarea, "tarea.toml", &format!("id = \"{tarea}\"\n"));
        }
        escribe_calibracion_de_tres(e);
        let resumen = e.empaqueta(&e.pedido(&["tarea-a"])).expect("empaqueta");
        extraer(&resumen.salida)
    }

    #[test]
    fn corre_paridad_con_tres_tareas_es_igual_a_la_laptop_en_las_9_dimensiones() {
        let e = Escenario::nuevo();
        let extraido = paquete_de_tres(&e);
        let laptop = e.home.path();
        let paquete = extraido.path().join("root-home");
        let cal_laptop = Calibraciones::cargar(laptop).expect("calibración de la laptop");
        let cal_paquete = Calibraciones::cargar(&paquete).expect("calibración del paquete");
        let hash_laptop = hash_de(laptop, "tarea-a");
        let hash_paquete = hash_de(&paquete, "tarea-a");
        assert_eq!(TODAS_LAS_DIMENSIONES.len(), 9);
        for dimension in TODAS_LAS_DIMENSIONES {
            assert_eq!(
                cal_laptop.version_en(laptop, "tarea-a", &hash_laptop, dimension),
                cal_paquete.version_en(&paquete, "tarea-a", &hash_paquete, dimension),
                "dimensión {dimension:?}"
            );
        }
    }

    #[test]
    fn corre_paridad_falla_si_falta_un_tarea_toml_en_la_carpeta_de_trabajo() {
        let e = Escenario::nuevo();
        let extraido = paquete_de_tres(&e);
        let paquete = extraido.path().join("root-home");
        fs::remove_file(paquete.join("oraculos/tarea-b/tarea.toml")).expect("borra");
        let mensaje = match comparar_calibracion(e.home.path(), &paquete, &["tarea-a".to_string()])
        {
            Err(ErrorOraculo::Uso(mensaje)) => mensaje,
            otro => panic!("se esperaba Uso, llegó {otro:?}"),
        };
        assert!(mensaje.contains("tarea-a"), "{mensaje}");
        assert!(mensaje.contains("Funciona"), "{mensaje}");
    }

    #[test]
    fn corre_paridad_tarea_con_cero_inyecciones_calibra_en_el_paquete_si_otra_tarea_tiene_un_defecto()
     {
        let e = Escenario::nuevo();
        let extraido = paquete_de_tres(&e);
        let paquete = extraido.path().join("root-home");
        let cal_paquete = Calibraciones::cargar(&paquete).expect("calibración del paquete");
        let hash = hash_de(&paquete, "tarea-a");
        let version = cal_paquete.version_en(&paquete, "tarea-a", &hash, Dimension::Funciona);
        assert!(version.defectos >= 1, "{version:?}");
        let juez = cal::tiene_items_de_juez(Dimension::Funciona);
        let cal_laptop = Calibraciones::cargar(e.home.path()).expect("calibración de la laptop");
        let hash_laptop = hash_de(e.home.path(), "tarea-a");
        let version_laptop =
            cal_laptop.version_en(e.home.path(), "tarea-a", &hash_laptop, Dimension::Funciona);
        assert!(version.calibrada(juez), "{version:?}");
        assert_eq!(version.calibrada(juez), version_laptop.calibrada(juez));
    }

    #[test]
    fn corre_paridad_sin_calibracion_json_es_igual() {
        let e = Escenario::nuevo();
        e.oraculo("tarea-a", "tarea.toml", "id = \"tarea-a\"\n");
        let resumen = e.empaqueta(&e.pedido(&["tarea-a"])).expect("empaqueta");
        let extraido = extraer(&resumen.salida);
        let paridad = comparar_calibracion(
            e.home.path(),
            &extraido.path().join("root-home"),
            &["tarea-a".to_string()],
        )
        .expect("paridad");
        assert_eq!(
            paridad,
            ParidadCorre {
                tareas: 1,
                dimensiones: 9
            }
        );
    }

    #[test]
    fn corre_paridad_sin_tarea_toml_usa_hash_vacio_y_no_falla() {
        let e = Escenario::nuevo();
        let resumen = e.empaqueta(&e.pedido(&["tarea-a"])).expect("empaqueta");
        let extraido = extraer(&resumen.salida);
        let paridad = comparar_calibracion(
            e.home.path(),
            &extraido.path().join("root-home"),
            &["tarea-a".to_string()],
        )
        .expect("paridad");
        assert_eq!(paridad.tareas, 1);
    }

    #[test]
    fn corre_empaquetado_devuelve_la_paridad_con_n_tareas_y_9_dimensiones() {
        let e = Escenario::nuevo();
        e.oraculo("tarea-a", "tarea.toml", "id = \"tarea-a\"\n");
        let (resumen, paridad) = empaquetar_corre_con_paridad(
            e.home.path(),
            e.raiz.path(),
            "abc123",
            &e.pedido(&["tarea-a"]),
            &Falso,
            &DobleOraculo,
        )
        .expect("empaqueta");
        assert_eq!(resumen.trabajos, 1);
        assert_eq!(
            paridad,
            ParidadCorre {
                tareas: 1,
                dimensiones: 9
            }
        );
    }
}

/// Tests de los guiones de Colab: `corre-runtime.py` y `preparar-corre.sh`.
/// Usan Python y bash reales, con programas falsos. Ningún test toca /run, /usr ni /root del host.
#[cfg(test)]
mod runtime {
    use crate::prueba_ejecutable::escribir_ejecutable;
    use std::collections::BTreeMap;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};

    const CORRE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tools/colab/corre-runtime.py");
    const PREPARAR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tools/colab/preparar-corre.sh");

    /// Valores falsos. Solo llegan al hijo por `Command::env`, nunca al shell del test.
    const CLAVE: &str = "sk-falso-clave-0001";
    const CUPO: &str = "tok-falso-cupo-0002";

    /// r00t falso. `REGISTRO` y `COMPORTAMIENTO` se cambian antes de escribirlo.
    /// Anota la tarea (`$3`, después de `corre --tarea`) y deja una fila en runs y eventos.
    const R00T_BASE: &str = r#"#!/bin/sh
tarea="$3"
echo "$tarea" >> 'REGISTRO'
mkdir -p "$ROOT_HOME/transcripts/run-$tarea"
echo "turno de $tarea" > "$ROOT_HOME/transcripts/run-$tarea/turno.txt"
echo "{\"tarea\":\"$tarea\"}" >> "$ROOT_HOME/runs.jsonl"
echo "{\"evento\":\"$tarea\"}" >> "$ROOT_HOME/eventos.jsonl"
COMPORTAMIENTO
"#;

    const VERSIONES_OK: &str = "CLAUDE_VERSION=2.1.5\nRUST_VERSION=1.91.0\nNODE_VERSION=22.11.0\n";

    /// Nombre del tarball de node 22.11.0 para linux x64, como lo publica nodejs.org.
    const TARBALL_NODE: &str = "node-v22.11.0-linux-x64.tar.xz";

    /// Id de imagen falso que trae el manifiesto de prueba.
    const IMAGEN_ID: &str = "sha256:imagen-prueba";

    fn bash_disponible() -> bool {
        Command::new("bash")
            .arg("-c")
            .arg("exit 0")
            .status()
            .is_ok_and(|s| s.success())
    }

    fn python_disponible() -> bool {
        Command::new("python3")
            .arg("-c")
            .arg("pass")
            .status()
            .is_ok_and(|s| s.success())
    }

    /// Falla con la causa clara si el guion no existe.
    fn falta_guion(ruta: &str) {
        assert!(Path::new(ruta).is_file(), "falta el guion {ruta}");
    }

    fn texto(salida: &Output) -> String {
        format!(
            "{}{}",
            String::from_utf8_lossy(&salida.stdout),
            String::from_utf8_lossy(&salida.stderr)
        )
    }

    /// Lee todos los archivos de un árbol y los une en un texto.
    fn texto_de_arbol(dir: &Path) -> String {
        let mut salida = String::new();
        for entrada in fs::read_dir(dir).expect("lee carpeta") {
            let ruta = entrada.expect("entrada").path();
            if ruta.is_dir() {
                salida.push_str(&texto_de_arbol(&ruta));
            } else {
                salida.push_str(&fs::read_to_string(&ruta).unwrap_or_default());
            }
        }
        salida
    }

    /// Paquete falso, ROOT_HOME falso, token en un temporal, archivo del token original (con
    /// `CUPO`) y r00t falso.
    struct Corrida {
        raiz: tempfile::TempDir,
        paquete: PathBuf,
        home: PathBuf,
        token: PathBuf,
        archivo: PathBuf,
        r00t: PathBuf,
        fuera: PathBuf,
    }

    impl Corrida {
        fn nueva(tareas: &[&str]) -> Self {
            let raiz = tempfile::tempdir().expect("raíz temporal");
            let c = Corrida {
                paquete: raiz.path().join("paquete"),
                home: raiz.path().join("home"),
                token: raiz.path().join("token"),
                archivo: raiz.path().join("content-root-token"),
                r00t: raiz.path().join("r00t"),
                fuera: raiz.path().join("fuera"),
                raiz,
            };
            for dir in [&c.paquete, &c.home, &c.fuera] {
                fs::create_dir_all(dir).expect("crea carpeta");
            }
            fs::write(&c.archivo, CUPO).expect("escribe el archivo del token");
            let lista: Vec<String> = tareas.iter().map(|t| format!("\"{t}\"")).collect();
            let manifiesto = format!(
                "{{\"v\":1,\"tipo\":\"corre\",\"pasada\":1,\"config\":\"cfg\",\"imagen_id\":\"{IMAGEN_ID}\",\"tareas\":[{}],\"plugins\":{{}},\"archivos\":{{}}}}\n",
                lista.join(",")
            );
            fs::write(c.paquete.join("manifiesto.json"), manifiesto).expect("escribe manifiesto");
            c
        }

        /// Escribe el r00t falso. `comportamiento` es código de shell que corre tras anotar la tarea.
        fn r00t_falso(&self, comportamiento: &str) {
            let texto = R00T_BASE
                .replace(
                    "REGISTRO",
                    &self.fuera.join("registro").display().to_string(),
                )
                .replace("COMPORTAMIENTO", comportamiento);
            escribir_ejecutable(&self.r00t, &texto);
        }

        /// Tareas que el r00t falso recibió, en orden.
        fn registro(&self) -> Vec<String> {
            fs::read_to_string(self.fuera.join("registro"))
                .unwrap_or_default()
                .lines()
                .map(String::from)
                .collect()
        }

        fn correr(&self, plazo: &str) -> Output {
            self.correr_con(plazo, &[])
        }

        /// Corre el guion. `extra` se aplica al final y puede pisar cualquier variable.
        fn correr_con(&self, plazo: &str, extra: &[(&str, &str)]) -> Output {
            Command::new("python3")
                .arg("-I")
                .arg(CORRE)
                .arg(&self.paquete)
                .current_dir(self.raiz.path())
                .env("ROOT_CORRE_R00T", &self.r00t)
                .env("ROOT_CORRE_HOME", &self.home)
                .env("ROOT_CORRE_TOKEN", &self.token)
                .env("ROOT_CORRE_PLAZO_S", plazo)
                .env("ROOT_TOKEN_ARCHIVO", &self.archivo)
                .env("DEEPSEEK_API_KEY", CLAVE)
                .env_remove("ROOT_TOKEN_CUPO")
                .env_remove("ROOT_CORRE_HOME_USUARIO")
                .envs(extra.iter().copied())
                .output()
                .expect("lanza python3")
        }

        fn escribir_hecho(&self, tarea: &str, codigo: i64) {
            let dir = self.paquete.join("hechos");
            fs::create_dir_all(&dir).expect("crea hechos");
            let texto = format!(
                "{{\"codigo\":{codigo},\"sha\":\"previo\",\"inicio\":\"previo\",\"fin\":\"previo\"}}"
            );
            fs::write(dir.join(format!("{tarea}.json")), texto).expect("escribe hecho");
        }

        fn estado(&self) -> serde_json::Value {
            let texto = fs::read_to_string(self.paquete.join("estado.json")).expect("estado.json");
            serde_json::from_str(&texto).expect("estado.json es JSON")
        }

        fn hecho(&self, tarea: &str) -> serde_json::Value {
            let texto = fs::read_to_string(self.paquete.join(format!("hechos/{tarea}.json")))
                .expect("hecho");
            serde_json::from_str(&texto).expect("hecho es JSON")
        }

        fn vuelta(&self, tarea: &str) -> PathBuf {
            self.paquete.join(format!("vuelta-{tarea}.tar.gz"))
        }

        /// Extrae la vuelta de una tarea en una carpeta del temporal y devuelve su ruta.
        fn extraer(&self, tarea: &str) -> PathBuf {
            let destino = self.raiz.path().join(format!("extraida-{tarea}"));
            fs::create_dir_all(&destino).expect("crea destino");
            let estado = Command::new("tar")
                .arg("-xzf")
                .arg(self.vuelta(tarea))
                .arg("-C")
                .arg(&destino)
                .status()
                .expect("lanza tar");
            assert!(estado.success(), "tar no abre la vuelta de {tarea}");
            destino
        }

        /// HOME de usuario del r00t hijo, dentro del temporal. Nunca toca /srv.
        fn usuario(&self) -> PathBuf {
            self.raiz.path().join("usuario")
        }

        /// Corre con ROOT_CORRE_HOME_USUARIO apuntando al temporal.
        fn correr_aislado(&self, plazo: &str) -> Output {
            let usuario = self.usuario();
            fs::create_dir_all(&usuario).expect("crea HOME de usuario");
            let ruta = usuario.to_str().expect("ruta en UTF-8");
            self.correr_con(plazo, &[("ROOT_CORRE_HOME_USUARIO", ruta)])
        }

        /// Repo falso en el HOME de usuario, con id `corrida-x`. Tiene un commit inicial, un
        /// cambio sin commit en a.txt y un target/ con un archivo. Devuelve su carpeta.
        fn repo_falso(&self) -> PathBuf {
            let repo = self.usuario().join(".cache/root/corridas/corrida-x/repo");
            fs::create_dir_all(&repo).expect("crea el repo falso");
            git(&repo, &["init", "-q"]);
            fs::write(repo.join("a.txt"), "base\n").expect("escribe a.txt");
            git(&repo, &["add", "a.txt"]);
            git(&repo, &["commit", "-q", "-m", "inicial"]);
            fs::write(repo.join("a.txt"), "base\ncambio\n").expect("cambia a.txt");
            fs::create_dir_all(repo.join("target")).expect("crea target");
            fs::write(repo.join("target/salida.bin"), "binario-falso").expect("escribe target");
            repo
        }
    }

    /// Corre git con identidad falsa. Falla el test si git no sale bien.
    fn git(dir: &Path, args: &[&str]) {
        let estado = Command::new("git")
            .args(["-c", "user.email=a@b", "-c", "user.name=t"])
            .args(["-c", "commit.gpgsign=false", "-C"])
            .arg(dir)
            .args(args)
            .status()
            .expect("lanza git");
        assert!(estado.success(), "git falló en {}", dir.display());
    }

    fn git_disponible() -> bool {
        Command::new("git")
            .arg("--version")
            .status()
            .is_ok_and(|s| s.success())
    }

    /// Salida de `git status --porcelain`.
    fn porcelain(dir: &Path) -> String {
        let salida = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["status", "--porcelain"])
            .output()
            .expect("lanza git");
        assert!(salida.status.success(), "git status falló");
        String::from_utf8_lossy(&salida.stdout).into_owned()
    }

    /// Todos los archivos de .git con su contenido. Sirve para ver si el repo cambió.
    fn snapshot_git(git_dir: &Path) -> BTreeMap<String, Vec<u8>> {
        fn recorre(dir: &Path, base: &Path, mapa: &mut BTreeMap<String, Vec<u8>>) {
            for entrada in fs::read_dir(dir).expect("lee .git") {
                let ruta = entrada.expect("entrada").path();
                if ruta.is_dir() {
                    recorre(&ruta, base, mapa);
                } else {
                    let rel = ruta.strip_prefix(base).expect("ruta relativa");
                    let datos = fs::read(&ruta).expect("lee archivo de .git");
                    mapa.insert(rel.display().to_string(), datos);
                }
            }
        }
        let mut mapa = BTreeMap::new();
        recorre(git_dir, git_dir, &mut mapa);
        mapa
    }

    /// Fila de runs.jsonl con el id de la corrida. El r00t falso la agrega tras anotar la tarea.
    const FILA_CON_ID: &str =
        r#"printf '{"tarea":"%s","id":"corrida-x"}\n' "$tarea" >> "$ROOT_HOME/runs.jsonl""#;

    /// Deja un .stderr nuevo en registros/ de la tarea. El texto es falso.
    const REGISTRO_NUEVO: &str = r#"mkdir -p "$ROOT_HOME/oraculos/$tarea/registros"
printf 'error falso\n' > "$ROOT_HOME/oraculos/$tarea/registros/oculto-1.stderr""#;

    /// vuelta.json de una vuelta extraída.
    fn meta_de(extraida: &Path) -> serde_json::Value {
        let texto = fs::read_to_string(extraida.join("vuelta.json")).expect("vuelta.json");
        serde_json::from_str(&texto).expect("vuelta.json es JSON")
    }

    /// Lee el valor "registros" de vuelta.json en una vuelta extraída.
    fn registros_en_meta(extraida: &Path) -> serde_json::Value {
        meta_de(extraida)["registros"].clone()
    }

    /// Bytes pseudoaleatorios (xorshift). zlib casi no los comprime, así el diff binario pesa lo mismo.
    fn datos_poco_compresibles(n: usize) -> Vec<u8> {
        let mut estado: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut salida = Vec::with_capacity(n + 8);
        while salida.len() < n {
            estado ^= estado << 13;
            estado ^= estado >> 7;
            estado ^= estado << 17;
            salida.extend_from_slice(&estado.to_le_bytes());
        }
        salida.truncate(n);
        salida
    }

    #[test]
    fn corre_runtime_vuelta_trae_registros_nuevos_en_oculto() {
        if !python_disponible() {
            eprintln!(
                "sin python3: se saltea corre_runtime_vuelta_trae_registros_nuevos_en_oculto"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        c.r00t_falso(&format!("{REGISTRO_NUEVO}\n{FILA_CON_ID}"));
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let extraida = c.extraer("t1");
        let contenido = fs::read_to_string(extraida.join("oculto/registros/oculto-1.stderr"))
            .unwrap_or_default();
        assert!(
            contenido == "error falso\n",
            "el .stderr nuevo no llegó a oculto/registros/"
        );
        assert_eq!(registros_en_meta(&extraida), 1);
    }

    #[test]
    fn corre_runtime_vuelta_no_trae_registros_viejos() {
        if !python_disponible() {
            eprintln!("sin python3: se saltea corre_runtime_vuelta_no_trae_registros_viejos");
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        // El .stderr viejo ya existe antes de correr. No debe entrar en la vuelta.
        let registros = c.home.join("oraculos/t1/registros");
        fs::create_dir_all(&registros).expect("crea registros");
        fs::write(registros.join("viejo.stderr"), "error viejo\n").expect("escribe el viejo");
        c.r00t_falso(FILA_CON_ID);
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let extraida = c.extraer("t1");
        assert!(
            !extraida.join("oculto/registros/viejo.stderr").exists(),
            "un .stderr viejo no debe entrar en la vuelta"
        );
    }

    /// Topes de la vuelta. Iguales a los del guion.
    const TOPE_REGISTRO: usize = 1024 * 1024;
    const TOPE_DIFF: u64 = 50 * 1024 * 1024;

    #[test]
    fn corre_runtime_registro_de_2_mib_entra_truncado_con_su_tamano() {
        if !python_disponible() {
            eprintln!(
                "sin python3: se saltea corre_runtime_registro_de_2_mib_entra_truncado_con_su_tamano"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        c.r00t_falso(&format!(
            r#"mkdir -p "$ROOT_HOME/oraculos/$tarea/registros"
head -c 2097152 /dev/zero | tr '\0' x > "$ROOT_HOME/oraculos/$tarea/registros/grande.stderr"
{FILA_CON_ID}"#
        ));
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let extraida = c.extraer("t1");
        let datos = fs::read(extraida.join("oculto/registros/grande.stderr"))
            .expect("el registro grande debe entrar");
        let marca = "\n[truncado: el registro tenía 2097152 bytes]\n";
        assert_eq!(
            datos.len(),
            TOPE_REGISTRO + marca.len(),
            "el registro no quedó en 1 MiB más la línea de truncado"
        );
        assert!(
            datos.ends_with(marca.as_bytes()),
            "falta la línea de truncado con los bytes originales"
        );
        assert_eq!(registros_en_meta(&extraida), 1);
    }

    #[test]
    fn corre_runtime_registro_reescrito_con_el_mismo_nombre_entra() {
        if !python_disponible() {
            eprintln!(
                "sin python3: se saltea corre_runtime_registro_reescrito_con_el_mismo_nombre_entra"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        let registros = c.home.join("oraculos/t1/registros");
        fs::create_dir_all(&registros).expect("crea registros");
        fs::write(registros.join("oculto-1.stderr"), "viejo\n").expect("escribe el viejo");
        c.r00t_falso(&format!(
            r#"printf 'nuevo distinto\n' > "$ROOT_HOME/oraculos/$tarea/registros/oculto-1.stderr"
{FILA_CON_ID}"#
        ));
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let extraida = c.extraer("t1");
        let contenido = fs::read_to_string(extraida.join("oculto/registros/oculto-1.stderr"))
            .unwrap_or_default();
        assert_eq!(
            contenido, "nuevo distinto\n",
            "el .stderr reescrito con el mismo nombre no entró"
        );
        assert_eq!(registros_en_meta(&extraida), 1);
    }

    #[test]
    fn corre_runtime_registro_con_mismo_tamano_y_otro_mtime_entra() {
        if !python_disponible() {
            eprintln!(
                "sin python3: se saltea corre_runtime_registro_con_mismo_tamano_y_otro_mtime_entra"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        let registros = c.home.join("oraculos/t1/registros");
        fs::create_dir_all(&registros).expect("crea registros");
        fs::write(registros.join("oculto-1.stderr"), "abc\n").expect("escribe el viejo");
        // Mismo tamaño que el viejo. Solo cambia el mtime, que se fija en el pasado.
        c.r00t_falso(&format!(
            r#"printf 'xyz\n' > "$ROOT_HOME/oraculos/$tarea/registros/oculto-1.stderr"
touch -d '2000-01-01 00:00:00' "$ROOT_HOME/oraculos/$tarea/registros/oculto-1.stderr"
{FILA_CON_ID}"#
        ));
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let extraida = c.extraer("t1");
        let contenido = fs::read_to_string(extraida.join("oculto/registros/oculto-1.stderr"))
            .unwrap_or_default();
        assert_eq!(
            contenido, "xyz\n",
            "el .stderr con mismo tamaño y otro mtime no entró"
        );
    }

    #[test]
    fn corre_runtime_diff_de_mas_de_50_mib_no_entra_y_la_meta_lo_anota() {
        if !python_disponible() || !git_disponible() {
            eprintln!(
                "sin python3 o git: se saltea corre_runtime_diff_de_mas_de_50_mib_no_entra_y_la_meta_lo_anota"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        let repo = c.repo_falso();
        // 45 MiB de datos que no se comprimen: el diff binario pasa los 50 MiB.
        fs::write(
            repo.join("grande.bin"),
            datos_poco_compresibles(45 * 1024 * 1024),
        )
        .expect("escribe grande.bin");
        c.r00t_falso(FILA_CON_ID);
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let extraida = c.extraer("t1");
        assert!(
            !extraida.join("oculto/repo.diff").exists(),
            "un diff de más de 50 MiB no debe entrar en la vuelta"
        );
        let meta = meta_de(&extraida);
        assert_eq!(meta["repo_diff"], "omitido por tamaño");
        let bytes = meta["repo_diff_bytes"]
            .as_u64()
            .expect("repo_diff_bytes es un número");
        assert!(
            bytes > TOPE_DIFF,
            "repo_diff_bytes no pasa el tope: {bytes}"
        );
    }

    #[test]
    fn corre_runtime_vuelta_trae_el_diff_del_repo_sin_target() {
        if !python_disponible() || !git_disponible() {
            eprintln!(
                "sin python3 o git: se saltea corre_runtime_vuelta_trae_el_diff_del_repo_sin_target"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        c.repo_falso();
        c.r00t_falso(FILA_CON_ID);
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let extraida = c.extraer("t1");
        let diff = fs::read_to_string(extraida.join("oculto/repo.diff")).unwrap_or_default();
        assert!(
            diff.contains("+cambio"),
            "el diff no trae el cambio versionado"
        );
        assert!(!diff.contains("target/"), "el diff trae target/");
        assert!(
            !diff.contains("binario-falso"),
            "el diff trae el contenido de target/"
        );
        assert_eq!(registros_en_meta(&extraida), 0);
    }

    #[test]
    fn corre_runtime_diff_con_target_en_gitignore_trae_el_cambio_y_no_target() {
        if !python_disponible() || !git_disponible() {
            eprintln!(
                "sin python3 o git: se saltea corre_runtime_diff_con_target_en_gitignore_trae_el_cambio_y_no_target"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        let repo = c.repo_falso();
        // .gitignore sin commit: el repo lo tiene como archivo nuevo, y target/ queda ignorado.
        fs::write(repo.join(".gitignore"), "target\n").expect("escribe .gitignore");
        c.r00t_falso(FILA_CON_ID);
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let diff = fs::read_to_string(c.extraer("t1").join("oculto/repo.diff"))
            .expect("falta oculto/repo.diff: con target en .gitignore no se armó el diff");
        assert!(
            diff.contains("+cambio"),
            "el diff no trae el cambio versionado"
        );
        assert!(!diff.contains("target/"), "el diff trae target/");
        assert!(
            !diff.contains("binario-falso"),
            "el diff trae el contenido de target/"
        );
    }

    #[test]
    fn corre_runtime_diff_sin_gitignore_no_mete_target() {
        if !python_disponible() || !git_disponible() {
            eprintln!(
                "sin python3 o git: se saltea corre_runtime_diff_sin_gitignore_no_mete_target"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        c.repo_falso();
        c.r00t_falso(FILA_CON_ID);
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let diff = fs::read_to_string(c.extraer("t1").join("oculto/repo.diff"))
            .expect("falta oculto/repo.diff");
        assert!(
            diff.contains("+cambio"),
            "el diff no trae el cambio versionado"
        );
        assert!(!diff.contains("target/"), "el diff trae target/");
        assert!(
            !diff.contains("binario-falso"),
            "el diff trae el contenido de target/"
        );
    }

    #[test]
    fn corre_runtime_diff_incluye_archivos_nuevos_sin_commit() {
        if !python_disponible() || !git_disponible() {
            eprintln!(
                "sin python3 o git: se saltea corre_runtime_diff_incluye_archivos_nuevos_sin_commit"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        let repo = c.repo_falso();
        fs::write(repo.join("nuevo.txt"), "archivo nuevo\n").expect("escribe nuevo.txt");
        c.r00t_falso(FILA_CON_ID);
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let diff = fs::read_to_string(c.extraer("t1").join("oculto/repo.diff")).unwrap_or_default();
        assert!(
            diff.contains("nuevo.txt"),
            "el diff no trae el archivo nuevo"
        );
        assert!(
            diff.contains("+archivo nuevo"),
            "el diff no trae el contenido nuevo"
        );
    }

    #[test]
    fn corre_runtime_armar_el_diff_no_cambia_el_repo() {
        if !python_disponible() || !git_disponible() {
            eprintln!("sin python3 o git: se saltea corre_runtime_armar_el_diff_no_cambia_el_repo");
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        let repo = c.repo_falso();
        fs::write(repo.join("nuevo.txt"), "archivo nuevo\n").expect("escribe nuevo.txt");
        c.r00t_falso(FILA_CON_ID);
        // Estado antes: git status primero, así su posible refresco del índice ya pasó.
        let estado_antes = porcelain(&repo);
        let git_antes = snapshot_git(&repo.join(".git"));
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let estado_despues = porcelain(&repo);
        let git_despues = snapshot_git(&repo.join(".git"));
        assert!(
            estado_antes == estado_despues,
            "git status del repo cambió tras la corrida"
        );
        assert!(
            git_antes == git_despues,
            "la corrida cambió archivos de .git"
        );
        // Sin esto, la prueba pasaría si no se armara nada. Debe haber diff.
        assert!(
            c.extraer("t1").join("oculto/repo.diff").is_file(),
            "falta oculto/repo.diff"
        );
    }

    /// Ruta del testigo de un script de prueba. Si el script corre, el testigo existe.
    fn testigo_de(c: &Corrida, nombre: &str) -> PathBuf {
        c.raiz.path().join(format!("testigo-{nombre}"))
    }

    /// Script de shell que crea el testigo de `nombre` y después corre `cuerpo`.
    fn script_con_testigo(c: &Corrida, nombre: &str, cuerpo: &str) -> PathBuf {
        let ruta = c.raiz.path().join(format!("{nombre}.sh"));
        let texto = format!(
            "#!/bin/sh\n: > '{}'\n{cuerpo}\n",
            testigo_de(c, nombre).display()
        );
        escribir_ejecutable(&ruta, &texto);
        ruta
    }

    #[test]
    fn corre_runtime_diff_no_ejecuta_fsmonitor_del_repo() {
        if !python_disponible() || !git_disponible() {
            eprintln!(
                "sin python3 o git: se saltea corre_runtime_diff_no_ejecuta_fsmonitor_del_repo"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        let repo = c.repo_falso();
        let script = script_con_testigo(&c, "fsmonitor", "exit 0");
        let ruta = script.to_str().expect("ruta en UTF-8");
        git(&repo, &["config", "core.fsmonitor", ruta]);
        fs::write(repo.join("nuevo.txt"), "archivo nuevo\n").expect("escribe nuevo.txt");
        c.r00t_falso(FILA_CON_ID);
        let salida = c.correr_aislado("7200");
        assert!(
            !testigo_de(&c, "fsmonitor").exists(),
            "la corrida ejecutó core.fsmonitor del repo del builder"
        );
        assert!(salida.status.success(), "{}", texto(&salida));
    }

    #[test]
    fn corre_runtime_diff_no_ejecuta_filter_clean_del_repo() {
        if !python_disponible() || !git_disponible() {
            eprintln!(
                "sin python3 o git: se saltea corre_runtime_diff_no_ejecuta_filter_clean_del_repo"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        let repo = c.repo_falso();
        let script = script_con_testigo(&c, "clean", "cat");
        let ruta = script.to_str().expect("ruta en UTF-8");
        git(&repo, &["config", "filter.x.clean", ruta]);
        fs::write(repo.join(".gitattributes"), "* filter=x\n").expect("escribe .gitattributes");
        c.r00t_falso(FILA_CON_ID);
        let salida = c.correr_aislado("7200");
        assert!(
            !testigo_de(&c, "clean").exists(),
            "la corrida ejecutó filter.x.clean del repo del builder"
        );
        assert!(salida.status.success(), "{}", texto(&salida));
    }

    #[test]
    fn corre_runtime_diff_no_ejecuta_filter_clean_de_repo_anidado() {
        if !python_disponible() || !git_disponible() {
            eprintln!(
                "sin python3 o git: se saltea corre_runtime_diff_no_ejecuta_filter_clean_de_repo_anidado"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        let repo = c.repo_falso();
        let sub = repo.join("sub");
        fs::create_dir_all(&sub).expect("crea sub");
        git(&sub, &["init", "-q"]);
        fs::write(sub.join("b.txt"), "base\n").expect("escribe b.txt");
        git(&sub, &["add", "b.txt"]);
        git(&sub, &["commit", "-q", "-m", "inicial"]);
        let script = script_con_testigo(&c, "anidado", "cat");
        let ruta = script.to_str().expect("ruta en UTF-8");
        git(&sub, &["config", "filter.x.clean", ruta]);
        fs::write(sub.join(".gitattributes"), "* filter=x\n").expect("escribe .gitattributes");
        fs::write(sub.join("b.txt"), "base\ncambio\n").expect("cambia b.txt");
        c.r00t_falso(FILA_CON_ID);
        let salida = c.correr_aislado("7200");
        assert!(
            !testigo_de(&c, "anidado").exists(),
            "la corrida ejecutó filter.x.clean del repo anidado"
        );
        assert!(salida.status.success(), "{}", texto(&salida));
        let diff = fs::read_to_string(c.extraer("t1").join("oculto/repo.diff")).unwrap_or_default();
        assert!(
            !diff.contains("160000") && !diff.contains("Subproject commit"),
            "el diff trae el repo anidado como subproyecto: {diff}"
        );
    }

    #[test]
    fn corre_runtime_diff_no_ejecuta_diff_external_del_repo() {
        if !python_disponible() || !git_disponible() {
            eprintln!(
                "sin python3 o git: se saltea corre_runtime_diff_no_ejecuta_diff_external_del_repo"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        let repo = c.repo_falso();
        let script = script_con_testigo(&c, "external", "exit 0");
        let ruta = script.to_str().expect("ruta en UTF-8");
        git(&repo, &["config", "diff.external", ruta]);
        c.r00t_falso(FILA_CON_ID);
        let salida = c.correr_aislado("7200");
        assert!(
            !testigo_de(&c, "external").exists(),
            "la corrida ejecutó diff.external del repo del builder"
        );
        assert!(salida.status.success(), "{}", texto(&salida));
    }

    #[test]
    fn corre_runtime_filtro_no_definido_no_ejecuta_nada_y_el_diff_sale_igual() {
        if !python_disponible() || !git_disponible() {
            eprintln!(
                "sin python3 o git: se saltea corre_runtime_filtro_no_definido_no_ejecuta_nada_y_el_diff_sale_igual"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        let repo = c.repo_falso();
        fs::write(repo.join(".gitattributes"), "* filter=nodefinido\n")
            .expect("escribe .gitattributes");
        fs::write(repo.join("nuevo.txt"), "archivo nuevo\n").expect("escribe nuevo.txt");
        c.r00t_falso(FILA_CON_ID);
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let diff = fs::read_to_string(c.extraer("t1").join("oculto/repo.diff")).unwrap_or_default();
        assert!(diff.contains("+cambio"), "el diff no trae el cambio");
        assert!(
            diff.contains("+archivo nuevo"),
            "el diff no trae el archivo nuevo"
        );
        assert!(!diff.contains("target/"), "el diff trae target/");
    }

    #[test]
    fn corre_runtime_diff_de_repo_normal_trae_los_archivos_esperados() {
        if !python_disponible() || !git_disponible() {
            eprintln!(
                "sin python3 o git: se saltea corre_runtime_diff_de_repo_normal_trae_los_archivos_esperados"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        let repo = c.repo_falso();
        fs::write(repo.join("nuevo.txt"), "archivo nuevo\n").expect("escribe nuevo.txt");
        c.r00t_falso(FILA_CON_ID);
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let diff = fs::read_to_string(c.extraer("t1").join("oculto/repo.diff"))
            .expect("falta oculto/repo.diff");
        let archivos: Vec<&str> = diff
            .lines()
            .filter(|l| l.starts_with("diff --git "))
            .collect();
        assert_eq!(
            archivos,
            [
                "diff --git a/a.txt b/a.txt",
                "diff --git a/nuevo.txt b/nuevo.txt"
            ]
        );
        assert!(diff.contains("+cambio\n"), "falta el cambio de a.txt");
        assert!(diff.contains("+archivo nuevo\n"), "falta nuevo.txt");
        assert!(!diff.contains("binario-falso"), "el diff trae target/");
    }

    #[test]
    fn corre_runtime_head_simbolico_no_arma_diff() {
        if !python_disponible() || !git_disponible() {
            eprintln!("sin python3 o git: se saltea corre_runtime_head_simbolico_no_arma_diff");
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        let repo = c.repo_falso();
        let head = repo.join(".git/HEAD");
        let real = repo.join(".git/HEAD.real");
        fs::rename(&head, &real).expect("mueve HEAD");
        std::os::unix::fs::symlink(&real, &head).expect("crea HEAD simbólico");
        c.r00t_falso(FILA_CON_ID);
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        assert!(
            !c.extraer("t1").join("oculto/repo.diff").exists(),
            "con HEAD simbólico no debe armarse diff"
        );
    }

    #[test]
    fn corre_runtime_git_que_es_archivo_no_arma_diff() {
        if !python_disponible() || !git_disponible() {
            eprintln!("sin python3 o git: se saltea corre_runtime_git_que_es_archivo_no_arma_diff");
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        let repo = c.repo_falso();
        let real = c.raiz.path().join("gitdir-real");
        fs::rename(repo.join(".git"), &real).expect("mueve .git");
        let texto_git = format!("gitdir: {}\n", real.display());
        fs::write(repo.join(".git"), texto_git).expect("escribe .git como archivo");
        c.r00t_falso(FILA_CON_ID);
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        assert!(
            !c.extraer("t1").join("oculto/repo.diff").exists(),
            "con .git como archivo no debe armarse diff"
        );
    }

    #[test]
    fn corre_runtime_sin_repo_la_vuelta_sale_sin_diff() {
        if !python_disponible() {
            eprintln!("sin python3: se saltea corre_runtime_sin_repo_la_vuelta_sale_sin_diff");
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        // La fila trae id, pero no hay carpeta de repo.
        c.r00t_falso(FILA_CON_ID);
        let salida = c.correr_aislado("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        assert_eq!(c.estado()["fin"], true, "la corrida debe terminar bien");
        assert!(c.vuelta("t1").is_file(), "falta la vuelta");
        assert!(
            c.paquete.join("hechos/t1.json").is_file(),
            "la tarea debe quedar hecha"
        );
        assert!(
            !c.extraer("t1").join("oculto/repo.diff").exists(),
            "sin repo no debe haber oculto/repo.diff"
        );
    }

    #[test]
    fn corre_runtime_pasa_al_r00t_el_entorno_y_el_id_de_la_imagen() {
        if !python_disponible() {
            eprintln!(
                "sin python3: se saltea corre_runtime_pasa_al_r00t_el_entorno_y_el_id_de_la_imagen"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        c.r00t_falso(&format!(
            "printf '%s\\n%s\\n' \"$ROOT_BWRAP_ENTORNO\" \"$ROOT_BWRAP_IMAGEN_ID\" > '{}'",
            c.fuera.join("vars").display()
        ));
        let salida = c.correr("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let vars = fs::read_to_string(c.fuera.join("vars")).expect("vars");
        let esperado = format!("{}\n{IMAGEN_ID}\n", c.paquete.join("entorno.env").display());
        assert_eq!(vars, esperado, "el r00t debe recibir la ruta y el id");
    }

    #[test]
    fn corre_runtime_pasa_al_r00t_home_de_usuario_en_srv() {
        if !python_disponible() {
            eprintln!("sin python3: se saltea corre_runtime_pasa_al_r00t_home_de_usuario_en_srv");
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        c.r00t_falso(&format!(
            "printf '%s' \"$HOME\" > '{}'",
            c.fuera.join("home").display()
        ));
        let salida = c.correr("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let home = fs::read_to_string(c.fuera.join("home")).expect("home del r00t");
        assert_eq!(
            home, "/srv/root-usuario",
            "el r00t debe ver HOME de usuario en /srv"
        );
    }

    #[test]
    fn corre_runtime_pasa_al_r00t_proc_builder_en_proc() {
        if !python_disponible() {
            eprintln!("sin python3: se saltea corre_runtime_pasa_al_r00t_proc_builder_en_proc");
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        c.r00t_falso(&format!(
            "printf '%s' \"$ROOT_PROC_BUILDER\" > '{}'",
            c.fuera.join("proc").display()
        ));
        let salida = c.correr("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let proc = fs::read_to_string(c.fuera.join("proc")).expect("ROOT_PROC_BUILDER del r00t");
        assert_eq!(proc, "/proc", "el r00t debe recibir el procfs del runtime");
    }

    #[test]
    fn corre_runtime_el_resto_del_entorno_del_hijo_es_el_de_la_174() {
        if !python_disponible() {
            eprintln!(
                "sin python3: se saltea corre_runtime_el_resto_del_entorno_del_hijo_es_el_de_la_174"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        c.r00t_falso(&format!("env > '{}'", c.fuera.join("entorno").display()));
        let salida = c.correr("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let entorno = fs::read_to_string(c.fuera.join("entorno")).expect("entorno del r00t");
        let lineas: Vec<&str> = entorno.lines().collect();
        let imagen = format!("ROOT_BWRAP_IMAGEN_ID={IMAGEN_ID}");
        let esperados = [
            "ROOT_CONTENEDOR_MODO=bwrap",
            "ROOT_RED_BUILDER=root-builder",
            "ROOT_USUARIO_BUILDER=builder",
            "HOME=/srv/root-usuario",
            imagen.as_str(),
        ];
        for esperado in esperados {
            assert!(
                lineas.contains(&esperado),
                "falta {esperado} en el entorno del r00t"
            );
        }
        assert!(
            !lineas.iter().any(|l| l.starts_with("ROOT_TOKEN_CUPO=")),
            "ROOT_TOKEN_CUPO no debe estar en el entorno del r00t"
        );
    }

    #[test]
    fn corre_runtime_sin_imagen_id_en_el_manifiesto_falla_sin_correr() {
        if !python_disponible() {
            eprintln!(
                "sin python3: se saltea corre_runtime_sin_imagen_id_en_el_manifiesto_falla_sin_correr"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        fs::write(
            c.paquete.join("manifiesto.json"),
            "{\"v\":1,\"tipo\":\"corre\",\"pasada\":1,\"config\":\"cfg\",\"tareas\":[\"t1\"],\"plugins\":{},\"archivos\":{}}\n",
        )
        .expect("escribe manifiesto");
        c.r00t_falso("");
        let salida = c.correr("7200");
        assert!(!salida.status.success(), "debe fallar sin imagen_id");
        let estado = c.estado();
        let error = estado["error"].as_str().unwrap_or_default();
        assert!(error.contains("imagen_id"), "{error}");
        assert!(c.registro().is_empty(), "no debe correr ningún r00t");
    }

    #[test]
    fn corre_runtime_salta_tareas_ya_hechas() {
        if !python_disponible() {
            eprintln!("sin python3: se saltea corre_runtime_salta_tareas_ya_hechas");
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1", "t2", "t3"]);
        c.r00t_falso("");
        c.escribir_hecho("t2", 0);
        let salida = c.correr("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        assert_eq!(c.registro(), vec!["t1", "t3"]);
    }

    #[test]
    fn corre_runtime_sigue_si_r00t_sale_con_1() {
        if !python_disponible() {
            eprintln!("sin python3: se saltea corre_runtime_sigue_si_r00t_sale_con_1");
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1", "t2"]);
        c.r00t_falso("if [ \"$tarea\" = t1 ]; then exit 1; fi");
        let salida = c.correr("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        assert!(c.vuelta("t1").is_file(), "falta vuelta-t1.tar.gz");
        assert_eq!(c.hecho("t1")["codigo"], 1);
        assert_eq!(c.registro(), vec!["t1", "t2"], "debe seguir con t2");
    }

    #[test]
    fn corre_runtime_no_filtra_clave_ni_token() {
        if !python_disponible() {
            eprintln!("sin python3: se saltea corre_runtime_no_filtra_clave_ni_token");
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1", "t2"]);
        // El r00t falso imprime su entorno y el token a propósito. La salida debe ocultarlos.
        c.r00t_falso(&format!(
            "printf '%s' \"$DEEPSEEK_API_KEY\" > '{clave}'\n\
             env > '{entorno}'\n\
             cat \"$ROOT_TOKEN_BUILDER\"\n\
             env",
            clave = c.fuera.join("clave").display(),
            entorno = c.fuera.join("entorno").display(),
        ));
        let salida = c.correr("7200");
        assert!(salida.status.success(), "{}", texto(&salida));

        let dicho = texto(&salida);
        assert!(!dicho.contains(CLAVE), "la salida trae la clave");
        assert!(!dicho.contains(CUPO), "la salida trae el token");

        let estado = fs::read_to_string(c.paquete.join("estado.json")).expect("estado.json");
        assert!(
            !estado.contains(CLAVE) && !estado.contains(CUPO),
            "estado.json con secretos"
        );

        for tarea in ["t1", "t2"] {
            let vuelta = texto_de_arbol(&c.extraer(tarea));
            assert!(
                !vuelta.contains(CLAVE),
                "la vuelta de {tarea} trae la clave"
            );
            assert!(!vuelta.contains(CUPO), "la vuelta de {tarea} trae el token");
            assert!(
                vuelta.contains("[oculto]"),
                "la vuelta de {tarea} debe marcar lo oculto"
            );
        }

        // La clave sí llegó al hijo. Lo anotó el r00t falso fuera de la vuelta.
        let recibida = fs::read_to_string(c.fuera.join("clave")).expect("clave recibida");
        assert_eq!(recibida, CLAVE, "el hijo debe recibir la clave");
        let entorno = fs::read_to_string(c.fuera.join("entorno")).expect("entorno");
        assert!(
            !entorno.contains("ROOT_TOKEN_CUPO="),
            "el hijo no debe recibir ROOT_TOKEN_CUPO"
        );
        assert!(
            entorno.contains("ROOT_TOKEN_BUILDER="),
            "el hijo debe recibir la ruta del token"
        );
        assert!(
            !entorno.contains(CUPO),
            "el hijo no debe recibir el valor del token"
        );
    }

    #[test]
    fn corre_runtime_borra_el_token_al_terminar() {
        if !python_disponible() {
            eprintln!("sin python3: se saltea corre_runtime_borra_el_token_al_terminar");
            return;
        }
        falta_guion(CORRE);
        // Caso 1: r00t sale con 0. El token existe con modo 0600 durante la corrida.
        let c = Corrida::nueva(&["t1"]);
        c.r00t_falso(&format!(
            "stat -c %a \"$ROOT_TOKEN_BUILDER\" > '{}'",
            c.fuera.join("modo").display()
        ));
        let salida = c.correr("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let modo = fs::read_to_string(c.fuera.join("modo")).expect("modo");
        assert_eq!(
            modo.trim(),
            "600",
            "el token debe ser 0600 durante la corrida"
        );
        assert!(!c.token.exists(), "el token sigue después de la corrida");

        // Caso 2: r00t sale con 1. El token también se borra.
        let c = Corrida::nueva(&["t1"]);
        c.r00t_falso(&format!(
            "stat -c %a \"$ROOT_TOKEN_BUILDER\" > '{}'; exit 1",
            c.fuera.join("modo").display()
        ));
        let salida = c.correr("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        assert!(!c.token.exists(), "el token sigue tras un r00t que falló");
    }

    #[test]
    fn corre_runtime_corta_por_plazo() {
        if !python_disponible() {
            eprintln!("sin python3: se saltea corre_runtime_corta_por_plazo");
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        c.r00t_falso("sleep 30");
        let salida = c.correr("1");
        assert!(salida.status.success(), "{}", texto(&salida));
        assert!(c.vuelta("t1").is_file(), "falta vuelta-t1.tar.gz");
        let dir = c.extraer("t1");
        let meta: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(dir.join("vuelta.json")).expect("vuelta.json"),
        )
        .expect("vuelta.json es JSON");
        assert_eq!(meta["cortada"], "plazo");
        assert_eq!(meta["codigo"], 124);
    }

    #[test]
    fn corre_runtime_estado_final() {
        if !python_disponible() {
            eprintln!("sin python3: se saltea corre_runtime_estado_final");
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1", "t2"]);
        fs::write(
            c.home.join("runs.jsonl"),
            "{\"previo\":1}\n{\"previo\":2}\n",
        )
        .expect("runs previo");
        c.r00t_falso("");
        let salida = c.correr("7200");
        assert!(salida.status.success(), "{}", texto(&salida));

        let estado = c.estado();
        assert_eq!(estado["fin"], true);
        assert_eq!(estado["hechas"], serde_json::json!(["t1", "t2"]));
        assert_eq!(estado["faltan"], serde_json::json!([]));

        for tarea in ["t1", "t2"] {
            let dir = c.extraer(tarea);
            let runs = fs::read_to_string(dir.join("runs.jsonl")).expect("runs.jsonl");
            let filas: Vec<&str> = runs.lines().collect();
            assert_eq!(
                filas,
                vec![format!("{{\"tarea\":\"{tarea}\"}}")],
                "solo la fila nueva"
            );
        }
    }

    #[test]
    fn corre_runtime_mueve_el_token_del_archivo_y_borra_el_original() {
        if !python_disponible() {
            eprintln!(
                "sin python3: se saltea corre_runtime_mueve_el_token_del_archivo_y_borra_el_original"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        c.r00t_falso("");
        let salida = c.correr("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        assert_eq!(c.registro(), vec!["t1"], "debe correr la tarea");
        assert!(
            !c.archivo.exists(),
            "el archivo original debe borrarse al moverlo"
        );
    }

    #[test]
    fn corre_runtime_token_nuevo_es_0600_con_el_contenido_del_archivo() {
        if !python_disponible() {
            eprintln!(
                "sin python3: se saltea corre_runtime_token_nuevo_es_0600_con_el_contenido_del_archivo"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        c.r00t_falso(&format!(
            "stat -c %a \"$ROOT_TOKEN_BUILDER\" > '{modo}'\ncat \"$ROOT_TOKEN_BUILDER\" > '{contenido}'",
            modo = c.fuera.join("modo").display(),
            contenido = c.fuera.join("contenido").display(),
        ));
        let salida = c.correr("7200");
        assert!(salida.status.success(), "{}", texto(&salida));
        let modo = fs::read_to_string(c.fuera.join("modo")).expect("modo");
        assert_eq!(modo.trim(), "600", "el token nuevo debe ser 0600");
        let contenido = fs::read_to_string(c.fuera.join("contenido")).expect("contenido");
        assert_eq!(
            contenido, CUPO,
            "el token nuevo debe tener el contenido del archivo"
        );
    }

    #[test]
    fn corre_runtime_rechaza_root_token_cupo_sin_correr_ni_mostrar_el_valor() {
        if !python_disponible() {
            eprintln!(
                "sin python3: se saltea corre_runtime_rechaza_root_token_cupo_sin_correr_ni_mostrar_el_valor"
            );
            return;
        }
        falta_guion(CORRE);
        // Con valor y vacía: basta que la variable esté definida.
        for valor in [CUPO, ""] {
            let c = Corrida::nueva(&["t1"]);
            c.r00t_falso("");
            let salida = c.correr_con("7200", &[("ROOT_TOKEN_CUPO", valor)]);
            let dicho = texto(&salida);
            assert_eq!(salida.status.code(), Some(2), "debe salir con 2: {dicho}");
            assert!(
                dicho.contains("ROOT_TOKEN_CUPO"),
                "el error debe nombrar la variable: {dicho}"
            );
            assert!(
                !dicho.contains(CUPO),
                "la salida trae el valor del token: {dicho}"
            );
            assert!(c.registro().is_empty(), "no debe correr ningún r00t");
        }
    }

    #[test]
    fn corre_runtime_sin_archivo_o_vacio_no_corre_nada() {
        if !python_disponible() {
            eprintln!("sin python3: se saltea corre_runtime_sin_archivo_o_vacio_no_corre_nada");
            return;
        }
        falta_guion(CORRE);
        for vacio in [false, true] {
            let c = Corrida::nueva(&["t1"]);
            if vacio {
                fs::write(&c.archivo, "").expect("vacía el archivo");
            } else {
                fs::remove_file(&c.archivo).expect("quita el archivo");
            }
            c.r00t_falso("");
            let salida = c.correr("7200");
            let dicho = texto(&salida);
            assert_eq!(salida.status.code(), Some(2), "vacio={vacio}: {dicho}");
            assert!(
                dicho.contains(&c.archivo.display().to_string()),
                "el error debe nombrar la ruta del archivo: {dicho}"
            );
            assert!(
                c.registro().is_empty(),
                "vacio={vacio}: no debe correr ningún r00t"
            );
        }
    }

    #[test]
    fn corre_runtime_si_el_destino_falla_conserva_el_original() {
        if !python_disponible() {
            eprintln!(
                "sin python3: se saltea corre_runtime_si_el_destino_falla_conserva_el_original"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        c.r00t_falso("");
        // La carpeta del destino no existe: crear el token debe fallar.
        let destino = c.raiz.path().join("no-existe").join("token");
        let destino_txt = destino.display().to_string();
        let salida = c.correr_con("7200", &[("ROOT_CORRE_TOKEN", &destino_txt)]);
        let dicho = texto(&salida);
        assert!(!salida.status.success(), "debe fallar: {dicho}");
        assert!(
            dicho.contains(&destino_txt),
            "el error debe nombrar el destino: {dicho}"
        );
        assert!(
            c.archivo.is_file(),
            "no debe borrar el original si el destino falla"
        );
        assert!(c.registro().is_empty(), "no debe correr ningún r00t");
    }

    #[test]
    fn corre_runtime_rechaza_el_mismo_archivo_como_origen_y_destino() {
        if !python_disponible() {
            eprintln!(
                "sin python3: se saltea corre_runtime_rechaza_el_mismo_archivo_como_origen_y_destino"
            );
            return;
        }
        falta_guion(CORRE);
        let c = Corrida::nueva(&["t1"]);
        c.r00t_falso("");
        let mismo = c.archivo.display().to_string();
        let salida = c.correr_con("7200", &[("ROOT_CORRE_TOKEN", &mismo)]);
        assert_eq!(salida.status.code(), Some(2), "{}", texto(&salida));
        assert!(c.archivo.is_file(), "no debe borrar el token");
        assert!(c.registro().is_empty(), "no debe correr ningún r00t");
    }

    /// Paquete de `preparar-corre.sh` con programas falsos en PATH y rutas dentro de un temporal.
    struct Prep {
        raiz: tempfile::TempDir,
        paquete: PathBuf,
        falsos: PathBuf,
        bin: PathBuf,
        destino: PathBuf,
        root: PathBuf,
        prefijo: PathBuf,
        red: PathBuf,
        runtime: PathBuf,
        /// Carpeta "/usr" falsa: el `claude` real vive acá. `falsos/claude` es un enlace a él.
        usr: PathBuf,
        /// Donde el `npm` falso anota sus argumentos.
        npm_args: PathBuf,
        /// Donde el `setpriv` falso anota sus argumentos.
        setpriv_log: PathBuf,
        /// Prefijo de node dentro de la raíz temporal (ROOT_PREFIJO_NODE).
        prefijo_node: PathBuf,
        /// Donde el `curl` falso anota las URLs que recibe.
        curl_log: PathBuf,
        /// Donde el `tar` falso anota sus argumentos.
        tar_log: PathBuf,
        /// Donde el `chown` falso anota sus argumentos.
        chown_log: PathBuf,
        /// Donde el `git` falso anota sus argumentos.
        git_log: PathBuf,
        /// Tarball falso de node. El `curl` falso lo copia como si fuera el de nodejs.org.
        tarball: PathBuf,
        /// SHASUMS256.txt falso. Tiene el SHA-256 correcto del tarball falso.
        shasums: PathBuf,
    }

    impl Prep {
        /// `claude_dice` es la salida falsa de `claude --version`. `versiones` es versiones-builder.env.
        fn nuevo(claude_dice: &str, versiones: &str) -> Self {
            let raiz = tempfile::tempdir().expect("raíz temporal");
            let p = Prep {
                paquete: raiz.path().join("paquete"),
                falsos: raiz.path().join("falsos"),
                bin: raiz.path().join("bin"),
                destino: raiz.path().join("destino/root-home"),
                root: raiz.path().join("root"),
                prefijo: raiz.path().join("prefijo"),
                red: raiz.path().join("red-builder.sh"),
                runtime: raiz.path().join("preparar-runtime.sh"),
                usr: raiz.path().join("usr-falso/bin"),
                npm_args: raiz.path().join("npm-args.txt"),
                setpriv_log: raiz.path().join("setpriv-args.txt"),
                prefijo_node: raiz.path().join("prefijo-node"),
                curl_log: raiz.path().join("curl-args.txt"),
                tar_log: raiz.path().join("tar-args.txt"),
                chown_log: raiz.path().join("chown-args.txt"),
                git_log: raiz.path().join("git-args.txt"),
                tarball: raiz.path().join("tarball-node.tar.xz"),
                shasums: raiz.path().join("SHASUMS256.txt"),
                raiz,
            };
            for dir in [
                &p.paquete,
                &p.falsos,
                &p.root,
                &p.prefijo,
                &p.usr,
                &p.prefijo_node,
            ] {
                fs::create_dir_all(dir).expect("crea carpeta");
            }
            // El SHA-256 de SHASUMS256.txt es el del tarball falso. Los tests que quieren otro hash
            // reescriben este archivo.
            let contenido_tarball = b"tarball falso de node\n";
            fs::write(&p.tarball, contenido_tarball).expect("tarball");
            fs::write(
                &p.shasums,
                format!(
                    "{}  {TARBALL_NODE}\n",
                    crate::colab_calibra::sha256_hex(contenido_tarball)
                ),
            )
            .expect("SHASUMS256.txt");
            fs::write(p.paquete.join("versiones-builder.env"), versiones).expect("versiones");
            fs::write(
                p.paquete.join("manifiesto.json"),
                "{\"v\":1,\"tipo\":\"corre\",\"pasada\":1,\"config\":\"cfg\",\"tareas\":[\"tarea-a\"],\
                 \"plugins\":{\"/opt/ecc-falso\":\"plugins/ecc\"},\"archivos\":{}}\n",
            )
            .expect("manifiesto");
            fs::create_dir_all(p.paquete.join("root-home/oraculos/tarea-a/docs"))
                .expect("root-home");
            fs::write(
                p.paquete.join("root-home/oraculos/tarea-a/docs/SPEC.md"),
                "spec\n",
            )
            .expect("spec");
            fs::create_dir_all(p.paquete.join("plugins/ecc")).expect("plugin");
            fs::write(p.paquete.join("plugins/ecc/x.md"), "plugin de prueba\n").expect("plugin");
            fs::write(p.paquete.join("r00t"), "binario falso\n").expect("r00t");

            escribir_ejecutable(&p.runtime, "#!/bin/sh\necho \"runtime $1\"\n");
            escribir_ejecutable(
                &p.falsos.join("apt-get"),
                "#!/bin/sh\necho \"apt-get $*\"\n",
            );
            escribir_ejecutable(
                &p.falsos.join("npm"),
                &format!(
                    "#!/bin/sh\necho \"npm $*\"\necho \"$*\" >> '{}'\n",
                    p.npm_args.display()
                ),
            );
            escribir_ejecutable(
                &p.falsos.join("useradd"),
                "#!/bin/sh\necho \"useradd $*\"\n",
            );
            // `chown` falso: anota sus argumentos y sale con 0. Ningún test cambia dueños reales.
            escribir_ejecutable(
                &p.falsos.join("chown"),
                &format!("#!/bin/sh\necho \"$*\" >> '{}'\n", p.chown_log.display()),
            );
            // `id builder` sale 1 (no existe, crea el usuario). `id -u` y `id -g` dan el uid y gid 1001.
            escribir_ejecutable(
                &p.falsos.join("id"),
                "#!/bin/sh\ncase \"$1\" in\n-u|-g) echo 1001 ;;\n*) exit 1 ;;\nesac\n",
            );
            escribir_ejecutable(
                &p.falsos.join("cargo"),
                "#!/bin/sh\necho 'cargo 1.91.0 (abc 2026-01-01)'\n",
            );
            // `git` falso: anota sus argumentos (`config --system ...` llega acá) y dice su versión.
            escribir_ejecutable(
                &p.falsos.join("git"),
                &format!(
                    "#!/bin/sh\necho \"$*\" >> '{}'\necho 'git version 2.43.0'\n",
                    p.git_log.display()
                ),
            );
            // `setpriv` falso: anota sus argumentos y salta las opciones `--...`; ejecuta el resto sin
            // cambiar de usuario.
            escribir_ejecutable(
                &p.falsos.join("setpriv-falso"),
                &format!(
                    "#!/bin/sh\necho \"$*\" >> '{}'\nwhile [ \"$#\" -gt 0 ] && [ \"${{1#--}}\" != \"$1\" ]; do shift; done\nexec \"$@\"\n",
                    p.setpriv_log.display()
                ),
            );
            // `claude` real queda en la carpeta "/usr" falsa; en `falsos` solo hay un enlace.
            let claude_real = escribir_ejecutable(
                &p.usr.join("claude"),
                &format!("#!/bin/sh\necho '{claude_dice}'\n"),
            );
            std::os::unix::fs::symlink(&claude_real, p.falsos.join("claude"))
                .expect("enlace de claude");
            escribir_ejecutable(&p.falsos.join("node"), "#!/bin/sh\necho 'v22.11.0'\n");
            // `curl` falso: anota la URL y copia el tarball o el SHASUMS256.txt falsos a `-o`.
            escribir_ejecutable(
                &p.falsos.join("curl"),
                &format!(
                    "#!/bin/sh\nsalida=''\nurl=''\nwhile [ \"$#\" -gt 0 ]; do\n  case \"$1\" in\n    -o) salida=\"$2\"; shift 2 ;;\n    -*) shift ;;\n    *) url=\"$1\"; shift ;;\n  esac\ndone\necho \"$url\" >> '{log}'\ncase \"$url\" in\n  *SHASUMS256.txt) cp '{shasums}' \"$salida\" ;;\n  *.tar.xz) cp '{tarball}' \"$salida\" ;;\n  *) exit 22 ;;\nesac\n",
                    log = p.curl_log.display(),
                    shasums = p.shasums.display(),
                    tarball = p.tarball.display(),
                ),
            );
            // `tar` falso: anota sus argumentos. No extrae nada.
            escribir_ejecutable(
                &p.falsos.join("tar"),
                &format!("#!/bin/sh\necho \"$*\" >> '{}'\n", p.tar_log.display()),
            );
            escribir_ejecutable(
                &p.falsos.join("rustc"),
                "#!/bin/sh\necho 'rustc 1.91.0 (abc 2026-01-01)'\n",
            );
            p
        }

        /// Ruta real (sin enlaces) de algo que ya existe en el temporal.
        fn real(&self, ruta: &Path) -> PathBuf {
            fs::canonicalize(ruta).expect("ruta real")
        }

        /// Corre el guion con los defaults de prueba: PATH con `falsos`, `ROOT_NPM` falso,
        /// prefijo "/usr/" en la raíz temporal y el PATH del builder en `falsos`.
        fn correr(&self) -> Output {
            self.correr_con(&[])
        }

        /// Igual que `correr`, pero `extra` pisa variables (por ejemplo, un prefijo distinto).
        fn correr_con(&self, extra: &[(&str, String)]) -> Output {
            let path = format!(
                "{}:{}",
                self.falsos.display(),
                std::env::var("PATH").unwrap_or_default()
            );
            let prefijo_usr = format!("{}/", self.real(self.raiz.path()).display());
            let npm = self.real(&self.falsos).join("npm").display().to_string();
            let mut orden = Command::new("bash");
            orden
                .arg(PREPARAR)
                .arg(&self.paquete)
                .current_dir(self.raiz.path())
                .env("PATH", path)
                .env("ROOT_PREPARAR_RUNTIME", &self.runtime)
                .env("ROOT_RED_BUILDER_SH", &self.red)
                .env("ROOT_BIN_DIR", &self.bin)
                .env("ROOT_HOME_DESTINO", &self.destino)
                .env("ROOT_DIR_RAIZ", &self.root)
                .env("ROOT_RAIZ_DIR", &self.prefijo)
                .env("ROOT_APT_ESPERA", "0")
                .env("ROOT_NPM", npm)
                .env("ROOT_CURL", self.falsos.join("curl"))
                .env("ROOT_PREFIJO_NODE", &self.prefijo_node)
                .env("ROOT_PREFIJO_USR", prefijo_usr)
                .env("ROOT_PATH_BUILDER", self.falsos.display().to_string())
                .env("ROOT_CARGO_HOME", self.raiz.path().join("usr/local/cargo"))
                .env(
                    "ROOT_RUSTUP_HOME",
                    self.raiz.path().join("usr/local/rustup"),
                )
                .env("ROOT_SETPRIV", self.falsos.join("setpriv-falso"))
                // La raíz del usuario root va bajo la raíz temporal, nunca en /srv del host.
                .env(
                    "ROOT_USUARIO_DIR",
                    self.raiz.path().join("srv-root-usuario"),
                )
                // El CARGO_HOME temporal del guion sale bajo la raíz de la prueba, no en /tmp.
                .env("TMPDIR", self.raiz.path());
            for (clave, valor) in extra {
                orden.env(clave, valor);
            }
            orden.output().expect("lanza bash")
        }
    }

    fn modo(ruta: &Path) -> u32 {
        fs::metadata(ruta).expect("metadatos").permissions().mode() & 0o777
    }

    #[test]
    fn preparar_corre_frena_si_claude_no_coincide() {
        if !bash_disponible() {
            eprintln!("sin bash: se saltea preparar_corre_frena_si_claude_no_coincide");
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("9.9.9 (Claude Code)", VERSIONES_OK);
        let salida = p.correr();
        assert!(!salida.status.success(), "debe salir distinto de 0");
        let dicho = texto(&salida);
        assert!(dicho.contains("mal versiones"), "{dicho}");
        assert!(
            dicho.contains("9.9.9"),
            "el mensaje nombra la versión real: {dicho}"
        );
        assert!(
            dicho.contains("2.1.5"),
            "el mensaje nombra la versión fijada: {dicho}"
        );
    }

    #[test]
    fn preparar_corre_sin_red_builder_falla() {
        if !bash_disponible() {
            eprintln!("sin bash: se saltea preparar_corre_sin_red_builder_falla");
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        let salida = p.correr();
        assert!(!salida.status.success(), "debe salir distinto de 0");
        let dicho = texto(&salida);
        assert!(dicho.contains("mal red-builder.sh"), "{dicho}");
        assert!(dicho.contains("Tarea 171"), "{dicho}");
    }

    #[test]
    fn preparar_corre_camino_feliz() {
        if !bash_disponible() || !python_disponible() {
            eprintln!("sin bash o python3: se saltea preparar_corre_camino_feliz");
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        let salida = p.correr();
        assert!(salida.status.success(), "{}", texto(&salida));

        // El root-home se mueve: no queda copia en el paquete.
        assert!(
            !p.paquete.join("root-home").exists(),
            "queda root-home en el paquete"
        );
        assert!(p.destino.join("oraculos/tarea-a/docs/SPEC.md").is_file());
        assert_eq!(modo(&p.destino), 0o700);
        assert_eq!(modo(&p.root), 0o700);
        assert_eq!(modo(&p.paquete), 0o700);

        // El r00t queda instalado y ejecutable.
        assert!(p.bin.join("r00t").is_file());
        assert_eq!(modo(&p.bin.join("r00t")), 0o755);

        // El plugin vuelve a su ruta original, dentro del prefijo de prueba.
        let original = fs::read(p.paquete.join("plugins/ecc/x.md")).expect("plugin en paquete");
        let copia = fs::read(p.prefijo.join("opt/ecc-falso/x.md")).expect("plugin copiado");
        assert_eq!(copia, original);
    }

    #[test]
    fn preparar_corre_crea_raiz_de_usuario_root_con_modo_0711() {
        if !bash_disponible() {
            eprintln!("sin bash: se saltea preparar_corre_crea_raiz_de_usuario_root_con_modo_0711");
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        let salida = p.correr();
        assert!(salida.status.success(), "{}", texto(&salida));

        let raiz = p.raiz.path().join("srv-root-usuario");
        let niveles = [
            raiz.clone(),
            raiz.join(".cache"),
            raiz.join(".cache/root"),
            raiz.join(".cache/root/corridas"),
        ];
        for nivel in &niveles {
            assert!(nivel.is_dir(), "falta {}", nivel.display());
            assert_eq!(modo(nivel), 0o711, "modo de {}", nivel.display());
        }
        let anotado = fs::read_to_string(&p.chown_log).expect("chown no corrió");
        for nivel in &niveles {
            let esperado = format!("root:root {}", nivel.display());
            assert!(
                anotado.lines().any(|l| l == esperado),
                "falta `{esperado}` en: {anotado}"
            );
        }
    }

    #[test]
    fn preparar_corre_root_usuario_por_omision_es_srv() {
        falta_guion(PREPARAR);
        let corre = fs::read_to_string(PREPARAR).expect("lee el guion");
        assert_eq!(
            omision_en_corre(&corre, "ROOT_USUARIO_DIR"),
            "/srv/root-usuario"
        );
    }

    #[test]
    fn preparar_corre_fija_safe_directory_en_git_del_sistema() {
        if !bash_disponible() {
            eprintln!("sin bash: se saltea preparar_corre_fija_safe_directory_en_git_del_sistema");
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        let salida = p.correr();
        assert!(salida.status.success(), "{}", texto(&salida));
        let anotado = fs::read_to_string(&p.git_log).expect("git no corrió");
        assert!(
            anotado
                .lines()
                .any(|l| l == "config --system --add safe.directory *"),
            "falta safe.directory en el git del sistema: {anotado}"
        );
    }

    #[test]
    fn preparar_corre_npm_instala_claude_con_prefix_usr_local() {
        if !bash_disponible() {
            eprintln!("sin bash: se saltea preparar_corre_npm_instala_claude_con_prefix_usr_local");
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        let salida = p.correr();
        assert!(salida.status.success(), "{}", texto(&salida));
        let anotado = fs::read_to_string(&p.npm_args).expect("npm no recibió argumentos");
        assert_eq!(
            anotado,
            "install -g --prefix /usr/local @anthropic-ai/claude-code@2.1.5\n"
        );
    }

    #[test]
    fn preparar_corre_root_npm_por_omision_es_usr_local_bin_npm() {
        falta_guion(PREPARAR);
        let guion = fs::read_to_string(PREPARAR).expect("lee el guion");
        assert!(
            guion.contains("ROOT_NPM=\"${ROOT_NPM:-/usr/local/bin/npm}\""),
            "falta el default ROOT_NPM=/usr/local/bin/npm en el guion"
        );
    }

    #[test]
    fn preparar_corre_apt_no_trae_nodejs_ni_npm() {
        if !bash_disponible() {
            eprintln!("sin bash: se saltea preparar_corre_apt_no_trae_nodejs_ni_npm");
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        let salida = p.correr();
        assert!(salida.status.success(), "{}", texto(&salida));
        let apt: Vec<String> = texto(&salida)
            .lines()
            .filter(|l| l.starts_with("apt-get"))
            .map(str::to_string)
            .collect();
        assert!(
            apt.iter()
                .any(|l| l.ends_with("install -y xz-utils slirp4netns iptables iproute2")),
            "{apt:?}"
        );
        for linea in &apt {
            assert!(
                !linea
                    .split_whitespace()
                    .any(|t| t == "nodejs" || t == "npm"),
                "apt no debe instalar node ni npm: {linea}"
            );
        }
    }

    #[test]
    fn preparar_corre_sin_node_version_frena_y_nombra_la_clave() {
        if !bash_disponible() {
            eprintln!(
                "sin bash: se saltea preparar_corre_sin_node_version_frena_y_nombra_la_clave"
            );
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo(
            "2.1.5 (Claude Code)",
            "CLAUDE_VERSION=2.1.5\nRUST_VERSION=1.91.0\n",
        );
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        let salida = p.correr();
        assert!(!salida.status.success(), "debe salir distinto de 0");
        let dicho = texto(&salida);
        assert!(
            dicho.contains("mal versiones-builder.env: falta la clave NODE_VERSION"),
            "{dicho}"
        );
        assert!(!dicho.contains("paso runtime"), "no debe seguir: {dicho}");
    }

    #[test]
    fn preparar_corre_baja_node_con_sha_correcto_y_lo_extrae() {
        if !bash_disponible() {
            eprintln!("sin bash: se saltea preparar_corre_baja_node_con_sha_correcto_y_lo_extrae");
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        let salida = p.correr();
        assert!(salida.status.success(), "{}", texto(&salida));

        let curl = fs::read_to_string(&p.curl_log).expect("curl no corrió");
        assert_eq!(
            curl,
            format!(
                "https://nodejs.org/dist/v22.11.0/{TARBALL_NODE}\n\
                 https://nodejs.org/dist/v22.11.0/SHASUMS256.txt\n"
            )
        );

        let tar = fs::read_to_string(&p.tar_log).expect("tar no corrió");
        assert!(tar.contains("-xJf "), "{tar}");
        assert!(tar.contains(TARBALL_NODE), "{tar}");
        assert!(
            tar.contains(&format!(
                "-C {} --strip-components=1",
                p.prefijo_node.display()
            )),
            "{tar}"
        );
    }

    #[test]
    fn preparar_corre_frena_si_sha_de_node_no_coincide() {
        if !bash_disponible() {
            eprintln!("sin bash: se saltea preparar_corre_frena_si_sha_de_node_no_coincide");
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        fs::write(&p.shasums, format!("{}  {TARBALL_NODE}\n", "0".repeat(64)))
            .expect("SHASUMS256.txt con otro hash");
        let salida = p.correr();
        assert!(!salida.status.success(), "debe salir distinto de 0");
        let dicho = texto(&salida);
        assert!(dicho.contains("mal node"), "{dicho}");
        assert!(dicho.contains("no coincide"), "{dicho}");
        assert!(dicho.contains(TARBALL_NODE), "{dicho}");
        assert!(!p.tar_log.exists(), "no debe extraer node con SHA malo");
        assert!(!dicho.contains("paso versiones"), "no debe seguir: {dicho}");
    }

    #[test]
    fn preparar_corre_frena_si_node_no_coincide_con_versiones() {
        if !bash_disponible() {
            eprintln!("sin bash: se saltea preparar_corre_frena_si_node_no_coincide_con_versiones");
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        escribir_ejecutable(&p.falsos.join("node"), "#!/bin/sh\necho 'v22.0.0'\n");
        let salida = p.correr();
        assert!(!salida.status.success(), "debe salir distinto de 0");
        let dicho = texto(&salida);
        assert!(
            dicho.contains(
                "mal versiones: node --version da 22.0.0 y versiones-builder.env dice 22.11.0"
            ),
            "{dicho}"
        );
    }

    #[test]
    fn preparar_corre_frena_si_claude_fuera_de_usr() {
        if !bash_disponible() {
            eprintln!("sin bash: se saltea preparar_corre_frena_si_claude_fuera_de_usr");
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        let prefijo = format!("{}/", p.real(&p.prefijo).display());
        let salida = p.correr_con(&[("ROOT_PREFIJO_USR", prefijo.clone())]);
        assert!(!salida.status.success(), "debe salir distinto de 0");
        let dicho = texto(&salida);
        assert!(dicho.contains("mal claude"), "{dicho}");
        let hallado = p.real(&p.usr.join("claude")).display().to_string();
        assert!(
            dicho.contains(&hallado),
            "nombra la ruta real de claude: {dicho}"
        );
        assert!(
            dicho.contains(&prefijo),
            "nombra el prefijo esperado: {dicho}"
        );
    }

    #[test]
    fn preparar_corre_frena_si_node_fuera_de_usr() {
        if !bash_disponible() {
            eprintln!("sin bash: se saltea preparar_corre_frena_si_node_fuera_de_usr");
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        // claude queda bajo el prefijo, node no: el guion tiene que frenar por node.
        let prefijo = format!("{}/", p.real(&p.usr).display());
        let salida = p.correr_con(&[("ROOT_PREFIJO_USR", prefijo.clone())]);
        assert!(!salida.status.success(), "debe salir distinto de 0");
        let dicho = texto(&salida);
        assert!(dicho.contains("mal node"), "{dicho}");
        let hallado = p.real(&p.falsos.join("node")).display().to_string();
        assert!(
            dicho.contains(&hallado),
            "nombra la ruta real de node: {dicho}"
        );
        assert!(
            dicho.contains(&prefijo),
            "nombra el prefijo esperado: {dicho}"
        );
    }

    #[test]
    fn preparar_corre_revisa_claude_por_ruta_real_del_enlace() {
        if !bash_disponible() {
            eprintln!("sin bash: se saltea preparar_corre_revisa_claude_por_ruta_real_del_enlace");
            return;
        }
        falta_guion(PREPARAR);
        // falsos/claude es un enlace a usr/claude. Con prefijo = falsos/ la ruta del enlace
        // cae bajo falsos/, pero la real no. Solo frena si el guion mira la ruta real.
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        let prefijo = format!("{}/", p.real(&p.falsos).display());
        let salida = p.correr_con(&[("ROOT_PREFIJO_USR", prefijo.clone())]);
        assert!(!salida.status.success(), "debe salir distinto de 0");
        let dicho = texto(&salida);
        assert!(dicho.contains("mal claude"), "{dicho}");
        let hallado = p.real(&p.usr.join("claude")).display().to_string();
        assert!(
            dicho.contains(&hallado),
            "nombra la ruta real de claude: {dicho}"
        );
    }

    #[test]
    fn preparar_corre_frena_si_claude_no_se_encuentra() {
        if !bash_disponible() {
            eprintln!("sin bash: se saltea preparar_corre_frena_si_claude_no_se_encuentra");
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        let vacio = p.raiz.path().join("vacio");
        fs::create_dir_all(&vacio).expect("carpeta vacía");
        let salida = p.correr_con(&[("ROOT_PATH_BUILDER", vacio.display().to_string())]);
        assert!(!salida.status.success(), "debe salir distinto de 0");
        let dicho = texto(&salida);
        assert!(dicho.contains("mal claude"), "{dicho}");
    }

    /// Ruta de preparar-runtime.sh: sus valores de Rust son la referencia de preparar-corre.sh.
    const RUNTIME: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tools/colab/preparar-runtime.sh"
    );

    /// Valor de `export NOMBRE=valor` en el guion. Sale con pánico si falta la línea.
    fn valor_export_en_runtime(guion: &str, nombre: &str) -> String {
        let inicio = format!("export {nombre}=");
        guion
            .lines()
            .find_map(|l| l.strip_prefix(&inicio))
            .unwrap_or_else(|| panic!("falta `export {nombre}=` en preparar-runtime.sh"))
            .to_string()
    }

    /// Valor por omisión de `RAIZ="${RAIZ:-valor}"` en el guion de corre. Sale con pánico si falta.
    fn omision_en_corre(guion: &str, raiz: &str) -> String {
        let inicio = format!("{raiz}=\"${{{raiz}:-");
        let resto = guion
            .lines()
            .find_map(|l| l.strip_prefix(&inicio))
            .unwrap_or_else(|| panic!("falta {raiz} con valor por omisión en preparar-corre.sh"));
        resto
            .strip_suffix("}\"")
            .unwrap_or_else(|| panic!("la línea de {raiz} debe cerrar con }}\""))
            .to_string()
    }

    #[test]
    fn preparar_corre_rust_igual_que_preparar_runtime() {
        falta_guion(PREPARAR);
        falta_guion(RUNTIME);
        let corre = fs::read_to_string(PREPARAR).expect("lee preparar-corre.sh");
        let runtime = fs::read_to_string(RUNTIME).expect("lee preparar-runtime.sh");
        for (nombre, raiz) in [
            ("RUSTUP_HOME", "ROOT_RUSTUP_HOME"),
            ("CARGO_HOME", "ROOT_CARGO_HOME"),
        ] {
            let esperado = valor_export_en_runtime(&runtime, nombre);
            let hallado = omision_en_corre(&corre, raiz);
            assert_eq!(
                hallado, esperado,
                "{raiz} de preparar-corre.sh debe ser igual a {nombre} de preparar-runtime.sh"
            );
        }
    }

    #[test]
    fn preparar_corre_versiones_encuentra_rustc_bajo_cargo_home() {
        if !bash_disponible() {
            eprintln!(
                "sin bash: se saltea preparar_corre_versiones_encuentra_rustc_bajo_cargo_home"
            );
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        // El rustc falso vive solo bajo la raíz temporal, como /usr/local/cargo/bin.
        fs::remove_file(p.falsos.join("rustc")).expect("quita el rustc de falsos");
        let cargo = p.raiz.path().join("usr/local/cargo");
        fs::create_dir_all(cargo.join("bin")).expect("carpeta bin de cargo");
        escribir_ejecutable(
            &cargo.join("bin/rustc"),
            "#!/bin/sh\necho 'rustc 1.91.0 (abc 2026-01-01)'\n",
        );
        // El PATH de la prueba no trae el rustc real de /root/.cargo/bin.
        let path = format!("{}:/usr/bin:/bin", p.falsos.display());
        // La revisión del builder también busca rustc: su PATH incluye la carpeta bin de cargo.
        let path_builder = format!("{}:{}", p.falsos.display(), cargo.join("bin").display());
        let salida = p.correr_con(&[
            ("ROOT_CARGO_HOME", cargo.display().to_string()),
            ("PATH", path),
            ("ROOT_PATH_BUILDER", path_builder),
        ]);
        assert!(salida.status.success(), "{}", texto(&salida));
        assert!(
            texto(&salida).contains("paso versiones"),
            "{}",
            texto(&salida)
        );
    }

    /// PATH_FIJO del builder en bwrap.rs, leído del fuente: el módulo `bwrap` es privado de `corre`.
    const FUENTE_BWRAP: &str = include_str!("corre/bwrap.rs");

    fn path_fijo_de_bwrap() -> String {
        FUENTE_BWRAP
            .lines()
            .find_map(|l| l.strip_prefix("const PATH_FIJO: &str = \""))
            .and_then(|resto| resto.strip_suffix("\";"))
            .expect("falta PATH_FIJO en bwrap.rs")
            .to_string()
    }

    #[test]
    fn preparar_corre_path_builder_por_omision_es_path_fijo_de_bwrap() {
        falta_guion(PREPARAR);
        let corre = fs::read_to_string(PREPARAR).expect("lee preparar-corre.sh");
        let fijo = path_fijo_de_bwrap();
        assert!(
            fijo.starts_with("/usr/local/cargo/bin:"),
            "PATH_FIJO debe llevar cargo primero: {fijo}"
        );
        assert_eq!(
            omision_en_corre(&corre, "ROOT_PATH_BUILDER"),
            fijo,
            "ROOT_PATH_BUILDER de preparar-corre.sh debe ser igual a PATH_FIJO de bwrap.rs"
        );
    }

    #[test]
    fn preparar_corre_versiones_corre_el_entorno_del_builder_con_setpriv() {
        if !bash_disponible() {
            eprintln!(
                "sin bash: se saltea preparar_corre_versiones_corre_el_entorno_del_builder_con_setpriv"
            );
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        // El cargo falso anota RUSTUP_HOME y CARGO_HOME que recibe.
        let anota = p.raiz.path().join("cargo-anotado.txt");
        escribir_ejecutable(
            &p.falsos.join("cargo"),
            &format!(
                "#!/bin/sh\necho \"$RUSTUP_HOME $CARGO_HOME\" > '{}'\necho 'cargo 1.91.0 (abc 2026-01-01)'\n",
                anota.display()
            ),
        );
        let salida = p.correr();
        assert!(salida.status.success(), "{}", texto(&salida));

        let log = fs::read_to_string(&p.setpriv_log).expect("setpriv no corrió");
        assert!(
            log.contains("--reuid=1001 --regid=1001 --clear-groups env -i"),
            "{log}"
        );
        for nombre in ["cargo", "rustc", "node", "claude", "git"] {
            assert!(
                log.contains(&format!("{nombre} --version")),
                "falta {nombre}: {log}"
            );
        }

        let anotado = fs::read_to_string(&anota).expect("cargo no corrió");
        let partes: Vec<&str> = anotado.split_whitespace().collect();
        assert_eq!(
            partes.first().copied(),
            Some(
                p.raiz
                    .path()
                    .join("usr/local/rustup")
                    .to_str()
                    .expect("ruta")
            ),
            "{anotado}"
        );
        let cargo_home = Path::new(partes.get(1).copied().unwrap_or_default());
        assert!(cargo_home.starts_with(p.raiz.path()), "{anotado}");
        assert!(!cargo_home.exists(), "queda el CARGO_HOME temporal");
    }

    #[test]
    fn preparar_corre_frena_si_cargo_falla_con_el_entorno_del_builder() {
        if !bash_disponible() {
            eprintln!(
                "sin bash: se saltea preparar_corre_frena_si_cargo_falla_con_el_entorno_del_builder"
            );
            return;
        }
        falta_guion(PREPARAR);
        let p = Prep::nuevo("2.1.5 (Claude Code)", VERSIONES_OK);
        escribir_ejecutable(&p.red, "#!/bin/sh\necho red-ok\n");
        escribir_ejecutable(
            &p.falsos.join("cargo"),
            "#!/bin/sh\necho 'cargo: no encontrado' >&2\nexit 1\n",
        );
        let salida = p.correr();
        assert!(!salida.status.success(), "debe salir distinto de 0");
        let dicho = texto(&salida);
        assert!(dicho.contains("mal versiones: cargo"), "{dicho}");
        assert!(!dicho.contains("paso root-home"), "no debe seguir: {dicho}");
    }
}
