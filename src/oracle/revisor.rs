// Se quita cuando el revisor se conecta a `evaluar` (parte 5)
#![allow(dead_code)]

//! Impacto de cada trozo del cambio: qué tanto puede mover la nota un cambio dado, sin LLM.
//! Un trozo es un rango de líneas cambiadas del archivo nuevo, con su texto anterior y posterior.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::mutacion::MutanteEstado;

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

/// Un foco de revisión: qué mira el revisor en un trozo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Foco {
    General,
    ConductaIncorrecta,
    Seguridad,
    Fiabilidad,
    UsoDeRecursos,
}

impl Foco {
    /// Nombre del foco en el prompt y en los informes.
    pub fn texto(&self) -> &'static str {
        match self {
            Foco::General => "general",
            Foco::ConductaIncorrecta => "conducta incorrecta",
            Foco::Seguridad => "seguridad",
            Foco::Fiabilidad => "fiabilidad",
            Foco::UsoDeRecursos => "uso de recursos",
        }
    }
}

/// Focos que el ruteo le da a un trozo de impacto Alto.
pub const FOCOS_ALTO: [Foco; 4] = [
    Foco::ConductaIncorrecta,
    Foco::Seguridad,
    Foco::Fiabilidad,
    Foco::UsoDeRecursos,
];

/// Qué pasó con un trozo en la revisión.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EstadoTrozo {
    Revisado,
    SaltadoPorImpacto,
    SaltadoPorMutacion,
    SaltadoPorTope,
}

/// Una fila de la cobertura: lo que el revisor hizo, o no hizo, con un trozo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EntradaCobertura {
    pub archivo: String,
    pub desde: u32,
    pub hasta: u32,
    pub impacto: Impacto,
    pub alcanzado_por_mutacion: bool,
    pub estado: EstadoTrozo,
    /// Lo que el ruteo habría hecho sin el modo de medición: true si habría saltado el trozo
    /// (por impacto o por mutación).
    pub ruteo_saltaria: bool,
    /// Hallazgos del revisor que cayeron en este trozo. Arranca en 0 (lo llena la parte 4).
    pub hallazgos: u32,
}

/// Cobertura del revisor sobre todos los trozos del cambio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CoberturaRevisor {
    pub trozos: Vec<EntradaCobertura>,
    pub revisar_todo: bool,
}

/// Decisión del ruteo para un trozo. `indice` apunta a la lista de trozos.
#[derive(Debug, Clone, PartialEq)]
pub struct DecisionRuteo {
    pub indice: usize,
    pub impacto: Impacto,
    pub alcanzado: bool,
    /// Vacío = no se revisa en el ruteo normal.
    pub focos: Vec<Foco>,
    /// `SaltadoPorImpacto` o `SaltadoPorMutacion` si `focos` está vacío; `None` si se revisa.
    pub saltado_por: Option<EstadoTrozo>,
    /// Lo que el ruteo normal habría hecho: true si lo saltaría. En modo todo puede diferir de `focos`.
    pub ruteo_saltaria: bool,
}

/// true si cada línea de código del trozo tiene al menos un mutante con ese archivo y esa línea.
/// Las líneas vacías y de comentario no exigen mutantes. Un trozo sin líneas de código da false.
pub fn mutacion_alcanza(trozo: &Trozo, mutantes: &[MutanteEstado]) -> bool {
    let con_mutante: HashSet<(&str, u32)> = mutantes
        .iter()
        .filter_map(|m| archivo_y_linea_de(&m.nombre))
        .collect();
    let lineas_de_codigo: Vec<u32> = trozo
        .posterior
        .lines()
        .enumerate()
        .filter(|(_, linea)| !es_comentario_o_vacia(linea))
        .map(|(i, _)| trozo.desde + i as u32)
        .collect();
    !lineas_de_codigo.is_empty()
        && lineas_de_codigo
            .iter()
            .all(|&n| con_mutante.contains(&(trozo.archivo.as_str(), n)))
}

/// Archivo y línea del nombre de un mutante (`<archivo>:<línea>:<col>: ...`).
fn archivo_y_linea_de(nombre: &str) -> Option<(&str, u32)> {
    let mut partes = nombre.split(':');
    let archivo = partes.next()?;
    let linea = partes.next()?.parse().ok()?;
    Some((archivo, linea))
}

/// Decide qué focos recibe cada trozo. Con `mutantes == None` (sin veredicto de mutación), ningún
/// trozo cuenta como alcanzado. Con `revisar_todo`, los trozos de impacto Medio y Alto se revisan
/// aunque el ruteo normal los saltaría por mutación.
pub fn rutear(
    trozos: &[Trozo],
    mutantes: Option<&[MutanteEstado]>,
    alto_con_mutacion: bool,
    revisar_todo: bool,
) -> Vec<DecisionRuteo> {
    trozos
        .iter()
        .enumerate()
        .map(|(indice, trozo)| {
            let impacto = impacto_de(trozo);
            let alcanzado = mutantes.is_some_and(|m| mutacion_alcanza(trozo, m));
            // Decisión del ruteo normal.
            let (mut focos, saltado_por) = match impacto {
                Impacto::Nulo | Impacto::Bajo => (vec![], Some(EstadoTrozo::SaltadoPorImpacto)),
                Impacto::Medio if alcanzado => (vec![], Some(EstadoTrozo::SaltadoPorMutacion)),
                Impacto::Medio => (vec![Foco::General], None),
                Impacto::Alto if alcanzado && !alto_con_mutacion => {
                    (vec![], Some(EstadoTrozo::SaltadoPorMutacion))
                }
                Impacto::Alto => (FOCOS_ALTO.to_vec(), None),
            };
            let ruteo_saltaria = focos.is_empty();
            // Modo de medición: Medio y Alto se revisan aunque el ruteo normal los salte.
            if revisar_todo && focos.is_empty() {
                match impacto {
                    Impacto::Medio => focos = vec![Foco::General],
                    Impacto::Alto => focos = FOCOS_ALTO.to_vec(),
                    Impacto::Nulo | Impacto::Bajo => {}
                }
            }
            let saltado_por = if focos.is_empty() { saltado_por } else { None };
            DecisionRuteo {
                indice,
                impacto,
                alcanzado,
                focos,
                saltado_por,
                ruteo_saltaria,
            }
        })
        .collect()
}

/// Cobertura inicial: `Revisado` si la decisión tiene focos; si no, el motivo por el que se saltó.
/// `hallazgos` arranca en 0.
pub fn cobertura_inicial(
    trozos: &[Trozo],
    decisiones: &[DecisionRuteo],
    revisar_todo: bool,
) -> CoberturaRevisor {
    let trozos = decisiones
        .iter()
        .map(|decision| {
            let trozo = &trozos[decision.indice];
            let estado = if decision.focos.is_empty() {
                // `rutear` siempre pone `saltado_por` si no hay focos; el respaldo no se alcanza.
                decision
                    .saltado_por
                    .unwrap_or(EstadoTrozo::SaltadoPorImpacto)
            } else {
                EstadoTrozo::Revisado
            };
            EntradaCobertura {
                archivo: trozo.archivo.clone(),
                desde: trozo.desde,
                hasta: trozo.hasta,
                impacto: decision.impacto,
                alcanzado_por_mutacion: decision.alcanzado,
                estado,
                ruteo_saltaria: decision.ruteo_saltaria,
                hallazgos: 0,
            }
        })
        .collect();
    CoberturaRevisor {
        trozos,
        revisar_todo,
    }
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
    use crate::oracle::mutacion::EstadoMutante;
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

    /// Trozo nuevo (sin texto anterior) de `posterior`, desde la línea `desde`.
    fn trozo_en(archivo: &str, desde: u32, posterior: &str) -> Trozo {
        let hasta = desde + posterior.lines().count() as u32 - 1;
        Trozo {
            archivo: archivo.to_string(),
            desde,
            hasta,
            anterior: String::new(),
            posterior: posterior.to_string(),
            en_tests: false,
        }
    }

    fn mutante(nombre: &str) -> MutanteEstado {
        MutanteEstado {
            nombre: nombre.to_string(),
            estado: EstadoMutante::Vivo,
            duracion_segundos: None,
        }
    }

    /// La decisión del ruteo normal para un solo trozo.
    fn decidir(
        t: &Trozo,
        mutantes: Option<&[MutanteEstado]>,
        alto_con_mutacion: bool,
    ) -> DecisionRuteo {
        rutear(std::slice::from_ref(t), mutantes, alto_con_mutacion, false)
            .into_iter()
            .next()
            .expect("una decisión por trozo")
    }

    #[test]
    fn foco_texto_es_el_nombre_en_español() {
        assert_eq!(Foco::General.texto(), "general");
        assert_eq!(Foco::ConductaIncorrecta.texto(), "conducta incorrecta");
        assert_eq!(Foco::Seguridad.texto(), "seguridad");
        assert_eq!(Foco::Fiabilidad.texto(), "fiabilidad");
        assert_eq!(Foco::UsoDeRecursos.texto(), "uso de recursos");
    }

    #[test]
    fn ruteo_nulo_se_salta_alcanzado_o_no() {
        let t = trozo_en("tests/t.rs", 3, "let a = 1;");
        let cubre = [mutante("tests/t.rs:3:1: x")];
        for (mutantes, alcanzado) in [(&cubre[..], true), (&[][..], false)] {
            let d = decidir(&t, Some(mutantes), false);
            assert_eq!(d.impacto, Impacto::Nulo);
            assert_eq!(d.alcanzado, alcanzado);
            assert!(d.focos.is_empty(), "{d:?}");
            assert_eq!(d.saltado_por, Some(EstadoTrozo::SaltadoPorImpacto));
            assert!(d.ruteo_saltaria);
        }
    }

    #[test]
    fn ruteo_bajo_se_salta_alcanzado_o_no() {
        let t = trozo_en("src/x.rs", 3, "use std::fs;");
        let cubre = [mutante("src/x.rs:3:1: x")];
        for (mutantes, alcanzado) in [(&cubre[..], true), (&[][..], false)] {
            let d = decidir(&t, Some(mutantes), false);
            assert_eq!(d.impacto, Impacto::Bajo);
            assert_eq!(d.alcanzado, alcanzado);
            assert!(d.focos.is_empty(), "{d:?}");
            assert_eq!(d.saltado_por, Some(EstadoTrozo::SaltadoPorImpacto));
            assert!(d.ruteo_saltaria);
        }
    }

    #[test]
    fn ruteo_medio_alcanzado_no_revisa() {
        let t = trozo_en("src/x.rs", 3, "let m = \"chau\";");
        let cubre = [mutante("src/x.rs:3:9: x")];
        let d = decidir(&t, Some(&cubre), false);
        assert_eq!(d.impacto, Impacto::Medio);
        assert!(d.alcanzado);
        assert!(d.focos.is_empty(), "{d:?}");
        assert_eq!(d.saltado_por, Some(EstadoTrozo::SaltadoPorMutacion));
        assert!(d.ruteo_saltaria);
    }

    #[test]
    fn ruteo_medio_no_alcanzado_revisa_con_general() {
        let t = trozo_en("src/x.rs", 3, "let m = \"chau\";");
        let d = decidir(&t, Some(&[]), false);
        assert_eq!(d.impacto, Impacto::Medio);
        assert!(!d.alcanzado);
        assert_eq!(d.focos, vec![Foco::General]);
        assert_eq!(d.saltado_por, None);
        assert!(!d.ruteo_saltaria);
    }

    #[test]
    fn ruteo_alto_alcanzado_no_revisa() {
        let t = trozo_en("src/x.rs", 3, "let n = s.unwrap();");
        let cubre = [mutante("src/x.rs:3:1: x")];
        let d = decidir(&t, Some(&cubre), false);
        assert_eq!(d.impacto, Impacto::Alto);
        assert!(d.alcanzado);
        assert!(d.focos.is_empty(), "{d:?}");
        assert_eq!(d.saltado_por, Some(EstadoTrozo::SaltadoPorMutacion));
        assert!(d.ruteo_saltaria);
    }

    #[test]
    fn ruteo_alto_alcanzado_con_alto_con_mutacion_revisa_los_cuatro() {
        let t = trozo_en("src/x.rs", 3, "let n = s.unwrap();");
        let cubre = [mutante("src/x.rs:3:1: x")];
        let d = decidir(&t, Some(&cubre), true);
        assert!(d.alcanzado);
        assert_eq!(d.focos, FOCOS_ALTO.to_vec());
        assert_eq!(d.saltado_por, None);
        assert!(!d.ruteo_saltaria);
    }

    #[test]
    fn ruteo_alto_no_alcanzado_revisa_los_cuatro() {
        let t = trozo_en("src/x.rs", 3, "let n = s.unwrap();");
        let d = decidir(&t, Some(&[]), false);
        assert!(!d.alcanzado);
        assert_eq!(d.focos, FOCOS_ALTO.to_vec());
        assert_eq!(d.saltado_por, None);
        assert!(!d.ruteo_saltaria);
    }

    #[test]
    fn ruteo_sin_veredicto_de_mutacion_no_alcanza_nada() {
        let medio = trozo_en("src/x.rs", 3, "let m = \"chau\";");
        let d = decidir(&medio, None, false);
        assert!(!d.alcanzado);
        assert_eq!(d.focos, vec![Foco::General]);

        let alto = trozo_en("src/x.rs", 3, "let n = s.unwrap();");
        let d = decidir(&alto, None, false);
        assert!(!d.alcanzado);
        assert_eq!(d.focos, FOCOS_ALTO.to_vec());
    }

    #[test]
    fn mutacion_alcanza_con_todas_las_lineas_cubiertas() {
        let t = trozo_en("src/x.rs", 10, "let a = 1;\nlet b = 2;");
        let m = [mutante("src/x.rs:10:1: x"), mutante("src/x.rs:11:1: x")];
        assert!(mutacion_alcanza(&t, &m));
    }

    #[test]
    fn mutacion_alcanza_no_si_falta_una_linea() {
        let t = trozo_en("src/x.rs", 10, "let a = 1;\nlet b = 2;");
        let m = [mutante("src/x.rs:10:1: x")];
        assert!(!mutacion_alcanza(&t, &m));
    }

    #[test]
    fn mutacion_alcanza_no_exige_lineas_en_blanco_ni_comentarios() {
        // 10: código, 11: en blanco, 12: comentario, 13: código.
        let t = trozo_en("src/x.rs", 10, "let a = 1;\n\n// nota\nlet b = 2;");
        let m = [mutante("src/x.rs:10:1: x"), mutante("src/x.rs:13:1: x")];
        assert!(mutacion_alcanza(&t, &m));
        let solo_primera = [mutante("src/x.rs:10:1: x")];
        assert!(!mutacion_alcanza(&t, &solo_primera));
    }

    #[test]
    fn mutacion_alcanza_ignora_mutantes_de_otro_archivo() {
        let t = trozo_en("src/x.rs", 5, "let a = 1;");
        let otro = [mutante("src/y.rs:5:1: x")];
        assert!(!mutacion_alcanza(&t, &otro));
        let mismo = [mutante("src/x.rs:5:1: x")];
        assert!(mutacion_alcanza(&t, &mismo));
    }

    #[test]
    fn mutacion_alcanza_es_falso_sin_lineas_de_codigo() {
        let t = trozo_en("src/x.rs", 5, "// solo comentario");
        let m = [mutante("src/x.rs:5:1: x")];
        assert!(!mutacion_alcanza(&t, &m));
    }

    #[test]
    fn revisar_todo_revisa_medio_y_alto_alcanzados() {
        let trozos = [
            trozo_en("src/a.rs", 1, "let m = \"chau\";"),
            trozo_en("src/b.rs", 1, "let n = s.unwrap();"),
            trozo_en("tests/c.rs", 1, "let a = 1;"),
            trozo_en("src/d.rs", 1, "use std::fs;"),
        ];
        let m = [
            mutante("src/a.rs:1:1: x"),
            mutante("src/b.rs:1:1: x"),
            mutante("tests/c.rs:1:1: x"),
            mutante("src/d.rs:1:1: x"),
        ];
        let decs = rutear(&trozos, Some(&m), false, true);

        assert_eq!(decs[0].focos, vec![Foco::General]);
        assert!(decs[0].alcanzado);
        assert!(decs[0].ruteo_saltaria);
        assert_eq!(decs[1].focos, FOCOS_ALTO.to_vec());
        assert!(decs[1].ruteo_saltaria);
        assert!(decs[2].focos.is_empty());
        assert_eq!(decs[2].saltado_por, Some(EstadoTrozo::SaltadoPorImpacto));
        assert!(decs[3].focos.is_empty());
        assert_eq!(decs[3].saltado_por, Some(EstadoTrozo::SaltadoPorImpacto));

        let cob = cobertura_inicial(&trozos, &decs, true);
        assert!(cob.revisar_todo);
        let estados: Vec<_> = cob.trozos.iter().map(|e| e.estado).collect();
        assert_eq!(
            estados,
            [
                EstadoTrozo::Revisado,
                EstadoTrozo::Revisado,
                EstadoTrozo::SaltadoPorImpacto,
                EstadoTrozo::SaltadoPorImpacto,
            ]
        );
        let saltaria: Vec<bool> = cob.trozos.iter().map(|e| e.ruteo_saltaria).collect();
        assert_eq!(saltaria, [true, true, true, true]);
        assert_eq!(cob.trozos[0].archivo, "src/a.rs");
        assert_eq!((cob.trozos[0].desde, cob.trozos[0].hasta), (1, 1));
        assert!(cob.trozos.iter().all(|e| e.hallazgos == 0));
    }

    #[test]
    fn cobertura_sin_modo_de_medicion_marca_revisados_y_saltados() {
        let trozos = [
            trozo_en("src/a.rs", 1, "let m = \"chau\";"),
            trozo_en("src/b.rs", 1, "let m = \"hola\";"),
        ];
        let m = [mutante("src/b.rs:1:1: x")];
        let decs = rutear(&trozos, Some(&m), false, false);
        let cob = cobertura_inicial(&trozos, &decs, false);
        assert!(!cob.revisar_todo);
        let estados: Vec<_> = cob.trozos.iter().map(|e| e.estado).collect();
        assert_eq!(
            estados,
            [EstadoTrozo::Revisado, EstadoTrozo::SaltadoPorMutacion]
        );
        let saltaria: Vec<bool> = cob.trozos.iter().map(|e| e.ruteo_saltaria).collect();
        assert_eq!(saltaria, [false, true]);
    }

    #[test]
    fn cobertura_ida_y_vuelta_por_serde() {
        let trozos = [
            trozo_en("src/a.rs", 1, "let m = \"chau\";"),
            trozo_en("tests/c.rs", 1, "let a = 1;"),
        ];
        let m = [mutante("src/a.rs:1:1: x")];
        let decs = rutear(&trozos, Some(&m), false, true);
        let cob = cobertura_inicial(&trozos, &decs, true);

        let texto = serde_json::to_string(&cob).expect("serializa");
        assert!(texto.contains("\"saltado_por_impacto\""), "{texto}");
        assert!(texto.contains("\"revisado\""), "{texto}");
        let vuelta: CoberturaRevisor = serde_json::from_str(&texto).expect("deserializa");
        assert_eq!(vuelta, cob);
    }
}
