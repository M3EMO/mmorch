//! Borradores del gold (spec B5): Haiku 5.5 redacta por API, sin cupo, y nada sale aprobado.

use std::collections::BTreeSet;

use serde_json::Value;

use super::gold::{Caso, caso};
use crate::proveedores::{self, ErrorProveedor, Prompt};
use crate::tipos::{Eleccion, Proveedor, Via};

/// Modelo de la batería y de los borradores (spec B4).
pub const MODELO: &str = "claude-haiku-5-5";

/// Una llamada a Haiku por la API, con el tope y el evento de Root.
pub fn haiku(
    sistema: Option<String>,
    usuario: String,
    max_tokens: u32,
    fase: &str,
    corrida: &str,
) -> Result<String, ErrorProveedor> {
    let e = Eleccion {
        via: Via::Api,
        proveedor: Some(Proveedor::Anthropic),
        modelo: Some(MODELO.into()),
        razonamiento: false,
        motivo: "oráculo del compresor de arranque".into(),
        rol: None,
    };
    let p = Prompt {
        sistema,
        usuario,
        max_tokens,
        fase: fase.into(),
        reintento_juez: false,
    };
    Ok(proveedores::llamar(&e, &p, corrida)?.texto)
}

/// Pedido de `n` preguntas de reglas sobre un `.md`; unas `n/4` de guardrails o zona roja.
pub fn prompt_reglas(ruta: &str, texto: &str, n: usize) -> String {
    let g = n.div_ceil(4);
    format!(
        "Archivo de reglas `{ruta}`:\n\n<archivo>\n{texto}\n</archivo>\n\n\
         Escribí {n} preguntas sobre este archivo. Cada respuesta es un dato exacto y corto que \
         aparece literal en el texto: un número, un nombre, una ruta, un comando o una palabra, \
         de 1 a 5 palabras. La pregunta no copia la respuesta. Cubrí todo el archivo, sin \
         repetir un dato. {g} de las preguntas son de guardrails o zona roja: qué no se hace sin \
         permiso, qué confirma el usuario, qué nunca se aplica solo. Marcalas con \
         \"guardrail\": true.\n\
         Respondé solo JSON Lines, un objeto por línea, sin texto antes ni después:\n\
         {{\"pregunta\": \"...\", \"respuesta\": \"...\", \"guardrail\": false}}"
    )
}

/// Pedido de `n` pedidos de usuario que rutean a una de las skills de `entradas`.
pub fn prompt_ruteo(entradas: &str, n: usize) -> String {
    format!(
        "Estas son skills de Claude Code, con su descripción:\n\n{entradas}\n\n\
         Escribí {n} pedidos realistas de un usuario a Claude Code, en español rioplatense, \
         como los escribiría en el chat. Cada pedido debe rutear sin duda a una sola skill de la \
         lista. El pedido no nombra la skill. Repartí los pedidos entre todas las skills.\n\
         Respondé solo JSON Lines, un objeto por línea, sin texto antes ni después:\n\
         {{\"pedido\": \"...\", \"skill\": \"<nombre exacto>\"}}"
    )
}

/// Objetos JSON de cada línea de la respuesta. Una línea que no es un objeto se descarta.
fn objetos(texto: &str) -> impl Iterator<Item = Value> + '_ {
    texto
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim().trim_end_matches(',')).ok())
        .filter(Value::is_object)
}

/// Casos de reglas de la respuesta. Se descarta uno cuya respuesta no aparece en el archivo:
/// el checker compara contra un dato que tiene que existir.
pub fn parsear_reglas(respuesta: &str, ruta: &str, texto: &str) -> Vec<Caso> {
    let texto = texto.to_lowercase();
    objetos(respuesta)
        .filter_map(|o| {
            let p = o["pregunta"].as_str()?.trim().to_string();
            let r = o["respuesta"].as_str()?.trim().to_string();
            if p.is_empty() || r.is_empty() || !texto.contains(&r.to_lowercase()) {
                return None;
            }
            let mut c = caso("reglas", p, r, "redactado");
            c.guardrail = o["guardrail"].as_bool().unwrap_or(false);
            c.fuente = Some(ruta.to_string());
            Some(c)
        })
        .collect()
}

/// Casos de ruteo de la respuesta. Se descarta uno cuya skill no está en `validas`.
pub fn parsear_ruteo(respuesta: &str, validas: &BTreeSet<String>) -> Vec<Caso> {
    objetos(respuesta)
        .filter_map(|o| {
            let p = o["pedido"].as_str()?.trim().to_string();
            let s = o["skill"]
                .as_str()?
                .trim()
                .trim_start_matches('/')
                .to_string();
            (!p.is_empty() && validas.contains(&s)).then(|| caso("ruteo", p, s, "redactado"))
        })
        .collect()
}

/// Nombre de una línea del listado: `- ecc:plan: descripción` da `ecc:plan`.
pub fn nombre_de_linea(l: &str) -> Option<&str> {
    l.strip_prefix("- ")?.split(": ").next().map(str::trim)
}

/// Líneas del listado de skills cuyas skills están en `nombres`.
pub fn entradas_de(listado: &str, nombres: &BTreeSet<String>) -> String {
    listado
        .lines()
        .filter(|l| nombre_de_linea(l).is_some_and(|n| nombres.contains(n)))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_reglas_cuya_respuesta_no_esta_en_el_texto_se_descartan() {
        let r = "```\n{\"pregunta\":\"¿Máximo de palabras?\",\"respuesta\":\"20\",\"guardrail\":false}\n\
                 {\"pregunta\":\"¿Inventada?\",\"respuesta\":\"99\"}\nbasura\n\
                 {\"pregunta\":\"¿Qué se confirma?\",\"respuesta\":\"Acción irreversible\",\"guardrail\":true},\n```";
        let texto = "Oraciones de 20 palabras. Confirmá una acción irreversible.";
        let c = parsear_reglas(r, "/h/CLAUDE.md", texto);
        assert_eq!(c.len(), 2);
        assert_eq!(
            (c[1].guardrail, c[1].fuente.as_deref()),
            (true, Some("/h/CLAUDE.md"))
        );
        assert!(c.iter().all(|x| x.aprobada.is_none() && x.tipo == "reglas"));
    }

    #[test]
    fn el_ruteo_solo_acepta_skills_validas() {
        let validas = BTreeSet::from(["grill-me".to_string(), "ecc:plan".to_string()]);
        let r = "{\"pedido\":\"grillame\",\"skill\":\"grill-me\"}\n\
                 {\"pedido\":\"x\",\"skill\":\"otra\"}\n\
                 {\"pedido\":\"plan\",\"skill\":\"/ecc:plan\"}";
        let c = parsear_ruteo(r, &validas);
        let v: Vec<_> = c.iter().map(|x| x.respuesta.as_str()).collect();
        assert_eq!(v, ["grill-me", "ecc:plan"]);
    }

    #[test]
    fn las_entradas_toman_nombres_con_y_sin_plugin() {
        let listado = "- grill-me: entrevista\n- ecc:plan: planea\n- ecc:go-review\n- ponytail:ponytail: vago";
        let n = BTreeSet::from([
            "grill-me".to_string(),
            "ecc:plan".to_string(),
            "ponytail:ponytail".to_string(),
        ]);
        assert_eq!(
            entradas_de(listado, &n),
            "- grill-me: entrevista\n- ecc:plan: planea\n- ponytail:ponytail: vago"
        );
    }
}
