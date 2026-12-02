//! Medida del arranque (spec B1): input del primer mensaje del assistant con usage mayor a cero.
//!
//! El input suma `input_tokens`, `cache_creation_input_tokens` y `cache_read_input_tokens`.
//! Una sesión compactada antes de ese mensaje queda afuera: su resumen infla el arranque.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// Arranque medido de una sesión.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sesion {
    pub archivo: String,
    pub version: String,
    /// `entrypoint` del transcript: `claude-desktop`, `cli`, `sdk-cli`, ...
    pub entrada: String,
    pub modelo: String,
    #[serde(skip)]
    pub inicio: Option<OffsetDateTime>,
    pub tokens: u64,
}

/// Mediana de un grupo de sesiones con la misma versión, entrada y modelo.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Grupo {
    pub version: String,
    pub entrada: String,
    /// El modelo cambia el system prompt y los tools: Haiku arranca ~25k más chico que Opus.
    pub modelo: String,
    pub n: usize,
    pub mediana: f64,
    /// `true` si el grupo tiene al menos el mínimo de sesiones que pide B1.
    pub suficiente: bool,
}

const CAMPOS_INPUT: [&str; 3] = [
    "input_tokens",
    "cache_creation_input_tokens",
    "cache_read_input_tokens",
];

/// Lee un transcript. `None` si no tiene un mensaje con usage mayor a cero, o si se compactó antes.
pub fn sesion(texto: &str, archivo: &str) -> Option<Sesion> {
    let mut entrada = None;
    let mut inicio = None;
    for linea in texto.lines() {
        let Ok(d) = serde_json::from_str::<Value>(linea) else {
            continue;
        };
        if entrada.is_none() {
            entrada = d
                .get("entrypoint")
                .and_then(Value::as_str)
                .map(String::from);
        }
        if inicio.is_none() {
            inicio = d
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(|t| OffsetDateTime::parse(t, &Rfc3339).ok());
        }
        if d.get("subtype").and_then(Value::as_str) == Some("compact_boundary") {
            return None;
        }
        let principal = d.get("isSidechain").and_then(Value::as_bool) != Some(true);
        if d.get("type").and_then(Value::as_str) != Some("assistant") || !principal {
            continue;
        }
        let uso = d.pointer("/message/usage");
        let tokens: u64 = CAMPOS_INPUT
            .iter()
            .filter_map(|c| uso.and_then(|u| u.get(c)).and_then(Value::as_u64))
            .sum();
        if tokens > 0 {
            let texto_de = |p: &str| {
                d.pointer(p)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            };
            return Some(Sesion {
                archivo: archivo.to_string(),
                version: texto_de("/version"),
                entrada: entrada.unwrap_or_default(),
                modelo: texto_de("/message/model"),
                inicio,
                tokens,
            });
        }
    }
    None
}

/// Sesiones de los `*.jsonl` de `dir` (sin subcarpetas: ahí viven los subagentes).
pub fn sesiones(dir: &Path) -> io::Result<Vec<Sesion>> {
    let mut salida = Vec::new();
    for e in fs::read_dir(dir)? {
        let ruta = e?.path();
        if ruta.extension().and_then(|x| x.to_str()) != Some("jsonl") {
            continue;
        }
        let texto = fs::read_to_string(&ruta)?;
        let nombre = ruta.file_name().unwrap_or_default().to_string_lossy();
        salida.extend(sesion(&texto, &nombre));
    }
    salida.sort_by(|a, b| a.inicio.cmp(&b.inicio).then(a.archivo.cmp(&b.archivo)));
    Ok(salida)
}

/// Sesiones que empezaron en `[desde, hasta)`. Con filtro, una sesión sin hora queda afuera.
pub fn en_rango(
    s: Vec<Sesion>,
    desde: Option<OffsetDateTime>,
    hasta: Option<OffsetDateTime>,
) -> Vec<Sesion> {
    s.into_iter()
        .filter(|x| match x.inicio {
            Some(t) => desde.is_none_or(|d| t >= d) && hasta.is_none_or(|h| t < h),
            None => desde.is_none() && hasta.is_none(),
        })
        .collect()
}

/// Agrupa por versión, entrada y modelo, con la mediana de cada grupo.
pub fn por_version(s: &[Sesion], minimo: usize) -> Vec<Grupo> {
    let mut grupos: BTreeMap<(&str, &str, &str), Vec<u64>> = BTreeMap::new();
    for x in s {
        grupos
            .entry((&x.version, &x.entrada, &x.modelo))
            .or_default()
            .push(x.tokens);
    }
    grupos
        .into_iter()
        .map(|((version, entrada, modelo), mut v)| {
            v.sort_unstable();
            Grupo {
                version: version.into(),
                entrada: entrada.into(),
                modelo: modelo.into(),
                n: v.len(),
                mediana: mediana(&v),
                suficiente: v.len() >= minimo,
            }
        })
        .collect()
}

/// Mediana de un vector ordenado; con n par, el promedio de los dos del medio.
fn mediana(v: &[u64]) -> f64 {
    let n = v.len();
    match n {
        0 => 0.0,
        _ if n % 2 == 1 => v[n / 2] as f64,
        _ => (v[n / 2 - 1] + v[n / 2]) as f64 / 2.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asistente(uso: &str, lateral: bool) -> String {
        format!(
            r#"{{"type":"assistant","isSidechain":{lateral},"version":"2.1.332","message":{{"model":"claude-opus-5-5","usage":{uso}}}}}"#
        )
    }

    fn sesion_de(version: &str, inicio: Option<OffsetDateTime>, tokens: u64) -> Sesion {
        Sesion {
            archivo: String::new(),
            version: version.into(),
            entrada: "cli".into(),
            modelo: String::new(),
            inicio,
            tokens,
        }
    }

    #[test]
    fn suma_los_tres_campos_del_primer_mensaje_con_uso() {
        let texto = [
            r#"{"type":"user","entrypoint":"claude-desktop","timestamp":"2026-11-26T10:00:00Z"}"#
                .to_string(),
            asistente(
                r#"{"input_tokens":0,"cache_creation_input_tokens":0,"cache_read_input_tokens":0}"#,
                false,
            ),
            asistente(r#"{"input_tokens":5}"#, true),
            asistente(
                r#"{"input_tokens":2,"cache_creation_input_tokens":30,"cache_read_input_tokens":40}"#,
                false,
            ),
            asistente(r#"{"input_tokens":999}"#, false),
        ]
        .join("\n");
        let s = sesion(&texto, "a.jsonl").unwrap();
        assert_eq!(s.tokens, 72);
        assert_eq!(s.entrada, "claude-desktop");
        assert_eq!(s.version, "2.1.332");
        assert_eq!(s.modelo, "claude-opus-5-5");
    }

    #[test]
    fn una_sesion_compactada_antes_del_primer_uso_queda_afuera() {
        let texto = [
            r#"{"type":"system","subtype":"compact_boundary"}"#.to_string(),
            asistente(r#"{"input_tokens":2}"#, false),
        ]
        .join("\n");
        assert_eq!(sesion(&texto, "a"), None);
        assert_eq!(sesion("no es json\n", "a"), None);
    }

    #[test]
    fn la_mediana_agrupa_por_version_y_entrada() {
        let s = |v, t| sesion_de(v, None, t);
        let g = por_version(
            &[s("1", 10), s("1", 30), s("1", 20), s("2", 1), s("2", 4)],
            3,
        );
        assert_eq!(g.len(), 2);
        assert_eq!((g[0].n, g[0].mediana, g[0].suficiente), (3, 20.0, true));
        assert_eq!((g[1].n, g[1].mediana, g[1].suficiente), (2, 2.5, false));
    }

    #[test]
    fn el_rango_filtra_por_la_hora_de_inicio() {
        let t = |x: &str| OffsetDateTime::parse(x, &Rfc3339).ok();
        let v = vec![
            sesion_de("1", t("2026-11-26T10:00:00Z"), 1),
            sesion_de("1", t("2026-11-26T12:00:00Z"), 1),
            sesion_de("1", None, 1),
        ];
        assert_eq!(en_rango(v.clone(), None, None).len(), 3);
        let r = en_rango(v, t("2026-11-26T11:00:00Z"), None);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].inicio, t("2026-11-26T12:00:00Z"));
    }
}
