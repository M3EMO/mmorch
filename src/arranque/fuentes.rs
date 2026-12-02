//! Conteo del arranque por fuente (spec B1): cada adjunto del transcript pasa por `count_tokens`.
//!
//! Nunca se estima por caracteres. Lo que no es un adjunto (system prompt sin pedido guardado,
//! tools nativos, envoltorios) queda como `resto` = arranque medido menos la suma de las fuentes.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};

use crate::proveedores::{self, Clave, ErrorProveedor};

/// Texto o bloque JSON de una fuente, en la forma que `count_tokens` acepta.
#[derive(Debug, Clone, PartialEq)]
pub enum Pieza {
    Texto(String),
    Sistema(Value),
    Tools(Value),
}

/// Fuente con sus tokens contados.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Conteo {
    pub fuente: String,
    pub tokens: u64,
}

/// Fuentes del arranque: los adjuntos y el primer mensaje antes del primer mensaje del assistant.
/// Dos adjuntos con el mismo nombre se unen en una sola fuente.
pub fn extraer(texto: &str) -> BTreeMap<String, Pieza> {
    let mut textos: BTreeMap<String, String> = BTreeMap::new();
    let mut piezas = BTreeMap::new();
    let mut con_mensaje = false;
    for linea in texto.lines() {
        let Ok(d) = serde_json::from_str::<Value>(linea) else {
            continue;
        };
        let tipo = d.get("type").and_then(Value::as_str).unwrap_or("");
        if tipo == "assistant" && d.get("isSidechain").and_then(Value::as_bool) != Some(true) {
            break;
        }
        if tipo == "user" && !con_mensaje && d.get("toolUseResult").is_none() {
            con_mensaje = true;
            agregar(
                &mut textos,
                "primer_mensaje",
                texto_de(d.pointer("/message/content")),
            );
        }
        if tipo == "api-request-shape" {
            if let Some(s) = d.pointer("/shape/system") {
                piezas.insert("sistema".into(), Pieza::Sistema(s.clone()));
            }
            if let Some(Value::Array(t)) = d.pointer("/shape/tools") {
                piezas.insert("tools".into(), Pieza::Tools(tools_limpios(t)));
            }
        }
        let Some(a) = d.get("attachment") else {
            continue;
        };
        let campo = |k: &str| texto_de(a.get(k));
        let nombre = match a.get("type").and_then(Value::as_str).unwrap_or("") {
            "skill_listing" => Some(("skills".to_string(), campo("content"))),
            "agent_listing_delta" => Some(("agentes".into(), campo("addedLines"))),
            "deferred_tools_delta" => Some(("tools_diferidos".into(), campo("addedLines"))),
            "mcp_instructions_delta" => Some(("mcp_instrucciones".into(), campo("addedBlocks"))),
            "session_context" => Some(("contexto_sesion".into(), campo("context"))),
            "hook_success" | "hook_additional_context" => {
                let hook = a.get("hookName").and_then(Value::as_str).unwrap_or("?");
                Some((format!("hook:{hook}"), campo("content")))
            }
            "instructions" => {
                for f in a
                    .get("files")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let ruta = f.get("path").and_then(Value::as_str).unwrap_or("?");
                    agregar(
                        &mut textos,
                        &format!("md:{ruta}"),
                        texto_de(f.get("content")),
                    );
                }
                None
            }
            _ => None,
        };
        if let Some((nombre, t)) = nombre {
            agregar(&mut textos, &nombre, t);
        }
    }
    for (nombre, t) in textos {
        piezas.insert(nombre, Pieza::Texto(t));
    }
    piezas
}

fn agregar(textos: &mut BTreeMap<String, String>, nombre: &str, texto: String) {
    if texto.trim().is_empty() {
        return;
    }
    let t = textos.entry(nombre.to_string()).or_default();
    if !t.is_empty() {
        t.push('\n');
    }
    t.push_str(&texto);
}

/// Texto plano de un valor: un string, una lista de strings o bloques `{text}`, u otro JSON.
fn texto_de(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| match x {
                Value::String(s) => s.clone(),
                _ => x
                    .get("text")
                    .and_then(Value::as_str)
                    .map_or_else(|| x.to_string(), String::from),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Some(otro) => otro.to_string(),
    }
}

/// `count_tokens` acepta solo `name`, `description` e `input_schema` de cada tool.
fn tools_limpios(t: &[Value]) -> Value {
    Value::Array(
        t.iter()
            .filter(|x| x.get("input_schema").is_some())
            .map(|x| {
                json!({
                    "name": x["name"],
                    "description": x.get("description").unwrap_or(&json!("")),
                    "input_schema": x["input_schema"],
                })
            })
            .collect(),
    )
}

/// Cuerpo de `count_tokens` para una pieza. Sistema y tools van con un mensaje mínimo.
pub fn cuerpo(modelo: &str, pieza: &Pieza) -> Value {
    let minimo = json!([{"role": "user", "content": "."}]);
    match pieza {
        Pieza::Texto(t) => json!({"model": modelo, "messages": [{"role": "user", "content": t}]}),
        Pieza::Sistema(s) => json!({"model": modelo, "system": s, "messages": minimo}),
        Pieza::Tools(t) => json!({"model": modelo, "tools": t, "messages": minimo}),
    }
}

/// Cliente de `POST /v1/messages/count_tokens`.
pub struct Contador {
    agente: ureq::Agent,
    url: String,
    clave: Clave,
    modelo: String,
    base: u64,
}

impl Contador {
    /// Mide primero el mensaje mínimo: ese costo fijo se resta de cada pieza.
    pub fn nuevo(url_base: &str, clave: Clave, modelo: &str) -> Result<Contador, ErrorProveedor> {
        let mut c = Contador {
            agente: proveedores::agente(Duration::from_secs(60), Duration::from_secs(120)),
            url: format!(
                "{}/v1/messages/count_tokens",
                url_base.trim_end_matches('/')
            ),
            clave,
            modelo: modelo.to_string(),
            base: 0,
        };
        c.base = c.bruto(&Pieza::Texto(".".into()))?;
        Ok(c)
    }

    /// Tokens de la pieza, sin el costo fijo del mensaje.
    pub fn contar(&self, pieza: &Pieza) -> Result<u64, ErrorProveedor> {
        Ok(self.bruto(pieza)?.saturating_sub(self.base))
    }

    fn bruto(&self, pieza: &Pieza) -> Result<u64, ErrorProveedor> {
        let mut r = self
            .agente
            .post(&self.url)
            .header("x-api-key", self.clave.as_str())
            .header("anthropic-version", "2023-06-01")
            .header("content-type", "application/json")
            .send(cuerpo(&self.modelo, pieza).to_string().as_str())
            .map_err(proveedores::error_al_enviar)?;
        let estado = r.status().as_u16();
        if !(200..300).contains(&estado) {
            return Err(proveedores::error_de_estado(estado, "anthropic".into()));
        }
        let texto = r
            .body_mut()
            .read_to_string()
            .map_err(|e| ErrorProveedor::Respuesta(e.to_string()))?;
        let v: Value =
            serde_json::from_str(&texto).map_err(|e| ErrorProveedor::Respuesta(e.to_string()))?;
        v.get("input_tokens")
            .and_then(Value::as_u64)
            .ok_or_else(|| ErrorProveedor::Respuesta("falta input_tokens".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRANSCRIPT: &str = r#"{"type":"attachment","attachment":{"type":"hook_success","hookName":"SessionStart:startup","content":"PONYTAIL"}}
{"type":"attachment","attachment":{"type":"hook_success","hookName":"SessionStart:startup","content":""}}
{"type":"user","message":{"role":"user","content":[{"type":"text","text":"hola"}]}}
{"type":"attachment","attachment":{"type":"skill_listing","content":"- a: uno\n- b"}}
{"type":"attachment","attachment":{"type":"agent_listing_delta","addedLines":["- x: agente"]}}
{"type":"attachment","attachment":{"type":"instructions","files":[{"path":"/h/CLAUDE.md","content":"regla"}]}}
{"type":"api-request-shape","shape":{"system":[{"type":"text","text":"sos Claude"}],"tools":[{"name":"Bash","description":"d","input_schema":{"type":"object"},"eager_input_streaming":true},{"type":"web_search"}]}}
{"type":"assistant","message":{"usage":{"input_tokens":9}}}
{"type":"attachment","attachment":{"type":"skill_listing","content":"despues"}}"#;

    #[test]
    fn extrae_cada_adjunto_antes_del_primer_mensaje_del_assistant() {
        let p = extraer(TRANSCRIPT);
        let texto = |k: &str| match &p[k] {
            Pieza::Texto(t) => t.clone(),
            otra => panic!("{k}: {otra:?}"),
        };
        assert_eq!(texto("hook:SessionStart:startup"), "PONYTAIL");
        assert_eq!(texto("primer_mensaje"), "hola");
        assert_eq!(texto("skills"), "- a: uno\n- b");
        assert_eq!(texto("agentes"), "- x: agente");
        assert_eq!(texto("md:/h/CLAUDE.md"), "regla");
        let tools =
            json!([{"name": "Bash", "description": "d", "input_schema": {"type": "object"}}]);
        assert_eq!(p["tools"], Pieza::Tools(tools));
        assert!(matches!(p["sistema"], Pieza::Sistema(_)));
        assert_eq!(p.len(), 7);
    }

    #[test]
    fn el_cuerpo_lleva_la_pieza_en_su_campo() {
        let c = cuerpo("m", &Pieza::Tools(json!([1])));
        assert_eq!(c["tools"], json!([1]));
        assert_eq!(c["messages"][0]["content"], ".");
        let c = cuerpo("m", &Pieza::Texto("abc".into()));
        assert_eq!(c["messages"][0]["content"], "abc");
        assert!(c.get("system").is_none());
    }
}
