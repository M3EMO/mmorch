//! Uso de skills en transcripts: llamadas al tool `Skill` y comandos `<command-name>` (spec B3).
//!
//! Da la lista de uso del compresor y los pedidos reales del gold de ruteo (spec B5).

use std::fs;
use std::io;
use std::path::Path;
use std::time::SystemTime;

use serde::Serialize;
use serde_json::Value;

/// Quién eligió la skill: el modelo con el tool `Skill`, o el usuario con `/nombre`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    Modelo,
    Barra,
}

/// Una invocación de skill con el pedido del usuario que la disparó. `pedido` vacío: la skill
/// se invocó más tarde en el mismo turno, así que cuenta como uso pero no entra al gold.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Invocacion {
    pub skill: String,
    pub pedido: String,
    pub via: Via,
}

/// Lo que un transcript dice del ruteo.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Ruteo {
    pub invocaciones: Vec<Invocacion>,
    /// Pedidos del usuario cuyo turno no invocó ninguna skill.
    pub sin_skill: Vec<String>,
}

/// Recorre un transcript línea por línea.
pub fn ruteo(texto: &str) -> Ruteo {
    let mut r = Ruteo::default();
    let mut ultimo: Option<String> = None;
    for linea in texto.lines() {
        let Ok(d) = serde_json::from_str::<Value>(linea) else {
            continue;
        };
        match d.get("type").and_then(Value::as_str) {
            Some("user") if d.get("isMeta").and_then(Value::as_bool) != Some(true) => {
                let Some(t) = texto_usuario(d.pointer("/message/content")) else {
                    continue;
                };
                r.sin_skill.extend(ultimo.take());
                if let Some((skill, args)) = comando(&t) {
                    r.invocaciones.push(Invocacion {
                        skill,
                        pedido: args,
                        via: Via::Barra,
                    });
                } else if !ruido(&t) {
                    ultimo = Some(t);
                }
            }
            Some("assistant") => {
                let bloques = d.pointer("/message/content").and_then(Value::as_array);
                for b in bloques.into_iter().flatten() {
                    let es_skill = b.get("type").and_then(Value::as_str) == Some("tool_use")
                        && b.get("name").and_then(Value::as_str) == Some("Skill");
                    let skill = b.pointer("/input/skill").and_then(Value::as_str);
                    if let (true, Some(skill)) = (es_skill, skill) {
                        r.invocaciones.push(Invocacion {
                            skill: skill.trim_start_matches('/').to_string(),
                            pedido: ultimo.take().unwrap_or_default(),
                            via: Via::Modelo,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    r.sin_skill.extend(ultimo);
    r
}

/// Une el ruteo de los `*.jsonl` de `raiz` y sus subcarpetas (los subagentes cuentan).
/// Con `desde`, solo los transcripts modificados desde esa hora.
pub fn ruteo_de_carpeta(raiz: &Path, desde: Option<SystemTime>) -> io::Result<Ruteo> {
    let mut total = Ruteo::default();
    let mut pendientes = vec![raiz.to_path_buf()];
    while let Some(dir) = pendientes.pop() {
        for e in fs::read_dir(&dir)? {
            let ruta = e?.path();
            if ruta.is_dir() {
                pendientes.push(ruta);
            } else if ruta.extension().and_then(|x| x.to_str()) == Some("jsonl")
                && desde.is_none_or(|d| {
                    fs::metadata(&ruta)
                        .and_then(|m| m.modified())
                        .is_ok_and(|m| m >= d)
                })
            {
                let r = ruteo(&fs::read_to_string(&ruta)?);
                total.invocaciones.extend(r.invocaciones);
                total.sin_skill.extend(r.sin_skill);
            }
        }
    }
    Ok(total)
}

/// Texto que escribió el usuario: un string o bloques `text`, sin los `<system-reminder>`.
/// Un mensaje que solo trae `tool_result` no es del usuario.
fn texto_usuario(c: Option<&Value>) -> Option<String> {
    let crudo = match c? {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    let t = sin_recordatorios(&crudo).trim().to_string();
    (!t.is_empty()).then_some(t)
}

fn sin_recordatorios(t: &str) -> String {
    let mut salida = String::new();
    let mut resto = t;
    while let Some(i) = resto.find("<system-reminder>") {
        salida.push_str(&resto[..i]);
        match resto[i..].find("</system-reminder>") {
            Some(j) => resto = &resto[i + j + "</system-reminder>".len()..],
            None => return salida,
        }
    }
    salida.push_str(resto);
    salida
}

/// `/nombre` y sus argumentos de un mensaje con `<command-name>`.
fn comando(t: &str) -> Option<(String, String)> {
    let entre = |a: &str, b: &str| {
        let i = t.find(a)? + a.len();
        let j = t[i..].find(b)? + i;
        Some(t[i..j].trim().to_string())
    };
    let nombre = entre("<command-name>", "</command-name>")?;
    let args = entre("<command-args>", "</command-args>").unwrap_or_default();
    Some((nombre.trim_start_matches('/').to_string(), args))
}

/// Mensajes que Claude Code escribe en nombre del usuario.
fn ruido(t: &str) -> bool {
    [
        "<local-command",
        "[Request interrupted",
        "Caveat:",
        "<task-notification",
        "<side-sessions-event",
    ]
    .iter()
    .any(|p| t.starts_with(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_cada_skill_con_el_pedido_que_la_disparo() {
        let t = [
            r#"{"type":"user","message":{"content":"armá el plan<system-reminder>x</system-reminder>"}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Skill","input":{"skill":"ecc:plan"}}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"<command-name>/falso</command-name>"}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Skill","input":{"skill":"tdd-workflow"}}]}}"#,
            r#"{"type":"user","isMeta":true,"message":{"content":"Base directory for this skill"}}"#,
            r#"{"type":"user","message":{"content":"<command-name>/ecc:plan-prd</command-name><command-args>un PRD</command-args>"}}"#,
            r#"{"type":"user","message":{"content":"contame algo"}}"#,
            r#"{"type":"user","message":{"content":"[Request interrupted by user]"}}"#,
            r#"{"type":"user","message":{"content":"y otra cosa"}}"#,
        ]
        .join("\n");
        let r = ruteo(&t);
        let v: Vec<_> = r
            .invocaciones
            .iter()
            .map(|i| (i.skill.as_str(), i.pedido.as_str(), i.via))
            .collect();
        assert_eq!(
            v,
            [
                ("ecc:plan", "armá el plan", Via::Modelo),
                ("tdd-workflow", "", Via::Modelo),
                ("ecc:plan-prd", "un PRD", Via::Barra),
            ]
        );
        assert_eq!(r.sin_skill, ["contame algo", "y otra cosa"]);
    }
}
