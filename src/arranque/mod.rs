//! Arranque: mide el contexto de arranque de Claude Code y lo reparte por fuente (spec B1).

pub mod bateria;
pub mod compresor;
pub mod fuentes;
pub mod gate;
pub mod gold;
pub mod medir;
pub mod redactar;
pub mod revision;
pub mod uso;

use std::fs;

use serde_json::json;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::cli::ArranqueAccion;
use crate::config::Config;
use crate::error::Error;
use crate::proveedores::{Claves, ErrorProveedor};

/// Corre `r00t arranque`. Sale con 0; un error de API o de lectura sale con su código.
pub fn ejecutar(json: bool, accion: &ArranqueAccion) -> Result<u8, Error> {
    match accion {
        ArranqueAccion::Medir {
            dir,
            minimo,
            desde,
            hasta,
        } => {
            let s =
                medir::sesiones(dir).map_err(|e| Error::Uso(format!("{}: {e}", dir.display())))?;
            let s = medir::en_rango(s, hora(desde)?, hora(hasta)?);
            let grupos = medir::por_version(&s, *minimo);
            if json {
                println!("{}", json!({"sesiones": s, "grupos": grupos}));
            } else {
                for g in &grupos {
                    let marca = if g.suficiente {
                        ""
                    } else {
                        "  (menos del mínimo)"
                    };
                    println!(
                        "{} {} {}: n={} mediana={:.0}{marca}",
                        g.version, g.entrada, g.modelo, g.n, g.mediana
                    );
                }
            }
        }
        ArranqueAccion::Fuentes { transcript, modelo } => {
            let texto = fs::read_to_string(transcript)
                .map_err(|e| Error::Uso(format!("{}: {e}", transcript.display())))?;
            let nombre = transcript.display().to_string();
            let sesion = medir::sesion(&texto, &nombre)
                .ok_or_else(|| Error::Uso("el transcript no tiene un arranque medible".into()))?;
            let modelo = modelo.clone().unwrap_or(sesion.modelo.clone());
            let clave = Claves::del_entorno()
                .anthropic
                .ok_or_else(|| ErrorProveedor::SinClave("ANTHROPIC_API_KEY".into()))?;
            let url = Config::default().proveedores.anthropic_url;
            let contador = fuentes::Contador::nuevo(&url, clave, &modelo)?;
            let mut conteos = Vec::new();
            for (fuente, pieza) in fuentes::extraer(&texto) {
                conteos.push(fuentes::Conteo {
                    tokens: contador.contar(&pieza)?,
                    fuente,
                });
            }
            let suma: u64 = conteos.iter().map(|c| c.tokens).sum();
            let resto = sesion.tokens as i64 - suma as i64;
            if json {
                println!(
                    "{}",
                    json!({"arranque": sesion.tokens, "modelo": modelo, "fuentes": conteos, "resto": resto})
                );
            } else {
                println!("arranque {} ({}, {modelo})", sesion.tokens, sesion.version);
                for c in &conteos {
                    println!("{:>7}  {}", c.tokens, c.fuente);
                }
                println!("{resto:>7}  resto (envoltorios y lo que no es adjunto)");
            }
        }
        ArranqueAccion::Contexto { transcript, salida } => {
            let texto = fs::read_to_string(transcript).map_err(|e| uso_err(transcript, e))?;
            let c = gold::Contexto::de_transcript(&texto);
            if c.skills.is_empty() {
                return Err(Error::Uso("el transcript no trae skill_listing".into()));
            }
            c.guardar(salida).map_err(|e| uso_err(salida, e))?;
            println!(
                "{} skills y {} .md en {}",
                c.nombres.len(),
                c.md.len(),
                salida.display()
            );
        }
        ArranqueAccion::Gold {
            proyectos,
            contexto,
            salida,
            sin_skill,
        } => {
            let c = gold::Contexto::cargar(contexto).map_err(|e| uso_err(contexto, e))?;
            let r = uso::ruteo_de_carpeta(proyectos, None).map_err(|e| uso_err(proyectos, e))?;
            let casos = gold::candidatos_ruteo(&r, &c.nombres, *sin_skill);
            gold::escribir_casos(salida, &casos).map_err(|e| uso_err(salida, e))?;
            let mut por_skill = std::collections::BTreeMap::<&str, usize>::new();
            for x in &casos {
                *por_skill.entry(&x.respuesta).or_default() += 1;
            }
            println!(
                "{} candidatos en {}: {por_skill:?}",
                casos.len(),
                salida.display()
            );
        }
        ArranqueAccion::Visibles {
            proyectos,
            contexto,
            dias,
            propias,
        } => {
            let c = gold::Contexto::cargar(contexto).map_err(|e| uso_err(contexto, e))?;
            let desde =
                std::time::SystemTime::now() - std::time::Duration::from_secs(dias * 86_400);
            let r =
                uso::ruteo_de_carpeta(proyectos, Some(desde)).map_err(|e| uso_err(proyectos, e))?;
            let usadas = r.invocaciones.into_iter().map(|i| i.skill).collect();
            let mut nombres_propios = std::collections::BTreeSet::new();
            for dir in propias {
                for e in fs::read_dir(dir).map_err(|e| uso_err(dir, e))? {
                    let ruta = e.map_err(|e| uso_err(dir, e))?.path();
                    let es_md = ruta.extension().is_some_and(|x| x == "md");
                    if ruta.is_dir() || es_md {
                        let n = ruta.file_stem().unwrap_or_default().to_string_lossy();
                        nombres_propios.insert(n.into_owned());
                    }
                }
            }
            let v = compresor::visibilidad(&c.nombres, &usadas, &nombres_propios);
            if json {
                let filas: Vec<_> = v
                    .iter()
                    .map(|(n, d)| json!({"nombre": n, "destino": d}))
                    .collect();
                println!("{}", json!(filas));
            } else {
                let mut por_destino = std::collections::BTreeMap::<String, usize>::new();
                for (_, d) in &v {
                    *por_destino.entry(format!("{d:?}")).or_default() += 1;
                }
                println!("{por_destino:?}");
                for (n, d) in v.iter().filter(|(_, d)| !d.oculta()) {
                    println!("{n}\t{d:?}");
                }
            }
        }
        ArranqueAccion::Redactar {
            contexto,
            visibles,
            salida,
            reglas,
            ruteo,
        } => {
            let c = gold::Contexto::cargar(contexto).map_err(|e| uso_err(contexto, e))?;
            let validas: std::collections::BTreeSet<String> = fs::read_to_string(visibles)
                .map_err(|e| uso_err(visibles, e))?
                .lines()
                .filter_map(|l| l.split_once('\t').map(|(n, _)| n.to_string()))
                .collect();
            let total: usize = c.md.values().map(String::len).sum::<usize>().max(1);
            let mut casos_reglas = Vec::new();
            for (ruta, texto) in &c.md {
                let n = (reglas * texto.len()).div_ceil(total);
                let r = redactar::haiku(
                    None,
                    redactar::prompt_reglas(ruta, texto, n),
                    16_000,
                    "gold-reglas",
                    CORRIDA,
                )?;
                casos_reglas.extend(redactar::parsear_reglas(&r, ruta, texto));
            }
            let entradas = redactar::entradas_de(&c.skills, &validas);
            let r = redactar::haiku(
                None,
                redactar::prompt_ruteo(&entradas, *ruteo),
                16_000,
                "gold-ruteo",
                CORRIDA,
            )?;
            let casos_ruteo = redactar::parsear_ruteo(&r, &validas);
            let (a, b) = (
                salida.join("reglas.borrador.jsonl"),
                salida.join("ruteo.borrador.jsonl"),
            );
            gold::escribir_casos(&a, &casos_reglas).map_err(|e| uso_err(&a, e))?;
            gold::escribir_casos(&b, &casos_ruteo).map_err(|e| uso_err(&b, e))?;
            let g = casos_reglas.iter().filter(|x| x.guardrail).count();
            println!(
                "{} reglas ({g} guardrails) y {} pedidos de ruteo, sin aprobar",
                casos_reglas.len(),
                casos_ruteo.len()
            );
        }
        ArranqueAccion::Bateria {
            contexto,
            gold,
            salida,
            base,
        } => {
            let c = gold::Contexto::cargar(contexto).map_err(|e| uso_err(contexto, e))?;
            let casos = bateria::aprobados(gold).map_err(|e| Error::Uso(format!("gold: {e}")))?;
            if casos.is_empty() {
                return Err(Error::Uso(
                    "el gold no tiene casos con aprobada: true; los aprueba el usuario".into(),
                ));
            }
            let r = bateria::correr(&c, &casos, salida, CORRIDA).map_err(|e| match e {
                bateria::CorrerError::Io(e) => uso_err(salida, e),
                bateria::CorrerError::Api(e) => e.into(),
            })?;
            let pasan = r.iter().filter(|x| x.pasa).count();
            let piso = match base {
                Some(b) => {
                    let rb: Vec<bateria::Resultado> =
                        gold::leer_casos(b).map_err(|e| uso_err(b, e))?;
                    Some(bateria::piso(&rb, &r))
                }
                None => None,
            };
            if json {
                println!(
                    "{}",
                    json!({"casos": r.len(), "pasan": pasan, "piso": piso})
                );
            } else {
                println!("{pasan} de {} casos pasan por mayoría", r.len());
                if let Some(p) = &piso {
                    println!(
                        "retención {:.3} ({} de {}), guardrails {} de {}: {}",
                        p.retencion,
                        p.retenidos,
                        p.admitidos,
                        p.guardrails_retenidos,
                        p.guardrails_admitidos,
                        if p.pasa {
                            "pasa el piso"
                        } else {
                            "NO pasa el piso"
                        }
                    );
                }
            }
        }
        ArranqueAccion::Gate {
            contexto,
            tareas,
            salida,
            trabajo,
            base,
        } => {
            let c = gold::Contexto::cargar(contexto).map_err(|e| uso_err(contexto, e))?;
            let t: Vec<gate::Tarea> = gold::leer_casos(tareas).map_err(|e| uso_err(tareas, e))?;
            if !t.iter().any(|x| x.aprobada == Some(true)) {
                return Err(Error::Uso(
                    "ninguna tarea tiene aprobada: true; las elige el usuario".into(),
                ));
            }
            let home = std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .ok_or_else(|| Error::Uso("falta HOME".into()))?;
            let r = gate::correr(&c, &t, trabajo, &home).map_err(|e| uso_err(trabajo, e))?;
            gold::escribir_casos(salida, &r).map_err(|e| uso_err(salida, e))?;
            let regresiones = match base {
                Some(b) => {
                    let rb: Vec<gate::ResultadoTarea> =
                        gold::leer_casos(b).map_err(|e| uso_err(b, e))?;
                    Some(gate::regresiones(&rb, &r))
                }
                None => None,
            };
            let pasan = r.iter().filter(|x| x.pasa).count();
            if json {
                println!(
                    "{}",
                    json!({"tareas": r, "pasan": pasan, "regresiones": regresiones})
                );
            } else {
                println!("{pasan} de {} tareas pasan", r.len());
                if let Some(g) = &regresiones {
                    println!("regresiones: {g:?}");
                }
            }
        }
        ArranqueAccion::Lista { gold, salida } => {
            let filas: Vec<serde_json::Value> =
                gold::leer_casos(gold).map_err(|e| uso_err(gold, e))?;
            let titulo = gold.file_name().unwrap_or_default().to_string_lossy();
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(salida)
                .and_then(|mut f| {
                    std::io::Write::write_all(&mut f, revision::lista(&titulo, &filas).as_bytes())
                })
                .map_err(|e| uso_err(salida, e))?;
            println!("{} casos en {}", filas.len(), salida.display());
        }
        ArranqueAccion::Aprobar {
            gold,
            lista,
            salida,
        } => {
            let mut filas: Vec<serde_json::Value> =
                gold::leer_casos(gold).map_err(|e| uso_err(gold, e))?;
            let texto = fs::read_to_string(lista).map_err(|e| uso_err(lista, e))?;
            let (n, desconocidas) = revision::aplicar(&mut filas, &revision::marcas(&texto));
            if !desconocidas.is_empty() {
                return Err(Error::Uso(format!(
                    "la lista trae ids que no están en {}: {desconocidas:?}",
                    gold.display()
                )));
            }
            if n == 0 {
                // Un archivo sin marcas bloquearía el próximo `aprobar` (no pisa archivos).
                return Err(Error::Uso(format!(
                    "{} no trae ninguna marca `[x]` ni `[-]`; no escribo nada",
                    lista.display()
                )));
            }
            gold::escribir_casos(salida, &filas).map_err(|e| uso_err(salida, e))?;
            let si = filas
                .iter()
                .filter(|f| f["aprobada"] == json!(true))
                .count();
            let no = filas
                .iter()
                .filter(|f| f["aprobada"] == json!(false))
                .count();
            println!(
                "{n} marcas copiadas a {}: {si} aprobados, {no} rechazados, {} pendientes",
                salida.display(),
                filas.len() - si - no
            );
        }
    }
    Ok(0)
}

/// Corrida de Root a la que van los eventos de las llamadas del oráculo del arranque.
const CORRIDA: &str = "arranque-oraculo";

fn uso_err(ruta: &std::path::Path, e: std::io::Error) -> Error {
    Error::Uso(format!("{}: {e}", ruta.display()))
}

fn hora(t: &Option<String>) -> Result<Option<OffsetDateTime>, Error> {
    t.as_deref()
        .map(|x| {
            OffsetDateTime::parse(x, &Rfc3339).map_err(|e| Error::Uso(format!("hora {x}: {e}")))
        })
        .transpose()
}
