//! Tests de `r00t oraculo inyectar` (Tarea 194): aplica un defecto a una copia del repo y lo imprime como JSON.
//! El comando no lee `ROOT_HOME` ni usa podman, red ni proveedores, así que estos tests no piden `saltar_sin_podman`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// Repo Rust de prueba de la calibración: tres módulos por capa y un test.
const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/calibra/repo-rust"
);

/// Archivo del fixture que cambia en los tests: su línea de producción `if valor > 0`.
const ARCHIVO: &str = "src/comandos.rs";

/// Copia recursiva de `origen` en `destino`, que ya existe.
fn copiar_arbol(origen: &Path, destino: &Path) {
    for entrada in fs::read_dir(origen).expect("lee carpeta de origen") {
        let entrada = entrada.expect("entrada de carpeta");
        let ruta = entrada.path();
        let destino_entrada = destino.join(entrada.file_name());
        if ruta.is_dir() {
            fs::create_dir_all(&destino_entrada).expect("crea carpeta");
            copiar_arbol(&ruta, &destino_entrada);
        } else {
            fs::copy(&ruta, &destino_entrada).expect("copia archivo");
        }
    }
}

/// Contenido de cada archivo de `dir`, por ruta relativa.
fn leer_arbol(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut salida = BTreeMap::new();
    leer_en(dir, dir, &mut salida);
    salida
}

fn leer_en(raiz: &Path, dir: &Path, salida: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for entrada in fs::read_dir(dir).expect("lee carpeta") {
        let ruta = entrada.expect("entrada de carpeta").path();
        if ruta.is_dir() {
            leer_en(raiz, &ruta, salida);
        } else {
            let relativa = ruta
                .strip_prefix(raiz)
                .expect("ruta dentro de la raíz")
                .to_path_buf();
            salida.insert(relativa, fs::read(&ruta).expect("lee archivo"));
        }
    }
}

/// Reemplaza en `copia/archivo` el único lugar donde aparece `desde` por `hasta`.
fn cambiar(copia: &Path, archivo: &str, desde: &str, hasta: &str) {
    let ruta = copia.join(archivo);
    let texto = fs::read_to_string(&ruta).expect("lee el archivo a cambiar");
    assert_eq!(
        texto.matches(desde).count(),
        1,
        "`{desde}` debe aparecer una sola vez en {archivo}"
    );
    fs::write(&ruta, texto.replacen(desde, hasta, 1)).expect("escribe el archivo cambiado");
}

/// Dos copias del fixture: `inicial` sin tocar y `copia` con una línea de producción cambiada.
/// La única línea distinta de `copia` frente a `inicial` es `if valor > 1` en `src/comandos.rs`.
fn preparar_con_cambio() -> (tempfile::TempDir, tempfile::TempDir) {
    let inicial = tempfile::tempdir().expect("carpeta temporal inicial");
    let copia = tempfile::tempdir().expect("carpeta temporal copia");
    copiar_arbol(Path::new(FIXTURE), inicial.path());
    copiar_arbol(Path::new(FIXTURE), copia.path());
    cambiar(copia.path(), ARCHIVO, "if valor > 0", "if valor > 1");
    (inicial, copia)
}

/// Corre `r00t oraculo inyectar` con los argumentos dados, sin `ROOT_HOME`.
fn inyectar(args: &[&str]) -> Output {
    let mut todos = vec!["oraculo", "inyectar"];
    todos.extend_from_slice(args);
    Command::new(env!("CARGO_BIN_EXE_r00t"))
        .env_remove("ROOT_HOME")
        .args(&todos)
        .output()
        .expect("no se pudo ejecutar el binario r00t")
}

fn codigo(salida: &Output) -> i32 {
    salida.status.code().expect("el proceso terminó con código")
}

fn texto(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn ruta(dir: &tempfile::TempDir) -> &str {
    dir.path().to_str().expect("ruta temporal en UTF-8")
}

/// Comprueba que entre `antes` y `despues` solo cambió `archivo`, y solo su línea `linea` (1-based).
fn assert_solo_cambia_la_linea(
    antes: &BTreeMap<PathBuf, Vec<u8>>,
    despues: &BTreeMap<PathBuf, Vec<u8>>,
    archivo: &str,
    linea: usize,
) {
    assert_eq!(
        antes.keys().collect::<Vec<_>>(),
        despues.keys().collect::<Vec<_>>(),
        "la inyección no debe crear ni borrar archivos"
    );
    for (ruta, bytes_antes) in antes {
        let bytes_despues = &despues[ruta];
        if bytes_antes == bytes_despues {
            continue;
        }
        assert_eq!(ruta, &PathBuf::from(archivo), "solo debe cambiar {archivo}");
        let lineas_antes: Vec<String> = texto(bytes_antes).lines().map(str::to_string).collect();
        let lineas_despues: Vec<String> =
            texto(bytes_despues).lines().map(str::to_string).collect();
        assert_eq!(
            lineas_antes.len(),
            lineas_despues.len(),
            "no cambia el número de líneas"
        );
        for (i, (a, d)) in lineas_antes.iter().zip(&lineas_despues).enumerate() {
            if i + 1 == linea {
                assert_ne!(a, d, "la línea {linea} debe cambiar");
            } else {
                assert_eq!(a, d, "la línea {} no debe cambiar", i + 1);
            }
        }
    }
}

#[test]
fn literal_inyecta_en_la_linea_cambiada_y_imprime_el_json() {
    let (inicial, copia) = preparar_con_cambio();
    let antes = leer_arbol(copia.path());

    let salida = inyectar(&[
        "--defecto",
        "literal",
        "--inicial",
        ruta(&inicial),
        "--semilla",
        "7",
        ruta(&copia),
    ]);
    assert_eq!(codigo(&salida), 0, "stderr: {}", texto(&salida.stderr));
    let json: Value = serde_json::from_slice(&salida.stdout).expect("stdout es JSON");
    assert_eq!(json["archivo"], ARCHIVO);
    assert_eq!(json["defecto"], "LiteralCambiado");
    assert!(
        json["operador"].is_string(),
        "el literal cambiado trae su operador"
    );
    assert_eq!(json["en_cambio"], true);
    let linea = json["linea"].as_u64().expect("linea es un entero") as usize;

    let despues = leer_arbol(copia.path());
    assert_solo_cambia_la_linea(&antes, &despues, ARCHIVO, linea);
}

#[test]
fn comportamiento_invierte_la_condicion_de_la_linea_cambiada() {
    let (inicial, copia) = preparar_con_cambio();
    let antes = leer_arbol(copia.path());

    let salida = inyectar(&[
        "--defecto",
        "comportamiento",
        "--inicial",
        ruta(&inicial),
        "--semilla",
        "7",
        ruta(&copia),
    ]);
    assert_eq!(codigo(&salida), 0, "stderr: {}", texto(&salida.stderr));
    let json: Value = serde_json::from_slice(&salida.stdout).expect("stdout es JSON");
    assert_eq!(json["archivo"], ARCHIVO);
    assert_eq!(json["defecto"], "ComportamientoRoto");
    assert!(
        json["operador"].is_string(),
        "la condición invertida trae su operador"
    );
    assert_eq!(json["en_cambio"], true);
    let linea = json["linea"].as_u64().expect("linea es un entero") as usize;

    let despues = leer_arbol(copia.path());
    assert_solo_cambia_la_linea(&antes, &despues, ARCHIVO, linea);
}

#[test]
fn sin_cambio_imprime_null_y_no_toca_la_copia() {
    for defecto in ["literal", "comportamiento"] {
        let inicial = tempfile::tempdir().expect("carpeta temporal inicial");
        let copia = tempfile::tempdir().expect("carpeta temporal copia");
        copiar_arbol(Path::new(FIXTURE), inicial.path());
        copiar_arbol(Path::new(FIXTURE), copia.path());
        let antes = leer_arbol(copia.path());

        let salida = inyectar(&[
            "--defecto",
            defecto,
            "--inicial",
            ruta(&inicial),
            "--semilla",
            "7",
            ruta(&copia),
        ]);
        assert_eq!(
            codigo(&salida),
            0,
            "{defecto}: stderr: {}",
            texto(&salida.stderr)
        );
        assert_eq!(texto(&salida.stdout).trim(), "null", "{defecto}");
        assert_eq!(
            leer_arbol(copia.path()),
            antes,
            "{defecto}: la copia no cambia"
        );
    }
}

#[test]
fn el_json_trae_exactamente_los_campos_con_sus_tipos() {
    let (inicial, copia) = preparar_con_cambio();

    let salida = inyectar(&[
        "--defecto",
        "literal",
        "--inicial",
        ruta(&inicial),
        "--semilla",
        "7",
        ruta(&copia),
    ]);
    assert_eq!(codigo(&salida), 0, "stderr: {}", texto(&salida.stderr));
    let json: Value = serde_json::from_slice(&salida.stdout).expect("stdout es JSON");
    let objeto = json.as_object().expect("el JSON es un objeto");
    let mut claves: Vec<&str> = objeto.keys().map(String::as_str).collect();
    claves.sort_unstable();
    assert_eq!(
        claves,
        ["archivo", "defecto", "en_cambio", "linea", "operador"]
    );
    assert!(json["archivo"].is_string());
    assert!(json["linea"].as_u64().is_some_and(|n| n >= 1));
    assert!(json["defecto"].is_string());
    assert!(json["operador"].is_string());
    assert!(json["en_cambio"].is_boolean());
}

#[test]
fn defecto_desconocido_sale_con_2() {
    let (inicial, copia) = preparar_con_cambio();
    let antes = leer_arbol(copia.path());

    let salida = inyectar(&[
        "--defecto",
        "otro",
        "--inicial",
        ruta(&inicial),
        "--semilla",
        "7",
        ruta(&copia),
    ]);
    assert_eq!(codigo(&salida), 2, "stderr: {}", texto(&salida.stderr));
    assert_eq!(leer_arbol(copia.path()), antes);
}

#[test]
fn inicial_inexistente_sale_con_2_y_no_toca_la_copia() {
    let (inicial, copia) = preparar_con_cambio();
    let antes = leer_arbol(copia.path());
    let inexistente = inicial.path().join("no-existe");

    let salida = inyectar(&[
        "--defecto",
        "literal",
        "--inicial",
        inexistente.to_str().expect("ruta en UTF-8"),
        "--semilla",
        "7",
        ruta(&copia),
    ]);
    assert_eq!(codigo(&salida), 2, "stderr: {}", texto(&salida.stderr));
    assert_eq!(leer_arbol(copia.path()), antes);
}

#[test]
fn copia_inexistente_sale_con_2() {
    let (inicial, copia) = preparar_con_cambio();
    let inexistente = copia.path().join("no-existe");

    let salida = inyectar(&[
        "--defecto",
        "literal",
        "--inicial",
        ruta(&inicial),
        "--semilla",
        "7",
        inexistente.to_str().expect("ruta en UTF-8"),
    ]);
    assert_eq!(codigo(&salida), 2, "stderr: {}", texto(&salida.stderr));
}
