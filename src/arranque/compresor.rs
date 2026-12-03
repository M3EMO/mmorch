//! Compresor de arranque (spec B3): decide qué skills salen del listado del modelo.
//!
//! Solo calcula. Nunca escribe `settings.json`: el usuario aplica el diff.

use std::collections::BTreeSet;

use serde::Serialize;

use super::redactar::nombre_de_linea;

/// Skills de Claude Code y de anthropic-skills que quedan visibles aunque no se usen: otra regla
/// pide cargarlas (spec B3, palanca 2). Un nombre que termina en `*` es un prefijo.
pub const SIEMPRE_VISIBLES: [&str; 5] = [
    "artifact-*",
    "anthropic-skills:docs",
    "anthropic-skills:built-in-browser",
    "anthropic-skills:chrome-browser",
    "claude-api",
];

/// Qué palanca oculta una skill, o por qué queda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Destino {
    /// Se usó en el mes.
    Usada,
    /// Skill propia: se recorta su descripción, no se oculta (palanca 3).
    Propia,
    /// Está en `SIEMPRE_VISIBLES`.
    Protegida,
    /// Otro plugin (ponytail, productivity, ...): la spec no lo toca.
    FueraDeAlcance,
    /// Palanca 1: skill o comando de ECC sin uso en el mes.
    OcultaEcc,
    /// Palanca 2: skill de Claude Code o de anthropic-skills sin uso en el mes.
    OcultaClaude,
}

impl Destino {
    pub fn oculta(self) -> bool {
        matches!(self, Destino::OcultaEcc | Destino::OcultaClaude)
    }

    /// Lee el nombre que imprime `r00t arranque visibles` (`Usada`, `Propia`, ...).
    pub fn de_nombre(n: &str) -> Option<Destino> {
        use Destino::*;
        [
            Usada,
            Propia,
            Protegida,
            FueraDeAlcance,
            OcultaEcc,
            OcultaClaude,
        ]
        .into_iter()
        .find(|d| format!("{d:?}") == n)
    }
}

/// Una skill visible que el listado comprimido perdió o cambió.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Falla {
    pub nombre: String,
    pub destino: Destino,
    /// `falta` o `cambio`.
    pub motivo: &'static str,
}

/// Chequeo determinista que reemplaza la batería de ruteo (decisión del usuario 2026-12-02).
/// Cada skill visible sigue en el listado comprimido. Una propia puede recortar su descripción
/// (palanca 3); el resto conserva su línea exacta. Que sobre una oculta no es falla.
pub fn chequear(base: &str, comprimido: &str, visibles: &[(String, Destino)]) -> Vec<Falla> {
    let lineas = |listado: &str| -> std::collections::BTreeMap<String, String> {
        listado
            .lines()
            .filter_map(|l| nombre_de_linea(l).map(|n| (n.to_string(), l.to_string())))
            .collect()
    };
    let (b, c) = (lineas(base), lineas(comprimido));
    visibles
        .iter()
        .filter(|(_, d)| !d.oculta())
        .filter_map(|(n, d)| {
            let motivo = match c.get(n) {
                None => "falta",
                Some(l) if *d != Destino::Propia && b.get(n) != Some(l) => "cambio",
                Some(_) => return None,
            };
            Some(Falla {
                nombre: n.clone(),
                destino: *d,
                motivo,
            })
        })
        .collect()
}

/// Destino de cada skill del listado. `usadas` sale de `uso::ruteo_de_carpeta` del mes;
/// `propias` son las skills de `~/.claude/skills` y los comandos propios.
pub fn visibilidad(
    nombres: &[String],
    usadas: &BTreeSet<String>,
    propias: &BTreeSet<String>,
) -> Vec<(String, Destino)> {
    nombres
        .iter()
        .map(|n| {
            let protegida = SIEMPRE_VISIBLES.iter().any(|p| match p.strip_suffix('*') {
                Some(prefijo) => n.starts_with(prefijo),
                None => n == p,
            });
            let plugin = n.split_once(':').map(|(p, _)| p);
            let d = if usadas.contains(n) {
                Destino::Usada
            } else if propias.contains(n) {
                Destino::Propia
            } else if protegida {
                Destino::Protegida
            } else if plugin == Some("ecc") {
                Destino::OcultaEcc
            } else if matches!(plugin, None | Some("anthropic-skills")) {
                Destino::OcultaClaude
            } else {
                Destino::FueraDeAlcance
            };
            (n.clone(), d)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_chequeo_pide_cada_visible_y_la_linea_exacta_salvo_en_las_propias() {
        let base = "- grill-me: Interview the user.\n- ecc:plan: Plan.\n- ecc:go-review: Go.\n- loop: Loop.";
        let v: Vec<(String, Destino)> = [
            ("grill-me", Destino::Propia),
            ("ecc:plan", Destino::Usada),
            ("loop", Destino::Protegida),
            ("ecc:go-review", Destino::OcultaEcc),
        ]
        .map(|(n, d)| (n.to_string(), d))
        .to_vec();
        assert!(chequear(base, base, &v).is_empty());
        // Propia recortada pasa; usada cambiada y protegida perdida fallan; la oculta no cuenta.
        let comp = "- grill-me: Interview.\n- ecc:plan: Planea.";
        let f: Vec<_> = chequear(base, comp, &v)
            .into_iter()
            .map(|f| (f.nombre, f.motivo))
            .collect();
        assert_eq!(f, [("ecc:plan".into(), "cambio"), ("loop".into(), "falta")]);
        assert_eq!(
            Destino::de_nombre("FueraDeAlcance"),
            Some(Destino::FueraDeAlcance)
        );
        assert_eq!(Destino::de_nombre("otra"), None);
    }

    #[test]
    fn oculta_solo_ecc_y_claude_sin_uso_y_respeta_las_protegidas() {
        let nombres: Vec<String> = [
            "ecc:plan",
            "ecc:go-review",
            "grill-me",
            "loop",
            "artifact-design",
            "claude-api",
            "anthropic-skills:pdf",
            "anthropic-skills:docs",
            "ponytail:ponytail",
        ]
        .map(String::from)
        .to_vec();
        let usadas = BTreeSet::from(["ecc:plan".to_string()]);
        let propias = BTreeSet::from(["grill-me".to_string()]);
        let d: Vec<Destino> = visibilidad(&nombres, &usadas, &propias)
            .into_iter()
            .map(|(_, d)| d)
            .collect();
        use Destino::*;
        assert_eq!(
            d,
            [
                Usada,
                OcultaEcc,
                Propia,
                OcultaClaude,
                Protegida,
                Protegida,
                OcultaClaude,
                Protegida,
                FueraDeAlcance
            ]
        );
    }
}
