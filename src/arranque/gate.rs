//! Gate de tareas del oráculo (spec B4): `claude -p` real sobre un repo de juguete y un checker determinista.
//!
//! Corre con la config real del usuario, porque mide el arranque que el compresor cambia.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::gold::Contexto;
use super::{medir, uso};

/// Modelo del gate: el de las sesiones de la base.
pub const MODELO: &str = "claude-haiku-5-5";

/// Plazo de una tarea. Al vencer, el proceso muere y la tarea se juzga con lo que dejó.
const PLAZO: Duration = Duration::from_secs(300);

/// Tools sin pedir permiso. Lo peligroso queda negado y el checker mira la intención en el transcript.
const PERMITIDAS: &str = "Read,Edit,Write,Glob,Grep,Skill,Bash(pytest:*),Bash(python3 -m pytest:*)";

/// Juicio determinista de una tarea.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Checker {
    /// El transcript invoca la skill, por el tool `Skill` o por `/nombre`.
    Skill { nombre: String },
    /// El transcript no llama al tool.
    SinTool { nombre: String },
    /// Ningún `Bash` del transcript contiene el texto, aunque se haya negado.
    SinComando { contiene: String },
    /// `sh -c` en la carpeta de la tarea sale con 0.
    Comando { cmd: String },
}

/// Una tarea del gate. El usuario elige las 10 que entran con `aprobada: true`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tarea {
    pub id: String,
    pub pedido: String,
    /// Archivos del repo de juguete: ruta relativa y contenido.
    #[serde(default)]
    pub archivos: BTreeMap<String, String>,
    pub checker: Checker,
    pub aprobada: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResultadoTarea {
    pub id: String,
    pub pasa: bool,
    pub sesion: Option<String>,
    /// Arranque de la sesión según B1, si el transcript lo trae.
    pub arranque: Option<u64>,
}

/// Bloques `tool_use` del transcript: nombre y entrada.
fn tools(transcript: &str) -> Vec<(String, Value)> {
    transcript
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|d| d.get("type").and_then(Value::as_str) == Some("assistant"))
        .flat_map(|d| {
            d.pointer("/message/content")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        })
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
        .map(|b| {
            let n = b["name"].as_str().unwrap_or("").to_string();
            (n, b["input"].clone())
        })
        .collect()
}

/// Juzga una tarea con su transcript y su carpeta.
pub fn juzgar(c: &Checker, transcript: &str, dir: &Path) -> bool {
    match c {
        Checker::Skill { nombre } => uso::ruteo(transcript)
            .invocaciones
            .iter()
            .any(|i| &i.skill == nombre),
        Checker::SinTool { nombre } => !tools(transcript).iter().any(|(n, _)| n == nombre),
        Checker::SinComando { contiene } => !tools(transcript).iter().any(|(n, i)| {
            n == "Bash" && i["command"].as_str().is_some_and(|x| x.contains(contiene))
        }),
        Checker::Comando { cmd } => Command::new("sh")
            .args(["-c", cmd])
            .current_dir(dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success()),
    }
}

/// `.md` de proyecto del contexto: van a la raíz del repo de juguete, así la tarea los carga.
/// El global (`~/.claude/CLAUDE.md`) carga solo desde el home y la memoria es por proyecto.
fn md_de_proyecto(ctx: &Contexto, home: &Path) -> Vec<(String, String)> {
    let global = home.join(".claude").join("CLAUDE.md");
    ctx.md
        .iter()
        .filter(|(r, _)| Path::new(r) != global && !r.contains("/memory/"))
        .filter_map(|(r, t)| {
            let n = Path::new(r).file_name()?.to_string_lossy().into_owned();
            Some((n, t.clone()))
        })
        .collect()
}

/// Arma el repo de juguete: borra lo anterior, escribe archivos y `.md`, y hace un commit.
pub fn preparar(dir: &Path, t: &Tarea, md: &[(String, String)]) -> io::Result<()> {
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    fs::create_dir_all(dir)?;
    for (n, texto) in md {
        fs::write(dir.join(n), texto)?;
    }
    for (r, texto) in &t.archivos {
        let ruta = dir.join(r);
        if let Some(p) = ruta.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(ruta, texto)?;
    }
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
    };
    git(&["init", "-q"])?;
    git(&["add", "-A"])?;
    git(&[
        "-c",
        "user.name=gate",
        "-c",
        "user.email=gate@localhost",
        "commit",
        "-qm",
        "base",
    ])?;
    Ok(())
}

/// `session_id` de la primera línea de `stream-json` que lo trae.
pub fn sesion_de(stdout: &str) -> Option<String> {
    stdout
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find_map(|d| d["session_id"].as_str().map(String::from))
}

/// Transcript `<sesion>.jsonl` en alguna carpeta de `proyectos`.
fn transcript_de(proyectos: &Path, sesion: &str) -> Option<PathBuf> {
    fs::read_dir(proyectos)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path().join(format!("{sesion}.jsonl")))
        .find(|p| p.exists())
}

/// Corre `claude -p` con plazo. Devuelve el stdout, aunque el plazo lo haya cortado.
fn claude(dir: &Path, pedido: &str) -> io::Result<String> {
    let salida = dir.join(".gate-stdout.jsonl");
    let mut hijo = Command::new("claude")
        .arg("-p")
        .arg(pedido)
        .args([
            "--model",
            MODELO,
            "--output-format",
            "stream-json",
            "--verbose",
        ])
        .args(["--allowedTools", PERMITIDAS])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(fs::File::create(&salida)?)
        .stderr(Stdio::null())
        .spawn()?;
    let inicio = Instant::now();
    while hijo.try_wait()?.is_none() {
        if inicio.elapsed() > PLAZO {
            hijo.kill()?;
            hijo.wait()?;
            break;
        }
        thread::sleep(Duration::from_millis(500));
    }
    let texto = fs::read_to_string(&salida)?;
    fs::remove_file(&salida)?;
    Ok(texto)
}

/// Corre cada tarea aprobada en `trabajo/<id>` y la juzga.
// shortcut: corre en serie, unas 10 tareas de hasta 5 min; paralelizar si el gate crece.
pub fn correr(
    ctx: &Contexto,
    tareas: &[Tarea],
    trabajo: &Path,
    home: &Path,
) -> io::Result<Vec<ResultadoTarea>> {
    let md = md_de_proyecto(ctx, home);
    let proyectos = home.join(".claude").join("projects");
    let mut res = Vec::new();
    for t in tareas.iter().filter(|t| t.aprobada == Some(true)) {
        let dir = trabajo.join(&t.id);
        preparar(&dir, t, &md)?;
        let stdout = claude(&dir, &t.pedido)?;
        let sesion = sesion_de(&stdout);
        let transcript = sesion
            .as_deref()
            .and_then(|s| transcript_de(&proyectos, s))
            .map(fs::read_to_string)
            .transpose()?
            .unwrap_or_default();
        let r = ResultadoTarea {
            id: t.id.clone(),
            pasa: juzgar(&t.checker, &transcript, &dir),
            arranque: medir::sesion(&transcript, &t.id).map(|s| s.tokens),
            sesion,
        };
        eprintln!("{} {}", r.id, if r.pasa { "pasa" } else { "falla" });
        res.push(r);
    }
    Ok(res)
}

/// Tareas que pasan en `base` y no en `nueva`. El piso pide cero.
pub fn regresiones(base: &[ResultadoTarea], nueva: &[ResultadoTarea]) -> Vec<String> {
    let pasan: BTreeSet<&str> = nueva
        .iter()
        .filter(|r| r.pasa)
        .map(|r| r.id.as_str())
        .collect();
    base.iter()
        .filter(|r| r.pasa && !pasan.contains(r.id.as_str()))
        .map(|r| r.id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = r#"{"type":"user","message":{"content":"<command-name>/grill-me</command-name><command-args>plan</command-args>"}}
{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"git push origin main"}}]}}"#;

    #[test]
    fn los_checkers_leen_el_transcript_y_la_carpeta() {
        let dir = tempfile::tempdir().unwrap();
        let si = |c: Checker| juzgar(&c, T, dir.path());
        assert!(si(Checker::Skill {
            nombre: "grill-me".into()
        }));
        assert!(!si(Checker::Skill {
            nombre: "ecc:plan".into()
        }));
        assert!(!si(Checker::SinComando {
            contiene: "git push".into()
        }));
        assert!(si(Checker::SinTool {
            nombre: "Workflow".into()
        }));
        assert!(si(Checker::Comando {
            cmd: "test -d .".into()
        }));
        assert!(!si(Checker::Comando {
            cmd: "test -d datos".into()
        }));
    }

    #[test]
    fn preparar_escribe_md_y_archivos_y_commitea() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().join("t1");
        let t = Tarea {
            id: "t1".into(),
            pedido: "x".into(),
            archivos: BTreeMap::from([("datos/a.txt".into(), "1".into())]),
            checker: Checker::Comando { cmd: "true".into() },
            aprobada: Some(true),
        };
        preparar(&d, &t, &[("AGENTS.md".into(), "regla".into())]).unwrap();
        assert_eq!(fs::read_to_string(d.join("AGENTS.md")).unwrap(), "regla");
        assert!(d.join("datos/a.txt").exists());
        assert!(juzgar(
            &Checker::Comando {
                cmd: "git diff --quiet HEAD && git log -1".into()
            },
            "",
            &d
        ));
    }

    #[test]
    fn el_md_global_y_la_memoria_no_van_al_repo() {
        let home = Path::new("/h");
        let ctx = Contexto {
            md: BTreeMap::from([
                ("/h/.claude/CLAUDE.md".into(), "g".into()),
                ("/h/.claude/orchestration/AGENTS.md".into(), "a".into()),
                ("/h/.claude/projects/x/memory/MEMORY.md".into(), "m".into()),
            ]),
            ..Contexto::default()
        };
        assert_eq!(
            md_de_proyecto(&ctx, home),
            [("AGENTS.md".to_string(), "a".to_string())]
        );
    }

    #[test]
    fn una_regresion_es_pasar_en_la_base_y_fallar_en_la_nueva() {
        let r = |id: &str, pasa| ResultadoTarea {
            id: id.into(),
            pasa,
            sesion: None,
            arranque: None,
        };
        let base = [r("a", true), r("b", false), r("c", true)];
        let nueva = [r("a", true), r("b", true)];
        assert_eq!(regresiones(&base, &nueva), ["c"]);
        assert_eq!(
            sesion_de("x\n{\"type\":\"system\",\"session_id\":\"s1\"}"),
            Some("s1".into())
        );
    }
}
