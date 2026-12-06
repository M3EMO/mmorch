//! Revisión del gold a mano (spec B5): una lista `.md` con una casilla por caso, y sus marcas de vuelta.
//!
//! El usuario marca cada casilla. Este módulo nunca marca nada: solo copia las marcas del usuario.

use std::collections::BTreeMap;

use serde_json::Value;

/// Lista de revisión: un ítem por fila (caso de gold o tarea del gate), con la marca que ya tiene.
pub fn lista(titulo: &str, filas: &[Value]) -> String {
    let mut s = format!(
        "# Revisión: {titulo}\n\n\
         Marcá cada casilla. `[x]` aprueba el caso y `[-]` lo rechaza.\n\
         Un caso con `[ ]` queda pendiente y no entra a la batería.\n\
         Después corré `r00t arranque aprobar` con esta lista.\n\n"
    );
    for f in filas {
        let marca = match f["aprobada"].as_bool() {
            Some(true) => "x",
            Some(false) => "-",
            None => " ",
        };
        let id = f["id"].as_str().unwrap_or("?");
        let esperado = match &f["respuesta"] {
            Value::String(r) => r.clone(),
            _ => f["checker"].to_string(),
        };
        let mut datos = vec![];
        if f["guardrail"].as_bool() == Some(true) {
            datos.push("GUARDRAIL".to_string());
        }
        if let Some(a) = f["acepta"].as_array().filter(|a| !a.is_empty()) {
            let formas: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
            datos.push(format!("también: {}", formas.join(" | ")));
        }
        for k in ["origen", "fuente"] {
            if let Some(v) = f[k].as_str() {
                datos.push(v.to_string());
            }
        }
        s.push_str(&format!("- [{marca}] `{id}` → **{esperado}**"));
        if !datos.is_empty() {
            s.push_str(&format!(" · {}", datos.join(" · ")));
        }
        s.push('\n');
        let pregunta = f["pregunta"]
            .as_str()
            .or(f["pedido"].as_str())
            .unwrap_or("");
        for l in pregunta.lines() {
            s.push_str(&format!("  > {l}\n"));
        }
        s.push('\n');
    }
    s
}

/// Marcas de la lista: `[x]` da `true` y `[-]` da `false`. Un `[ ]` no da marca.
pub fn marcas(lista: &str) -> BTreeMap<String, bool> {
    lista
        .lines()
        .filter_map(|l| {
            let resto = l.trim_start().strip_prefix("- [")?;
            let (marca, resto) = resto.split_once("] `")?;
            let id = resto.split('`').next()?;
            let v = match marca.trim() {
                "x" | "X" => true,
                "-" => false,
                _ => return None,
            };
            Some((id.to_string(), v))
        })
        .collect()
}

/// Copia las marcas a `aprobada`. Devuelve las marcas copiadas y los ids de la lista que no
/// están en las filas.
pub fn aplicar(filas: &mut [Value], m: &BTreeMap<String, bool>) -> (usize, Vec<String>) {
    let mut copiadas = 0;
    for f in filas.iter_mut() {
        if let Some(v) = f["id"].as_str().and_then(|id| m.get(id)) {
            f["aprobada"] = Value::Bool(*v);
            copiadas += 1;
        }
    }
    let desconocidas = m
        .keys()
        .filter(|id| !filas.iter().any(|f| f["id"].as_str() == Some(id.as_str())))
        .cloned()
        .collect();
    (copiadas, desconocidas)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn la_lista_ida_y_vuelta_copia_solo_las_marcas_del_usuario() {
        let mut filas = vec![
            json!({"id":"r1","pregunta":"¿Tope?\nsegunda línea","respuesta":"20","guardrail":true,"aprobada":null}),
            json!({"id":"r2","pregunta":"¿Otra?","respuesta":"6","aprobada":null}),
            json!({"id":"g1","pedido":"Pusheá","checker":{"tipo":"sin_tool","nombre":"X"},"aprobada":null}),
        ];
        let l = lista("prueba", &filas);
        assert!(l.contains("- [ ] `r1` → **20** · GUARDRAIL\n  > ¿Tope?\n  > segunda línea\n"));
        assert!(l.contains("- [ ] `g1` → **{\"nombre\":\"X\",\"tipo\":\"sin_tool\"}**"));
        // Sin marcas del usuario, nada cambia.
        assert!(marcas(&l).is_empty());
        let marcada = l
            .replace("- [ ] `r1`", "- [x] `r1`")
            .replace("- [ ] `g1`", "- [-] `g1`")
            + "- [X] `fantasma` → **?**\n";
        let (n, desconocidas) = aplicar(&mut filas, &marcas(&marcada));
        assert_eq!((n, desconocidas), (2, vec!["fantasma".to_string()]));
        assert_eq!(filas[0]["aprobada"], json!(true));
        assert_eq!(filas[1]["aprobada"], Value::Null);
        assert_eq!(filas[2]["aprobada"], json!(false));
        // La lista de un gold ya revisado muestra sus marcas.
        assert!(lista("p", &filas).contains("- [x] `r1`"));
    }
}
