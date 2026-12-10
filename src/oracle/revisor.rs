// Se quita cuando el revisor se conecta a `evaluar` (parte 5)
#![allow(dead_code)]

//! Impacto de cada trozo del cambio: qué tanto puede mover la nota un cambio dado, sin LLM.
//! Un trozo es un rango de líneas cambiadas del archivo nuevo, con su texto anterior y posterior.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Cuánto puede mover la nota un trozo. El orden va de menor a mayor.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Impacto {
    Nulo,
    Bajo,
    Medio,
    Alto,
}

/// Un rango cambiado del archivo nuevo, con lo que había antes y lo que hay ahora.
#[derive(Debug, Clone, PartialEq)]
pub struct Trozo {
    /// Ruta relativa con `/`.
    pub archivo: String,
    /// Rango en el archivo NUEVO, 1-based inclusivo.
    pub desde: u32,
    pub hasta: u32,
    /// Líneas que estaban en el archivo inicial y ya no están. Puede ser vacío.
    pub anterior: String,
    /// Texto de las líneas `desde..=hasta` del archivo nuevo.
    pub posterior: String,
    /// El rango cae después de `#[cfg(test)]` en su archivo.
    pub en_tests: bool,
}

/// Palabras de código que hacen riesgoso un cambio (se buscan en el código, sin comentarios ni textos).
const PALABRAS_DE_RIESGO: [&str; 13] = [
    "unsafe",
    "parse",
    "serialize",
    "deserialize",
    "encode",
    "decode",
    "unwrap",
    "expect",
    "map_err",
    "Mutex",
    "Atomic",
    "spawn",
    "as usize",
];

/// Prefijos de visibilidad que se quitan para ver si un cambio es solo de visibilidad.
const PREFIJOS_DE_VISIBILIDAD: [&str; 3] = ["pub(crate) ", "pub(super) ", "pub "];

/// Inicios de línea de una función pública cuya firma no debe cambiar sin revisión.
const INICIOS_DE_FIRMA_PUBLICA: [&str; 4] = [
    "pub fn ",
    "pub(crate) fn ",
    "pub async fn ",
    "pub(super) fn ",
];

pub fn impacto_de(trozo: &Trozo) -> Impacto {
    let lineas: Vec<&str> = trozo
        .anterior
        .lines()
        .chain(trozo.posterior.lines())
        .collect();
    if es_de_pruebas(&trozo.archivo)
        || trozo.en_tests
        || es_documentacion_o_lock(&trozo.archivo)
        || lineas.iter().all(|l| es_comentario_o_vacia(l))
    {
        return Impacto::Nulo;
    }
    if lineas.iter().all(|l| es_inocua(l)) || solo_cambia_visibilidad(trozo) {
        return Impacto::Bajo;
    }
    if lineas.iter().any(|l| tiene_riesgo_de_codigo(l)) || cambia_firma_publica(trozo) {
        return Impacto::Alto;
    }
    Impacto::Medio
}

/// Trozos de `inicial` a `repo`, por archivo y por rango. Orden estable por (archivo, desde).
pub(crate) fn trozos_de(inicial: &Path, repo: &Path) -> Vec<Trozo> {
    let mut salida = Vec::new();
    for (archivo, rangos) in super::cambios::rangos_cambiados(inicial, repo) {
        let Ok(texto_nuevo) = fs::read_to_string(repo.join(&archivo)) else {
            continue;
        };
        let texto_viejo = fs::read_to_string(inicial.join(&archivo)).unwrap_or_default();
        let nuevo: Vec<&str> = texto_nuevo.lines().collect();
        let viejo: Vec<&str> = texto_viejo.lines().collect();
        let primera_cfg_test = nuevo
            .iter()
            .position(|l| l.trim() == "#[cfg(test)]")
            .map(|i| i as u32 + 1);
        let anteriores = anteriores_por_rango(&viejo, &nuevo, &rangos);
        for ((desde, hasta), anterior) in rangos.iter().copied().zip(anteriores) {
            let posterior = nuevo
                .get((desde as usize - 1)..hasta as usize)
                .map(|lineas| lineas.join("\n"))
                .unwrap_or_default();
            salida.push(Trozo {
                archivo: archivo.clone(),
                desde,
                hasta,
                anterior,
                posterior,
                en_tests: primera_cfg_test.is_some_and(|cfg| desde > cfg),
            });
        }
    }
    salida.sort_by(|a, b| (&a.archivo, a.desde).cmp(&(&b.archivo, b.desde)));
    salida
}

/// Para cada rango de `rangos`, las líneas de `viejo` que quedaron fuera en ese mismo lugar.
/// Solo cuentan las que no aparecen en `nuevo` (diferencia de multiconjuntos, en orden).
fn anteriores_por_rango(viejo: &[&str], nuevo: &[&str], rangos: &[(u32, u32)]) -> Vec<String> {
    let mut restantes: HashMap<&str, usize> = HashMap::new();
    for linea in nuevo {
        *restantes.entry(linea).or_insert(0) += 1;
    }
    let mut sale = vec![false; viejo.len()];
    for (i, linea) in viejo.iter().enumerate() {
        match restantes.get_mut(linea) {
            Some(n) if *n > 0 => *n -= 1,
            _ => sale[i] = true,
        }
    }
    let mut en_rango = vec![false; nuevo.len()];
    for &(desde, hasta) in rangos {
        for i in (desde as usize - 1)..hasta as usize {
            if let Some(marca) = en_rango.get_mut(i) {
                *marca = true;
            }
        }
    }
    // Posición en `viejo` de cada línea que no cambió. Son una subsecuencia común de los dos
    // archivos, así que avanzar desde la última posición siempre la encuentra.
    let mut conservadas: Vec<(usize, usize)> = Vec::new();
    let mut pos = 0;
    for (j, linea) in nuevo.iter().enumerate() {
        if en_rango[j] {
            continue;
        }
        if let Some(k) = viejo[pos..].iter().position(|v| v == linea) {
            conservadas.push((j, pos + k));
            pos += k + 1;
        }
    }
    rangos
        .iter()
        .map(|&(desde, hasta)| {
            let inicio = desde as usize - 1;
            let fin = hasta as usize;
            // Entre la última línea conservada antes del rango y la primera después.
            let a = conservadas
                .iter()
                .rev()
                .find(|(j, _)| *j < inicio)
                .map_or(0, |(_, o)| o + 1);
            let b = conservadas
                .iter()
                .find(|(j, _)| *j >= fin)
                .map_or(viejo.len(), |(_, o)| *o);
            (a..b)
                .filter(|&i| sale[i])
                .map(|i| viejo[i])
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect()
}

fn es_de_pruebas(archivo: &str) -> bool {
    archivo.starts_with("tests/")
        || archivo.starts_with("benches/")
        || archivo.contains("/tests/")
        || archivo.contains("/benches/")
}

fn es_documentacion_o_lock(archivo: &str) -> bool {
    archivo.ends_with(".md") || archivo.rsplit('/').next() == Some("Cargo.lock")
}

/// Línea vacía, o comentario de línea (`//`, `///`, `//!`) o de bloque (`/*`, `*/`, `* texto`).
fn es_comentario_o_vacia(linea: &str) -> bool {
    let t = linea.trim();
    t.is_empty()
        || t.starts_with("//")
        || t.starts_with("/*")
        || t.starts_with("*/")
        || t == "*"
        || t.starts_with("* ")
}

/// Líneas que no cambian el comportamiento: comentarios, vacías, `use` y atributos.
fn es_inocua(linea: &str) -> bool {
    let t = linea.trim();
    es_comentario_o_vacia(linea)
        || t.starts_with("use ")
        || t.starts_with("pub use ")
        || t.starts_with("#[")
        || t.starts_with("#![")
}

/// El cambio sale igual después de quitar los prefijos de visibilidad, pero las líneas cambiaron.
fn solo_cambia_visibilidad(trozo: &Trozo) -> bool {
    let anterior: Vec<&str> = trozo.anterior.lines().collect();
    let posterior: Vec<&str> = trozo.posterior.lines().collect();
    if anterior == posterior {
        return false;
    }
    let sin_visibilidad =
        |lineas: &[&str]| -> Vec<String> { lineas.iter().map(|l| quitar_visibilidad(l)).collect() };
    sin_visibilidad(&anterior) == sin_visibilidad(&posterior)
}

fn quitar_visibilidad(linea: &str) -> String {
    let sangria = linea.len() - linea.trim_start().len();
    let resto = linea.trim_start();
    let resto = PREFIJOS_DE_VISIBILIDAD
        .iter()
        .find_map(|p| resto.strip_prefix(p))
        .unwrap_or(resto);
    format!("{}{}", &linea[..sangria], resto)
}

/// Una línea de `posterior` declara una función pública que no existía igual en `anterior`.
fn cambia_firma_publica(trozo: &Trozo) -> bool {
    trozo.posterior.lines().any(|linea| {
        let t = linea.trim_start();
        INICIOS_DE_FIRMA_PUBLICA.iter().any(|p| t.starts_with(p))
            && !trozo.anterior.lines().any(|a| a == linea)
    })
}

/// La parte de código de la línea: sin comentario de línea, y con el contenido de los textos
/// reemplazado por espacios (una palabra dentro de un texto no cuenta como código).
fn codigo_de(linea: &str) -> String {
    let chars: Vec<char> = linea.chars().collect();
    let mut salida = String::new();
    let mut en_texto = false;
    let mut escapado = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if en_texto {
            if escapado {
                escapado = false;
            } else if c == '\\' {
                escapado = true;
            } else if c == '"' {
                en_texto = false;
                salida.push('"');
            } else {
                salida.push(' ');
            }
        } else if c == '"' {
            en_texto = true;
            salida.push('"');
        } else if c == '/' && chars.get(i + 1) == Some(&'/') {
            break;
        } else if c == '\'' {
            // Literal de carácter: `'x'` o `'\n'`. Un lifetime (`'a`) no tiene cierre y sigue igual.
            let cierre = if chars.get(i + 1) == Some(&'\\') {
                chars[i + 2..]
                    .iter()
                    .position(|&x| x == '\'')
                    .map(|p| i + 2 + p)
            } else if chars.get(i + 2) == Some(&'\'') {
                Some(i + 2)
            } else {
                None
            };
            match cierre {
                Some(fin) => {
                    salida.push(' ');
                    i = fin + 1;
                    continue;
                }
                None => salida.push(c),
            }
        } else {
            salida.push(c);
        }
        i += 1;
    }
    salida
}

/// Contenido de cada `[...]` de la línea (hasta el primer `]`).
fn segmentos_de_corchetes(codigo: &str) -> impl Iterator<Item = &str> {
    codigo
        .split('[')
        .skip(1)
        .map(|resto| resto.split(']').next().unwrap_or_default())
}

/// `+ 1` o `- 1` como operación completa (no `+ 10`).
fn tiene_mas_o_menos_uno(texto: &str) -> bool {
    ["+ 1", "- 1"].iter().any(|op| {
        texto.match_indices(op).any(|(i, _)| {
            !texto[i + op.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
    })
}

/// Línea de código que pide revisión a fondo: aritmética de índices, cortes, conversiones,
/// errores, sincronización, serialización o `unsafe`.
fn tiene_riesgo_de_codigo(linea: &str) -> bool {
    let codigo = codigo_de(linea);
    let aritmetica_con_len =
        codigo.contains("len") && codigo.replace("->", "").chars().any(|c| "+-*/".contains(c));
    let indice_con_uno = segmentos_de_corchetes(&codigo).any(tiene_mas_o_menos_uno);
    let corte = segmentos_de_corchetes(&codigo).any(|s| s.contains(".."));
    aritmetica_con_len
        || indice_con_uno
        || corte
        || codigo.contains('?')
        || PALABRAS_DE_RIESGO.iter().any(|p| codigo.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use tempfile::TempDir;

    fn trozo(archivo: &str, anterior: &str, posterior: &str) -> Trozo {
        Trozo {
            archivo: archivo.to_string(),
            desde: 1,
            hasta: 1,
            anterior: anterior.to_string(),
            posterior: posterior.to_string(),
            en_tests: false,
        }
    }

    /// Escribe `texto` en `base/ruta`, creando las carpetas que falten.
    fn escribir(base: &Path, ruta: &str, texto: &str) {
        let destino = base.join(ruta);
        fs::create_dir_all(destino.parent().expect("tiene carpeta")).expect("crea carpetas");
        fs::write(destino, texto).expect("escribe");
    }

    #[test]
    fn nulo_por_carpeta_de_tests() {
        let t = trozo("tests/integra.rs", "", "let a = 1;");
        assert_eq!(impacto_de(&t), Impacto::Nulo);
        let t = trozo("crates/x/tests/integra.rs", "let a = 2;", "let a = 1;");
        assert_eq!(impacto_de(&t), Impacto::Nulo);
        let t = trozo("benches/banco.rs", "", "let a = 1;");
        assert_eq!(impacto_de(&t), Impacto::Nulo);
    }

    #[test]
    fn nulo_por_cfg_test_en_el_archivo() {
        let t = Trozo {
            en_tests: true,
            ..trozo("src/x.rs", "let a = 2;", "let a = unwrap();")
        };
        assert_eq!(impacto_de(&t), Impacto::Nulo);
    }

    #[test]
    fn nulo_por_markdown() {
        let t = trozo("docs/notas.md", "vieja", "let x = y.unwrap();");
        assert_eq!(impacto_de(&t), Impacto::Nulo);
    }

    #[test]
    fn nulo_por_cargo_lock() {
        let t = trozo("Cargo.lock", "version = 1", "version = 2");
        assert_eq!(impacto_de(&t), Impacto::Nulo);
    }

    #[test]
    fn nulo_si_solo_hay_comentarios_y_espacios() {
        let t = trozo(
            "src/x.rs",
            "// vieja\n/* bloque */",
            "   \n * linea de bloque\n",
        );
        assert_eq!(impacto_de(&t), Impacto::Nulo);
    }

    #[test]
    fn bajo_por_use() {
        let t = trozo("src/x.rs", "use std::fs;", "use std::io;");
        assert_eq!(impacto_de(&t), Impacto::Bajo);
    }

    #[test]
    fn bajo_por_atributo() {
        let t = trozo("src/x.rs", "#[derive(Debug)]", "#[derive(Debug, Clone)]");
        assert_eq!(impacto_de(&t), Impacto::Bajo);
    }

    #[test]
    fn bajo_por_visibilidad() {
        let t = trozo("src/x.rs", "    fn f() {}", "    pub(crate) fn f() {}");
        assert_eq!(impacto_de(&t), Impacto::Bajo);
    }

    #[test]
    fn bajo_por_doc_mezclada_con_use() {
        // Solo `///` ya es nulo (todas comentarios). Con un `use` alrededor, es bajo.
        let t = trozo("src/x.rs", "/// Vieja.\nuse a::b;", "/// Nueva.\nuse a::c;");
        assert_eq!(impacto_de(&t), Impacto::Bajo);
    }

    #[test]
    fn alto_por_unsafe() {
        let t = trozo("src/x.rs", "let x = 1;", "let x = unsafe { f() };");
        assert_eq!(impacto_de(&t), Impacto::Alto);
    }

    #[test]
    fn alto_por_len_con_aritmetica() {
        let t = trozo("src/x.rs", "let n = v.len();", "let n = v.len() - 1;");
        assert_eq!(impacto_de(&t), Impacto::Alto);
    }

    #[test]
    fn alto_por_indice_mas_uno() {
        let t = trozo("src/x.rs", "let y = v[i];", "let y = v[i + 1];");
        assert_eq!(impacto_de(&t), Impacto::Alto);
    }

    #[test]
    fn alto_por_corte() {
        let t = trozo("src/x.rs", "let s = &v[..];", "let s = &v[..n];");
        assert_eq!(impacto_de(&t), Impacto::Alto);
    }

    #[test]
    fn alto_por_as_usize() {
        let t = trozo("src/x.rs", "let n = x as u32;", "let n = x as usize;");
        assert_eq!(impacto_de(&t), Impacto::Alto);
    }

    #[test]
    fn alto_por_palabras_de_riesgo() {
        let casos = [
            ("let n = s.trim();", "let n = s.parse();"),
            ("let n = s.trim();", "let n = serialize(&s);"),
            ("let n = s.trim();", "let n = encode(s);"),
            ("let n = s.trim();", "let n = decode(s);"),
            ("let n = s.trim();", "let n = f()?;"),
            ("let n = s.trim();", "let n = f().unwrap();"),
            ("let n = s.trim();", "let n = f().expect(\"x\");"),
            ("let n = s.trim();", "let n = f().map_err(g);"),
            ("let n = s.trim();", "let m = Mutex::new(0);"),
            ("let n = s.trim();", "let a = AtomicU32::new(0);"),
            ("let n = s.trim();", "let h = thread::spawn(f);"),
        ];
        for (anterior, posterior) in casos {
            let t = trozo("src/x.rs", anterior, posterior);
            assert_eq!(impacto_de(&t), Impacto::Alto, "{posterior}");
        }
    }

    #[test]
    fn alto_si_cambia_la_firma_de_un_pub_fn() {
        let t = trozo(
            "src/x.rs",
            "pub fn f(a: u32) -> u32 {",
            "pub fn f(a: u64) -> u32 {",
        );
        assert_eq!(impacto_de(&t), Impacto::Alto);
    }

    #[test]
    fn medio_por_literal_de_texto() {
        let t = trozo("src/x.rs", "let m = \"hola\";", "let m = \"chau\";");
        assert_eq!(impacto_de(&t), Impacto::Medio);
        // Una palabra de riesgo dentro de un texto no cuenta como código.
        let t = trozo("src/x.rs", "let m = \"hola\";", "let m = \"unwrap parse\";");
        assert_eq!(impacto_de(&t), Impacto::Medio);
    }

    #[test]
    fn medio_por_literal_numerico() {
        let t = trozo("src/x.rs", "let n = 5;", "let n = 7;");
        assert_eq!(impacto_de(&t), Impacto::Medio);
    }

    #[test]
    fn examples_cuenta_como_produccion() {
        let t = trozo("examples/foo.rs", "let n = 5;", "let n = 7;");
        assert_eq!(impacto_de(&t), Impacto::Medio);
    }

    #[test]
    fn trozos_de_da_anterior_posterior_y_en_tests() {
        let ini = TempDir::new().expect("tempdir");
        let repo = TempDir::new().expect("tempdir");
        escribir(
            ini.path(),
            "src/lib.rs",
            "uno\ndos\ntres\n#[cfg(test)]\ncuatro\n",
        );
        escribir(
            repo.path(),
            "src/lib.rs",
            "uno\nDOS\ntres\n#[cfg(test)]\nCUATRO\n",
        );
        escribir(repo.path(), "nuevo.rs", "a\nb\n");

        let trozos = trozos_de(ini.path(), repo.path());
        assert_eq!(trozos.len(), 3, "{trozos:?}");
        // Archivo nuevo: anterior vacío, posterior con todas sus líneas.
        assert_eq!(trozos[0].archivo, "nuevo.rs");
        assert_eq!((trozos[0].desde, trozos[0].hasta), (1, 2));
        assert_eq!(trozos[0].anterior, "");
        assert_eq!(trozos[0].posterior, "a\nb");
        assert!(!trozos[0].en_tests);
        // Dos trozos en src/lib.rs, en orden. El segundo cae después de `#[cfg(test)]`.
        assert_eq!(trozos[1].archivo, "src/lib.rs");
        assert_eq!((trozos[1].desde, trozos[1].hasta), (2, 2));
        assert_eq!(trozos[1].anterior, "dos");
        assert_eq!(trozos[1].posterior, "DOS");
        assert!(!trozos[1].en_tests);
        assert_eq!((trozos[2].desde, trozos[2].hasta), (5, 5));
        assert_eq!(trozos[2].anterior, "cuatro");
        assert_eq!(trozos[2].posterior, "CUATRO");
        assert!(trozos[2].en_tests);
    }
}
