//! `tools/revisor-cupo.sh <dir>`: el camino por cupo del revisor. Cada `pedidos/<clave>.json` sin
//! `respuestas/<clave>.txt` se manda a `claude -p`, de a uno, en orden alfabético. Un `claude` falso va
//! primero en el PATH del guion: anota sus argumentos, su `pwd` y su stdin. Ningún test llama a un
//! `claude` real. Los temporales van en `tempfile`, que usa el TMPDIR de test-seguro.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[path = "comun/ejecutable.rs"]
mod ejecutable;
use ejecutable::escribir_ejecutable;

use serde_json::json;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tools/revisor-cupo.sh");

/// Cuerpo del `claude` falso que contesta bien: el JSON que imprime `claude --output-format json`.
const RESPUESTA_OK: &str = r#"printf '%s\n' '{"result":"RESP","is_error":false}'"#;

/// Carpetas de un test: `cupo/` es el `<dir>` del guion, `bin/` tiene el `claude` falso y `falso/`
/// guarda su registro (`n` cuenta las llamadas y `llamadas/<n>/` tiene lo que anotó cada una).
struct Escenario {
    _raiz: tempfile::TempDir,
    cupo: PathBuf,
    bin: PathBuf,
    falso: PathBuf,
}

/// Lo que anotó una llamada del `claude` falso.
struct Llamada {
    args: Vec<String>,
    pwd: String,
    stdin: String,
}

fn escenario() -> Escenario {
    let raiz = tempfile::tempdir().expect("raíz temporal");
    let e = Escenario {
        cupo: raiz.path().join("cupo"),
        bin: raiz.path().join("bin"),
        falso: raiz.path().join("falso"),
        _raiz: raiz,
    };
    for carpeta in [&e.cupo, &e.bin, &e.falso] {
        fs::create_dir_all(carpeta).expect("crea carpeta");
    }
    e
}

/// Un `claude` falso: anota la llamada en `falso/llamadas/<n>/` (`args` separados por NUL, `pwd` y
/// `stdin`) y después corre `cuerpo`. Es `#!/bin/sh` para que la sonda de `escribir_ejecutable` lo corte.
fn claude_falso(e: &Escenario, cuerpo: &str) {
    let texto = format!(
        "#!/bin/sh\n\
         r='{r}'\n\
         n=$(cat \"$r/n\" 2>/dev/null || echo 0)\n\
         n=$((n + 1))\n\
         echo \"$n\" > \"$r/n\"\n\
         d=\"$r/llamadas/$n\"\n\
         mkdir -p \"$d\"\n\
         for a in \"$@\"; do printf '%s\\0' \"$a\"; done > \"$d/args\"\n\
         pwd > \"$d/pwd\"\n\
         cat > \"$d/stdin\"\n\
         {cuerpo}\n",
        r = e.falso.display(),
    );
    escribir_ejecutable(&e.bin.join("claude"), &texto);
}

fn cuantas_llamadas(e: &Escenario) -> usize {
    fs::read_to_string(e.falso.join("n"))
        .ok()
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(0)
}

/// Las llamadas del `claude` falso, en orden.
fn llamadas(e: &Escenario) -> Vec<Llamada> {
    (1..=cuantas_llamadas(e))
        .map(|i| {
            let d = e.falso.join("llamadas").join(i.to_string());
            let crudo = fs::read_to_string(d.join("args")).expect("args de la llamada");
            // Cada argumento termina en NUL: el último pedazo del split es siempre vacío.
            let mut args: Vec<String> = crudo.split('\0').map(str::to_string).collect();
            args.pop();
            Llamada {
                args,
                pwd: fs::read_to_string(d.join("pwd"))
                    .expect("pwd")
                    .trim_end_matches('\n')
                    .to_string(),
                stdin: fs::read_to_string(d.join("stdin")).expect("stdin"),
            }
        })
        .collect()
}

/// Escribe `pedidos/<clave>.json` con el formato que escribe Root.
fn pedido(e: &Escenario, clave: &str, sistema: &str, usuario: &str, modelo: &str) {
    let carpeta = e.cupo.join("pedidos");
    fs::create_dir_all(&carpeta).expect("pedidos");
    let texto = json!({
        "clave": clave,
        "sistema": sistema,
        "usuario": usuario,
        "modelo": modelo,
        "max_tokens": 1024,
    })
    .to_string();
    fs::write(carpeta.join(format!("{clave}.json")), texto).expect("pedido");
}

/// Escribe `respuestas/<clave>.txt`, como si ya estuviera contestado.
fn respuesta(e: &Escenario, clave: &str, texto: &str) {
    let carpeta = e.cupo.join("respuestas");
    fs::create_dir_all(&carpeta).expect("respuestas");
    fs::write(carpeta.join(format!("{clave}.txt")), texto).expect("respuesta");
}

/// Corre el guion sobre `cupo/`, con el `claude` falso primero en el PATH.
fn correr(e: &Escenario) -> Output {
    let path = format!(
        "{}:{}",
        e.bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    Command::new(SCRIPT)
        .arg(&e.cupo)
        .env("PATH", path)
        .output()
        .expect("lanza el guion")
}

fn texto_de(salida: &Output) -> String {
    format!(
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&salida.stdout),
        String::from_utf8_lossy(&salida.stderr)
    )
}

/// Valor que sigue al flag `flag` en los argumentos. Falla si el flag no está o no tiene valor.
fn valor_de<'a>(args: &'a [String], flag: &str) -> &'a str {
    let i = args
        .iter()
        .position(|x| x == flag)
        .unwrap_or_else(|| panic!("falta {flag} en {args:?}"));
    args.get(i + 1)
        .unwrap_or_else(|| panic!("{flag} sin valor en {args:?}"))
        .as_str()
}

#[test]
fn revisor_cupo_sh_con_claude_exitoso_escribe_las_respuestas_en_orden() {
    let e = escenario();
    claude_falso(&e, RESPUESTA_OK);
    pedido(&e, "bbb", "sistema", "usuario de b", "haiku");
    pedido(&e, "aaa", "sistema", "usuario de a", "haiku");

    let salida = correr(&e);

    assert_eq!(salida.status.code(), Some(0), "{}", texto_de(&salida));
    for clave in ["aaa", "bbb"] {
        let texto = fs::read_to_string(e.cupo.join("respuestas").join(format!("{clave}.txt")))
            .expect("respuesta escrita");
        assert_eq!(texto, "RESP", "respuesta de {clave}");
    }
    let fallos = fs::read_to_string(e.cupo.join("fallos.txt")).expect("fallos.txt existe");
    assert_eq!(fallos, "", "sin fallos, fallos.txt vacío");
    // Alfabético: primero la clave `aaa`, después `bbb`.
    let ls = llamadas(&e);
    assert_eq!(ls.len(), 2, "una llamada por pedido");
    assert_eq!(ls[0].stdin, "usuario de a");
    assert_eq!(ls[1].stdin, "usuario de b");
}

#[test]
fn revisor_cupo_sh_claude_que_falla_siempre_anota_el_fallo_y_sale_con_1() {
    let e = escenario();
    claude_falso(&e, "exit 1");
    pedido(&e, "0a1b", "sistema", "usuario", "haiku");

    let salida = correr(&e);

    assert_eq!(salida.status.code(), Some(1), "{}", texto_de(&salida));
    let fallos = fs::read_to_string(e.cupo.join("fallos.txt")).expect("fallos.txt existe");
    assert!(
        fallos.contains("0a1b"),
        "fallos.txt nombra la clave: {fallos:?}"
    );
    assert!(
        !e.cupo.join("respuestas/0a1b.txt").exists(),
        "sin respuesta no hay archivo de respuesta"
    );
    assert_eq!(cuantas_llamadas(&e), 3, "tres intentos en total");
}

#[test]
fn revisor_cupo_sh_pasa_los_argumentos_el_usuario_y_el_pwd_al_claude() {
    let e = escenario();
    claude_falso(&e, RESPUESTA_OK);
    let sistema = "Sos un \"revisor\".\nDevolvé solo JSON: {\"hallazgos\": []}\nFin";
    let usuario = "Revisá esto:\n  línea con 'comillas' y \"dobles\"\n";
    pedido(&e, "k1", sistema, usuario, "haiku-test");

    let salida = correr(&e);

    assert_eq!(salida.status.code(), Some(0), "{}", texto_de(&salida));
    let ls = llamadas(&e);
    assert_eq!(ls.len(), 1, "una llamada");
    let llamada = &ls[0];
    let args = &llamada.args;
    assert!(args.iter().any(|x| x == "-p"), "usa -p: {args:?}");
    assert_eq!(valor_de(args, "--tools"), "", "--tools con argumento vacío");
    assert_eq!(valor_de(args, "--system-prompt"), sistema);
    assert_eq!(valor_de(args, "--model"), "haiku-test");
    assert_eq!(valor_de(args, "--output-format"), "json");
    assert_eq!(valor_de(args, "--max-turns"), "1");
    assert!(
        args.iter().any(|x| x == "--strict-mcp-config"),
        "--strict-mcp-config: {args:?}"
    );
    assert_eq!(
        llamada.stdin, usuario,
        "stdin exacto: el usuario del pedido"
    );
    assert!(
        llamada.pwd.ends_with("/vacio"),
        "el claude corre en vacio: {}",
        llamada.pwd
    );
    assert!(e.cupo.join("vacio").is_dir(), "vacio se crea si no existe");
}

#[test]
fn revisor_cupo_sh_no_vuelve_a_llamar_un_pedido_que_ya_tiene_respuesta() {
    let e = escenario();
    claude_falso(&e, RESPUESTA_OK);
    pedido(&e, "ya", "sistema", "usuario", "haiku");
    respuesta(&e, "ya", "YA");

    let salida = correr(&e);

    assert_eq!(salida.status.code(), Some(0), "{}", texto_de(&salida));
    assert_eq!(cuantas_llamadas(&e), 0, "con respuesta no se llama");
    assert_eq!(
        fs::read_to_string(e.cupo.join("respuestas/ya.txt")).expect("respuesta"),
        "YA",
        "la respuesta existente no se toca"
    );
}

#[test]
fn revisor_cupo_sh_falla_dos_veces_y_anda_a_la_tercera() {
    let e = escenario();
    // El contador `n` lo lleva el falso: las dos primeras llamadas fallan.
    claude_falso(
        &e,
        &format!("if [ \"$n\" -lt 3 ]; then exit 1; fi\n{RESPUESTA_OK}"),
    );
    pedido(&e, "tres", "sistema", "usuario", "haiku");

    let salida = correr(&e);

    assert_eq!(salida.status.code(), Some(0), "{}", texto_de(&salida));
    assert_eq!(
        fs::read_to_string(e.cupo.join("respuestas/tres.txt")).expect("respuesta"),
        "RESP"
    );
    assert_eq!(cuantas_llamadas(&e), 3, "llamó tres veces");
}

#[test]
fn revisor_cupo_sh_sin_argumento_sale_con_2() {
    let salida = Command::new(SCRIPT).output().expect("lanza el guion");

    assert_eq!(salida.status.code(), Some(2), "{}", texto_de(&salida));
    assert!(!salida.stderr.is_empty(), "el uso va a stderr");
}

#[test]
fn revisor_cupo_sh_carpeta_inexistente_sale_con_2() {
    let raiz = tempfile::tempdir().expect("raíz temporal");

    let salida = Command::new(SCRIPT)
        .arg(Path::new(raiz.path()).join("no-existe"))
        .output()
        .expect("lanza el guion");

    assert_eq!(salida.status.code(), Some(2), "{}", texto_de(&salida));
    assert!(!salida.stderr.is_empty(), "el error va a stderr");
}
