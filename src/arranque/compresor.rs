//! Compresor de arranque (spec B3): decide qué skills salen del listado del modelo.
//!
//! Solo calcula. Nunca escribe `settings.json`: el usuario aplica el diff.

use std::collections::BTreeSet;

use serde::Serialize;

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
