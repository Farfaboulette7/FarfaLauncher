//! Construction du jeu après l'installation de sa recomp (`preparer:` sur FarfaRomManager).
//!
//! Certaines recomps (Hookshot) ne sont qu'un outil qui construit le jeu sur le PC à partir de
//! la copie du joueur. Le launcher le lance sans fenêtre, dans le protocole « RecompLauncher » :
//! des lignes `progress <0..1> <texte>` sur la sortie standard, une ligne `error <texte>` en cas
//! d'échec, et un code de sortie 0 quand le jeu est prêt. La progression s'affiche comme une
//! étape de l'installation (« build »), et Annuler arrête l'outil.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use tokio_util::sync::CancellationToken;

use super::{make_executable, rel_to_path};
use crate::error::{AppError, AppResult};
use crate::error::LockOrRecover;

/// Programme de construction parmi les exécutables du jeu : le premier nom de la liste
/// (`HookshotBuilder, Hookshot-`) qui correspond, au nom exact ou par son début.
pub fn pick_program(candidates: &[String], names: &str) -> Option<String> {
    let file = |c: &str| c.rsplit('/').next().unwrap_or(c).to_lowercase();
    names.split(',').map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()).find_map(|n| {
        candidates
            .iter()
            .find(|c| Path::new(&file(c)).file_stem().is_some_and(|s| s.to_string_lossy() == n))
            .or_else(|| candidates.iter().find(|c| file(c).starts_with(&n)))
            .cloned()
    })
}

/// Outil de préparation écarté de la détection des exécutables (`pkp-setup` : « setup » ressemble
/// à un installateur) : cherché par son chemin exact dans le dossier du jeu, `.exe` compris.
pub fn find_program(game_dir: &Path, names: &str) -> Option<String> {
    names.split(',').map(str::trim).filter(|n| !n.is_empty() && !n.contains("..")).find_map(|n| {
        let n = n.trim_matches('/');
        [n.to_string(), format!("{n}.exe")].into_iter().find(|c| game_dir.join(rel_to_path(c)).is_file())
    })
}

/// Arguments avec `{rom}` (la copie du jeu) et `{gamedir}` (le dossier du jeu).
pub fn expand(args: &[String], rom: &Path, game_dir: &Path) -> Vec<String> {
    args.iter().map(|a| a.replace("{rom}", &rom.to_string_lossy()).replace("{gamedir}", &game_dir.to_string_lossy())).collect()
}

/// Ligne `progress 0.420 Compiling` → 0.42. Aussi `@@progress 0.420`, la progression de
/// l'étape en cours (Hookshot 2.1 : la préparation des shaders après la compilation).
/// Aussi `progress 500 205660` (fait, total : préparation de mkw-recomp).
pub fn parse_progress(line: &str) -> Option<f64> {
    if let Some(ev) = json_event(line, "progress") {
        let done = ev.get("done").and_then(serde_json::Value::as_f64)?;
        let total = ev.get("total").and_then(serde_json::Value::as_f64)?;
        return (total > 0.0).then(|| (done / total).clamp(0.0, 1.0));
    }
    let rest = line.strip_prefix("progress ").or_else(|| line.strip_prefix("@@progress "))?;
    let mut words = rest.split_whitespace();
    let first = words.next()?;
    if let (Ok(done), Some(Ok(total))) = (first.parse::<u64>(), words.next().map(str::parse::<u64>)) {
        return (total > 0).then(|| (done as f64 / total as f64).clamp(0.0, 1.0));
    }
    first.parse::<f64>().ok().map(|f| f.clamp(0.0, 1.0))
}

/// Ligne `@@stage shaders Preparing shaders` → la phase affichée (`shaders`, sinon `build`).
/// Ligne `step compile` (préparation de mkw-recomp) → la phase de cette étape.
pub fn parse_stage(line: &str) -> Option<&'static str> {
    // Évènement JSON d'une étape qui commence (UltraTears, installateur de DK Bananza).
    if let Some(ev) = json_event(line, "step") {
        let state = ev.get("state").or_else(|| ev.get("status")).and_then(serde_json::Value::as_str).unwrap_or("run");
        if !matches!(state, "run" | "running" | "start" | "started") {
            return None;
        }
        let id = ev.get("id").or_else(|| ev.get("step")).and_then(serde_json::Value::as_str)?;
        return Some(stage_of(id));
    }
    if let Some(step) = line.strip_prefix("step ") {
        return Some(stage_of(step.trim()));
    }
    let stage = line.strip_prefix("@@stage ")?.split_whitespace().next()?;
    Some(if stage.eq_ignore_ascii_case("shaders") { "shaders" } else { "build" })
}

/// Étape portée par une ligne de progression JSON (`{"type":"progress","stage":"copy",…}` : extracteur de ReRAC).
pub fn progress_stage(line: &str) -> Option<&'static str> {
    json_event(line, "progress")?.get("stage").and_then(serde_json::Value::as_str).map(stage_of)
}

/// Message d'une ligne d'erreur JSON (`{"type":"error","code":40,"message":"…"}`).
pub fn json_error(line: &str) -> Option<String> {
    json_event(line, "error")?.get("message").and_then(serde_json::Value::as_str).map(str::to_string)
}

/// Ligne JSON `{"ev": "<kind>", …}` (ou `"type"`) d'un outil de préparation.
fn json_event(line: &str, kind: &str) -> Option<serde_json::Value> {
    let line = line.trim();
    if !line.starts_with('{') {
        return None;
    }
    let ev: serde_json::Value = serde_json::from_str(line).ok()?;
    let k = ev.get("ev").or_else(|| ev.get("type")).and_then(serde_json::Value::as_str)?;
    (k == kind).then_some(ev)
}

/// Phase affichée pour le nom d'étape d'un outil de préparation.
fn stage_of(id: &str) -> &'static str {
    let id = id.to_ascii_lowercase();
    // Étapes préfixées par le jeu (`dkb_data`, `dkb_shaders` : installateur de DK Bananza).
    let id = id.split_once('_').filter(|(jeu, _)| jeu.len() <= 4).map(|(_, s)| s.to_string()).unwrap_or(id);
    match id.as_str() {
        "check" | "preflight" | "hash" | "identify" | "verify" => "check",
        "prepare" | "cache" => "cache",
        "romfs" | "exefs" | "data" | "extract" | "stage" | "copy" => "copy",
        "lift" | "generate" | "gen" => "generate",
        "compile" | "build" | "link" => "compile",
        "shaders" | "translate" | "xlate" => "shaders",
        "graphics" | "warm" | "textures" | "pipelines" => "warm",
        "finish" | "cleanup" | "language" | "selftest" => "cleanup",
        "translator" => "check",
        _ => "build",
    }
}

/// Lance la construction et attend sa fin. `on_progress` reçoit la phase (`build` puis
/// éventuellement `shaders`) et sa progression 0..1000.
pub fn run(game_dir: &Path, program: &str, args: &[String], env: &[(String, String)], cancel: &CancellationToken, on_progress: impl Fn(&'static str, u64) + Send + Sync + 'static) -> AppResult<()> {
    let exe: PathBuf = game_dir.join(rel_to_path(program));
    make_executable(&exe);
    let dir = exe.parent().unwrap_or(game_dir).to_path_buf();
    tracing::info!("construction du jeu : {} {args:?}", exe.display());
    let mut cmd = Command::new(&exe);
    // Avant les variables de la fiche : sans ça, le Python et les bibliothèques de l'AppImage
    // passent au préparateur et font planter ceux du système (SSBU, 19/12/2026).
    crate::external::use_system_env(&mut cmd);
    cmd.args(args).envs(env.iter().map(|(k, v)| (k, v))).current_dir(&dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    // Son propre groupe de processus : une annulation arrête aussi ce qu'il lance
    // (Hookshot : Python, puis les compilateurs).
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().map_err(|e| {
        tracing::error!("construction non lancée : {e}");
        AppError::InstallerFailed
    })?;
    let error: Arc<Mutex<Option<String>>> = Arc::default();
    let out = child.stdout.take().map(|o| {
        let error = error.clone();
        std::thread::spawn(move || {
            let mut phase = "build";
            for line in BufReader::new(o).lines().map_while(Result::ok) {
                if let Some(p) = parse_stage(&line) {
                    phase = p;
                    on_progress(phase, 0);
                } else if let Some(f) = parse_progress(&line) {
                    if let Some(p) = progress_stage(&line).filter(|p| *p != phase) {
                        phase = p;
                    }
                    on_progress(phase, (f * 1000.0) as u64);
                } else if let Some(e) = line.strip_prefix("error ").map(str::to_string).or_else(|| json_error(&line)) {
                    *error.lock_or_recover() = Some(e.to_string());
                }
                tracing::debug!("construction : {line}");
            }
        })
    });
    // La sortie d'erreur est gardée (fin seulement) pour le journal en cas d'échec.
    let err_tail: Arc<Mutex<Vec<String>>> = Arc::default();
    let err = child.stderr.take().map(|e| {
        let tail = err_tail.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(e).lines().map_while(Result::ok) {
                let mut t = tail.lock_or_recover();
                t.push(line);
                if t.len() > 30 {
                    t.remove(0);
                }
            }
        })
    });
    let status = loop {
        if cancel.is_cancelled() {
            // Le programme et ses sous-programmes, sous Windows comme sous Linux.
            crate::launch::kill_tree(&mut child);
            return Err(AppError::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(500)),
            Err(e) => {
                tracing::error!("construction : {e}");
                return Err(AppError::InstallerFailed);
            }
        }
    };
    if let Some(t) = out {
        let _ = t.join();
    }
    if let Some(t) = err {
        let _ = t.join();
    }
    if status.success() {
        tracing::info!("construction du jeu terminée");
        return Ok(());
    }
    tracing::error!(
        "construction échouée ({status}) : {} | {}",
        error.lock_or_recover().clone().unwrap_or_default(),
        err_tail.lock_or_recover().join(" / ")
    );
    Err(AppError::InstallerFailed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rerac_extractor_lines() {
        let copy = r#"{"type":"progress","stage":"copy","done":500,"total":1000,"file":"levels/00/x"}"#;
        assert_eq!(parse_progress(copy), Some(0.5));
        assert_eq!(progress_stage(copy), Some("copy"));
        assert_eq!(progress_stage(r#"{"type":"progress","stage":"identify","done":1,"total":2}"#), Some("check"));
        assert_eq!(progress_stage(r#"{"type":"progress","stage":"prepare","done":1,"total":2}"#), Some("cache"));
        assert_eq!(parse_stage(copy), None);
        assert_eq!(json_error(r#"{"type":"error","code":40,"message":"image abîmée"}"#).as_deref(), Some("image abîmée"));
        assert_eq!(json_error(r#"{"type":"done","elapsed_ms":4}"#), None);
    }

    #[test]
    fn program_found_by_path_when_filtered() {
        let d = std::env::temp_dir().join(format!("farfa-prepare-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(d.join("outils")).unwrap();
        std::fs::write(d.join("pkp-setup.exe"), b"x").unwrap();
        std::fs::write(d.join("outils/prep"), b"x").unwrap();
        // « setup » est écarté des exécutables : l'outil est pris à son chemin.
        assert_eq!(pick_program(&["PokopiaLauncher.exe".to_string()], "pkp-setup"), None);
        assert_eq!(find_program(&d, "pkp-setup").as_deref(), Some("pkp-setup.exe"));
        assert_eq!(find_program(&d, "absent, outils/prep").as_deref(), Some("outils/prep"));
        assert_eq!(find_program(&d, "../pkp-setup"), None);
        assert_eq!(find_program(&d, "absent"), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn program_progress_and_arguments() {
        let win = ["HookshotBuilder.exe".to_string(), "jeu/hookshot.exe".into(), "jeu/bin/hookshot.exe".into()];
        assert_eq!(pick_program(&win, "HookshotBuilder, Hookshot-").as_deref(), Some("HookshotBuilder.exe"));
        let linux = ["Hookshot-v2.1.0-x86_64.AppImage".to_string(), "jeu/bin/hookshot".into()];
        assert_eq!(pick_program(&linux, "HookshotBuilder, Hookshot-").as_deref(), Some("Hookshot-v2.1.0-x86_64.AppImage"));
        assert_eq!(parse_progress("progress 0.425 Compiling the game"), Some(0.425));
        assert_eq!(parse_progress("progress 1.000 Done"), Some(1.0));
        assert_eq!(parse_progress("Warning: hard drive"), None);
        assert_eq!(parse_progress("@@progress 0.715"), Some(0.715));
        assert_eq!(parse_progress("@@file code_018.c 70.6 new"), None);
        assert_eq!(parse_stage("@@stage shaders Preparing shaders"), Some("shaders"));
        // UltraTears (--json) et l'installateur de DK Bananza
        assert_eq!(parse_progress(r#"{"ev": "progress", "label": "lift", "done": 25, "total": 100, "eta": 3}"#), Some(0.25));
        assert_eq!(parse_progress(r#"{"type": "progress", "step": "build", "done": 3, "total": 4, "unit": "files"}"#), Some(0.75));
        assert_eq!(parse_progress(r#"{"ev": "progress", "done": 1}"#), None);
        assert_eq!(parse_stage(r#"{"ev": "step", "id": "lift", "state": "run"}"#), Some("generate"));
        assert_eq!(parse_stage(r#"{"ev": "step", "id": "lift", "state": "done", "secs": 4}"#), None);
        assert_eq!(parse_stage(r#"{"type": "step", "step": "shaders", "status": "started"}"#), Some("shaders"));
        assert_eq!(parse_stage(r#"{"ev": "plan", "steps": []}"#), None);
        assert_eq!(parse_stage("step romfs"), Some("copy"));
        assert_eq!(parse_stage(r#"{"type": "step", "t": 12.81, "step": "dkb_data", "state": "started"}"#), Some("copy"));
        assert_eq!(parse_stage(r#"{"type": "step", "step": "dkb_shaders", "state": "started"}"#), Some("shaders"));
        assert_eq!(parse_stage("@@stage link Linking"), Some("build"));
        assert_eq!(parse_stage("progress 0.950 Compiling"), None);
        // mkw-recomp : « step <étape> » et « progress <fait> <total> ».
        assert_eq!(parse_stage("step generate"), Some("generate"));
        assert_eq!(parse_stage("step romfs"), Some("copy"));
        assert_eq!(parse_progress("progress 500 2000"), Some(0.25));
        assert_eq!(parse_progress("progress 3 0"), None);
        assert_eq!(parse_progress("progress 0.425 Compiling the game"), Some(0.425));
        let args = expand(&["--game".into(), "{rom}".into(), "--out".into(), "{gamedir}/jeu".into()], Path::new("/j/oot.nup"), Path::new("/j"));
        assert_eq!(args, ["--game", "/j/oot.nup", "--out", "/j/jeu"]);
    }
}
