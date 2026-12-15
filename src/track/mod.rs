//! Track: guarda una fila por corrida y compara configuraciones con la cota de Wilson.

pub mod stats;

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use thiserror::Error as ErrorDerive;

use crate::config::root_home;
use crate::observe::jsonl;
use crate::tipos::{Decision, Estado, Fila, Rol};

/// Errores de Track. Salen con código 3.
#[derive(Debug, ErrorDerive)]
pub enum ErrorTrack {
    #[error("error de E/S")]
    Io(#[from] io::Error),
    #[error("error de JSON")]
    Json(#[from] serde_json::Error),
    #[error("{archivo}: la línea {linea} es inválida")]
    Linea {
        archivo: String,
        linea: usize,
        #[source]
        fuente: serde_json::Error,
    },
    /// Las filas de las dos configuraciones usan rúbricas distintas. Sus puntajes no son comparables.
    #[error("rúbricas distintas: {a:?} frente a {b:?}; no se comparan")]
    RubricasDistintas { a: Vec<String>, b: Vec<String> },
}

/// Filtro de filas. Un campo en `None` no filtra.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filtro {
    pub tarea: Option<String>,
    pub config: Option<String>,
}

/// Estadística de una configuración. Solo cuenta filas válidas (no invalidadas).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatModelo {
    pub etiqueta: String,
    pub n: u32,
    pub exitos: u32,
    pub wilson_inf: f64,
    pub usd_medio: f64,
    /// Filas válidas sin veredicto (infraestructura). No cuentan en `n` ni en `exitos`.
    #[serde(default)]
    pub sin_veredicto: u32,
    /// Filas no invalidadas por commit del binario (cortado a 8 caracteres). Sin commit: `sin-commit`.
    /// Cuenta todas las filas no invalidadas, también las sin veredicto.
    #[serde(default)]
    pub commits_binario: BTreeMap<String, u32>,
    /// Mediana de la brecha de las filas medibles con brecha. `None` si no hay ninguna.
    #[serde(default)]
    pub brecha_mediana: Option<f64>,
    /// Filas medibles que entraron a la mediana (con brecha). Las filas sin brecha cuentan en `n` pero no aquí.
    #[serde(default)]
    pub n_brecha: u32,
}

/// Resultado de comparar dos configuraciones en una tarea.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Comparacion {
    pub tarea: String,
    pub a: StatModelo,
    pub b: StatModelo,
    pub mejor: Option<String>,
    /// Lado con mayor cota de Wilson: `"a"` o `"b"`. `None` en empate. Misma regla que `mejor`.
    pub lado_mejor: Option<String>,
}

/// Fila sin veredicto: infraestructura, no fracaso del modelo. Es `SinVeredicto` o tiene `SinDecision`.
pub fn es_sin_veredicto(fila: &Fila) -> bool {
    fila.veredicto.estado == Estado::SinVeredicto
        || fila
            .veredicto
            .informe
            .as_ref()
            .is_some_and(|informe| informe.decision == Decision::SinDecision)
}

/// Brecha de una fila: la fracción que pasa del contrato menos la que pasa del oculto, sin redondear.
/// `None` si el total del contrato o del oculto es 0. Negativa es válida; no mira `invalida` ni `estado`.
pub fn brecha(fila: &Fila) -> Option<f64> {
    let contrato = &fila.veredicto.contrato;
    let oculto = &fila.veredicto.oculto;
    if contrato.total == 0 || oculto.total == 0 {
        return None;
    }
    Some(
        f64::from(contrato.pasa) / f64::from(contrato.total)
            - f64::from(oculto.pasa) / f64::from(oculto.total),
    )
}

/// Filas como objetos JSON: la fila completa más la clave `brecha` al nivel de arriba (`null` si no hay brecha).
pub fn filas_con_brecha(filas: &[Fila]) -> Vec<serde_json::Value> {
    filas
        .iter()
        .map(|fila| {
            let mut valor =
                serde_json::to_value(fila).expect("una Fila siempre se serializa a JSON");
            if let Some(obj) = valor.as_object_mut() {
                obj.insert(
                    "brecha".into(),
                    brecha(fila).map_or(serde_json::Value::Null, serde_json::Value::from),
                );
            }
            valor
        })
        .collect()
}

impl Filtro {
    fn admite(&self, fila: &Fila) -> bool {
        self.tarea.as_deref().is_none_or(|t| t == fila.tarea)
            && self.config.as_deref().is_none_or(|c| c == fila.config)
    }
}

/// Ruta de `runs.jsonl` dentro de `ROOT_HOME`.
pub fn ruta_runs() -> PathBuf {
    root_home().join("runs.jsonl")
}

/// Agrega una fila a `runs.jsonl` de `ROOT_HOME`.
pub fn agregar(f: &Fila) -> io::Result<()> {
    agregar_en(&ruta_runs(), f)
}

/// Agrega una fila al archivo indicado, con lock y rotación.
pub fn agregar_en(ruta: &Path, f: &Fila) -> io::Result<()> {
    let linea = serde_json::to_string(f).map_err(io::Error::other)?;
    jsonl::agregar(ruta, &linea, jsonl::UMBRAL_POR_DEFECTO)
}

/// Filas de `runs.jsonl` de `ROOT_HOME` que pasan el filtro.
pub fn filas(filtro: &Filtro) -> Result<Vec<Fila>, ErrorTrack> {
    filas_de(&ruta_runs(), filtro)
}

/// Filas del archivo indicado que pasan el filtro. Un archivo inexistente da una lista vacía.
pub fn filas_de(ruta: &Path, filtro: &Filtro) -> Result<Vec<Fila>, ErrorTrack> {
    // Lista y lee con un solo lock compartido: una rotación no deja afuera un archivo.
    // Lee con `read_to_string` y no con `leer_texto`, que tomaría el lock otra vez.
    jsonl::con_lock_compartido(ruta, |_| -> Result<Vec<Fila>, ErrorTrack> {
        let mut filas = Vec::new();
        for archivo in jsonl::archivos_en_orden(ruta)? {
            let texto = std::fs::read_to_string(&archivo)?;
            // El número de línea cuenta también las líneas en blanco, que se omiten. Es el de cada archivo.
            for (indice, linea) in texto.lines().enumerate() {
                if linea.trim().is_empty() {
                    continue;
                }
                let fila: Fila =
                    serde_json::from_str(linea).map_err(|fuente| ErrorTrack::Linea {
                        archivo: archivo.display().to_string(),
                        linea: indice + 1,
                        fuente,
                    })?;
                if filtro.admite(&fila) {
                    filas.push(fila);
                }
            }
        }
        Ok(filas)
    })
}

/// Estadística por modelo del rol de las filas de `tipo`.
pub fn estadisticas(rol: Rol, tipo: &str) -> Result<Vec<StatModelo>, ErrorTrack> {
    let filtro = Filtro {
        tarea: Some(tipo.into()),
        config: None,
    };
    Ok(estadisticas_de(&filas(&filtro)?, rol))
}

/// Estadística por modelo de `rol` de una lista de filas, en orden de etiqueta.
/// Una fila sin modelo para ese rol usa su `config` como etiqueta.
pub fn estadisticas_de(filas: &[Fila], rol: Rol) -> Vec<StatModelo> {
    let mut grupos: BTreeMap<&str, Vec<&Fila>> = BTreeMap::new();
    for fila in filas {
        let etiqueta = fila
            .modelos
            .get(&rol)
            .map_or(fila.config.as_str(), String::as_str);
        grupos.entry(etiqueta).or_default().push(fila);
    }
    grupos
        .into_iter()
        .map(|(etiqueta, del_grupo)| stat_de(etiqueta, &del_grupo))
        .collect()
}

/// Estadística de una configuración. Las filas invalidadas no cuentan.
/// Las filas sin veredicto tampoco cuentan en `n`, en éxitos ni en costo: se cuentan aparte.
fn stat_de(etiqueta: &str, filas: &[&Fila]) -> StatModelo {
    let validas: Vec<&Fila> = filas
        .iter()
        .copied()
        .filter(|fila| !fila.resumen.invalida)
        .collect();
    let mut commits_binario: BTreeMap<String, u32> = BTreeMap::new();
    for fila in &validas {
        *commits_binario
            .entry(clave_commit(&fila.commit_binario))
            .or_insert(0) += 1;
    }
    let (sin_veredicto, medibles): (Vec<&Fila>, Vec<&Fila>) =
        validas.into_iter().partition(|fila| es_sin_veredicto(fila));
    let n = u32::try_from(medibles.len()).unwrap_or(u32::MAX);
    let exitos = u32::try_from(
        medibles
            .iter()
            .filter(|fila| fila.veredicto.estado == Estado::Verde)
            .count(),
    )
    .unwrap_or(u32::MAX);
    let usd_total: f64 = medibles
        .iter()
        .map(|fila| fila.resumen.usd_api + fila.resumen.usd_cupo)
        .sum();
    let usd_medio = if n == 0 {
        0.0
    } else {
        usd_total / f64::from(n)
    };
    let mut brechas: Vec<f64> = medibles.iter().filter_map(|fila| brecha(fila)).collect();
    brechas.sort_by(f64::total_cmp);
    let mitad = brechas.len() / 2;
    let brecha_mediana = match brechas.len() {
        0 => None,
        impar if impar % 2 == 1 => Some(brechas[mitad]),
        _ => Some((brechas[mitad - 1] + brechas[mitad]) / 2.0),
    };
    StatModelo {
        etiqueta: etiqueta.into(),
        n,
        exitos,
        wilson_inf: stats::wilson_inferior(exitos, n),
        usd_medio,
        sin_veredicto: u32::try_from(sin_veredicto.len()).unwrap_or(u32::MAX),
        commits_binario,
        brecha_mediana,
        n_brecha: u32::try_from(brechas.len()).unwrap_or(u32::MAX),
    }
}

/// Clave de `commits_binario` de una fila: su commit cortado a 8 caracteres, o `sin-commit`.
fn clave_commit(commit: &str) -> String {
    if commit.is_empty() {
        "sin-commit".into()
    } else {
        commit.chars().take(8).collect()
    }
}

/// Valida los prefijos de `--commit-binario`: al menos 7 caracteres, todos hexadecimales en minúscula.
pub fn validar_prefijos(prefijos: &[String]) -> Result<(), String> {
    validar_prefijos_de("--commit-binario", prefijos)
}

/// Como `validar_prefijos`, con el nombre del flag que se muestra en el mensaje de error.
pub fn validar_prefijos_de(flag: &str, prefijos: &[String]) -> Result<(), String> {
    for prefijo in prefijos {
        if prefijo.chars().count() < 7 {
            return Err(format!(
                "{flag}: el prefijo {prefijo:?} tiene menos de 7 caracteres"
            ));
        }
        if let Some(caracter) = prefijo
            .chars()
            .find(|c| !matches!(c, '0'..='9' | 'a'..='f'))
        {
            return Err(format!(
                "{flag}: el prefijo {prefijo:?} tiene {caracter:?}, que no es hexadecimal en minúscula"
            ));
        }
    }
    Ok(())
}

/// Con prefijos, una fila entra solo si su commit empieza con alguno. Sin prefijos entran todas.
fn admite_commit(fila: &Fila, prefijos: &[String]) -> bool {
    prefijos.is_empty()
        || (!fila.commit_binario.is_empty()
            && prefijos
                .iter()
                .any(|prefijo| fila.commit_binario.starts_with(prefijo.as_str())))
}

/// Compara dos configuraciones de `tarea` en `runs.jsonl` de `ROOT_HOME`.
pub fn comparar(a: &str, b: &str, tarea: &str) -> Result<Comparacion, ErrorTrack> {
    comparar_en(&ruta_runs(), a, b, tarea)
}

/// Compara dos configuraciones de `tarea` en `runs.jsonl` de `ROOT_HOME`, solo las filas de los `prefijos` de commit.
pub fn comparar_con_commits(
    a: &str,
    b: &str,
    tarea: &str,
    prefijos: &[String],
) -> Result<Comparacion, ErrorTrack> {
    comparar_con_commits_en(&ruta_runs(), a, b, tarea, prefijos)
}

/// Compara dos configuraciones de `tarea` en el archivo indicado.
pub fn comparar_en(ruta: &Path, a: &str, b: &str, tarea: &str) -> Result<Comparacion, ErrorTrack> {
    comparar_con_commits_en(ruta, a, b, tarea, &[])
}

/// Compara dos configuraciones de `tarea` en el archivo indicado, solo las filas cuyo commit empieza
/// con alguno de `prefijos` (sin prefijos, todas). El filtro va antes del chequeo de rúbricas.
pub fn comparar_con_commits_en(
    ruta: &Path,
    a: &str,
    b: &str,
    tarea: &str,
    prefijos: &[String],
) -> Result<Comparacion, ErrorTrack> {
    comparar_por_lado_en(ruta, a, b, tarea, prefijos, prefijos)
}

/// Compara dos configuraciones de `tarea` en `runs.jsonl` de `ROOT_HOME`, cada lado con su lista de
/// prefijos de commit. Lista vacía: ese lado no filtra.
pub fn comparar_por_lado(
    a: &str,
    b: &str,
    tarea: &str,
    prefijos_a: &[String],
    prefijos_b: &[String],
) -> Result<Comparacion, ErrorTrack> {
    comparar_por_lado_en(&ruta_runs(), a, b, tarea, prefijos_a, prefijos_b)
}

/// Compara dos configuraciones de `tarea` en el archivo indicado. El lado `a` toma sus filas de `a`
/// que pasan `prefijos_a`; el `b`, las de `b` que pasan `prefijos_b`. Si `a == b`, cada lado toma
/// las filas de esa config con su propio filtro. El filtro va antes del chequeo de rúbricas.
pub fn comparar_por_lado_en(
    ruta: &Path,
    a: &str,
    b: &str,
    tarea: &str,
    prefijos_a: &[String],
    prefijos_b: &[String],
) -> Result<Comparacion, ErrorTrack> {
    let filtro = Filtro {
        tarea: Some(tarea.into()),
        config: None,
    };
    let todas = filas_de(ruta, &filtro)?;
    let del_lado = |config: &str, prefijos: &[String]| -> Vec<&Fila> {
        todas
            .iter()
            .filter(|f| f.config == config && admite_commit(f, prefijos))
            .collect()
    };
    let (filas_a, filas_b) = (del_lado(a, prefijos_a), del_lado(b, prefijos_b));
    // Dos configuraciones con filas y rúbricas distintas no se comparan (Tarea 8b).
    // Una config sin filas tiene n = 0 y no es error.
    if !filas_a.is_empty() && !filas_b.is_empty() {
        let rubricas_de = |filas: &[&Fila]| -> BTreeSet<String> {
            filas
                .iter()
                .flat_map(|f| f.veredicto.rubricas.iter().cloned())
                .collect()
        };
        let (ra, rb) = (rubricas_de(&filas_a), rubricas_de(&filas_b));
        if ra != rb {
            return Err(ErrorTrack::RubricasDistintas {
                a: ra.into_iter().collect(),
                b: rb.into_iter().collect(),
            });
        }
    }
    let sa = stat_de(a, &filas_a);
    let sb = stat_de(b, &filas_b);
    let orden = sa.wilson_inf.partial_cmp(&sb.wilson_inf);
    let mejor = match orden {
        Some(Ordering::Greater) => Some(sa.etiqueta.clone()),
        Some(Ordering::Less) => Some(sb.etiqueta.clone()),
        _ => None,
    };
    let lado_mejor = match orden {
        Some(Ordering::Greater) => Some("a".to_string()),
        Some(Ordering::Less) => Some("b".to_string()),
        _ => None,
    };
    Ok(Comparacion {
        tarea: tarea.into(),
        a: sa,
        b: sb,
        mejor,
        lado_mejor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tipos::{Conteo, Informe, Resumen, Rol, Veredicto};
    use tempfile::TempDir;

    fn fila(tarea: &str, config: &str, estado: Estado) -> Fila {
        Fila {
            tarea: tarea.into(),
            config: config.into(),
            veredicto: Veredicto {
                estado,
                ..Veredicto::default()
            },
            ..Fila::default()
        }
    }

    fn con_id(mut f: Fila, id: &str) -> Fila {
        f.id = id.into();
        f
    }

    fn invalida(mut f: Fila) -> Fila {
        f.resumen.invalida = true;
        f
    }

    fn con_usd(mut f: Fila, usd_api: f64) -> Fila {
        f.resumen = Resumen {
            usd_api,
            ..Resumen::default()
        };
        f
    }

    #[test]
    fn track_agregar_y_filas_ida_y_vuelta() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        let f = fila("memora", "haiku", Estado::Verde);
        agregar_en(&ruta, &f).expect("agrega");
        let leidas = filas_de(&ruta, &Filtro::default()).expect("lee");
        assert_eq!(leidas, vec![f]);
    }

    #[test]
    fn track_filas_lee_archivos_rotados_antes_que_el_vigente() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        // Umbral de 100 bytes: cada fila supera el umbral, así que cada escritura rota.
        let escribe = |id: &str| {
            let mut f = fila("memora", "haiku", Estado::Verde);
            f.id = id.into();
            let linea = serde_json::to_string(&f).expect("serializa");
            jsonl::agregar(&ruta, &linea, 100).expect("escribe");
        };
        escribe("f-1");
        escribe("f-2");
        escribe("f-3");
        assert!(dir.path().join("runs.jsonl.2").exists());
        let ids: Vec<String> = filas_de(&ruta, &Filtro::default())
            .expect("lee")
            .into_iter()
            .map(|f| f.id)
            .collect();
        assert_eq!(ids, vec!["f-1", "f-2", "f-3"]);
    }

    #[test]
    fn track_filas_de_no_pierde_filas_si_rota_mientras_lista() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        agregar_en(&ruta, &con_id(fila("memora", "haiku", Estado::Verde), "a")).expect("agrega");
        let (tx, rx) = std::sync::mpsc::channel();
        jsonl::con_lock_exclusivo(&ruta, |_| -> io::Result<()> {
            let ruta_hilo = ruta.clone();
            std::thread::spawn(move || {
                let ids: Result<Vec<String>, String> = filas_de(&ruta_hilo, &Filtro::default())
                    .map(|filas| filas.into_iter().map(|f| f.id).collect())
                    .map_err(|e| e.to_string());
                let _ = tx.send(ids);
            });
            // Un lector sin lock lista antes de esperar: ve solo `runs.jsonl`. Se le da tiempo a listar.
            std::thread::sleep(std::time::Duration::from_millis(200));
            // Rotación a mano, bajo el lock exclusivo: `runs.jsonl` pasa a `.1` y nace uno nuevo con "b".
            std::fs::rename(&ruta, dir.path().join("runs.jsonl.1"))?;
            let linea = serde_json::to_string(&con_id(fila("memora", "haiku", Estado::Verde), "b"))
                .expect("serializa");
            std::fs::write(&ruta, format!("{linea}\n"))?;
            Ok(())
        })
        .expect("lock exclusivo");
        let ids = rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("respuesta tras soltar el lock")
            .expect("lee");
        assert_eq!(ids, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn track_filas_de_archivo_inexistente_da_lista_vacia() {
        let dir = TempDir::new().expect("temp dir");
        let leidas =
            filas_de(&dir.path().join("no.jsonl"), &Filtro::default()).expect("no es error");
        assert!(leidas.is_empty());
    }

    #[test]
    fn track_filtro_por_tarea_y_por_config() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        agregar_en(&ruta, &fila("memora", "haiku", Estado::Verde)).expect("a");
        agregar_en(&ruta, &fila("brasa", "haiku", Estado::Rojo)).expect("b");
        agregar_en(&ruta, &fila("memora", "opus", Estado::Rojo)).expect("c");

        let por_tarea = Filtro {
            tarea: Some("memora".into()),
            ..Filtro::default()
        };
        assert_eq!(filas_de(&ruta, &por_tarea).expect("lee").len(), 2);

        let por_config = Filtro {
            config: Some("haiku".into()),
            ..Filtro::default()
        };
        assert_eq!(filas_de(&ruta, &por_config).expect("lee").len(), 2);

        let ambos = Filtro {
            tarea: Some("memora".into()),
            config: Some("haiku".into()),
        };
        let unica = filas_de(&ruta, &ambos).expect("lee");
        assert_eq!(unica.len(), 1);
        assert_eq!(unica[0].veredicto.estado, Estado::Verde);
    }

    #[test]
    fn track_linea_invalida_da_error_con_numero_de_linea() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        let valida = serde_json::to_string(&fila("memora", "haiku", Estado::Verde)).expect("json");
        // Línea 1 válida, línea 2 en blanco (se tolera), línea 3 inválida.
        std::fs::write(&ruta, format!("{valida}\n\nno es json\n")).expect("escribe");
        match filas_de(&ruta, &Filtro::default()) {
            Err(ErrorTrack::Linea { linea, .. }) => assert_eq!(linea, 3),
            otro => panic!("se esperaba error de línea 3, llegó {otro:?}"),
        }
    }

    #[test]
    fn track_estadisticas_agrupan_por_modelo_del_rol() {
        let con_modelo = |modelo: &str| {
            let mut f = con_usd(fila("memora", "haiku", Estado::Verde), 1.0);
            f.modelos.insert(Rol::Construye, modelo.into());
            f
        };
        let filas = vec![con_modelo("modelo-a"), con_modelo("modelo-b")];
        let stats = estadisticas_de(&filas, Rol::Construye);
        assert_eq!(stats.len(), 2);
        assert_eq!(stats[0].etiqueta, "modelo-a");
        assert_eq!(stats[1].etiqueta, "modelo-b");
    }

    #[test]
    fn track_estadisticas_sin_modelo_del_rol_usan_la_config() {
        let sin_modelos = con_usd(fila("memora", "haiku", Estado::Verde), 1.0);
        let stats = estadisticas_de(&[sin_modelos], Rol::Construye);
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].etiqueta, "haiku");
    }

    #[test]
    fn track_estadisticas_excluyen_invalidas_y_cuentan_verde() {
        let filas = vec![
            con_usd(fila("memora", "haiku", Estado::Verde), 1.0),
            con_usd(fila("memora", "haiku", Estado::Rojo), 0.0),
            invalida(con_usd(fila("memora", "haiku", Estado::Verde), 9.0)),
            con_usd(fila("memora", "opus", Estado::Verde), 2.0),
        ];
        let stats = estadisticas_de(&filas, Rol::Construye);
        assert_eq!(stats.len(), 2);
        assert_eq!(stats[0].etiqueta, "haiku");
        assert_eq!(stats[0].n, 2);
        assert_eq!(stats[0].exitos, 1);
        assert_eq!(stats[0].usd_medio, 0.5);
        assert!((stats[0].wilson_inf - stats::wilson_inferior(1, 2)).abs() < 1e-12);
        assert_eq!(stats[1].etiqueta, "opus");
        assert_eq!(stats[1].n, 1);
        assert_eq!(stats[1].usd_medio, 2.0);
    }

    #[test]
    fn track_comparar_elige_la_config_con_mayor_wilson() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        for _ in 0..5 {
            agregar_en(&ruta, &fila("memora", "fuerte", Estado::Verde)).expect("a");
        }
        agregar_en(&ruta, &fila("memora", "debil", Estado::Verde)).expect("b");
        for _ in 0..4 {
            agregar_en(&ruta, &fila("memora", "debil", Estado::Rojo)).expect("c");
        }
        agregar_en(&ruta, &fila("otra", "fuerte", Estado::Rojo)).expect("otra tarea");

        let cmp = comparar_en(&ruta, "fuerte", "debil", "memora").expect("compara");
        assert_eq!(cmp.a.n, 5);
        assert_eq!(cmp.b.exitos, 1);
        assert_eq!(cmp.mejor.as_deref(), Some("fuerte"));
    }

    #[test]
    fn track_comparar_empate_da_none() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        agregar_en(&ruta, &fila("memora", "p", Estado::Verde)).expect("p");
        agregar_en(&ruta, &fila("memora", "q", Estado::Verde)).expect("q");
        let cmp = comparar_en(&ruta, "p", "q", "memora").expect("compara");
        assert_eq!(cmp.mejor, None);
    }

    fn con_rubricas(mut f: Fila, rubricas: &[&str]) -> Fila {
        f.veredicto.rubricas = rubricas.iter().map(|r| (*r).to_string()).collect();
        f
    }

    #[test]
    fn rubrica_track_comparar_rechaza_hashes_distintos() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        let p = con_rubricas(fila("memora", "p", Estado::Verde), &["diseno@aaaa"]);
        let q = con_rubricas(fila("memora", "q", Estado::Verde), &["diseno@bbbb"]);
        agregar_en(&ruta, &p).expect("p");
        agregar_en(&ruta, &q).expect("q");
        match comparar_en(&ruta, "p", "q", "memora") {
            Err(ErrorTrack::RubricasDistintas { a, b }) => {
                assert_eq!(a, vec!["diseno@aaaa".to_string()]);
                assert_eq!(b, vec!["diseno@bbbb".to_string()]);
            }
            otro => panic!("se esperaba RubricasDistintas, llegó {otro:?}"),
        }
    }

    #[test]
    fn rubrica_track_comparar_rechaza_si_solo_una_config_tiene_rubricas() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        agregar_en(
            &ruta,
            &con_rubricas(fila("memora", "p", Estado::Verde), &["diseno@aaaa"]),
        )
        .expect("p");
        agregar_en(&ruta, &fila("memora", "q", Estado::Verde)).expect("q");
        assert!(matches!(
            comparar_en(&ruta, "p", "q", "memora"),
            Err(ErrorTrack::RubricasDistintas { .. })
        ));
    }

    #[test]
    fn rubrica_track_comparar_mismas_rubricas_compara() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        agregar_en(
            &ruta,
            &con_rubricas(fila("memora", "p", Estado::Verde), &["diseno@aaaa"]),
        )
        .expect("p");
        agregar_en(
            &ruta,
            &con_rubricas(fila("memora", "q", Estado::Rojo), &["diseno@aaaa"]),
        )
        .expect("q");
        let cmp = comparar_en(&ruta, "p", "q", "memora").expect("compara");
        assert_eq!(cmp.mejor.as_deref(), Some("p"));
    }

    #[test]
    fn rubrica_track_comparar_sin_rubricas_en_ninguna_compara() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        agregar_en(&ruta, &fila("memora", "p", Estado::Verde)).expect("p");
        agregar_en(&ruta, &fila("memora", "q", Estado::Verde)).expect("q");
        assert!(comparar_en(&ruta, "p", "q", "memora").is_ok());
    }

    #[test]
    fn rubrica_track_comparar_con_config_sin_filas_no_es_error() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        agregar_en(
            &ruta,
            &con_rubricas(fila("memora", "p", Estado::Verde), &["diseno@aaaa"]),
        )
        .expect("p");
        let cmp = comparar_en(&ruta, "p", "q", "memora").expect("no es error");
        assert_eq!(cmp.b.n, 0);
        assert_eq!(cmp.mejor.as_deref(), Some("p"));
    }

    #[test]
    fn track_comparar_config_sin_filas_da_n_cero() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        agregar_en(&ruta, &fila("memora", "p", Estado::Verde)).expect("p");
        let cmp = comparar_en(&ruta, "p", "nadie", "memora").expect("no es error");
        assert_eq!(cmp.b.n, 0);
        assert_eq!(cmp.b.wilson_inf, 0.0);
        assert_eq!(cmp.mejor.as_deref(), Some("p"));
    }

    /// Fila sin veredicto de infraestructura: `estado` `SinVeredicto` o informe con `SinDecision`.
    fn sin_veredicto(config: &str) -> Fila {
        fila("memora", config, Estado::SinVeredicto)
    }

    fn sin_decision(config: &str) -> Fila {
        let mut f = fila("memora", config, Estado::Verde);
        f.veredicto.informe = Some(Informe {
            avisos_previos: Vec::new(),
            decision: Decision::SinDecision,
            motivo: String::new(),
            requisitos: Vec::new(),
            bloqueantes: Vec::new(),
            riesgos: Vec::new(),
            proximos_pasos: Vec::new(),
            resumen: String::new(),
            confianza: Default::default(),
        });
        f
    }

    #[test]
    fn track_fila_sin_veredicto_no_baja_la_cota_wilson() {
        let base = vec![
            fila("memora", "haiku", Estado::Verde),
            fila("memora", "haiku", Estado::Rojo),
        ];
        let antes = estadisticas_de(&base, Rol::Construye);
        for extra in [sin_veredicto("haiku"), sin_decision("haiku")] {
            let mut con = base.clone();
            con.push(extra);
            let despues = estadisticas_de(&con, Rol::Construye);
            assert_eq!(despues[0].wilson_inf, antes[0].wilson_inf);
            assert_eq!(despues[0].n, 2);
            assert_eq!(despues[0].exitos, 1);
        }
    }

    const COMMIT_B: &str = "b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3";
    const COMMIT_A: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
    const COMMIT_C: &str = "c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2";

    fn con_commit(mut f: Fila, commit: &str) -> Fila {
        f.commit_binario = commit.into();
        f
    }

    fn prefijos(lista: &[&str]) -> Vec<String> {
        lista.iter().map(|p| (*p).to_string()).collect()
    }

    /// Tres filas con `COMMIT_B` y una con `COMMIT_A`, todas en la config `p`.
    fn siembra_commits(ruta: &Path) {
        for _ in 0..3 {
            agregar_en(
                ruta,
                &con_commit(fila("memora", "p", Estado::Verde), COMMIT_B),
            )
            .expect("b");
        }
        agregar_en(
            ruta,
            &con_commit(fila("memora", "p", Estado::Rojo), COMMIT_A),
        )
        .expect("a");
    }

    #[test]
    fn track_comparar_sin_flag_cuenta_todas_y_separa_por_commit() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        siembra_commits(&ruta);
        let cmp = comparar_con_commits_en(&ruta, "p", "q", "memora", &[]).expect("compara");
        assert_eq!(cmp.a.n, 4);
        assert_eq!(cmp.a.commits_binario.len(), 2);
        assert_eq!(cmp.a.commits_binario.get("b3b3b3b3"), Some(&3));
        assert_eq!(cmp.a.commits_binario.get("a1a1a1a1"), Some(&1));
    }

    #[test]
    fn track_comparar_con_prefijo_filtra_por_commit() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        siembra_commits(&ruta);
        let cmp = comparar_con_commits_en(&ruta, "p", "q", "memora", &prefijos(&["b3b3b3b3"]))
            .expect("compara");
        assert_eq!(cmp.a.n, 3);
        assert_eq!(cmp.a.exitos, 3);
        assert_eq!(cmp.a.commits_binario.len(), 1);
        assert_eq!(cmp.a.commits_binario.get("b3b3b3b3"), Some(&3));
    }

    #[test]
    fn track_comparar_dos_prefijos_repetidos_entran_los_dos_commits() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        siembra_commits(&ruta);
        agregar_en(
            &ruta,
            &con_commit(fila("memora", "p", Estado::Verde), COMMIT_C),
        )
        .expect("c");
        let cmp = comparar_con_commits_en(
            &ruta,
            "p",
            "q",
            "memora",
            &prefijos(&["b3b3b3b3", "a1a1a1a1"]),
        )
        .expect("compara");
        assert_eq!(cmp.a.n, 4);
        assert_eq!(cmp.a.commits_binario.get("b3b3b3b3"), Some(&3));
        assert_eq!(cmp.a.commits_binario.get("a1a1a1a1"), Some(&1));
        assert_eq!(cmp.a.commits_binario.get("c2c2c2c2"), None);
    }

    #[test]
    fn track_comparar_commit_vacio_no_entra_con_flag_y_cuenta_sin_commit_sin_flag() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        agregar_en(
            &ruta,
            &con_commit(fila("memora", "p", Estado::Verde), COMMIT_B),
        )
        .expect("b");
        agregar_en(&ruta, &fila("memora", "p", Estado::Verde)).expect("vacio");

        let con_flag = comparar_con_commits_en(&ruta, "p", "q", "memora", &prefijos(&["b3b3b3b3"]))
            .expect("compara");
        assert_eq!(con_flag.a.n, 1);
        assert_eq!(con_flag.a.commits_binario.get("sin-commit"), None);

        let sin_flag = comparar_con_commits_en(&ruta, "p", "q", "memora", &[]).expect("compara");
        assert_eq!(sin_flag.a.n, 2);
        assert_eq!(sin_flag.a.commits_binario.get("sin-commit"), Some(&1));
        assert_eq!(sin_flag.a.commits_binario.get("b3b3b3b3"), Some(&1));
    }

    #[test]
    fn track_comparar_commits_cuenta_filas_sin_veredicto_y_no_invalidadas() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        agregar_en(&ruta, &con_commit(sin_veredicto("p"), COMMIT_B)).expect("sin veredicto");
        agregar_en(
            &ruta,
            &con_commit(invalida(fila("memora", "p", Estado::Verde)), COMMIT_B),
        )
        .expect("invalidada");
        let cmp = comparar_con_commits_en(&ruta, "p", "q", "memora", &[]).expect("compara");
        assert_eq!(cmp.a.n, 0);
        assert_eq!(cmp.a.sin_veredicto, 1);
        assert_eq!(cmp.a.commits_binario.get("b3b3b3b3"), Some(&1));
    }

    #[test]
    fn track_comparar_filtro_de_commit_va_antes_del_chequeo_de_rubricas() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        agregar_en(
            &ruta,
            &con_commit(
                con_rubricas(fila("memora", "p", Estado::Verde), &["diseno@aaaa"]),
                COMMIT_B,
            ),
        )
        .expect("p bueno");
        agregar_en(
            &ruta,
            &con_commit(
                con_rubricas(fila("memora", "p", Estado::Rojo), &["diseno@bbbb"]),
                COMMIT_A,
            ),
        )
        .expect("p otra rubrica");
        agregar_en(
            &ruta,
            &con_commit(
                con_rubricas(fila("memora", "q", Estado::Verde), &["diseno@aaaa"]),
                COMMIT_B,
            ),
        )
        .expect("q");
        // Sin filtro las rúbricas de `p` son dos hashes: error.
        assert!(matches!(
            comparar_con_commits_en(&ruta, "p", "q", "memora", &[]),
            Err(ErrorTrack::RubricasDistintas { .. })
        ));
        // Con el prefijo de B, el commit A sale antes del chequeo y la comparación pasa.
        let cmp = comparar_con_commits_en(&ruta, "p", "q", "memora", &prefijos(&["b3b3b3b3"]))
            .expect("compara");
        assert_eq!(cmp.a.n, 1);
        assert_eq!(cmp.b.n, 1);
    }

    #[test]
    fn track_validar_prefijos_exige_siete_hex_minusculas() {
        assert!(validar_prefijos(&[]).is_ok());
        assert!(validar_prefijos(&prefijos(&["b3b3b3b"])).is_ok());
        assert!(validar_prefijos(&prefijos(&["b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3"])).is_ok());
        assert!(validar_prefijos(&prefijos(&["b3b3b3"])).is_err());
        assert!(validar_prefijos(&prefijos(&[""])).is_err());
        assert!(validar_prefijos(&prefijos(&["B3B3B3B3"])).is_err());
        assert!(validar_prefijos(&prefijos(&["b3b3b3g"])).is_err());
        assert!(validar_prefijos(&prefijos(&["b3b3b3b3", "a1a1"])).is_err());
    }

    fn con_conteos(mut f: Fila, contrato: (u32, u32), oculto: (u32, u32)) -> Fila {
        f.veredicto.contrato = Conteo {
            pasa: contrato.0,
            total: contrato.1,
        };
        f.veredicto.oculto = Conteo {
            pasa: oculto.0,
            total: oculto.1,
        };
        f
    }

    #[test]
    fn brecha_es_contrato_menos_oculto() {
        let f = con_conteos(Fila::default(), (5, 5), (3, 4));
        let b = brecha(&f).expect("hay brecha");
        assert!((b - 0.25).abs() < 1e-12, "brecha {b}");
    }

    #[test]
    fn brecha_negativa_es_valida() {
        let f = con_conteos(Fila::default(), (4, 5), (5, 5));
        let b = brecha(&f).expect("hay brecha");
        assert!((b - (-0.2)).abs() < 1e-12, "brecha {b}");
    }

    #[test]
    fn brecha_none_si_contrato_total_es_cero() {
        let f = con_conteos(Fila::default(), (0, 0), (3, 4));
        assert_eq!(brecha(&f), None);
    }

    #[test]
    fn brecha_none_si_oculto_total_es_cero() {
        let f = con_conteos(Fila::default(), (5, 5), (0, 0));
        assert_eq!(brecha(&f), None);
    }

    #[test]
    fn brecha_no_mira_invalida_ni_estado() {
        let f = invalida(con_conteos(
            fila("memora", "haiku", Estado::Rojo),
            (5, 5),
            (3, 4),
        ));
        let b = brecha(&f).expect("hay brecha");
        assert!((b - 0.25).abs() < 1e-12, "brecha {b}");
    }

    #[test]
    fn filas_con_brecha_agrega_la_clave_junto_a_las_de_la_fila() {
        let f = con_conteos(
            con_id(fila("memora", "haiku", Estado::Verde), "f-1"),
            (5, 5),
            (3, 4),
        );
        let valores = filas_con_brecha(std::slice::from_ref(&f));
        assert_eq!(valores.len(), 1);
        let obj = valores[0].as_object().expect("objeto");
        let claves_de_fila: Vec<String> = serde_json::to_value(&f)
            .expect("serializa")
            .as_object()
            .expect("objeto")
            .keys()
            .cloned()
            .collect();
        for clave in &claves_de_fila {
            assert!(obj.contains_key(clave), "falta la clave {clave}");
        }
        assert!(obj.contains_key("brecha"));
        assert_eq!(obj.len(), claves_de_fila.len() + 1);
        assert_eq!(obj["id"], "f-1");
        assert_eq!(obj["tarea"], "memora");
        let b = obj["brecha"].as_f64().expect("número");
        assert!((b - 0.25).abs() < 1e-12, "brecha {b}");
    }

    #[test]
    fn filas_con_brecha_ida_y_vuelta_se_lee_como_fila() {
        let f = con_conteos(
            con_id(fila("memora", "haiku", Estado::Verde), "f-2"),
            (4, 5),
            (5, 5),
        );
        // Con `brecha` y sin ella, el elemento se lee como la `Fila` original.
        let con_clave = filas_con_brecha(std::slice::from_ref(&f)).remove(0);
        let leida: Fila = serde_json::from_value(con_clave.clone()).expect("se lee con brecha");
        assert_eq!(leida, f);

        let mut sin_clave = con_clave;
        assert!(
            sin_clave
                .as_object_mut()
                .expect("objeto")
                .remove("brecha")
                .is_some()
        );
        let leida: Fila = serde_json::from_value(sin_clave).expect("se lee sin brecha");
        assert_eq!(leida, f);
    }

    #[test]
    fn filas_con_brecha_oculto_total_cero_da_null() {
        let f = con_conteos(fila("memora", "haiku", Estado::Verde), (5, 5), (0, 0));
        let valores = filas_con_brecha(&[f]);
        let obj = valores[0].as_object().expect("objeto");
        assert!(obj.contains_key("brecha"));
        assert!(obj["brecha"].is_null());
    }

    /// Fila verde de `config` con brecha `1 - oculto/5` (contrato 5/5).
    fn con_brecha_quinta(config: &str, oculto_pasa: u32) -> Fila {
        con_conteos(
            fila("memora", config, Estado::Verde),
            (5, 5),
            (oculto_pasa, 5),
        )
    }

    fn cerca(a: Option<f64>, esperado: f64) -> bool {
        a.is_some_and(|v| (v - esperado).abs() < 1e-12)
    }

    #[test]
    fn mediana_brecha_cantidad_impar_es_la_central() {
        // Brechas 0, 0.2, 0.6 (oculto 5/5, 4/5, 2/5).
        let filas = vec![
            con_brecha_quinta("p", 5),
            con_brecha_quinta("p", 4),
            con_brecha_quinta("p", 2),
        ];
        let stats = estadisticas_de(&filas, Rol::Construye);
        assert!(
            cerca(stats[0].brecha_mediana, 0.2),
            "{:?}",
            stats[0].brecha_mediana
        );
        assert_eq!(stats[0].n_brecha, 3);
    }

    #[test]
    fn mediana_brecha_cantidad_par_promedia_las_centrales() {
        // Brechas 0, 0.2, 0.4, 0.6 (oculto 5/5, 4/5, 3/5, 2/5). Mediana = (0.2 + 0.4) / 2.
        let filas = vec![
            con_brecha_quinta("p", 2),
            con_brecha_quinta("p", 5),
            con_brecha_quinta("p", 3),
            con_brecha_quinta("p", 4),
        ];
        let stats = estadisticas_de(&filas, Rol::Construye);
        assert!(
            cerca(stats[0].brecha_mediana, 0.3),
            "{:?}",
            stats[0].brecha_mediana
        );
        assert_eq!(stats[0].n_brecha, 4);
    }

    #[test]
    fn mediana_brecha_ignora_invalidas_y_sin_veredicto() {
        // Brecha 0.9 (contrato 10/10, oculto 1/10) en una fila invalidada y en una sin veredicto.
        let base = vec![
            con_brecha_quinta("p", 5),
            con_brecha_quinta("p", 4),
            con_brecha_quinta("p", 2),
        ];
        let antes = estadisticas_de(&base, Rol::Construye);
        let alto = |f: Fila| con_conteos(f, (10, 10), (1, 10));
        let mut con = base.clone();
        con.push(invalida(alto(fila("memora", "p", Estado::Verde))));
        con.push(alto(sin_veredicto("p")));
        let despues = estadisticas_de(&con, Rol::Construye);
        assert_eq!(despues[0].brecha_mediana, antes[0].brecha_mediana);
        assert_eq!(despues[0].n_brecha, 3);
        assert_eq!(despues[0].n, 3);
        assert_eq!(despues[0].sin_veredicto, 1);
    }

    #[test]
    fn mediana_brecha_oculto_total_cero_cuenta_en_n_no_en_n_brecha() {
        let filas = vec![
            con_brecha_quinta("p", 4),
            con_conteos(fila("memora", "p", Estado::Verde), (5, 5), (0, 0)),
        ];
        let stats = estadisticas_de(&filas, Rol::Construye);
        assert_eq!(stats[0].n, 2);
        assert_eq!(stats[0].n_brecha, 1);
        assert!(cerca(stats[0].brecha_mediana, 0.2));
    }

    #[test]
    fn mediana_brecha_config_sin_filas_da_none_y_cero() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        agregar_en(&ruta, &con_brecha_quinta("p", 4)).expect("p");
        let cmp = comparar_en(&ruta, "p", "nadie", "memora").expect("no es error");
        assert_eq!(cmp.b.n, 0);
        assert_eq!(cmp.b.brecha_mediana, None);
        assert_eq!(cmp.b.n_brecha, 0);
        assert!(cerca(cmp.a.brecha_mediana, 0.2));
    }

    #[test]
    fn mediana_brecha_con_prefijo_ignora_otro_commit() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        // Del commit B: brechas 0, 0.2, 0.6. Del commit A: una brecha 0.9 que no debe entrar.
        for oculto in [5, 4, 2] {
            agregar_en(&ruta, &con_commit(con_brecha_quinta("p", oculto), COMMIT_B)).expect("b");
        }
        agregar_en(
            &ruta,
            &con_commit(
                con_conteos(fila("memora", "p", Estado::Verde), (10, 10), (1, 10)),
                COMMIT_A,
            ),
        )
        .expect("a");
        let cmp = comparar_con_commits_en(&ruta, "p", "q", "memora", &prefijos(&["b3b3b3b3"]))
            .expect("compara");
        assert!(
            cerca(cmp.a.brecha_mediana, 0.2),
            "{:?}",
            cmp.a.brecha_mediana
        );
        assert_eq!(cmp.a.n_brecha, 3);
        assert_eq!(cmp.a.n, 3);
    }

    /// Commit sintético de 40 caracteres hexadecimales, todos `caracter`.
    fn hex40(caracter: char) -> String {
        caracter.to_string().repeat(40)
    }

    #[test]
    fn track_comparar_por_lado_filtra_cada_lado_aunque_la_config_sea_la_misma() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        for _ in 0..3 {
            agregar_en(
                &ruta,
                &con_commit(fila("memora", "p", Estado::Verde), &hex40('a')),
            )
            .expect("x");
        }
        for _ in 0..2 {
            agregar_en(
                &ruta,
                &con_commit(fila("memora", "p", Estado::Verde), &hex40('b')),
            )
            .expect("y");
        }
        let cmp = comparar_por_lado_en(
            &ruta,
            "p",
            "p",
            "memora",
            &prefijos(&["aaaaaaa"]),
            &prefijos(&["bbbbbbb"]),
        )
        .expect("compara");
        assert_eq!(cmp.a.n, 3);
        assert_eq!(cmp.b.n, 2);
    }

    #[test]
    fn track_comparar_por_lado_lista_vacia_no_filtra_ese_lado() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        for _ in 0..3 {
            agregar_en(
                &ruta,
                &con_commit(fila("memora", "p", Estado::Verde), &hex40('a')),
            )
            .expect("x");
        }
        for _ in 0..2 {
            agregar_en(
                &ruta,
                &con_commit(fila("memora", "p", Estado::Verde), &hex40('b')),
            )
            .expect("y");
        }
        let cmp = comparar_por_lado_en(&ruta, "p", "p", "memora", &prefijos(&["aaaaaaa"]), &[])
            .expect("compara");
        assert_eq!(cmp.a.n, 3);
        assert_eq!(cmp.b.n, 5);
    }

    #[test]
    fn track_comparar_por_lado_rubricas_se_chequean_tras_el_filtro() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        for _ in 0..2 {
            agregar_en(
                &ruta,
                &con_commit(
                    con_rubricas(fila("memora", "p", Estado::Verde), &["diseno@aaaa"]),
                    &hex40('a'),
                ),
            )
            .expect("p a");
        }
        // Esta fila tiene otra rúbrica: solo entra si su lado no filtra por su commit.
        agregar_en(
            &ruta,
            &con_commit(
                con_rubricas(fila("memora", "p", Estado::Verde), &["diseno@bbbb"]),
                &hex40('b'),
            ),
        )
        .expect("p b");
        agregar_en(
            &ruta,
            &con_commit(
                con_rubricas(fila("memora", "q", Estado::Verde), &["diseno@aaaa"]),
                &hex40('a'),
            ),
        )
        .expect("q");
        let solo_a = prefijos(&["aaaaaaa"]);
        let cmp = comparar_por_lado_en(&ruta, "p", "q", "memora", &solo_a, &solo_a)
            .expect("la fila con otra rúbrica sale por el filtro");
        assert_eq!((cmp.a.n, cmp.b.n), (2, 1));
        assert!(matches!(
            comparar_por_lado_en(&ruta, "p", "q", "memora", &[], &solo_a),
            Err(ErrorTrack::RubricasDistintas { .. })
        ));
        assert!(matches!(
            comparar_por_lado_en(&ruta, "p", "q", "memora", &prefijos(&["bbbbbbb"]), &solo_a),
            Err(ErrorTrack::RubricasDistintas { .. })
        ));
    }

    #[test]
    fn track_comparar_lado_mejor_indica_el_lado_con_mayor_cota() {
        let dir = TempDir::new().expect("temp dir");
        let ruta = dir.path().join("runs.jsonl");
        for _ in 0..3 {
            agregar_en(&ruta, &fila("memora", "p", Estado::Verde)).expect("p");
            agregar_en(&ruta, &fila("memora", "q", Estado::Rojo)).expect("q");
        }
        let cmp = comparar_en(&ruta, "p", "q", "memora").expect("compara");
        assert_eq!(cmp.lado_mejor.as_deref(), Some("a"));
        assert_eq!(cmp.mejor.as_deref(), Some("p"));
        let cmp = comparar_en(&ruta, "q", "p", "memora").expect("compara");
        assert_eq!(cmp.lado_mejor.as_deref(), Some("b"));
        let cmp = comparar_en(&ruta, "p", "p", "memora").expect("compara");
        assert_eq!(cmp.lado_mejor, None);
    }

    #[test]
    fn track_validar_prefijos_de_nombra_el_flag_y_exige_siete() {
        let error = validar_prefijos_de("--commit-binario-b", &prefijos(&["b3b3b3"]))
            .expect_err("6 caracteres no alcanzan");
        assert!(error.contains("--commit-binario-b"), "{error}");
        assert!(validar_prefijos_de("--commit-binario-a", &prefijos(&["b3b3b3b"])).is_ok());
    }
}
