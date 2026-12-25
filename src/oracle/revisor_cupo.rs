//! Camino por cupo del revisor (Tarea 195, parte 3): las respuestas del modelo vienen de archivos. Cada
//! llamada que no tiene su respuesta deja un pedido en `pedidos/`, y la llamada da error "pendiente" hasta que
//! alguien escriba `respuestas/<clave>.txt`.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use serde_json::json;
use tempfile::NamedTempFile;

use super::ErrorOraculo;
use super::juez::ModeloJuez;
use super::revisor::FASE_SEGUNDA;
use crate::goal::calcular_hash;
use crate::proveedores::{Prompt, RespuestaJuez};

/// Revisor por cupo: en vez de llamar a un modelo, lee `respuestas/<clave>.txt` de `dir`. Si la respuesta no
/// está, deja el pedido en `pedidos/<clave>.json` y la llamada da error "pendiente".
pub struct RevisorCupo {
    /// Carpeta del cupo: `respuestas/` y `pedidos/` cuelgan de ella.
    pub dir: PathBuf,
    /// Alias del modelo que va en cada pedido, por ejemplo `haiku`.
    pub modelo: String,
    /// Claves de los pedidos que quedaron sin respuesta en esta corrida, ordenadas.
    pendientes: Mutex<BTreeSet<String>>,
}

impl RevisorCupo {
    pub fn nuevo(dir: impl Into<PathBuf>, modelo: impl Into<String>) -> Self {
        RevisorCupo {
            dir: dir.into(),
            modelo: modelo.into(),
            pendientes: Mutex::new(BTreeSet::new()),
        }
    }

    /// Claves de los pedidos sin respuesta, ordenadas.
    pub fn pendientes(&self) -> Vec<String> {
        self.pendientes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .cloned()
            .collect()
    }

    /// Escribe el pedido de `prompt` en `pedidos/<clave>.json`, por un temporal de la misma carpeta que se
    /// renombra al final: un corte no deja un JSON a medias.
    fn escribir_pedido(
        &self,
        clave: &str,
        sistema: &str,
        prompt: &Prompt,
    ) -> Result<(), ErrorOraculo> {
        let carpeta = self.dir.join("pedidos");
        fs::create_dir_all(&carpeta)
            .map_err(|e| ErrorOraculo::Infra(format!("crear {}: {e}", carpeta.display())))?;
        let pedido = json!({
            "clave": clave,
            "sistema": sistema,
            "usuario": prompt.usuario,
            "modelo": self.modelo,
            "max_tokens": prompt.max_tokens,
        });
        let texto = serde_json::to_string_pretty(&pedido)
            .map_err(|e| ErrorOraculo::Infra(format!("serializar el pedido {clave}: {e}")))?;
        let mut temporal = NamedTempFile::new_in(&carpeta).map_err(|e| {
            ErrorOraculo::Infra(format!("crear el temporal del pedido {clave}: {e}"))
        })?;
        temporal
            .write_all(format!("{texto}\n").as_bytes())
            .map_err(|e| ErrorOraculo::Infra(format!("escribir el pedido {clave}: {e}")))?;
        temporal
            .persist(carpeta.join(format!("{clave}.json")))
            .map_err(|e| ErrorOraculo::Infra(format!("guardar el pedido {clave}: {}", e.error)))?;
        Ok(())
    }
}

/// Clave del cupo de un prompt. La segunda lectura del revisor lleva `lectura=2` para no leer la respuesta
/// de la primera cuando ambas arman el mismo texto; con cualquier otra fase es el hash de sistema y usuario.
pub(crate) fn clave_de(prompt: &Prompt) -> String {
    let sistema = prompt.sistema.clone().unwrap_or_default();
    if prompt.fase == FASE_SEGUNDA {
        calcular_hash(format!("{sistema}\n{}\nlectura=2", prompt.usuario).as_bytes())
    } else {
        calcular_hash(format!("{sistema}\n{}", prompt.usuario).as_bytes())
    }
}

impl ModeloJuez for RevisorCupo {
    fn consultar(&self, prompt: &Prompt) -> Result<RespuestaJuez, ErrorOraculo> {
        let sistema = prompt.sistema.clone().unwrap_or_default();
        let clave = clave_de(prompt);
        let respuesta = self.dir.join("respuestas").join(format!("{clave}.txt"));
        match fs::read_to_string(&respuesta) {
            Ok(texto) => {
                return Ok(RespuestaJuez {
                    texto,
                    truncada: false,
                    costo_usd: 0.0,
                });
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(ErrorOraculo::Infra(format!(
                    "leer la respuesta {}: {e}",
                    respuesta.display()
                )));
            }
        }
        self.escribir_pedido(&clave, &sistema, prompt)?;
        self.pendientes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(clave.clone());
        Err(ErrorOraculo::Infra(format!("pendiente: {clave}")))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use tempfile::TempDir;

    use super::*;
    use crate::proveedores::Prompt;

    fn prompt(sistema: Option<&str>, usuario: &str) -> Prompt {
        Prompt {
            sistema: sistema.map(str::to_string),
            usuario: usuario.into(),
            max_tokens: 1024,
            fase: "revisor".into(),
            reintento_juez: false,
        }
    }

    /// La clave de antes de la segunda lectura: hash de sistema, salto de línea y usuario.
    fn clave_de_hoy(p: &Prompt) -> String {
        let sistema = p.sistema.clone().unwrap_or_default();
        calcular_hash(format!("{sistema}\n{}", p.usuario).as_bytes())
    }

    #[test]
    fn con_fase_revisor_la_clave_es_la_de_hoy_y_el_literal_fijo() {
        let p = prompt(Some("S"), "U");

        assert_eq!(clave_de(&p), clave_de_hoy(&p));
        assert_eq!(clave_de(&p), "729b7c94ffa5f8f3");
    }

    #[test]
    fn con_fase_segunda_la_clave_difiere_y_lleva_lectura_2() {
        let p = Prompt {
            fase: FASE_SEGUNDA.into(),
            ..prompt(Some("S"), "U")
        };

        assert_ne!(clave_de(&p), clave_de_hoy(&p));
        assert_eq!(clave_de(&p), calcular_hash("S\nU\nlectura=2".as_bytes()));
    }

    #[test]
    fn con_fase_segunda_consultar_pide_la_clave_nueva_y_no_lee_la_vieja() {
        let base = TempDir::new().expect("temporal");
        let cupo = RevisorCupo::nuevo(base.path().join("cupo"), "haiku");
        let p = Prompt {
            fase: FASE_SEGUNDA.into(),
            ..prompt(Some("S"), "U")
        };
        let vieja = calcular_hash("S\nU".as_bytes());
        let nueva = clave_de(&p);
        // Hay respuesta para la clave vieja: la segunda lectura no debe leerla.
        let respuestas = base.path().join("cupo/respuestas");
        fs::create_dir_all(&respuestas).expect("respuestas");
        fs::write(respuestas.join(format!("{vieja}.txt")), "vieja").expect("respuesta");

        let error = cupo
            .consultar(&p)
            .expect_err("sin respuesta de la clave nueva hay pendiente");

        assert!(
            matches!(&error, ErrorOraculo::Infra(m) if *m == format!("pendiente: {nueva}")),
            "{error:?}"
        );
        assert_eq!(
            nombres(&base.path().join("cupo/pedidos")),
            vec![format!("{nueva}.json")]
        );
        assert_eq!(cupo.pendientes(), vec![nueva]);
    }

    /// Nombres de los archivos de `carpeta`, ordenados.
    fn nombres(carpeta: &Path) -> Vec<String> {
        let mut salida: Vec<String> = fs::read_dir(carpeta)
            .expect("lee la carpeta")
            .map(|e| {
                e.expect("entrada")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        salida.sort();
        salida
    }

    #[test]
    fn respuesta_existente_da_el_texto_con_costo_cero() {
        let base = TempDir::new().expect("temporal");
        let cupo = RevisorCupo::nuevo(base.path().join("cupo"), "haiku");
        let p = prompt(Some("sistema"), "usuario");
        let respuestas = base.path().join("cupo/respuestas");
        fs::create_dir_all(&respuestas).expect("respuestas");
        fs::write(
            respuestas.join(format!("{}.txt", clave_de_hoy(&p))),
            r#"{"hallazgos":[]}"#,
        )
        .expect("respuesta");

        let salida = cupo.consultar(&p).expect("hay respuesta: no es error");

        assert_eq!(salida.texto, r#"{"hallazgos":[]}"#);
        assert!(!salida.truncada);
        assert_eq!(salida.costo_usd, 0.0);
        assert!(
            cupo.pendientes().is_empty(),
            "con respuesta no hay pendiente"
        );
        assert!(
            !base.path().join("cupo/pedidos").exists(),
            "con respuesta no se escribe pedido"
        );
    }

    #[test]
    fn sin_respuesta_escribe_el_pedido_y_da_pendiente() {
        let base = TempDir::new().expect("temporal");
        let cupo = RevisorCupo::nuevo(base.path().join("cupo"), "haiku");
        let p = prompt(Some("sistema del revisor"), "el usuario");
        let clave = clave_de_hoy(&p);

        let error = cupo.consultar(&p).expect_err("sin respuesta hay pendiente");

        assert!(
            matches!(&error, ErrorOraculo::Infra(m) if *m == format!("pendiente: {clave}")),
            "{error:?}"
        );
        let pedidos = base.path().join("cupo/pedidos");
        // Solo el pedido: el temporal no queda en la carpeta.
        assert_eq!(nombres(&pedidos), vec![format!("{clave}.json")]);
        let texto = fs::read_to_string(pedidos.join(format!("{clave}.json"))).expect("pedido");
        let json: serde_json::Value = serde_json::from_str(&texto).expect("JSON válido");
        assert_eq!(json["clave"], clave);
        assert_eq!(json["sistema"], "sistema del revisor");
        assert_eq!(json["usuario"], "el usuario");
        assert_eq!(json["modelo"], "haiku");
        assert_eq!(json["max_tokens"], 1024);
        assert_eq!(cupo.pendientes(), vec![clave]);
    }

    #[test]
    fn sin_sistema_el_pedido_lleva_cadena_vacia() {
        let base = TempDir::new().expect("temporal");
        let cupo = RevisorCupo::nuevo(base.path().join("cupo"), "haiku");
        let p = prompt(None, "solo usuario");
        let clave = clave_de_hoy(&p);

        assert!(cupo.consultar(&p).is_err());

        let texto = fs::read_to_string(base.path().join(format!("cupo/pedidos/{clave}.json")))
            .expect("pedido");
        let json: serde_json::Value = serde_json::from_str(&texto).expect("JSON válido");
        assert_eq!(json["sistema"], "");
    }

    #[test]
    fn misma_entrada_da_la_misma_clave() {
        let base = TempDir::new().expect("temporal");
        let cupo = RevisorCupo::nuevo(base.path().join("cupo"), "haiku");
        let p = prompt(Some("s"), "u");

        assert!(cupo.consultar(&p).is_err());
        assert!(cupo.consultar(&p).is_err());

        // Una sola clave: el conjunto no repite y el archivo es el mismo.
        assert_eq!(cupo.pendientes(), vec![clave_de_hoy(&p)]);
        assert_eq!(nombres(&base.path().join("cupo/pedidos")).len(), 1);
        // Otra entrada da otra clave.
        assert_ne!(clave_de_hoy(&p), clave_de_hoy(&prompt(Some("s"), "u2")));
    }

    #[test]
    fn pendientes_salen_ordenadas() {
        let base = TempDir::new().expect("temporal");
        let cupo = RevisorCupo::nuevo(base.path().join("cupo"), "haiku");
        let a = prompt(Some("s"), "primero");
        let b = prompt(Some("s"), "segundo");

        assert!(cupo.consultar(&b).is_err());
        assert!(cupo.consultar(&a).is_err());

        let mut esperadas = vec![clave_de_hoy(&a), clave_de_hoy(&b)];
        esperadas.sort();
        assert_eq!(cupo.pendientes(), esperadas);
    }
}
