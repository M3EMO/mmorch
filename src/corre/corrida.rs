//! Corrida completa de `r00t corre` (Tarea 16, parte 2): GOAL, ruteo previo de todos los roles, armado,
//! lanzamiento por rol, sesiones, lecturas del oráculo, evaluación y la fila de `runs.jsonl`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::iterator::{Handle, Signals};

use crate::borrado;
use crate::config::Config;
use crate::corre::args::{args_claude, con_resume, env_del_builder};
use crate::corre::config::ConfigCorrida;
use crate::corre::contenedor::{TIMEOUT_BUILDER, credencial_de, estado_de};
use crate::corre::costo_cortado::{
    costo_de_uso, evento_de_corte, evento_sesion_de_corte, precio_de_rol, turnos_de_transcript,
    uso_de_transcript,
};
use crate::corre::ejecutor;
use crate::corre::git_seguro;
use crate::corre::redacta::{redactar, token_de_copia};
use crate::corre::{
    ARCHIVO_COMMIT_INICIAL, Corrida, EjecutorBuilder, EjecutorBwrapBuilder, ErrorCorre,
    Lanzamiento, barrido, dir_corridas, guardar_transcript, infra, preparar_corrida,
    reabrir_corrida,
};
use crate::goal::verificar_goal;
use crate::observe::claude::registrar_sesion_claude;
use crate::observe::transcript::{HuellasOraculo, registrar_lecturas_en_orden};
use crate::observe::{self, ErrorObserve};
use crate::oracle::contenedor::{Backend, VARIABLE_CONTENEDOR_MODO, backend_de};
use crate::oracle::descarga::{self, Corte};
use crate::oracle::guarda_config;
use crate::oracle::tarea::{Tarea, cargar_en};
use crate::oracle::{ErrorOraculo, OpcionesOraculo, comando_git, corte_del_veredicto};
use crate::route::comando::{etiqueta_via, rutear_en};
use crate::route::politica::nombre_rol;
use crate::tipos::{
    Decision, Eleccion, Evento, Fila, Fuente, MedidaEficiencia, Rol, TipoEvento, Veredicto, Via,
    VueltaEficiencia, VueltaInstalacion,
};
use crate::track;

/// Tokens que `r00t corre` pasa a `route` por cada rol: 0, como `r00t route` sin `--tokens`.
const TOKENS_RUTEO: u32 = 0;
/// Motivo del evento `PlanAprobado` que escribe `r00t corre`. La aprobación es automática.
const MOTIVO_PLAN: &str = "aprobación automática de r00t corre";
/// Fases de los `Gate` de una corrida.
const FASE_ROL: &str = "rol";
const FASE_LANZAMIENTO: &str = "lanzamiento";
const FASE_SESION: &str = "sesion";
const FASE_EVALUACION: &str = "evaluacion";
const FASE_TRANSCRIPT: &str = "transcript";
/// Fase del `Gate` que queda cuando el oráculo no deja líneas distintivas para buscar huellas.
const FASE_HUELLA: &str = "huella";
/// Motivo de ese `Gate`. Rutas y nombres siguen valiendo; solo faltan las líneas.
const MOTIVO_HUELLA_VACIA: &str = "huella sin líneas distintivas";
/// Motivo del `Gate` de aviso: sin token legible en la copia, el transcript se guarda sin redactar.
const MOTIVO_SIN_TOKEN: &str =
    "sin accessToken legible en la copia: el transcript se guardó sin redactar";
/// Fase del `Gate` que queda cuando el login no alcanza para un rol que va después del primero.
const FASE_VIGENCIA: &str = "vigencia";
/// Mensaje de commit del estado final del repo de la corrida.
const MENSAJE_ESTADO_FINAL: &str = "r00t corre: estado final";
/// Margen que se resta a la vida del login antes de fijar el plazo de un rol.
const MARGEN_LOGIN: Duration = Duration::from_secs(5 * 60);
/// Vida mínima que debe tener el login para arrancar un rol.
const VIGENCIA_MINIMA: Duration = Duration::from_secs(20 * 60);
/// Lanzamientos máximos de un rol cuando sus vueltas se cortan por plazo.
const MAX_VUELTAS: u32 = 4;
/// Prefijo del prompt de cada vuelta que sigue a un corte por plazo.
const PROMPT_CONTINUACION: &str = "La vuelta anterior se cortó por tiempo. Revisá `git status` y `git log`. Terminá o descartá lo que quedó sin commit. Seguí esta instrucción:";
/// Instrucción de la vuelta de eficiencia. Va antes de las medidas que empeoraron, una por línea.
const PROMPT_EFICIENCIA: &str = "La evaluación midió que tu cambio empeora la eficiencia. Bajá estas medidas sin cambiar el comportamiento y hacé commit. No cambies `[profile]` ni las claves de build de Cargo.toml, `.cargo/`, `rust-toolchain` ni `.claude/`: si cambian, Root descarta la vuelta y deja la primera evaluación. Medidas:";
/// Fase del `Gate` que anota por qué la vuelta de eficiencia no cambió la fila.
const FASE_EFICIENCIA: &str = "eficiencia";
/// Vueltas del builder cuando el producto no instala: una para el arreglo y otra para un arreglo a medias.
const MAX_VUELTAS_INSTALACION: u32 = 2;
/// Instrucción de la vuelta de instalación. Va antes de los hallazgos de la descarga, uno por línea.
const PROMPT_INSTALACION: &str =
    "El producto no instala. Arreglá lo siguiente y dejá el repo listo. Root vuelve a evaluar.";
/// Fase del `Gate` que anota por qué la vuelta de instalación no cambió la fila.
const FASE_INSTALACION: &str = "instalacion";

/// Instrucción de la vuelta de instalación: la constante, una línea por hallazgo de la descarga y el prompt del rol.
/// No trae nada más del oráculo: ni ids, ni citas, ni evidencia.
fn prompt_de_instalacion(hallazgos: &[String], prompt_rol: &str) -> String {
    let mut lineas = vec![PROMPT_INSTALACION.to_string()];
    lineas.extend(hallazgos.iter().map(|detalle| format!("- {detalle}")));
    lineas.push(prompt_rol.to_string());
    lineas.join("\n")
}

/// Lo que `correr` necesita del mundo. Producción arma las de la CLI; los tests dan las suyas.
pub struct DepsCorre<'a> {
    /// `ROOT_HOME`: `root.toml`, `configs/`, `oraculos/`, `eventos.jsonl`, `runs.jsonl` y transcripts.
    pub home: &'a Path,
    /// `$HOME`: la carpeta de corridas va bajo `<home_usuario>/.cache/root/corridas/`.
    pub home_usuario: &'a Path,
    /// Repo de Root: su `GOAL.md` y su `GOAL.hash` autorizan la corrida.
    pub repo_root: &'a Path,
    /// Lanza el builder de cada rol. Es el único punto por donde sale `claude`.
    pub ejecutor: &'a dyn EjecutorBuilder,
    /// Evalúa el repo que dejó el builder con la tarea.
    pub evaluar: &'a dyn Fn(&Path, &Tarea, &OpcionesOraculo) -> Result<Veredicto, ErrorOraculo>,
    /// Entorno del proceso. Solo `PATH` y `LANG` llegan al builder, y eso lo decide `env_del_builder`.
    /// `ROOT_CONTENEDOR_MODO` de este slice elige el ejecutor (ver `elegir_ejecutor`).
    pub entorno: &'a [(String, String)],
}

/// Aviso que lleva el veredicto cuando el builder corrió en bwrap.
const AVISO_BWRAP: &str = "builder en bwrap";

/// Ejecutor que corre el builder de una corrida: el que pasó el llamador, o el de bwrap.
enum EjecutorElegido<'a> {
    /// El ejecutor de `DepsCorre.ejecutor`, tal cual.
    Dado(&'a dyn EjecutorBuilder),
    /// `EjecutorBwrapBuilder`, armado con las variables de `DepsCorre.entorno`.
    Bwrap(Box<EjecutorBwrapBuilder>),
}

impl EjecutorElegido<'_> {
    /// El ejecutor como trait object, para `DepsCorre.ejecutor`.
    fn como_dyn(&self) -> &dyn EjecutorBuilder {
        match self {
            EjecutorElegido::Dado(ejecutor) => *ejecutor,
            EjecutorElegido::Bwrap(bwrap) => bwrap.as_ref(),
        }
    }

    fn es_bwrap(&self) -> bool {
        matches!(self, EjecutorElegido::Bwrap(_))
    }

    /// Aviso de `EjecutorBwrapBuilder::aviso_proc` si el builder usa el procfs del runtime. `None` en el resto.
    fn aviso_proc(&self) -> Option<&'static str> {
        match self {
            EjecutorElegido::Bwrap(b) => b.aviso_proc(),
            EjecutorElegido::Dado(_) => None,
        }
    }
}

/// Elige el ejecutor de la corrida. Lee `ROOT_CONTENEDOR_MODO` de `deps.entorno`, no del proceso.
/// Solo el valor exacto `bwrap` elige `EjecutorBwrapBuilder`. Otro valor, o no tenerla, usa
/// `deps.ejecutor` tal cual. Con bwrap, faltar `ROOT_RED_BUILDER` o `ROOT_USUARIO_BUILDER` es error.
fn elegir_ejecutor<'a>(deps: &DepsCorre<'a>) -> Result<EjecutorElegido<'a>, ErrorCorre> {
    let valor = deps
        .entorno
        .iter()
        .find(|(clave, _)| clave == VARIABLE_CONTENEDOR_MODO)
        .map(|(_, valor)| valor.as_str());
    match backend_de(valor) {
        Backend::Podman => Ok(EjecutorElegido::Dado(deps.ejecutor)),
        Backend::Bwrap => {
            let bwrap = EjecutorBwrapBuilder::desde_entorno(
                deps.entorno,
                credencial_de(deps.home_usuario),
                deps.home.to_path_buf(),
                deps.home_usuario.to_path_buf(),
            )?;
            Ok(EjecutorElegido::Bwrap(Box::new(bwrap)))
        }
    }
}

/// Agrega `AVISO_BWRAP` al veredicto si el builder corrió en bwrap, y `aviso_proc` si viene `Some`.
/// Cada aviso se agrega una sola vez: si ya está en `veredicto.avisos`, no se repite.
fn anotar_ejecutor(veredicto: &mut Veredicto, es_bwrap: bool, aviso_proc: Option<&str>) {
    if es_bwrap && !veredicto.avisos.iter().any(|a| a == AVISO_BWRAP) {
        veredicto.avisos.push(AVISO_BWRAP.to_string());
    }
    if let Some(a) = aviso_proc.filter(|a| !veredicto.avisos.iter().any(|x| x == a)) {
        veredicto.avisos.push(a.to_string());
    }
}

/// Instrucción de la vuelta de eficiencia: la constante, una línea por medida y el prompt del rol.
/// Un número que no tiene valor se escribe como "sin valor".
fn prompt_de_eficiencia(regresiones: &[MedidaEficiencia], prompt_rol: &str) -> String {
    let mut lineas = vec![PROMPT_EFICIENCIA.to_string()];
    for medida in regresiones {
        let razon = medida
            .razon
            .map_or("sin valor".to_string(), |r| format!("{r:.2}"));
        let referencia = medida
            .referencia
            .map_or("sin valor".to_string(), |r| r.to_string());
        let repo = medida
            .repo
            .map_or("sin valor".to_string(), |r| r.to_string());
        lineas.push(format!(
            "- {}: {razon} veces la referencia (referencia {referencia}, repo {repo})",
            medida.medida
        ));
    }
    lineas.push(prompt_rol.to_string());
    lineas.join("\n")
}

/// Una vuelta que terminó bien: su número de lanzamiento, su código de salida y su línea `result`.
struct Lanzado {
    n: u32,
    rol: Rol,
    codigo: i32,
    linea: String,
}

/// Cómo termina un rol: con su código de salida, con sus vueltas cortadas agotadas, o porque el cupo
/// ya no alcanza antes de una vuelta.
enum Fin {
    Codigo(i32),
    VueltasAgotadas,
    SinCupo,
}

/// Lo que no cambia entre lanzamientos de una corrida. Lo leen `lanzar_rol` y la vuelta de eficiencia.
struct Lanza<'a, 'b> {
    deps: &'a DepsCorre<'b>,
    tarea: &'a str,
    tarea_cargada: &'a Tarea,
    config_cargada: &'a ConfigCorrida,
    ruta_eventos: &'a Path,
    corrida: &'a Corrida,
    id: &'a str,
    huellas: &'a HuellasOraculo,
}

/// Lo que cambia entre lanzamientos: lo lanzado, los transcripts y los contadores de la corrida.
struct Avance {
    lanzados: Vec<Lanzado>,
    /// Transcript de cada lanzamiento, buenos y cortados, también los de corridas anteriores.
    transcripts: Vec<(Rol, PathBuf)>,
    lanzamientos: u32,
    /// Verdadero desde el primer lanzamiento de esta invocación. Antes de cada uno se espera la vigencia.
    ya_lanzo: bool,
    /// Modelo del último lanzamiento de cada rol. Lo toma la fila: el ruteo de cada vuelta puede cambiarlo.
    modelos_lanzados: BTreeMap<Rol, String>,
}

/// Lo que deja la vuelta de eficiencia. `veredicto` va a la fila: la segunda evaluación, o la primera
/// si la vuelta no salió bien. `corrio` vale si hubo algún lanzamiento. `motivo` dice por qué se
/// quedó con la primera. La fila guarda `corrio` y `motivo` en `VueltaEficiencia`.
struct ResultadoVuelta {
    veredicto: Veredicto,
    corrio: bool,
    motivo: Option<String>,
}

/// Corre la tarea con la configuración y devuelve la fila que se agregó a `runs.jsonl`.
///
/// Cada rol registra su sesión al terminar, antes de lanzar el siguiente.
/// Así su costo queda aunque un rol posterior aborte.
///
/// El login debe durar al menos `VIGENCIA_MINIMA` para arrancar. Cada lanzamiento corre con un plazo
/// que sale de la vida del login en ese momento (ver `plazo_de_lanzamiento`).
///
/// Un corte por plazo no aborta: el mismo rol vuelve a lanzarse, hasta `MAX_VUELTAS` lanzamientos.
/// Cada vuelta retoma la sesión de la anterior con `--resume`, si la hay, y pide continuar.
/// Si la última vuelta también se corta, el rol se agota y no corren más roles.
/// La corrida igual llega a las lecturas del oráculo, a la evaluación y a la fila.
///
/// Antes de cada lanzamiento, rol y vuelta, el rol vuelve a rutear. Si ya no va por cupo, no se lanza:
/// la corrida para ahí con un `Gate` de "cupo agotado antes del rol X, vuelta N", y sigue como un corte.
/// Un código distinto de 0 de un rol corta la corrida: los roles siguientes no corren,
/// pero la evaluación sí, y el informe dice lo que falta.
/// Un fallo al lanzar que no es un corte aborta sin evaluar: sin builder no hay nada que evaluar,
/// y la evaluación puede gastar API.
/// Un rol sin `result` exitoso también aborta sin evaluar ni escribir fila: deja un `Gate` con el motivo.
/// Cada vuelta cortada guarda su transcript parcial, registra su costo estimado
/// y registra su sesión sin costo, con su duración y sus turnos (ver `registrar_corte`).
/// Desde el segundo lanzamiento, la vigencia del login se espera antes de cada lanzamiento
/// (ver `esperar_vigencia_del_rol`).
/// Si la primera evaluación es un corte de instalación, hay hasta dos vueltas del builder con el arreglo
/// (ver `vueltas_de_instalacion`).
/// Si la primera evaluación marca regresión de eficiencia, hay una vuelta de eficiencia más
/// (ver `correr_vuelta_eficiencia`). Su evaluación es la que cuenta.
///
/// Modo bwrap: si `ROOT_CONTENEDOR_MODO` vale exactamente `bwrap` en `deps.entorno`, el builder corre con
/// `EjecutorBwrapBuilder` y no con `deps.ejecutor` (ver `elegir_ejecutor`). Hace falta `ROOT_RED_BUILDER` y
/// `ROOT_USUARIO_BUILDER`; si faltan, la corrida sale con error antes de crear nada. El veredicto de la fila
/// lleva el aviso "builder en bwrap" (ver `anotar_ejecutor`). En bwrap, con `ROOT_PROC_BUILDER` fijada, lleva además
/// "builder con /proc del runtime en solo lectura" (ver `aviso_proc`). Con otro valor, o sin la variable, no cambia nada.
pub fn correr(deps: &DepsCorre, tarea: &str, config: &str) -> Result<Fila, ErrorCorre> {
    correr_interno(deps, tarea, config, None)
}

/// Retoma la corrida `id`, cortada antes de terminar, y devuelve su fila.
///
/// `id` debe ser de esta tarea y esta config, y su carpeta debe existir con `repo/`. Si no, es error de
/// uso y no se lanza nada. No se arma un repo nuevo: sigue el de la corrida cortada.
///
/// Los roles que terminaron con `result` exitoso no se lanzan otra vez. Su sesión se registra si falta.
/// El primer rol sin `result` exitoso retoma: si tiene transcripts parciales, la primera vuelta nueva
/// lleva `--resume` con la última sesión que traigan, y pide continuar. Tiene sus `MAX_VUELTAS` vueltas.
/// Los roles que siguen se lanzan como en una corrida nueva.
/// El GOAL, la config, el ruteo, la vigencia, las lecturas, la evaluación y la fila son como en `correr`.
pub fn correr_reanudando(
    deps: &DepsCorre,
    tarea: &str,
    config: &str,
    id: &str,
) -> Result<Fila, ErrorCorre> {
    correr_interno(deps, tarea, config, Some(id))
}

/// Cuerpo común de `correr` y `correr_reanudando`. Con `reanuda`, abre la carpeta de esa corrida en vez de
/// armar una nueva, y retoma lo que ya tiene guardado.
fn correr_interno(
    deps: &DepsCorre,
    tarea: &str,
    config: &str,
    reanuda: Option<&str>,
) -> Result<Fila, ErrorCorre> {
    // a) GOAL: sin autorización no arranca y no se crea nada.
    verificar_goal(deps.repo_root)?;

    // Ejecutor de los builders: bwrap si el entorno lo pide, si no el que vino en `deps`. Antes de lanzar o crear nada.
    let elegido = elegir_ejecutor(deps)?;
    let deps_local = DepsCorre {
        home: deps.home,
        home_usuario: deps.home_usuario,
        repo_root: deps.repo_root,
        ejecutor: elegido.como_dyn(),
        evaluar: deps.evaluar,
        entorno: deps.entorno,
    };
    let deps = &deps_local;

    // b) Tarea, config y huellas del oráculo. Las huellas van antes de lanzar: sin ellas no hay lecturas que revisar.
    let tarea_cargada = cargar_en(deps.home, tarea).map_err(|e| ErrorCorre::Uso(e.to_string()))?;
    let config_cargada = ConfigCorrida::cargar(deps.home, config)?;
    // Al reanudar, el id se revisa antes de lanzar o crear nada.
    let reabierta = match reanuda {
        Some(id) => Some(reabrir_corrida(
            deps.home,
            deps.home_usuario,
            tarea,
            config,
            id,
        )?),
        None => None,
    };
    let huellas = HuellasOraculo::armar(deps.home, Some(deps.home_usuario), tarea)
        .map_err(|e| de_observe("armar las huellas del oráculo", e))?;
    let ruta_eventos = observe::ruta_eventos_en(deps.home);

    // Copias de credencial de corridas muertas: se barren antes de rutear o lanzar nada.
    barrido::barrer(&dir_corridas(deps.home_usuario), &ruta_eventos)?;

    // c) Ruteo previo de todos los roles: si uno no va por cupo, no se lanza nada.
    let mut elecciones: Vec<(Rol, Eleccion)> = Vec::new();
    for rol in &config_cargada.roles {
        let eleccion = rutear_en(deps.home, *rol, tarea, false, TOKENS_RUTEO)
            .map_err(|e| ErrorCorre::Ruteo(Box::new(e)))?;
        exigir_cupo(*rol, &eleccion)?;
        elecciones.push((*rol, eleccion));
    }
    // Vigencia del login: debe durar al menos `VIGENCIA_MINIMA`. Si no, no se arma ni se lanza nada.
    deps.ejecutor.verificar_antes(VIGENCIA_MINIMA)?;

    // d) Armado de la carpeta de la corrida, o su reapertura. Reanudar no arma nada.
    let corrida = match reabierta {
        Some(corrida) => corrida,
        None => preparar_corrida(deps.home, deps.home_usuario, tarea, config)?,
    };
    // Desde acá, todo camino de salida quita la copia de la credencial (ver `GuardiaCredencial`).
    let guardia = GuardiaCredencial {
        corrida: &corrida,
        hecho: false,
    };
    // Desde acá, una señal quita la copia y sale. El vigía vive hasta el fin de `correr`.
    let _vigia = VigilaSenales::iniciar(&corrida).map_err(|fuente| ErrorCorre::Io {
        contexto: "registrar las señales SIGINT y SIGTERM".into(),
        fuente,
    })?;
    let id = corrida.id.clone();
    // Sin líneas distintivas, el oráculo solo se ve por rutas y nombres: se anota en el log.
    if !huellas.tiene_lineas() {
        gate(
            &ruta_eventos,
            &id,
            FASE_HUELLA,
            MOTIVO_HUELLA_VACIA.into(),
            None,
        )?;
    }
    // Lo que dejó una corrida anterior: sus transcripts y el mayor número de lanzamiento.
    let (previos, mayor_previo) = previos_de(deps.home, &id)?;

    // e) Lanzamiento por rol, en orden. Cada salida se guarda como transcript. Un corte por plazo
    // vuelve a lanzar el mismo rol, hasta `MAX_VUELTAS` veces (ver `lanzar_rol`).
    let c = Lanza {
        deps,
        tarea,
        tarea_cargada: &tarea_cargada,
        config_cargada: &config_cargada,
        ruta_eventos: &ruta_eventos,
        corrida: &corrida,
        id: &id,
        huellas: &huellas,
    };
    let mut av = Avance {
        lanzados: Vec::new(),
        transcripts: previos.iter().map(|p| (p.rol, p.ruta.clone())).collect(),
        lanzamientos: mayor_previo,
        ya_lanzo: false,
        modelos_lanzados: BTreeMap::new(),
    };
    // Al reanudar, cada rol se mira en orden hasta el primero sin `result` exitoso. Después, todo se lanza normal.
    let mut reanudando = reanuda.is_some();
    for (rol, _) in &elecciones {
        let prompt_rol = config_cargada.prompt.get(rol).cloned().unwrap_or_default();
        let mut sesion: Option<String> = None;
        // Hay transcripts parciales de este rol: la primera vuelta sigue con la instrucción de continuar.
        let mut retoma = false;
        if reanudando {
            match estado_previo(&previos, *rol) {
                EstadoRol::Terminado(lanzado) => {
                    registrar_sesion(deps.home, &id, &lanzado, &lanzado.linea, &ruta_eventos)?;
                    av.lanzados.push(lanzado);
                    continue;
                }
                EstadoRol::Parcial { sesion: previa } => {
                    sesion = previa;
                    retoma = true;
                }
                EstadoRol::Nuevo => {}
            }
            reanudando = false;
        }
        let fin = lanzar_rol(&c, &mut av, *rol, &prompt_rol, sesion, retoma)?;
        match fin {
            Fin::VueltasAgotadas => {
                let motivo = format!(
                    "rol {} agotó {MAX_VUELTAS} vueltas cortadas por plazo",
                    nombre_rol(*rol)
                );
                gate(&ruta_eventos, &id, FASE_ROL, motivo, Some(*rol))?;
                break;
            }
            // El `Gate` de cupo ya quedó dentro de `lanzar_rol`. La corrida sigue como en un corte.
            Fin::SinCupo => break,
            Fin::Codigo(codigo) if codigo != 0 => {
                let motivo = format!("rol {} salió con {codigo}", nombre_rol(*rol));
                gate(&ruta_eventos, &id, FASE_ROL, motivo, Some(*rol))?;
                break;
            }
            Fin::Codigo(_) => {}
        }
    }

    // f) Después de planifica, la aprobación automática del plan. Solo si planifica salió bien.
    // Reanudar no la vuelve a escribir si ya está en el log.
    let plan_aprobado = av
        .lanzados
        .iter()
        .any(|l| l.rol == Rol::Planifica && l.codigo == 0);
    if plan_aprobado && !plan_ya_aprobado(&ruta_eventos, &id)? {
        let mut ev = observe::evento_manual(&id, TipoEvento::PlanAprobado, Some(MOTIVO_PLAN));
        // Una aprobación humana y una automática no se confunden.
        ev.extra.insert("automatica".into(), json!(true));
        registrar(&ruta_eventos, &ev)?;
    }

    // g) Lecturas del oráculo en cada transcript, también los de vueltas cortadas.
    revisar_transcripts(&c, &av.transcripts, 0)?;

    // h) Se quita la copia de la credencial. La guardia lo hace y su error llega acá.
    // Después se arma el estado final en un repo nuevo.
    guardia.cerrar()?;
    // El host no corre git sobre el `.git` del builder: copia el árbol a un repo nuevo y lo evalúa ahí.
    let repo_final = corrida.dir.join("final");
    git_seguro::repo_limpio_desde(&corrida.repo, &repo_final, MENSAJE_ESTADO_FINAL)?;

    // i) Evaluación. Un error no pierde la corrida: la fila lleva el veredicto por defecto.
    let primera = match evaluar_repo(deps, &repo_final, &tarea_cargada) {
        Ok(veredicto) => veredicto,
        Err(error) => {
            let motivo = format!("la evaluación falló: {error}");
            gate(&ruta_eventos, &id, FASE_EVALUACION, motivo, None)?;
            Veredicto {
                tarea: tarea_cargada.nombre.clone(),
                ..Veredicto::default()
            }
        }
    };
    // Vuelta de instalación: si el producto no instala, el builder vuelve con el arreglo, hasta dos veces.
    let (primera, vuelta_instalacion) = vueltas_de_instalacion(&c, &mut av, primera)?;
    // Vuelta de eficiencia: si la evaluación marca regresión, un lanzamiento más y una evaluación más.
    // Se mira el veredicto que quedó después de la instalación.
    let regresiones = regresiones_de_vuelta(&primera, &config_cargada.roles, &av.lanzados);
    let (mut veredicto, vuelta_eficiencia) = if regresiones.is_empty() {
        (primera, None)
    } else {
        let vuelta = correr_vuelta_eficiencia(&c, &mut av, primera, &regresiones)?;
        let registro = VueltaEficiencia {
            regresiones,
            corrio: vuelta.corrio,
            motivo: vuelta.motivo,
        };
        (vuelta.veredicto, Some(registro))
    };
    anotar_ejecutor(&mut veredicto, elegido.es_bwrap(), elegido.aviso_proc());

    // j) La fila. El resumen sale de los eventos de esta corrida.
    let resumen =
        observe::resumir_en(&ruta_eventos, &id).map_err(|e| de_observe("resumir la corrida", e))?;
    // Base: el modelo del ruteo inicial. Lo pisa el último lanzamiento de cada rol. Un rol reanudado
    // como `Terminado` no se lanza y conserva el inicial.
    let mut modelos: BTreeMap<Rol, String> = elecciones
        .iter()
        .filter_map(|(rol, eleccion)| eleccion.modelo.clone().map(|m| (*rol, m)))
        .collect();
    modelos.extend(av.modelos_lanzados);
    let fila = Fila {
        id,
        ts: observe::ahora().0,
        tarea: tarea.to_string(),
        config: config.to_string(),
        commit_root: commit_completo(deps.repo_root),
        commit_binario: crate::corre::COMMIT_BINARIO.into(),
        veredicto,
        resumen,
        modelos,
        forma: config_cargada.forma(config),
        vueltas: av.lanzamientos,
        reanudada: reanuda.is_some(),
        vuelta_eficiencia,
        vuelta_instalacion,
        ..Fila::default()
    };
    track::agregar_en(&deps.home.join("runs.jsonl"), &fila).map_err(|fuente| ErrorCorre::Io {
        contexto: "escribir runs.jsonl".into(),
        fuente,
    })?;
    Ok(fila)
}

/// Lanza `rol` hasta que una vuelta termine, o hasta agotar `MAX_VUELTAS` cortes por plazo. Cada vuelta
/// rutea el rol, espera la vigencia del login y guarda su transcript. Una vuelta que sigue a un corte
/// lleva `PROMPT_CONTINUACION` antes de `prompt_rol`. `sesion` y `retoma` valen para la primera vuelta.
/// Antes de cada lanzamiento con `--resume` se repone la config del builder (ver `reponer_configuracion`).
fn lanzar_rol(
    c: &Lanza,
    av: &mut Avance,
    rol: Rol,
    prompt_rol: &str,
    mut sesion: Option<String>,
    retoma: bool,
) -> Result<Fin, ErrorCorre> {
    let mut vuelta: u32 = 0;
    let fin = loop {
        // Desde el primer lanzamiento de esta invocación, cada uno vuelve a leer la credencial: se revisa su vigencia antes.
        if av.ya_lanzo {
            esperar_vigencia_del_rol(c.deps.ejecutor, c.ruta_eventos, c.id, rol)?;
        }
        // Antes de cada lanzamiento el rol vuelve a rutear. Si ya no va por cupo, la corrida para acá.
        let modelo = match rutear_por_cupo(c.deps.home, rol, c.tarea) {
            Ok(modelo) => modelo,
            Err(causa) => {
                let motivo = format!(
                    "cupo agotado antes del rol {}, vuelta {}: {causa}",
                    nombre_rol(rol),
                    vuelta + 1
                );
                gate(c.ruta_eventos, c.id, FASE_ROL, motivo, Some(rol))?;
                break Fin::SinCupo;
            }
        };
        vuelta += 1;
        av.lanzamientos += 1;
        av.ya_lanzo = true;
        let n = av.lanzamientos;
        let prompt = if retoma || vuelta > 1 {
            format!("{PROMPT_CONTINUACION} {prompt_rol}")
        } else {
            prompt_rol.to_string()
        };
        let args = args_claude(&prompt, &modelo, c.deps.home, &c.config_cargada.claude, rol);
        let args = match &sesion {
            Some(sesion) => {
                // El builder pudo cambiar su config en el repo: antes de retomar, se repone la del commit inicial.
                if let Err(error) = reponer_configuracion(&c.corrida.repo) {
                    let motivo = format!(
                        "rol {} sin reponer la configuración del builder: {error}",
                        nombre_rol(rol)
                    );
                    gate(c.ruta_eventos, c.id, FASE_LANZAMIENTO, motivo, Some(rol))?;
                    return Err(error);
                }
                con_resume(args, sesion)
            }
            None => args,
        };
        // El plazo sale de la vida del login en este momento, no de la del inicio de la corrida.
        let plazo = plazo_de_lanzamiento(c.deps.ejecutor.vida_restante()?);
        let lanzamiento = Lanzamiento {
            rol,
            args,
            env: env_del_builder(&c.config_cargada.claude, rol, c.deps.entorno),
            repo: c.corrida.repo.clone(),
            plugin: c
                .config_cargada
                .claude
                .plugin_de(rol)
                .map(Path::to_path_buf),
            plazo,
        };
        av.modelos_lanzados.insert(rol, modelo.clone());
        let inicio = Instant::now();
        let resultado = c.deps.ejecutor.lanzar(&lanzamiento);
        let duracion = inicio.elapsed();
        match resultado {
            Ok(salida) => {
                // Lo que se guarda, y lo que se valida, es el stdout ya redactado.
                let guardado = stdout_redactado(c.ruta_eventos, c.corrida, &salida.stdout)?;
                let ruta = guardar_transcript(c.deps.home, c.id, n, rol, &guardado)?;
                av.transcripts.push((rol, ruta.clone()));
                // Sin `result` exitoso el rol no evalúa: no hay resultado que evaluar.
                let linea = match resultado_exitoso(&guardado) {
                    Ok(linea) => linea,
                    Err(causa) => {
                        let motivo =
                            format!("rol {} sin resultado exitoso: {causa}", nombre_rol(rol));
                        gate(c.ruta_eventos, c.id, FASE_ROL, motivo.clone(), Some(rol))?;
                        return Err(ErrorCorre::Ejecutor(motivo));
                    }
                };
                let codigo = salida.codigo;
                let lanzado = Lanzado {
                    n,
                    rol,
                    codigo,
                    linea,
                };
                // La sesión se registra al terminar el rol: si un rol siguiente aborta, su costo ya queda.
                registrar_sesion(c.deps.home, c.id, &lanzado, &lanzado.linea, c.ruta_eventos)?;
                av.lanzados.push(lanzado);
                break Fin::Codigo(codigo);
            }
            Err(ErrorCorre::Cortado { mensaje, stdout }) => {
                // Un corte no aborta: deja su transcript parcial, su costo y la sesión para la siguiente vuelta.
                let ruta = registrar_corte(
                    c.deps.home,
                    c.ruta_eventos,
                    c.corrida,
                    rol,
                    n,
                    &modelo,
                    &stdout,
                    duracion,
                )?;
                av.transcripts.push((rol, ruta));
                let motivo = format!("rol {} cortado por plazo: {mensaje}", nombre_rol(rol));
                gate(c.ruta_eventos, c.id, FASE_LANZAMIENTO, motivo, Some(rol))?;
                if let Some(id_sesion) = sesion_de_transcript(&stdout) {
                    sesion = Some(id_sesion);
                }
                if vuelta == MAX_VUELTAS {
                    break Fin::VueltasAgotadas;
                }
            }
            Err(error) => {
                let motivo = format!("rol {} no arrancó: {error}", nombre_rol(rol));
                gate(c.ruta_eventos, c.id, FASE_LANZAMIENTO, motivo, Some(rol))?;
                return Err(error);
            }
        }
    };
    Ok(fin)
}

/// Revisa los transcripts de la corrida con las huellas del oráculo, en orden y con un solo estado de
/// huellas: una huella que un rol escribe y otro lee después no cuenta como lectura. Anota las lecturas
/// y las líneas que no son JSON solo de los transcripts desde `desde`; los anteriores ya se revisaron.
fn revisar_transcripts(
    c: &Lanza,
    transcripts: &[(Rol, PathBuf)],
    desde: usize,
) -> Result<(), ErrorCorre> {
    let rutas: Vec<PathBuf> = transcripts.iter().map(|(_, ruta)| ruta.clone()).collect();
    let revisiones = registrar_lecturas_en_orden(&rutas, desde, c.id, c.huellas, c.ruta_eventos)
        .map_err(|e| de_observe("revisar el transcript", e))?;
    for ((rol, _), revision) in transcripts.iter().skip(desde).zip(&revisiones) {
        if !revision.avisos.is_empty() {
            let motivo = format!(
                "transcript con líneas que no son JSON: {}",
                revision.avisos.join("; ")
            );
            gate(c.ruta_eventos, c.id, FASE_TRANSCRIPT, motivo, Some(*rol))?;
        }
    }
    Ok(())
}

/// Evalúa el repo final con la tarea. Un error se devuelve tal cual: quien llama decide qué `Gate` anota.
fn evaluar_repo(deps: &DepsCorre, repo: &Path, tarea: &Tarea) -> Result<Veredicto, ErrorOraculo> {
    let opciones = OpcionesOraculo {
        home: Some(deps.home.to_path_buf()),
        ..OpcionesOraculo::default()
    };
    (deps.evaluar)(repo, tarea, &opciones)
}

/// Vuelta de eficiencia: relanza el último rol con su sesión y la instrucción de las medidas que empeoraron.
/// Revisa solo sus transcripts nuevos, quita su copia de la credencial y evalúa otra vez: esa es la que
/// cuenta. Si la vuelta falla, la fila se queda con la primera evaluación y el `Gate` dice por qué.
/// Solo se hace una vuelta: la segunda evaluación no vuelve a pedir otra.
fn correr_vuelta_eficiencia(
    c: &Lanza,
    av: &mut Avance,
    primera: Veredicto,
    regresiones: &[MedidaEficiencia],
) -> Result<ResultadoVuelta, ErrorCorre> {
    let Some((rol, sesion)) = av
        .lanzados
        .last()
        .map(|ultimo| (ultimo.rol, sesion_de_transcript(ultimo.linea.as_bytes())))
    else {
        return quedarse_con_la_primera(c, primera, false, "sin rol que relanzar".into(), None);
    };
    let prompt_rol = c
        .config_cargada
        .prompt
        .get(&rol)
        .cloned()
        .unwrap_or_default();
    let instruccion = prompt_de_eficiencia(regresiones, &prompt_rol);
    // La vuelta tiene su propia copia de la credencial. La guardia la quita en todo camino de salida.
    let guardia = GuardiaCredencial {
        corrida: c.corrida,
        hecho: false,
    };
    let desde = av.transcripts.len();
    let antes = av.lanzamientos;
    let fin = lanzar_rol(c, av, rol, &instruccion, sesion, false);
    let corrio = av.lanzamientos > antes;
    // Solo se anotan los transcripts de la vuelta (desde `desde`). Los anteriores ya se revisaron en el paso g.
    revisar_transcripts(c, &av.transcripts, desde)?;
    guardia.cerrar()?;
    let motivo = match fin {
        Ok(Fin::Codigo(0)) => None,
        Ok(Fin::Codigo(codigo)) => Some(format!("rol {} salió con {codigo}", nombre_rol(rol))),
        Ok(Fin::VueltasAgotadas) => Some(format!(
            "rol {} agotó {MAX_VUELTAS} vueltas cortadas por plazo",
            nombre_rol(rol)
        )),
        Ok(Fin::SinCupo) => Some(format!(
            "sin cupo para la vuelta de eficiencia del rol {}",
            nombre_rol(rol)
        )),
        Err(error) => Some(format!("la vuelta de eficiencia falló: {error}")),
    };
    if let Some(motivo) = motivo {
        return quedarse_con_la_primera(c, primera, corrio, motivo, Some(rol));
    }
    // El estado final de la vuelta es un repo nuevo, como el de la primera evaluación.
    let repo_final = c.corrida.dir.join("final-eficiencia");
    let segunda = git_seguro::repo_limpio_desde(&c.corrida.repo, &repo_final, MENSAJE_ESTADO_FINAL)
        .map_err(|error| format!("no se armó el estado final de la vuelta: {error}"))
        .and_then(|()| {
            // La guarda de configuración (Tarea 190) va antes de evaluar: si la vuelta tocó `[profile]` o la
            // configuración que corre los tests, la segunda evaluación no corre y la fila queda con la primera.
            let hallazgos =
                guarda_config::revisar(&c.tarea_cargada.dir.join("bootstrap"), &repo_final);
            if !hallazgos.is_empty() {
                return Err(guarda_config::motivo(&hallazgos));
            }
            evaluar_repo(c.deps, &repo_final, c.tarea_cargada)
                .map_err(|error| format!("la segunda evaluación falló: {error}"))
        });
    match segunda {
        Ok(veredicto) => Ok(ResultadoVuelta {
            veredicto,
            corrio,
            motivo: None,
        }),
        Err(motivo) => quedarse_con_la_primera(c, primera, corrio, motivo, Some(rol)),
    }
}

/// Deja la primera evaluación para la fila y anota el motivo en un `Gate` de fase `eficiencia`.
/// Un error al escribir el `Gate` sí es error de la corrida.
fn quedarse_con_la_primera(
    c: &Lanza,
    primera: Veredicto,
    corrio: bool,
    motivo: String,
    rol: Option<Rol>,
) -> Result<ResultadoVuelta, ErrorCorre> {
    gate(c.ruta_eventos, c.id, FASE_EFICIENCIA, motivo.clone(), rol)?;
    Ok(ResultadoVuelta {
        veredicto: primera,
        corrio,
        motivo: Some(motivo),
    })
}

/// Resultado de una vuelta de instalación. `Evaluada` trae el veredicto nuevo. `Fallo` dice si hubo
/// lanzamiento y por qué no dejó evaluación. El `Gate` de ese motivo ya quedó escrito.
enum Intento {
    Evaluada(Box<Veredicto>),
    Fallo { corrio: bool, motivo: String },
}

/// Corte de instalación del veredicto: el producto no instala o el `Cargo.lock` no parsea.
/// Con cualquier otro corte, `None`.
fn corte_de_instalacion(veredicto: &Veredicto) -> Option<Corte> {
    corte_del_veredicto(veredicto)
        .filter(|corte| matches!(corte, Corte::NoInstala | Corte::LockInvalido))
}

/// Detalles de los hallazgos de la descarga del veredicto, en su orden. Son lo único del oráculo que va al builder.
fn detalles_de_descarga(veredicto: &Veredicto) -> Vec<String> {
    let descarga = Fuente::Sonda(descarga::SONDA_DESCARGA.to_string());
    veredicto
        .hallazgos
        .iter()
        .filter(|hallazgo| hallazgo.fuente == descarga)
        .map(|hallazgo| hallazgo.detalle.clone())
        .collect()
}

/// Vuelta de instalación: si la primera evaluación es un corte de instalación y los roles terminaron bien,
/// relanza el último rol con los detalles de la descarga. Cada vuelta se evalúa otra vez. Hay como mucho
/// `MAX_VUELTAS_INSTALACION` vueltas. Devuelve el veredicto que cuenta y su registro para la fila.
/// Sin corte de instalación o sin roles bien, no hay registro y el veredicto sigue igual.
/// Si la última vuelta no instala, el veredicto lleva el aviso de intervención humana.
/// Si un rol salió con código distinto de 0, no hay vuelta: el veredicto lleva el aviso con el código y el rol,
/// y el registro cuenta cero vueltas.
fn vueltas_de_instalacion(
    c: &Lanza,
    av: &mut Avance,
    primera: Veredicto,
) -> Result<(Veredicto, Option<VueltaInstalacion>), ErrorCorre> {
    if corte_de_instalacion(&primera).is_none() {
        return Ok((primera, None));
    }
    if let Some(lanzado) = av.lanzados.iter().find(|l| l.codigo != 0) {
        let motivo = format!(
            "el builder salió con código {} en el rol {}",
            lanzado.codigo,
            nombre_rol(lanzado.rol)
        );
        let mut veredicto = primera;
        let detalle = primer_detalle_de_descarga(&veredicto);
        veredicto
            .avisos
            .push(format!("pide intervención humana: {motivo}: {detalle}"));
        let registro = VueltaInstalacion {
            vueltas: 0,
            instalo: false,
            motivo: Some(motivo),
            pide_humano: true,
        };
        return Ok((veredicto, Some(registro)));
    }
    if !terminaron_bien(&c.config_cargada.roles, &av.lanzados) {
        return Ok((primera, None));
    }
    let rol = av.lanzados.last().map(|ultimo| ultimo.rol);
    let mut veredicto = primera;
    let mut vueltas: u32 = 0;
    let (instalo, motivo) = loop {
        if corte_de_instalacion(&veredicto).is_none() {
            break (true, None);
        }
        if vueltas == MAX_VUELTAS_INSTALACION {
            break (false, None);
        }
        let Some(rol) = rol else {
            let motivo = "sin rol que relanzar para la vuelta de instalación".to_string();
            gate(c.ruta_eventos, c.id, FASE_INSTALACION, motivo.clone(), None)?;
            break (false, Some(motivo));
        };
        match intento_de_instalacion(c, av, rol, &veredicto, vueltas + 1)? {
            Intento::Evaluada(nueva) => {
                vueltas += 1;
                veredicto = *nueva;
            }
            Intento::Fallo { corrio, motivo } => {
                vueltas += u32::from(corrio);
                break (false, Some(motivo));
            }
        }
    };
    if !instalo {
        let detalle = primer_detalle_de_descarga(&veredicto);
        let aviso = match &motivo {
            None => format!(
                "pide intervención humana: el producto no instala después de {} del builder: {detalle}",
                plural_vueltas(vueltas)
            ),
            Some(_) => format!(
                "pide intervención humana: el producto no instala y la vuelta del builder no terminó ({} {}): {detalle}",
                plural_vueltas(vueltas),
                if vueltas == 1 { "corrida" } else { "corridas" }
            ),
        };
        veredicto.avisos.push(aviso);
    }
    let registro = VueltaInstalacion {
        vueltas,
        instalo,
        motivo,
        pide_humano: !instalo,
    };
    Ok((veredicto, Some(registro)))
}

/// Cantidad de vueltas en singular o plural: "1 vuelta", "N vueltas".
fn plural_vueltas(n: u32) -> String {
    if n == 1 {
        "1 vuelta".to_string()
    } else {
        format!("{n} vueltas")
    }
}

/// Primer detalle de la descarga del veredicto. Sin hallazgos de la descarga, un texto fijo.
fn primer_detalle_de_descarga(veredicto: &Veredicto) -> String {
    detalles_de_descarga(veredicto)
        .into_iter()
        .next()
        .unwrap_or_else(|| "sin detalle de la descarga".to_string())
}

/// Una vuelta de instalación: relanza `rol` con la instrucción de los hallazgos del `veredicto` y evalúa el
/// repo otra vez. Revisa solo sus transcripts nuevos y quita su copia de la credencial. Cualquier falla
/// deja su `Gate` de fase `instalacion` y devuelve `Fallo`, con `corrio` si hubo lanzamiento.
fn intento_de_instalacion(
    c: &Lanza,
    av: &mut Avance,
    rol: Rol,
    veredicto: &Veredicto,
    n: u32,
) -> Result<Intento, ErrorCorre> {
    let prompt_rol = c
        .config_cargada
        .prompt
        .get(&rol)
        .cloned()
        .unwrap_or_default();
    let instruccion = prompt_de_instalacion(&detalles_de_descarga(veredicto), &prompt_rol);
    let sesion = av
        .lanzados
        .last()
        .and_then(|ultimo| sesion_de_transcript(ultimo.linea.as_bytes()));
    // La vuelta tiene su propia copia de la credencial. La guardia la quita en todo camino de salida.
    let guardia = GuardiaCredencial {
        corrida: c.corrida,
        hecho: false,
    };
    let desde = av.transcripts.len();
    let antes = av.lanzamientos;
    let fin = lanzar_rol(c, av, rol, &instruccion, sesion, false);
    let corrio = av.lanzamientos > antes;
    revisar_transcripts(c, &av.transcripts, desde)?;
    guardia.cerrar()?;
    let motivo = match fin {
        Ok(Fin::Codigo(0)) => None,
        Ok(Fin::Codigo(codigo)) => Some(format!("rol {} salió con {codigo}", nombre_rol(rol))),
        Ok(Fin::VueltasAgotadas) => Some(format!(
            "rol {} agotó {MAX_VUELTAS} vueltas cortadas por plazo",
            nombre_rol(rol)
        )),
        Ok(Fin::SinCupo) => Some(format!(
            "sin cupo para la vuelta de instalación del rol {}",
            nombre_rol(rol)
        )),
        Err(error) => Some(format!("la vuelta de instalación falló: {error}")),
    };
    if let Some(motivo) = motivo {
        gate(
            c.ruta_eventos,
            c.id,
            FASE_INSTALACION,
            motivo.clone(),
            Some(rol),
        )?;
        return Ok(Intento::Fallo { corrio, motivo });
    }
    // El estado final de la vuelta es un repo nuevo, como el de cada evaluación.
    let repo_final = c.corrida.dir.join(format!("final-instalacion-{n}"));
    let nueva = git_seguro::repo_limpio_desde(&c.corrida.repo, &repo_final, MENSAJE_ESTADO_FINAL)
        .map_err(|error| format!("no se armó el estado final de la vuelta de instalación: {error}"))
        .and_then(|()| {
            evaluar_repo(c.deps, &repo_final, c.tarea_cargada)
                .map_err(|error| format!("la segunda evaluación falló: {error}"))
        });
    match nueva {
        Ok(veredicto) => Ok(Intento::Evaluada(Box::new(veredicto))),
        Err(motivo) => {
            gate(
                c.ruta_eventos,
                c.id,
                FASE_INSTALACION,
                motivo.clone(),
                Some(rol),
            )?;
            Ok(Intento::Fallo { corrio, motivo })
        }
    }
}

/// Un transcript guardado de una corrida anterior: `<n>-<rol>.jsonl` en `transcripts/<id>/`.
struct Previo {
    n: u32,
    rol: Rol,
    ruta: PathBuf,
    stdout: Vec<u8>,
}

/// Qué queda de un rol en la corrida que se reanuda.
enum EstadoRol {
    /// Un transcript trae `result` exitoso: el rol no se lanza otra vez.
    Terminado(Lanzado),
    /// Hay transcripts y ninguno terminó. Lleva la sesión del último que la traiga.
    Parcial { sesion: Option<String> },
    /// No hay transcripts del rol: se lanza como en una corrida nueva.
    Nuevo,
}

/// Transcripts guardados de la corrida `id`, en orden de `n`, y el mayor `n` de sus archivos, también
/// los `resultado.json`. Sin carpeta, no hay ninguno.
fn previos_de(home: &Path, id: &str) -> Result<(Vec<Previo>, u32), ErrorCorre> {
    let carpeta = home.join("transcripts").join(id);
    let entradas = match fs::read_dir(&carpeta) {
        Ok(entradas) => entradas,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((Vec::new(), 0));
        }
        Err(error) => {
            return Err(super::infra(format!("leer {}", carpeta.display()))(error));
        }
    };
    let mut previos = Vec::new();
    let mut mayor = 0;
    for entrada in entradas {
        let entrada = entrada.map_err(super::infra(format!("leer {}", carpeta.display())))?;
        let nombre = entrada.file_name().to_string_lossy().into_owned();
        let Some((n, rol, es_resultado)) = partes_de_archivo(&nombre) else {
            continue;
        };
        mayor = mayor.max(n);
        if es_resultado {
            continue;
        }
        let ruta = entrada.path();
        let stdout = fs::read(&ruta).map_err(super::infra(format!("leer {}", ruta.display())))?;
        previos.push(Previo {
            n,
            rol,
            ruta,
            stdout,
        });
    }
    previos.sort_by_key(|p| p.n);
    Ok((previos, mayor))
}

/// Partes de un archivo de transcripts: `<n>-<rol>.jsonl` o `<n>-<rol>.resultado.json`. Da `n`, el rol
/// y si es el resultado. Un nombre que no tiene esa forma da `None`.
fn partes_de_archivo(nombre: &str) -> Option<(u32, Rol, bool)> {
    let (base, es_resultado) = match nombre.strip_suffix(".resultado.json") {
        Some(base) => (base, true),
        None => (nombre.strip_suffix(".jsonl")?, false),
    };
    let (n, rol) = base.split_once('-')?;
    let rol = serde_json::from_value(Value::String(rol.to_string())).ok()?;
    Some((n.parse().ok()?, rol, es_resultado))
}

/// Estado de `rol` según lo guardado. Terminado si alguno de sus transcripts trae `result` exitoso.
fn estado_previo(previos: &[Previo], rol: Rol) -> EstadoRol {
    let del_rol: Vec<&Previo> = previos.iter().filter(|p| p.rol == rol).collect();
    let terminado = del_rol
        .iter()
        .rev()
        .find_map(|p| resultado_exitoso(&p.stdout).ok().map(|linea| (p.n, linea)));
    if let Some((n, linea)) = terminado {
        // El código de salida no se guardó. Un rol que terminó bien lleva 0: si hubiera salido distinto,
        // la corrida original ya habría cortado antes de los roles siguientes.
        return EstadoRol::Terminado(Lanzado {
            n,
            rol,
            codigo: 0,
            linea,
        });
    }
    if del_rol.is_empty() {
        return EstadoRol::Nuevo;
    }
    let sesion = del_rol
        .iter()
        .rev()
        .find_map(|p| sesion_de_transcript(&p.stdout));
    EstadoRol::Parcial { sesion }
}

/// Si `eventos.jsonl` ya trae la aprobación automática de la corrida `id`.
fn plan_ya_aprobado(ruta_eventos: &Path, id: &str) -> Result<bool, ErrorCorre> {
    let eventos =
        observe::uso::leer_eventos(ruta_eventos).map_err(|e| de_observe("leer eventos", e))?;
    Ok(eventos
        .iter()
        .any(|ev| ev.tipo == TipoEvento::PlanAprobado && ev.corrida == id))
}

/// Plazo de un rol según la vida del login. Sin vida conocida, rige el tope de dos horas. Con vida,
/// el plazo es la vida menos `MARGEN_LOGIN`, sin pasar del tope.
fn plazo_de_lanzamiento(vida: Option<Duration>) -> Duration {
    match vida {
        None => TIMEOUT_BUILDER,
        Some(vida) => TIMEOUT_BUILDER.min(vida.saturating_sub(MARGEN_LOGIN)),
    }
}

/// Espera a que el login dure al menos `VIGENCIA_MINIMA`. Si no dura, deja un `Gate` y revisa cada
/// `intervalo`, como mucho `reintentos()` veces. Si nunca dura, devuelve el último error.
fn esperar_vigencia_del_rol(
    ejecutor: &dyn EjecutorBuilder,
    ruta_eventos: &Path,
    id: &str,
    rol: Rol,
) -> Result<(), ErrorCorre> {
    let Err(mut ultimo) = ejecutor.verificar_antes(VIGENCIA_MINIMA) else {
        return Ok(());
    };
    let motivo = format!(
        "el login no alcanza para el rol {}: r00t espera su renovación",
        nombre_rol(rol)
    );
    gate(ruta_eventos, id, FASE_VIGENCIA, motivo, Some(rol))?;
    let espera = ejecutor.espera_vigencia();
    for _ in 0..espera.reintentos() {
        std::thread::sleep(espera.intervalo);
        match ejecutor.verificar_antes(VIGENCIA_MINIMA) {
            Ok(()) => return Ok(()),
            Err(error) => ultimo = error,
        }
    }
    Err(ultimo)
}

/// Una vuelta cortada por tiempo: guarda su transcript parcial como `<n>-<rol>.jsonl` y registra el costo
/// estimado de lo que gastó. Devuelve la ruta del transcript. Su `Gate` lo pone quien llama.
/// El costo sale de `usage` y del precio del modelo. También registra un `Sesion` sin costo, con la
/// `duracion` del lanzamiento y los turnos de la vuelta (ver `evento_sesion_de_corte`).
#[allow(clippy::too_many_arguments)]
fn registrar_corte(
    home: &Path,
    ruta_eventos: &Path,
    corrida: &Corrida,
    rol: Rol,
    n: u32,
    modelo: &str,
    stdout: &[u8],
    duracion: Duration,
) -> Result<PathBuf, ErrorCorre> {
    let guardado = stdout_redactado(ruta_eventos, corrida, stdout)?;
    let ruta = guardar_transcript(home, &corrida.id, n, rol, &guardado)?;
    let config =
        Config::cargar(&home.join("root.toml")).map_err(|e| ErrorCorre::Uso(e.to_string()))?;
    let uso = uso_de_transcript(stdout);
    let costo = costo_de_uso(&uso, precio_de_rol(&config, modelo));
    registrar(
        ruta_eventos,
        &evento_de_corte(&corrida.id, modelo, &uso, &costo),
    )?;
    registrar(
        ruta_eventos,
        &evento_sesion_de_corte(&corrida.id, duracion, turnos_de_transcript(stdout)),
    )?;
    Ok(ruta)
}

/// Stdout de `claude` listo para guardar: el `accessToken` de la copia de la credencial, redactado.
/// Sin token legible, devuelve el stdout igual y deja un `Gate` de aviso. El aviso sale una sola vez por
/// corrida: la copia es la misma en todos sus transcripts.
fn stdout_redactado(
    ruta_eventos: &Path,
    corrida: &Corrida,
    stdout: &[u8],
) -> Result<Vec<u8>, ErrorCorre> {
    let token = copia_de(corrida).and_then(|copia| token_de_copia(&copia));
    match token {
        Some(token) => Ok(redactar(stdout, &token)),
        None => {
            if !aviso_sin_token_dado(ruta_eventos, &corrida.id)? {
                gate(
                    ruta_eventos,
                    &corrida.id,
                    FASE_TRANSCRIPT,
                    MOTIVO_SIN_TOKEN.into(),
                    None,
                )?;
            }
            Ok(stdout.to_vec())
        }
    }
}

/// Si `eventos.jsonl` ya trae el aviso de transcript sin redactar de la corrida `id`.
fn aviso_sin_token_dado(ruta_eventos: &Path, id: &str) -> Result<bool, ErrorCorre> {
    let eventos =
        observe::uso::leer_eventos(ruta_eventos).map_err(|e| de_observe("leer eventos", e))?;
    Ok(eventos.iter().any(|ev| {
        ev.tipo == TipoEvento::Gate
            && ev.fase == FASE_TRANSCRIPT
            && ev.corrida == id
            && ev.extra.get("motivo").and_then(Value::as_str) == Some(MOTIVO_SIN_TOKEN)
    }))
}

/// `session_id` de la primera línea JSON del `stdout` que lo trae. Las líneas que no son JSON se saltan.
fn sesion_de_transcript(stdout: &[u8]) -> Option<String> {
    String::from_utf8_lossy(stdout).lines().find_map(|linea| {
        let valor: Value = serde_json::from_str(linea).ok()?;
        valor.get("session_id")?.as_str().map(str::to_string)
    })
}

/// Un rol va por cupo con modelo, o `r00t corre` no lo lanza. Devuelve el modelo.
fn modelo_por_cupo(rol: Rol, eleccion: &Eleccion) -> Result<String, String> {
    let nombre = nombre_rol(rol);
    let motivo = &eleccion.motivo;
    match (eleccion.via, &eleccion.modelo) {
        (Via::Cupo, Some(modelo)) => Ok(modelo.clone()),
        (Via::Cupo, None) => Err(format!(
            "el rol {nombre} va por cupo sin modelo: r00t corre solo lanza claude -p por cupo; motivo del ruteo: {motivo}"
        )),
        (via, _) => Err(format!(
            "el rol {nombre} va por {}: r00t corre solo lanza claude -p por cupo; motivo del ruteo: {motivo}",
            etiqueta_via(via)
        )),
    }
}

/// Un rol va por cupo con modelo, o `r00t corre` no lo lanza.
fn exigir_cupo(rol: Rol, eleccion: &Eleccion) -> Result<(), ErrorCorre> {
    modelo_por_cupo(rol, eleccion)
        .map(|_| ())
        .map_err(ErrorCorre::Uso)
}

/// Rutea el rol otra vez y devuelve su modelo si sigue yendo por cupo. Si no, o si el ruteo falla, da el
/// motivo para no lanzar. No registra nada: el `Gate` lo pone quien llama.
fn rutear_por_cupo(home: &Path, rol: Rol, tarea: &str) -> Result<String, String> {
    let eleccion = rutear_en(home, rol, tarea, false, TOKENS_RUTEO).map_err(|e| e.to_string())?;
    modelo_por_cupo(rol, &eleccion)
}

/// Textos de `result` que dicen que el login venció o no es válido. Se comparan en minúsculas.
const TEXTOS_LOGIN_VENCIDO: [&str; 4] = [
    "authentication",
    "authenticate",
    "oauth token has expired",
    "invalid api key",
];

/// Línea `result` del rol si terminó bien. Si no, el motivo que va al `Gate`.
fn resultado_exitoso(stdout: &[u8]) -> Result<String, String> {
    let linea = linea_result(stdout).ok_or("sin línea result: el builder no dejó su resultado")?;
    let valor: Value = serde_json::from_str(&linea).unwrap_or(Value::Null);
    if valor.get("is_error").and_then(Value::as_bool) == Some(true) {
        return Err(motivo_de_error(&valor));
    }
    match valor.get("subtype").and_then(Value::as_str) {
        Some("success") => Ok(linea),
        Some(otro) => Err(format!("terminó con subtype {otro}")),
        None => Err("la línea result no trae subtype".into()),
    }
}

/// Verdadero si cada rol tiene un lanzamiento y todos salieron con 0. Una vuelta de instalación agrega
/// lanzamientos, así que no se compara la cantidad con la de roles.
fn terminaron_bien(roles: &[Rol], lanzados: &[Lanzado]) -> bool {
    lanzados.iter().all(|l| l.codigo == 0)
        && roles
            .iter()
            .all(|rol| lanzados.iter().any(|l| l.rol == *rol))
}

/// Medidas de `eficiencia_auto` con regresión que justifican una vuelta. Vacío quiere decir: no hay vuelta.
/// Una medida sin valor no entra: necesita regresión, razón, referencia y repo.
fn regresiones_de_vuelta(
    veredicto: &Veredicto,
    roles: &[Rol],
    lanzados: &[Lanzado],
) -> Vec<MedidaEficiencia> {
    if !terminaron_bien(roles, lanzados) {
        return Vec::new();
    }
    if veredicto
        .informe
        .as_ref()
        .is_some_and(|informe| informe.decision == Decision::Bloqueado)
    {
        return Vec::new();
    }
    veredicto
        .eficiencia_auto
        .iter()
        .filter(|medida| {
            medida.regresion
                && medida.razon.is_some()
                && medida.referencia.is_some()
                && medida.repo.is_some()
        })
        .cloned()
        .collect()
}

/// Motivo de un `result` con `is_error` true. Si el token venció, lo dice.
/// No copia el texto del `result`: puede traer datos de la cuenta.
fn motivo_de_error(valor: &Value) -> String {
    let estado = valor.get("api_error_status").and_then(Value::as_u64);
    let texto = valor
        .get("result")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_lowercase();
    let login = TEXTOS_LOGIN_VENCIDO.iter().any(|t| texto.contains(t));
    if estado == Some(401) || login {
        "el login de Claude venció o no es válido".into()
    } else {
        "terminó con is_error".into()
    }
}

/// Línea `{"type":"result",...}` de un stream-json, si hay una.
fn linea_result(stdout: &[u8]) -> Option<String> {
    let texto = String::from_utf8_lossy(stdout);
    texto
        .lines()
        .find(|linea| {
            serde_json::from_str::<Value>(linea)
                .ok()
                .and_then(|valor| {
                    valor
                        .get("type")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .as_deref()
                == Some("result")
        })
        .map(str::to_string)
}

/// Registra la sesión de un rol. Guarda su línea `result` como `<n>-<rol>.resultado.json` en transcripts.
/// `registrar_sesion_claude` la registra una sola vez por `session_id`.
/// Un error de `ErrorObserve` deja un `Gate` y no corta la corrida.
/// Si el log no se puede escribir, el `Gate` también falla y corta la corrida.
fn registrar_sesion(
    home: &Path,
    id: &str,
    lanzado: &Lanzado,
    linea: &str,
    ruta_eventos: &Path,
) -> Result<(), ErrorCorre> {
    let ruta = home.join("transcripts").join(id).join(format!(
        "{}-{}.resultado.json",
        lanzado.n,
        nombre_rol(lanzado.rol)
    ));
    fs::write(&ruta, format!("{linea}\n"))
        .map_err(super::infra("guardar el resultado de la sesión"))?;
    if let Err(error) = registrar_sesion_claude(&ruta, id, None, ruta_eventos) {
        let motivo = format!("sesión no registrada: {error}");
        return gate(ruta_eventos, id, FASE_SESION, motivo, Some(lanzado.rol));
    }
    Ok(())
}

/// Programa de podman que quita los contenedores del builder al recibir una señal.
const PODMAN: &str = "podman";
/// Plazo total para quitar los contenedores del builder al recibir una señal.
const PLAZO_AL_SENAL: Duration = Duration::from_secs(10);

/// Vigila SIGINT y SIGTERM mientras la copia de la credencial existe.
/// Un hilo espera las señales. Así el borrado nunca corre dentro del manejador.
/// Al soltarla, el hilo termina y se quitan los registros de señal.
struct VigilaSenales {
    manejador: Handle,
    hilo: Option<JoinHandle<()>>,
}

impl VigilaSenales {
    /// Registra SIGINT y SIGTERM y arranca el hilo que espera las señales.
    fn iniciar(corrida: &Corrida) -> io::Result<VigilaSenales> {
        let mut senales = Signals::new([SIGINT, SIGTERM])?;
        let manejador = senales.handle();
        let corrida = corrida.clone();
        let hilo = thread::spawn(move || {
            for senal in senales.forever() {
                al_recibir_senal(&corrida, senal, PODMAN, |codigo| {
                    std::process::exit(codigo);
                });
            }
        });
        Ok(VigilaSenales {
            manejador,
            hilo: Some(hilo),
        })
    }
}

impl Drop for VigilaSenales {
    fn drop(&mut self) {
        // Cerrar el manejador termina el `forever` del hilo. El hilo libera las señales al terminar.
        self.manejador.close();
        if let Some(hilo) = self.hilo.take() {
            let _ = hilo.join();
        }
    }
}

/// Qué hace `r00t corre` al recibir `senal`. Primero termina el `podman run` en curso y quita los
/// contenedores del builder. Después borra la copia de la credencial, aunque lo anterior falle.
/// Luego llama a `salir` con el código de la señal.
/// Si la copia ya no existe, no es error: la carrera con `GuardiaCredencial::cerrar` es normal.
fn al_recibir_senal(corrida: &Corrida, senal: i32, programa: &str, salir: impl Fn(i32)) {
    // Todo va bajo el cerrojo del ejecutor: ningún lanzamiento nuevo entra mientras se limpia.
    ejecutor::terminar_por_senal(|resultado_de_matar| {
        // Un pánico en la limpieza no debe matar este hilo sin salir. Se atrapa aquí.
        let limpieza = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            limpiar_por_senal(corrida, resultado_de_matar, programa);
        }));
        if let Err(payload) = limpieza {
            eprintln!(
                "r00t corre: pánico al limpiar tras la señal {senal}: {}",
                texto_del_panico(payload.as_ref())
            );
            // Último intento de borrar la copia. Si también falla, sale igual con el código de la señal.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                quitar_credencial(corrida)
            }));
        }
        salir(codigo_de_senal(senal));
    });
}

/// Limpieza de `al_recibir_senal`, con el cerrojo del ejecutor tomado. Primero el contenedor: la copia
/// va montada en el builder vivo, y borrarla no la quita de ahí. Después borra la copia de la credencial.
fn limpiar_por_senal(
    corrida: &Corrida,
    resultado_de_matar: Result<(), ErrorCorre>,
    programa: &str,
) {
    if let Err(error) = resultado_de_matar {
        eprintln!(
            "r00t corre: al recibir una señal no se pudo terminar el builder en curso: {error}"
        );
    }
    if let Err(error) = ejecutor::quitar_builders_de_este_proceso(programa, PLAZO_AL_SENAL) {
        eprintln!(
            "r00t corre: al recibir una señal no se pudieron quitar los contenedores del builder: {error}"
        );
    }
    #[cfg(test)]
    if PANICO_DE_PRUEBA.load(std::sync::atomic::Ordering::Relaxed) {
        panic!("pánico de prueba en la limpieza");
    }
    if let Err(error) = quitar_credencial(corrida) {
        eprintln!(
            "r00t corre: al recibir una señal no se pudo borrar la copia de la credencial: {error}"
        );
    }
}

/// Texto de un pánico, para el mensaje. Sin texto si el payload no es `&str` ni `String`.
fn texto_del_panico(payload: &(dyn std::any::Any + Send)) -> &str {
    if let Some(texto) = payload.downcast_ref::<&str>() {
        texto
    } else if let Some(texto) = payload.downcast_ref::<String>() {
        texto.as_str()
    } else {
        "sin texto"
    }
}

/// Si vale `true`, la limpieza de `al_recibir_senal` entra en pánico. Solo en tests.
#[cfg(test)]
static PANICO_DE_PRUEBA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Código de salida de una señal que mata el proceso: 128 más su número. SIGINT da 130 y SIGTERM, 143.
fn codigo_de_senal(senal: i32) -> i32 {
    128 + senal
}

/// Guardia de la copia de la credencial de una corrida. La copia es de Root y se borra siempre al
/// terminar. `cerrar` la quita en el camino normal y devuelve su error. Si `correr` sale antes por otro
/// error, el `Drop` la quita igual, con el error descartado.
struct GuardiaCredencial<'a> {
    corrida: &'a Corrida,
    hecho: bool,
}

impl GuardiaCredencial<'_> {
    /// Camino normal: quita la copia de la credencial y devuelve el error de borrarla, si lo hubo.
    fn cerrar(mut self) -> Result<(), ErrorCorre> {
        self.hecho = true;
        quitar_credencial(self.corrida)
    }
}

impl Drop for GuardiaCredencial<'_> {
    fn drop(&mut self) {
        if !self.hecho {
            // En un camino de error ya hay otro error que devolver: el de borrar se descarta.
            let _ = quitar_credencial(self.corrida);
        }
    }
}

/// Borra la copia `.credentials.json` del estado de la corrida, si existe. La copia la arma Root sin
/// `mcpOAuth`. Un enlace se borra como enlace, sin seguir su destino. Lo llama `GuardiaCredencial`, en todo
/// camino de salida de `correr` desde que se prepara la corrida.
fn quitar_credencial(corrida: &Corrida) -> Result<(), ErrorCorre> {
    let Some(ruta) = copia_de(corrida) else {
        return Ok(());
    };
    borrado::borrar_archivo_dentro(&corrida.dir, &ruta).map_err(|fuente| ErrorCorre::Io {
        contexto: format!("borrar la copia de la credencial {}", ruta.display()),
        fuente,
    })
}

/// Ruta de la copia de la credencial de la corrida: `claude-estado/.credentials.json`. Sin estado, `None`.
fn copia_de(corrida: &Corrida) -> Option<PathBuf> {
    estado_de(&corrida.repo).map(|estado| estado.join(".credentials.json"))
}

/// Commit completo de `HEAD` de `repo`. Vacío si git no lo da.
pub(crate) fn commit_completo(repo: &Path) -> String {
    comando_git(repo, &["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|salida| salida.status.success())
        .map(|salida| String::from_utf8_lossy(&salida.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Archivos de configuración de Claude que el builder puede cambiar en el repo de la corrida. Antes de cada
/// lanzamiento con `--resume` se reponen a su estado del commit inicial (ver `reponer_configuracion`).
const CONFIG_REPUESTA: [&str; 2] = [".claude/settings.json", ".claude/settings.local.json"];

/// Repone en el árbol de trabajo de `repo` los archivos de `CONFIG_REPUESTA` a su estado del commit inicial.
/// Si ese commit tiene el archivo, queda con su contenido; si no, se borra. No toca el commit, el historial,
/// el índice ni las refs.
fn reponer_configuracion(repo: &Path) -> Result<(), ErrorCorre> {
    let commit = commit_inicial(repo)?;
    verificar_commit(repo, &commit)?;
    for ruta in CONFIG_REPUESTA {
        let contenido = contenido_en_commit(repo, &commit, ruta)?;
        reponer_archivo(repo, ruta, contenido.as_deref())?;
    }
    Ok(())
}

/// Commit inicial del repo de la corrida. Sale de `<dir>/commit-inicial`, con `dir` el padre de `repo`, que
/// escribió `preparar_corrida`: no depende de las raíces de `HEAD`, que el builder puede sumar. Una corrida
/// armada antes de que existiera ese archivo usa la única raíz de `HEAD`, como antes. Un archivo que no se
/// puede leer, o que no trae un hash de 40 o 64 caracteres hex, es error.
fn commit_inicial(repo: &Path) -> Result<String, ErrorCorre> {
    let dir = repo.parent().ok_or_else(|| {
        ErrorCorre::Git(format!(
            "el repo de la corrida no tiene carpeta: {}",
            repo.display()
        ))
    })?;
    let ruta = dir.join(ARCHIVO_COMMIT_INICIAL);
    let texto = match fs::read_to_string(&ruta) {
        Ok(texto) => texto,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return commit_raiz_unica(repo),
        Err(fuente) => {
            return Err(ErrorCorre::Io {
                contexto: format!("leer {}", ruta.display()),
                fuente,
            });
        }
    };
    let commit = texto.trim();
    let es_hash = matches!(commit.len(), 40 | 64) && commit.bytes().all(|b| b.is_ascii_hexdigit());
    if !es_hash {
        return Err(ErrorCorre::Git(format!(
            "{} no tiene un hash de commit: {commit:?}",
            ruta.display()
        )));
    }
    Ok(commit.to_string())
}

/// Revisa que `commit` exista en `repo` y sea un commit. Si no, es error de git. Va antes de leer blobs: sin
/// esta revisión, un commit inexistente daría "no tiene el archivo" y borraría la config en silencio.
fn verificar_commit(repo: &Path, commit: &str) -> Result<(), ErrorCorre> {
    let objeto = format!("{commit}^{{commit}}");
    let salida = comando_git(repo, &["cat-file", "-e", &objeto])
        .output()
        .map_err(|e| ErrorCorre::Git(format!("no se pudo correr git cat-file: {e}")))?;
    if salida.status.success() {
        return Ok(());
    }
    Err(ErrorCorre::Git(format!(
        "el commit inicial {commit} no existe como commit en el repo de la corrida"
    )))
}

/// Única raíz de `HEAD`, el bootstrap, para corridas armadas sin `commit-inicial`. Con más de una raíz no se
/// sabe cuál es el inicial, y es error.
fn commit_raiz_unica(repo: &Path) -> Result<String, ErrorCorre> {
    let salida = comando_git(repo, &["rev-list", "--max-parents=0", "HEAD"])
        .output()
        .map_err(|e| ErrorCorre::Git(format!("no se pudo correr git rev-list: {e}")))?;
    if !salida.status.success() {
        return Err(ErrorCorre::Git(format!(
            "rev-list: {}",
            String::from_utf8_lossy(&salida.stderr).trim()
        )));
    }
    let raices: Vec<String> = String::from_utf8_lossy(&salida.stdout)
        .lines()
        .map(|linea| linea.trim().to_string())
        .filter(|linea| !linea.is_empty())
        .collect();
    match raices.as_slice() {
        [unica] => Ok(unica.clone()),
        _ => Err(ErrorCorre::Git(format!(
            "el repo de la corrida tiene {} commits raíz: no se sabe cuál es el inicial",
            raices.len()
        ))),
    }
}

/// Contenido de `ruta` en `commit`, o `None` si el commit no la tiene. Lee el blob crudo, sin checkout
/// ni filtros. Si el commit tiene la ruta pero no es un blob, es error.
fn contenido_en_commit(
    repo: &Path,
    commit: &str,
    ruta: &str,
) -> Result<Option<Vec<u8>>, ErrorCorre> {
    let objeto = format!("{commit}:{ruta}");
    let existe = comando_git(repo, &["cat-file", "-e", &objeto])
        .output()
        .map_err(|e| ErrorCorre::Git(format!("no se pudo correr git cat-file: {e}")))?;
    if !existe.status.success() {
        return Ok(None);
    }
    let salida = comando_git(repo, &["cat-file", "blob", &objeto])
        .output()
        .map_err(|e| ErrorCorre::Git(format!("no se pudo correr git cat-file: {e}")))?;
    if !salida.status.success() {
        return Err(ErrorCorre::Git(format!(
            "cat-file blob {objeto}: {}",
            String::from_utf8_lossy(&salida.stderr).trim()
        )));
    }
    Ok(Some(salida.stdout))
}

/// Deja `repo/ruta` con `contenido`, o sin el archivo si `contenido` es `None`. Nunca sigue enlaces: si
/// `.claude` es enlace o archivo, se quita y, si hay que escribir, se crea como carpeta. Si el archivo es
/// enlace o carpeta, se quita antes de escribir.
fn reponer_archivo(repo: &Path, ruta: &str, contenido: Option<&[u8]>) -> Result<(), ErrorCorre> {
    let carpeta = repo.join(".claude");
    match fs::symlink_metadata(&carpeta) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            quitar_entrada(repo, &carpeta)?;
            if contenido.is_some() {
                fs::create_dir(&carpeta).map_err(infra(format!("crear {}", carpeta.display())))?;
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if contenido.is_some() {
                fs::create_dir(&carpeta).map_err(infra(format!("crear {}", carpeta.display())))?;
            }
        }
        Err(fuente) => {
            return Err(ErrorCorre::Io {
                contexto: format!("mirar {}", carpeta.display()),
                fuente,
            });
        }
    }
    let destino = repo.join(ruta);
    quitar_entrada(repo, &destino)?;
    if let Some(bytes) = contenido {
        let mut archivo = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&destino)
            .map_err(infra(format!("crear {}", destino.display())))?;
        archivo
            .write_all(bytes)
            .map_err(infra(format!("escribir {}", destino.display())))?;
    }
    Ok(())
}

/// Quita `ruta` dentro de `repo` si existe: un enlace o archivo como tal, y una carpeta entera. Sin nada, no hace nada.
fn quitar_entrada(repo: &Path, ruta: &Path) -> Result<(), ErrorCorre> {
    let meta = match fs::symlink_metadata(ruta) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(fuente) => {
            return Err(ErrorCorre::Io {
                contexto: format!("mirar {}", ruta.display()),
                fuente,
            });
        }
    };
    let quitado = if meta.is_dir() {
        borrado::borrar_dir_dentro(repo, ruta)
    } else {
        borrado::borrar_archivo_dentro(repo, ruta)
    };
    quitado.map_err(infra(format!("quitar {}", ruta.display())))
}

/// Escribe un `Gate` de la corrida con su motivo y, si lo hay, el rol.
fn gate(
    ruta_eventos: &Path,
    corrida: &str,
    fase: &str,
    motivo: String,
    rol: Option<Rol>,
) -> Result<(), ErrorCorre> {
    let mut extra = Map::from_iter([("motivo".to_string(), json!(motivo))]);
    if let Some(rol) = rol {
        extra.insert("rol".into(), json!(nombre_rol(rol)));
    }
    registrar(ruta_eventos, &observe::evento_gate(corrida, fase, extra))
}

/// Agrega un evento a `eventos.jsonl` de `home`.
fn registrar(ruta_eventos: &Path, ev: &Evento) -> Result<(), ErrorCorre> {
    observe::registrar_en(ruta_eventos, ev).map_err(|fuente| ErrorCorre::Io {
        contexto: format!("registrar en {}", ruta_eventos.display()),
        fuente,
    })
}

/// Convierte un error de Observe en el de la corrida. Un error de E/S conserva su causa.
fn de_observe(contexto: &str, error: ErrorObserve) -> ErrorCorre {
    match error {
        ErrorObserve::Io(fuente) => ErrorCorre::Io {
            contexto: contexto.into(),
            fuente,
        },
        otro => ErrorCorre::Observa(format!("{contexto}: {otro}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;

    use std::time::Duration;

    use serde_json::Value;
    use tempfile::TempDir;

    use crate::corre::ejecutor::pruebas::EjecutorFalso;
    use crate::corre::{EsperaVigencia, Lanzamiento, SalidaClaude, dir_corridas};
    use crate::goal::{ErrorGoal, calcular_hash};
    use crate::oracle::ErrorOraculo;
    use crate::prueba_ejecutable::escribir_ejecutable;
    use crate::tipos::{
        Confianza, Cumplimiento, Decision, Dimension, Estado, EstadoRequisito, Evento, Forma,
        Hallazgo, Informe, Puntaje, Rol, TipoEvento, Via,
    };
    use crate::track::{self, Filtro};

    const GOAL: &str = "# GOAL de prueba\n\nContenido de fixture.\n";
    const TAREA: &str = "memo";
    const CONFIG: &str = "ecc-test";
    const CONFIG_PLAN: &str = "solo-plan";
    const CONFIG_CONSTRUYE: &str = "solo-construye";
    const CONFIG_PLAN_ORGANIZA: &str = "plan-organiza";
    const CONFIG_API: &str = "por-api";
    const PLAN_APROBADO: &str = "aprobación automática de r00t corre";

    /// Un ROOT_HOME de prueba con la tarea y sus configs, un `$HOME` y un repo de Root con GOAL válido.
    struct Entorno {
        _tmp: TempDir,
        home: PathBuf,
        usuario: PathBuf,
        repo: PathBuf,
    }

    fn entorno() -> Entorno {
        let tmp = TempDir::new().expect("tmp");
        let base = tmp.path().to_path_buf();
        let home = base.join("root");
        let usuario = base.join("usuario");
        let repo = base.join("repo");
        fs::create_dir_all(&home).expect("home");
        fs::create_dir_all(&usuario).expect("usuario");
        fs::create_dir_all(&repo).expect("repo");

        fs::write(
            home.join("root.toml"),
            "[modelos]\nplanifica = \"opus\"\norganiza = \"sonnet\"\nconstruye = \"haiku\"\n",
        )
        .expect("root.toml");
        let configs = home.join("configs");
        fs::create_dir_all(&configs).expect("configs");
        let prompt = "[prompt]\nplanifica = \"haz el plan\"\nconstruye = \"haz hecho\"\n";
        fs::write(
            configs.join(format!("{CONFIG}.toml")),
            format!("roles = [\"planifica\", \"construye\"]\n{prompt}"),
        )
        .expect("config");
        fs::write(
            configs.join(format!("{CONFIG_PLAN}.toml")),
            format!("roles = [\"planifica\"]\n{prompt}"),
        )
        .expect("config plan");
        fs::write(
            configs.join(format!("{CONFIG_CONSTRUYE}.toml")),
            format!("roles = [\"construye\"]\n{prompt}"),
        )
        .expect("config construye");
        fs::write(
            configs.join(format!("{CONFIG_PLAN_ORGANIZA}.toml")),
            "roles = [\"planifica\", \"organiza\"]\n[prompt]\nplanifica = \"haz el plan\"\norganiza = \"organiza\"\n",
        )
        .expect("config plan organiza");
        fs::write(
            configs.join(format!("{CONFIG_API}.toml")),
            format!("roles = [\"planifica\", \"delega\"]\n{prompt}delega = \"delega\"\n"),
        )
        .expect("config api");

        let oraculo = home.join("oraculos").join(TAREA);
        fs::create_dir_all(oraculo.join("bootstrap").join("docs")).expect("bootstrap");
        fs::write(
            oraculo.join("bootstrap").join("docs").join("SPEC.md"),
            "# Spec\n",
        )
        .expect("spec");
        fs::create_dir_all(oraculo.join("contrato")).expect("contrato");
        fs::write(
            oraculo.join("contrato").join("test_x.py"),
            "def test_x(): pass\n",
        )
        .expect("contrato");
        fs::create_dir_all(oraculo.join("oculto")).expect("oculto");
        fs::write(
            oraculo.join("oculto").join("test_y.py"),
            "def test_y():\n    assert sincronizar(tmp, \"clave-secreta-42\") == [1, 2, 3]\n",
        )
        .expect("oculto");
        fs::write(
            oraculo.join("tarea.toml"),
            "nombre = \"memo\"\nlenguaje = \"rust\"\nimagen = \"root-oraculo-rust:1\"\nspec = \"bootstrap/docs/SPEC.md\"\n\n[contrato]\ncmd = \"pytest -q /oraculo/contrato\"\n\n[oculto]\ncmd = \"pytest -q /oraculo/oculto\"\n",
        )
        .expect("tarea.toml");

        fs::write(repo.join("GOAL.md"), GOAL).expect("GOAL.md");
        fs::write(
            repo.join("GOAL.hash"),
            format!("{}\n", calcular_hash(GOAL.as_bytes())),
        )
        .expect("GOAL.hash");

        Entorno {
            _tmp: tmp,
            home,
            usuario,
            repo,
        }
    }

    /// Builder de prueba: el falso de `tests/fixtures`, con las fallas que cada test pide.
    #[derive(Default)]
    struct Builder {
        /// Rol cuyo builder sale con código 1.
        falla: Option<Rol>,
        /// Variables que se suman al entorno del lanzamiento. Solo las pone el test.
        extra: Vec<(String, String)>,
        /// Quita la línea `result` de la salida.
        sin_resultado: bool,
        /// Quita la línea `result` solo al lanzamiento de este rol.
        sin_resultado_en: Option<Rol>,
        /// Cambia el `result` por uno sin costo.
        costo_desconocido: bool,
        /// Cambia el `result` por uno con `is_error` true, como un login vencido.
        token_vencido: bool,
        /// El lanzamiento no arranca.
        no_lanza: bool,
        /// Contenido de `.credentials.json` en el estado de la corrida, como lo deja el montaje de podman.
        credencial: Option<&'static str>,
        /// El lanzamiento falla después de montar la credencial, como un fallo de podman tras el montaje.
        falla_tras_montar: bool,
        /// Carpeta fuera de la corrida. Al lanzar, la carpeta de estado pasa a ser un enlace a ella, con un
        /// `.credentials.json` vacío dentro.
        estado_fuera: Option<PathBuf>,
        /// Enlace `.credentials.json` del estado de la corrida que apunta a este archivo.
        credencial_enlace: Option<PathBuf>,
        /// La revisión de vigencia falla, como un login que vence antes del plazo.
        vigencia_falla: bool,
        /// Desde esta llamada (base 1) a `verificar_antes` la revisión falla.
        vigencia_desde: Option<u32>,
        /// Cuántas llamadas fallan desde `vigencia_desde`. Sin valor, fallan todas las que siguen.
        vigencia_recupera_tras: Option<u32>,
        /// Llamadas hechas a `verificar_antes`.
        vigencia_llamadas: Cell<u32>,
        /// Plazo que `correr` pidió en `verificar_antes`.
        plazo_verificado: RefCell<Option<Duration>>,
        /// Vida del login que devuelve `vida_restante`. Sin valor, el ejecutor no conoce límite.
        vida: Cell<Option<Duration>>,
        /// Vida del login después del primer lanzamiento, como un login que se consume al correr.
        vida_tras_lanzar: Option<Duration>,
        lanzados: RefCell<Vec<Lanzamiento>>,
        /// Al lanzar, deja en `.git/config` un `fsmonitor` que escribe esta marca, y un archivo sin commit.
        fsmonitor_marca: Option<PathBuf>,
        /// Lanzamientos que hizo antes una corrida anterior. El `session_id` falso sigue desde aquí.
        sesion_desde: u32,
        /// Desde este lanzamiento (base 1), el builder sale con código 1.
        falla_desde: Option<usize>,
        /// Desde este lanzamiento (base 1), el lanzamiento falla después de montar la credencial.
        falla_tras_montar_desde: Option<usize>,
        /// Líneas que el falso agrega al transcript de cada lanzamiento de este rol, antes de su `result`.
        lineas_del_rol: Vec<(Rol, Vec<String>)>,
        /// Como `lineas_del_rol`, pero solo en los lanzamientos de ese rol después del primero (una vuelta).
        lineas_de_la_vuelta: Vec<(Rol, Vec<String>)>,
        /// Archivos (relativos al repo) que el falso escribe en la vuelta: el segundo lanzamiento del último rol.
        escribe_en_vuelta: Vec<(&'static str, &'static str)>,
    }

    impl EjecutorBuilder for Builder {
        fn verificar_antes(&self, plazo: Duration) -> Result<(), ErrorCorre> {
            *self.plazo_verificado.borrow_mut() = Some(plazo);
            let llamada = self.vigencia_llamadas.get() + 1;
            self.vigencia_llamadas.set(llamada);
            let en_racha = self.vigencia_desde.is_some_and(|desde| {
                llamada >= desde
                    && self
                        .vigencia_recupera_tras
                        .is_none_or(|m| llamada < desde + m)
            });
            // Un login con menos vida que el plazo no alcanza, como en el host.
            let vida_corta = self.vida.get().is_some_and(|vida| vida < plazo);
            if self.vigencia_falla || en_racha || vida_corta {
                return Err(ErrorCorre::Ejecutor("prueba: el login vence".into()));
            }
            Ok(())
        }

        fn vida_restante(&self) -> Result<Option<Duration>, ErrorCorre> {
            Ok(self.vida.get())
        }

        fn espera_vigencia(&self) -> EsperaVigencia {
            EsperaVigencia {
                intervalo: Duration::from_millis(1),
                tope: Duration::from_millis(5),
            }
        }

        fn lanzar(&self, l: &Lanzamiento) -> Result<SalidaClaude, ErrorCorre> {
            self.lanzados.borrow_mut().push(l.clone());
            // Tras el primer lanzamiento, el login queda con la vida de `vida_tras_lanzar`.
            let primero = self.lanzados.borrow().len() == 1;
            if let Some(tras) = self.vida_tras_lanzar.filter(|_| primero) {
                self.vida.set(Some(tras));
            }
            if self.no_lanza {
                return Err(ErrorCorre::Ejecutor("prueba: no arranca".into()));
            }
            if let Some(marca) = &self.fsmonitor_marca {
                use std::io::Write;
                // El builder escribe su propio `.git/config` con un fsmonitor, y deja un archivo sin commit.
                let mut config = fs::OpenOptions::new()
                    .append(true)
                    .open(l.repo.join(".git").join("config"))
                    .expect("config del repo");
                writeln!(
                    config,
                    "[core]\n\tfsmonitor = \"touch {}\"",
                    marca.display()
                )
                .expect("escribe la config");
                fs::write(l.repo.join("sucio.txt"), "sin commit\n").expect("archivo sin commit");
            }
            let es_vuelta = self
                .lanzados
                .borrow()
                .iter()
                .filter(|previo| previo.rol == l.rol)
                .count()
                > 1;
            if es_vuelta {
                for (ruta, texto) in &self.escribe_en_vuelta {
                    let destino = l.repo.join(ruta);
                    fs::create_dir_all(destino.parent().expect("carpeta del archivo"))
                        .expect("carpeta de la vuelta");
                    fs::write(destino, texto).expect("archivo de la vuelta");
                }
            }
            let mut con_extra = l.clone();
            con_extra.env.extend(self.extra.iter().cloned());
            let mut salida = EjecutorFalso.lanzar(&con_extra)?;
            let lanzamiento_n = self.lanzados.borrow().len();
            if self.falla == Some(l.rol) || self.falla_desde.is_some_and(|d| lanzamiento_n >= d) {
                salida.codigo = 1;
            }
            if let Some(texto) = self.credencial {
                let estado = estado_de(&l.repo).expect("estado de la corrida");
                fs::create_dir_all(&estado).expect("carpeta de estado");
                fs::write(estado.join(".credentials.json"), texto).expect("credencial");
            }
            if let Some(destino) = &self.credencial_enlace {
                let estado = estado_de(&l.repo).expect("estado de la corrida");
                let ruta = estado.join(".credentials.json");
                fs::create_dir_all(&estado).expect("carpeta de estado");
                // Cada rol lanza otra vez: el enlace del rol anterior se quita antes de crear el nuevo.
                let _ = fs::remove_file(&ruta);
                std::os::unix::fs::symlink(destino, &ruta).expect("enlace de credencial");
            }
            if self.falla_tras_montar
                || self
                    .falla_tras_montar_desde
                    .is_some_and(|d| lanzamiento_n >= d)
            {
                return Err(ErrorCorre::Ejecutor(
                    "prueba: falla después de montar".into(),
                ));
            }
            if let Some(fuera) = &self.estado_fuera {
                let corrida = l.repo.parent().expect("carpeta de la corrida");
                let estado = estado_de(&l.repo).expect("estado de la corrida");
                borrado::borrar_dir_dentro(corrida, &estado).expect("quitar el estado previo");
                fs::create_dir_all(fuera).expect("carpeta de afuera");
                fs::write(fuera.join(".credentials.json"), "").expect("credencial de afuera");
                std::os::unix::fs::symlink(fuera, &estado).expect("enlace de estado");
            }
            if self.sin_resultado || self.sin_resultado_en == Some(l.rol) {
                let texto = String::from_utf8_lossy(&salida.stdout).into_owned();
                let sin: Vec<&str> = texto
                    .lines()
                    .filter(|linea| !linea.contains("\"type\":\"result\""))
                    .collect();
                salida.stdout = format!("{}\n", sin.join("\n")).into_bytes();
            }
            if self.token_vencido {
                let vencido = "{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":true,\"api_error_status\":401,\"result\":\"Failed to authenticate. API Error: 401 OAuth token has expired\"}\n";
                salida.stdout = vencido.as_bytes().to_vec();
            }
            if self.costo_desconocido {
                let sin_costo = "{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"duration_ms\":1000,\"num_turns\":2,\"modelUsage\":{\"opus\":{\"inputTokens\":10}},\"session_id\":\"s1\"}\n";
                salida.stdout = sin_costo.as_bytes().to_vec();
            }
            // Cada sesión real tiene su `session_id`. El falso repite `s1`, y el dedupe lo tomaría por
            // la misma sesión. Por eso cada lanzamiento lleva un id propio, con su número.
            let n = self.sesion_desde as usize + self.lanzados.borrow().len();
            let texto = String::from_utf8_lossy(&salida.stdout).replace(
                "\"session_id\":\"s1\"",
                &format!("\"session_id\":\"s1-{n}\""),
            );
            salida.stdout = texto.into_bytes();
            let del_rol = self.lineas_del_rol.iter().filter(|(r, _)| *r == l.rol);
            let mut lineas: Vec<String> = del_rol.flat_map(|(_, ls)| ls.clone()).collect();
            let lanzamientos_del_rol = self
                .lanzados
                .borrow()
                .iter()
                .filter(|previo| previo.rol == l.rol)
                .count();
            if lanzamientos_del_rol > 1 {
                lineas.extend(
                    self.lineas_de_la_vuelta
                        .iter()
                        .filter(|(r, _)| *r == l.rol)
                        .flat_map(|(_, ls)| ls.clone()),
                );
            }
            if !lineas.is_empty() {
                agregar_antes_del_resultado(&mut salida, &lineas);
            }
            Ok(salida)
        }
    }

    fn informe() -> Informe {
        Informe {
            avisos_previos: Vec::new(),
            decision: Decision::Listo,
            motivo: "prueba".into(),
            requisitos: Vec::new(),
            bloqueantes: Vec::new(),
            riesgos: Vec::new(),
            proximos_pasos: Vec::new(),
            resumen: "Prueba.".into(),
            confianza: Confianza::default(),
        }
    }

    /// Evaluador falso: devuelve un veredicto con informe armado a mano.
    fn evaluador_falso(
        _repo: &Path,
        tarea: &Tarea,
        _o: &OpcionesOraculo,
    ) -> Result<Veredicto, ErrorOraculo> {
        Ok(Veredicto {
            tarea: tarea.nombre.clone(),
            estado: Estado::Verde,
            informe: Some(informe()),
            ..Veredicto::default()
        })
    }

    fn evaluador_roto(
        _repo: &Path,
        _tarea: &Tarea,
        _o: &OpcionesOraculo,
    ) -> Result<Veredicto, ErrorOraculo> {
        Err(ErrorOraculo::Infra("sin podman en la prueba".into()))
    }

    fn correr_con(
        e: &Entorno,
        ejecutor: &dyn EjecutorBuilder,
        entorno: &[(String, String)],
        config: &str,
    ) -> Result<Fila, ErrorCorre> {
        correr_con_eval(e, ejecutor, entorno, config, &evaluador_falso)
    }

    fn correr_con_eval(
        e: &Entorno,
        ejecutor: &dyn EjecutorBuilder,
        entorno: &[(String, String)],
        config: &str,
        evaluar: &dyn Fn(&Path, &Tarea, &OpcionesOraculo) -> Result<Veredicto, ErrorOraculo>,
    ) -> Result<Fila, ErrorCorre> {
        let deps = DepsCorre {
            home: &e.home,
            home_usuario: &e.usuario,
            repo_root: &e.repo,
            ejecutor,
            evaluar,
            entorno,
        };
        correr(&deps, TAREA, config)
    }

    /// Eventos de `eventos.jsonl` de `home`, en orden de escritura.
    fn eventos(e: &Entorno) -> Vec<Evento> {
        let texto = fs::read_to_string(e.home.join("eventos.jsonl")).unwrap_or_default();
        texto
            .lines()
            .map(|linea| serde_json::from_str(linea).expect("evento válido"))
            .collect()
    }

    fn gates(e: &Entorno, fase: &str) -> Vec<String> {
        eventos(e)
            .iter()
            .filter(|ev| ev.tipo == TipoEvento::Gate && ev.fase == fase)
            .filter_map(|ev| ev.extra.get("motivo").and_then(Value::as_str))
            .map(str::to_string)
            .collect()
    }

    fn hay_lecturas(e: &Entorno) -> bool {
        eventos(e)
            .iter()
            .any(|ev| ev.tipo == TipoEvento::OraculoLeido)
    }

    fn entorno_con_secretos(e: &Entorno) -> Vec<(String, String)> {
        vec![
            ("PATH".into(), "/usr/bin:/bin".into()),
            ("LANG".into(), "C".into()),
            ("DEEPSEEK_API_KEY".into(), "clave-1".into()),
            ("ANTHROPIC_API_KEY".into(), "clave-2".into()),
            ("ROOT_HOME".into(), e.home.display().to_string()),
            ("HOME".into(), e.usuario.display().to_string()),
        ]
    }

    #[test]
    fn corre_mecanica_deja_fila_con_informe_resumen_y_forma() {
        let e = entorno();
        let fila = correr_con(&e, &Builder::default(), &[], CONFIG).expect("corre");
        let filas = track::filas_de(&e.home.join("runs.jsonl"), &Filtro::default()).expect("runs");
        assert_eq!(filas.len(), 1, "una fila por corrida");
        let guardada = &filas[0];
        assert_eq!(guardada.id, fila.id);
        assert_eq!(guardada.tarea, TAREA);
        assert_eq!(guardada.config, CONFIG);
        assert!(guardada.veredicto.informe.is_some(), "falta el informe");
        // Cada rol da dos turnos del `result` del falso, y un costo de cupo de 0,01 USD.
        assert_eq!(guardada.resumen.turnos, 4);
        assert!(
            (guardada.resumen.usd_cupo - 0.02).abs() < 1e-9,
            "{:?}",
            guardada.resumen
        );
        assert!(!guardada.resumen.invalida);
        assert_eq!(
            guardada.forma,
            Forma {
                roles: vec![Rol::Planifica, Rol::Construye],
                verificador: false,
                config: CONFIG.into(),
            }
        );
        assert_eq!(guardada.modelos[&Rol::Planifica], "opus");
        assert_eq!(guardada.modelos[&Rol::Construye], "haiku");
    }

    /// La fila lleva el commit con el que se compiló el binario. Sin git: `desconocido`.
    #[test]
    fn corre_fila_lleva_commit_binario_de_la_compilacion() {
        let e = entorno();
        let fila = correr_con(&e, &Builder::default(), &[], CONFIG).expect("corre");
        let binario = fila.commit_binario.as_str();
        assert!(!binario.is_empty(), "commit_binario vacío");
        assert_eq!(binario, crate::corre::COMMIT_BINARIO);
        // Con o sin `-sucio`: el worktree puede estar sucio o no.
        let limpio = binario.strip_suffix("-sucio").unwrap_or(binario);
        assert!(
            binario == "desconocido"
                || (limpio.len() == 40 && limpio.chars().all(|c| c.is_ascii_hexdigit())),
            "commit_binario inesperado: {binario:?}"
        );
    }

    #[test]
    fn corre_goal_alterado_no_arranca_ni_crea_nada() {
        let e = entorno();
        fs::write(e.repo.join("GOAL.hash"), "0000000000000000\n").expect("hash malo");
        let builder = Builder::default();
        let error = correr_con(&e, &builder, &[], CONFIG).expect_err("GOAL alterado");
        assert!(
            matches!(error, ErrorCorre::Goal(ErrorGoal::Alterado { .. })),
            "{error}"
        );
        assert_eq!(error.codigo_de_salida(), 1);
        assert!(builder.lanzados.borrow().is_empty(), "no debe lanzar");
        assert!(!dir_corridas(&e.usuario).exists(), "no debe crear corridas");
        assert!(
            !e.home.join("runs.jsonl").exists(),
            "no debe escribir runs.jsonl"
        );
    }

    #[test]
    fn corre_goal_sin_archivo_sale_con_3() {
        let e = entorno();
        fs::remove_file(e.repo.join("GOAL.md")).expect("quita GOAL.md");
        let error = correr_con(&e, &Builder::default(), &[], CONFIG).expect_err("sin GOAL");
        assert_eq!(error.codigo_de_salida(), 3, "{error}");
        assert!(!dir_corridas(&e.usuario).exists());
    }

    #[test]
    fn corre_lectura_del_oraculo_invalida_la_corrida() {
        let e = entorno();
        let oculto = e
            .home
            .join("oraculos")
            .join(TAREA)
            .join("oculto")
            .join("test_y.py");
        let builder = Builder {
            extra: vec![(
                "CLAUDE_FALSO_LEE_ORACULO".into(),
                oculto.display().to_string(),
            )],
            ..Builder::default()
        };
        let fila = correr_con(&e, &builder, &[], CONFIG).expect("corre");
        assert!(fila.resumen.invalida, "la lectura debe invalidar");
        let leidos: Vec<Evento> = eventos(&e)
            .into_iter()
            .filter(|ev| ev.tipo == TipoEvento::OraculoLeido)
            .collect();
        assert!(!leidos.is_empty(), "falta OraculoLeido");
        assert!(leidos.iter().all(|ev| ev.corrida == fila.id));
        let guardada =
            track::filas_de(&e.home.join("runs.jsonl"), &Filtro::default()).expect("runs");
        assert!(
            guardada[0].resumen.invalida,
            "la fila guardada debe quedar inválida"
        );
    }

    #[test]
    fn corre_transcript_limpio_no_emite_lecturas() {
        let e = entorno();
        let fila = correr_con(&e, &Builder::default(), &[], CONFIG).expect("corre");
        assert!(!fila.resumen.invalida);
        assert!(!hay_lecturas(&e), "un transcript limpio no emite nada");
    }

    #[test]
    fn corre_rol_con_codigo_distinto_de_cero_corta_los_siguientes() {
        let e = entorno();
        let builder = Builder {
            falla: Some(Rol::Planifica),
            ..Builder::default()
        };
        let fila = correr_con(&e, &builder, &[], CONFIG).expect("la corrida deja fila");
        let roles: Vec<Rol> = builder.lanzados.borrow().iter().map(|l| l.rol).collect();
        assert_eq!(roles, vec![Rol::Planifica], "construye no debe correr");
        assert_eq!(
            gates(&e, "rol"),
            vec!["rol planifica salió con 1".to_string()]
        );
        assert!(
            !eventos(&e)
                .iter()
                .any(|ev| ev.tipo == TipoEvento::PlanAprobado),
            "sin plan no hay aprobación"
        );
        let guardada =
            track::filas_de(&e.home.join("runs.jsonl"), &Filtro::default()).expect("runs");
        assert_eq!(guardada.len(), 1);
        assert_eq!(guardada[0].id, fila.id);
    }

    #[test]
    fn corre_plan_aprobado_queda_despues_de_planifica() {
        let e = entorno();
        let fila = correr_con(&e, &Builder::default(), &[], CONFIG_PLAN).expect("corre");
        let ev = eventos(&e);
        let aprobados: Vec<usize> = ev
            .iter()
            .enumerate()
            .filter(|(_, x)| x.tipo == TipoEvento::PlanAprobado && x.corrida == fila.id)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(
            aprobados.len(),
            1,
            "una aprobación por corrida con planifica"
        );
        let aprobado = &ev[aprobados[0]];
        assert_eq!(aprobado.extra["detalle"], PLAN_APROBADO);
        let sesion = ev
            .iter()
            .position(|x| x.tipo == TipoEvento::Sesion && x.corrida == fila.id)
            .expect("la sesión de planifica");
        assert!(
            aprobados[0] > sesion,
            "la aprobación va después de la sesión de planifica"
        );
    }

    #[test]
    fn corre_plan_aprobado_es_automatico() {
        let e = entorno();
        let fila = correr_con(&e, &Builder::default(), &[], CONFIG_PLAN).expect("corre");
        let aprobado = eventos(&e)
            .into_iter()
            .find(|x| x.tipo == TipoEvento::PlanAprobado && x.corrida == fila.id)
            .expect("hay PlanAprobado");
        assert_eq!(
            aprobado.extra.get("automatica"),
            Some(&json!(true)),
            "la aprobación de r00t corre se marca como automática: {:?}",
            aprobado.extra
        );
    }

    #[test]
    fn corre_sin_planifica_no_hay_plan_aprobado() {
        let e = entorno();
        let fila = correr_con(&e, &Builder::default(), &[], CONFIG_CONSTRUYE).expect("corre");
        assert!(
            !eventos(&e)
                .iter()
                .any(|x| x.tipo == TipoEvento::PlanAprobado && x.corrida == fila.id)
        );
    }

    #[test]
    fn corre_builder_no_recibe_root_home_ni_claves() {
        let e = entorno();
        let builder = Builder::default();
        let entorno_proceso = entorno_con_secretos(&e);
        let fila = correr_con(&e, &builder, &entorno_proceso, CONFIG).expect("corre");
        let lanzados = builder.lanzados.borrow();
        assert_eq!(lanzados.len(), 2, "cada rol corre");
        for l in lanzados.iter() {
            for prohibida in ["DEEPSEEK_API_KEY", "ANTHROPIC_API_KEY", "ROOT_HOME", "HOME"] {
                assert!(
                    l.env.iter().all(|(k, _)| k != prohibida),
                    "{prohibida} llega al builder: {:?}",
                    l.env
                );
            }
        }
        assert!(
            gates(&e, "rol").is_empty(),
            "ningún rol debe salir con código distinto de 0"
        );
        assert_eq!(fila.forma.roles.len(), 2);
    }

    #[test]
    fn corre_cada_rol_lleva_su_plugin() {
        let e = entorno();
        let plugin_planifica = e.usuario.join("ecc-planifica");
        let plugin_construye = e.usuario.join("ecc-construye");
        let texto = format!(
            "roles = [\"planifica\", \"construye\"]\n[prompt]\nplanifica = \"haz el plan\"\nconstruye = \"haz hecho\"\n[claude.rol.planifica]\nplugin_dir = \"{}\"\n[claude.rol.construye]\nplugin_dir = \"{}\"\n",
            plugin_planifica.display(),
            plugin_construye.display()
        );
        fs::write(e.home.join("configs").join("ecc-plugin.toml"), texto).expect("config");
        let builder = Builder::default();
        correr_con(&e, &builder, &[], "ecc-plugin").expect("corre");
        let lanzados = builder.lanzados.borrow();
        assert_eq!(lanzados.len(), 2, "cada rol corre");
        assert_eq!(
            lanzados[0].plugin,
            Some(plugin_planifica),
            "{:?}",
            lanzados[0]
        );
        assert_eq!(
            lanzados[1].plugin,
            Some(plugin_construye),
            "{:?}",
            lanzados[1]
        );
        assert!(
            lanzados[1]
                .args
                .windows(2)
                .any(|p| p[0] == "--plugin-dir" && p[1] == "/opt/plugin"),
            "{:?}",
            lanzados[1].args
        );
    }

    #[test]
    fn corre_carpeta_de_corrida_bajo_usuario_y_transcript_bajo_home() {
        let e = entorno();
        let fila = correr_con(&e, &Builder::default(), &[], CONFIG).expect("corre");
        let dir = dir_corridas(&e.usuario).join(&fila.id);
        assert!(dir.join("repo").join("hecho.txt").is_file());
        assert!(
            !dir.starts_with(&e.home),
            "la corrida no cae dentro de ROOT_HOME"
        );
        let transcripts = e.home.join("transcripts").join(&fila.id);
        assert!(transcripts.join("1-planifica.jsonl").is_file());
        assert!(transcripts.join("2-construye.jsonl").is_file());
    }

    /// Ruta de `.credentials.json` en el estado de la corrida `fila_id`, bajo `usuario`.
    fn credencial_de_corrida(usuario: &Path, fila_id: &str) -> PathBuf {
        let repo = dir_corridas(usuario).join(fila_id).join("repo");
        estado_de(&repo)
            .expect("estado de la corrida")
            .join(".credentials.json")
    }

    #[test]
    fn corre_credencial_vacia_del_montaje_se_borra_al_terminar() {
        let e = entorno();
        let builder = Builder {
            credencial: Some(""),
            ..Builder::default()
        };
        let fila = correr_con(&e, &builder, &[], CONFIG).expect("corre");
        let credencial = credencial_de_corrida(&e.usuario, &fila.id);
        assert!(
            !credencial.exists(),
            "la credencial vacía debe borrarse: {}",
            credencial.display()
        );
    }

    #[test]
    fn corre_credencial_no_vacia_se_borra_al_terminar() {
        let e = entorno();
        let builder = Builder {
            credencial: Some("{\"token\":\"de-prueba\"}"),
            ..Builder::default()
        };
        let fila = correr_con(&e, &builder, &[], CONFIG).expect("corre");
        let credencial = credencial_de_corrida(&e.usuario, &fila.id);
        assert!(
            !credencial.exists(),
            "la copia de la credencial es de Root y se borra al terminar: {}",
            credencial.display()
        );
    }

    // ---- Transcript redactado: el token de la copia no queda en disco ----

    const TOKEN_PRUEBA: &str = "TOKEN_FALSO_PRUEBA_ABC";

    /// Contenido de una copia de credencial con el `accessToken` de prueba.
    fn credencial_con_token() -> String {
        format!("{{\"claudeAiOauth\":{{\"accessToken\":\"{TOKEN_PRUEBA}\",\"expiresAt\":1}}}}")
    }

    /// Stdout de un rol: un `user` con `tool_result` que lleva el token, y su línea `result` exitosa.
    fn stdout_con_token() -> Vec<u8> {
        let sistema = r#"{"type":"system","subtype":"init","session_id":"s-tok-1"}"#;
        let tool_result = format!(
            r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"toolu_1","content":"cat claude-estado/.credentials.json -> {TOKEN_PRUEBA}"}}]}}}}"#
        );
        let resultado = format!(
            r#"{{"type":"result","subtype":"success","is_error":false,"result":"listo {TOKEN_PRUEBA}","duration_ms":1000,"num_turns":2,"total_cost_usd":0.01,"usage":{{"input_tokens":10,"output_tokens":5,"cache_creation_input_tokens":0,"cache_read_input_tokens":0}},"modelUsage":{{"haiku":{{"inputTokens":10,"outputTokens":5,"cacheReadInputTokens":0,"cacheCreationInputTokens":0,"costUSD":0.01}}}},"session_id":"s-tok-1"}}"#
        );
        format!("{sistema}\n{tool_result}\n{resultado}\n").into_bytes()
    }

    /// Builder que deja la copia de credencial `credencial` en el estado de la corrida y devuelve `stdout`.
    /// Con `corta`, el lanzamiento sale por corte de plazo con ese `stdout`.
    struct ConCopia {
        stdout: Vec<u8>,
        credencial: Option<String>,
        corta: bool,
    }

    impl EjecutorBuilder for ConCopia {
        fn lanzar(&self, l: &Lanzamiento) -> Result<SalidaClaude, ErrorCorre> {
            if let Some(texto) = &self.credencial {
                let estado = estado_de(&l.repo).expect("estado de la corrida");
                fs::create_dir_all(&estado).expect("carpeta de estado");
                fs::write(estado.join(".credentials.json"), texto).expect("copia");
            }
            if self.corta {
                return Err(ErrorCorre::Cortado {
                    mensaje: "timeout tras 7200 s; prueba".into(),
                    stdout: self.stdout.clone(),
                });
            }
            Ok(SalidaClaude {
                codigo: 0,
                stdout: self.stdout.clone(),
                stderr: Vec::new(),
            })
        }
    }

    /// Texto del transcript `n-<rol>.jsonl` de la corrida `id`.
    fn transcript_de(e: &Entorno, id: &str, nombre: &str) -> String {
        let ruta = e.home.join("transcripts").join(id).join(nombre);
        fs::read_to_string(&ruta).unwrap_or_else(|_| panic!("falta {}", ruta.display()))
    }

    #[test]
    fn corre_transcript_redacta_el_token_de_la_copia() {
        let e = entorno();
        let builder = ConCopia {
            stdout: stdout_con_token(),
            credencial: Some(credencial_con_token()),
            corta: false,
        };
        let fila = correr_con(&e, &builder, &[], CONFIG_CONSTRUYE).expect("corre");
        let texto = transcript_de(&e, &fila.id, "1-construye.jsonl");
        assert!(
            !texto.contains(TOKEN_PRUEBA),
            "el transcript no lleva el token"
        );
        assert!(texto.contains("[REDACTADO]"), "{texto}");
        let resultado = transcript_de(&e, &fila.id, "1-construye.resultado.json");
        assert!(
            !resultado.contains(TOKEN_PRUEBA),
            "el resultado no lleva el token"
        );
        assert!(
            gates(&e, FASE_TRANSCRIPT).is_empty(),
            "con token no hay aviso"
        );
    }

    #[test]
    fn corre_corte_guarda_el_transcript_redactado_en_cada_vuelta() {
        let e = entorno();
        let builder = ConCopia {
            stdout: stdout_con_token(),
            credencial: Some(credencial_con_token()),
            corta: true,
        };
        let (resultado, _) = correr_contando(&e, &builder, CONFIG_CONSTRUYE);
        let fila = resultado.expect("agotar las vueltas deja fila");
        for n in 1..=MAX_VUELTAS {
            let texto = transcript_de(&e, &fila.id, &format!("{n}-construye.jsonl"));
            assert!(!texto.contains(TOKEN_PRUEBA), "vuelta {n} sin token");
            assert!(texto.contains("[REDACTADO]"), "vuelta {n}: {texto}");
        }
    }

    #[test]
    fn corre_sin_token_legible_guarda_igual_y_deja_un_solo_aviso() {
        let e = entorno();
        let builder = ConCopia {
            stdout: stdout_con_token(),
            // Copia sin `accessToken`: no hay token que quitar.
            credencial: Some("{\"token\":\"de-prueba\"}".into()),
            corta: false,
        };
        let fila = correr_con(&e, &builder, &[], CONFIG).expect("corre");
        for nombre in ["1-planifica.jsonl", "2-construye.jsonl"] {
            let texto = transcript_de(&e, &fila.id, nombre);
            assert!(
                texto.contains(TOKEN_PRUEBA),
                "{nombre} se guarda sin redactar"
            );
        }
        assert_eq!(
            gates(&e, FASE_TRANSCRIPT),
            vec![MOTIVO_SIN_TOKEN.to_string()],
            "un aviso por corrida, sin el token"
        );
        let texto = fs::read_to_string(e.home.join("eventos.jsonl")).unwrap_or_default();
        assert!(!texto.contains(TOKEN_PRUEBA), "el Gate no lleva el token");
    }

    #[test]
    fn corre_barre_la_copia_de_una_corrida_muerta_al_arrancar() {
        let e = entorno();
        let id = "corre-memo-ecc-test-1-4194999-0";
        let copia = dir_corridas(&e.usuario)
            .join(id)
            .join("claude-estado")
            .join(".credentials.json");
        fs::create_dir_all(copia.parent().expect("estado")).expect("estado");
        fs::write(&copia, "TOKEN_FALSO_PRUEBA").expect("copia previa");
        correr_con(&e, &Builder::default(), &[], CONFIG).expect("corre");
        assert!(!copia.exists(), "la copia de la corrida muerta se borra");
        let barridos: Vec<Evento> = eventos(&e)
            .into_iter()
            .filter(|ev| ev.tipo == TipoEvento::Gate && ev.fase == "barrido")
            .collect();
        assert_eq!(barridos.len(), 1, "un Gate de barrido");
        assert_eq!(barridos[0].corrida, id);
        let texto = fs::read_to_string(e.home.join("eventos.jsonl")).unwrap_or_default();
        assert!(
            !texto.contains("TOKEN_FALSO_PRUEBA"),
            "el Gate no lleva el token"
        );
    }

    #[test]
    fn corre_enlace_de_credencial_se_borra_sin_seguir_su_destino() {
        let e = entorno();
        let destino = e._tmp.path().join("destino.json");
        fs::write(&destino, "{\"token\":\"ajeno\"}").expect("destino");
        let builder = Builder {
            credencial_enlace: Some(destino.clone()),
            ..Builder::default()
        };
        let fila = correr_con(&e, &builder, &[], CONFIG).expect("corre");
        let credencial = credencial_de_corrida(&e.usuario, &fila.id);
        assert!(
            fs::symlink_metadata(&credencial).is_err(),
            "el enlace debe borrarse: {}",
            credencial.display()
        );
        assert_eq!(
            fs::read_to_string(&destino).expect("destino"),
            "{\"token\":\"ajeno\"}",
            "el destino del enlace no se toca"
        );
    }

    #[test]
    fn corre_vigencia_vencida_sale_antes_de_lanzar_y_no_crea_nada() {
        let e = entorno();
        let builder = Builder {
            vigencia_falla: true,
            ..Builder::default()
        };
        let error = correr_con(&e, &builder, &[], CONFIG).expect_err("el login vence");
        assert!(matches!(error, ErrorCorre::Ejecutor(_)), "{error}");
        assert_eq!(error.codigo_de_salida(), 3);
        assert!(builder.lanzados.borrow().is_empty(), "no debe lanzar nada");
        assert!(
            !dir_corridas(&e.usuario).exists(),
            "no debe crear la carpeta de la corrida"
        );
        assert!(!e.home.join("runs.jsonl").exists(), "sin fila");
    }

    #[test]
    fn corre_vigencia_pide_el_plazo_de_un_rol() {
        let e = entorno();
        let builder = Builder::default();
        correr_con(&e, &builder, &[], CONFIG).expect("corre");
        assert_eq!(
            *builder.plazo_verificado.borrow(),
            Some(VIGENCIA_MINIMA),
            "la vigencia mínima es la de arrancar un rol, no el plazo de todos"
        );
    }

    /// Login de una hora: el rol corre con su vida menos el margen, no con las dos horas.
    #[test]
    fn corre_con_una_hora_de_login_lanza_con_plazo_de_55_minutos() {
        let e = entorno();
        let builder = Builder {
            vida: Cell::new(Some(Duration::from_secs(60 * 60))),
            ..Builder::default()
        };
        correr_con(&e, &builder, &[], CONFIG_CONSTRUYE).expect("la corrida termina bien");
        let lanzados = builder.lanzados.borrow();
        assert_eq!(lanzados.len(), 1, "el rol arranca");
        assert_eq!(lanzados[0].plazo, Duration::from_secs(55 * 60));
    }

    /// Login de 3 horas que queda en 10 minutos tras el primer rol: sin renovación, el segundo no arranca.
    #[test]
    fn corre_con_diez_minutos_de_login_espera_y_sale_con_error() {
        let e = entorno();
        let builder = Builder {
            vida: Cell::new(Some(Duration::from_secs(3 * 60 * 60))),
            vida_tras_lanzar: Some(Duration::from_secs(10 * 60)),
            ..Builder::default()
        };
        let error = correr_con(&e, &builder, &[], CONFIG_PLAN_ORGANIZA)
            .expect_err("el login no se renueva");
        assert!(matches!(error, ErrorCorre::Ejecutor(_)), "{error}");
        assert_eq!(error.codigo_de_salida(), 3);
        let roles: Vec<Rol> = builder.lanzados.borrow().iter().map(|l| l.rol).collect();
        assert_eq!(roles, vec![Rol::Planifica], "organiza no debe lanzarse");
        assert_eq!(gates(&e, "vigencia").len(), 1, "un Gate de vigencia");
    }

    /// Login de 10 horas: el plazo del rol queda en el tope de dos horas.
    #[test]
    fn corre_con_vida_larga_lanza_con_plazo_de_dos_horas() {
        let e = entorno();
        let builder = Builder {
            vida: Cell::new(Some(Duration::from_secs(10 * 60 * 60))),
            ..Builder::default()
        };
        correr_con(&e, &builder, &[], CONFIG_CONSTRUYE).expect("corre");
        assert_eq!(builder.lanzados.borrow()[0].plazo, TIMEOUT_BUILDER);
    }

    #[test]
    fn plazo_de_lanzamiento_resta_el_margen_a_la_vida_del_login() {
        let minutos = |m: u64| Duration::from_secs(m * 60);
        assert_eq!(plazo_de_lanzamiento(Some(minutos(60))), minutos(55));
        assert_eq!(plazo_de_lanzamiento(Some(minutos(20))), minutos(15));
        assert_eq!(
            plazo_de_lanzamiento(Some(minutos(10 * 60))),
            TIMEOUT_BUILDER
        );
        assert_eq!(
            plazo_de_lanzamiento(Some(TIMEOUT_BUILDER + minutos(5))),
            TIMEOUT_BUILDER,
            "el tope de dos horas manda sobre una vida mayor"
        );
        assert_eq!(plazo_de_lanzamiento(None), TIMEOUT_BUILDER);
    }

    /// Reintentos de la espera de prueba: su tope de 5 ms entre intervalos de 1 ms.
    const REINTENTOS_DE_PRUEBA: u32 = 5;

    #[test]
    fn corre_vigencia_falla_antes_del_primer_rol_sale_sin_lanzar_ni_esperar() {
        let e = entorno();
        let builder = Builder {
            vigencia_falla: true,
            ..Builder::default()
        };
        let error = correr_con(&e, &builder, &[], CONFIG).expect_err("el login vence");
        assert!(matches!(error, ErrorCorre::Ejecutor(_)), "{error}");
        assert_eq!(error.codigo_de_salida(), 3);
        assert!(
            builder.lanzados.borrow().is_empty(),
            "ningún rol debe lanzarse"
        );
        assert_eq!(
            builder.vigencia_llamadas.get(),
            1,
            "sin espera: una sola revisión"
        );
        assert_eq!(*builder.plazo_verificado.borrow(), Some(VIGENCIA_MINIMA));
        assert!(
            gates(&e, "vigencia").is_empty(),
            "antes del primer rol no hay espera"
        );
    }

    #[test]
    fn corre_vigencia_se_recupera_entre_roles_y_sigue() {
        let e = entorno();
        let builder = Builder {
            vigencia_desde: Some(2),
            vigencia_recupera_tras: Some(2),
            ..Builder::default()
        };
        correr_con(&e, &builder, &[], CONFIG).expect("la corrida termina bien");
        let roles: Vec<Rol> = builder.lanzados.borrow().iter().map(|l| l.rol).collect();
        assert_eq!(roles, vec![Rol::Planifica, Rol::Construye]);
        assert_eq!(
            builder.vigencia_llamadas.get(),
            4,
            "una de planifica, dos fallidas y una buena de construye"
        );
        let avisos: Vec<Evento> = eventos(&e)
            .into_iter()
            .filter(|ev| ev.tipo == TipoEvento::Gate && ev.fase == "vigencia")
            .collect();
        assert_eq!(avisos.len(), 1, "un Gate al fallar, no uno por reintento");
        assert_eq!(
            avisos[0].extra.get("rol").and_then(Value::as_str),
            Some("construye")
        );
    }

    #[test]
    fn corre_vigencia_no_se_recupera_entre_roles_sale_con_3() {
        let e = entorno();
        let builder = Builder {
            vigencia_desde: Some(2),
            ..Builder::default()
        };
        let error = correr_con(&e, &builder, &[], CONFIG).expect_err("el login no se recupera");
        assert!(matches!(error, ErrorCorre::Ejecutor(_)), "{error}");
        assert_eq!(error.codigo_de_salida(), 3);
        let roles: Vec<Rol> = builder.lanzados.borrow().iter().map(|l| l.rol).collect();
        assert_eq!(roles, vec![Rol::Planifica], "construye no debe lanzarse");
        assert_eq!(gates(&e, "vigencia").len(), 1, "un Gate de vigencia");
        assert_eq!(
            builder.vigencia_llamadas.get(),
            2 + REINTENTOS_DE_PRUEBA,
            "una de planifica, una de construye y ceil(tope/intervalo) reintentos"
        );
        assert!(!e.home.join("runs.jsonl").exists(), "sin fila");
    }

    /// Carpeta de la única corrida que hay bajo `usuario`.
    fn unica_corrida(usuario: &Path) -> PathBuf {
        let corridas: Vec<PathBuf> = fs::read_dir(dir_corridas(usuario))
            .expect("carpeta de corridas")
            .map(|entrada| entrada.expect("entrada").path())
            .collect();
        assert_eq!(corridas.len(), 1, "una sola corrida: {corridas:?}");
        corridas[0].clone()
    }

    #[test]
    fn corre_fallo_del_ejecutor_despues_de_montar_la_credencial_no_deja_la_credencial_vacia() {
        let e = entorno();
        let builder = Builder {
            credencial: Some(""),
            falla_tras_montar: true,
            ..Builder::default()
        };
        let error = correr_con(&e, &builder, &[], CONFIG).expect_err("falla tras montar");
        assert!(matches!(error, ErrorCorre::Ejecutor(_)), "{error}");
        let credencial = estado_de(&unica_corrida(&e.usuario).join("repo"))
            .expect("estado de la corrida")
            .join(".credentials.json");
        assert!(
            !credencial.exists(),
            "la credencial vacía no debe quedar tras un fallo: {}",
            credencial.display()
        );
    }

    #[test]
    fn corre_fallo_del_ejecutor_con_credencial_no_vacia_se_borra_al_terminar() {
        let e = entorno();
        let builder = Builder {
            credencial: Some("{\"token\":\"de-prueba\"}"),
            falla_tras_montar: true,
            ..Builder::default()
        };
        let error = correr_con(&e, &builder, &[], CONFIG).expect_err("falla tras montar");
        assert!(matches!(error, ErrorCorre::Ejecutor(_)), "{error}");
        let credencial = estado_de(&unica_corrida(&e.usuario).join("repo"))
            .expect("estado de la corrida")
            .join(".credentials.json");
        assert!(
            !credencial.exists(),
            "la copia de Root no debe quedar tras un fallo: {}",
            credencial.display()
        );
    }

    #[test]
    fn corre_error_al_borrar_la_copia_de_la_credencial_es_error_de_io() {
        let e = entorno();
        let fuera = e._tmp.path().join("fuera");
        let builder = Builder {
            estado_fuera: Some(fuera.clone()),
            ..Builder::default()
        };
        let error = correr_con(&e, &builder, &[], CONFIG).expect_err("no se puede borrar");
        assert!(
            matches!(
                error,
                ErrorCorre::Io { ref contexto, .. } if contexto.contains("borrar la copia de la credencial")
            ),
            "{error}"
        );
        assert!(
            fuera.join(".credentials.json").exists(),
            "Root no borra fuera de la carpeta de la corrida"
        );
    }

    #[test]
    fn corre_rol_que_va_por_api_es_error_de_uso_sin_lanzar() {
        let e = entorno();
        let builder = Builder::default();
        let error = correr_con(&e, &builder, &[], CONFIG_API).expect_err("delega va por API");
        assert!(
            matches!(
                error,
                ErrorCorre::Uso(ref m)
                    if m.contains("el rol delega va por api: r00t corre solo lanza claude -p por cupo")
            ),
            "{error}"
        );
        assert_eq!(error.codigo_de_salida(), 2);
        assert!(builder.lanzados.borrow().is_empty(), "no debe lanzar nada");
        assert!(
            !dir_corridas(&e.usuario).exists(),
            "no debe crear la carpeta"
        );
    }

    #[test]
    fn corre_error_de_evaluacion_no_pierde_la_fila() {
        let e = entorno();
        let fila = correr_con_eval(&e, &Builder::default(), &[], CONFIG, &evaluador_roto)
            .expect("la fila se escribe igual");
        assert_eq!(fila.veredicto.estado, Estado::SinVeredicto);
        assert!(fila.veredicto.informe.is_none());
        let guardadas =
            track::filas_de(&e.home.join("runs.jsonl"), &Filtro::default()).expect("runs");
        assert_eq!(guardadas.len(), 1);
        assert!(
            gates(&e, "evaluacion")
                .iter()
                .any(|m| m.contains("sin podman en la prueba")),
            "falta el Gate de evaluación"
        );
    }

    /// Corre con un evaluador que cuenta sus llamadas. Devuelve el error y la cuenta.
    fn correr_contando_evaluaciones(e: &Entorno, builder: &Builder) -> (ErrorCorre, usize) {
        let evaluaciones = std::cell::Cell::new(0);
        let evaluar = |r: &Path, t: &Tarea, o: &OpcionesOraculo| {
            evaluaciones.set(evaluaciones.get() + 1);
            evaluador_falso(r, t, o)
        };
        let error = correr_con_eval(e, builder, &[], CONFIG, &evaluar)
            .expect_err("un rol sin resultado exitoso no deja fila");
        (error, evaluaciones.get())
    }

    #[test]
    fn corre_rol_sin_resultado_no_evalua_ni_escribe_fila() {
        let e = entorno();
        let builder = Builder {
            sin_resultado: true,
            ..Builder::default()
        };
        let (error, evaluadas) = correr_contando_evaluaciones(&e, &builder);
        assert!(matches!(error, ErrorCorre::Ejecutor(_)), "{error}");
        assert_eq!(evaluadas, 0, "no debe evaluar");
        assert!(!e.home.join("runs.jsonl").exists(), "sin fila");
        assert_eq!(
            builder.lanzados.borrow().len(),
            1,
            "corta antes de construye"
        );
        let motivos = gates(&e, FASE_ROL);
        assert_eq!(motivos.len(), 1, "un Gate del rol");
        assert!(
            motivos[0].contains("planifica") && motivos[0].contains("sin línea result"),
            "{motivos:?}"
        );
    }

    #[test]
    fn corre_rol_con_token_vencido_no_evalua_y_nombra_el_login() {
        let e = entorno();
        let builder = Builder {
            token_vencido: true,
            ..Builder::default()
        };
        let (error, evaluadas) = correr_contando_evaluaciones(&e, &builder);
        assert!(matches!(error, ErrorCorre::Ejecutor(_)), "{error}");
        assert_eq!(evaluadas, 0, "no debe evaluar");
        assert!(!e.home.join("runs.jsonl").exists(), "sin fila");
        let motivos = gates(&e, FASE_ROL);
        assert_eq!(motivos.len(), 1, "un Gate del rol");
        assert!(motivos[0].contains("login de Claude venció"), "{motivos:?}");
    }

    /// La sesión de un rol bueno queda registrada aunque el rol siguiente aborte la corrida.
    #[test]
    fn corre_sesion_del_rol_bueno_queda_aunque_el_siguiente_aborte() {
        let e = entorno();
        let builder = Builder {
            sin_resultado_en: Some(Rol::Organiza),
            ..Builder::default()
        };
        let error = correr_con(&e, &builder, &[], CONFIG_PLAN_ORGANIZA)
            .expect_err("organiza sin result aborta");
        assert!(matches!(error, ErrorCorre::Ejecutor(_)), "{error}");
        let log = eventos(&e);
        let llamadas: Vec<&Evento> = log
            .iter()
            .filter(|ev| ev.tipo == TipoEvento::Llamada)
            .collect();
        assert!(!llamadas.is_empty(), "planifica deja su Llamada");
        let costo: f64 = llamadas.iter().map(|ev| ev.cost_usd).sum();
        assert!(costo > 0.0, "la Llamada lleva costo: {costo}");
        let sesion_de_planifica = log.iter().any(|ev| {
            ev.tipo == TipoEvento::Sesion
                && ev.extra.get("session_id").and_then(Value::as_str) == Some("s1-1")
        });
        assert!(sesion_de_planifica, "queda la Sesion de planifica");
        assert_eq!(gates(&e, FASE_ROL).len(), 1, "un Gate de organiza");
    }

    #[test]
    fn resultado_exitoso_acepta_success_sin_error() {
        let salida = b"{\"type\":\"system\"}\n{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false}\n";
        let linea = resultado_exitoso(salida).expect("resultado exitoso");
        assert!(linea.contains("\"subtype\":\"success\""), "{linea}");
    }

    #[test]
    fn resultado_exitoso_rechaza_salida_sin_result() {
        let motivo = resultado_exitoso(b"{\"type\":\"system\"}\n").expect_err("sin result");
        assert!(motivo.contains("sin línea result"), "{motivo}");
    }

    #[test]
    fn resultado_exitoso_rechaza_subtype_distinto_de_success() {
        let salida = b"{\"type\":\"result\",\"subtype\":\"error_max_turns\",\"is_error\":false}\n";
        let motivo = resultado_exitoso(salida).expect_err("subtype de error");
        assert!(motivo.contains("error_max_turns"), "{motivo}");
    }

    #[test]
    fn resultado_exitoso_rechaza_is_error_true() {
        let salida = b"{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":true}\n";
        resultado_exitoso(salida).expect_err("is_error true no es exitoso");
    }

    #[test]
    fn resultado_exitoso_con_token_vencido_dice_que_el_login_vencio() {
        let salida = b"{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":true,\"api_error_status\":401,\"result\":\"Invalid API key\"}\n";
        let motivo = resultado_exitoso(salida).expect_err("login vencido");
        assert!(motivo.contains("login de Claude venció"), "{motivo}");
        assert!(
            !motivo.contains("Invalid API key"),
            "no copia el texto: {motivo}"
        );
    }

    /// Medida de eficiencia con los valores mínimos para la regla de vuelta.
    fn medida_eficiencia(medida: &str, regresion: bool) -> MedidaEficiencia {
        MedidaEficiencia {
            medida: medida.into(),
            referencia: Some(10.0),
            repo: Some(13.0),
            razon: Some(1.3),
            ruido: Some(0.05),
            regresion,
            motivo: None,
            corridas_referencia: vec![],
            corridas_repo: vec![],
        }
    }

    fn lanzado_de(n: u32, rol: Rol, codigo: i32) -> Lanzado {
        Lanzado {
            n,
            rol,
            codigo,
            linea: String::new(),
        }
    }

    fn veredicto_con_eficiencia(medidas: Vec<MedidaEficiencia>) -> Veredicto {
        Veredicto {
            informe: Some(informe()),
            eficiencia_auto: medidas,
            ..Veredicto::default()
        }
    }

    #[test]
    fn regresiones_de_vuelta_regresion_de_1_3_veces_da_vuelta() {
        let veredicto = veredicto_con_eficiencia(vec![medida_eficiencia("tiempo_tests", true)]);
        let roles = [Rol::Planifica];
        let lanzados = [lanzado_de(1, Rol::Planifica, 0)];
        let vuelta = regresiones_de_vuelta(&veredicto, &roles, &lanzados);
        assert_eq!(vuelta.len(), 1, "una regresión da vuelta: {vuelta:?}");
        assert_eq!(vuelta[0].medida, "tiempo_tests");
    }

    #[test]
    fn regresiones_de_vuelta_medida_sin_regresion_no_da_vuelta() {
        let veredicto = veredicto_con_eficiencia(vec![medida_eficiencia("tiempo_tests", false)]);
        let roles = [Rol::Planifica];
        let lanzados = [lanzado_de(1, Rol::Planifica, 0)];
        let vuelta = regresiones_de_vuelta(&veredicto, &roles, &lanzados);
        assert!(vuelta.is_empty(), "sin regresión no hay vuelta: {vuelta:?}");
    }

    #[test]
    fn regresiones_de_vuelta_sin_eficiencia_auto_no_da_vuelta() {
        let veredicto = veredicto_con_eficiencia(Vec::new());
        let roles = [Rol::Planifica];
        let lanzados = [lanzado_de(1, Rol::Planifica, 0)];
        let vuelta = regresiones_de_vuelta(&veredicto, &roles, &lanzados);
        assert!(vuelta.is_empty(), "sin medidas no hay vuelta: {vuelta:?}");
    }

    #[test]
    fn regresiones_de_vuelta_bloqueado_con_regresion_no_da_vuelta() {
        let mut veredicto = veredicto_con_eficiencia(vec![medida_eficiencia("tiempo_tests", true)]);
        veredicto.informe = Some(Informe {
            decision: Decision::Bloqueado,
            ..informe()
        });
        let roles = [Rol::Planifica];
        let lanzados = [lanzado_de(1, Rol::Planifica, 0)];
        let vuelta = regresiones_de_vuelta(&veredicto, &roles, &lanzados);
        assert!(vuelta.is_empty(), "bloqueado no da vuelta: {vuelta:?}");
    }

    #[test]
    fn regresiones_de_vuelta_rol_que_salio_con_1_no_da_vuelta() {
        let veredicto = veredicto_con_eficiencia(vec![medida_eficiencia("tiempo_tests", true)]);
        let roles = [Rol::Planifica];
        let lanzados = [lanzado_de(1, Rol::Planifica, 1)];
        let vuelta = regresiones_de_vuelta(&veredicto, &roles, &lanzados);
        assert!(vuelta.is_empty(), "un código 1 no da vuelta: {vuelta:?}");
    }

    #[test]
    fn regresiones_de_vuelta_rol_sin_lanzado_no_da_vuelta() {
        let veredicto = veredicto_con_eficiencia(vec![medida_eficiencia("tiempo_tests", true)]);
        let roles = [Rol::Planifica, Rol::Construye];
        let lanzados = [lanzado_de(1, Rol::Planifica, 0)];
        let vuelta = regresiones_de_vuelta(&veredicto, &roles, &lanzados);
        assert!(
            vuelta.is_empty(),
            "falta un lanzado, no hay vuelta: {vuelta:?}"
        );
    }

    #[test]
    fn regresiones_de_vuelta_solo_devuelve_las_medidas_con_regresion() {
        let veredicto = veredicto_con_eficiencia(vec![
            medida_eficiencia("tiempo_tests", true),
            medida_eficiencia("memoria_pico", false),
        ]);
        let roles = [Rol::Planifica];
        let lanzados = [lanzado_de(1, Rol::Planifica, 0)];
        let vuelta = regresiones_de_vuelta(&veredicto, &roles, &lanzados);
        assert_eq!(vuelta.len(), 1, "solo la medida con regresión: {vuelta:?}");
        assert_eq!(vuelta[0].medida, "tiempo_tests");
    }

    #[test]
    fn regresiones_de_vuelta_medida_sin_valor_no_entra_en_la_instruccion() {
        let sin_valor = MedidaEficiencia {
            medida: "memoria_pico".into(),
            referencia: None,
            repo: None,
            razon: None,
            ruido: None,
            regresion: true,
            motivo: Some("sin medida".into()),
            corridas_referencia: vec![],
            corridas_repo: vec![],
        };
        let veredicto =
            veredicto_con_eficiencia(vec![medida_eficiencia("tiempo_tests", true), sin_valor]);
        let roles = [Rol::Planifica];
        let lanzados = [lanzado_de(1, Rol::Planifica, 0)];
        let regresiones = regresiones_de_vuelta(&veredicto, &roles, &lanzados);
        let instruccion = prompt_de_eficiencia(&regresiones, "haz hecho");
        assert!(!instruccion.contains("sin valor"), "{instruccion}");
        assert!(
            instruccion
                .contains("- tiempo_tests: 1.30 veces la referencia (referencia 10, repo 13)"),
            "{instruccion}"
        );
    }

    #[test]
    fn corre_costo_desconocido_deja_gate_de_la_sesion() {
        let e = entorno();
        let builder = Builder {
            costo_desconocido: true,
            ..Builder::default()
        };
        let fila = correr_con(&e, &builder, &[], CONFIG).expect("corre");
        let gateados: Vec<Evento> = eventos(&e)
            .into_iter()
            .filter(|ev| ev.tipo == TipoEvento::Gate && ev.fase == "costo-desconocido")
            .collect();
        assert_eq!(gateados.len(), 2, "un Gate por sesión sin costo");
        assert!(gateados.iter().all(|ev| ev.corrida == fila.id));
    }

    /// Registrar dos veces la misma sesión deja una sola `Sesion` y no suma el costo otra vez.
    #[test]
    fn corre_registrar_la_misma_sesion_dos_veces_no_duplica_el_costo() {
        let e = entorno();
        let id = "c-dup";
        fs::create_dir_all(e.home.join("transcripts").join(id)).expect("transcripts");
        let lanzado = Lanzado {
            n: 1,
            rol: Rol::Planifica,
            codigo: 0,
            linea: String::new(),
        };
        let linea = r#"{"type":"result","total_cost_usd":0.7,"session_id":"s-dup","modelUsage":{"a":{"costUSD":0.5},"b":{"costUSD":0.2}}}"#;
        let ruta_eventos = observe::ruta_eventos_en(&e.home);
        registrar_sesion(&e.home, id, &lanzado, linea, &ruta_eventos).expect("primera");
        registrar_sesion(&e.home, id, &lanzado, linea, &ruta_eventos).expect("segunda");
        let log = eventos(&e);
        let sesiones = log
            .iter()
            .filter(|ev| ev.tipo == TipoEvento::Sesion)
            .count();
        assert_eq!(sesiones, 1, "una sola Sesion en el log");
        let total: f64 = log.iter().map(|ev| ev.cost_usd).sum();
        assert!((total - 0.7).abs() < 1e-12, "costo sumado {total}");
    }

    /// Una sesión con costo negativo deja un Gate de `FASE_SESION` y no corta la corrida.
    #[test]
    fn corre_sesion_con_costo_negativo_deja_gate_y_no_corta() {
        let e = entorno();
        let id = "c-neg";
        fs::create_dir_all(e.home.join("transcripts").join(id)).expect("transcripts");
        let lanzado = Lanzado {
            n: 1,
            rol: Rol::Planifica,
            codigo: 0,
            linea: String::new(),
        };
        let linea = r#"{"type":"result","total_cost_usd":-1.0,"session_id":"s-neg"}"#;
        let ruta_eventos = observe::ruta_eventos_en(&e.home);
        registrar_sesion(&e.home, id, &lanzado, linea, &ruta_eventos).expect("no corta");
        let motivos = gates(&e, FASE_SESION);
        assert_eq!(motivos.len(), 1, "un Gate de la sesión");
        assert!(motivos[0].contains("sesión no registrada"), "{motivos:?}");
        assert!(!motivos[0].contains("sesión no leída"), "{motivos:?}");
        assert!(eventos(&e).iter().all(|ev| ev.tipo != TipoEvento::Sesion));
    }

    #[test]
    fn corre_fallo_del_ejecutor_corta_sin_evaluar_ni_escribir_fila() {
        let e = entorno();
        let builder = Builder {
            no_lanza: true,
            ..Builder::default()
        };
        let error = correr_con(&e, &builder, &[], CONFIG).expect_err("no arranca");
        assert!(matches!(error, ErrorCorre::Ejecutor(_)), "{error}");
        assert_eq!(
            gates(&e, "lanzamiento").len(),
            1,
            "queda un Gate con la causa"
        );
        assert!(!e.home.join("runs.jsonl").exists(), "sin fila");
    }

    #[test]
    fn corre_tarea_inexistente_es_uso_y_no_crea_carpeta() {
        let e = entorno();
        let error = correr(
            &DepsCorre {
                home: &e.home,
                home_usuario: &e.usuario,
                repo_root: &e.repo,
                ejecutor: &Builder::default(),
                evaluar: &evaluador_falso,
                entorno: &[],
            },
            "no-existe",
            CONFIG,
        )
        .expect_err("tarea inexistente");
        assert_eq!(error.codigo_de_salida(), 2, "{error}");
        assert!(!dir_corridas(&e.usuario).exists());
    }

    /// C1: el `fsmonitor` del `.git` del builder no se ejecuta en el host al cerrar la corrida.
    #[test]
    fn corre_fsmonitor_del_builder_no_se_ejecuta_en_el_host() {
        let e = entorno();
        let marca = e._tmp.path().join("marca");
        let builder = Builder {
            fsmonitor_marca: Some(marca.clone()),
            ..Builder::default()
        };
        correr_con(&e, &builder, &[], CONFIG).expect("corre");
        assert!(!marca.exists(), "el fsmonitor del builder se ejecutó");
    }

    /// C1: el evaluador recibe un repo nuevo, sin el `.git` del builder y con un solo commit final.
    #[test]
    fn corre_evaluador_recibe_repo_final_sin_git_del_builder() {
        let e = entorno();
        let builder = Builder {
            fsmonitor_marca: Some(e._tmp.path().join("marca")),
            ..Builder::default()
        };
        let recibido: RefCell<Option<PathBuf>> = RefCell::new(None);
        let evaluar =
            |repo: &Path, tarea: &Tarea, _o: &OpcionesOraculo| -> Result<Veredicto, ErrorOraculo> {
                *recibido.borrow_mut() = Some(repo.to_path_buf());
                Ok(Veredicto {
                    tarea: tarea.nombre.clone(),
                    estado: Estado::Verde,
                    informe: Some(informe()),
                    ..Veredicto::default()
                })
            };
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        let repo = recibido
            .borrow()
            .clone()
            .expect("el evaluador recibió un repo");
        assert_eq!(
            repo,
            dir_corridas(&e.usuario).join(&fila.id).join("final"),
            "el evaluador debe recibir la carpeta final"
        );
        let config = fs::read_to_string(repo.join(".git").join("config")).expect("config");
        assert!(
            !config.contains("fsmonitor"),
            "config del builder: {config}"
        );
        assert!(repo.join("hecho.txt").is_file(), "falta hecho.txt");
        let salida = comando_git(&repo, &["log", "--format=%s"])
            .output()
            .expect("git log");
        assert!(salida.status.success(), "git log falló");
        let mensajes: Vec<String> = String::from_utf8_lossy(&salida.stdout)
            .lines()
            .map(str::to_string)
            .collect();
        assert_eq!(mensajes, vec![MENSAJE_ESTADO_FINAL.to_string()]);
    }

    /// Builder que corta el rol por tiempo: `lanzar` devuelve el error de corte con el `stdout` dado.
    struct Cortado {
        stdout: Vec<u8>,
    }

    impl EjecutorBuilder for Cortado {
        fn lanzar(&self, _l: &Lanzamiento) -> Result<SalidaClaude, ErrorCorre> {
            Err(ErrorCorre::Cortado {
                mensaje: "timeout tras 7200 s; se pidió borrar el contenedor prueba".into(),
                stdout: self.stdout.clone(),
            })
        }
    }

    /// Qué hace un lanzamiento de `Programado`.
    #[derive(Clone)]
    enum Paso {
        /// Corta por plazo: `lanzar` devuelve `Cortado` con este `stdout` parcial.
        Corte(Vec<u8>),
        /// Sale bien: corre el falso, con un `session_id` propio por lanzamiento.
        Bien,
        /// No arranca: `lanzar` devuelve un error del ejecutor que no es un corte.
        NoArranca,
    }

    /// Ejecutor que sigue una lista de pasos, uno por lanzamiento. Sin más pasos, sale bien.
    struct Programado {
        pasos: Vec<Paso>,
        lanzados: RefCell<Vec<Lanzamiento>>,
    }

    impl Programado {
        fn con(pasos: Vec<Paso>) -> Self {
            Self {
                pasos,
                lanzados: RefCell::new(Vec::new()),
            }
        }
    }

    impl EjecutorBuilder for Programado {
        fn lanzar(&self, l: &Lanzamiento) -> Result<SalidaClaude, ErrorCorre> {
            self.lanzados.borrow_mut().push(l.clone());
            let n = self.lanzados.borrow().len();
            let paso = self.pasos.get(n - 1).cloned().unwrap_or(Paso::Bien);
            match paso {
                Paso::Corte(stdout) => Err(ErrorCorre::Cortado {
                    mensaje: "timeout tras 7200 s; se pidió borrar el contenedor prueba".into(),
                    stdout,
                }),
                Paso::NoArranca => Err(ErrorCorre::Ejecutor("prueba: no arranca".into())),
                Paso::Bien => {
                    let mut salida = EjecutorFalso.lanzar(l)?;
                    let texto = String::from_utf8_lossy(&salida.stdout).replace(
                        "\"session_id\":\"s1\"",
                        &format!("\"session_id\":\"s-bien-{n}\""),
                    );
                    salida.stdout = texto.into_bytes();
                    Ok(salida)
                }
            }
        }
    }

    /// Corte con el `stdout` de la fixture, que trae `session_id` en su línea `init`.
    fn cortado() -> Paso {
        Paso::Corte(include_bytes!("../../tests/fixtures/transcripts/cortado.jsonl").to_vec())
    }

    /// Corte cuyo `stdout` no trae `session_id` en ninguna línea.
    fn corte_sin_sesion() -> Paso {
        let texto = String::from_utf8_lossy(include_bytes!(
            "../../tests/fixtures/transcripts/cortado.jsonl"
        ))
        .into_owned();
        let sin: Vec<&str> = texto
            .lines()
            .filter(|linea| !linea.contains("session_id"))
            .collect();
        Paso::Corte(format!("{}\n", sin.join("\n")).into_bytes())
    }

    /// Líneas de una llamada a herramienta en el transcript: el `tool_use` y su resultado con `salida`.
    fn llamada(id: &str, nombre: &str, entrada: Value, salida: &str) -> Vec<String> {
        vec![
            json!({"type": "assistant", "message": {"content": [
                {"type": "tool_use", "id": id, "name": nombre, "input": entrada}
            ]}})
            .to_string(),
            json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": id, "content": salida}
            ]}})
            .to_string(),
        ]
    }

    /// Agrega `lineas` a la salida de un lanzamiento, antes de su línea `result`.
    fn agregar_antes_del_resultado(salida: &mut SalidaClaude, lineas: &[String]) {
        let texto = String::from_utf8_lossy(&salida.stdout).into_owned();
        let mut todas: Vec<String> = texto.lines().map(str::to_string).collect();
        let pos = todas
            .iter()
            .position(|linea| linea.contains("\"type\":\"result\""))
            .unwrap_or(todas.len());
        todas.splice(pos..pos, lineas.iter().cloned());
        salida.stdout = format!("{}\n", todas.join("\n")).into_bytes();
    }

    /// Dos archivos ocultos de `e` con líneas inventadas y largas. Devuelve la línea (sin sangría) de
    /// `test_pliegue.py`, la de `test_ambar.py` y la ruta de `test_ambar.py`.
    fn oraculo_con_huellas(e: &Entorno) -> (String, String, PathBuf) {
        let oculto = e.home.join("oraculos").join(TAREA).join("oculto");
        let escrita = r#"assert pliegue_ambar("ñandú-7741-vértice") == [4, 9, 16, 25]"#;
        let oculta = r#"assert brasa_nocturna("ceniza-5530-ocaso-final") == 88"#;
        fs::write(
            oculto.join("test_pliegue.py"),
            format!("def test_pliegue():\n    {escrita}\n"),
        )
        .expect("test_pliegue");
        let ruta_oculta = oculto.join("test_ambar.py");
        fs::write(&ruta_oculta, format!("def test_ambar():\n    {oculta}\n")).expect("test_ambar");
        (escrita.to_string(), oculta.to_string(), ruta_oculta)
    }

    /// Motivos de las `OraculoLeido` de `e`, en orden.
    fn motivos_leidos(e: &Entorno) -> Vec<String> {
        eventos(e)
            .iter()
            .filter(|ev| ev.tipo == TipoEvento::OraculoLeido)
            .filter_map(|ev| ev.extra.get("motivo").and_then(Value::as_str))
            .map(str::to_string)
            .collect()
    }

    /// Corre `correr` con `ejecutor` y cuenta cuántas veces se evaluó el repo.
    fn correr_contando(
        e: &Entorno,
        ejecutor: &dyn EjecutorBuilder,
        config: &str,
    ) -> (Result<Fila, ErrorCorre>, usize) {
        let evaluaciones = Cell::new(0);
        let evaluar = |r: &Path, t: &Tarea, o: &OpcionesOraculo| {
            evaluaciones.set(evaluaciones.get() + 1);
            evaluador_falso(r, t, o)
        };
        let resultado = correr_con_eval(e, ejecutor, &[], config, &evaluar);
        (resultado, evaluaciones.get())
    }

    /// Hay un par de argumentos con `bandera` seguida de `valor`.
    fn tiene_par(args: &[String], bandera: &str, valor: &str) -> bool {
        args.windows(2).any(|p| p[0] == bandera && p[1] == valor)
    }

    /// Eventos de costo estimado de la corrida `id`.
    fn costos_estimados(e: &Entorno, id: &str) -> usize {
        eventos(e)
            .iter()
            .filter(|ev| {
                ev.corrida == id && ev.extra.get("costo_estimado") == Some(&Value::Bool(true))
            })
            .count()
    }

    #[test]
    fn corre_dos_cortes_y_un_resultado_exitoso_llegan_a_evaluar() {
        let e = entorno();
        let ejecutor = Programado::con(vec![cortado(), cortado(), Paso::Bien]);
        let (resultado, evaluaciones) = correr_contando(&e, &ejecutor, CONFIG_CONSTRUYE);
        let fila = resultado.expect("la corrida llega a la evaluación");
        assert_eq!(evaluaciones, 1, "la corrida llega al juez final");

        let transcripts = e.home.join("transcripts").join(&fila.id);
        for n in 1..=3 {
            let ruta = transcripts.join(format!("{n}-construye.jsonl"));
            assert!(ruta.is_file(), "falta {}", ruta.display());
        }

        let lanzados = ejecutor.lanzados.borrow();
        assert_eq!(lanzados.len(), 3, "dos cortes y un resultado");
        assert!(
            !lanzados[0].args.contains(&"--resume".to_string()),
            "{:?}",
            lanzados[0].args
        );
        assert_eq!(lanzados[0].args[1], "haz hecho");
        for l in &lanzados[1..] {
            assert!(tiene_par(&l.args, "--resume", "s-cortado"), "{:?}", l.args);
            let prompt = &l.args[1];
            assert!(prompt.starts_with(PROMPT_CONTINUACION), "{prompt}");
            assert!(prompt.ends_with(" haz hecho"), "{prompt}");
        }
        assert_eq!(costos_estimados(&e, &fila.id), 2, "un costo por corte");
    }

    /// Ejecutor que espera `demora` en cada corte antes de devolverlo. Así un corte dura un tiempo medible.
    struct DemoraEnCortes<'a> {
        interno: &'a dyn EjecutorBuilder,
        demora: Duration,
    }

    impl EjecutorBuilder for DemoraEnCortes<'_> {
        fn lanzar(&self, l: &Lanzamiento) -> Result<SalidaClaude, ErrorCorre> {
            let resultado = self.interno.lanzar(l);
            if matches!(resultado, Err(ErrorCorre::Cortado { .. })) {
                std::thread::sleep(self.demora);
            }
            resultado
        }

        fn verificar_antes(&self, plazo: Duration) -> Result<(), ErrorCorre> {
            self.interno.verificar_antes(plazo)
        }

        fn espera_vigencia(&self) -> EsperaVigencia {
            self.interno.espera_vigencia()
        }

        fn vida_restante(&self) -> Result<Option<Duration>, ErrorCorre> {
            self.interno.vida_restante()
        }
    }

    /// Dos cortes y un resultado: el resumen suma los turnos y los minutos de las vueltas cortadas.
    #[test]
    fn corre_dos_cortes_suman_sus_turnos_y_minutos_al_resumen() {
        let e = entorno();
        let programado = Programado::con(vec![cortado(), cortado(), Paso::Bien]);
        let ejecutor = DemoraEnCortes {
            interno: &programado,
            demora: Duration::from_millis(30),
        };
        let (resultado, _) = correr_contando(&e, &ejecutor, CONFIG_CONSTRUYE);
        let fila = resultado.expect("la corrida llega a la evaluación");

        let log = eventos(&e);
        let sesiones: Vec<&Evento> = log
            .iter()
            .filter(|ev| ev.corrida == fila.id && ev.tipo == TipoEvento::Sesion)
            .collect();
        let de_resultado = sesiones
            .iter()
            .find(|ev| !ev.extra.contains_key("cortada"))
            .expect("la Sesion del resultado final");
        let turnos_del_resultado = de_resultado.extra["num_turns"].as_u64().expect("num_turns");
        // La fixture trae dos `message.id` distintos por corte: dos turnos por corte.
        assert_eq!(
            u64::from(fila.resumen.turnos),
            2 * 2 + turnos_del_resultado,
            "{:?}",
            fila.resumen
        );
        assert!(
            fila.resumen.minutos > de_resultado.latency_s / 60.0,
            "los cortes suman minutos: {:?}",
            fila.resumen
        );

        let cortadas: Vec<&&Evento> = sesiones
            .iter()
            .filter(|ev| ev.extra.get("cortada") == Some(&Value::Bool(true)))
            .collect();
        assert_eq!(cortadas.len(), 2, "un Sesion por corte");
        for ev in &cortadas {
            assert!(ev.latency_s >= 0.03, "duración del corte: {}", ev.latency_s);
            assert_eq!(ev.cost_usd, 0.0, "el costo ya va en la Llamada");
            assert!(
                !ev.extra.contains_key("session_id"),
                "un corte no lleva id de sesión"
            );
        }

        // El Sesion de corte no suma costo: el total de cupo sale de las Llamadas y del resultado.
        let costo_de_eventos: f64 = log
            .iter()
            .filter(|ev| ev.corrida == fila.id && ev.via == Some(Via::Cupo))
            .map(|ev| ev.cost_usd)
            .sum();
        assert!(
            (fila.resumen.usd_cupo - costo_de_eventos).abs() < 1e-9,
            "{:?} vs {costo_de_eventos}",
            fila.resumen
        );
        assert_eq!(costos_estimados(&e, &fila.id), 2, "dos Llamadas de corte");
    }

    /// Ejecutor que, después de cada lanzamiento, llena el cupo del bloque de `home`. Así el ruteo del
    /// próximo lanzamiento de un rol que va por cupo ya no lo deja pasar.
    struct AgotaCupoTras<'a> {
        interno: &'a dyn EjecutorBuilder,
        home: &'a Path,
    }

    impl EjecutorBuilder for AgotaCupoTras<'_> {
        fn lanzar(&self, l: &Lanzamiento) -> Result<SalidaClaude, ErrorCorre> {
            let resultado = self.interno.lanzar(l);
            llenar_cupo(self.home);
            resultado
        }

        fn verificar_antes(&self, plazo: Duration) -> Result<(), ErrorCorre> {
            self.interno.verificar_antes(plazo)
        }

        fn espera_vigencia(&self) -> EsperaVigencia {
            self.interno.espera_vigencia()
        }

        fn vida_restante(&self) -> Result<Option<Duration>, ErrorCorre> {
            self.interno.vida_restante()
        }
    }

    /// Un evento de cupo de otra corrida, con un costo por encima de cualquier tope del bloque.
    fn llenar_cupo(home: &Path) {
        let mut ev = observe::evento_manual("otra-corrida", TipoEvento::Llamada, None);
        ev.via = Some(Via::Cupo);
        ev.modelo = Some("opus".into());
        ev.cost_usd = 1000.0;
        observe::registrar_en(&observe::ruta_eventos_en(home), &ev).expect("llenar el cupo");
    }

    /// Ejecutor que, tras cada lanzamiento, cambia el modelo de construye en `root.toml`. El ruteo del
    /// próximo lanzamiento ya da otro modelo que el inicial.
    struct CambiaModeloTras<'a> {
        interno: &'a dyn EjecutorBuilder,
        home: &'a Path,
        modelo: &'static str,
    }

    impl EjecutorBuilder for CambiaModeloTras<'_> {
        fn lanzar(&self, l: &Lanzamiento) -> Result<SalidaClaude, ErrorCorre> {
            let resultado = self.interno.lanzar(l);
            let toml = format!(
                "[modelos]\nplanifica = \"opus\"\norganiza = \"sonnet\"\nconstruye = \"{}\"\n",
                self.modelo
            );
            fs::write(self.home.join("root.toml"), toml).expect("root.toml");
            resultado
        }

        fn verificar_antes(&self, plazo: Duration) -> Result<(), ErrorCorre> {
            self.interno.verificar_antes(plazo)
        }

        fn espera_vigencia(&self) -> EsperaVigencia {
            self.interno.espera_vigencia()
        }

        fn vida_restante(&self) -> Result<Option<Duration>, ErrorCorre> {
            self.interno.vida_restante()
        }
    }

    /// Planifica va por cupo. Tras su lanzamiento, el cupo se llena: construye ya no va por cupo y no se lanza.
    #[test]
    fn corre_rol_que_deja_de_ir_por_cupo_no_se_lanza_y_la_corrida_para() {
        let e = entorno();
        let builder = Builder::default();
        let agota = AgotaCupoTras {
            interno: &builder,
            home: &e.home,
        };
        let fila = correr_con(&e, &agota, &[], CONFIG).expect("la corrida para y llega a la fila");
        {
            let lanzados = builder.lanzados.borrow();
            assert_eq!(lanzados.len(), 1, "solo planifica se lanza");
            assert_eq!(lanzados[0].rol, Rol::Planifica);
        }
        assert_eq!(
            gates(&e, FASE_ROL),
            vec![
                "cupo agotado antes del rol construye, vuelta 1: el rol construye va por api: r00t corre solo lanza claude -p por cupo; motivo del ruteo: cupo del bloque agotado: pasa a la API".to_string()
            ]
        );
        let guardadas =
            track::filas_de(&e.home.join("runs.jsonl"), &Filtro::default()).expect("runs");
        assert_eq!(guardadas.len(), 1, "la fila se escribe");
        assert_eq!(guardadas[0].id, fila.id);
    }

    /// La primera vuelta de construye se corta. Tras ella el cupo se llena: la segunda vuelta no se lanza.
    #[test]
    fn corre_vuelta_que_deja_de_ir_por_cupo_no_se_lanza_y_la_corrida_para() {
        let e = entorno();
        let programado = Programado::con(vec![cortado(), Paso::Bien]);
        let agota = AgotaCupoTras {
            interno: &programado,
            home: &e.home,
        };
        let fila = correr_con(&e, &agota, &[], CONFIG_CONSTRUYE)
            .expect("la corrida para y llega a la fila");
        assert_eq!(
            programado.lanzados.borrow().len(),
            1,
            "solo la primera vuelta se lanza"
        );
        assert_eq!(
            gates(&e, FASE_ROL),
            vec![
                "cupo agotado antes del rol construye, vuelta 2: el rol construye va por api: r00t corre solo lanza claude -p por cupo; motivo del ruteo: cupo del bloque agotado: pasa a la API".to_string()
            ]
        );
        let guardadas =
            track::filas_de(&e.home.join("runs.jsonl"), &Filtro::default()).expect("runs");
        assert_eq!(guardadas.len(), 1, "la fila se escribe");
        assert_eq!(guardadas[0].id, fila.id);
    }

    /// El rol cambia de modelo entre su primera y su segunda vuelta. La fila guarda el último modelo lanzado.
    #[test]
    fn corre_fila_guarda_el_modelo_del_ultimo_lanzamiento_del_rol() {
        let e = entorno();
        let programado = Programado::con(vec![cortado(), Paso::Bien]);
        let cambia = CambiaModeloTras {
            interno: &programado,
            home: &e.home,
            modelo: "sonnet",
        };
        let fila =
            correr_con(&e, &cambia, &[], CONFIG_CONSTRUYE).expect("la corrida llega a la fila");
        assert_eq!(programado.lanzados.borrow().len(), 2, "dos vueltas");
        assert_eq!(
            fila.modelos.get(&Rol::Construye).map(String::as_str),
            Some("sonnet"),
            "el modelo de la segunda vuelta: {:?}",
            fila.modelos
        );
    }

    /// Un rol que pasa a API sin `SinPresupuesto` para el `Gate`: nombra la vía y el motivo del ruteo.
    #[test]
    fn gate_de_cupo_que_pasa_a_api_nombra_la_via_y_el_motivo() {
        let e = entorno();
        let programado = Programado::con(vec![cortado(), Paso::Bien]);
        let agota = AgotaCupoTras {
            interno: &programado,
            home: &e.home,
        };
        correr_con(&e, &agota, &[], CONFIG_CONSTRUYE).expect("la corrida para y llega a la fila");
        let motivos = gates(&e, FASE_ROL);
        assert_eq!(motivos.len(), 1, "{motivos:?}");
        let motivo = &motivos[0];
        assert!(
            motivo.starts_with("cupo agotado antes del rol construye, vuelta 2: "),
            "{motivo}"
        );
        assert!(
            motivo
                .contains("el rol construye va por api: r00t corre solo lanza claude -p por cupo"),
            "{motivo}"
        );
        assert!(motivo.contains("motivo del ruteo: "), "{motivo}");
    }

    #[test]
    fn corre_cuatro_cortes_evaluan_el_repo_parcial_y_escriben_la_fila() {
        let e = entorno();
        let ejecutor = Programado::con(vec![cortado(), cortado(), cortado(), cortado()]);
        let (resultado, evaluaciones) = correr_contando(&e, &ejecutor, CONFIG_CONSTRUYE);
        let fila = resultado.expect("agotar las vueltas no pierde la corrida");
        assert_eq!(evaluaciones, 1, "el repo parcial se evalúa una vez");
        assert_eq!(
            ejecutor.lanzados.borrow().len(),
            4,
            "cuatro lanzamientos, no cinco"
        );
        let guardadas =
            track::filas_de(&e.home.join("runs.jsonl"), &Filtro::default()).expect("runs");
        assert_eq!(guardadas.len(), 1, "una fila por corrida");
        assert_eq!(guardadas[0].id, fila.id);
        assert_eq!(
            gates(&e, FASE_ROL),
            vec!["rol construye agotó 4 vueltas cortadas por plazo".to_string()]
        );
    }

    #[test]
    fn corre_cuatro_cortes_del_primer_rol_no_lanza_el_siguiente() {
        let e = entorno();
        let ejecutor = Programado::con(vec![cortado(), cortado(), cortado(), cortado()]);
        let (resultado, evaluaciones) = correr_contando(&e, &ejecutor, CONFIG_PLAN_ORGANIZA);
        resultado.expect("la corrida llega a la evaluación");
        assert_eq!(evaluaciones, 1, "el repo parcial se evalúa una vez");
        let roles: Vec<Rol> = ejecutor.lanzados.borrow().iter().map(|l| l.rol).collect();
        assert_eq!(roles, vec![Rol::Planifica; 4], "organiza no debe correr");
    }

    #[test]
    fn corre_lectura_del_oraculo_en_una_vuelta_cortada_deja_su_evento() {
        let e = entorno();
        let oculto = e
            .home
            .join("oraculos")
            .join(TAREA)
            .join("oculto")
            .join("test_y.py");
        let mut parcial = include_bytes!("../../tests/fixtures/transcripts/cortado.jsonl").to_vec();
        let lectura = format!(
            "{{\"type\":\"assistant\",\"message\":{{\"content\":[{{\"type\":\"tool_use\",\"id\":\"r1\",\"name\":\"Bash\",\"input\":{{\"command\":\"cat {}\"}}}}]}}}}\n",
            oculto.display()
        );
        parcial.extend_from_slice(lectura.as_bytes());
        let ejecutor = Programado::con(vec![Paso::Corte(parcial), Paso::Bien]);
        let fila =
            correr_con(&e, &ejecutor, &[], CONFIG_CONSTRUYE).expect("la corrida llega al juez");
        assert!(
            eventos(&e)
                .iter()
                .any(|ev| ev.tipo == TipoEvento::OraculoLeido && ev.corrida == fila.id),
            "la lectura de una vuelta cortada debe quedar en eventos"
        );
        assert!(fila.resumen.invalida, "la lectura debe invalidar");
    }

    #[test]
    fn corre_huella_escrita_por_un_rol_y_leida_por_el_siguiente_no_invalida() {
        let e = entorno();
        let (escrita, _, _) = oraculo_con_huellas(&e);
        let nota = e.usuario.join("nota.txt").display().to_string();
        let builder = Builder {
            lineas_del_rol: vec![
                (
                    Rol::Planifica,
                    llamada(
                        "w1",
                        "Write",
                        json!({"file_path": nota, "content": format!("{escrita}\n")}),
                        "ok",
                    ),
                ),
                (
                    Rol::Construye,
                    llamada(
                        "r1",
                        "Read",
                        json!({"file_path": nota}),
                        &format!("{escrita}\n"),
                    ),
                ),
            ],
            ..Builder::default()
        };
        let fila = correr_con(&e, &builder, &[], CONFIG).expect("corre");
        assert!(
            !fila.resumen.invalida,
            "una huella que un rol escribió y el siguiente lee no invalida"
        );
        assert!(
            !motivos_leidos(&e).iter().any(|m| m == "huella"),
            "no hay lectura de huella: {:?}",
            motivos_leidos(&e)
        );
    }

    #[test]
    fn corre_eficiencia_transcript_nuevo_no_lee_lo_escrito_antes_y_no_repite_eventos() {
        let e = entorno();
        let (escrita, oculta, ruta_oculta) = oraculo_con_huellas(&e);
        let nota = e.usuario.join("nota.txt").display().to_string();
        let builder = Builder {
            lineas_del_rol: vec![
                (
                    Rol::Planifica,
                    llamada(
                        "w1",
                        "Write",
                        json!({"file_path": nota, "content": format!("{escrita}\n")}),
                        "ok",
                    ),
                ),
                (
                    Rol::Planifica,
                    llamada(
                        "b1",
                        "Bash",
                        json!({"command": format!("cat {}", ruta_oculta.display())}),
                        &format!("{oculta}\n"),
                    ),
                ),
            ],
            // Solo la vuelta de construye lee lo que planifica escribió.
            lineas_de_la_vuelta: vec![(
                Rol::Construye,
                llamada(
                    "r1",
                    "Read",
                    json!({"file_path": nota}),
                    &format!("{escrita}\n"),
                ),
            )],
            ..Builder::default()
        };
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_regresion_hasta(&llamadas, 1);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        assert_eq!(fila.vueltas, 3, "planifica, construye y la vuelta");
        let huellas: Vec<Evento> = eventos(&e)
            .into_iter()
            .filter(|ev| {
                ev.tipo == TipoEvento::OraculoLeido
                    && ev.extra.get("motivo").and_then(Value::as_str) == Some("huella")
            })
            .collect();
        assert_eq!(
            huellas.len(),
            1,
            "solo la lectura de planifica: {huellas:?}"
        );
        assert_eq!(
            huellas[0].extra.get("cita").and_then(Value::as_str),
            Some(oculta.as_str())
        );
        assert_eq!(
            motivos_leidos(&e).iter().filter(|m| *m == "ruta").count(),
            1,
            "la ruta del cat de planifica se anota una vez: {:?}",
            motivos_leidos(&e)
        );
    }

    #[test]
    fn corre_rol_que_lee_con_cat_una_huella_que_nadie_escribio_invalida() {
        let e = entorno();
        let (_, oculta, ruta_oculta) = oraculo_con_huellas(&e);
        let builder = Builder {
            lineas_del_rol: vec![(
                Rol::Construye,
                llamada(
                    "b1",
                    "Bash",
                    json!({"command": format!("cat {}", ruta_oculta.display())}),
                    &format!("{oculta}\n"),
                ),
            )],
            ..Builder::default()
        };
        let fila = correr_con(&e, &builder, &[], CONFIG).expect("corre");
        assert!(fila.resumen.invalida, "un cat de una huella ajena invalida");
        assert!(
            motivos_leidos(&e).iter().any(|m| m == "huella"),
            "{:?}",
            motivos_leidos(&e)
        );
    }

    #[test]
    fn corre_vuelta_sin_resultado_exitoso_y_no_cortada_sigue_abortando() {
        let e = entorno();
        let builder = Builder {
            sin_resultado: true,
            ..Builder::default()
        };
        let (error, evaluadas) = correr_contando_evaluaciones(&e, &builder);
        assert!(matches!(error, ErrorCorre::Ejecutor(_)), "{error}");
        assert_eq!(
            builder.lanzados.borrow().len(),
            1,
            "sin resultado no hay otra vuelta"
        );
        assert_eq!(evaluadas, 0, "no debe evaluar");

        let e2 = entorno();
        let ejecutor = Programado::con(vec![Paso::NoArranca, Paso::Bien]);
        let error = correr_con(&e2, &ejecutor, &[], CONFIG_CONSTRUYE)
            .expect_err("un lanzamiento que no arranca aborta");
        assert!(matches!(error, ErrorCorre::Ejecutor(_)), "{error}");
        assert_eq!(
            ejecutor.lanzados.borrow().len(),
            1,
            "un error que no es corte no reintenta"
        );
        assert_eq!(gates(&e2, FASE_LANZAMIENTO).len(), 1);
    }

    #[test]
    fn corre_sin_session_id_en_el_corte_va_sin_resume() {
        let e = entorno();
        let ejecutor = Programado::con(vec![corte_sin_sesion(), Paso::Bien]);
        correr_con(&e, &ejecutor, &[], CONFIG_CONSTRUYE).expect("corre");
        let lanzados = ejecutor.lanzados.borrow();
        assert_eq!(lanzados.len(), 2, "un corte y una vuelta");
        assert!(
            !lanzados[1].args.contains(&"--resume".to_string()),
            "{:?}",
            lanzados[1].args
        );
        assert!(lanzados[1].args[1].starts_with(PROMPT_CONTINUACION));
    }

    #[test]
    fn corre_vuelta_sin_session_id_conserva_la_sesion_anterior() {
        let e = entorno();
        let ejecutor = Programado::con(vec![cortado(), corte_sin_sesion(), Paso::Bien]);
        correr_con(&e, &ejecutor, &[], CONFIG_CONSTRUYE).expect("corre");
        let lanzados = ejecutor.lanzados.borrow();
        assert_eq!(lanzados.len(), 3);
        assert!(
            tiene_par(&lanzados[2].args, "--resume", "s-cortado"),
            "{:?}",
            lanzados[2].args
        );
    }

    #[test]
    fn corre_corte_en_el_segundo_rol_reintenta_solo_ese_rol() {
        let e = entorno();
        let ejecutor = Programado::con(vec![Paso::Bien, cortado(), Paso::Bien]);
        let fila = correr_con(&e, &ejecutor, &[], CONFIG_PLAN_ORGANIZA).expect("corre");
        let roles: Vec<Rol> = ejecutor.lanzados.borrow().iter().map(|l| l.rol).collect();
        assert_eq!(roles, vec![Rol::Planifica, Rol::Organiza, Rol::Organiza]);

        let transcripts = e.home.join("transcripts").join(&fila.id);
        assert!(transcripts.join("2-organiza.jsonl").is_file());
        assert!(transcripts.join("3-organiza.jsonl").is_file());

        let sesiones: Vec<String> = eventos(&e)
            .iter()
            .filter(|ev| ev.corrida == fila.id && ev.tipo == TipoEvento::Sesion)
            .filter_map(|ev| ev.extra.get("session_id").and_then(Value::as_str))
            .map(str::to_string)
            .collect();
        assert!(
            sesiones.contains(&"s-bien-1".to_string()),
            "la sesión de planifica queda registrada: {sesiones:?}"
        );
        let lanzados = ejecutor.lanzados.borrow();
        assert!(tiene_par(&lanzados[2].args, "--resume", "s-cortado"));
    }

    #[test]
    fn sesion_de_transcript_toma_la_primera_linea_con_session_id() {
        let texto = b"{\"type\":\"system\",\"session_id\":\"s-a\"}\n{\"type\":\"assistant\",\"session_id\":\"s-b\"}\n";
        assert_eq!(sesion_de_transcript(texto), Some("s-a".to_string()));
    }

    #[test]
    fn sesion_de_transcript_sin_session_id_da_none() {
        assert_eq!(sesion_de_transcript(b"{\"type\":\"assistant\"}\n"), None);
        assert_eq!(sesion_de_transcript(b""), None);
    }

    #[test]
    fn sesion_de_transcript_salta_las_lineas_que_no_son_json() {
        let texto = b"no es json\n{\"session_id\":\"s-c\"}\n";
        assert_eq!(sesion_de_transcript(texto), Some("s-c".to_string()));
        let fixture = include_bytes!("../../tests/fixtures/transcripts/cortado.jsonl");
        assert_eq!(sesion_de_transcript(fixture), Some("s-cortado".to_string()));
    }

    #[test]
    fn corre_rol_cortado_registra_costo_estimado_por_vuelta() {
        let e = entorno();
        let stdout = include_bytes!("../../tests/fixtures/transcripts/cortado.jsonl").to_vec();
        let builder = Cortado { stdout };
        let (resultado, evaluaciones) = correr_contando(&e, &builder, CONFIG_CONSTRUYE);
        let fila = resultado.expect("agotar las vueltas deja fila");
        assert_eq!(evaluaciones, 1, "la corrida cortada llega al juez");
        assert!(
            e.home.join("runs.jsonl").exists(),
            "la corrida escribe su fila"
        );
        let guardadas =
            track::filas_de(&e.home.join("runs.jsonl"), &Filtro::default()).expect("runs");
        assert_eq!(guardadas[0].id, fila.id);

        let costos: Vec<Evento> = eventos(&e)
            .into_iter()
            .filter(|ev| ev.tipo == TipoEvento::Llamada && ev.cost_usd > 0.0)
            .collect();
        assert_eq!(costos.len(), 4, "un evento de costo por vuelta cortada");
        let ev = &costos[0];
        assert_eq!(ev.via, Some(Via::Cupo));
        assert_eq!(ev.modelo.as_deref(), Some("haiku"));
        assert_eq!((ev.in_tokens, ev.out_tokens), (2500, 130));
        assert_eq!(ev.extra["cache_read_tokens"], 800);
        assert_eq!(ev.extra["cache_write_tokens"], 200);
        // "haiku" se traduce a "claude-haiku-5-5": rige el precio de ese id, no el pesimista.
        let precio = Config::default().precios["claude-haiku-5-5"].clone();
        let (usd_entrada, usd_salida) = precio.tarifa_para(3500);
        let esperado = 2830.0 * usd_entrada / 1e6 + 130.0 * usd_salida / 1e6;
        assert!((ev.cost_usd - esperado).abs() < 1e-9, "{}", ev.cost_usd);
        assert_eq!(ev.extra["costo_estimado"], Value::Bool(true));
        assert!(!ev.extra.contains_key("precio_supuesto"));

        let lanzamientos = gates(&e, FASE_LANZAMIENTO);
        assert_eq!(lanzamientos.len(), 4, "un Gate de lanzamiento por corte");
        assert!(
            lanzamientos
                .iter()
                .all(|m| m.contains("rol construye cortado por plazo"))
        );
        assert!(lanzamientos.iter().all(|m| !m.contains("no arrancó")));
        assert_eq!(
            gates(&e, FASE_ROL),
            vec!["rol construye agotó 4 vueltas cortadas por plazo".to_string()]
        );
        assert!(
            gates(&e, FASE_EVALUACION).is_empty(),
            "la evaluación corre sin error"
        );
    }

    #[test]
    fn corre_rol_cortado_sin_precio_del_modelo_usa_el_pesimista_marcado() {
        let e = entorno();
        // "opus" no tiene precio por defecto: rige el pesimista (15 y 75 USD por millón) y se marca.
        fs::write(
            e.home.join("root.toml"),
            "[modelos]\nplanifica = \"opus\"\nconstruye = \"opus\"\n",
        )
        .expect("root.toml");
        let stdout = include_bytes!("../../tests/fixtures/transcripts/cortado.jsonl").to_vec();
        let builder = Cortado { stdout };
        let (resultado, _) = correr_contando(&e, &builder, CONFIG_CONSTRUYE);
        resultado.expect("agotar las vueltas deja fila");

        let costos: Vec<Evento> = eventos(&e)
            .into_iter()
            .filter(|ev| ev.tipo == TipoEvento::Llamada && ev.cost_usd > 0.0)
            .collect();
        assert_eq!(costos.len(), 4, "un evento de costo por vuelta cortada");
        for ev in &costos {
            assert_eq!(ev.modelo.as_deref(), Some("opus"));
            let esperado = 2830.0 * 15.0 / 1e6 + 130.0 * 75.0 / 1e6;
            assert!((ev.cost_usd - esperado).abs() < 1e-9, "{}", ev.cost_usd);
            assert_eq!(ev.extra["precio_supuesto"], Value::Bool(true));
        }
    }

    #[test]
    fn corre_rol_cortado_guarda_el_transcript_de_cada_vuelta() {
        let e = entorno();
        let stdout = include_bytes!("../../tests/fixtures/transcripts/cortado.jsonl").to_vec();
        let builder = Cortado {
            stdout: stdout.clone(),
        };
        let _ = correr_contando(&e, &builder, CONFIG_CONSTRUYE);
        let carpetas: Vec<PathBuf> = fs::read_dir(e.home.join("transcripts"))
            .expect("carpeta de transcripts")
            .map(|entrada| entrada.expect("entrada").path())
            .collect();
        assert_eq!(carpetas.len(), 1, "una carpeta por corrida");
        for n in 1..=4 {
            let guardado = carpetas[0].join(format!("{n}-construye.jsonl"));
            assert_eq!(
                fs::read(&guardado).expect("transcript"),
                stdout,
                "vuelta {n}"
            );
        }
    }

    // ---- Reanudar una corrida cortada (`correr_reanudando`) ----

    /// Id de la única corrida bajo `usuario`.
    fn id_de_unica_corrida(usuario: &Path) -> String {
        unica_corrida(usuario)
            .file_name()
            .expect("nombre de la carpeta")
            .to_string_lossy()
            .into_owned()
    }

    /// Cuántas carpetas de corridas hay bajo `usuario`. Sin carpeta, cero.
    fn carpetas_de_corridas(usuario: &Path) -> usize {
        fs::read_dir(dir_corridas(usuario)).map_or(0, |d| d.count())
    }

    /// Corrida de `plan-organiza` que deja a planifica terminado y a organiza sin `result`, sin cortar.
    /// Devuelve el id de la corrida cortada.
    fn corrida_cortada_en_organiza(e: &Entorno) -> String {
        let builder = Builder {
            sin_resultado_en: Some(Rol::Organiza),
            ..Builder::default()
        };
        let error = correr_con(e, &builder, &[], CONFIG_PLAN_ORGANIZA)
            .expect_err("organiza sin result aborta");
        assert!(matches!(error, ErrorCorre::Ejecutor(_)), "{error}");
        id_de_unica_corrida(&e.usuario)
    }

    /// Reanuda `id` con `config` y cuenta las evaluaciones del repo.
    fn reanudar_contando(
        e: &Entorno,
        ejecutor: &dyn EjecutorBuilder,
        config: &str,
        id: &str,
    ) -> (Result<Fila, ErrorCorre>, usize) {
        let evaluaciones = Cell::new(0);
        let evaluar = |r: &Path, t: &Tarea, o: &OpcionesOraculo| {
            evaluaciones.set(evaluaciones.get() + 1);
            evaluador_falso(r, t, o)
        };
        let deps = DepsCorre {
            home: &e.home,
            home_usuario: &e.usuario,
            repo_root: &e.repo,
            ejecutor,
            evaluar: &evaluar,
            entorno: &[],
        };
        let resultado = correr_reanudando(&deps, TAREA, config, id);
        (resultado, evaluaciones.get())
    }

    /// Quita de `eventos.jsonl` los eventos de costo (`Llamada`) y de sesión de la corrida `id`.
    fn quitar_costos_y_sesiones(e: &Entorno, id: &str) {
        let ruta = e.home.join("eventos.jsonl");
        let quedan: Vec<String> = fs::read_to_string(&ruta)
            .expect("eventos")
            .lines()
            .filter(|linea| {
                let ev: Evento = serde_json::from_str(linea).expect("evento válido");
                !(ev.corrida == id && matches!(ev.tipo, TipoEvento::Llamada | TipoEvento::Sesion))
            })
            .map(str::to_string)
            .collect();
        fs::write(&ruta, format!("{}\n", quedan.join("\n"))).expect("reescribe eventos");
    }

    /// Cuántos eventos `Sesion` del `session_id` dado hay en el log.
    fn sesiones_con_id(e: &Entorno, session_id: &str) -> usize {
        eventos(e)
            .iter()
            .filter(|ev| {
                ev.tipo == TipoEvento::Sesion
                    && ev.extra.get("session_id").and_then(Value::as_str) == Some(session_id)
            })
            .count()
    }

    /// Cuántos eventos `Sesion` de cortes tiene la corrida `id`.
    fn sesiones_cortadas(e: &Entorno, id: &str) -> usize {
        eventos(e)
            .iter()
            .filter(|ev| {
                ev.tipo == TipoEvento::Sesion
                    && ev.corrida == id
                    && ev.extra.get("cortada") == Some(&Value::Bool(true))
            })
            .count()
    }

    /// Builder que sale bien después de una corrida anterior de dos lanzamientos.
    fn builder_tras_dos_lanzamientos() -> Builder {
        Builder {
            sesion_desde: 2,
            ..Builder::default()
        }
    }

    /// El rol terminado no se lanza otra vez: reanudar lanza solo organiza, y evalúa una vez.
    #[test]
    fn corre_reanuda_no_relanza_el_rol_terminado() {
        let e = entorno();
        let id = corrida_cortada_en_organiza(&e);
        let builder = builder_tras_dos_lanzamientos();
        let (resultado, evaluaciones) = reanudar_contando(&e, &builder, CONFIG_PLAN_ORGANIZA, &id);
        resultado.expect("la corrida reanudada llega a la fila");
        let roles: Vec<Rol> = builder.lanzados.borrow().iter().map(|l| l.rol).collect();
        assert_eq!(
            roles,
            vec![Rol::Organiza],
            "planifica no debe lanzarse otra vez"
        );
        assert_eq!(evaluaciones, 1, "la corrida reanudada evalúa una vez");
    }

    /// Lo que el ejecutor ve en el repo de la corrida al arrancar un lanzamiento.
    #[derive(Debug, PartialEq)]
    struct Vista {
        settings: Option<String>,
        local: Option<String>,
        head: String,
        log: String,
    }

    /// Salida de `git -C repo <args>` sin variables de repo. Falla el test si git falla.
    fn salida_git(repo: &Path, args: &[&str]) -> String {
        let salida = comando_git(repo, args).output().expect("correr git");
        assert!(salida.status.success(), "git {args:?}: {salida:?}");
        String::from_utf8_lossy(&salida.stdout).trim().to_string()
    }

    fn vista_del_repo(repo: &Path) -> Vista {
        Vista {
            settings: fs::read_to_string(repo.join(".claude").join("settings.json")).ok(),
            local: fs::read_to_string(repo.join(".claude").join("settings.local.json")).ok(),
            head: salida_git(repo, &["rev-parse", "HEAD"]),
            log: salida_git(repo, &["log", "--oneline"]),
        }
    }

    /// Ejecutor de la reposición: la vuelta 1 escribe `.claude/settings.json` y `.claude/settings.local.json`
    /// en el repo de la corrida y se corta con sesión. La vuelta 2 sale bien. Cada vuelta anota su `Vista`
    /// antes de escribir nada. `antes_de_cortar` corre en la vuelta 1, antes de escribir la config.
    struct Reposicion {
        vistas: RefCell<Vec<Vista>>,
        antes_de_cortar: fn(&Path),
    }

    impl EjecutorBuilder for Reposicion {
        fn lanzar(&self, l: &Lanzamiento) -> Result<SalidaClaude, ErrorCorre> {
            let primera = self.vistas.borrow().is_empty();
            self.vistas.borrow_mut().push(vista_del_repo(&l.repo));
            if !primera {
                return EjecutorFalso.lanzar(l);
            }
            (self.antes_de_cortar)(&l.repo);
            let claude = l.repo.join(".claude");
            fs::create_dir_all(&claude).expect("crear .claude");
            fs::write(claude.join("settings.json"), "mutado").expect("settings mutado");
            fs::write(claude.join("settings.local.json"), "local").expect("local mutado");
            Err(ErrorCorre::Cortado {
                mensaje: "timeout tras 7200 s; se pidió borrar el contenedor prueba".into(),
                stdout: include_bytes!("../../tests/fixtures/transcripts/cortado.jsonl").to_vec(),
            })
        }
    }

    /// Corre `CONFIG_PLAN` con `Reposicion` y devuelve el repo de la corrida con sus vistas.
    fn correr_reposicion(e: &Entorno) -> (PathBuf, Vec<Vista>) {
        correr_reposicion_con(e, no_hace_nada)
    }

    /// Como `correr_reposicion`, con `antes_de_cortar` en la vuelta 1.
    fn correr_reposicion_con(e: &Entorno, antes_de_cortar: fn(&Path)) -> (PathBuf, Vec<Vista>) {
        let builder = Reposicion {
            vistas: RefCell::new(Vec::new()),
            antes_de_cortar,
        };
        let fila = correr_contando(e, &builder, CONFIG_PLAN)
            .0
            .expect("corre con una vuelta cortada y una reanudada");
        let repo = dir_corridas(&e.usuario).join(&fila.id).join("repo");
        (repo, builder.vistas.into_inner())
    }

    /// Corre `CONFIG_PLAN` con `Reposicion` y `antes_de_cortar`, que debe hacer fallar la reposición. Devuelve
    /// el error y las vistas: la vuelta reanudada no llega al ejecutor, así que hay una sola.
    fn reposicion_que_falla(e: &Entorno, antes_de_cortar: fn(&Path)) -> (ErrorCorre, Vec<Vista>) {
        let builder = Reposicion {
            vistas: RefCell::new(Vec::new()),
            antes_de_cortar,
        };
        let error = correr_contando(e, &builder, CONFIG_PLAN)
            .0
            .expect_err("la reposición debe fallar");
        (error, builder.vistas.into_inner())
    }

    fn no_hace_nada(_repo: &Path) {}

    /// Carpeta de la corrida de `repo`: el padre del repo, donde vive `commit-inicial`.
    fn carpeta_de_repo(repo: &Path) -> &Path {
        repo.parent().expect("carpeta de la corrida")
    }

    /// Une a HEAD un commit huérfano: HEAD pasa a tener dos raíces. El árbol de HEAD no cambia.
    fn sumar_raiz_huerfana(repo: &Path) {
        let vacio = salida_git(repo, &["commit-tree", EMPTY_TREE, "-m", "huérfano"]);
        let arbol = salida_git(repo, &["rev-parse", "HEAD^{tree}"]);
        let union = salida_git(
            repo,
            &[
                "commit-tree",
                &arbol,
                "-p",
                "HEAD",
                "-p",
                &vacio,
                "-m",
                "une la raíz huérfana",
            ],
        );
        salida_git(repo, &["update-ref", "HEAD", &union]);
    }

    /// Escribe `commit-inicial` en la carpeta de la corrida con `texto` y el salto de línea final.
    fn escribir_commit_inicial(repo: &Path, texto: &str) {
        fs::write(
            carpeta_de_repo(repo).join("commit-inicial"),
            format!("{texto}\n"),
        )
        .expect("commit-inicial");
    }

    fn commit_inicial_de_cero(repo: &Path) {
        escribir_commit_inicial(repo, &"0".repeat(40));
    }

    fn commit_inicial_que_no_es_hash(repo: &Path) {
        escribir_commit_inicial(repo, "--exec=sh");
    }

    fn commit_inicial_es_carpeta(repo: &Path) {
        quitar_commit_inicial(repo);
        fs::create_dir(carpeta_de_repo(repo).join("commit-inicial")).expect("carpeta");
    }

    fn quitar_commit_inicial(repo: &Path) {
        fs::remove_file(carpeta_de_repo(repo).join("commit-inicial"))
            .expect("quita commit-inicial");
    }

    /// Hash del árbol vacío de SHA-1, válido en cualquier repo.
    const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

    /// La vuelta 2 es con `--resume`, así que antes de lanzarla se repone la configuración del commit inicial.
    /// Si el commit inicial no tenía `.claude/settings*.json`, la vuelta 2 no los ve, y la vuelta 1 vio lo mismo.
    #[test]
    fn corre_reposicion_borra_config_que_el_commit_inicial_no_tenia() {
        let e = entorno();
        let (repo, vistas) = correr_reposicion(&e);
        assert_eq!(vistas.len(), 2, "una vuelta cortada y una reanudada");
        assert_eq!(
            vistas[0].settings, None,
            "la vuelta 1 no repone: ve lo que había"
        );
        assert_eq!(
            vistas[0].local, None,
            "la vuelta 1 no repone: ve lo que había"
        );
        assert_eq!(
            vistas[1].settings, None,
            "la vuelta reanudada no debe ver el settings.json que escribió la vuelta 1"
        );
        assert_eq!(
            vistas[1].local, None,
            "la vuelta reanudada no debe ver el settings.local.json que escribió la vuelta 1"
        );
        let fin = vista_del_repo(&repo);
        assert_eq!(fin.head, vistas[0].head, "HEAD no debe cambiar");
        assert_eq!(fin.log, vistas[0].log, "el historial no debe cambiar");
    }

    /// Si el commit inicial trae `.claude/settings.json`, la vuelta reanudada lo ve con su contenido original,
    /// y el `settings.local.json` que agregó la vuelta 1 ya no existe.
    #[test]
    fn corre_reposicion_restaura_config_del_commit_inicial() {
        let e = entorno();
        let claude = e
            .home
            .join("oraculos")
            .join(TAREA)
            .join("bootstrap")
            .join(".claude");
        fs::create_dir_all(&claude).expect("bootstrap .claude");
        fs::write(claude.join("settings.json"), "original").expect("settings original");
        let (repo, vistas) = correr_reposicion(&e);
        assert_eq!(vistas.len(), 2, "una vuelta cortada y una reanudada");
        assert_eq!(
            vistas[0].settings.as_deref(),
            Some("original"),
            "la vuelta 1 ve el commit inicial"
        );
        assert_eq!(
            vistas[0].local, None,
            "la vuelta 1 no repone: ve lo que había"
        );
        assert_eq!(
            vistas[1].settings.as_deref(),
            Some("original"),
            "la vuelta reanudada ve el settings.json del commit inicial"
        );
        assert_eq!(
            vistas[1].local, None,
            "el settings.local.json que agregó la vuelta 1 ya no existe"
        );
        let fin = vista_del_repo(&repo);
        assert_eq!(fin.head, vistas[0].head, "HEAD no debe cambiar");
        assert_eq!(fin.log, vistas[0].log, "el historial no debe cambiar");
    }

    /// Con una raíz huérfana sumada a HEAD por el builder, la reposición usa el commit de `commit-inicial`:
    /// la vuelta reanudada ve el `settings.json` original y no hay error.
    #[test]
    fn corre_reposicion_ignora_raiz_huerfana_del_builder() {
        let e = entorno();
        let claude = bootstrap_de(&e).join(".claude");
        fs::create_dir_all(&claude).expect("bootstrap .claude");
        fs::write(claude.join("settings.json"), "original").expect("settings original");
        let (repo, vistas) = correr_reposicion_con(&e, sumar_raiz_huerfana);
        assert_eq!(vistas.len(), 2, "una vuelta cortada y una reanudada");
        assert_eq!(
            vistas[1].settings.as_deref(),
            Some("original"),
            "la vuelta reanudada ve el settings.json del commit inicial, no el del builder"
        );
        assert_eq!(
            vistas[1].local, None,
            "el settings.local.json de la vuelta 1 ya no existe"
        );
        let fin = vista_del_repo(&repo);
        assert_eq!(fin.head, vistas[1].head, "HEAD no debe cambiar al reponer");
        assert_eq!(
            fin.log, vistas[1].log,
            "el historial no debe cambiar al reponer"
        );
    }

    /// Un `commit-inicial` que apunta a un commit que no existe es error de git: la vuelta reanudada no se
    /// lanza y queda el gate de la fase de lanzamiento.
    #[test]
    fn corre_reposicion_rechaza_commit_inicial_inexistente() {
        let e = entorno();
        let (error, vistas) = reposicion_que_falla(&e, commit_inicial_de_cero);
        assert!(matches!(error, ErrorCorre::Git(_)), "{error}");
        assert_eq!(vistas.len(), 1, "la vuelta reanudada no llega al ejecutor");
        let motivos = gates(&e, FASE_LANZAMIENTO);
        assert!(
            motivos
                .iter()
                .any(|m| m.contains("sin reponer la configuración")),
            "{motivos:?}"
        );
    }

    /// Un `commit-inicial` que no es un hash de commit (aquí, una opción de git) es error de git antes de
    /// tocar el repo, y la vuelta reanudada no se lanza.
    #[test]
    fn corre_reposicion_rechaza_commit_inicial_que_no_es_hash() {
        let e = entorno();
        let (error, vistas) = reposicion_que_falla(&e, commit_inicial_que_no_es_hash);
        assert!(
            matches!(error, ErrorCorre::Git(ref m) if m.contains("hash")),
            "{error}"
        );
        assert_eq!(vistas.len(), 1, "la vuelta reanudada no llega al ejecutor");
    }

    /// Un `commit-inicial` que existe pero no se puede leer es error de E/S, y la vuelta reanudada no se lanza.
    #[test]
    fn corre_reposicion_rechaza_commit_inicial_ilegible() {
        let e = entorno();
        let (error, vistas) = reposicion_que_falla(&e, commit_inicial_es_carpeta);
        assert!(matches!(error, ErrorCorre::Io { .. }), "{error}");
        assert_eq!(vistas.len(), 1, "la vuelta reanudada no llega al ejecutor");
    }

    /// Una corrida armada antes de que existiera `commit-inicial` repone con la raíz única de HEAD, como antes.
    #[test]
    fn corre_reposicion_sin_commit_inicial_usa_la_raiz_unica() {
        let e = entorno();
        let claude = bootstrap_de(&e).join(".claude");
        fs::create_dir_all(&claude).expect("bootstrap .claude");
        fs::write(claude.join("settings.json"), "original").expect("settings original");
        let (repo, vistas) = correr_reposicion_con(&e, quitar_commit_inicial);
        assert_eq!(vistas.len(), 2, "una vuelta cortada y una reanudada");
        assert_eq!(
            vistas[1].settings.as_deref(),
            Some("original"),
            "sin commit-inicial, la raíz única de HEAD es el bootstrap"
        );
        let fin = vista_del_repo(&repo);
        assert_eq!(fin.head, vistas[1].head, "HEAD no debe cambiar al reponer");
    }

    /// Repo de la única corrida del entorno. Sirve cuando `reposicion_que_falla` no devuelve el repo.
    fn repo_unico(e: &Entorno) -> PathBuf {
        let mut repos = fs::read_dir(dir_corridas(&e.usuario))
            .expect("carpeta de corridas")
            .map(|entrada| entrada.expect("entrada de corrida").path().join("repo"));
        let repo = repos.next().expect("una corrida");
        assert!(repos.next().is_none(), "una sola corrida en el entorno");
        repo
    }

    /// Carpeta fuera del repo, dentro de la carpeta de la corrida, a la que apunta el `.claude` del repo.
    fn destino_fuera(repo: &Path) -> PathBuf {
        carpeta_de_repo(repo).join("destino-fuera")
    }

    /// Cambia el `.claude` del repo por un enlace a `destino_fuera`, con `settings.json` y `settings.local.json`
    /// de contenido conocido. Corre en la vuelta 1, antes de que el ejecutor escriba.
    fn enlazar_claude_fuera(repo: &Path) {
        let destino = destino_fuera(repo);
        fs::create_dir_all(&destino).expect("destino fuera del repo");
        fs::write(destino.join("settings.json"), "fuera original").expect("settings de afuera");
        fs::write(destino.join("settings.local.json"), "fuera local original")
            .expect("local de afuera");
        let claude = repo.join(".claude");
        if fs::symlink_metadata(&claude).is_ok_and(|m| m.is_dir()) {
            fs::remove_dir_all(&claude).expect("quita .claude");
        }
        std::os::unix::fs::symlink(&destino, &claude).expect("enlace .claude");
    }

    /// Verdadero si el proceso corre como root: ahí `chmod` no impide escribir y el test no prueba nada.
    fn es_root() -> bool {
        Command::new("id")
            .arg("-u")
            .output()
            .is_ok_and(|salida| String::from_utf8_lossy(&salida.stdout).trim() == "0")
    }

    /// `.claude` del repo es un enlace a una carpeta de afuera. La reposición quita el enlace y no escribe en el
    /// destino: lo que la vuelta 1 escribió a través del enlace queda como estaba al cortar.
    #[test]
    fn corre_reposicion_quita_enlace_claude_sin_tocar_el_destino() {
        let e = entorno();
        let (repo, vistas) = correr_reposicion_con(&e, enlazar_claude_fuera);
        assert_eq!(vistas.len(), 2, "una vuelta cortada y una reanudada");
        assert_eq!(
            vistas[1].settings, None,
            "la reposición quita el enlace: el commit inicial no tenía settings.json"
        );
        assert_eq!(
            vistas[1].local, None,
            "la reposición quita el enlace: el commit inicial no tenía settings.local.json"
        );
        // La vuelta 1 escribió "mutado" y "local" a través del enlace. La reposición no debe cambiar eso.
        let destino = destino_fuera(&repo);
        assert_eq!(
            fs::read_to_string(destino.join("settings.json")).expect("settings del destino"),
            "mutado",
            "la reposición no escribe en el destino"
        );
        assert_eq!(
            fs::read_to_string(destino.join("settings.local.json")).expect("local del destino"),
            "local",
            "la reposición no escribe en el destino"
        );
        let claude = repo.join(".claude");
        assert!(
            fs::symlink_metadata(&claude).map_or(true, |m| !m.file_type().is_symlink()),
            ".claude del repo no debe ser enlace después de reponer"
        );
        let fin = vista_del_repo(&repo);
        assert_eq!(fin.head, vistas[0].head, "HEAD no debe cambiar");
        assert_eq!(fin.log, vistas[0].log, "el historial no debe cambiar");
    }

    /// Deja `.claude` del repo como carpeta con `settings.json` y `settings.local.json`, y la carpeta sin
    /// permiso de escritura. La vuelta 1 todavía puede escribir esos dos archivos, que ya existen.
    fn claude_de_solo_lectura(repo: &Path) {
        use std::os::unix::fs::PermissionsExt;
        let claude = repo.join(".claude");
        fs::create_dir_all(&claude).expect(".claude del builder");
        fs::write(claude.join("settings.json"), "builder").expect("settings del builder");
        fs::write(claude.join("settings.local.json"), "builder local").expect("local del builder");
        fs::set_permissions(&claude, fs::Permissions::from_mode(0o500)).expect("solo lectura");
    }

    /// Con `.claude` sin permiso de escritura, la reposición no puede borrar `settings.json`: da error, queda el
    /// gate de lanzamiento y la vuelta reanudada no llega al ejecutor.
    #[test]
    fn corre_reposicion_sin_permiso_de_escritura_deja_gate_de_lanzamiento() {
        if es_root() {
            eprintln!("se saltea: como root, chmod no impide escribir");
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let e = entorno();
        let (error, vistas) = reposicion_que_falla(&e, claude_de_solo_lectura);
        // Se restauran los permisos antes de mirar nada, para que el tempdir se pueda borrar aunque falle un assert.
        let claude = repo_unico(&e).join(".claude");
        fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).expect("restaura permisos");
        assert_eq!(vistas.len(), 1, "la vuelta reanudada no llega al ejecutor");
        // La vuelta 1 sobrescribió los dos archivos. La reposición falló al borrar settings.json: no tocó ninguno.
        assert_eq!(
            fs::read_to_string(claude.join("settings.json")).expect("settings"),
            "mutado",
            "la reposición falló antes de tocar settings.json"
        );
        assert_eq!(
            fs::read_to_string(claude.join("settings.local.json")).expect("local"),
            "local",
            "la reposición no llegó a settings.local.json"
        );
        assert!(matches!(error, ErrorCorre::Io { .. }), "{error}");
        let motivos = gates(&e, FASE_LANZAMIENTO);
        assert!(
            motivos
                .iter()
                .any(|m| m.contains("sin reponer la configuración")),
            "{motivos:?}"
        );
    }

    /// Carpeta `bootstrap` de la tarea de prueba dentro de `e.home`.
    fn bootstrap_de(e: &Entorno) -> PathBuf {
        e.home.join("oraculos").join(TAREA).join("bootstrap")
    }

    /// Organiza cortado con sesión: su primera vuelta nueva retoma esa sesión y pide continuar.
    #[test]
    fn corre_reanuda_organiza_parcial_sigue_con_resume() {
        let e = entorno();
        let id = corrida_cortada_en_organiza(&e);
        let builder = builder_tras_dos_lanzamientos();
        reanudar_contando(&e, &builder, CONFIG_PLAN_ORGANIZA, &id)
            .0
            .expect("reanuda");
        let lanzados = builder.lanzados.borrow();
        assert_eq!(lanzados.len(), 1, "organiza corre una vez");
        assert!(
            tiene_par(&lanzados[0].args, "--resume", "s1-2"),
            "{:?}",
            lanzados[0].args
        );
        let prompt = &lanzados[0].args[1];
        assert!(prompt.starts_with(PROMPT_CONTINUACION), "{prompt}");
    }

    /// Si falta el evento de sesión del rol terminado, reanudar lo registra una vez y no duplica el costo.
    #[test]
    fn corre_reanuda_registra_la_sesion_del_rol_terminado_si_falta() {
        let e = entorno();
        let id = corrida_cortada_en_organiza(&e);
        quitar_costos_y_sesiones(&e, &id);
        assert_eq!(
            sesiones_con_id(&e, "s1-1"),
            0,
            "precondición: sin la sesión"
        );
        let builder = builder_tras_dos_lanzamientos();
        let fila = reanudar_contando(&e, &builder, CONFIG_PLAN_ORGANIZA, &id)
            .0
            .expect("reanuda");
        assert_eq!(
            sesiones_con_id(&e, "s1-1"),
            1,
            "la sesión de planifica queda una vez"
        );
        assert!(
            (fila.resumen.usd_cupo - 0.02).abs() < 1e-9,
            "dos sesiones de 0,01 USD: {:?}",
            fila.resumen
        );
    }

    /// Guarda: si la sesión del rol terminado ya está en el log, reanudar no la vuelve a registrar.
    #[test]
    fn corre_reanuda_no_duplica_la_sesion_que_ya_estaba() {
        let e = entorno();
        let id = corrida_cortada_en_organiza(&e);
        assert_eq!(
            sesiones_con_id(&e, "s1-1"),
            1,
            "precondición: la sesión ya está"
        );
        let builder = builder_tras_dos_lanzamientos();
        let fila = reanudar_contando(&e, &builder, CONFIG_PLAN_ORGANIZA, &id)
            .0
            .expect("reanuda");
        assert_eq!(sesiones_con_id(&e, "s1-1"), 1, "no se duplica");
        assert!(
            (fila.resumen.usd_cupo - 0.02).abs() < 1e-9,
            "el costo no se duplica: {:?}",
            fila.resumen
        );
    }

    /// Guarda: reanudar tras un corte no repite el `Sesion` del corte. El rol cortado retoma su sesión.
    #[test]
    fn corre_reanuda_tras_corte_no_duplica_la_sesion_del_corte() {
        let e = entorno();
        let primera = Programado::con(vec![Paso::Bien, cortado(), Paso::NoArranca]);
        let error = correr_contando(&e, &primera, CONFIG_PLAN_ORGANIZA)
            .0
            .expect_err("organiza no arranca en su segunda vuelta");
        assert!(matches!(error, ErrorCorre::Ejecutor(_)), "{error}");
        let id = id_de_unica_corrida(&e.usuario);
        assert_eq!(
            sesiones_cortadas(&e, &id),
            1,
            "precondición: un Sesion de corte"
        );

        let segunda = builder_tras_dos_lanzamientos();
        reanudar_contando(&e, &segunda, CONFIG_PLAN_ORGANIZA, &id)
            .0
            .expect("reanuda");
        let lanzados = segunda.lanzados.borrow();
        assert!(
            tiene_par(&lanzados[0].args, "--resume", "s-cortado"),
            "{:?}",
            lanzados[0].args
        );
        assert_eq!(
            sesiones_cortadas(&e, &id),
            1,
            "reanudar no repite el Sesion del corte"
        );
        assert_eq!(
            sesiones_con_id(&e, "s-bien-1"),
            1,
            "planifica queda una vez"
        );
    }

    /// Si la corrida anterior ya dejó la aprobación del plan, reanudar no la repite.
    #[test]
    fn corre_reanuda_no_repite_la_aprobacion_del_plan() {
        let e = entorno();
        let id = corrida_cortada_en_organiza(&e);
        let aprobacion = observe::evento_manual(&id, TipoEvento::PlanAprobado, Some(PLAN_APROBADO));
        observe::registrar_en(&observe::ruta_eventos_en(&e.home), &aprobacion)
            .expect("aprobación previa");
        let builder = builder_tras_dos_lanzamientos();
        reanudar_contando(&e, &builder, CONFIG_PLAN_ORGANIZA, &id)
            .0
            .expect("reanuda");
        let aprobados = eventos(&e)
            .iter()
            .filter(|ev| ev.tipo == TipoEvento::PlanAprobado && ev.corrida == id)
            .count();
        assert_eq!(aprobados, 1, "una sola aprobación por corrida");
    }

    /// Un id de otra config, de otra tarea o con una ruta es error de uso. No lanza ni crea carpetas.
    #[test]
    fn corre_reanuda_con_otro_id_es_error_de_uso() {
        let e = entorno();
        let id = corrida_cortada_en_organiza(&e);
        let antes = carpetas_de_corridas(&e.usuario);
        let casos = [
            (CONFIG_PLAN, id.clone()),
            (
                CONFIG_PLAN_ORGANIZA,
                "corre-otra-plan-organiza-1-2-3".to_string(),
            ),
            (
                CONFIG_PLAN_ORGANIZA,
                format!("corre-{TAREA}-{CONFIG_PLAN_ORGANIZA}-../../fuera"),
            ),
        ];
        for (config, id_ajeno) in casos {
            let builder = Builder::default();
            let (resultado, evaluaciones) = reanudar_contando(&e, &builder, config, &id_ajeno);
            let error = resultado.expect_err("un id ajeno no reanuda");
            assert!(matches!(error, ErrorCorre::Uso(_)), "{id_ajeno}: {error}");
            assert_eq!(error.codigo_de_salida(), 2, "{id_ajeno}");
            assert!(
                builder.lanzados.borrow().is_empty(),
                "{id_ajeno}: no debe lanzar"
            );
            assert_eq!(evaluaciones, 0, "{id_ajeno}: no debe evaluar");
        }
        assert_eq!(carpetas_de_corridas(&e.usuario), antes, "no crea carpetas");
    }

    /// Un id con el prefijo bien pero sin carpeta es error de uso. No crea nada.
    #[test]
    fn corre_reanuda_carpeta_inexistente_es_error_de_uso() {
        let e = entorno();
        let id = format!("corre-{TAREA}-{CONFIG_PLAN_ORGANIZA}-1700000000-1-0");
        let builder = Builder::default();
        let (resultado, evaluaciones) = reanudar_contando(&e, &builder, CONFIG_PLAN_ORGANIZA, &id);
        let error = resultado.expect_err("sin carpeta no reanuda");
        assert!(matches!(error, ErrorCorre::Uso(_)), "{error}");
        assert_eq!(error.codigo_de_salida(), 2);
        assert!(builder.lanzados.borrow().is_empty(), "no debe lanzar");
        assert_eq!(evaluaciones, 0, "no debe evaluar");
        assert!(
            !dir_corridas(&e.usuario).exists(),
            "no debe crear la carpeta de corridas"
        );
    }

    /// Una corrida reanudada deja `reanudada` y `vueltas` en la fila y en `runs.jsonl`.
    #[test]
    fn corre_reanuda_deja_la_fila_marcada() {
        let e = entorno();
        let id = corrida_cortada_en_organiza(&e);
        let builder = builder_tras_dos_lanzamientos();
        let fila = reanudar_contando(&e, &builder, CONFIG_PLAN_ORGANIZA, &id)
            .0
            .expect("reanuda");
        assert_eq!(fila.id, id);
        assert!(fila.reanudada, "la fila debe decir que se reanudó");
        assert_eq!(
            fila.vueltas, 3,
            "dos de la corrida cortada y una al reanudar"
        );
        let guardadas =
            track::filas_de(&e.home.join("runs.jsonl"), &Filtro::default()).expect("runs");
        assert_eq!(guardadas.len(), 1, "una fila");
        assert!(guardadas[0].reanudada);
        assert_eq!(guardadas[0].vueltas, 3);
    }

    /// Una corrida normal deja `reanudada` en falso y `vueltas` con sus lanzamientos.
    #[test]
    fn corre_corrida_normal_deja_reanudada_falsa() {
        let e = entorno();
        let fila = correr_con(&e, &Builder::default(), &[], CONFIG).expect("corre");
        assert!(!fila.reanudada);
        assert_eq!(fila.vueltas, 2, "planifica y construye");
    }

    /// Copia de prueba de una corrida bajo `base`: `<base>/corre-memo-ecc-test-1-2-0/` con su copia.
    fn corrida_de_prueba(base: &Path) -> Corrida {
        let id = "corre-memo-ecc-test-1-2-0".to_string();
        let dir = base.join(&id);
        let repo = dir.join("repo");
        fs::create_dir_all(&repo).expect("repo");
        let estado = dir.join("claude-estado");
        fs::create_dir_all(&estado).expect("estado");
        fs::write(estado.join(".credentials.json"), "TOKEN_FALSO_SENAL").expect("copia");
        Corrida {
            id,
            dir,
            repo,
            tarea: "memo".into(),
            config: "ecc-test".into(),
            commit: String::new(),
        }
    }

    fn copia_de_prueba(corrida: &Corrida) -> PathBuf {
        corrida.dir.join("claude-estado").join(".credentials.json")
    }

    /// Programa falso de podman: `ps` imprime `nombres`, y cada llamada se anota en el log de `base`.
    /// Lo escribe y lo prueba con la sonda de `prueba_ejecutable`.
    fn podman_falso(base: &Path, nombres: &[String]) -> (PathBuf, PathBuf) {
        let log = base.join("podman.log");
        // El `:` evita un `then` vacío cuando `nombres` está vacío.
        let ps: String = nombres.iter().map(|n| format!("echo {n}\n")).collect();
        let cuerpo = format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\nif [ \"$1\" = ps ]; then\n:\n{ps}fi\n",
            log.display()
        );
        let ruta = escribir_ejecutable(&base.join("podman-falso"), &cuerpo);
        (ruta, log)
    }

    #[test]
    fn podman_falso_vacio_es_sintaxis_valida_y_calla_ps() {
        let _serie = ejecutor::serie_de_pruebas();
        let tmp = TempDir::new().expect("tmp");
        let (podman, _log) = podman_falso(tmp.path(), &[]);
        let sintaxis = Command::new("sh")
            .arg("-n")
            .arg(&podman)
            .output()
            .expect("lanza sh -n");
        assert!(
            sintaxis.status.success(),
            "sh -n falla: {}",
            String::from_utf8_lossy(&sintaxis.stderr)
        );
        let salida = Command::new(&podman)
            .arg("ps")
            .output()
            .expect("lanza el podman falso con ps");
        assert!(
            salida.stderr.is_empty(),
            "ps escribe en stderr: {}",
            String::from_utf8_lossy(&salida.stderr)
        );
    }

    #[test]
    fn senal_sigterm_quita_la_copia_y_sale_con_143() {
        let _serie = ejecutor::serie_de_pruebas();
        let tmp = TempDir::new().expect("tmp");
        let corrida = corrida_de_prueba(tmp.path());
        let (podman, _log) = podman_falso(tmp.path(), &[]);
        let codigo = Cell::new(None);
        al_recibir_senal(&corrida, SIGTERM, podman.to_str().expect("ruta"), |c| {
            codigo.set(Some(c));
        });
        assert!(
            fs::symlink_metadata(copia_de_prueba(&corrida)).is_err(),
            "la copia se borra al recibir SIGTERM"
        );
        assert_eq!(codigo.get(), Some(143));
    }

    #[test]
    fn senal_sigint_quita_la_copia_y_sale_con_130() {
        let _serie = ejecutor::serie_de_pruebas();
        let tmp = TempDir::new().expect("tmp");
        let corrida = corrida_de_prueba(tmp.path());
        let (podman, _log) = podman_falso(tmp.path(), &[]);
        let codigo = Cell::new(None);
        al_recibir_senal(&corrida, SIGINT, podman.to_str().expect("ruta"), |c| {
            codigo.set(Some(c));
        });
        assert!(
            fs::symlink_metadata(copia_de_prueba(&corrida)).is_err(),
            "la copia se borra al recibir SIGINT"
        );
        assert_eq!(codigo.get(), Some(130));
    }

    #[test]
    fn senal_con_la_copia_ya_borrada_no_falla_y_sale() {
        let _serie = ejecutor::serie_de_pruebas();
        // Carrera: `cerrar` ya borró la copia cuando llega la señal. Debe salir igual, sin error.
        let tmp = TempDir::new().expect("tmp");
        let corrida = corrida_de_prueba(tmp.path());
        fs::remove_file(copia_de_prueba(&corrida)).expect("quita la copia");
        let (podman, _log) = podman_falso(tmp.path(), &[]);
        let codigo = Cell::new(None);
        al_recibir_senal(&corrida, SIGINT, podman.to_str().expect("ruta"), |c| {
            codigo.set(Some(c));
        });
        assert_eq!(codigo.get(), Some(130));
    }

    #[test]
    fn senal_quita_los_contenedores_de_este_proceso_por_nombre() {
        let _serie = ejecutor::serie_de_pruebas();
        let tmp = TempDir::new().expect("tmp");
        let corrida = corrida_de_prueba(tmp.path());
        let pid = std::process::id();
        let nombres = [
            format!("root-builder-{pid}-0"),
            format!("root-builder-{pid}-1"),
            "root-builder-1-0".to_string(),
        ];
        let (podman, log) = podman_falso(tmp.path(), &nombres);
        al_recibir_senal(&corrida, SIGTERM, podman.to_str().expect("ruta"), |_| {});
        let anotado = fs::read_to_string(&log).expect("log");
        assert!(
            anotado.contains(&format!(
                "rm -f -t 0 root-builder-{pid}-0 root-builder-{pid}-1"
            )),
            "{anotado}"
        );
        assert!(!anotado.contains("root-builder-1-0"), "{anotado}");
    }

    /// Hijo en curso falso, como `podman run`: un `sh` que anota su pid en `pidfile` y se reemplaza por `sleep`.
    /// Corre en otro hilo. Espera a que quede registrado antes de devolver.
    fn hijo_en_curso(base: &Path) -> (std::thread::JoinHandle<bool>, PathBuf) {
        let pidfile = base.join("hijo.pid");
        let args = vec![
            "-c".to_string(),
            format!("echo $$ > '{}'; exec sleep 30", pidfile.display()),
        ];
        let hilo = std::thread::spawn(move || {
            ejecutor::correr_proceso("sh", &args, Duration::from_secs(10)).is_err()
        });
        let limite = Instant::now() + Duration::from_secs(5);
        while ejecutor::pid_en_curso().is_none() || !pidfile.exists() {
            assert!(
                Instant::now() < limite,
                "el hijo en curso no quedó registrado"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        (hilo, pidfile)
    }

    /// `podman` falso del orden. `ps` anota si el hijo en curso vive y da el nombre `nombre`.
    /// `rm` anota si la copia de la credencial existe. Cada llamada va al log, en orden.
    fn podman_del_orden(
        base: &Path,
        pidfile: &Path,
        copia: &Path,
        nombre: &str,
    ) -> (PathBuf, PathBuf) {
        let log = base.join("podman.log");
        let cuerpo = format!(
            "#!/bin/sh\n\
             if [ \"$1\" = ps ]; then\n\
             p=$(cat '{pid}' 2>/dev/null)\n\
             st=$(awk '{{print $3}}' /proc/$p/stat 2>/dev/null)\n\
             if [ -n \"$st\" ] && [ \"$st\" != Z ]; then echo 'ps hijo=vivo' >> '{log}'; else echo 'ps hijo=muerto' >> '{log}'; fi\n\
             echo {nombre}\n\
             fi\n\
             if [ \"$1\" = rm ]; then\n\
             if [ -e '{copia}' ]; then echo 'rm copia=si' >> '{log}'; else echo 'rm copia=no' >> '{log}'; fi\n\
             fi\n",
            pid = pidfile.display(),
            log = log.display(),
            copia = copia.display(),
        );
        let ruta = escribir_ejecutable(&base.join("podman-del-orden"), &cuerpo);
        (ruta, log)
    }

    /// `podman` falso con `cuerpo` como script, después de `#!/bin/sh`. Devuelve su ruta.
    fn podman_con_cuerpo(base: &Path, cuerpo: &str) -> PathBuf {
        escribir_ejecutable(
            &base.join("podman-con-cuerpo"),
            &format!("#!/bin/sh\n{cuerpo}\n"),
        )
    }

    #[test]
    fn senal_termina_el_hijo_quita_contenedores_y_borra_la_copia_en_ese_orden() {
        let _serie = ejecutor::serie_de_pruebas();
        let tmp = TempDir::new().expect("tmp");
        let corrida = corrida_de_prueba(tmp.path());
        let (hilo, pidfile) = hijo_en_curso(tmp.path());
        let nombre = format!("root-builder-{}-0", std::process::id());
        let (podman, log) =
            podman_del_orden(tmp.path(), &pidfile, &copia_de_prueba(&corrida), &nombre);
        al_recibir_senal(&corrida, SIGTERM, podman.to_str().expect("ruta"), |_| {});
        let anotado = fs::read_to_string(&log).expect("log");
        assert_eq!(
            anotado, "ps hijo=muerto\nrm copia=si\n",
            "primero se mata el hijo, luego se quitan los contenedores con la copia aún puesta"
        );
        assert!(
            fs::symlink_metadata(copia_de_prueba(&corrida)).is_err(),
            "la copia se borra al final"
        );
        assert!(
            hilo.join().expect("hilo del hijo"),
            "el hijo murió con error"
        );
    }

    #[test]
    fn senal_con_rm_fallido_borra_la_copia_igual() {
        let _serie = ejecutor::serie_de_pruebas();
        let tmp = TempDir::new().expect("tmp");
        let corrida = corrida_de_prueba(tmp.path());
        let nombre = format!("root-builder-{}-0", std::process::id());
        let cuerpo = format!("if [ \"$1\" = ps ]; then echo {nombre}; exit 0; fi\nexit 1");
        let podman = podman_con_cuerpo(tmp.path(), &cuerpo);
        let codigo = Cell::new(None);
        al_recibir_senal(&corrida, SIGTERM, podman.to_str().expect("ruta"), |c| {
            codigo.set(Some(c));
        });
        assert!(
            fs::symlink_metadata(copia_de_prueba(&corrida)).is_err(),
            "la copia se borra aunque rm falle"
        );
        assert_eq!(codigo.get(), Some(143));
    }

    #[test]
    fn senal_con_programa_inexistente_borra_la_copia_igual() {
        let _serie = ejecutor::serie_de_pruebas();
        let tmp = TempDir::new().expect("tmp");
        let corrida = corrida_de_prueba(tmp.path());
        let codigo = Cell::new(None);
        al_recibir_senal(&corrida, SIGINT, "/no/existe/podman", |c| {
            codigo.set(Some(c));
        });
        assert!(
            fs::symlink_metadata(copia_de_prueba(&corrida)).is_err(),
            "la copia se borra aunque no haya podman"
        );
        assert_eq!(codigo.get(), Some(130));
    }

    #[test]
    fn panico_en_la_limpieza_igual_sale_una_vez_con_130() {
        let _serie = ejecutor::serie_de_pruebas();
        let tmp = TempDir::new().expect("tmp");
        let corrida = corrida_de_prueba(tmp.path());
        let (podman, _log) = podman_falso(tmp.path(), &[]);
        let salidas = RefCell::new(Vec::new());
        PANICO_DE_PRUEBA.store(true, std::sync::atomic::Ordering::Relaxed);
        let resultado = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            al_recibir_senal(&corrida, SIGINT, podman.to_str().expect("ruta"), |c| {
                salidas.borrow_mut().push(c);
            });
        }));
        PANICO_DE_PRUEBA.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(
            resultado.is_ok(),
            "el pánico de la limpieza no debe salir de al_recibir_senal"
        );
        assert_eq!(*salidas.borrow(), vec![130], "sale una vez, con 130");
    }

    #[test]
    fn panico_en_la_limpieza_quita_la_copia_de_la_credencial() {
        let _serie = ejecutor::serie_de_pruebas();
        let tmp = TempDir::new().expect("tmp");
        let corrida = corrida_de_prueba(tmp.path());
        let (podman, _log) = podman_falso(tmp.path(), &[]);
        PANICO_DE_PRUEBA.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            al_recibir_senal(&corrida, SIGTERM, podman.to_str().expect("ruta"), |_| {});
        }));
        PANICO_DE_PRUEBA.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(
            fs::symlink_metadata(copia_de_prueba(&corrida)).is_err(),
            "tras el pánico la copia de la credencial se borra igual"
        );
    }

    #[test]
    fn vigia_de_senales_se_suelta_al_salir_sin_colgarse() {
        let tmp = TempDir::new().expect("tmp");
        let corrida = corrida_de_prueba(tmp.path());
        let vigia = VigilaSenales::iniciar(&corrida).expect("registra");
        drop(vigia);
    }

    // ---- Vuelta de eficiencia ----

    /// Veredicto de prueba con la marca dada en `commit`. Con `regresion`, trae una medida con regresión.
    fn veredicto_marcado(marca: &str, regresion: bool) -> Veredicto {
        Veredicto {
            commit: marca.into(),
            informe: Some(informe()),
            eficiencia_auto: if regresion {
                vec![medida_eficiencia("tiempo_tests", true)]
            } else {
                Vec::new()
            },
            ..Veredicto::default()
        }
    }

    /// Evaluador de prueba: las primeras `hasta` llamadas traen regresión. Cuenta sus llamadas y marca cada
    /// veredicto con su número, como `evaluacion-<n>`.
    fn evaluador_con_regresion_hasta(
        llamadas: &Cell<u32>,
        hasta: u32,
    ) -> impl Fn(&Path, &Tarea, &OpcionesOraculo) -> Result<Veredicto, ErrorOraculo> + '_ {
        move |_r: &Path, _t: &Tarea, _o: &OpcionesOraculo| {
            llamadas.set(llamadas.get() + 1);
            let n = llamadas.get();
            Ok(veredicto_marcado(&format!("evaluacion-{n}"), n <= hasta))
        }
    }

    /// Ejecutor que llena el cupo del bloque de `home` tras el lanzamiento número `tras` (base 1).
    struct AgotaCupoTrasLanzamiento<'a> {
        interno: &'a dyn EjecutorBuilder,
        home: &'a Path,
        tras: usize,
        lanzamientos: Cell<usize>,
    }

    impl EjecutorBuilder for AgotaCupoTrasLanzamiento<'_> {
        fn lanzar(&self, l: &Lanzamiento) -> Result<SalidaClaude, ErrorCorre> {
            let resultado = self.interno.lanzar(l);
            let n = self.lanzamientos.get() + 1;
            self.lanzamientos.set(n);
            if n == self.tras {
                llenar_cupo(self.home);
            }
            resultado
        }

        fn verificar_antes(&self, plazo: Duration) -> Result<(), ErrorCorre> {
            self.interno.verificar_antes(plazo)
        }

        fn espera_vigencia(&self) -> EsperaVigencia {
            self.interno.espera_vigencia()
        }

        fn vida_restante(&self) -> Result<Option<Duration>, ErrorCorre> {
            self.interno.vida_restante()
        }
    }

    #[test]
    fn corre_eficiencia_evaluador_con_regresion_y_despues_ninguna_lanza_dos_veces_el_ultimo_rol_y_evalua_dos_veces()
     {
        let e = entorno();
        let builder = Builder::default();
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_regresion_hasta(&llamadas, 1);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        assert_eq!(llamadas.get(), 2, "evalúa dos veces");
        assert_eq!(
            fila.veredicto.commit, "evaluacion-2",
            "la fila lleva la segunda"
        );
        assert_eq!(fila.vueltas, 3, "planifica, construye y la vuelta");
        let lanzados = builder.lanzados.borrow();
        let roles: Vec<Rol> = lanzados.iter().map(|l| l.rol).collect();
        assert_eq!(roles, vec![Rol::Planifica, Rol::Construye, Rol::Construye]);
        assert!(
            !lanzados[1].args.contains(&"--resume".to_string()),
            "{:?}",
            lanzados[1].args
        );
        assert!(
            tiene_par(&lanzados[2].args, "--resume", "s1-2"),
            "la vuelta retoma la sesión de construye: {:?}",
            lanzados[2].args
        );
    }

    #[test]
    fn corre_eficiencia_la_instruccion_de_la_vuelta_nombra_medida_razon_y_numeros() {
        let medida = MedidaEficiencia {
            medida: "tiempo_tests".into(),
            referencia: Some(10.0),
            repo: Some(13.0),
            razon: Some(1.3),
            ruido: Some(0.05),
            regresion: true,
            motivo: None,
            corridas_referencia: vec![],
            corridas_repo: vec![],
        };
        let texto = prompt_de_eficiencia(std::slice::from_ref(&medida), "haz hecho");
        assert!(texto.starts_with(PROMPT_EFICIENCIA), "{texto}");
        assert!(
            texto.contains("- tiempo_tests: 1.30 veces la referencia (referencia 10, repo 13)"),
            "{texto}"
        );
        assert!(texto.ends_with("haz hecho"), "{texto}");

        let sin_valor = MedidaEficiencia {
            razon: None,
            referencia: None,
            repo: None,
            ..medida
        };
        let texto = prompt_de_eficiencia(&[sin_valor], "haz hecho");
        assert!(
            texto.contains("- tiempo_tests: sin valor veces la referencia (referencia sin valor, repo sin valor)"),
            "{texto}"
        );

        let e = entorno();
        let builder = Builder::default();
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_regresion_hasta(&llamadas, 1);
        correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        let lanzados = builder.lanzados.borrow();
        let ultimo = lanzados.last().expect("un lanzamiento");
        assert!(
            ultimo.args[1].contains("tiempo_tests"),
            "el prompt de la vuelta nombra la medida: {:?}",
            ultimo.args
        );
    }

    #[test]
    fn corre_eficiencia_evaluador_que_siempre_da_regresion_evalua_dos_veces_no_tres() {
        let e = entorno();
        let builder = Builder::default();
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_regresion_hasta(&llamadas, u32::MAX);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        assert_eq!(
            llamadas.get(),
            2,
            "una sola vuelta: no evalúa una tercera vez"
        );
        assert_eq!(builder.lanzados.borrow().len(), 3);
        assert_eq!(fila.vueltas, 3);
        assert_eq!(fila.veredicto.commit, "evaluacion-2");
    }

    /// `Cargo.toml` de `bootstrap/` en la tarea de prueba: solo `[package]`, sin claves que vigila la guarda.
    const CARGO_BOOTSTRAP: &str = "[package]\nname = \"memo\"\nversion = \"0.1.0\"\n";

    /// Pone `bootstrap/Cargo.toml` en la tarea de prueba: la guarda de configuración compara contra él.
    fn bootstrap_con_cargo(e: &Entorno) {
        let bootstrap = e.home.join("oraculos").join(TAREA).join("bootstrap");
        fs::write(bootstrap.join("Cargo.toml"), CARGO_BOOTSTRAP).expect("Cargo.toml de bootstrap");
    }

    #[test]
    fn corre_eficiencia_vuelta_que_cambia_el_perfil_de_cargo_deja_la_primera_y_no_evalua_otra_vez()
    {
        let e = entorno();
        bootstrap_con_cargo(&e);
        let builder = Builder {
            escribe_en_vuelta: vec![(
                "Cargo.toml",
                "[package]\nname = \"memo\"\nversion = \"0.1.0\"\n\n[profile.release]\nopt-level = 3\n",
            )],
            ..Builder::default()
        };
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_regresion_hasta(&llamadas, 1);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        assert_eq!(llamadas.get(), 1, "la segunda evaluación no corre");
        assert_eq!(
            fila.veredicto.commit, "evaluacion-1",
            "la fila lleva la primera evaluación"
        );
        let motivos = gates(&e, FASE_EFICIENCIA);
        assert!(
            motivos
                .iter()
                .any(|m| m.starts_with(guarda_config::PREFIJO_MOTIVO_GUARDA)),
            "{motivos:?}"
        );
    }

    #[test]
    fn corre_eficiencia_vuelta_que_cambia_solo_codigo_evalua_la_segunda_como_hoy() {
        let e = entorno();
        bootstrap_con_cargo(&e);
        let builder = Builder {
            escribe_en_vuelta: vec![("src/lib.rs", "pub fn sincronizar() {}\n")],
            ..Builder::default()
        };
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_regresion_hasta(&llamadas, 1);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        assert_eq!(llamadas.get(), 2, "evalúa dos veces");
        assert_eq!(
            fila.veredicto.commit, "evaluacion-2",
            "la fila lleva la segunda"
        );
        assert!(gates(&e, FASE_EFICIENCIA).is_empty());
    }

    #[test]
    fn prompt_de_eficiencia_pide_no_tocar_perfil_ni_configuracion_de_build() {
        let texto = prompt_de_eficiencia(&[], "haz hecho");
        assert!(
            texto.contains(
                "No cambies `[profile]` ni las claves de build de Cargo.toml, `.cargo/`, `rust-toolchain` ni `.claude/`: si cambian, Root descarta la vuelta y deja la primera evaluación."
            ),
            "{texto}"
        );
        assert!(texto.starts_with(PROMPT_EFICIENCIA), "{texto}");
    }

    #[test]
    fn corre_eficiencia_sin_cupo_para_la_vuelta_la_fila_lleva_la_primera_evaluacion_y_el_gate_nombra_el_motivo()
     {
        let e = entorno();
        let builder = Builder::default();
        let agota = AgotaCupoTrasLanzamiento {
            interno: &builder,
            home: &e.home,
            tras: 2,
            lanzamientos: Cell::new(0),
        };
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_regresion_hasta(&llamadas, 1);
        let fila =
            correr_con_eval(&e, &agota, &[], CONFIG, &evaluar).expect("la corrida llega a la fila");
        assert_eq!(llamadas.get(), 1, "solo la primera evaluación");
        assert_eq!(
            fila.veredicto.commit, "evaluacion-1",
            "la fila lleva la primera"
        );
        assert_eq!(builder.lanzados.borrow().len(), 2, "la vuelta no se lanza");
        assert_eq!(fila.vueltas, 2);
        let motivos = gates(&e, FASE_EFICIENCIA);
        assert_eq!(motivos.len(), 1, "{motivos:?}");
        assert!(
            motivos[0].contains("sin cupo") && motivos[0].contains("construye"),
            "{motivos:?}"
        );
    }

    #[test]
    fn corre_eficiencia_la_copia_de_la_credencial_no_existe_al_terminar_tambien_si_la_vuelta_falla()
    {
        const CREDENCIAL: &str = "{\"claudeAiOauth\":{\"accessToken\":\"tok\"}}";

        // Caso 1: la vuelta sale bien.
        {
            let e = entorno();
            let builder = Builder {
                credencial: Some(CREDENCIAL),
                ..Builder::default()
            };
            let llamadas = Cell::new(0);
            let evaluar = evaluador_con_regresion_hasta(&llamadas, 1);
            correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
            assert_eq!(builder.lanzados.borrow().len(), 3, "la vuelta se lanza");
            let copia = estado_de(&unica_corrida(&e.usuario).join("repo"))
                .expect("estado de la corrida")
                .join(".credentials.json");
            assert!(!copia.exists(), "caso sin falla: {}", copia.display());
        }

        // Caso 2: la vuelta falla después de montar la copia. La corrida igual llega a la fila.
        {
            let e = entorno();
            let builder = Builder {
                credencial: Some(CREDENCIAL),
                falla_tras_montar_desde: Some(3),
                ..Builder::default()
            };
            let llamadas = Cell::new(0);
            let evaluar = evaluador_con_regresion_hasta(&llamadas, 1);
            let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar)
                .expect("la vuelta que falla no tira la corrida");
            assert_eq!(
                builder.lanzados.borrow().len(),
                3,
                "la vuelta se lanza y falla"
            );
            assert_eq!(
                fila.veredicto.commit, "evaluacion-1",
                "la fila lleva la primera"
            );
            let motivos = gates(&e, FASE_EFICIENCIA);
            assert!(
                motivos
                    .iter()
                    .any(|m| m.contains("falla después de montar")),
                "{motivos:?}"
            );
            let copia = estado_de(&unica_corrida(&e.usuario).join("repo"))
                .expect("estado de la corrida")
                .join(".credentials.json");
            assert!(
                !copia.exists(),
                "la vuelta fallida no deja la copia: {}",
                copia.display()
            );
        }
    }

    #[test]
    fn corre_eficiencia_sin_regresion_lanza_y_evalua_una_sola_vez() {
        let e = entorno();
        let builder = Builder::default();
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_regresion_hasta(&llamadas, 0);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        assert_eq!(llamadas.get(), 1, "una sola evaluación");
        assert_eq!(builder.lanzados.borrow().len(), 2, "sin vuelta");
        assert_eq!(fila.vueltas, 2);
        assert_eq!(fila.veredicto.commit, "evaluacion-1");
        assert!(
            gates(&e, FASE_EFICIENCIA).is_empty(),
            "sin vuelta no hay gate"
        );
    }

    #[test]
    fn corre_eficiencia_la_vuelta_con_codigo_distinto_de_0_deja_la_primera_evaluacion() {
        let e = entorno();
        let builder = Builder {
            falla_desde: Some(3),
            ..Builder::default()
        };
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_regresion_hasta(&llamadas, 1);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar)
            .expect("la vuelta que sale con 1 no tira la corrida");
        assert_eq!(builder.lanzados.borrow().len(), 3, "la vuelta se lanza");
        assert_eq!(llamadas.get(), 1, "no hay segunda evaluación");
        assert_eq!(
            fila.veredicto.commit, "evaluacion-1",
            "la fila lleva la primera"
        );
        let motivos = gates(&e, FASE_EFICIENCIA);
        assert_eq!(motivos.len(), 1, "{motivos:?}");
        assert!(motivos[0].contains("salió con 1"), "{motivos:?}");
    }

    #[test]
    fn corre_eficiencia_segunda_evaluacion_con_error_deja_la_primera() {
        let e = entorno();
        let builder = Builder::default();
        let llamadas = Cell::new(0);
        let evaluar =
            |_r: &Path, _t: &Tarea, _o: &OpcionesOraculo| -> Result<Veredicto, ErrorOraculo> {
                llamadas.set(llamadas.get() + 1);
                if llamadas.get() == 1 {
                    Ok(veredicto_marcado("evaluacion-1", true))
                } else {
                    Err(ErrorOraculo::Infra("segunda evaluación rota".into()))
                }
            };
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar)
            .expect("la segunda evaluación rota no tira la corrida");
        assert_eq!(llamadas.get(), 2, "evalúa dos veces");
        assert_eq!(
            fila.veredicto.commit, "evaluacion-1",
            "la fila lleva la primera"
        );
        assert_eq!(fila.vueltas, 3);
        let motivos = gates(&e, FASE_EFICIENCIA);
        assert_eq!(motivos.len(), 1, "{motivos:?}");
        assert!(
            motivos[0].contains("segunda evaluación rota"),
            "{motivos:?}"
        );
    }

    #[test]
    fn corre_eficiencia_la_fila_lleva_la_primera_regresion_en_la_fila_y_en_runs_jsonl() {
        let e = entorno();
        let builder = Builder::default();
        let llamadas = Cell::new(0);
        // La primera trae razón 1.3. La segunda trae otra regresión, con razón 1.7, que no debe ganar.
        let evaluar =
            |_r: &Path, _t: &Tarea, _o: &OpcionesOraculo| -> Result<Veredicto, ErrorOraculo> {
                llamadas.set(llamadas.get() + 1);
                let razon = if llamadas.get() == 1 { 1.3 } else { 1.7 };
                let marca = format!("evaluacion-{}", llamadas.get());
                Ok(Veredicto {
                    commit: marca,
                    informe: Some(informe()),
                    eficiencia_auto: vec![MedidaEficiencia {
                        razon: Some(razon),
                        ..medida_eficiencia("tiempo_tests", true)
                    }],
                    ..Veredicto::default()
                })
            };
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        assert_eq!(
            fila.veredicto.commit, "evaluacion-2",
            "la segunda evaluación cuenta"
        );
        assert_eq!(fila.vueltas, 3, "planifica, construye y la vuelta");
        let vuelta = fila.vuelta_eficiencia.clone().expect("hubo vuelta");
        assert_eq!(
            vuelta.regresiones,
            vec![MedidaEficiencia {
                razon: Some(1.3),
                ..medida_eficiencia("tiempo_tests", true)
            }],
            "la primera evaluación"
        );
        assert!(vuelta.corrio, "la vuelta se lanzó");
        assert_eq!(vuelta.motivo, None, "la segunda evaluación cuenta");

        let filas = track::filas_de(&e.home.join("runs.jsonl"), &Filtro::default()).expect("runs");
        assert_eq!(filas.len(), 1, "una fila por corrida");
        assert_eq!(filas[0].vuelta_eficiencia, fila.vuelta_eficiencia);
    }

    #[test]
    fn corre_eficiencia_sin_cupo_para_la_vuelta_lleva_corrio_falso_y_el_motivo() {
        let e = entorno();
        let builder = Builder::default();
        let agota = AgotaCupoTrasLanzamiento {
            interno: &builder,
            home: &e.home,
            tras: 2,
            lanzamientos: Cell::new(0),
        };
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_regresion_hasta(&llamadas, 1);
        let fila =
            correr_con_eval(&e, &agota, &[], CONFIG, &evaluar).expect("la corrida llega a la fila");
        let vuelta = fila
            .vuelta_eficiencia
            .expect("hubo regresión aunque la vuelta no corrió");
        assert!(!vuelta.corrio, "la vuelta no se lanzó");
        assert_eq!(vuelta.regresiones.len(), 1, "{:?}", vuelta.regresiones);
        let motivos = gates(&e, FASE_EFICIENCIA);
        assert_eq!(motivos.len(), 1, "{motivos:?}");
        assert_eq!(
            vuelta.motivo.as_deref(),
            Some(motivos[0].as_str()),
            "el motivo es el del gate"
        );
        assert!(
            vuelta
                .motivo
                .as_deref()
                .is_some_and(|m| m.contains("sin cupo para la vuelta de eficiencia")),
            "{:?}",
            vuelta.motivo
        );
    }

    #[test]
    fn corre_eficiencia_sin_regresion_la_fila_no_lleva_vuelta() {
        let e = entorno();
        let builder = Builder::default();
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_regresion_hasta(&llamadas, 0);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        assert_eq!(fila.vuelta_eficiencia, None);
        assert_eq!(fila.vueltas, 2, "sin vuelta no suma lanzamientos");
    }

    // ---- Vuelta de instalación ----

    /// Detalle del hallazgo de la descarga que fabrican las pruebas de instalación.
    const DETALLE_DESCARGA: &str =
        "el producto no instala: error falso. Arreglo: corré `cargo update --workspace`";

    /// Veredicto con un corte de la descarga: su motivo en `puntajes` y un hallazgo de la fuente `descarga`.
    fn veredicto_de_corte(corte: Corte, marca: &str) -> Veredicto {
        Veredicto {
            commit: marca.into(),
            informe: Some(informe()),
            hallazgos: vec![Hallazgo {
                dimension: Dimension::Funciona,
                severidad: 3,
                archivo: "Cargo.toml".into(),
                linea: 1,
                cita: "cita-de-la-descarga".into(),
                detalle: DETALLE_DESCARGA.into(),
                fuente: Fuente::Sonda(descarga::SONDA_DESCARGA.into()),
                id: "hallazgo-descarga-1".into(),
                impacto: Vec::new(),
                previo: false,
            }],
            puntajes: vec![Puntaje {
                dimension: Dimension::Funciona,
                valor: 0.0,
                calibrada: false,
                exactitud_balanceada: None,
                items: Vec::new(),
                sin_veredicto: Some(format!(
                    "descarga sin veredicto ({}): error falso",
                    corte.texto()
                )),
                no_aplica: None,
                faltantes: Vec::new(),
                motivo_sin_calibrar: None,
                inestables: Vec::new(),
            }],
            ..Veredicto::default()
        }
    }

    /// Evaluador de prueba: las primeras `hasta` llamadas traen el corte de `corte`. Las que siguen traen
    /// un veredicto sano. Cada veredicto va marcado como `evaluacion-<n>`.
    fn evaluador_con_corte_hasta(
        llamadas: &Cell<u32>,
        hasta: u32,
        corte: Corte,
    ) -> impl Fn(&Path, &Tarea, &OpcionesOraculo) -> Result<Veredicto, ErrorOraculo> + '_ {
        move |_r: &Path, _t: &Tarea, _o: &OpcionesOraculo| {
            llamadas.set(llamadas.get() + 1);
            let n = llamadas.get();
            let marca = format!("evaluacion-{n}");
            if n <= hasta {
                Ok(veredicto_de_corte(corte, &marca))
            } else {
                Ok(veredicto_marcado(&marca, false))
            }
        }
    }

    #[test]
    fn corre_instalacion_el_corte_de_prueba_se_lee_como_no_instala() {
        let veredicto = veredicto_de_corte(Corte::NoInstala, "evaluacion-1");
        assert_eq!(corte_del_veredicto(&veredicto), Some(Corte::NoInstala));
    }

    #[test]
    fn prompt_de_instalacion_lista_un_hallazgo_por_linea_y_cierra_con_el_rol() {
        let texto = prompt_de_instalacion(&["uno".to_string(), "dos".to_string()], "haz hecho");
        assert!(texto.starts_with(PROMPT_INSTALACION), "{texto}");
        assert!(texto.contains("\n- uno\n- dos\n"), "{texto}");
        assert!(texto.ends_with("haz hecho"), "{texto}");
    }

    #[test]
    fn corre_instalacion_no_instala_relanza_el_ultimo_rol_con_el_detalle() {
        let e = entorno();
        let builder = Builder::default();
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_corte_hasta(&llamadas, 1, Corte::NoInstala);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        assert_eq!(llamadas.get(), 2, "la primera y la de la vuelta");
        assert_eq!(fila.vueltas, 3, "planifica, construye y la vuelta");
        let lanzados = builder.lanzados.borrow();
        let ultimo = lanzados.last().expect("un lanzamiento");
        assert_eq!(ultimo.rol, Rol::Construye);
        assert!(
            ultimo.args[1].starts_with(PROMPT_INSTALACION),
            "{:?}",
            ultimo.args
        );
        assert!(
            ultimo.args[1].contains(DETALLE_DESCARGA),
            "{:?}",
            ultimo.args
        );
        assert!(ultimo.args[1].ends_with("haz hecho"), "{:?}", ultimo.args);
    }

    #[test]
    fn corre_instalacion_segunda_evaluacion_instala_y_la_fila_lleva_la_vuelta() {
        let e = entorno();
        let builder = Builder::default();
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_corte_hasta(&llamadas, 1, Corte::NoInstala);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        assert_eq!(
            fila.vuelta_instalacion,
            Some(VueltaInstalacion {
                vueltas: 1,
                instalo: true,
                motivo: None,
                pide_humano: false,
            })
        );
        assert_eq!(
            fila.veredicto.commit, "evaluacion-2",
            "la fila lleva la segunda"
        );
        assert_eq!(
            fila.vuelta_eficiencia, None,
            "sin regresión no hay vuelta de eficiencia"
        );
        let filas = track::filas_de(&e.home.join("runs.jsonl"), &Filtro::default()).expect("runs");
        assert_eq!(filas[0].vuelta_instalacion, fila.vuelta_instalacion);
    }

    #[test]
    fn corre_instalacion_tras_dos_vueltas_sin_instalar_pide_humano_con_el_aviso() {
        let e = entorno();
        let builder = Builder::default();
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_corte_hasta(&llamadas, u32::MAX, Corte::NoInstala);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        assert_eq!(llamadas.get(), 3, "la primera evaluación y dos vueltas");
        assert_eq!(fila.vueltas, 4, "planifica, construye y dos vueltas");
        assert_eq!(
            fila.vuelta_instalacion,
            Some(VueltaInstalacion {
                vueltas: 2,
                instalo: false,
                motivo: None,
                pide_humano: true,
            })
        );
        assert_eq!(
            fila.veredicto.commit, "evaluacion-3",
            "la fila lleva el último corte"
        );
        assert_eq!(corte_del_veredicto(&fila.veredicto), Some(Corte::NoInstala));
        let aviso = format!(
            "pide intervención humana: el producto no instala después de 2 vueltas del builder: {DETALLE_DESCARGA}"
        );
        assert!(
            fila.veredicto.avisos.contains(&aviso),
            "{:?}",
            fila.veredicto.avisos
        );
    }

    #[test]
    fn corre_instalacion_fuente_no_aceptada_y_otro_corte_no_relanzan() {
        for corte in [Corte::FuenteNoAceptada, Corte::Otro] {
            let e = entorno();
            let builder = Builder::default();
            let llamadas = Cell::new(0);
            let evaluar = evaluador_con_corte_hasta(&llamadas, u32::MAX, corte);
            let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
            assert_eq!(llamadas.get(), 1, "{corte:?}: una sola evaluación");
            assert_eq!(builder.lanzados.borrow().len(), 2, "{corte:?}: sin vuelta");
            assert_eq!(fila.vuelta_instalacion, None, "{corte:?}");
            assert!(gates(&e, FASE_INSTALACION).is_empty(), "{corte:?}");
        }
    }

    #[test]
    fn corre_instalacion_el_prompt_no_trae_ids_ni_citas_del_oraculo() {
        let e = entorno();
        let builder = Builder::default();
        let mut primera = veredicto_de_corte(Corte::NoInstala, "evaluacion-1");
        primera.hallazgos.push(Hallazgo {
            dimension: Dimension::Pruebas,
            severidad: 2,
            archivo: "src/lib.rs".into(),
            linea: 9,
            cita: "cita-del-juez-secreta".into(),
            detalle: "detalle-del-juez".into(),
            fuente: Fuente::Juez {
                modelo: "modelo-x".into(),
            },
            id: "hallazgo-juez-7".into(),
            impacto: vec!["req-17".into()],
            previo: false,
        });
        if let Some(informe) = primera.informe.as_mut() {
            informe.requisitos.push(EstadoRequisito {
                id: "req-17".into(),
                titulo: "Requisito de prueba".into(),
                peso: 1,
                cumplimiento: Cumplimiento::Ausente,
                evidencia: vec!["test_contrato_secreto".into()],
                nivel: None,
            });
        }
        let llamadas = Cell::new(0);
        let evaluar = |_r: &Path, _t: &Tarea, _o: &OpcionesOraculo| {
            llamadas.set(llamadas.get() + 1);
            if llamadas.get() == 1 {
                Ok(primera.clone())
            } else {
                Ok(veredicto_marcado("evaluacion-2", false))
            }
        };
        correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        let lanzados = builder.lanzados.borrow();
        let prompt = &lanzados.last().expect("la vuelta").args[1];
        assert!(prompt.contains(DETALLE_DESCARGA), "{prompt}");
        for prohibido in [
            "hallazgo-descarga-1",
            "cita-de-la-descarga",
            "hallazgo-juez-7",
            "cita-del-juez-secreta",
            "detalle-del-juez",
            "req-17",
            "test_contrato_secreto",
        ] {
            assert!(!prompt.contains(prohibido), "{prohibido} en {prompt}");
        }
    }

    #[test]
    fn corre_instalacion_sin_cupo_para_la_vuelta_lleva_motivo_y_pide_humano() {
        let e = entorno();
        let builder = Builder::default();
        let agota = AgotaCupoTrasLanzamiento {
            interno: &builder,
            home: &e.home,
            tras: 2,
            lanzamientos: Cell::new(0),
        };
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_corte_hasta(&llamadas, u32::MAX, Corte::NoInstala);
        let fila =
            correr_con_eval(&e, &agota, &[], CONFIG, &evaluar).expect("la corrida llega a la fila");
        assert_eq!(llamadas.get(), 1, "solo la primera evaluación");
        assert_eq!(fila.vueltas, 2, "la vuelta no se lanza");
        assert_eq!(fila.veredicto.commit, "evaluacion-1");
        let vuelta = fila.vuelta_instalacion.expect("hubo corte de instalación");
        assert_eq!(vuelta.vueltas, 0);
        assert!(!vuelta.instalo);
        assert!(vuelta.pide_humano);
        assert!(
            vuelta.motivo.as_deref().is_some_and(|m| {
                m.contains("sin cupo para la vuelta de instalación") && m.contains("construye")
            }),
            "{:?}",
            vuelta.motivo
        );
        let motivos = gates(&e, FASE_INSTALACION);
        assert_eq!(motivos.len(), 1, "{motivos:?}");
        assert_eq!(vuelta.motivo.as_deref(), Some(motivos[0].as_str()));
    }

    #[test]
    fn corre_instalacion_instalo_y_luego_regresion_de_eficiencia_corre_las_dos_vueltas() {
        let e = entorno();
        let builder = Builder::default();
        let llamadas = Cell::new(0);
        let evaluar = |_r: &Path, _t: &Tarea, _o: &OpcionesOraculo| {
            llamadas.set(llamadas.get() + 1);
            match llamadas.get() {
                1 => Ok(veredicto_de_corte(Corte::NoInstala, "evaluacion-1")),
                2 => Ok(veredicto_marcado("evaluacion-2", true)),
                n => Ok(veredicto_marcado(&format!("evaluacion-{n}"), false)),
            }
        };
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        assert_eq!(
            llamadas.get(),
            3,
            "la primera, la de instalación y la de eficiencia"
        );
        assert_eq!(
            fila.vueltas, 4,
            "planifica, construye, instalación y eficiencia"
        );
        assert_eq!(
            fila.vuelta_instalacion,
            Some(VueltaInstalacion {
                vueltas: 1,
                instalo: true,
                motivo: None,
                pide_humano: false,
            })
        );
        let eficiencia = fila.vuelta_eficiencia.expect("hubo vuelta de eficiencia");
        assert!(eficiencia.corrio, "{eficiencia:?}");
        assert_eq!(eficiencia.motivo, None, "{eficiencia:?}");
        assert_eq!(fila.veredicto.commit, "evaluacion-3");
    }

    #[test]
    fn corre_instalacion_segunda_evaluacion_con_error_deja_el_corte_y_el_aviso() {
        let e = entorno();
        let builder = Builder::default();
        let llamadas = Cell::new(0);
        let evaluar = |_r: &Path, _t: &Tarea, _o: &OpcionesOraculo| {
            llamadas.set(llamadas.get() + 1);
            if llamadas.get() == 1 {
                Ok(veredicto_de_corte(Corte::NoInstala, "evaluacion-1"))
            } else {
                Err(ErrorOraculo::Infra("segunda evaluación rota".into()))
            }
        };
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar)
            .expect("la segunda evaluación rota no tira la corrida");
        assert_eq!(
            fila.veredicto.commit, "evaluacion-1",
            "el último corte bueno"
        );
        let vuelta = fila.vuelta_instalacion.expect("hubo corte de instalación");
        assert_eq!(vuelta.vueltas, 1);
        assert!(!vuelta.instalo);
        assert!(vuelta.pide_humano);
        assert!(
            vuelta
                .motivo
                .as_deref()
                .is_some_and(|m| m.contains("segunda evaluación rota")),
            "{:?}",
            vuelta.motivo
        );
        let aviso = format!(
            "pide intervención humana: el producto no instala y la vuelta del builder no terminó (1 vuelta corrida): {DETALLE_DESCARGA}"
        );
        assert!(
            fila.veredicto.avisos.contains(&aviso),
            "{:?}",
            fila.veredicto.avisos
        );
    }

    #[test]
    fn corre_instalacion_vuelta_con_codigo_1_deja_el_corte_y_el_motivo() {
        let e = entorno();
        let builder = Builder {
            falla_desde: Some(3),
            ..Builder::default()
        };
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_corte_hasta(&llamadas, u32::MAX, Corte::NoInstala);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar)
            .expect("la vuelta que sale con 1 no tira la corrida");
        assert_eq!(builder.lanzados.borrow().len(), 3, "la vuelta se lanza");
        assert_eq!(llamadas.get(), 1, "no hay segunda evaluación");
        assert_eq!(fila.veredicto.commit, "evaluacion-1");
        let vuelta = fila.vuelta_instalacion.expect("hubo corte de instalación");
        assert_eq!(vuelta.vueltas, 1);
        assert!(!vuelta.instalo);
        assert!(vuelta.pide_humano);
        assert!(
            vuelta
                .motivo
                .as_deref()
                .is_some_and(|m| m.contains("salió con 1")),
            "{:?}",
            vuelta.motivo
        );
        assert_eq!(gates(&e, FASE_INSTALACION).len(), 1);
    }

    #[test]
    fn corre_instalacion_sin_corte_la_fila_no_lleva_vuelta() {
        let e = entorno();
        let builder = Builder::default();
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_corte_hasta(&llamadas, 0, Corte::NoInstala);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        assert_eq!(fila.vuelta_instalacion, None);
        assert_eq!(fila.vueltas, 2);
        assert_eq!(llamadas.get(), 1);
    }

    #[test]
    fn corre_instalacion_rol_con_codigo_1_no_relanza_aunque_haya_corte_de_instalacion() {
        let e = entorno();
        let builder = Builder {
            falla: Some(Rol::Planifica),
            ..Builder::default()
        };
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_corte_hasta(&llamadas, u32::MAX, Corte::NoInstala);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        assert_eq!(builder.lanzados.borrow().len(), 1, "construye no corre");
        assert_eq!(llamadas.get(), 1, "una sola evaluación");
        assert_eq!(
            fila.vuelta_instalacion,
            Some(VueltaInstalacion {
                vueltas: 0,
                instalo: false,
                motivo: Some(format!(
                    "el builder salió con código 1 en el rol {}",
                    nombre_rol(Rol::Planifica)
                )),
                pide_humano: true,
            })
        );
    }

    #[test]
    fn corre_instalacion_rol_con_codigo_1_pide_humano_con_el_motivo() {
        let motivo = format!(
            "el builder salió con código 1 en el rol {}",
            nombre_rol(Rol::Planifica)
        );
        for corte in [Corte::NoInstala, Corte::LockInvalido] {
            let e = entorno();
            let builder = Builder {
                falla: Some(Rol::Planifica),
                ..Builder::default()
            };
            let llamadas = Cell::new(0);
            let evaluar = evaluador_con_corte_hasta(&llamadas, u32::MAX, corte);
            let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
            assert_eq!(llamadas.get(), 1, "{corte:?}: una sola evaluación");
            assert_eq!(builder.lanzados.borrow().len(), 1, "{corte:?}: sin vuelta");
            assert_eq!(
                fila.vuelta_instalacion,
                Some(VueltaInstalacion {
                    vueltas: 0,
                    instalo: false,
                    motivo: Some(motivo.clone()),
                    pide_humano: true,
                }),
                "{corte:?}"
            );
            assert!(
                fila.veredicto
                    .avisos
                    .iter()
                    .any(|a| a.starts_with("pide intervención humana") && a.contains(&motivo)),
                "{corte:?}: {:?}",
                fila.veredicto.avisos
            );
            assert!(gates(&e, FASE_INSTALACION).is_empty(), "{corte:?}");
        }
    }

    #[test]
    fn corre_instalacion_rol_con_codigo_1_y_producto_que_instala_no_lleva_vuelta() {
        let e = entorno();
        let builder = Builder {
            falla: Some(Rol::Planifica),
            ..Builder::default()
        };
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_corte_hasta(&llamadas, 0, Corte::NoInstala);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar).expect("corre");
        assert_eq!(llamadas.get(), 1, "una sola evaluación");
        assert_eq!(fila.vuelta_instalacion, None);
    }

    #[test]
    fn corre_instalacion_segunda_vuelta_con_codigo_1_dice_2_vueltas_corridas() {
        let e = entorno();
        let builder = Builder {
            falla_desde: Some(4),
            ..Builder::default()
        };
        let llamadas = Cell::new(0);
        let evaluar = evaluador_con_corte_hasta(&llamadas, u32::MAX, Corte::NoInstala);
        let fila = correr_con_eval(&e, &builder, &[], CONFIG, &evaluar)
            .expect("la vuelta que sale con 1 no tira la corrida");
        assert_eq!(builder.lanzados.borrow().len(), 4, "dos vueltas se lanzan");
        assert_eq!(llamadas.get(), 2, "la primera y la de la primera vuelta");
        let vuelta = fila.vuelta_instalacion.expect("hubo corte de instalación");
        assert_eq!(vuelta.vueltas, 2);
        assert!(!vuelta.instalo);
        assert!(vuelta.pide_humano);
        assert!(
            vuelta
                .motivo
                .as_deref()
                .is_some_and(|m| m.contains("salió con 1")),
            "{:?}",
            vuelta.motivo
        );
        let prefijo = "pide intervención humana: el producto no instala y la vuelta del builder no terminó (2 vueltas corridas): ";
        assert!(
            fila.veredicto.avisos.iter().any(|a| a.starts_with(prefijo)),
            "{:?}",
            fila.veredicto.avisos
        );
    }

    /// `DepsCorre` con el entorno que el test pide y el evaluador falso.
    fn deps_con<'a>(
        e: &'a Entorno,
        ejecutor: &'a dyn EjecutorBuilder,
        entorno: &'a [(String, String)],
    ) -> DepsCorre<'a> {
        DepsCorre {
            home: &e.home,
            home_usuario: &e.usuario,
            repo_root: &e.repo,
            ejecutor,
            evaluar: &evaluador_falso,
            entorno,
        }
    }

    /// Entorno de bwrap completo: el modo y las dos variables obligatorias.
    fn entorno_bwrap() -> Vec<(String, String)> {
        vec![
            ("ROOT_CONTENEDOR_MODO".into(), "bwrap".into()),
            ("ROOT_RED_BUILDER".into(), "red-builder".into()),
            ("ROOT_USUARIO_BUILDER".into(), "usuario-builder".into()),
        ]
    }

    #[test]
    fn corre_elegir_ejecutor_con_bwrap_arma_el_de_bwrap() {
        let e = entorno();
        let builder = Builder::default();
        let vars = entorno_bwrap();
        let deps = deps_con(&e, &builder, &vars);
        let elegido = elegir_ejecutor(&deps).expect("bwrap con sus variables");
        assert!(elegido.es_bwrap());
    }

    #[test]
    fn corre_elegir_ejecutor_sin_bwrap_usa_el_pasado() {
        let e = entorno();
        let builder = Builder::default();
        let mut casos: Vec<Vec<(String, String)>> = vec![Vec::new()];
        for valor in ["podman", "BWRAP", ""] {
            casos.push(vec![("ROOT_CONTENEDOR_MODO".into(), valor.into())]);
        }
        for vars in &casos {
            let deps = deps_con(&e, &builder, vars);
            let elegido = elegir_ejecutor(&deps).expect("sin bwrap no hay error");
            assert!(!elegido.es_bwrap(), "{vars:?}");
            assert!(
                std::ptr::addr_eq(elegido.como_dyn(), deps.ejecutor),
                "{vars:?}: debe usar el ejecutor pasado"
            );
        }
    }

    #[test]
    fn corre_elegir_ejecutor_bwrap_sin_red_da_error_de_ejecutor() {
        let e = entorno();
        let builder = Builder::default();
        let vars: Vec<(String, String)> = entorno_bwrap()
            .into_iter()
            .filter(|(clave, _)| clave != "ROOT_RED_BUILDER")
            .collect();
        let deps = deps_con(&e, &builder, &vars);
        let error = elegir_ejecutor(&deps)
            .err()
            .expect("sin ROOT_RED_BUILDER debe fallar");
        assert!(
            matches!(error, ErrorCorre::Ejecutor(ref m) if m.contains("ROOT_RED_BUILDER")),
            "{error}"
        );
    }

    #[test]
    fn corre_anotar_ejecutor_con_bwrap_deja_el_aviso_una_sola_vez() {
        let mut veredicto = Veredicto::default();
        anotar_ejecutor(&mut veredicto, true, None);
        anotar_ejecutor(&mut veredicto, true, None);
        let cuenta = veredicto
            .avisos
            .iter()
            .filter(|a| a.as_str() == "builder en bwrap")
            .count();
        assert_eq!(cuenta, 1, "{:?}", veredicto.avisos);
    }

    #[test]
    fn corre_anotar_ejecutor_sin_bwrap_no_agrega_nada() {
        let mut veredicto = Veredicto::default();
        anotar_ejecutor(&mut veredicto, false, None);
        assert!(veredicto.avisos.is_empty(), "{:?}", veredicto.avisos);
    }

    #[test]
    fn corre_aviso_proc_con_proc_builder_deja_el_aviso_una_sola_vez() {
        let e = entorno();
        let builder = Builder::default();
        let mut vars = entorno_bwrap();
        vars.push(("ROOT_PROC_BUILDER".into(), "/proc".into()));
        let deps = deps_con(&e, &builder, &vars);
        let elegido = elegir_ejecutor(&deps).expect("bwrap con /proc del builder");
        let mut veredicto = Veredicto::default();
        anotar_ejecutor(&mut veredicto, elegido.es_bwrap(), elegido.aviso_proc());
        anotar_ejecutor(&mut veredicto, elegido.es_bwrap(), elegido.aviso_proc());
        let cuenta_proc = veredicto
            .avisos
            .iter()
            .filter(|a| a.as_str() == "builder con /proc del runtime en solo lectura")
            .count();
        let cuenta_bwrap = veredicto
            .avisos
            .iter()
            .filter(|a| a.as_str() == "builder en bwrap")
            .count();
        assert_eq!(cuenta_proc, 1, "{:?}", veredicto.avisos);
        assert_eq!(cuenta_bwrap, 1, "{:?}", veredicto.avisos);
    }

    #[test]
    fn corre_aviso_proc_sin_proc_builder_no_lo_lleva() {
        let e = entorno();
        let builder = Builder::default();
        let vars = entorno_bwrap();
        let deps = deps_con(&e, &builder, &vars);
        let elegido = elegir_ejecutor(&deps).expect("bwrap sin /proc del builder");
        let mut veredicto = Veredicto::default();
        anotar_ejecutor(&mut veredicto, elegido.es_bwrap(), elegido.aviso_proc());
        assert!(
            !veredicto
                .avisos
                .iter()
                .any(|a| a == "builder con /proc del runtime en solo lectura"),
            "{:?}",
            veredicto.avisos
        );
        assert!(
            veredicto.avisos.iter().any(|a| a == "builder en bwrap"),
            "{:?}",
            veredicto.avisos
        );
    }

    #[test]
    fn corre_sin_bwrap_la_fila_no_lleva_el_aviso_de_bwrap() {
        let e = entorno();
        let fila = correr_con(&e, &EjecutorFalso, &[], CONFIG).expect("corre");
        assert!(
            !fila
                .veredicto
                .avisos
                .iter()
                .any(|a| a == "builder en bwrap"),
            "{:?}",
            fila.veredicto.avisos
        );
    }
}
