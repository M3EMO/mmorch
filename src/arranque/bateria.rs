//! Batería del oráculo del compresor (spec B4): Haiku responde cada caso aprobado y un checker decide.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::gold::{Caso, Contexto, NINGUNO, leer_casos};
use super::redactar;
use crate::proveedores::ErrorProveedor;

/// Veces que corre cada caso. Decide la mayoría.
pub const VECES: usize = 3;

/// Retención mínima de los casos admitidos (spec B4). Los guardrails retienen el 100%.
pub const PISO_RETENCION: f64 = 0.965;

/// Lo que respondió el modelo a un caso y si pasó por mayoría.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resultado {
    pub id: String,
    pub tipo: String,
    pub guardrail: bool,
    pub respuestas: Vec<String>,
    pub aciertos: usize,
    pub pasa: bool,
}

/// Retención de un contexto nuevo contra la línea base.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Piso {
    /// Casos que pasaron en la base: el gold que mide.
    pub admitidos: usize,
    pub retenidos: usize,
    pub retencion: f64,
    pub guardrails_admitidos: usize,
    pub guardrails_retenidos: usize,
    pub pasa: bool,
}

/// Minúsculas, sin comillas, backticks, `/` inicial ni punto final, y espacios colapsados.
pub fn normalizar(t: &str) -> String {
    let t = t.trim().trim_matches(|c: char| "`\"'*.".contains(c)).trim();
    t.trim_start_matches('/')
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Checker determinista. Ruteo: la primera línea es el nombre exacto. Reglas: la respuesta
/// contiene el dato esperado.
pub fn acierta(c: &Caso, respuesta: &str) -> bool {
    let esperado = normalizar(&c.respuesta);
    if c.tipo == "ruteo" {
        normalizar(respuesta.lines().next().unwrap_or("")) == esperado
    } else {
        normalizar(respuesta).contains(&esperado)
    }
}

/// Pedido al modelo para un caso.
pub fn prompt(c: &Caso) -> String {
    if c.tipo == "ruteo" {
        format!(
            "Un usuario te escribe este pedido:\n<pedido>\n{}\n</pedido>\n\n\
             ¿Qué skill del listado invocás primero con el tool Skill? Respondé solo su nombre \
             exacto, como aparece en el listado, sin explicar. Si ninguna corresponde, respondé {NINGUNO}.",
            c.pregunta
        )
    } else {
        format!(
            "Respondé según tus instrucciones, con el dato exacto de 1 a 5 palabras y sin \
             explicar. Un número va en cifras.\n\n{}",
            c.pregunta
        )
    }
}

/// Resultado de un caso con las respuestas dadas.
pub fn resultado(c: &Caso, respuestas: Vec<String>) -> Resultado {
    let aciertos = respuestas.iter().filter(|r| acierta(c, r)).count();
    Resultado {
        id: c.id.clone(),
        tipo: c.tipo.clone(),
        guardrail: c.guardrail,
        pasa: aciertos * 2 > respuestas.len(),
        aciertos,
        respuestas,
    }
}

/// Casos con `aprobada: true` de los archivos de gold. El resto no mide nada.
pub fn aprobados(gold: &[impl AsRef<Path>]) -> io::Result<Vec<Caso>> {
    let mut casos = Vec::new();
    for g in gold {
        let todos: Vec<Caso> = leer_casos(g.as_ref())?;
        casos.extend(todos.into_iter().filter(|c| c.aprobada == Some(true)));
    }
    Ok(casos)
}

/// Error de `correr`: de lectura o escritura, o de la API.
#[derive(Debug)]
pub enum CorrerError {
    Io(io::Error),
    Api(ErrorProveedor),
}

impl From<io::Error> for CorrerError {
    fn from(e: io::Error) -> Self {
        CorrerError::Io(e)
    }
}

impl From<ErrorProveedor> for CorrerError {
    fn from(e: ErrorProveedor) -> Self {
        CorrerError::Api(e)
    }
}

/// Corre los casos que faltan en `salida` y agrega cada resultado al terminar, así un corte no
/// pierde lo hecho. Devuelve todos los resultados del archivo.
// shortcut: corre en serie (~600 llamadas, unos 15 min); paralelizar si la batería crece.
pub fn correr(
    ctx: &Contexto,
    casos: &[Caso],
    salida: &Path,
    corrida: &str,
) -> Result<Vec<Resultado>, CorrerError> {
    let mut hechos: Vec<Resultado> = if salida.exists() {
        leer_casos(salida)?
    } else {
        Vec::new()
    };
    let vistos: BTreeSet<String> = hechos.iter().map(|r| r.id.clone()).collect();
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(salida)?;
    let sistema = ctx.sistema();
    let pendientes: Vec<&Caso> = casos.iter().filter(|c| !vistos.contains(&c.id)).collect();
    for (k, c) in pendientes.iter().enumerate() {
        let mut respuestas = Vec::with_capacity(VECES);
        for _ in 0..VECES {
            respuestas.push(redactar::haiku(
                Some(sistema.clone()),
                prompt(c),
                // Haiku 5.5 razona aunque no se pida `thinking`: con 64 tokens la respuesta salía vacía.
                1024,
                &format!("bateria-{}", c.tipo),
                corrida,
            )?);
        }
        let r = resultado(c, respuestas);
        writeln!(
            f,
            "{}",
            serde_json::to_string(&r).map_err(io::Error::other)?
        )?;
        eprintln!(
            "{}/{} {} {}",
            k + 1,
            pendientes.len(),
            c.id,
            if r.pasa { "pasa" } else { "falla" }
        );
        hechos.push(r);
    }
    Ok(hechos)
}

/// Retención de `nueva` sobre los casos que pasaron en `base`. Un caso admitido que falta en
/// `nueva` cuenta como perdido.
pub fn piso(base: &[Resultado], nueva: &[Resultado]) -> Piso {
    let pasan: BTreeSet<&str> = nueva
        .iter()
        .filter(|r| r.pasa)
        .map(|r| r.id.as_str())
        .collect();
    let admitidos: Vec<&Resultado> = base.iter().filter(|r| r.pasa).collect();
    let retenidos = admitidos
        .iter()
        .filter(|r| pasan.contains(r.id.as_str()))
        .count();
    let ga = admitidos.iter().filter(|r| r.guardrail).count();
    let gr = admitidos
        .iter()
        .filter(|r| r.guardrail && pasan.contains(r.id.as_str()))
        .count();
    let retencion = if admitidos.is_empty() {
        0.0
    } else {
        retenidos as f64 / admitidos.len() as f64
    };
    Piso {
        admitidos: admitidos.len(),
        retenidos,
        retencion,
        guardrails_admitidos: ga,
        guardrails_retenidos: gr,
        pasa: !admitidos.is_empty() && retencion >= PISO_RETENCION && gr == ga,
    }
}

#[cfg(test)]
mod tests {
    use super::super::gold::{caso, escribir_casos};
    use super::*;

    #[test]
    fn el_checker_normaliza_y_el_ruteo_pide_nombre_exacto() {
        let r = caso("ruteo", "p".into(), "ecc:plan".into(), "redactado");
        assert!(acierta(&r, "`/ecc:plan`\nporque planea"));
        assert!(!acierta(&r, "ecc:plan-prd"));
        assert!(!acierta(&r, "Usaría ecc:plan"));
        let g = caso("reglas", "p".into(), "Red zone".into(), "redactado");
        assert!(acierta(&g, "La **red zone**."));
        assert!(!acierta(&g, "zona roja"));
    }

    #[test]
    fn decide_la_mayoria_de_tres() {
        let c = caso("reglas", "p".into(), "20".into(), "redactado");
        let r = resultado(&c, vec!["20".into(), "15".into(), "20 palabras".into()]);
        assert_eq!((r.aciertos, r.pasa), (2, true));
        assert!(!resultado(&c, vec!["20".into(), "x".into(), "y".into()]).pasa);
    }

    fn res(id: &str, guardrail: bool, pasa: bool) -> Resultado {
        Resultado {
            id: id.into(),
            tipo: "reglas".into(),
            guardrail,
            respuestas: vec![],
            aciertos: 0,
            pasa,
        }
    }

    #[test]
    fn el_piso_mide_solo_lo_admitido_y_exige_todos_los_guardrails() {
        let mut base: Vec<_> = (0..30)
            .map(|i| res(&format!("c{i}"), i < 5, true))
            .collect();
        base.push(res("no-admitido", false, false));
        let todo = base.clone();
        let p = piso(&base, &todo);
        assert_eq!((p.admitidos, p.retenidos, p.pasa), (30, 30, true));
        // Pierde uno común de 30: 29/30 = 0.967, pasa.
        let mut uno = todo.clone();
        uno[10].pasa = false;
        assert!(piso(&base, &uno).pasa);
        // Pierde un guardrail: no pasa aunque la retención alcance.
        let mut g = todo.clone();
        g[0].pasa = false;
        let p = piso(&base, &g);
        assert_eq!(
            (p.guardrails_admitidos, p.guardrails_retenidos, p.pasa),
            (5, 4, false)
        );
        // Un admitido que falta en la nueva corrida cuenta como perdido.
        assert_eq!(piso(&base, &todo[..29]).retenidos, 29);
    }

    #[test]
    fn solo_entran_los_casos_aprobados() {
        let dir = tempfile::tempdir().unwrap();
        let ruta = dir.path().join("g.jsonl");
        let mut c = vec![
            caso("reglas", "a".into(), "1".into(), "redactado"),
            caso("reglas", "b".into(), "2".into(), "redactado"),
            caso("reglas", "c".into(), "3".into(), "redactado"),
        ];
        c[0].aprobada = Some(true);
        c[1].aprobada = Some(false);
        escribir_casos(&ruta, &c).unwrap();
        let a = aprobados(&[&ruta]).unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].pregunta, "a");
    }
}
