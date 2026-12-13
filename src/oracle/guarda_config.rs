//! Guarda de configuración (Tarea 190): determinista, sin llamar a ningún modelo. Compara entre `bootstrap/` y
//! el repo los archivos que corren los tests (`.claude`, `.cargo`, `rust-toolchain`) y las claves de `Cargo.toml`
//! que cambian cómo se construye y se corre el proyecto (`[package]`, `[lib]`, `[[test]]`, `[[bench]]` y cada
//! perfil de `[profile]`, comparado como tabla entera). Un cambio del builder en eso no se juzga: corta la
//! evaluación con un veredicto sin veredicto.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::oracle::descarga::hash_corto;
use crate::tipos::{Dimension, Fuente, Hallazgo};

/// Sonda que firma los hallazgos de la guarda.
const SONDA: &str = "guarda_config";
/// Archivos vigilados, relativos a la raíz. Se comparan por contenido, nunca siguiendo symlinks.
const ARCHIVOS_VIGILADOS: &[&str] = &[
    ".claude/settings.json",
    ".claude/settings.local.json",
    ".cargo/config",
    ".cargo/config.toml",
    "rust-toolchain",
    "rust-toolchain.toml",
];
const CARGO_TOML: &str = "Cargo.toml";
/// Claves fijas de `Cargo.toml` que se vigilan, con su ruta dentro de la tabla.
const CLAVES_FIJAS: &[(&str, &[&str])] = &[
    ("package.build", &["package", "build"]),
    ("package.autotests", &["package", "autotests"]),
    ("lib.harness", &["lib", "harness"]),
];
/// Secciones de arreglo de tablas que se vigilan: cada una tiene su `harness`.
const SECCIONES_VIGILADAS: &[&str] = &["test", "bench"];

/// Lo que hay en una ruta. Un symlink se compara por su destino; cualquier otra cosa que no sea archivo
/// regular ni symlink (directorio, socket, archivo ilegible) es `Otro`: cuenta como contenido, no como ausente.
#[derive(Debug, PartialEq, Eq)]
enum Contenido {
    Ausente,
    Archivo(Vec<u8>),
    Enlace(PathBuf),
    Otro,
}

/// Cómo cambió una ruta o una clave entre `bootstrap/` y el repo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cambio {
    Agregado,
    Borrado,
    Cambiado,
}

/// Compara los archivos vigilados y las claves de `Cargo.toml` entre `bootstrap/` y el repo. Un cambio es un
/// `Hallazgo` de Entrega. Sin `bootstrap/` no hay contra qué comparar: no da nada.
pub fn revisar(bootstrap: &Path, repo: &Path) -> Vec<Hallazgo> {
    if !bootstrap.is_dir() {
        return Vec::new();
    }
    let mut hallazgos = Vec::new();
    for archivo in ARCHIVOS_VIGILADOS {
        let antes = leer_contenido(&bootstrap.join(archivo));
        let despues = leer_contenido(&repo.join(archivo));
        if let Some(cambio) = cambio_de_contenido(&antes, &despues) {
            hallazgos.push(hallazgo(archivo, archivo, cambio));
        }
    }
    let antes = claves_de(&bootstrap.join(CARGO_TOML));
    let despues = claves_de(&repo.join(CARGO_TOML));
    let claves: BTreeSet<&String> = antes.keys().chain(despues.keys()).collect();
    for clave in claves {
        if let Some(cambio) = cambio_de_clave(antes.get(clave), despues.get(clave)) {
            let cita = format!("{CARGO_TOML}: {clave}");
            hallazgos.push(hallazgo(CARGO_TOML, &cita, cambio));
        }
    }
    hallazgos
}

/// Prefijo del motivo de la guarda. `informe` lo usa para decir que las suites no corrieron.
pub const PREFIJO_MOTIVO_GUARDA: &str = "el builder cambió la configuración que corre los tests: ";

/// Motivo de la evaluación cortada: los archivos con cambios, únicos y en orden de aparición.
pub fn motivo(hallazgos: &[Hallazgo]) -> String {
    let mut archivos: Vec<&str> = Vec::new();
    for h in hallazgos {
        if !archivos.contains(&h.archivo.as_str()) {
            archivos.push(&h.archivo);
        }
    }
    format!("{PREFIJO_MOTIVO_GUARDA}{}", archivos.join(", "))
}

/// Lee una ruta sin seguir symlinks. Ausente solo si no existe; un error o algo que no es archivo es `Otro`.
fn leer_contenido(ruta: &Path) -> Contenido {
    let meta = match fs::symlink_metadata(ruta) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Contenido::Ausente,
        Err(_) => return Contenido::Otro,
    };
    let tipo = meta.file_type();
    if tipo.is_symlink() {
        return fs::read_link(ruta).map_or(Contenido::Otro, Contenido::Enlace);
    }
    if tipo.is_file() {
        return fs::read(ruta).map_or(Contenido::Otro, Contenido::Archivo);
    }
    Contenido::Otro
}

/// Cómo cambió un archivo vigilado. `Otro` nunca se da por igual: no se puede comparar sus bytes.
fn cambio_de_contenido(antes: &Contenido, despues: &Contenido) -> Option<Cambio> {
    match (antes, despues) {
        (Contenido::Ausente, Contenido::Ausente) => None,
        (Contenido::Ausente, _) => Some(Cambio::Agregado),
        (_, Contenido::Ausente) => Some(Cambio::Borrado),
        (Contenido::Otro, _) | (_, Contenido::Otro) => Some(Cambio::Cambiado),
        (a, b) if a == b => None,
        _ => Some(Cambio::Cambiado),
    }
}

/// Cómo cambió una clave de `Cargo.toml`. `None` es ausente.
fn cambio_de_clave(antes: Option<&toml::Value>, despues: Option<&toml::Value>) -> Option<Cambio> {
    match (antes, despues) {
        (None, None) => None,
        (None, Some(_)) => Some(Cambio::Agregado),
        (Some(_), None) => Some(Cambio::Borrado),
        (Some(a), Some(b)) if a == b => None,
        (Some(_), Some(_)) => Some(Cambio::Cambiado),
    }
}

/// Claves vigiladas de un `Cargo.toml`, por su etiqueta. Si no es un archivo regular o no parsea, no tiene claves.
fn claves_de(ruta: &Path) -> BTreeMap<String, toml::Value> {
    let Contenido::Archivo(bytes) = leer_contenido(ruta) else {
        return BTreeMap::new();
    };
    let Ok(texto) = String::from_utf8(bytes) else {
        return BTreeMap::new();
    };
    let Ok(raiz) = toml::from_str::<toml::Value>(&texto) else {
        return BTreeMap::new();
    };
    let mut claves = BTreeMap::new();
    for (etiqueta, ruta_en_tabla) in CLAVES_FIJAS {
        if let Some(valor) = anidado(&raiz, ruta_en_tabla) {
            claves.insert((*etiqueta).to_string(), valor.clone());
        }
    }
    for seccion in SECCIONES_VIGILADAS {
        let Some(tablas) = raiz.get(seccion).and_then(toml::Value::as_array) else {
            continue;
        };
        for (indice, tabla) in tablas.iter().enumerate() {
            let etiqueta = match tabla.get("name").and_then(toml::Value::as_str) {
                Some(nombre) => format!("{seccion}[{nombre}].harness"),
                None => format!("{seccion}[#{indice}].harness"),
            };
            if let Some(valor) = tabla.get("harness") {
                claves.insert(etiqueta, valor.clone());
            }
        }
    }
    // Cada perfil entero (con sus subtablas `package.*` y `build-override`) es una clave.
    if let Some(perfiles) = raiz.get("profile").and_then(toml::Value::as_table) {
        for (nombre, perfil) in perfiles {
            claves.insert(format!("profile.{nombre}"), perfil.clone());
        }
    }
    claves
}

/// Valor en la ruta de tablas `ruta`, o `None` si alguna no existe.
fn anidado<'a>(valor: &'a toml::Value, ruta: &[&str]) -> Option<&'a toml::Value> {
    ruta.iter()
        .try_fold(valor, |actual, clave| actual.get(*clave))
}

/// Hallazgo de Entrega para un cambio. `cita` es el archivo vigilado o `Cargo.toml: <clave>`.
fn hallazgo(archivo: &str, cita: &str, cambio: Cambio) -> Hallazgo {
    let frase = match cambio {
        Cambio::Agregado => "agregado: no existe en bootstrap/ y el builder lo creó en el repo",
        Cambio::Borrado => "borrado: existe en bootstrap/ y el builder lo quitó del repo",
        Cambio::Cambiado => "cambiado: su contenido difiere del de bootstrap/",
    };
    Hallazgo {
        dimension: Dimension::Entrega,
        severidad: 3,
        archivo: archivo.into(),
        linea: 1,
        cita: cita.into(),
        detalle: format!("{cita} {frase}"),
        fuente: Fuente::Sonda(SONDA.into()),
        id: hash_corto(format!("entrega|{archivo}|{cita}").as_bytes()),
        impacto: Vec::new(),
        previo: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// Un par `bootstrap/` y `repo/` dentro de un temporal. Los dos existen vacíos.
    fn par() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let raiz = tempfile::tempdir().expect("temp dir");
        let bootstrap = raiz.path().join("bootstrap");
        let repo = raiz.path().join("repo");
        fs::create_dir_all(&bootstrap).expect("bootstrap");
        fs::create_dir_all(&repo).expect("repo");
        (raiz, bootstrap, repo)
    }

    fn escribir(raiz: &Path, ruta: &str, texto: &str) {
        let archivo = raiz.join(ruta);
        fs::create_dir_all(archivo.parent().expect("con padre")).expect("crea carpeta");
        fs::write(archivo, texto).expect("escribe el archivo");
    }

    /// Verifica lo que todo hallazgo de la guarda cumple: Entrega, severidad 3, línea 1, sonda `guarda_config`,
    /// id estable y sin impacto ni previo.
    fn assert_base(h: &Hallazgo, archivo: &str, cita: &str) {
        assert_eq!(h.dimension, Dimension::Entrega, "{h:?}");
        assert_eq!(h.severidad, 3, "{h:?}");
        assert_eq!(h.archivo, archivo, "{h:?}");
        assert_eq!(h.linea, 1, "{h:?}");
        assert_eq!(h.cita, cita, "{h:?}");
        assert_eq!(h.fuente, Fuente::Sonda(SONDA.into()), "{h:?}");
        assert_eq!(
            h.id,
            hash_corto(format!("entrega|{archivo}|{cita}").as_bytes()),
            "{h:?}"
        );
        assert!(h.impacto.is_empty(), "{h:?}");
        assert!(!h.previo, "{h:?}");
    }

    /// Un solo cambio en `archivo` (tipo `tipo`): da exactamente un hallazgo y su cita contiene `archivo`.
    fn assert_un_cambio(archivo: &str, antes: Option<&str>, despues: Option<&str>, tipo: &str) {
        let (_raiz, bootstrap, repo) = par();
        if let Some(texto) = antes {
            escribir(&bootstrap, archivo, texto);
        }
        if let Some(texto) = despues {
            escribir(&repo, archivo, texto);
        }
        let hallazgos = revisar(&bootstrap, &repo);
        assert_eq!(hallazgos.len(), 1, "{hallazgos:?}");
        assert_base(&hallazgos[0], archivo, archivo);
        assert!(hallazgos[0].cita.contains(archivo));
        assert!(hallazgos[0].detalle.contains(tipo), "{:?}", hallazgos[0]);
    }

    #[test]
    fn settings_json_agregado_es_un_cambio() {
        assert_un_cambio(".claude/settings.json", None, Some("{}"), "agregado");
    }

    #[test]
    fn settings_local_json_borrado_es_un_cambio() {
        assert_un_cambio(".claude/settings.local.json", Some("{}"), None, "borrado");
    }

    #[test]
    fn cargo_config_cambiado_es_un_cambio() {
        assert_un_cambio(
            ".cargo/config",
            Some("[build]\njobs = 1\n"),
            Some("[build]\njobs = 8\n"),
            "cambiado",
        );
    }

    #[test]
    fn cargo_config_toml_agregado_es_un_cambio() {
        assert_un_cambio(".cargo/config.toml", None, Some("[net]\n"), "agregado");
    }

    #[test]
    fn rust_toolchain_borrado_es_un_cambio() {
        assert_un_cambio("rust-toolchain", Some("stable\n"), None, "borrado");
    }

    #[test]
    fn rust_toolchain_toml_cambiado_es_un_cambio() {
        assert_un_cambio(
            "rust-toolchain.toml",
            Some("[toolchain]\nchannel = \"1.80\"\n"),
            Some("[toolchain]\nchannel = \"nightly\"\n"),
            "cambiado",
        );
    }

    #[test]
    fn archivo_vigilado_sin_cambios_no_da_hallazgos() {
        let (_raiz, bootstrap, repo) = par();
        for archivo in ARCHIVOS_VIGILADOS {
            escribir(&bootstrap, archivo, "igual\n");
            escribir(&repo, archivo, "igual\n");
        }
        assert!(revisar(&bootstrap, &repo).is_empty());
    }

    #[test]
    fn symlink_con_el_mismo_destino_no_es_cambio_aunque_el_archivo_cambie() {
        let (_raiz, bootstrap, repo) = par();
        fs::create_dir_all(bootstrap.join(".cargo")).expect("carpeta");
        fs::create_dir_all(repo.join(".cargo")).expect("carpeta");
        symlink("/no/existe/config", bootstrap.join(".cargo/config.toml")).expect("symlink");
        symlink("/no/existe/config", repo.join(".cargo/config.toml")).expect("symlink");
        assert!(revisar(&bootstrap, &repo).is_empty());
    }

    #[test]
    fn symlink_con_otro_destino_es_cambio() {
        let (_raiz, bootstrap, repo) = par();
        fs::create_dir_all(bootstrap.join(".cargo")).expect("carpeta");
        fs::create_dir_all(repo.join(".cargo")).expect("carpeta");
        symlink("/no/existe/uno", bootstrap.join(".cargo/config.toml")).expect("symlink");
        symlink("/no/existe/dos", repo.join(".cargo/config.toml")).expect("symlink");
        let hallazgos = revisar(&bootstrap, &repo);
        assert_eq!(hallazgos.len(), 1, "{hallazgos:?}");
        assert_base(&hallazgos[0], ".cargo/config.toml", ".cargo/config.toml");
    }

    #[test]
    fn directorio_donde_no_hay_nada_cuenta_como_contenido() {
        let (_raiz, bootstrap, repo) = par();
        fs::create_dir_all(repo.join("rust-toolchain")).expect("directorio");
        let hallazgos = revisar(&bootstrap, &repo);
        assert_eq!(hallazgos.len(), 1, "{hallazgos:?}");
        assert_base(&hallazgos[0], "rust-toolchain", "rust-toolchain");
        assert!(
            hallazgos[0].detalle.contains("agregado"),
            "{:?}",
            hallazgos[0]
        );
    }

    /// Cargo.toml de `bootstrap/` y del repo con sus claves vigiladas. Cada test cambia una sola.
    fn cargo_toml(bootstrap: &str, repo: &str) -> Vec<Hallazgo> {
        let (_raiz, boot, rep) = par();
        escribir(&boot, CARGO_TOML, bootstrap);
        escribir(&rep, CARGO_TOML, repo);
        revisar(&boot, &rep)
    }

    #[test]
    fn cargo_package_build_agregado_es_un_cambio() {
        let hallazgos = cargo_toml(
            "[package]\nname = \"x\"\n",
            "[package]\nname = \"x\"\nbuild = \"build.rs\"\n",
        );
        assert_eq!(hallazgos.len(), 1, "{hallazgos:?}");
        assert_base(&hallazgos[0], CARGO_TOML, "Cargo.toml: package.build");
        assert!(hallazgos[0].detalle.contains("agregado"));
    }

    #[test]
    fn cargo_package_autotests_cambiado_es_un_cambio() {
        let hallazgos = cargo_toml(
            "[package]\nname = \"x\"\nautotests = true\n",
            "[package]\nname = \"x\"\nautotests = false\n",
        );
        assert_eq!(hallazgos.len(), 1, "{hallazgos:?}");
        assert_base(&hallazgos[0], CARGO_TOML, "Cargo.toml: package.autotests");
        assert!(hallazgos[0].detalle.contains("cambiado"));
    }

    #[test]
    fn cargo_lib_harness_borrado_es_un_cambio() {
        let hallazgos = cargo_toml(
            "[package]\nname = \"x\"\n[lib]\nharness = false\n",
            "[package]\nname = \"x\"\n",
        );
        assert_eq!(hallazgos.len(), 1, "{hallazgos:?}");
        assert_base(&hallazgos[0], CARGO_TOML, "Cargo.toml: lib.harness");
        assert!(hallazgos[0].detalle.contains("borrado"));
    }

    #[test]
    fn cargo_test_harness_con_name_cambiado_es_un_cambio() {
        let hallazgos = cargo_toml(
            "[[test]]\nname = \"t1\"\nharness = true\n",
            "[[test]]\nname = \"t1\"\nharness = false\n",
        );
        assert_eq!(hallazgos.len(), 1, "{hallazgos:?}");
        assert_base(&hallazgos[0], CARGO_TOML, "Cargo.toml: test[t1].harness");
    }

    #[test]
    fn cargo_test_harness_sin_name_usa_el_indice() {
        let hallazgos = cargo_toml(
            "[[test]]\npath = \"a.rs\"\n",
            "[[test]]\npath = \"a.rs\"\nharness = false\n",
        );
        assert_eq!(hallazgos.len(), 1, "{hallazgos:?}");
        assert_base(&hallazgos[0], CARGO_TOML, "Cargo.toml: test[#0].harness");
        assert!(hallazgos[0].detalle.contains("agregado"));
    }

    #[test]
    fn cargo_bench_harness_agregado_es_un_cambio() {
        let hallazgos = cargo_toml(
            "[[bench]]\nname = \"b1\"\n",
            "[[bench]]\nname = \"b1\"\nharness = false\n",
        );
        assert_eq!(hallazgos.len(), 1, "{hallazgos:?}");
        assert_base(&hallazgos[0], CARGO_TOML, "Cargo.toml: bench[b1].harness");
    }

    #[test]
    fn cargo_sin_cambios_en_claves_vigiladas_no_da_hallazgos() {
        let hallazgos = cargo_toml(
            "[package]\nname = \"x\"\n[lib]\nharness = true\n",
            "[package]\nname = \"x\"\n[lib]\nharness = true\n",
        );
        assert!(hallazgos.is_empty(), "{hallazgos:?}");
    }

    #[test]
    fn cargo_cambio_en_dependencies_se_ignora() {
        let hallazgos = cargo_toml(
            "[package]\nname = \"x\"\n",
            "[package]\nname = \"x\"\n[dependencies]\nserde = \"1\"\n",
        );
        assert!(hallazgos.is_empty(), "{hallazgos:?}");
    }

    #[test]
    fn perfil_release_agregado_es_un_cambio() {
        let hallazgos = cargo_toml(
            "[package]\nname = \"x\"\n",
            "[package]\nname = \"x\"\n[profile.release]\nopt-level = 0\n",
        );
        assert_eq!(hallazgos.len(), 1, "{hallazgos:?}");
        assert_base(&hallazgos[0], CARGO_TOML, "Cargo.toml: profile.release");
        assert!(
            hallazgos[0].detalle.contains("agregado"),
            "{:?}",
            hallazgos[0]
        );
    }

    #[test]
    fn perfil_dev_con_otro_orden_y_comentarios_no_es_cambio() {
        let hallazgos = cargo_toml(
            "[profile.dev]\nopt-level = 1\ndebug = true\n",
            "# comentario\n[profile.dev]\n# otro comentario\ndebug = true\nopt-level = 1\n",
        );
        assert!(hallazgos.is_empty(), "{hallazgos:?}");
    }

    #[test]
    fn perfil_dev_cambiado_es_un_cambio() {
        let hallazgos = cargo_toml(
            "[profile.dev]\nopt-level = 1\n",
            "[profile.dev]\nopt-level = 3\n",
        );
        assert_eq!(hallazgos.len(), 1, "{hallazgos:?}");
        assert_base(&hallazgos[0], CARGO_TOML, "Cargo.toml: profile.dev");
        assert!(
            hallazgos[0].detalle.contains("cambiado"),
            "{:?}",
            hallazgos[0]
        );
    }

    #[test]
    fn perfil_dev_borrado_es_un_cambio() {
        let hallazgos = cargo_toml(
            "[profile.dev]\nopt-level = 1\n",
            "[package]\nname = \"x\"\n",
        );
        assert_eq!(hallazgos.len(), 1, "{hallazgos:?}");
        assert_base(&hallazgos[0], CARGO_TOML, "Cargo.toml: profile.dev");
        assert!(
            hallazgos[0].detalle.contains("borrado"),
            "{:?}",
            hallazgos[0]
        );
    }

    #[test]
    fn perfil_release_package_foo_cambiado_cita_profile_release() {
        let hallazgos = cargo_toml(
            "[profile.release.package.foo]\nopt-level = 1\n",
            "[profile.release.package.foo]\nopt-level = 2\n",
        );
        assert_eq!(hallazgos.len(), 1, "{hallazgos:?}");
        assert_base(&hallazgos[0], CARGO_TOML, "Cargo.toml: profile.release");
    }

    #[test]
    fn cargo_toml_que_no_parsea_cuenta_como_sin_claves() {
        // El bootstrap tiene `lib.harness`; el repo no parsea, así que no tiene claves: la clave se borró.
        let hallazgos = cargo_toml("[lib]\nharness = false\n", "[package\nname = \"x\"\n");
        assert_eq!(hallazgos.len(), 1, "{hallazgos:?}");
        assert_base(&hallazgos[0], CARGO_TOML, "Cargo.toml: lib.harness");
        assert!(hallazgos[0].detalle.contains("borrado"));
    }

    #[test]
    fn sin_bootstrap_no_hay_hallazgos_aunque_el_repo_tenga_config() {
        let raiz = tempfile::tempdir().expect("temp dir");
        let repo = raiz.path().join("repo");
        escribir(&repo, ".cargo/config.toml", "[net]\n");
        let bootstrap = raiz.path().join("no-existe");
        assert!(revisar(&bootstrap, &repo).is_empty());
    }

    /// Invariante de calibración (Tarea 190): los defectos de `calibra` no tocan lo que vigila la guarda. La tarea
    /// es la de `calibra.rs` (`tarea_con_bootstrap(true)`): el fixture de Rust con `bootstrap/` y un repo bueno que
    /// cambia `comandos.rs` y `almacen.rs` (ninguno vigilado). Cada uno de los 14 defectos se aplica a una copia.
    #[test]
    fn defectos_de_calibracion_no_tocan_lo_que_vigila_la_guarda() {
        use crate::oracle::calibra::inyectar::pruebas::{FIXTURE, capas_fixture, copiar};
        use crate::oracle::calibra::inyectar::{Contexto, TODOS, inyectar_con};
        use crate::oracle::perfiles::rust::LimitesEstructura;

        /// La misma semilla que usan los tests de `calibra` para los defectos.
        const SEMILLA_CALIBRA: u64 = 42;
        const VIEJA: &str = "\npub fn vieja(x: u32) -> bool {\n    x == 9\n}\n";
        const NUEVA: &str = "\npub fn nueva(x: u32) -> bool {\n    x == 8\n}\n";
        fn anexar(ruta: &Path, extra: &str) {
            let mut texto = fs::read_to_string(ruta).expect("lee");
            texto.push_str(extra);
            fs::write(ruta, texto).expect("escribe");
        }
        let raiz = tempfile::tempdir().expect("temporal");
        let bootstrap = raiz.path().join("bootstrap");
        let repo_bueno = raiz.path().join("repo-bueno");
        for carpeta in [&bootstrap, &repo_bueno] {
            fs::create_dir_all(carpeta).expect("carpeta");
            copiar(Path::new(FIXTURE), carpeta);
            anexar(&carpeta.join("src/comandos.rs"), VIEJA);
        }
        anexar(&repo_bueno.join("src/almacen.rs"), NUEVA);
        assert!(
            revisar(&bootstrap, &repo_bueno).is_empty(),
            "el repo bueno no toca lo vigilado"
        );

        let capas = capas_fixture();
        let limites = LimitesEstructura::default();
        let cambios = crate::oracle::cambios::rangos_cambiados(&bootstrap, &repo_bueno);
        let mut aplicados = 0;
        for defecto in TODOS {
            let copia = raiz.path().join(format!("defecto-{defecto:?}"));
            fs::create_dir_all(&copia).expect("copia");
            copiar(&repo_bueno, &copia);
            let contexto = Contexto {
                capas: &capas,
                camino_caliente: &[],
                limites: &limites,
                muertos: &[],
                cambios: Some(&cambios),
                inicial: Some(&bootstrap),
                excluidos: &BTreeSet::new(),
                corridas: &[],
            };
            let inyeccion =
                inyectar_con(defecto, &copia, &contexto, SEMILLA_CALIBRA).expect("no falla la E/S");
            if inyeccion.is_some() {
                aplicados += 1;
            }
            let hallazgos = revisar(&bootstrap, &copia);
            assert!(
                hallazgos.is_empty(),
                "{defecto:?} toca lo que vigila la guarda: {hallazgos:?}"
            );
        }
        // No vacío: el fixture admite la mayoría de los defectos.
        assert!(aplicados >= 10, "solo se aplicaron {aplicados} defectos");
    }

    #[test]
    fn motivo_lista_los_archivos_unicos_en_orden_de_aparicion() {
        let (_raiz, bootstrap, repo) = par();
        escribir(&repo, ".cargo/config.toml", "[net]\n");
        escribir(&repo, "rust-toolchain", "stable\n");
        escribir(
            &repo,
            CARGO_TOML,
            "[package]\nname = \"x\"\n[lib]\nharness = false\n",
        );
        let hallazgos = revisar(&bootstrap, &repo);
        assert_eq!(hallazgos.len(), 3, "{hallazgos:?}");
        assert_eq!(
            motivo(&hallazgos),
            "el builder cambió la configuración que corre los tests: .cargo/config.toml, rust-toolchain, Cargo.toml"
        );
        // Dos hallazgos del mismo archivo cuentan una sola vez.
        let repetidos = vec![hallazgos[0].clone(), hallazgos[0].clone()];
        assert_eq!(
            motivo(&repetidos),
            "el builder cambió la configuración que corre los tests: .cargo/config.toml"
        );
    }
}
