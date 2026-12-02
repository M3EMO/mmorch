//! Armado del gold del oráculo (spec B5): candidatos de ruteo reales y borradores para aprobar.
//!
//! Nada de este módulo aprueba un caso. Cada caso sale con `aprobada: null` y lo aprueba el
//! usuario a mano; la batería lee solo los casos con `aprobada: true`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::uso::{Ruteo, Via};

/// Respuesta esperada de un pedido que no rutea a ninguna skill.
pub const NINGUNO: &str = "NINGUNO";

/// Un caso de la batería.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Caso {
    pub id: String,
    /// `ruteo` o `reglas`.
    pub tipo: String,
    pub pregunta: String,
    pub respuesta: String,
    /// `real-modelo`, `real-barra`, `real-sin-skill` o `redactado`.
    pub origen: String,
    /// Pregunta de guardrails o zona roja: retiene el 100% (spec B4).
    #[serde(default)]
    pub guardrail: bool,
    /// Archivo de reglas del que sale la respuesta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fuente: Option<String>,
    /// `null` hasta que el usuario decide. Solo `true` entra a la batería.
    pub aprobada: Option<bool>,
}

/// Contexto de arranque que la batería le da al modelo: el listado de skills y los `.md`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Contexto {
    pub skills: String,
    /// Nombres de las skills del listado.
    pub nombres: Vec<String>,
    /// Ruta original de cada `.md` y su texto.
    pub md: BTreeMap<String, String>,
}

impl Contexto {
    /// Contexto original, desde los adjuntos del arranque de un transcript.
    pub fn de_transcript(texto: &str) -> Contexto {
        let mut c = Contexto::default();
        for linea in texto.lines() {
            let Ok(d) = serde_json::from_str::<Value>(linea) else {
                continue;
            };
            if d.get("type").and_then(Value::as_str) == Some("assistant") {
                break;
            }
            let Some(a) = d.get("attachment") else {
                continue;
            };
            match a.get("type").and_then(Value::as_str) {
                Some("skill_listing") => {
                    c.skills = a["content"].as_str().unwrap_or("").to_string();
                    c.nombres = a["names"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|n| n.as_str().map(String::from))
                        .collect();
                }
                Some("instructions") => {
                    for f in a["files"].as_array().into_iter().flatten() {
                        let ruta = f["path"].as_str().unwrap_or("?").to_string();
                        c.md.insert(ruta, f["content"].as_str().unwrap_or("").to_string());
                    }
                }
                _ => {}
            }
        }
        c
    }

    /// Escribe `skills.txt`, `nombres.txt`, `md/<n>.md` y `md/rutas.txt` (la ruta de cada uno).
    pub fn guardar(&self, dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir.join("md"))?;
        fs::write(dir.join("skills.txt"), &self.skills)?;
        fs::write(dir.join("nombres.txt"), self.nombres.join("\n"))?;
        let mut rutas = String::new();
        for (i, (ruta, texto)) in self.md.iter().enumerate() {
            fs::write(dir.join("md").join(format!("{i}.md")), texto)?;
            rutas.push_str(&format!("{i}.md\t{ruta}\n"));
        }
        fs::write(dir.join("md").join("rutas.txt"), rutas)
    }

    /// Lee lo que escribió `guardar` (o el compresor, con la misma forma).
    pub fn cargar(dir: &Path) -> io::Result<Contexto> {
        let mut c = Contexto {
            skills: fs::read_to_string(dir.join("skills.txt"))?,
            nombres: fs::read_to_string(dir.join("nombres.txt"))?
                .lines()
                .map(String::from)
                .collect(),
            md: BTreeMap::new(),
        };
        for linea in fs::read_to_string(dir.join("md").join("rutas.txt"))?.lines() {
            if let Some((archivo, ruta)) = linea.split_once('\t') {
                let texto = fs::read_to_string(dir.join("md").join(archivo))?;
                c.md.insert(ruta.to_string(), texto);
            }
        }
        Ok(c)
    }

    /// System prompt de la batería: el listado y los `.md`, como los ve una sesión real.
    pub fn sistema(&self) -> String {
        let mut s =
            String::from("The following skills are available for use with the Skill tool:\n\n");
        s.push_str(&self.skills);
        for (ruta, texto) in &self.md {
            s.push_str(&format!("\n\nContents of {ruta}:\n\n{texto}"));
        }
        s
    }
}

/// Tope de caracteres de un pedido real en la batería. Un pedido pegado más largo se recorta.
const TOPE_PEDIDO: usize = 2000;

/// Casos reales por skill como mucho: los prompts de builder casi iguales no pesan de más.
const MAX_POR_SKILL: usize = 6;

/// Dos pedidos con los mismos primeros caracteres cuentan como el mismo pedido.
fn clave_repetido(p: &str) -> String {
    p.chars().take(120).collect()
}

/// Candidatos de ruteo reales: cada invocación con pedido y skill del listado, hasta
/// `MAX_POR_SKILL` por skill, y hasta `sin_skill` pedidos sin skill. Sin repetidos y en orden estable.
pub fn candidatos_ruteo(r: &Ruteo, nombres: &[String], sin_skill: usize) -> Vec<Caso> {
    let validos: BTreeSet<&str> = nombres.iter().map(String::as_str).collect();
    let mut vistos = BTreeSet::new();
    let mut por_skill = BTreeMap::<&str, usize>::new();
    let mut casos = Vec::new();
    for i in &r.invocaciones {
        let pedido = recortar(&i.pedido);
        let lleno = por_skill.get(i.skill.as_str()).copied().unwrap_or(0) >= MAX_POR_SKILL;
        if pedido.is_empty()
            || lleno
            || !validos.contains(i.skill.as_str())
            || !vistos.insert(clave_repetido(&pedido))
        {
            continue;
        }
        *por_skill.entry(&i.skill).or_default() += 1;
        let origen = match i.via {
            Via::Modelo => "real-modelo",
            Via::Barra => "real-barra",
        };
        casos.push(caso("ruteo", pedido, i.skill.clone(), origen));
    }
    let mut libres: Vec<String> = r
        .sin_skill
        .iter()
        .map(|p| recortar(p))
        .filter(|p| (15..=800).contains(&p.chars().count()))
        .filter(|p| vistos.insert(clave_repetido(p)))
        .collect();
    libres.sort_by_key(|p| (huella(p), p.clone()));
    for p in libres.into_iter().take(sin_skill) {
        casos.push(caso("ruteo", p, NINGUNO.into(), "real-sin-skill"));
    }
    casos
}

/// Caso nuevo, sin aprobar. El id sale del texto de la pregunta.
pub fn caso(tipo: &str, pregunta: String, respuesta: String, origen: &str) -> Caso {
    Caso {
        id: format!("{tipo}-{:016x}", huella(&pregunta)),
        tipo: tipo.into(),
        pregunta,
        respuesta,
        origen: origen.into(),
        guardrail: false,
        fuente: None,
        aprobada: None,
    }
}

fn recortar(t: &str) -> String {
    t.trim().chars().take(TOPE_PEDIDO).collect()
}

/// FNV-1a de 64 bits: un id y un orden estables sin dependencias.
fn huella(t: &str) -> u64 {
    t.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Lee un archivo de casos (o de resultados) en JSON Lines. Una línea vacía se saltea; una mala da error.
pub fn leer_casos<T: serde::de::DeserializeOwned>(ruta: &Path) -> io::Result<Vec<T>> {
    fs::read_to_string(ruta)?
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)))
        .collect()
}

/// Escribe casos en JSON Lines. Se niega a pisar un archivo que ya existe: puede tener
/// aprobaciones del usuario.
pub fn escribir_casos<T: Serialize>(ruta: &Path, casos: &[T]) -> io::Result<()> {
    let mut texto = String::new();
    for c in casos {
        texto.push_str(&serde_json::to_string(c).map_err(io::Error::other)?);
        texto.push('\n');
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(ruta)
        .and_then(|mut f| io::Write::write_all(&mut f, texto.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::super::uso::Invocacion;
    use super::*;

    fn inv(skill: &str, pedido: &str) -> Invocacion {
        Invocacion {
            skill: skill.into(),
            pedido: pedido.into(),
            via: Via::Modelo,
        }
    }

    #[test]
    fn los_candidatos_salen_sin_aprobar_sin_repetidos_y_del_listado() {
        let r = Ruteo {
            invocaciones: vec![
                inv("grill-me", "grillame el plan"),
                inv("grill-me", "grillame el plan"),
                inv("borrada", "usá la skill vieja"),
                inv("grill-me", ""),
            ],
            sin_skill: vec!["corto".into(), "explicame este error de compilación".into()],
        };
        let c = candidatos_ruteo(&r, &["grill-me".into()], 5);
        let v: Vec<_> = c
            .iter()
            .map(|x| (x.respuesta.as_str(), x.origen.as_str()))
            .collect();
        assert_eq!(
            v,
            [("grill-me", "real-modelo"), (NINGUNO, "real-sin-skill")]
        );
        assert!(c.iter().all(|x| x.aprobada.is_none()));
        assert_ne!(c[0].id, c[1].id);
    }

    #[test]
    fn el_tope_por_skill_corta_los_pedidos_casi_iguales() {
        let r = Ruteo {
            invocaciones: (0..9)
                .map(|n| inv("tdd", &format!("Sos el builder de la Tarea {n}")))
                .collect(),
            sin_skill: vec![],
        };
        assert_eq!(
            candidatos_ruteo(&r, &["tdd".into()], 0).len(),
            MAX_POR_SKILL
        );
    }

    #[test]
    fn escribir_no_pisa_un_gold_existente() {
        let dir = tempfile::tempdir().unwrap();
        let ruta = dir.path().join("g.jsonl");
        let c = vec![caso("reglas", "¿p?".into(), "r".into(), "redactado")];
        escribir_casos(&ruta, &c).unwrap();
        assert!(escribir_casos(&ruta, &c).is_err());
        assert_eq!(leer_casos::<Caso>(&ruta).unwrap(), c);
    }

    #[test]
    fn el_contexto_ida_y_vuelta_conserva_listado_y_md() {
        let t = r#"{"type":"attachment","attachment":{"type":"skill_listing","content":"- a: x","names":["a"]}}
{"type":"attachment","attachment":{"type":"instructions","files":[{"path":"/h/CLAUDE.md","content":"regla 1"}]}}"#;
        let c = Contexto::de_transcript(t);
        let dir = tempfile::tempdir().unwrap();
        c.guardar(dir.path()).unwrap();
        let leido = Contexto::cargar(dir.path()).unwrap();
        assert_eq!(leido, c);
        assert!(
            leido
                .sistema()
                .contains("Contents of /h/CLAUDE.md:\n\nregla 1")
        );
    }
}
