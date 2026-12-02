//! Copia inicial de `bootstrap/` con `Cargo.lock`. Eficiencia y la línea base de Seguridad la usan.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::perfiles::herramientas::EjecutorHerramienta;

/// Comando que genera el `Cargo.lock` dentro de una copia de trabajo. Solo escribe en `/tmp/w` y `/salida`.
// Sin el preludio, cargo no ve el reemplazo de fuente al vendor y falla offline; el test `comando_lock_empieza_con_preludio` vigila que siga igual a `PRELUDIO`.
pub const COMANDO_LOCK: &str = "export CARGO_HOME=/tmp/cargo-home && mkdir -p \"$CARGO_HOME\" && cp /cache/config.toml \"$CARGO_HOME/config.toml\" && mkdir -p /tmp/w && cp -a /repo/. /tmp/w/ && cd /tmp/w && cargo metadata --offline --format-version 1 > /dev/null && cp Cargo.lock /salida/Cargo.lock";

/// Carpeta inicial de una tarea. Si hay copia de trabajo, se borra al soltar `Inicial`.
pub struct Inicial {
    pub carpeta: PathBuf,
    /// Carpeta temporal que contiene la copia. `None` si se usa `bootstrap` tal cual.
    trabajo: Option<tempfile::TempDir>,
}

impl Inicial {
    /// Borra la copia de trabajo. Solo toca rutas dentro de `tmp`. Sin copia no hace nada.
    pub fn borrar(self, tmp: &Path) -> io::Result<()> {
        match self.trabajo {
            Some(trabajo) => crate::borrado::borrar_dir_dentro(tmp, trabajo.path()),
            None => Ok(()),
        }
    }
}

/// Prepara la carpeta inicial. Con `Cargo.lock` o sin `Cargo.toml` devuelve `bootstrap` tal cual.
pub fn preparar(
    bootstrap: &Path,
    repo_copia: &Path,
    tmp: &Path,
    fabrica: &dyn Fn(&Path) -> Box<dyn EjecutorHerramienta>,
) -> Result<Inicial, String> {
    if !bootstrap.join("Cargo.toml").is_file() || bootstrap.join("Cargo.lock").is_file() {
        return Ok(Inicial {
            carpeta: bootstrap.to_path_buf(),
            trabajo: None,
        });
    }

    // Si algo falla desde aquí, `temp` se borra al salir.
    let temp = super::temporal(tmp).map_err(|e| format!("no se pudo crear el temporal: {e}"))?;
    let copia = temp.path().join("repo");
    super::copiar_repo(bootstrap, &copia)
        .map_err(|e| format!("no se pudo copiar bootstrap: {e}"))?;
    let semilla = repo_copia.join("Cargo.lock");
    if semilla.is_file() {
        fs::copy(&semilla, copia.join("Cargo.lock"))
            .map_err(|e| format!("no se pudo copiar la semilla del lock: {e}"))?;
    }

    let ejecutor = fabrica(&copia);
    let salida = ejecutor
        .ejecutar(COMANDO_LOCK)
        .map_err(|e| format!("no se pudo generar Cargo.lock: {e}"))?;
    if salida.codigo != 0 {
        return Err(format!(
            "cargo metadata falló con código {}: {}",
            salida.codigo,
            recortar(&salida.stderr)
        ));
    }
    let Some(lock) = salida.archivos.get("Cargo.lock") else {
        return Err(format!(
            "no llegó Cargo.lock desde el contenedor: {}",
            recortar(&salida.stderr)
        ));
    };
    fs::write(copia.join("Cargo.lock"), lock)
        .map_err(|e| format!("no se pudo escribir Cargo.lock: {e}"))?;

    Ok(Inicial {
        carpeta: copia,
        trabajo: Some(temp),
    })
}

/// Stderr recortado a 200 caracteres, sin espacios sobrantes.
fn recortar(texto: &str) -> String {
    texto.trim().chars().take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oracle::ErrorOraculo;
    use crate::oracle::descarga::PRELUDIO;
    use crate::oracle::perfiles::herramientas::SalidaHerramienta;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    /// Lo que anota el ejecutor falso durante la prueba.
    #[derive(Default)]
    struct Registro {
        comandos: RefCell<Vec<String>>,
        /// Contenido del `Cargo.lock` de la copia, leído al ejecutar.
        lock_visto: RefCell<Option<String>>,
        fabricadas: Cell<usize>,
    }

    /// Ejecutor falso. Responde con `salida`, o con error de infraestructura si es `None`.
    struct Falso {
        reg: Rc<Registro>,
        ruta: PathBuf,
        salida: Option<SalidaHerramienta>,
    }

    impl EjecutorHerramienta for Falso {
        fn ejecutar(&self, cmd: &str) -> Result<SalidaHerramienta, ErrorOraculo> {
            self.reg.comandos.borrow_mut().push(cmd.to_string());
            *self.reg.lock_visto.borrow_mut() =
                fs::read_to_string(self.ruta.join("Cargo.lock")).ok();
            self.salida
                .clone()
                .ok_or_else(|| ErrorOraculo::Infra("sin podman".into()))
        }
    }

    /// Fábrica que cuenta sus llamadas y arma un `Falso` sobre la ruta que recibe.
    fn fabrica_falsa(
        reg: &Rc<Registro>,
        salida: Option<SalidaHerramienta>,
    ) -> impl Fn(&Path) -> Box<dyn EjecutorHerramienta> {
        let reg = Rc::clone(reg);
        move |ruta: &Path| -> Box<dyn EjecutorHerramienta> {
            reg.fabricadas.set(reg.fabricadas.get() + 1);
            Box::new(Falso {
                reg: Rc::clone(&reg),
                ruta: ruta.to_path_buf(),
                salida: salida.clone(),
            })
        }
    }

    fn escribir(dir: &Path, nombre: &str, contenido: &str) {
        fs::write(dir.join(nombre), contenido).unwrap();
    }

    /// Bootstrap con `Cargo.toml`, y con `Cargo.lock` si `lock` es verdadero.
    fn bootstrap(lock: bool) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        escribir(dir.path(), "Cargo.toml", "[package]\nname = \"x\"\n");
        if lock {
            escribir(dir.path(), "Cargo.lock", "lock-bootstrap");
        }
        dir
    }

    /// Salida del ejecutor con un `Cargo.lock` generado.
    fn salida_con_lock(contenido: &str) -> SalidaHerramienta {
        let mut salida = SalidaHerramienta::default();
        salida
            .archivos
            .insert("Cargo.lock".into(), contenido.into());
        salida
    }

    fn cuenta_entradas(dir: &Path) -> usize {
        fs::read_dir(dir).unwrap().count()
    }

    #[test]
    fn genera_lock_en_copia_con_semilla_del_repo() {
        let boot = bootstrap(false);
        let repo = tempfile::tempdir().unwrap();
        escribir(repo.path(), "Cargo.lock", "lock-semilla");
        let tmp = tempfile::tempdir().unwrap();
        let reg = Rc::new(Registro::default());

        let fab = fabrica_falsa(&reg, Some(salida_con_lock("lock-nuevo")));
        let inicial =
            preparar(boot.path(), repo.path(), tmp.path(), &fab).expect("debe preparar la copia");

        assert_eq!(
            fs::read_to_string(inicial.carpeta.join("Cargo.lock")).unwrap(),
            "lock-nuevo"
        );
        let comandos = reg.comandos.borrow();
        assert_eq!(comandos.len(), 1);
        assert!(comandos[0].contains("--offline"));
        assert!(comandos[0].contains("/tmp/w"));
        assert_ne!(inicial.carpeta, boot.path());
        assert!(inicial.carpeta.starts_with(tmp.path()));
        // La semilla del repo ya estaba en la copia cuando corrió el ejecutor.
        assert_eq!(reg.lock_visto.borrow().as_deref(), Some("lock-semilla"));
    }

    #[test]
    fn comando_solo_escribe_en_tmp_w_o_salida() {
        let boot = bootstrap(false);
        let repo = tempfile::tempdir().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let reg = Rc::new(Registro::default());

        let fab = fabrica_falsa(&reg, Some(salida_con_lock("lock-nuevo")));
        preparar(boot.path(), repo.path(), tmp.path(), &fab).expect("debe preparar la copia");

        assert_eq!(*reg.comandos.borrow(), vec![COMANDO_LOCK.to_string()]);
        assert!(!COMANDO_LOCK.contains("> /repo"));
        assert!(!COMANDO_LOCK.contains("/repo/Cargo.lock"));
        let resto = COMANDO_LOCK
            .strip_prefix(PRELUDIO)
            .expect("el comando del lock empieza con PRELUDIO");
        for segmento in resto.split("&&") {
            let segmento = segmento.trim();
            if segmento.starts_with("cp ") {
                let destino = segmento.split_whitespace().last().unwrap();
                assert!(
                    destino.starts_with("/tmp/w/") || destino.starts_with("/salida/"),
                    "cp con destino inesperado: {segmento}"
                );
            }
        }
    }

    #[test]
    fn comando_lock_empieza_con_preludio() {
        assert!(COMANDO_LOCK.starts_with(PRELUDIO), "{COMANDO_LOCK}");
        let boot = bootstrap(false);
        let repo = tempfile::tempdir().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let reg = Rc::new(Registro::default());

        let fab = fabrica_falsa(&reg, Some(salida_con_lock("lock-nuevo")));
        preparar(boot.path(), repo.path(), tmp.path(), &fab).expect("debe preparar la copia");

        let comandos = reg.comandos.borrow();
        let cmd = comandos.first().expect("debe ejecutar un comando");
        assert!(cmd.starts_with(PRELUDIO), "{cmd}");
        assert!(cmd.contains("cp /cache/config.toml"), "{cmd}");
    }

    #[test]
    fn con_lock_devuelve_bootstrap_sin_ejecutar() {
        let boot = bootstrap(true);
        let repo = tempfile::tempdir().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let reg = Rc::new(Registro::default());

        let fab = fabrica_falsa(&reg, Some(salida_con_lock("lock-nuevo")));
        let inicial = preparar(boot.path(), repo.path(), tmp.path(), &fab)
            .expect("debe devolver el bootstrap");

        assert_eq!(inicial.carpeta, boot.path());
        assert_eq!(reg.fabricadas.get(), 0);
        assert!(reg.comandos.borrow().is_empty());
        assert_eq!(cuenta_entradas(tmp.path()), 0);
    }

    #[test]
    fn falla_con_codigo_distinto_de_cero_y_stderr_en_el_motivo() {
        let boot = bootstrap(false);
        let repo = tempfile::tempdir().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let reg = Rc::new(Registro::default());
        let salida = SalidaHerramienta {
            codigo: 1,
            stderr: "boom".into(),
            ..SalidaHerramienta::default()
        };

        let fab = fabrica_falsa(&reg, Some(salida));
        let error = match preparar(boot.path(), repo.path(), tmp.path(), &fab) {
            Ok(_) => panic!("debía fallar con código 1"),
            Err(motivo) => motivo,
        };

        assert!(error.contains("boom"), "motivo: {error}");
        // El temporal se borra al salir con error.
        assert_eq!(cuenta_entradas(tmp.path()), 0);
    }

    #[test]
    fn error_de_infra_del_ejecutor_es_err() {
        let boot = bootstrap(false);
        let repo = tempfile::tempdir().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let reg = Rc::new(Registro::default());

        let fab = fabrica_falsa(&reg, None);
        let error = match preparar(boot.path(), repo.path(), tmp.path(), &fab) {
            Ok(_) => panic!("debía fallar con error de infra"),
            Err(motivo) => motivo,
        };

        assert!(error.contains("sin podman"), "motivo: {error}");
        assert_eq!(cuenta_entradas(tmp.path()), 0);
    }

    #[test]
    fn sin_cargo_toml_devuelve_bootstrap_sin_ejecutar() {
        let boot = tempfile::tempdir().unwrap();
        let repo = tempfile::tempdir().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let reg = Rc::new(Registro::default());

        let fab = fabrica_falsa(&reg, Some(salida_con_lock("lock-nuevo")));
        let inicial = preparar(boot.path(), repo.path(), tmp.path(), &fab)
            .expect("debe devolver el bootstrap");

        assert_eq!(inicial.carpeta, boot.path());
        assert_eq!(reg.fabricadas.get(), 0);
        assert!(reg.comandos.borrow().is_empty());
        // Sin copia, borrar no toca nada: el bootstrap sigue en pie.
        inicial.borrar(tmp.path()).expect("borrar sin copia");
        assert!(boot.path().exists());
    }

    #[test]
    fn borrar_elimina_la_copia() {
        let boot = bootstrap(false);
        let repo = tempfile::tempdir().unwrap();
        escribir(repo.path(), "Cargo.lock", "lock-semilla");
        let tmp = tempfile::tempdir().unwrap();
        let reg = Rc::new(Registro::default());

        let fab = fabrica_falsa(&reg, Some(salida_con_lock("lock-nuevo")));
        let inicial =
            preparar(boot.path(), repo.path(), tmp.path(), &fab).expect("debe preparar la copia");
        let copia = inicial.carpeta.clone();
        assert!(copia.exists());

        inicial.borrar(tmp.path()).expect("debe borrar la copia");

        assert!(!copia.exists());
        assert!(boot.path().exists());
    }
}
